//! Metered integration sessions, supervised (NI-P4): a cloud iOS
//! simulator or Android emulator (Run Cloud), a cloud browser (Browser Use
//! Cloud through Agent Browser), a vault opened for a while (Bitwarden,
//! OpenBao). Each is billed (or open) while it runs, so the hub keeps it in
//! the record (`IntegrationSessionRow`) and stops it when nobody will.
//!
//! - **Seen as it starts.** A Run Cloud `start_simulator` answered through
//!   the hub's remote-MCP engine ([`crate::mcp_proxy`]) is kept `active`;
//!   its `screenshot`s and actions are its activity, its MCP `image` blocks
//!   its live frames, its `stop_simulator` its end. An Agent Browser run
//!   with `-p browser-use` (`--provider browser-use`) starts a cloud
//!   browser; that session's later runs are its activity, a screenshot
//!   printed as base64 its frame, `close` its end. A local Agent Browser run
//!   is never kept. A vault opens per lease in Inbox (NI-W4), never here.
//! - **Reaped.** The leader's supervisor ([`Sessions::start`], respecting a
//!   move's demotion: its tasks end with it) looks every
//!   `PILL_SESSION_REAPER_MS` (15 s): a metered session idle past its idle
//!   limit (`PILL_SESSION_IDLE_TTL_MS`, 15 min) or at its hard limit (60
//!   min), and a vault at its time, is stopped. A thread archived or
//!   removed stops its sessions at once; a turn that failed, or a thread
//!   whose harness session ended (asleep or parked), stops its metered
//!   ones. On start (and on taking the lead) every session still `stopping`
//!   is stopped again, so a crash never leaks one.
//! - **Stopped once.** One stop at a time per session; a provider that says
//!   it is gone already (a 404, "not found") is a stop; anything else is
//!   tried three times with a growing wait, then kept `teardown_failed`
//!   with what it said, scrubbed. The member may stop it again.
//! - **Never a secret.** No API key, OAuth token, vault token or CDP address
//!   is kept, sent or logged: a vault's token is held in memory alone
//!   ([`zeroize::Zeroizing`]) and wiped as it locks; addresses are kept
//!   `https://` alone without their query ([`pill_proto::https_url`]).
//! - **A live view in memory alone.** A Browser Use cloud browser's whole
//!   live view (`https://live.browser-use.com/#wss=…`, or `?wss=…`: a
//!   bearer credential for the viewer) is held here alone
//!   ([`pill_proto::live_embed_url`], [`zeroize::Zeroizing`]), sent as it
//!   arrives or changes to the screens that have its thread open
//!   (`FeedFrame::IntegrationSessionLiveUrl`), read with its frames while
//!   it runs, and wiped as its stop begins; its row keeps it without its
//!   query. Agent Browser never prints its browser's (what a run prints is
//!   a page's words), so the machine that keeps its key looks it up after
//!   the run, where the hub asks
//!   ([`Sessions::needs_agent_browser_live_view`]). A Browser Use Cloud
//!   remote-MCP session (`run_session`,
//!   `send_task`, `get_session`, `stop_session`) is supervised as an Agent
//!   Browser one is. A Run Cloud simulator's signed viewer
//!   (`https://ios-prod-20.run.cloud/?device=…&token=…`, its live H.264
//!   stream) is held the same way: taken from `_meta["runcloud/viewerUrl"]`
//!   by the remote-MCP engine before `_meta` is stripped from what the
//!   caller reads, and asked for again when a screen says its token ran out
//!   ([`Sessions::refresh_live_view_url`], paced, one ask at a time).
//! - **A cloud sandbox's screen** ([`IntegrationSessionKind::SandboxDesktop`],
//!   [`IntegrationSessionKind::SandboxAndroid`], started by
//!   [`crate::sandbox_screens`]). Who drives it is its row's `controller`,
//!   and the hub's own gate, the same on every OS, whatever its provider
//!   holds back itself: while a person does, no input of the agent's is
//!   sent ([`Sessions::screen_input`]). A person's turn is a lease the hub
//!   keeps: renewed at the provider on each look while they are there (its
//!   VNC open here, or the thread on a screen for the provider's own
//!   viewer), and handed back once nobody was for [`HUMAN_AWAY_MS`]. While
//!   it holds, the session is in use: neither idle nor let go as its thread
//!   sleeps, its hard limit standing. Its VNC is carried by
//!   [`crate::screen_vnc`], each connection holding a [`ViewerSeat`] here,
//!   ended as the session's stop begins or it is shown another way. A
//!   sandbox made for it is destroyed with it.
//! - **Frames in memory.** The last [`INTEGRATION_SESSION_FRAMES_MOST`]
//!   frames of each session, [`INTEGRATION_SESSION_FRAME_STORE_BYTES`] for
//!   all, oldest let go first ([`FrameStore`]): read by
//!   `Wanted::IntegrationSessionFrames`, each sent as it comes to the
//!   screens that have its thread open (`FeedFrame::IntegrationPip`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use base64::Engine as _;
use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunOutput, EXEC_OUTPUT_DEFAULT};
use pill_proto::{
    browser_use_viewer_url, browser_use_whole_viewer_url, https_url, pip_mime_ok, provider_session_id, run_cloud_viewer_url, session_error, session_label, AgentBrowserCall, CapabilityTier, Command, EventKind, IdGen, IntegrationPipFrameEvent, IntegrationProfileId, IntegrationProfileRow, IntegrationSessionEnd,
    IntegrationSessionHeartbeat, IntegrationSessionId, IntegrationSessionKind, IntegrationSessionLiveUrlEvent, IntegrationSessionRow, IntegrationSessionState, IntegrationSessionStopReason, IntegrationSessionUpsert, IntegrationVaultLock, Millis, NodeId,
    LiveStreamMode, ProjectId, SandboxOs, SandboxProviderId, ScreenController, Thread, ThreadId, ThreadState, INTEGRATION_SESSION_FRAMES_MOST, INTEGRATION_SESSION_FRAME_STORE_BYTES, INTEGRATION_SESSION_HARD_TTL_MS, INTEGRATION_SESSION_IDLE_TTL_MS, INTEGRATION_SESSION_REAPER_MS,
};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::clock::Clock;
use crate::connections::Detached;
use crate::record::Record;
use crate::sandboxes::ScreenControl;
use crate::way_in::WayIn;

/// Run Cloud's catalog id.
pub const RUN_CLOUD: &str = "run-cloud";
/// Agent Browser's catalog id.
pub const AGENT_BROWSER: &str = "agent-browser";
/// Browser Use Cloud's hosted remote MCP's catalog id.
pub const BROWSER_USE_CLOUD: &str = "browser-use-cloud";
/// Bitwarden's catalog id: its vault is locked with `bw lock`.
pub const BITWARDEN: &str = "bitwarden";

/// How often a session's activity is written at most: what is done in
/// between is counted with the next.
pub const HEARTBEAT_EVERY_MS: Millis = 10_000;
/// How long a person's turn at a cloud sandbox's screen outlasts the last
/// sign of them (its VNC closed here, the thread on no screen) before it is
/// handed back: time to fetch a code from another app, never an agent held
/// back for a page long closed.
pub const HUMAN_AWAY_MS: Millis = 60_000;
/// How often sandboxes made for screens that no screen has are looked for.
const LEFT_LOOK_MS: Millis = 60_000;
/// How long a take over waits for what the agent is doing on the screen to
/// end by itself before it is cut off.
const LAST_ACTION_GRACE: Duration = Duration::from_secs(3);
/// How many times a stop is tried before it is kept `teardown_failed`.
pub const TEARDOWN_TRIES: u32 = 3;

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// ------------------------------------------------------------------ config

/// The supervisor's clock: how often it looks, and the limits it keeps.
#[derive(Clone, Debug)]
pub struct SessionConfig {
    pub tick: Duration,
    /// A cloud browser's idle and hard limits (and the default of any kind
    /// with none of its own).
    pub idle_ttl_ms: u64,
    pub hard_ttl_ms: u64,
    /// A Run Cloud simulator's, as Run Cloud's own: 5 minutes idle, 30 in
    /// all.
    pub run_cloud_idle_ttl_ms: u64,
    pub run_cloud_hard_ttl_ms: u64,
    /// The first wait between tries of a stop; each next one twice as long.
    pub retry_base: Duration,
    /// The first wait before a stop that failed (or could not reach its
    /// provider) is tried again by the reaper; each next twice as long, up
    /// to [`SessionConfig::retry_cap_ms`].
    pub retry_later_ms: u64,
    pub retry_cap_ms: u64,
    /// The most bytes of pictures one read of a session's frames answers
    /// with: its newest that fit.
    pub reply_bytes: usize,
}

/// Run Cloud's own idle limit.
pub const RUN_CLOUD_IDLE_TTL_MS: u64 = 5 * 60 * 1000;
/// Run Cloud's own limit in all.
pub const RUN_CLOUD_HARD_TTL_MS: u64 = 30 * 60 * 1000;
/// The most bytes of pictures one read of frames answers with: 8 MiB.
pub const FRAMES_REPLY_BYTES: usize = 8 * 1024 * 1024;

impl Default for SessionConfig {
    fn default() -> SessionConfig {
        SessionConfig {
            tick: Duration::from_millis(INTEGRATION_SESSION_REAPER_MS),
            idle_ttl_ms: INTEGRATION_SESSION_IDLE_TTL_MS,
            hard_ttl_ms: INTEGRATION_SESSION_HARD_TTL_MS,
            run_cloud_idle_ttl_ms: RUN_CLOUD_IDLE_TTL_MS,
            run_cloud_hard_ttl_ms: RUN_CLOUD_HARD_TTL_MS,
            retry_base: Duration::from_millis(500),
            retry_later_ms: 60_000,
            retry_cap_ms: 30 * 60_000,
            reply_bytes: FRAMES_REPLY_BYTES,
        }
    }
}

impl SessionConfig {
    /// The defaults, each overridden by its variable where one is set:
    /// `PILL_SESSION_REAPER_MS`, `PILL_SESSION_IDLE_TTL_MS`.
    pub fn from_env() -> SessionConfig {
        let ms = |name: &str| std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|v| *v > 0);
        let mut config = SessionConfig::default();
        if let Some(tick) = ms("PILL_SESSION_REAPER_MS") {
            config.tick = Duration::from_millis(tick.max(100));
        }
        // Set, it holds for every kind, Run Cloud's too.
        if let Some(idle) = ms("PILL_SESSION_IDLE_TTL_MS") {
            config.idle_ttl_ms = idle;
            config.run_cloud_idle_ttl_ms = idle;
        }
        config
    }

    /// A kind's idle and hard limits.
    pub fn limits(&self, kind: IntegrationSessionKind) -> (u64, u64) {
        match kind {
            IntegrationSessionKind::RunCloudIos | IntegrationSessionKind::RunCloudAndroid => (self.run_cloud_idle_ttl_ms, self.run_cloud_hard_ttl_ms),
            _ => (self.idle_ttl_ms, self.hard_ttl_ms),
        }
    }
}

// ---------------------------------------------------------------- teardown

/// How a stop at a session's provider went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Teardown {
    /// The provider stopped it.
    Stopped,
    /// The provider had it gone already (a 404, stopped before): a stop all
    /// the same.
    AlreadyGone,
}

/// Stops a session at its provider. Mocked in tests; the hub's own is
/// [`HubTeardown`]. An error is what the provider said: tried again, and
/// kept scrubbed after the last try.
pub trait SessionTeardown: Send + Sync + 'static {
    fn stop<'a>(&'a self, session: &'a IntegrationSessionRow) -> BoxFuture<'a, Result<Teardown, String>>;
}

/// Whether a provider's error message (its message alone, never a whole
/// answer with its ids) says the session is gone already: a `404` as a
/// word of its own, or a plain "not found", "no such", "does not exist",
/// "already stopped". Never a bare "gone" (a server "gone away"), "not
/// running" (yet) or "no active" (token).
pub fn says_gone(message: &str) -> bool {
    let said = message.to_ascii_lowercase();
    let bytes = said.as_bytes();
    let status = said.match_indices("404").any(|(at, _)| {
        let before = at.checked_sub(1).and_then(|i| bytes.get(i)).is_some_and(u8::is_ascii_digit);
        let after = bytes.get(at + 3).is_some_and(u8::is_ascii_digit);
        !before && !after
    });
    status || ["not found", "no such", "does not exist", "doesn't exist", "already stopped", "already terminated", "already deleted", "already shut down"].iter().any(|w| said.contains(w))
}

/// Why a stop is tried again later, never kept failed: the machine that
/// runs it is away, the hub or its engine is not up yet, the provider
/// could not be reached or was too slow.
///
/// Never a hosted server's [`crate::mcp_proxy::REMOTE_AWAY`], an opening
/// that ran out its own time among them: it says as much of a server that
/// answered with an error as of one out of reach, and what it was to stop
/// may still be running, and billed. So the member is shown it failed; the
/// reaper tries it again all the same, as often and as soon as one kept
/// `stopping` ([`Sessions::due`]).
pub fn retry_later(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    [" is away", "still starting", "not up yet", "hub is stopping", "took too long", "timed out", "connection refused", "connection reset"].iter().any(|w| said.contains(w))
}

/// The most times the reaper tries a stop that did not go through by
/// itself, and for how long: after either it waits for the member's Stop.
pub const AUTO_RETRIES_MOST: u32 = 8;
pub const AUTO_RETRY_FOR_MS: Millis = 24 * 60 * 60 * 1000;

/// What a stop says when the machine that keeps a session is no longer
/// paired: nothing is left to stop it with.
pub const NODE_GONE: &str = "the machine that keeps it is no longer paired";

/// What a stop says when the provider of a screen's sandbox is no longer set
/// up: as [`NODE_GONE`], with no key left to stop it with. The sandbox's own
/// time to live ends it there.
pub const PROVIDER_GONE: &str = "its sandbox provider is no longer set up";

/// Whether nothing is left to stop a session with.
fn unreachable_for_good(said: &str) -> bool {
    said == NODE_GONE || said == PROVIDER_GONE
}

// ------------------------------------------------------------------ frames

/// A session's last frames, in memory alone: at most
/// [`INTEGRATION_SESSION_FRAMES_MOST`] each and `cap` bytes of pictures in
/// all, the oldest of all let go first.
pub struct FrameStore {
    per: HashMap<IntegrationSessionId, VecDeque<IntegrationPipFrameEvent>>,
    /// Every frame held, oldest first, by its session and number.
    order: VecDeque<(IntegrationSessionId, u64)>,
    bytes: usize,
    cap: usize,
    each: usize,
}

impl Default for FrameStore {
    fn default() -> FrameStore {
        FrameStore::new(INTEGRATION_SESSION_FRAME_STORE_BYTES, usize::from(INTEGRATION_SESSION_FRAMES_MOST))
    }
}

impl FrameStore {
    pub fn new(cap: usize, each: usize) -> FrameStore {
        FrameStore { per: HashMap::new(), order: VecDeque::new(), bytes: 0, cap, each: each.max(1) }
    }

    /// Bytes of pictures held.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn push(&mut self, frame: IntegrationPipFrameEvent) {
        let id = frame.session_id.clone();
        self.bytes += frame.data_base64.len();
        self.order.push_back((id.clone(), frame.seq));
        let held = self.per.entry(id.clone()).or_default();
        held.push_back(frame);
        while held.len() > self.each {
            if let Some(gone) = held.pop_front() {
                self.bytes -= gone.data_base64.len();
            }
        }
        while self.bytes > self.cap {
            let Some((of, seq)) = self.order.pop_front() else { break };
            let Some(held) = self.per.get_mut(&of) else { continue };
            // Let go already, by its session's own limit.
            if held.front().is_none_or(|first| first.seq != seq) {
                continue;
            }
            if let Some(gone) = held.pop_front() {
                self.bytes -= gone.data_base64.len();
            }
            if held.is_empty() {
                self.per.remove(&of);
            }
        }
        // What the order holds of frames let go is dropped as it reaches
        // the front, and bounded here.
        if self.order.len() > self.per.values().map(VecDeque::len).sum::<usize>() * 2 + 64 {
            let per = &self.per;
            self.order.retain(|(of, seq)| per.get(of).is_some_and(|held| held.iter().any(|f| f.seq == *seq)));
        }
    }

    /// A session's last `limit` frames, oldest first.
    pub fn last(&self, session: &IntegrationSessionId, limit: usize) -> Vec<IntegrationPipFrameEvent> {
        let Some(held) = self.per.get(session) else { return Vec::new() };
        let skip = held.len().saturating_sub(limit);
        held.iter().skip(skip).cloned().collect()
    }

    pub fn forget(&mut self, session: &IntegrationSessionId) {
        if let Some(held) = self.per.remove(session) {
            self.bytes -= held.iter().map(|f| f.data_base64.len()).sum::<usize>();
        }
        self.order.retain(|(of, _)| of != session);
    }
}

/// A picture's width and height from its header: PNG, JPEG or WebP. None
/// when it says none.
pub fn image_size(mime: &str, bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let be16 = |at: usize| bytes.get(at..at + 2).map(|b| u32::from(u16::from_be_bytes([b[0], b[1]])));
    let le16 = |at: usize| bytes.get(at..at + 2).map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])));
    match mime {
        "image/png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR") => Some((be32(16)?, be32(20)?)),
        "image/jpeg" if bytes.starts_with(&[0xFF, 0xD8]) => {
            let mut at = 2;
            while at + 9 < bytes.len() {
                if bytes[at] != 0xFF {
                    at += 1;
                    continue;
                }
                let marker = bytes[at + 1];
                if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                    return Some((be16(at + 7)?, be16(at + 5)?));
                }
                at += 2 + usize::try_from(be16(at + 2)?).ok()?;
            }
            None
        }
        "image/webp" if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => match bytes.get(12..16)? {
            b"VP8X" => {
                let b = bytes.get(24..30)?;
                let w = u32::from_le_bytes([b[0], b[1], b[2], 0]) + 1;
                let h = u32::from_le_bytes([b[3], b[4], b[5], 0]) + 1;
                Some((w, h))
            }
            b"VP8 " => Some((le16(26)? & 0x3FFF, le16(28)? & 0x3FFF)),
            b"VP8L" => {
                let b = bytes.get(21..25)?;
                let bits = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
            }
            _ => None,
        },
        _ => None,
    }
}

/// A live frame made from base64 picture data, when it may be sent: a
/// picture's type, within [`pill_proto::cua::PIP_MAX_BASE64`], that reads.
pub fn frame_of(session: &IntegrationSessionRow, seq: u64, at: Millis, mime: &str, data_base64: &str, action: Option<&str>, url: Option<&str>) -> Option<IntegrationPipFrameEvent> {
    let mime = mime.trim().to_ascii_lowercase();
    if !pip_mime_ok(&mime) || data_base64.is_empty() || data_base64.len() > pill_proto::cua::PIP_MAX_BASE64 {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data_base64.trim()).ok()?;
    // A picture of its type, with a size: never other bytes called one.
    let (width, height) = image_size(&mime, &bytes).filter(|(w, h)| *w > 0 && *h > 0)?;
    Some(IntegrationPipFrameEvent {
        session_id: session.id.clone(),
        thread_id: session.thread_id.clone(),
        kind: session.kind,
        seq,
        timestamp_ms: at,
        mime_type: mime,
        width,
        height,
        data_base64: data_base64.trim().to_owned(),
        last_action_label: action.map(session_label).filter(|a| !a.is_empty()),
        url: url.and_then(https_url),
    })
}

// -------------------------------------------------------------- the store

/// What the hub holds of a running session beyond its row: never written
/// anywhere.
#[derive(Default)]
struct Live {
    /// Its remote-MCP plan (Run Cloud), to stop it through the same engine.
    plan: Option<crate::mcp_proxy::RemotePlan>,
    /// A vault's integration, and its token, wiped as it locks.
    vault: Option<String>,
    secret: Option<Zeroizing<String>>,
    /// When its activity was last written, and what is counted since.
    beat_at: Millis,
    frames_owed: u32,
    /// The live address last written.
    url: Option<String>,
    /// The number of its last frame.
    seq: u64,
    /// A session's whole live view (a cloud browser's, a Run Cloud
    /// simulator's signed viewer), its query kept (a bearer credential for
    /// the viewer): never written anywhere, wiped as its stop begins.
    live_view_url: Option<Zeroizing<String>>,
    /// That live view's number: it grows with each change, seeded from the
    /// hub's clock so it never goes back after a restart.
    live_view_seq: u64,
    /// When its live view was last asked for again
    /// ([`Sessions::refresh_live_view_url`]), and whether an ask is out.
    refresh_at: Option<Millis>,
    refreshing: bool,
    /// When a machine last looked this cloud browser's live view up
    /// ([`Sessions::needs_agent_browser_live_view`]), and how many times in
    /// a row it found none.
    looked_up_at: Option<Millis>,
    not_found: u32,
    /// A cloud sandbox's screen alone, from here on. Held for reading by
    /// each input of the agent's while it is done, for writing as control
    /// changes hands: so none is under way once a person has the screen.
    turn: Arc<tokio::sync::RwLock<()>>,
    /// How many changes of control waited enough for what is under way, and
    /// wait still ([`Cutting`]): while any does, what holds `turn` is cut off.
    /// A state and no signal, so it is never missed, whenever it is looked at.
    cut: Arc<tokio::sync::watch::Sender<usize>>,
    /// Tells the screen's VNC connections to end; its sender dropped (the
    /// session forgotten) ends them too.
    ending: tokio::sync::watch::Sender<u64>,
    /// How many VNC connections it has, and when a person was last seen at
    /// it.
    viewers: usize,
    there_at: Option<Millis>,
    /// A person drives it by the provider's own word, not through the hub:
    /// theirs to give back, so it is looked at, never renewed nor taken.
    elsewhere: bool,
    /// The provider said it never holds its agent back itself: a takeover
    /// there is nothing to renew.
    unpausable: bool,
    /// The addresses of its viewer were to end as it was handed back, and the
    /// provider did not end them: one that takes input may live. Asked again
    /// on each look until it does.
    revoke_owed: bool,
}

/// A change of control that waited long enough: what holds the screen's turn
/// is cut off while this is held.
struct Cutting(Arc<tokio::sync::watch::Sender<usize>>);

impl Cutting {
    fn new(cut: Arc<tokio::sync::watch::Sender<usize>>) -> Cutting {
        cut.send_modify(|n| *n += 1);
        Cutting(cut)
    }
}

/// Waits until a change of control waits on whoever holds the turn, or the
/// session is forgotten.
async fn cut_off(cut: &mut tokio::sync::watch::Receiver<usize>) {
    let _ = cut.wait_for(|waiting| *waiting > 0).await;
}

impl Drop for Cutting {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n = n.saturating_sub(1));
    }
}

/// How many times in a row a cloud browser's live view is looked up for the
/// asking; not found by then (a restricted key is never told one), once
/// every [`LOOKUP_EVERY_MS`].
const LOOKUPS_AT_ONCE: u32 = 3;
/// How long a live view that is held, or was not found, is left before a
/// run looks it up again.
pub const LOOKUP_EVERY_MS: i64 = 60_000;

/// A running session's key: its integration, thread and provider id.
type SessionKey = (String, Option<ThreadId>, String);

/// What the supervisor is told by the record as it changes.
#[derive(Clone, Debug, PartialEq)]
enum Hint {
    /// A thread ended this way: its sessions (its metered ones alone,
    /// unless it was archived) are stopped.
    Thread(ThreadId, IntegrationSessionStopReason),
    /// The member stopped this session.
    Stop(IntegrationSessionId),
    /// Something changed that a pass should look at.
    Look,
}

/// A session that started, as [`Sessions::started`] keeps it.
pub struct Started<'a> {
    pub kind: IntegrationSessionKind,
    pub integration: &'a str,
    pub thread: Option<&'a ThreadId>,
    pub project: Option<ProjectId>,
    pub profile: Option<IntegrationProfileId>,
    pub node: Option<NodeId>,
    pub provider_id: &'a str,
    pub label: &'a str,
    pub live_url: Option<&'a str>,
    pub expires_at: Option<Millis>,
}

/// Reads a picture a run saved on a machine ([`Sessions::agent_browser_ran`]:
/// Agent Browser's `screenshot` writes a file): its type and base64, when
/// it is a picture within `most` bytes. Mocked in tests; the hub's own is
/// [`HubFiles`].
pub trait SavedPictures: Send + Sync + 'static {
    fn read<'a>(&'a self, node: &'a NodeId, thread: &'a ThreadId, path: &'a str, most: u64) -> BoxFuture<'a, Result<Option<(String, String)>, String>>;
}

/// A remote-MCP call answered, waiting its turn to be read
/// ([`Sessions::run_cloud_enqueue`], [`Sessions::browser_use_cloud_enqueue`]).
struct RunCloudCall {
    thread: ThreadId,
    plan: crate::mcp_proxy::RemotePlan,
    message: Value,
    answer: Value,
    /// A Run Cloud simulator's signed viewer, taken from the answer before
    /// its `_meta` was stripped ([`crate::mcp_proxy::run_cloud_viewer_in`]).
    live_url: Option<Zeroizing<String>>,
}

/// Asks a session's provider how it stands, for its live view again: a Run
/// Cloud simulator's `get_simulator` through the hub's remote-MCP engine,
/// its answer and the signed viewer taken from its `_meta`. Mocked in
/// tests; the hub's own is [`HubTeardown`].
pub trait LiveViewSource: Send + Sync + 'static {
    fn get_simulator<'a>(&'a self, session: &'a IntegrationSessionRow, plan: Option<crate::mcp_proxy::RemotePlan>) -> BoxFuture<'a, LiveViewAsked>;
}

/// What [`LiveViewSource::get_simulator`] gives: the provider's answer and
/// the signed viewer its `_meta` carried, or why it could not be asked.
pub type LiveViewAsked = Result<(Value, Option<Zeroizing<String>>), String>;

/// A cloud sandbox's screen at its provider: control given, and addresses of
/// its viewer made and ended. Mocked in tests; the hub's own is
/// [`HubTeardown`].
pub trait ScreenProvider: Send + Sync + 'static {
    /// Gives the screen to `to`; a person's, given again, is renewed.
    fn control<'a>(&'a self, session: &'a IntegrationSessionRow, to: ScreenController) -> BoxFuture<'a, Result<ScreenControl, String>>;
    /// Who drives it now, nothing changed.
    fn look<'a>(&'a self, session: &'a IntegrationSessionRow) -> BoxFuture<'a, Result<ScreenControl, String>>;
    /// An address of the provider's viewer, taking input only where not
    /// `view_only`.
    fn stream<'a>(&'a self, session: &'a IntegrationSessionRow, view_only: bool) -> BoxFuture<'a, Result<Zeroizing<String>, String>>;
    /// Ends every such address made.
    fn revoke<'a>(&'a self, session: &'a IntegrationSessionRow) -> BoxFuture<'a, Result<(), String>>;
    /// Destroys what sandboxes made for a screen no screen has.
    fn let_go_unused<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// A cloud sandbox's screen to keep a session of ([`Sessions::screen_opened`]).
pub struct ScreenOpened<'a> {
    pub kind: IntegrationSessionKind,
    pub thread: &'a ThreadId,
    pub provider: &'a SandboxProviderId,
    pub sandbox: &'a str,
    pub label: &'a str,
    pub os: SandboxOs,
    /// Made for this screen, and destroyed with it.
    pub made: bool,
    /// When the sandbox's own time runs out, where that is known.
    pub expires_at: Option<Millis>,
}

/// What is said of a running screen again ([`Sessions::screen_said`]): each
/// left out is kept as it was.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenSaid {
    pub os: Option<SandboxOs>,
    pub mode: Option<LiveStreamMode>,
    pub size: Option<(u32, u32)>,
    pub controller: Option<ScreenController>,
    pub made: Option<bool>,
}

/// Why the agent's input to a screen was not sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputRefused {
    /// A person drives it.
    HumanInControl,
    /// It runs no more.
    Ended,
    /// A person took over while it was being done: it may have been.
    CutOff,
}

/// Why a screen was not started again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartRefused {
    /// A person drives it, or takes it over now: it is left as they have it.
    HumanInControl,
    /// It runs no more.
    Ended,
    Failed(String),
}

/// Why a screen's VNC was not opened here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoSeat {
    /// No such session, or none of a screen's.
    NotFound,
    /// It ended, or its stop has begun.
    Ended,
    /// It is shown another way.
    NotVnc,
}

/// One VNC connection's place at a screen ([`Sessions::viewer`]): the person
/// is there while any is held.
pub struct ViewerSeat {
    sessions: Arc<Sessions>,
    id: IntegrationSessionId,
    ending: tokio::sync::watch::Receiver<u64>,
}

impl ViewerSeat {
    /// Waits until the connection is to end: the session's stop began, or it
    /// is shown another way.
    pub async fn over(&mut self) {
        let _ = self.ending.changed().await;
    }
}

impl Drop for ViewerSeat {
    fn drop(&mut self) {
        let now = self.sessions.clock.now();
        if let Some(live) = self.sessions.live().get_mut(&self.id) {
            live.viewers = live.viewers.saturating_sub(1);
            live.there_at = Some(now);
        }
    }
}

/// How long a session's live view is not asked for again, whoever asks.
pub const LIVE_VIEW_REFRESH_EVERY_MS: Millis = 15_000;

/// How an ask for a session's live view again went
/// ([`Sessions::refresh_live_view_url`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveViewRefresh {
    /// A fresh viewer: held and sent to the screens.
    Renewed,
    /// Asked, and nothing new came.
    Unchanged,
    /// Asked within the last [`LIVE_VIEW_REFRESH_EVERY_MS`], or an ask is
    /// out: not asked again.
    Paced,
    /// The provider says it ended: kept stopped, its view wiped.
    Ended,
    /// Not a session whose view is asked for (not Run Cloud's, not
    /// running), or the provider could not be asked.
    NotAsked,
}

/// Lets go of a session's ask for its live view however it ends.
struct OneRefresh<'a> {
    sessions: &'a Sessions,
    id: IntegrationSessionId,
}

impl Drop for OneRefresh<'_> {
    fn drop(&mut self) {
        if let Some(live) = self.sessions.live().get_mut(&self.id) {
            live.refreshing = false;
        }
    }
}

/// The hub's metered sessions: their rows written as they start, run and
/// stop, their frames held, and the supervisor that reaps them.
pub struct Sessions {
    record: Record,
    lines: crate::clients::Lines,
    clock: Arc<dyn Clock>,
    config: SessionConfig,
    frames: Mutex<FrameStore>,
    live: Mutex<HashMap<IntegrationSessionId, Live>>,
    /// Running sessions by their integration, thread and provider id.
    index: Mutex<HashMap<SessionKey, IntegrationSessionId>>,
    /// Stops under way, one per session.
    stopping: Mutex<HashSet<IntegrationSessionId>>,
    /// Stops to try again: how many were tried, and not before when.
    retries: Mutex<HashMap<IntegrationSessionId, Retry>>,
    teardown: OnceLock<Arc<dyn SessionTeardown>>,
    pictures: OnceLock<Arc<dyn SavedPictures>>,
    live_source: OnceLock<Arc<dyn LiveViewSource>>,
    screens: OnceLock<Arc<dyn ScreenProvider>>,
    run_cloud: OnceLock<tokio::sync::mpsc::UnboundedSender<RunCloudCall>>,
    browser_use_cloud: OnceLock<tokio::sync::mpsc::UnboundedSender<RunCloudCall>>,
    /// One screen's session is opened at a time: two starts of one sandbox
    /// are one session.
    opening: tokio::sync::Mutex<()>,
    /// When sandboxes left behind by their screens were last looked for; held
    /// while they are let go of.
    left_looked: tokio::sync::Mutex<Option<Millis>>,
    hints: Mutex<Vec<Hint>>,
    woken: tokio::sync::Notify,
    ids: Mutex<IdGen>,
    next: AtomicU64,
    /// Tests' own count of the live views sent to the screens.
    #[cfg(test)]
    sent_views: Mutex<Vec<IntegrationSessionLiveUrlEvent>>,
    /// The sessions whose held pictures the lines were told to let go of.
    #[cfg(test)]
    ended_screens: Mutex<Vec<IntegrationSessionId>>,
}

/// A stop that did not go through: how many tries, not before when, and
/// since when.
#[derive(Clone, Copy, Debug)]
struct Retry {
    tries: u32,
    next_at: Millis,
    since: Millis,
}

/// A new session's live view, held before its row is written
/// ([`Sessions::started_with_view`]): let go, and wiped, unless the row was
/// kept.
struct SeededView<'a> {
    sessions: &'a Sessions,
    id: IntegrationSessionId,
    kept: bool,
}

impl Drop for SeededView<'_> {
    fn drop(&mut self) {
        if !self.kept {
            // Wiped as it drops ([`Zeroizing`]).
            self.sessions.live().remove(&self.id);
        }
    }
}

/// Whether a running cloud sandbox's screen is a person's now.
fn human_has(row: &IntegrationSessionRow) -> bool {
    row.state == IntegrationSessionState::Active && row.kind.sandbox_screen() && row.controller == Some(ScreenController::Human)
}

/// Holds a session's one stop under way; let go as it ends.
struct OneStop<'a> {
    sessions: &'a Sessions,
    id: IntegrationSessionId,
}

impl Drop for OneStop<'_> {
    fn drop(&mut self) {
        self.sessions.stopping.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.id);
    }
}

/// Wipes every vault's token when the supervisor ends: a move's demotion
/// aborts it, and a copy that no longer leads holds none.
struct WipeOnEnd(Arc<Sessions>);

impl Drop for WipeOnEnd {
    fn drop(&mut self) {
        self.0.wipe_secrets();
    }
}

impl Sessions {
    pub fn new(record: Record, lines: crate::clients::Lines, clock: Arc<dyn Clock>, config: SessionConfig) -> Arc<Sessions> {
        Arc::new(Sessions {
            record,
            lines,
            clock,
            config,
            frames: Mutex::default(),
            live: Mutex::default(),
            index: Mutex::default(),
            stopping: Mutex::default(),
            retries: Mutex::default(),
            teardown: OnceLock::new(),
            pictures: OnceLock::new(),
            live_source: OnceLock::new(),
            screens: OnceLock::new(),
            run_cloud: OnceLock::new(),
            browser_use_cloud: OnceLock::new(),
            opening: tokio::sync::Mutex::default(),
            left_looked: tokio::sync::Mutex::default(),
            hints: Mutex::default(),
            woken: tokio::sync::Notify::new(),
            ids: Mutex::new(IdGen::new()),
            next: AtomicU64::new(0),
            #[cfg(test)]
            sent_views: Mutex::default(),
            #[cfg(test)]
            ended_screens: Mutex::default(),
        })
    }

    /// What stops a session at its provider. The first one set stays.
    pub fn set_teardown(&self, teardown: Arc<dyn SessionTeardown>) {
        let _ = self.teardown.set(teardown);
    }

    /// What reads a screenshot a run saved on its machine. The first one
    /// set stays.
    pub fn set_pictures(&self, pictures: Arc<dyn SavedPictures>) {
        let _ = self.pictures.set(pictures);
    }

    /// What asks a session's provider for its live view again. The first
    /// one set stays.
    pub fn set_live_source(&self, source: Arc<dyn LiveViewSource>) {
        let _ = self.live_source.set(source);
    }

    /// What gives a cloud sandbox's screen to a person and back. The first
    /// one set stays.
    pub fn set_screens(&self, screens: Arc<dyn ScreenProvider>) {
        let _ = self.screens.set(screens);
    }

    pub fn config(&self) -> &SessionConfig {
        &self.config
    }

    fn command_id(&self, what: &str, session: &IntegrationSessionId) -> String {
        format!("ise-{what}-{session}-{}-{}", self.clock.now(), self.next.fetch_add(1, Ordering::Relaxed) + 1)
    }

    fn new_id(&self) -> IntegrationSessionId {
        self.ids.lock().unwrap_or_else(PoisonError::into_inner).id(self.clock.now())
    }

    fn live(&self) -> std::sync::MutexGuard<'_, HashMap<IntegrationSessionId, Live>> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn index(&self) -> std::sync::MutexGuard<'_, HashMap<SessionKey, IntegrationSessionId>> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn row(&self, id: &IntegrationSessionId) -> Option<IntegrationSessionRow> {
        let id = id.clone();
        self.record.read(move |store| store.find::<IntegrationSessionRow>(id.as_str())).await.ok().flatten()
    }

    /// The sessions still running or owing a stop, read through the
    /// record's index on their state: never an ended one.
    async fn rows(&self) -> Vec<IntegrationSessionRow> {
        match self.record.read(|store| store.live_integration_sessions()).await {
            Ok(rows) => rows,
            Err(err) => {
                eprintln!("pill-hub: the integration sessions were not read: {err}");
                Vec::new()
            }
        }
    }

    /// A session's last frames, oldest first: `limit` of them, at most
    /// [`INTEGRATION_SESSION_FRAMES_MOST`], and its newest that fit
    /// [`SessionConfig::reply_bytes`] (always one).
    pub fn frames(&self, session: &IntegrationSessionId, limit: Option<u16>) -> Vec<IntegrationPipFrameEvent> {
        let limit = limit.unwrap_or(INTEGRATION_SESSION_FRAMES_MOST).clamp(1, INTEGRATION_SESSION_FRAMES_MOST);
        let held = self.frames.lock().unwrap_or_else(PoisonError::into_inner).last(session, usize::from(limit));
        let mut bytes = 0usize;
        let mut kept: Vec<IntegrationPipFrameEvent> = Vec::new();
        for frame in held.into_iter().rev() {
            bytes += frame.data_base64.len();
            if !kept.is_empty() && bytes > self.config.reply_bytes {
                break;
            }
            kept.push(frame);
        }
        kept.reverse();
        kept
    }

    /// Bytes of frames held for every session.
    pub fn frame_bytes(&self) -> usize {
        self.frames.lock().unwrap_or_else(PoisonError::into_inner).bytes()
    }

    /// Wipes every vault's token and every cloud browser's live view held
    /// here.
    pub fn wipe_secrets(&self) {
        for live in self.live().values_mut() {
            live.secret.take();
            live.live_view_url.take();
            // A copy that no longer leads carries no screen either.
            live.ending.send_modify(|n| *n += 1);
        }
    }

    /// A running session's whole live view (a cloud browser's, a Run Cloud
    /// simulator's signed viewer), and its number: from the hub's memory
    /// alone. None once its stop has begun.
    pub fn live_view_url(&self, session: &IntegrationSessionId) -> Option<(u64, String)> {
        if self.stopping_now(session) {
            return None;
        }
        let live = self.live();
        let held = live.get(session)?;
        held.live_view_url.as_ref().map(|url| (held.live_view_seq, url.as_str().to_owned()))
    }

    /// Whether [`Sessions::live_view_url`] gives one, no copy of it made.
    pub fn has_live_view(&self, session: &IntegrationSessionId) -> bool {
        !self.stopping_now(session) && self.live().get(session).is_some_and(|held| held.live_view_url.is_some())
    }

    /// A session's live view (a cloud browser's, a Run Cloud simulator's
    /// signed viewer) as it arrives or changes: held in memory alone
    /// ([`pill_proto::live_embed_url`]: its query kept) and sent to the screens that
    /// have its thread open. Never for one no longer running. Whether it
    /// changed.
    ///
    /// Held to the session's own provider: a Run Cloud simulator takes Run
    /// Cloud's signed viewer alone, a cloud browser Browser Use's viewer
    /// alone, a vault none. A page a cloud browser reads can never pass off
    /// a simulator's viewer (one an attacker holds) as the browser's.
    async fn live_view(&self, row: &IntegrationSessionRow, raw: Option<&str>) -> bool {
        let Some(url) = raw.and_then(|raw| viewer_of(row.kind, raw)) else { return false };
        // `row` was read before whatever was waited on since: one that ended
        // meanwhile is never given a live view again.
        if !self.still_active(&row.id).await {
            return false;
        }
        let Some(seq) = self.hold_view(&row.id, &url) else { return false };
        self.send_view(&row.id, row.thread_id.as_ref(), seq, url.as_str().to_owned());
        true
    }

    /// Holds a session's live view, in memory alone: its new number, or
    /// none for the one held already.
    fn hold_view(&self, id: &IntegrationSessionId, url: &Zeroizing<String>) -> Option<u64> {
        let mut live = self.live();
        let entry = live.entry(id.clone()).or_default();
        if entry.live_view_url.as_ref() == Some(url) {
            return None;
        }
        // Seeded from the clock, so a hub started anew never counts under
        // what a screen heard from it before.
        let now = u64::try_from(self.clock.now()).unwrap_or(0);
        entry.live_view_seq = entry.live_view_seq.saturating_add(1).max(now);
        entry.live_view_url = Some(url.clone());
        Some(entry.live_view_seq)
    }

    /// Sends a session's live view to the screens that have its thread open.
    fn send_view(&self, id: &IntegrationSessionId, thread: Option<&ThreadId>, seq: u64, live_url: String) {
        let event = IntegrationSessionLiveUrlEvent { session_id: id.clone(), thread_id: thread.cloned(), seq, live_url };
        self.lines.integration_session_live_url(&event);
        #[cfg(test)]
        self.sent_views.lock().unwrap_or_else(PoisonError::into_inner).push(event.clone());
        // The copy sent is wiped as it drops.
        drop(Zeroizing::new(event.live_url));
    }

    /// Whether a session runs now, as its row says, and its stop has not
    /// begun.
    async fn still_active(&self, id: &IntegrationSessionId) -> bool {
        self.row(id).await.is_some_and(|row| row.state == IntegrationSessionState::Active) && !self.stopping_now(id)
    }

    /// What the lines hold back of a session's picture goes.
    fn end_screen(&self, id: &IntegrationSessionId) {
        self.lines.integration_screen_ended(id);
        #[cfg(test)]
        self.ended_screens.lock().unwrap_or_else(PoisonError::into_inner).push(id.clone());
    }

    fn wipe_live_view(&self, id: &IntegrationSessionId) {
        if let Some(live) = self.live().get_mut(id) {
            live.live_view_url.take();
            live.ending.send_modify(|n| *n += 1);
        }
    }

    fn wipe_secret(&self, id: &IntegrationSessionId) {
        if let Some(live) = self.live().get_mut(id) {
            live.secret.take();
        }
    }

    fn wipe_vault(&self, integration: &str) {
        for live in self.live().values_mut().filter(|live| live.vault.as_deref() == Some(integration)) {
            live.secret.take();
        }
    }

    // ------------------------------------------------------------ started

    /// Keeps a session the hub saw start: its row (or, for one still
    /// running, its activity), with the thread's project. Its id. One
    /// whose row no longer runs (stopping, failed, ended) is never
    /// written into again: the new one gets an id of its own.
    pub async fn started(&self, started: Started<'_>) -> Result<IntegrationSessionId, String> {
        self.started_with_view(started, None).await
    }

    /// [`Sessions::started`], with the session's whole live view (`view`,
    /// held to its own provider: [`viewer_of`]) where its start gave one. A
    /// new session's is held before its row is written, so a screen that
    /// reads the session the moment it hears of its row is given it, and
    /// sent once the row is kept. One still running already has its row:
    /// its view is [`Sessions::live_view`]'s to change.
    async fn started_with_view(&self, started: Started<'_>, view: Option<&str>) -> Result<IntegrationSessionId, String> {
        let Started { kind, integration, thread, project, profile, node, provider_id, label, live_url, expires_at } = started;
        let provider = provider_session_id(provider_id);
        let key = (integration.to_owned(), thread.cloned(), provider.clone());
        let indexed = self.index().get(&key).cloned();
        let known = match indexed {
            // An Agent Browser session's name is its machine's and its
            // profile's own: the same name elsewhere is another browser.
            _ if integration == AGENT_BROWSER => match (thread, &node) {
                (Some(thread), Some(host)) => self.held_browser(thread, profile.as_ref(), host, &provider, indexed).await.map(|row| row.id),
                _ => None,
            },
            Some(id) => self.row(&id).await.filter(|row| row.state == IntegrationSessionState::Active).map(|row| row.id),
            None if !provider.is_empty() => self.find(integration, thread, &provider).await.map(|row| row.id),
            None => None,
        };
        let id = known.clone().unwrap_or_else(|| self.new_id());
        let project: Option<ProjectId> = match (project, thread) {
            (Some(project), _) => Some(project),
            (None, Some(thread)) => {
                let of = thread.clone();
                self.record.read(move |store| Ok(store.find::<Thread>(of.as_str())?.and_then(|t| t.project))).await.ok().flatten()
            }
            (None, None) => None,
        };
        let (idle_ttl_ms, hard_ttl_ms) = self.config.limits(kind);
        let expires_at = if kind.metered() { Some(expires_at.unwrap_or_else(|| self.clock.now().saturating_add(i64::try_from(hard_ttl_ms).unwrap_or(i64::MAX)))) } else { expires_at };
        let upsert = IntegrationSessionUpsert {
            session_id: id.clone(),
            kind,
            integration_id: integration.to_owned(),
            profile_id: profile,
            thread_id: thread.cloned(),
            project_id: project,
            node_id: node,
            provider_session_id: provider.clone(),
            label: label.to_owned(),
            live_url: live_url.map(str::to_owned),
            idle_ttl_ms: Some(idle_ttl_ms),
            expires_at,
            sandbox_os: None,
            live_stream_mode: None,
            width: None,
            height: None,
            controller: None,
            agent_paused: None,
            sandbox_provider: None,
            sandbox_made: None,
        };
        let mut seeded = view.filter(|_| known.is_none()).and_then(|raw| viewer_of(kind, raw)).map(|url| {
            self.hold_view(&id, &url);
            SeededView { sessions: self, id: id.clone(), kept: false }
        });
        self.record.hub(self.command_id("upsert", &id), Command::HubIntegrationSessionUpsert(upsert)).await.map_err(|err| err.to_string())?;
        if !provider.is_empty() {
            self.index().insert(key, id.clone());
        }
        if let Some(seeded) = seeded.as_mut() {
            seeded.kept = true;
            // None once a stop has begun, or the session was let go, since
            // its row was written: never sent then.
            if let Some((seq, url)) = self.live_view_url(&id) {
                self.send_view(&id, thread, seq, url);
            }
        }
        let now = self.clock.now();
        let mut live = self.live();
        let entry = live.entry(id.clone()).or_default();
        if known.is_none() {
            entry.beat_at = now;
            entry.url = live_url.and_then(https_url);
        }
        Ok(id)
    }

    /// A running session of `integration` with this provider id, of
    /// `thread`, as the record keeps it.
    async fn find(&self, integration: &str, thread: Option<&ThreadId>, provider: &str) -> Option<IntegrationSessionRow> {
        let rows = self.rows().await;
        rows.into_iter().find(|row| row.state == IntegrationSessionState::Active && row.integration_id == integration && row.provider_session_id == provider && row.thread_id.as_ref() == thread)
    }

    /// The running sessions of `integration` of `thread`.
    async fn active_of(&self, integration: &str, thread: &ThreadId) -> Vec<IntegrationSessionRow> {
        self.rows().await.into_iter().filter(|row| row.state == IntegrationSessionState::Active && row.integration_id == integration && row.thread_id.as_ref() == Some(thread)).collect()
    }

    /// Something was done with a session: written at most every
    /// [`HEARTBEAT_EVERY_MS`], with the frames counted since; at once only
    /// for a live address it did not have.
    pub async fn touched(&self, id: &IntegrationSessionId, frames: u32, live_url: Option<&str>) {
        let now = self.clock.now();
        let url = live_url.and_then(https_url);
        let (owed, url) = {
            let mut live = self.live();
            let entry = live.entry(id.clone()).or_default();
            entry.frames_owed = entry.frames_owed.saturating_add(frames);
            let new_url = url.filter(|url| entry.url.as_ref() != Some(url));
            if new_url.is_none() && now.saturating_sub(entry.beat_at) < HEARTBEAT_EVERY_MS {
                return;
            }
            entry.beat_at = now;
            if let Some(url) = &new_url {
                entry.url = Some(url.clone());
            }
            (std::mem::take(&mut entry.frames_owed), new_url)
        };
        let beat = IntegrationSessionHeartbeat { session_id: id.clone(), frames: owed, live_url: url };
        if let Err(err) = self.record.hub(self.command_id("beat", id), Command::HubIntegrationSessionHeartbeat(beat)).await {
            eprintln!("pill-hub: an integration session's activity was not kept: {err}");
        }
    }

    /// A frame of a session: held, sent to the screens that have its thread
    /// open, and counted as its activity. Whether it was a picture that
    /// could be sent.
    pub async fn frame(&self, session: &IntegrationSessionRow, mime: &str, data_base64: &str, action: Option<&str>, url: Option<&str>) -> bool {
        let seq = {
            let mut live = self.live();
            let entry = live.entry(session.id.clone()).or_default();
            entry.seq = entry.seq.max(u64::from(session.frame_count)) + 1;
            entry.seq
        };
        let Some(frame) = frame_of(session, seq, self.clock.now(), mime, data_base64, action, url) else { return false };
        self.frames.lock().unwrap_or_else(PoisonError::into_inner).push(frame.clone());
        self.lines.integration_pip(&frame);
        self.touched(&session.id, 1, None).await;
        // Its stop began while the picture was taken: as if it never came.
        if !self.still_active(&session.id).await {
            self.end_screen(&session.id);
        }
        true
    }

    /// A session its agent or its provider stopped itself: kept stopped,
    /// with nothing more to stop.
    pub async fn ended_by_agent(&self, id: &IntegrationSessionId, reason: IntegrationSessionStopReason) {
        let Some(_one) = self.one_stop(id) else { return };
        self.unindex(id);
        let end = IntegrationSessionEnd { session_id: id.clone(), state: IntegrationSessionState::Stopped, reason: Some(reason), error: None };
        if let Err(err) = self.record.hub(self.command_id("ended", id), Command::HubIntegrationSessionStop(end)).await {
            eprintln!("pill-hub: an integration session's end was not kept: {err}");
        }
        self.forget(id);
    }

    /// Lets go of what the hub held of an ended session: its token wiped,
    /// its plan, its index entry and its frames (the strip of a stopped
    /// session is not kept), those held back from a slow line too.
    fn forget(&self, id: &IntegrationSessionId) {
        if let Some(mut live) = self.live().remove(id) {
            // Wiped as it drops ([`Zeroizing`]).
            live.secret.take();
            live.live_view_url.take();
        }
        self.unindex(id);
        self.retries.lock().unwrap_or_else(PoisonError::into_inner).remove(id);
        self.frames.lock().unwrap_or_else(PoisonError::into_inner).forget(id);
        self.end_screen(id);
    }

    /// A session no longer found by its provider's id: its stop has begun,
    /// and a new one of the same id is a new session.
    fn unindex(&self, id: &IntegrationSessionId) {
        self.index().retain(|_, of| of != id);
    }

    fn one_stop(&self, id: &IntegrationSessionId) -> Option<OneStop<'_>> {
        self.stopping.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone()).then(|| OneStop { sessions: self, id: id.clone() })
    }

    /// Whether a stop of this session is under way.
    pub fn stopping_now(&self, id: &IntegrationSessionId) -> bool {
        self.stopping.lock().unwrap_or_else(PoisonError::into_inner).contains(id)
    }

    /// A stop to try again later: not before the wait its tries so far
    /// earned, from [`SessionConfig::retry_later_ms`] doubling to
    /// [`SessionConfig::retry_cap_ms`].
    fn try_later(&self, id: &IntegrationSessionId) {
        let now = self.clock.now();
        let mut retries = self.retries.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = retries.entry(id.clone()).or_insert(Retry { tries: 0, next_at: now, since: now });
        entry.tries = entry.tries.saturating_add(1);
        let wait = self.config.retry_later_ms.saturating_mul(1u64 << entry.tries.saturating_sub(1).min(20)).min(self.config.retry_cap_ms);
        entry.next_at = now.saturating_add(i64::try_from(wait).unwrap_or(i64::MAX));
    }

    /// Whether the reaper has tried a stop all it may by itself
    /// ([`AUTO_RETRIES_MOST`] times, or for [`AUTO_RETRY_FOR_MS`]).
    fn retries_spent(&self, id: &IntegrationSessionId, now: Millis) -> bool {
        self.retries.lock().unwrap_or_else(PoisonError::into_inner).get(id).is_some_and(|retry| retry.tries >= AUTO_RETRIES_MOST || now.saturating_sub(retry.since) >= AUTO_RETRY_FOR_MS)
    }

    /// Whether a stop that did not go through may be tried again by the
    /// reaper now: its wait over, its tries not spent.
    fn retry_due(&self, id: &IntegrationSessionId, now: Millis) -> bool {
        !self.retries_spent(id, now) && self.retries.lock().unwrap_or_else(PoisonError::into_inner).get(id).is_none_or(|retry| now >= retry.next_at)
    }

    /// Whether a stop of this session already failed in this hub's life.
    fn failed_before(&self, id: &IntegrationSessionId) -> bool {
        self.retries.lock().unwrap_or_else(PoisonError::into_inner).get(id).is_some_and(|retry| retry.tries > 0)
    }

    // --------------------------------------------------------- the reaper

    /// Stops a session at its provider, once at a time: `stopping`, then
    /// `stopped` (asked) or `reaped` (the hub's own). A provider away or out
    /// of reach leaves it `stopping`, tried again later; one that refused
    /// after [`TEARDOWN_TRIES`] makes it `teardown_failed`, tried again later
    /// too. A vault is locked in the record whatever its machine says.
    pub async fn finish(&self, id: IntegrationSessionId, reason: IntegrationSessionStopReason) {
        self.finish_as(id, reason, false).await;
    }

    /// [`Sessions::finish`] for the member's own Stop (`asked`): one whose
    /// stop failed before and fails again ends `stopped` with what its
    /// provider said, never back to `teardown_failed`: the member said it
    /// is over.
    pub async fn finish_asked(&self, id: IntegrationSessionId) {
        self.finish_as(id, IntegrationSessionStopReason::Manual, true).await;
    }

    async fn finish_as(&self, id: IntegrationSessionId, reason: IntegrationSessionStopReason, asked: bool) {
        let Some(_one) = self.one_stop(&id) else { return };
        let Some(row) = self.row(&id).await else { return };
        if row.state.ended() {
            self.forget(&id);
            return;
        }
        // From here, a new start of the same provider id is a new session,
        // and its live view and its pictures are shown no more.
        self.unindex(&id);
        self.wipe_live_view(&id);
        self.end_screen(&id);
        let reason = match row.state {
            IntegrationSessionState::Stopping | IntegrationSessionState::TeardownFailed => row.stop_reason.unwrap_or(reason),
            IntegrationSessionState::Active | IntegrationSessionState::Stopped | IntegrationSessionState::Reaped => reason,
        };
        if row.state != IntegrationSessionState::Stopping {
            let begin = IntegrationSessionEnd { session_id: id.clone(), state: IntegrationSessionState::Stopping, reason: Some(reason), error: None };
            if let Err(err) = self.record.hub(self.command_id("stopping", &id), Command::HubIntegrationSessionStop(begin)).await {
                eprintln!("pill-hub: an integration session's stop was not begun: {err}");
                return;
            }
        }
        let vault = row.kind == IntegrationSessionKind::VaultUnlock;
        // The member's Stop of one whose stop failed before (its error kept
        // by the record as it was asked, or failed in this hub's life).
        let gives_up = asked && (row.error.is_some() || self.failed_before(&id));
        // A vault's token goes first, whatever comes after.
        if vault {
            self.wipe_secret(&id);
        }
        let outcome = match self.tear_down(&row).await {
            // The machine that held it is gone: a member's Stop ends it
            // cleanly, as nothing is left to stop it with.
            Err(said) if unreachable_for_good(&said) && reason == IntegrationSessionStopReason::Manual => Ok(Teardown::AlreadyGone),
            other => other,
        };
        let lock = |session: Option<IntegrationSessionId>| Command::HubIntegrationVaultLock(IntegrationVaultLock { integration_id: row.integration_id.clone(), session_id: session, reason: Some(reason) });
        let done = match outcome {
            Ok(_) if vault => lock(Some(id.clone())),
            Ok(_) => {
                let state = if reason.reaps() { IntegrationSessionState::Reaped } else { IntegrationSessionState::Stopped };
                Command::HubIntegrationSessionStop(IntegrationSessionEnd { session_id: id.clone(), state, reason: Some(reason), error: None })
            }
            Err(said) => {
                // Locked in the record all the same: nothing reads it open.
                if vault {
                    if let Err(err) = self.record.hub(self.command_id("lock", &id), lock(None)).await {
                        eprintln!("pill-hub: a vault was not locked: {err}");
                    }
                }
                self.try_later(&id);
                if gives_up {
                    // Ended: what its provider last said is kept, scrubbed.
                    Command::HubIntegrationSessionStop(IntegrationSessionEnd { session_id: id.clone(), state: IntegrationSessionState::Stopped, reason: Some(reason), error: Some(session_error(&said)) })
                } else if retry_later(&said) && !self.retries_spent(&id, self.clock.now()) {
                    // Still `stopping`: the reaper tries it again when its
                    // machine is back.
                    return;
                } else {
                    Command::HubIntegrationSessionStop(IntegrationSessionEnd { session_id: id.clone(), state: IntegrationSessionState::TeardownFailed, reason: Some(reason), error: Some(session_error(&said)) })
                }
            }
        };
        let ended = !matches!(&done, Command::HubIntegrationSessionStop(end) if end.state == IntegrationSessionState::TeardownFailed);
        if let Err(err) = self.record.hub(self.command_id("end", &id), done).await {
            eprintln!("pill-hub: an integration session's stop was not kept: {err}");
        }
        if ended {
            self.forget(&id);
        }
    }

    /// The stop at its provider, tried [`TEARDOWN_TRIES`] times with a
    /// growing wait. What counts as gone already is the teardown's own to
    /// say ([`Teardown::AlreadyGone`]), from its provider's status: never
    /// read from an error's words here.
    async fn tear_down(&self, row: &IntegrationSessionRow) -> Result<Teardown, String> {
        let Some(teardown) = self.teardown.get().cloned() else { return Err("the hub is still starting".into()) };
        let mut last = String::new();
        for attempt in 0..TEARDOWN_TRIES {
            if attempt > 0 {
                tokio::time::sleep(self.config.retry_base * 2u32.saturating_pow(attempt - 1)).await;
            }
            match teardown.stop(row).await {
                Ok(done) => return Ok(done),
                // Nothing a second try right away changes.
                Err(said) if unreachable_for_good(&said) => return Err(said),
                Err(said) => last = said,
            }
        }
        Err(last)
    }

    /// What is due a stop now, and why: an active session at its limit or
    /// whose thread ended ([`decide`]); one still `stopping` (a restart's,
    /// or one whose provider was out of reach) or `teardown_failed`, once
    /// its wait to be tried again is over. Running ones are indexed again
    /// by their provider's id (after a restart, the index is empty).
    async fn due(&self) -> Vec<(IntegrationSessionId, IntegrationSessionStopReason)> {
        let rows = self.rows().await;
        {
            let mut index = self.index();
            for row in rows.iter().filter(|row| row.state == IntegrationSessionState::Active && !row.provider_session_id.is_empty()) {
                index.entry((row.integration_id.clone(), row.thread_id.clone(), row.provider_session_id.clone())).or_insert_with(|| row.id.clone());
            }
        }
        let threads: Vec<ThreadId> = rows.iter().filter_map(|row| row.thread_id.clone()).collect();
        let states: HashMap<ThreadId, Option<ThreadState>> = match self
            .record
            .read(move |store| {
                let mut found = HashMap::new();
                for thread in threads {
                    let state = store.find::<Thread>(thread.as_str())?.map(|t| t.state);
                    found.insert(thread, state);
                }
                Ok(found)
            })
            .await
        {
            Ok(found) => found,
            Err(err) => {
                eprintln!("pill-hub: the threads of integration sessions were not read: {err}");
                HashMap::new()
            }
        };
        let now = self.clock.now();
        let mut due = Vec::new();
        for row in rows {
            let reason = match row.state {
                IntegrationSessionState::Stopping | IntegrationSessionState::TeardownFailed => {
                    (!self.stopping_now(&row.id) && self.retry_due(&row.id, now)).then(|| row.stop_reason.unwrap_or(IntegrationSessionStopReason::HubRecovery))
                }
                // A thread whose row was not read is left to the next look.
                IntegrationSessionState::Active => match &row.thread_id {
                    Some(thread) => match states.get(thread) {
                        Some(state) => decide(&row, Some(*state), now),
                        None => None,
                    },
                    None => decide(&row, None, now),
                },
                IntegrationSessionState::Stopped | IntegrationSessionState::Reaped => None,
            };
            if let Some(reason) = reason {
                due.push((row.id, reason));
            }
        }
        due
    }

    /// One look now: what is due is stopped, and waited for. For tests and
    /// for a caller that wants it done.
    pub async fn reap_now(&self) -> usize {
        let due = self.due().await;
        let count = due.len();
        futures_util::future::join_all(due.into_iter().map(|(id, reason)| self.finish(id, reason))).await;
        count
    }

    /// Every session still owed a stop as the hub starts (or takes the
    /// lead), stopped, and waited for: [`Sessions::reap_now`].
    pub async fn recover_now(&self) -> usize {
        self.reap_now().await
    }

    /// What the record says that bears on sessions: a thread archived,
    /// removed, crashed or settled, the member's Stop, a vault locked. A
    /// vault's token is wiped here, at once, as its Lock or Stop is kept.
    pub fn hear(&self, events: &[pill_proto::Event]) {
        let mut said = Vec::new();
        for event in events {
            let thread = || event.row.id.parse::<ThreadId>().ok();
            let hint = match event.kind {
                EventKind::ThreadArchived | EventKind::ThreadRemoved => thread().map(|t| Hint::Thread(t, IntegrationSessionStopReason::ThreadArchived)),
                EventKind::TurnEnded if event.detail.get("how").and_then(Value::as_str) == Some("failed") => thread().map(|t| Hint::Thread(t, IntegrationSessionStopReason::ThreadCrashed)),
                EventKind::ThreadSettled => Some(Hint::Look),
                EventKind::IntegrationSessionStopAsked => event.row.id.parse::<IntegrationSessionId>().ok().map(|id| {
                    self.wipe_secret(&id);
                    self.wipe_live_view(&id);
                    Hint::Stop(id)
                }),
                EventKind::IntegrationVaultLocked => {
                    if let Some(id) = event.detail.get("session").and_then(Value::as_str).and_then(|id| id.parse::<IntegrationSessionId>().ok()) {
                        self.wipe_secret(&id);
                    }
                    if let Some(integration) = event.detail.get("integration_id").and_then(Value::as_str) {
                        self.wipe_vault(integration);
                    }
                    None
                }
                _ => None,
            };
            if let Some(hint) = hint {
                said.push(hint);
            }
        }
        if !said.is_empty() {
            self.hints.lock().unwrap_or_else(PoisonError::into_inner).extend(said);
            self.woken.notify_one();
        }
    }

    /// Tells [`Sessions::hear`] what the record says from now on.
    pub fn listen(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.record.subscribe(move |events| {
            if let Some(sessions) = weak.upgrade() {
                sessions.hear(events);
            }
        });
    }

    /// The leader's supervisor: every session owed a stop recovered first,
    /// then a look every tick and as the record says. Its stops end with
    /// it, and every vault's token is wiped, when a demotion aborts it.
    pub fn start(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        self.listen();
        let sessions = self.clone();
        tokio::spawn(async move {
            let _wipe = WipeOnEnd(sessions.clone());
            let under_way = Detached::default();
            sessions.pass(&under_way).await;
            let mut every = tokio::time::interval(sessions.config.tick);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            every.tick().await;
            loop {
                tokio::select! {
                    _ = every.tick() => sessions.pass(&under_way).await,
                    _ = sessions.woken.notified() => sessions.hinted(&under_way).await,
                }
            }
        })
    }

    async fn pass(self: &Arc<Self>, under_way: &Detached) {
        let sessions = self.clone();
        under_way.spawn(async move { sessions.tend_screens().await });
        let sessions = self.clone();
        under_way.spawn(async move { sessions.let_go_unused().await });
        for (id, reason) in self.due().await {
            if self.stopping_now(&id) {
                continue;
            }
            let sessions = self.clone();
            under_way.spawn(async move { sessions.finish(id, reason).await });
        }
    }

    /// Has what was made for a screen and none has destroyed, once at a time
    /// and at most every [`LEFT_LOOK_MS`].
    async fn let_go_unused(&self) {
        let (Some(screens), Ok(mut looked)) = (self.screens.get().cloned(), self.left_looked.try_lock()) else { return };
        let now = self.clock.now();
        if looked.is_some_and(|at| now.saturating_sub(at).unsigned_abs() < LEFT_LOOK_MS.unsigned_abs()) {
            return;
        }
        *looked = Some(now);
        screens.let_go_unused().await;
    }

    async fn hinted(self: &Arc<Self>, under_way: &Detached) {
        let hints: Vec<Hint> = std::mem::take(&mut *self.hints.lock().unwrap_or_else(PoisonError::into_inner));
        let mut look = false;
        for hint in hints {
            match hint {
                Hint::Stop(id) => {
                    let sessions = self.clone();
                    under_way.spawn(async move { sessions.finish_asked(id).await });
                }
                Hint::Thread(thread, reason) => {
                    for row in self.rows().await.into_iter().filter(|row| row.state == IntegrationSessionState::Active && row.thread_id.as_ref() == Some(&thread)) {
                        // A failed turn stops what is billed; an archive,
                        // everything, a vault too.
                        if reason != IntegrationSessionStopReason::ThreadArchived && !row.kind.metered() {
                            continue;
                        }
                        // Nor one a person drives: it is let go of as any
                        // other once they hand it back.
                        if reason == IntegrationSessionStopReason::ThreadCrashed && human_has(&row) {
                            continue;
                        }
                        let sessions = self.clone();
                        under_way.spawn(async move { sessions.finish(row.id, reason).await });
                    }
                }
                Hint::Look => look = true,
            }
        }
        if look {
            self.pass(under_way).await;
        }
    }

    /// What the record says now, handled at once and waited for: for tests.
    pub async fn hinted_now(self: &Arc<Self>) {
        let under_way = Detached::default();
        self.hinted(&under_way).await;
        while !under_way.is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    // --------------------------------------------- cloud sandboxes' screens

    /// Keeps a session of a cloud sandbox's screen, before it is started:
    /// a sandbox made for it is stopped with it from here on, whatever
    /// becomes of this hub. The thread's own running one of the same
    /// sandbox is that one, said again; another thread's is refused.
    pub async fn screen_opened(&self, opened: ScreenOpened<'_>) -> Result<IntegrationSessionRow, String> {
        let ScreenOpened { kind, thread, provider, sandbox, label, os, made, expires_at } = opened;
        if provider_session_id(sandbox) != sandbox {
            return Err(format!("a session cannot be kept of a sandbox called `{}`", sandbox.escape_debug()));
        }
        // Looked for and kept as one: the record refuses a second all the same.
        let _one = self.opening.lock().await;
        // Owing a stop too: its sandbox is on its way out.
        let held = self.rows().await.into_iter().find(|row| row.sandbox_provider.as_ref() == Some(provider) && row.provider_session_id == sandbox);
        let known = match held {
            Some(row) if row.state != IntegrationSessionState::Active => return Err(format!("the screen of `{sandbox}` is being stopped: start one in a new sandbox")),
            Some(row) if row.thread_id.as_ref() != Some(thread) => return Err(format!("another thread has the screen of `{sandbox}`")),
            Some(row) if row.kind != kind => return Err(format!("`{sandbox}` has a screen of another kind running (`{}`): stop it first", row.id)),
            // Nothing of it changes under them: weighed again as it starts.
            Some(row) if row.controller == Some(ScreenController::Human) => return Err(crate::sandbox_screens::HUMAN_IN_CONTROL.into()),
            held => held,
        };
        let id = known.as_ref().map_or_else(|| self.new_id(), |row| row.id.clone());
        let (idle_ttl_ms, hard_ttl_ms) = self.config.limits(kind);
        let of = thread.clone();
        let project = self.record.read(move |store| Ok(store.find::<Thread>(of.as_str())?.and_then(|t| t.project))).await.map_err(|err| err.to_string())?;
        let ceiling = self.clock.now().saturating_add(i64::try_from(hard_ttl_ms).unwrap_or(i64::MAX));
        let upsert = IntegrationSessionUpsert {
            session_id: id.clone(),
            kind,
            integration_id: pill_proto::SANDBOX_SCREENS.to_owned(),
            profile_id: None,
            thread_id: Some(thread.clone()),
            project_id: project,
            node_id: None,
            provider_session_id: sandbox.to_owned(),
            label: label.to_owned(),
            live_url: None,
            idle_ttl_ms: Some(idle_ttl_ms),
            expires_at: Some(expires_at.map_or(ceiling, |at| at.min(ceiling))),
            sandbox_os: Some(os),
            live_stream_mode: None,
            width: None,
            height: None,
            controller: known.is_none().then_some(ScreenController::Agent),
            agent_paused: known.is_none().then_some(false),
            sandbox_provider: Some(provider.clone()),
            // One running already is whose it was.
            sandbox_made: known.is_none().then_some(made),
        };
        self.record.hub(self.command_id("upsert", &id), Command::HubIntegrationSessionUpsert(upsert)).await.map_err(|err| err.to_string())?;
        let now = self.clock.now();
        self.live().entry(id.clone()).or_default().beat_at = now;
        self.row(&id).await.ok_or_else(|| "the screen's session was not kept".to_owned())
    }

    /// Writes what is newly known of a running screen; nothing where it is
    /// as it was. Shown another way than by VNC, its VNC ends.
    pub async fn screen_said(&self, row: &IntegrationSessionRow, said: ScreenSaid) -> Result<(), String> {
        let changed = (said.os.is_some() && said.os != row.sandbox_os)
            || (said.mode.is_some() && said.mode != row.live_stream_mode)
            || (said.size.is_some() && said.size != row.width.zip(row.height))
            || (said.controller.is_some() && (said.controller != row.controller || row.agent_paused.is_none()))
            || (said.made.is_some() && said.made != row.sandbox_made);
        if !changed {
            return Ok(());
        }
        let upsert = IntegrationSessionUpsert {
            session_id: row.id.clone(),
            kind: row.kind,
            integration_id: row.integration_id.clone(),
            profile_id: None,
            thread_id: row.thread_id.clone(),
            project_id: row.project_id.clone(),
            node_id: None,
            provider_session_id: row.provider_session_id.clone(),
            label: String::new(),
            live_url: None,
            idle_ttl_ms: None,
            expires_at: None,
            sandbox_os: said.os,
            live_stream_mode: said.mode,
            width: said.size.map(|s| s.0),
            height: said.size.map(|s| s.1),
            controller: said.controller,
            // The hub's gate holds on every OS: a person's turn is the
            // agent's pause.
            agent_paused: said.controller.map(|who| who == ScreenController::Human),
            sandbox_provider: None,
            sandbox_made: said.made,
        };
        self.record.hub(self.command_id("screen", &row.id), Command::HubIntegrationSessionUpsert(upsert)).await.map_err(|err| err.to_string())?;
        if row.live_stream_mode == Some(LiveStreamMode::Vnc) && said.mode.is_some_and(|mode| mode != LiveStreamMode::Vnc) {
            if let Some(live) = self.live().get_mut(&row.id) {
                live.ending.send_modify(|n| *n += 1);
            }
        }
        Ok(())
    }

    /// Notes how a provider's screens change hands, and whether a person
    /// has this one by its own word (never through the hub).
    /// Said as it starts, never while a person has it through the hub: theirs
    /// is renewed and handed back here.
    pub fn screen_control_said(&self, id: &IntegrationSessionId, control: ScreenControl) {
        let mut live = self.live();
        let entry = live.entry(id.clone()).or_default();
        entry.unpausable = !control.agent_pausable;
        entry.elsewhere = control.controller == ScreenController::Human;
    }

    /// Shows a screen in its provider's own viewer: a fresh address, view
    /// only or not, held in memory alone and sent to the screens that have
    /// its thread open. Refused: one that is not of this very sandbox.
    pub async fn screen_streamed(&self, row: &IntegrationSessionRow, view_only: bool) -> Result<(), String> {
        let screens = self.screens.get().cloned().ok_or("the hub is still starting: retry")?;
        let raw = screens.stream(row, view_only).await?;
        let of_it = viewer_of(row.kind, &raw).is_some_and(|url| url.split('#').next().is_some_and(|plain| plain.ends_with(&format!("/desktop/{}", row.provider_session_id))));
        if !of_it {
            return Err("the provider gave an address of its viewer that Pill does not show in a frame".into());
        }
        if !self.live_view(row, Some(raw.as_str())).await && !self.still_active(&row.id).await {
            return Err("the screen was stopped".into());
        }
        Ok(())
    }

    /// A screen's turn, and what says that whoever holds it is cut off.
    fn turn_of(&self, id: &IntegrationSessionId) -> (Arc<tokio::sync::RwLock<()>>, Arc<tokio::sync::watch::Sender<usize>>) {
        let mut live = self.live();
        let entry = live.entry(id.clone()).or_default();
        (entry.turn.clone(), entry.cut.clone())
    }

    /// A screen's turn to change who drives it, with nothing of the agent's
    /// under way: that has [`LAST_ACTION_GRACE`] to end by itself, then is
    /// cut off. Its place in the queue is kept throughout, so nothing asked
    /// after it goes first.
    async fn turn_to_change(&self, id: &IntegrationSessionId) -> tokio::sync::OwnedRwLockWriteGuard<()> {
        let (turn, cut) = self.turn_of(id);
        let write = turn.write_owned();
        tokio::pin!(write);
        tokio::select! {
            biased;
            turn = &mut write => return turn,
            () = tokio::time::sleep(LAST_ACTION_GRACE) => {}
        }
        let _cutting = Cutting::new(cut);
        write.await
    }

    /// Does one input of the agent's on a screen, only while the agent
    /// drives it: refused while a person does, and cut off where one takes
    /// over and it does not end soon by itself. Control never changes hands
    /// while it runs.
    pub async fn screen_input<T>(&self, id: &IntegrationSessionId, act: impl Future<Output = T>) -> Result<T, InputRefused> {
        self.screen_input_told(id, act, |_| false).await
    }

    /// [`Sessions::screen_input`]; where what came of it says a person has
    /// the screen at its provider (`theirs`), it is theirs here too, before
    /// control may change hands again: so no old word undoes a hand back.
    pub async fn screen_input_told<T>(&self, id: &IntegrationSessionId, act: impl Future<Output = T>, theirs: impl FnOnce(&T) -> bool) -> Result<T, InputRefused> {
        let (turn, cut) = self.turn_of(id);
        let _turn = turn.read().await;
        // Its own sender let go of: a session forgotten meanwhile cuts it off.
        let mut waited_for = cut.subscribe();
        drop(cut);
        // Read once it has its turn: a take over it waited behind is seen.
        let row = self.row(id).await.filter(|row| row.state == IntegrationSessionState::Active);
        let Some(row) = row.filter(|_| !self.stopping_now(id)) else { return Err(InputRefused::Ended) };
        // Theirs, or about to be: not sent.
        if row.controller == Some(ScreenController::Human) || *waited_for.borrow() > 0 {
            return Err(InputRefused::HumanInControl);
        }
        let done = tokio::select! {
            biased;
            done = act => done,
            () = cut_off(&mut waited_for) => return Err(InputRefused::CutOff),
        };
        if theirs(&done) {
            self.human_elsewhere(&row).await;
        }
        Ok(done)
    }

    /// Starts a screen, or one that runs again, by `work`, given its row as it
    /// is then: never while a person has it, and let go of where one takes it
    /// over meanwhile. One that never ran and does not start is stopped.
    pub async fn screen_starting<T, F>(&self, id: &IntegrationSessionId, work: impl FnOnce(IntegrationSessionRow) -> F) -> Result<T, StartRefused>
    where
        F: Future<Output = Result<T, String>>,
    {
        let (turn, cut) = self.turn_of(id);
        let _turn = turn.write_owned().await;
        let mut waited_for = cut.subscribe();
        drop(cut);
        let Some(row) = self.row(id).await.filter(|row| row.state == IntegrationSessionState::Active && !self.stopping_now(id)) else {
            if self.row(id).await.is_none_or(|row| row.state.ended()) {
                self.live().remove(id);
            }
            return Err(StartRefused::Ended);
        };
        if row.controller == Some(ScreenController::Human) || *waited_for.borrow() > 0 {
            return Err(StartRefused::HumanInControl);
        }
        let never_ran = row.live_stream_mode.is_none();
        let done = tokio::select! {
            biased;
            done = work(row) => done,
            () = cut_off(&mut waited_for) => {
                // Stopped meanwhile, there is nothing to take over.
                let runs = self.row(id).await.is_some_and(|row| row.state == IntegrationSessionState::Active && !self.stopping_now(id));
                return Err(if runs { StartRefused::HumanInControl } else { StartRefused::Ended });
            }
        };
        match done {
            Ok(done) => Ok(done),
            Err(why) => {
                // One that ran already goes on as it was.
                if never_ran {
                    self.finish(id.clone(), IntegrationSessionStopReason::ProviderClosed).await;
                }
                Err(StartRefused::Failed(why))
            }
        }
    }

    /// The agent's own turn to stop a screen: none while a person drives it,
    /// nor may one take it over while this is held.
    pub async fn turn_to_stop(&self, id: &IntegrationSessionId) -> Option<tokio::sync::OwnedRwLockReadGuard<()>> {
        let turn = self.turn_of(id).0.read_owned().await;
        let theirs = self.row(id).await.is_some_and(|row| row.state == IntegrationSessionState::Active && row.controller == Some(ScreenController::Human));
        (!theirs).then_some(turn)
    }

    /// Gives a running screen to the member, or back to the agent (the
    /// member's own `integration_session.takeover`). A person's is asked of
    /// the provider first, with none of the agent's input under way, and
    /// written only once it is theirs; refused, everything is as it was.
    /// Asked again as it stands, it changes nothing.
    ///
    /// Where the screen is shown in the provider's own viewer, a person is
    /// given an address that takes input; handed back, every address ends
    /// and a view-only one is made.
    pub async fn takeover(&self, id: &IntegrationSessionId, to: ScreenController) -> Result<(), String> {
        // One that never ran is nobody's to take or hand back, nor its start
        // to cut off.
        if self.row(id).await.is_some_and(|row| row.kind.sandbox_screen() && row.state == IntegrationSessionState::Active && row.live_stream_mode.is_none()) {
            return Err("the screen is still starting: try again in a moment".into());
        }
        let _turn = self.turn_to_change(id).await;
        let row = self.row(id).await.filter(|row| row.state == IntegrationSessionState::Active && !self.stopping_now(id));
        let Some(row) = row else {
            // Never an entry left for a session that is not there.
            if self.row(id).await.is_none_or(|row| row.state.ended()) {
                self.live().remove(id);
            }
            return Err("the screen is no longer running".into());
        };
        if !row.kind.sandbox_screen() {
            return Err("only a cloud sandbox's screen is taken over here".into());
        }
        let elsewhere = self.live().get(id).is_some_and(|live| live.elsewhere);
        if row.controller == Some(to) && !elsewhere {
            self.seen_there(id);
            return Ok(());
        }
        match to {
            ScreenController::Human => self.give_to_human(&row).await,
            ScreenController::Agent => self.give_to_agent(&row, false).await,
        }
    }

    /// Someone was at the screen now.
    fn seen_there(&self, id: &IntegrationSessionId) {
        let now = self.clock.now();
        if let Some(live) = self.live().get_mut(id) {
            live.there_at = Some(now);
        }
    }

    async fn give_to_human(&self, row: &IntegrationSessionRow) -> Result<(), String> {
        let screens = self.screens.get().cloned().ok_or("the hub is still starting: retry")?;
        let mode = row.live_stream_mode.unwrap_or(LiveStreamMode::Frames);
        if mode == LiveStreamMode::Frames {
            return Err("this screen is shown as pictures alone: nobody can take it over".into());
        }
        let control = screens.control(row, ScreenController::Human).await?;
        if control.agent_pausable && control.controller != ScreenController::Human {
            return Err("the provider did not give the screen over".into());
        }
        let taken = async {
            if mode == LiveStreamMode::Iframe {
                self.screen_streamed(row, false).await?;
            }
            self.screen_said(row, ScreenSaid { controller: Some(ScreenController::Human), ..ScreenSaid::default() }).await
        };
        if let Err(why) = taken.await {
            // As it was: the agent's, at the provider too, and no address
            // that takes input left.
            if let Err(also) = self.give_to_agent(row, true).await {
                eprintln!("pill-hub: a screen whose take over failed was not handed back: {}", session_error(&also));
            }
            return Err(why);
        }
        {
            let mut live = self.live();
            let entry = live.entry(row.id.clone()).or_default();
            (entry.unpausable, entry.elsewhere, entry.there_at) = (!control.agent_pausable, false, Some(self.clock.now()));
        }
        Ok(())
    }

    /// Hands a screen back to the agent. `anyway`: even where the provider
    /// did not answer (its own hold lapses by itself once nobody renews
    /// it); else a refusal leaves the person in control.
    async fn give_to_agent(&self, row: &IntegrationSessionRow, anyway: bool) -> Result<(), String> {
        let screens = self.screens.get().cloned().ok_or("the hub is still starting: retry")?;
        let framed = row.live_stream_mode == Some(LiveStreamMode::Iframe);
        // The address that takes input first: the agent never drives beside
        // it.
        if framed {
            let ended = screens.revoke(row).await;
            if anyway || ended.is_ok() {
                self.live().entry(row.id.clone()).or_default().revoke_owed = ended.is_err();
            }
            match ended {
                Ok(()) => {}
                Err(why) if anyway => eprintln!("pill-hub: the addresses of a screen's viewer were not ended (asked again on each look): {}", session_error(&why)),
                Err(why) => return Err(why),
            }
        }
        match screens.control(row, ScreenController::Agent).await {
            // One whose screens hold nobody back always says the agent.
            Ok(control) if control.controller == ScreenController::Human && !anyway => return Err("the provider did not hand the screen back".into()),
            Ok(_) => {}
            Err(why) if anyway => eprintln!("pill-hub: a screen was not handed back at its provider: {}", session_error(&why)),
            Err(why) => {
                // Still the person's: with an address that takes input again.
                if framed {
                    let _ = self.screen_streamed(row, false).await;
                }
                return Err(why);
            }
        }
        let mode = if framed { self.view_only_again(row).await } else { None };
        if let Some(live) = self.live().get_mut(&row.id) {
            live.elsewhere = false;
        }
        self.screen_said(row, ScreenSaid { controller: Some(ScreenController::Agent), mode, ..ScreenSaid::default() }).await
    }

    /// A framed screen whose every address ended, shown by a view-only one
    /// again; else as pictures alone, which is given back to be written: the
    /// ended address is shown to nobody.
    async fn view_only_again(&self, row: &IntegrationSessionRow) -> Option<LiveStreamMode> {
        let why = self.screen_streamed(row, true).await.err()?;
        eprintln!("pill-hub: a screen is shown as pictures alone: {}", session_error(&why));
        self.wipe_live_view(&row.id);
        Some(LiveStreamMode::Frames)
    }

    /// A person took the screen over at its provider, by what it just said of
    /// an input of the agent's, whose turn is still held: theirs in the row
    /// too, and the agent held back, until the provider says otherwise.
    async fn human_elsewhere(&self, row: &IntegrationSessionRow) {
        {
            let mut live = self.live();
            let entry = live.entry(row.id.clone()).or_default();
            (entry.elsewhere, entry.unpausable) = (true, false);
        }
        if let Err(err) = self.screen_said(row, ScreenSaid { controller: Some(ScreenController::Human), ..ScreenSaid::default() }).await {
            eprintln!("pill-hub: who drives a screen was not kept: {err}");
        }
    }

    /// A place for one VNC connection at a running screen shown by VNC.
    pub async fn viewer(self: &Arc<Self>, id: &IntegrationSessionId) -> Result<(ViewerSeat, IntegrationSessionRow), NoSeat> {
        let row = self.row(id).await.filter(|row| row.kind.sandbox_screen()).ok_or(NoSeat::NotFound)?;
        if row.state != IntegrationSessionState::Active || self.stopping_now(id) {
            return Err(NoSeat::Ended);
        }
        if row.live_stream_mode != Some(LiveStreamMode::Vnc) {
            return Err(NoSeat::NotVnc);
        }
        let seat = {
            let mut live = self.live();
            let entry = live.entry(id.clone()).or_default();
            entry.viewers += 1;
            entry.there_at = Some(self.clock.now());
            ViewerSeat { sessions: self.clone(), id: id.clone(), ending: entry.ending.subscribe() }
        };
        // Its stop begun, or its way of showing changed, as the seat was
        // taken: not told of either, so asked again.
        match self.row(id).await {
            Some(now) if now.state == IntegrationSessionState::Active && !self.stopping_now(id) && now.live_stream_mode == Some(LiveStreamMode::Vnc) => Ok((seat, now)),
            _ => {
                drop(seat);
                if self.row(id).await.is_none_or(|now| now.state.ended()) {
                    self.live().remove(id);
                }
                Err(NoSeat::Ended)
            }
        }
    }

    /// Whether a person is at a screen now.
    fn someone_there(&self, row: &IntegrationSessionRow) -> bool {
        let viewers = self.live().get(&row.id).map_or(0, |live| live.viewers);
        // The provider's own viewer says nothing to the hub: a screen that
        // has the thread open stands for it.
        let framed = row.live_stream_mode == Some(LiveStreamMode::Iframe);
        viewers > 0 || (framed && row.thread_id.as_ref().is_some_and(|thread| self.lines.watching(thread)))
    }

    /// Each running screen a person has: renewed at the provider while they
    /// are there, handed back once nobody was for [`HUMAN_AWAY_MS`]. One a
    /// person took at the provider itself is only looked at, and the
    /// agent's again once the provider says so. And each handed back whose
    /// viewer's addresses were not ended: asked again.
    pub async fn tend_screens(&self) {
        let Some(screens) = self.screens.get().cloned() else { return };
        let owed: HashSet<IntegrationSessionId> = self.live().iter().filter(|(_, live)| live.revoke_owed).map(|(id, _)| id.clone()).collect();
        let tended = self.rows().await.into_iter().filter(|row| human_has(row) || (row.state == IntegrationSessionState::Active && owed.contains(&row.id)));
        futures_util::future::join_all(tended.map(|row| self.tend_screen(screens.as_ref(), row))).await;
    }

    async fn tend_screen(&self, screens: &dyn ScreenProvider, row: IntegrationSessionRow) {
        // Control is changing hands now: the next look.
        let Ok(_turn) = self.turn_of(&row.id).0.try_write_owned() else { return };
        // As it is now, not as it was listed.
        let Some(row) = self.row(&row.id).await.filter(|row| row.state == IntegrationSessionState::Active && !self.stopping_now(&row.id)) else { return };
        if !human_has(&row) {
            return self.revoke_again(screens, &row).await;
        }
        let there = self.someone_there(&row);
        let now = self.clock.now();
        let (away, elsewhere, renews) = {
            let mut live = self.live();
            let entry = live.entry(row.id.clone()).or_default();
            if there || entry.there_at.is_none() {
                // Not known of this hub's life: from now.
                entry.there_at = Some(now);
            }
            (now.saturating_sub(entry.there_at.unwrap_or(now)) >= HUMAN_AWAY_MS, entry.elsewhere, !entry.unpausable)
        };
        if elsewhere {
            match screens.look(&row).await {
                Ok(control) if control.controller == ScreenController::Agent => {
                    if let Some(live) = self.live().get_mut(&row.id) {
                        live.elsewhere = false;
                    }
                    if let Err(err) = self.screen_said(&row, ScreenSaid { controller: Some(ScreenController::Agent), ..ScreenSaid::default() }).await {
                        eprintln!("pill-hub: who drives a screen was not kept: {err}");
                    }
                }
                Ok(_) => {}
                Err(why) => eprintln!("pill-hub: who drives a screen could not be read: {}", session_error(&why)),
            }
        } else if away {
            if let Err(why) = self.give_to_agent(&row, true).await {
                eprintln!("pill-hub: a screen nobody is at was not handed back: {}", session_error(&why));
            }
        } else if renews {
            // Its provider's own hold lapses unless it is asked again. The
            // agent is held back here either way.
            match screens.control(&row, ScreenController::Human).await {
                Ok(control) => {
                    if let Some(live) = self.live().get_mut(&row.id) {
                        live.unpausable = !control.agent_pausable;
                    }
                }
                Err(why) => eprintln!("pill-hub: a person's hold of a screen was not renewed at its provider: {}", session_error(&why)),
            }
        }
    }

    /// The addresses of a screen's viewer that were not ended as the agent got
    /// it back, asked to be again; ended, it is shown by a new view-only one.
    async fn revoke_again(&self, screens: &dyn ScreenProvider, row: &IntegrationSessionRow) {
        if !self.live().get(&row.id).is_some_and(|live| live.revoke_owed) {
            return;
        }
        if let Err(why) = screens.revoke(row).await {
            eprintln!("pill-hub: the addresses of a screen's viewer were not ended yet: {}", session_error(&why));
            return;
        }
        if let Some(live) = self.live().get_mut(&row.id) {
            live.revoke_owed = false;
        }
        if row.live_stream_mode != Some(LiveStreamMode::Iframe) {
            return;
        }
        let mode = self.view_only_again(row).await;
        if let Err(err) = self.screen_said(row, ScreenSaid { mode, ..ScreenSaid::default() }).await {
            eprintln!("pill-hub: how a screen is shown was not kept: {err}");
        }
    }

    // --------------------------------------------------------- Run Cloud

    /// A Run Cloud call answered through the hub's remote-MCP engine, read
    /// in the order they were answered, one after another
    /// ([`Sessions::run_cloud_answered`]): a start's row is kept before the
    /// screenshot or the stop answered right after it is read.
    ///
    /// `live_url`: the simulator's signed viewer the answer carried in its
    /// `_meta` (taken before it was stripped), held in memory alone.
    pub fn run_cloud_enqueue(self: &Arc<Self>, thread: ThreadId, plan: crate::mcp_proxy::RemotePlan, message: Value, answer: Value, live_url: Option<Zeroizing<String>>) {
        let sender = self.run_cloud.get_or_init(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<RunCloudCall>();
            let weak = Arc::downgrade(self);
            tokio::spawn(async move {
                while let Some(call) = rx.recv().await {
                    let Some(sessions) = weak.upgrade() else { return };
                    sessions.run_cloud_answered(&call.thread, &call.plan, &call.message, &call.answer, call.live_url.as_deref().map(String::as_str)).await;
                }
            });
            tx
        });
        let _ = sender.send(RunCloudCall { thread, plan, message, answer, live_url });
    }

    /// A Run Cloud call answered: `start_simulator` and `launch_app` (or
    /// `get_app_launch`, once its launch is done) keep a session;
    /// `stop_simulator` ends it; every other call that succeeds on a
    /// simulator is its activity, its `image` blocks its frames. A call
    /// that names a running simulator the hub does not know yet (started
    /// before it watched) keeps it too, unless another thread keeps it (that
    /// one's row) or the call is a Read-only one's. A failed call is no
    /// activity.
    ///
    /// `live_url`: the simulator's signed viewer the answer carried in its
    /// `_meta["runcloud/viewerUrl"]` (`start_simulator`, `get_simulator`,
    /// `launch_app`, `get_app_launch`, any call that gives one), held in
    /// memory alone and sent to the screens; its row keeps it without its
    /// query ([`https_url`]).
    pub async fn run_cloud_answered(&self, thread: &ThreadId, plan: &crate::mcp_proxy::RemotePlan, message: &Value, answer: &Value, live_url: Option<&str>) {
        let Some((tool, args)) = tool_call(message) else { return };
        let failed = answer.get("error").is_some() || answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
        let result = answer.get("result").cloned().unwrap_or(Value::Null);
        let named = simulator_id(&args);
        // Never from a failed call's answer; Run Cloud's own viewer hosts
        // alone.
        let viewer = live_url.filter(|_| !failed).and_then(pill_proto::run_cloud_viewer_url).map(Zeroizing::new);
        let live_url = viewer.as_deref().map(String::as_str);
        let plain = live_url_in(&result).or_else(|| live_url.and_then(https_url));
        match tool.as_str() {
            "stop_simulator" | "delete_simulator" | "shutdown_simulator" => {
                // Stopped, or gone already by its provider's own word.
                if failed && !says_gone(&error_message(answer)) {
                    return;
                }
                for row in self.ending_rows(plan, thread, named.as_deref()).await {
                    self.ended_by_agent(&row.id, IntegrationSessionStopReason::Manual).await;
                }
            }
            _ if failed => {}
            "start_simulator" | "launch_app" | "get_app_launch" => {
                // A launch's own id (`id`, `launchId`) is never the
                // simulator's: only `simulatorId` is read for one.
                let sim = if tool == "start_simulator" { simulator_id(&result) } else { launched_simulator_id(&result).or_else(|| launched_simulator_id(&args)) };
                let Some(sim) = sim.filter(|sim| !sim.is_empty()) else { return };
                if let Some(row) = self.keep_simulator(thread, plan, &sim, &args, &result, plain.as_deref(), live_url).await {
                    self.live_view(&row, live_url).await;
                    self.frames_in(&row, &result, Some(&tool)).await;
                }
            }
            // A look that says it ended: kept stopped as its provider's, its
            // live view wiped, as the hub's own look would.
            "get_simulator" if simulator_ended(answer) => {
                for row in self.ending_rows(plan, thread, named.as_deref()).await {
                    self.wipe_live_view(&row.id);
                    self.ended_by_agent(&row.id, IntegrationSessionStopReason::ProviderClosed).await;
                }
            }
            _ => {
                let mut rows = self.run_cloud_rows(plan, thread, named.as_deref()).await;
                // A simulator the hub did not see start, worked on now: by a
                // call that drives it, never one that only looks at it (an
                // ended simulator is looked at too), unless the look says it
                // runs; never by a Read-only binding (it stops nothing).
                let drives = !RUN_CLOUD_READS.contains(&tool.as_str()) || (tool == "get_simulator" && simulator_running(&result));
                if rows.is_empty() && drives && plan.tier != CapabilityTier::ReadOnly {
                    if let Some(sim) = named.as_deref() {
                        rows.extend(self.keep_simulator(thread, plan, sim, &args, &result, plain.as_deref(), live_url).await);
                    }
                }
                for row in rows {
                    self.hold_plan(&row.id, plan);
                    self.live_view(&row, live_url).await;
                    if !self.frames_in(&row, &result, Some(&tool)).await {
                        self.touched(&row.id, 0, plain.as_deref()).await;
                    }
                }
            }
        }
    }

    /// Keeps a Run Cloud simulator: its kind, label and live address
    /// (`https://` alone, [`https_url`]) from the call and its result. One
    /// another thread keeps under the same sign-in is that one's row, never
    /// a second. Its row, as kept.
    ///
    /// `view`: its signed viewer, held in memory before its row is written.
    ///
    /// A Read-only binding never keeps a new one (it could not stop it): it
    /// only finds one kept already, in its thread or another.
    #[allow(clippy::too_many_arguments)]
    async fn keep_simulator(&self, thread: &ThreadId, plan: &crate::mcp_proxy::RemotePlan, sim: &str, args: &Value, result: &Value, live: Option<&str>, view: Option<&str>) -> Option<IntegrationSessionRow> {
        if plan.tier == CapabilityTier::ReadOnly {
            return self.run_cloud_rows(plan, thread, Some(sim)).await.into_iter().next();
        }
        if self.sessions_named(&plan.integration, thread, Some(sim)).await.is_empty() {
            if let Some(row) = self.active_anywhere(&plan.integration, profile_of(&plan.token_key).as_ref(), sim).await.into_iter().next() {
                self.hold_plan(&row.id, plan);
                self.touched(&row.id, 0, None).await;
                return Some(row);
            }
        }
        let kind = if android(args) || android(result) { IntegrationSessionKind::RunCloudAndroid } else { IntegrationSessionKind::RunCloudIos };
        let label = device_label(args).or_else(|| device_label(result)).unwrap_or_else(|| if kind == IntegrationSessionKind::RunCloudAndroid { "Android Emulator".into() } else { "iOS Simulator".into() });
        let live = live.and_then(https_url);
        let started = Started { kind, integration: &plan.integration, thread: Some(thread), project: None, profile: profile_of(&plan.token_key), node: None, provider_id: sim, label: &label, live_url: live.as_deref(), expires_at: None };
        match self.started_with_view(started, view).await {
            Ok(id) => {
                self.hold_plan(&id, plan);
                self.row(&id).await
            }
            Err(err) => {
                eprintln!("pill-hub: a Run Cloud simulator was not kept: {err}");
                None
            }
        }
    }

    /// The running simulators a Run Cloud call names: the thread's own (or
    /// its only one when it names none), else, by the id it names, another
    /// thread's under the same sign-in: a simulator's id is the account's
    /// own, whichever thread reads it.
    async fn run_cloud_rows(&self, plan: &crate::mcp_proxy::RemotePlan, thread: &ThreadId, named: Option<&str>) -> Vec<IntegrationSessionRow> {
        let mine = self.sessions_named(&plan.integration, thread, named).await;
        match named {
            Some(id) if mine.is_empty() => self.active_anywhere(&plan.integration, profile_of(&plan.token_key).as_ref(), id).await,
            _ => mine,
        }
    }

    /// Asks a running Run Cloud simulator's provider for its signed viewer
    /// again (`get_simulator`): a screen said its token ran out
    /// (`ios-simulator:auth-error`). At most once every
    /// [`LIVE_VIEW_REFRESH_EVERY_MS`] a session, one ask at a time, however
    /// many screens ask. A fresh viewer is held and sent to the screens; one
    /// the provider says ended is kept stopped (`provider_closed`), its view
    /// wiped. Never a cloud browser's (its view renews with each read).
    pub async fn refresh_live_view_url(&self, session: &IntegrationSessionId) -> LiveViewRefresh {
        let Some(row) = self.row(session).await else { return LiveViewRefresh::NotAsked };
        let run_cloud = matches!(row.kind, IntegrationSessionKind::RunCloudIos | IntegrationSessionKind::RunCloudAndroid);
        if !run_cloud || row.state != IntegrationSessionState::Active || row.provider_session_id.is_empty() || self.stopping_now(&row.id) {
            return LiveViewRefresh::NotAsked;
        }
        let Some(source) = self.live_source.get().cloned() else { return LiveViewRefresh::NotAsked };
        let now = self.clock.now();
        let plan = {
            let mut live = self.live();
            let entry = live.entry(row.id.clone()).or_default();
            if entry.refreshing || entry.refresh_at.is_some_and(|at| now.saturating_sub(at) < LIVE_VIEW_REFRESH_EVERY_MS) {
                return LiveViewRefresh::Paced;
            }
            entry.refreshing = true;
            entry.refresh_at = Some(now);
            entry.plan.clone()
        };
        let _one = OneRefresh { sessions: self, id: row.id.clone() };
        let asked = source.get_simulator(&row, plan).await;
        // Ended while it was asked (or just before the entry was made): its
        // entry goes, never left behind its `forget`.
        if self.row(&row.id).await.is_none_or(|now| now.state.ended()) {
            self.live().remove(&row.id);
            return LiveViewRefresh::NotAsked;
        }
        let (answer, viewer) = match asked {
            Ok(asked) => asked,
            Err(err) => {
                eprintln!("pill-hub: a simulator's live view was not renewed: {}", session_error(&err));
                return LiveViewRefresh::NotAsked;
            }
        };
        if simulator_ended(&answer) {
            self.wipe_live_view(&row.id);
            self.ended_by_agent(&row.id, IntegrationSessionStopReason::ProviderClosed).await;
            return LiveViewRefresh::Ended;
        }
        let failed = answer.get("error").is_some() || answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
        // Stopped meanwhile: nothing is shown again.
        let Some(row) = self.row(&row.id).await.filter(|row| row.state == IntegrationSessionState::Active) else { return LiveViewRefresh::NotAsked };
        if !failed && self.live_view(&row, viewer.as_deref().map(String::as_str)).await {
            LiveViewRefresh::Renewed
        } else {
            LiveViewRefresh::Unchanged
        }
    }

    /// The running sessions a call names (its simulator), or the thread's
    /// only one when it names none.
    async fn sessions_named(&self, integration: &str, thread: &ThreadId, named: Option<&str>) -> Vec<IntegrationSessionRow> {
        let mine = self.active_of(integration, thread).await;
        match named {
            Some(sim) => mine.into_iter().filter(|row| row.provider_session_id == sim).collect(),
            None if mine.len() == 1 => mine,
            None => Vec::new(),
        }
    }

    /// Each MCP `image` block of a result, as the session's frame. Whether
    /// one was.
    async fn frames_in(&self, row: &IntegrationSessionRow, result: &Value, action: Option<&str>) -> bool {
        let mut any = false;
        for block in result.get("content").and_then(Value::as_array).into_iter().flatten() {
            if block.get("type").and_then(Value::as_str) != Some("image") {
                continue;
            }
            let (Some(data), Some(mime)) = (block.get("data").and_then(Value::as_str), block.get("mimeType").or_else(|| block.get("mime_type")).and_then(Value::as_str)) else { continue };
            let label = action.map(action_words);
            any |= self.frame(row, mime, data, label.as_deref(), None).await;
        }
        any
    }

    // ------------------------------------- Browser Use Cloud (remote MCP)

    /// A Browser Use Cloud call answered through the hub's remote-MCP
    /// engine, read in the order they were answered, one after another
    /// ([`Sessions::browser_use_cloud_answered`]), as Run Cloud's are.
    pub fn browser_use_cloud_enqueue(self: &Arc<Self>, thread: ThreadId, plan: crate::mcp_proxy::RemotePlan, message: Value, answer: Value) {
        let sender = self.browser_use_cloud.get_or_init(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<RunCloudCall>();
            let weak = Arc::downgrade(self);
            tokio::spawn(async move {
                while let Some(call) = rx.recv().await {
                    let Some(sessions) = weak.upgrade() else { return };
                    sessions.browser_use_cloud_answered(&call.thread, &call.plan, &call.message, &call.answer).await;
                }
            });
            tx
        });
        let _ = sender.send(RunCloudCall { thread, plan, message, answer, live_url: None });
    }

    /// A Browser Use Cloud call answered: `run_session` and `send_task`
    /// keep a cloud browser (ended at once when it says it ended);
    /// `get_session` touches it, keeps one the hub did not see start while
    /// it runs, renews its live view (each read may give a new one), and
    /// ends it when it says it ended; `stop_session` ends it (`strategy:
    /// "task"` stops its task alone: it stays, idle);
    /// `get_session_messages` touches it. `list_sessions` ends the ones kept
    /// that it says ended, and keeps none; `list_browser_profiles` only
    /// looks. A failed call is no activity.
    pub async fn browser_use_cloud_answered(&self, thread: &ThreadId, plan: &crate::mcp_proxy::RemotePlan, message: &Value, answer: &Value) {
        let Some((tool, args)) = tool_call(message) else { return };
        let failed = answer.get("error").is_some() || answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
        let result = answer.get("result").cloned().unwrap_or(Value::Null);
        let named = browser_use_session_id(&args).or_else(|| browser_use_session_id(&result));
        let full = live_view_in(&result);
        match tool.as_str() {
            "stop_session" => {
                let task_alone = args.get("strategy").and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case("task"));
                if task_alone {
                    if !failed {
                        for row in self.browser_use_rows(plan, thread, named.as_deref()).await {
                            self.touched(&row.id, 0, None).await;
                        }
                    }
                    return;
                }
                // Stopped, or gone already by its provider's own word.
                if failed && !says_gone(&error_message(answer)) {
                    return;
                }
                for row in self.ending_rows(plan, thread, named.as_deref()).await {
                    self.ended_by_agent(&row.id, IntegrationSessionStopReason::Manual).await;
                }
            }
            "get_session" if browser_use_ended(answer) => {
                for row in self.ending_rows(plan, thread, named.as_deref()).await {
                    self.ended_by_agent(&row.id, IntegrationSessionStopReason::ProviderClosed).await;
                }
            }
            _ if failed => {}
            "run_session" | "send_task" => {
                let Some(id) = named.filter(|id| !id.is_empty()) else { return };
                // Never adopted by a Read-only binding (the engine refuses
                // these tools there; kept narrow here too): one kept already
                // is that one's row.
                let row = if plan.tier == CapabilityTier::ReadOnly { self.browser_use_rows(plan, thread, Some(&id)).await.into_iter().next() } else { self.keep_cloud_browser(thread, plan, &id, &args, &result, full.as_deref()).await };
                let Some(row) = row else { return };
                if browser_use_status(&result).is_some_and(|status| browser_use_terminal(&status)) {
                    self.ended_by_agent(&row.id, IntegrationSessionStopReason::ProviderClosed).await;
                    return;
                }
                self.live_view(&row, full.as_deref()).await;
            }
            "get_session" => {
                // Kept already (in this thread or, by its id, another): that
                // one's, never a second row of the same browser. Its live view
                // is renewed all the same (each read ends the last one).
                let mut rows = self.browser_use_rows(plan, thread, named.as_deref()).await;
                if rows.is_empty() && plan.tier != CapabilityTier::ReadOnly && browser_use_status(&result).is_some_and(|status| browser_use_running(&status)) {
                    // One the hub did not see start, read while it runs: kept,
                    // never by a Read-only look.
                    if let Some(id) = named.as_deref() {
                        rows.extend(self.keep_cloud_browser(thread, plan, id, &args, &result, full.as_deref()).await);
                    }
                }
                for row in rows {
                    self.hold_plan(&row.id, plan);
                    self.live_view(&row, full.as_deref()).await;
                    self.touched(&row.id, 0, full.as_deref().and_then(https_url).as_deref()).await;
                }
            }
            "get_session_messages" => {
                for row in self.browser_use_rows(plan, thread, named.as_deref()).await {
                    self.touched(&row.id, 0, None).await;
                }
            }
            // A look that keeps nothing: only what is kept already, under the
            // same sign-in, and is said to have ended, ends.
            "list_sessions" => {
                let ended = browser_use_listed_ended(&result);
                if ended.is_empty() {
                    return;
                }
                let profile = profile_of(&plan.token_key);
                let rows = self.rows().await.into_iter().filter(|row| row.state.live() && row.integration_id == plan.integration && row.profile_id == profile && ended.contains(&row.provider_session_id));
                for row in rows {
                    self.ended_by_agent(&row.id, IntegrationSessionStopReason::ProviderClosed).await;
                }
            }
            // `list_browser_profiles`: a look alone.
            _ => {}
        }
    }

    /// Keeps a Browser Use Cloud browser: its label (its proxy's country),
    /// its live view's address without its query, its plan. Its row, as
    /// kept.
    async fn keep_cloud_browser(&self, thread: &ThreadId, plan: &crate::mcp_proxy::RemotePlan, provider: &str, args: &Value, result: &Value, full: Option<&str>) -> Option<IntegrationSessionRow> {
        let known = !self.sessions_named(&plan.integration, thread, Some(provider)).await.is_empty();
        // Kept by another thread (a follow-up task from there): that row,
        // the task its activity.
        if !known {
            if let Some(row) = self.active_anywhere(&plan.integration, profile_of(&plan.token_key).as_ref(), provider).await.into_iter().next() {
                self.hold_plan(&row.id, plan);
                self.touched(&row.id, 0, None).await;
                return Some(row);
            }
        }
        // A follow-up task keeps the label it had.
        let label = cloud_browser_label(args).unwrap_or_else(|| if known { String::new() } else { "Cloud Browser".into() });
        let live = full.and_then(https_url).or_else(|| live_url_in(result));
        let started = Started {
            kind: IntegrationSessionKind::BrowserUseCloud,
            integration: &plan.integration,
            thread: Some(thread),
            project: None,
            profile: profile_of(&plan.token_key),
            node: None,
            provider_id: provider,
            label: &label,
            live_url: live.as_deref(),
            expires_at: None,
        };
        // One that ended as it was answered is shown nowhere.
        let view = full.filter(|_| !browser_use_status(result).is_some_and(|status| browser_use_terminal(&status)));
        match self.started_with_view(started, view).await {
            Ok(id) => {
                self.hold_plan(&id, plan);
                self.row(&id).await
            }
            Err(err) => {
                eprintln!("pill-hub: a Browser Use Cloud browser was not kept: {err}");
                None
            }
        }
    }

    /// Holds the plan a session is stopped through, the first one seen;
    /// never a Read-only one (its binding stops nothing): without one, the
    /// stop plans its own at Standard.
    fn hold_plan(&self, id: &IntegrationSessionId, plan: &crate::mcp_proxy::RemotePlan) {
        if plan.tier == CapabilityTier::ReadOnly {
            return;
        }
        self.live().entry(id.clone()).or_default().plan.get_or_insert_with(|| plan.clone());
    }

    /// The running cloud browsers a call names: the thread's own (or its
    /// only one when it names none), else, by the id it names, another
    /// thread's: a Browser Use session's id is the account's own, whichever
    /// thread reads it.
    async fn browser_use_rows(&self, plan: &crate::mcp_proxy::RemotePlan, thread: &ThreadId, named: Option<&str>) -> Vec<IntegrationSessionRow> {
        let mine = self.sessions_named(&plan.integration, thread, named).await;
        match named {
            Some(id) if mine.is_empty() => self.active_anywhere(&plan.integration, profile_of(&plan.token_key).as_ref(), id).await,
            _ => mine,
        }
    }

    /// The running sessions of `integration` with this provider id, in any
    /// thread, under the same sign-in (profile).
    async fn active_anywhere(&self, integration: &str, profile: Option<&IntegrationProfileId>, provider: &str) -> Vec<IntegrationSessionRow> {
        self.rows().await.into_iter().filter(|row| row.state == IntegrationSessionState::Active && row.integration_id == integration && row.profile_id.as_ref() == profile && row.provider_session_id == provider).collect()
    }

    /// The sessions a call that says one ended is about: still running, or
    /// owing a stop (one under way, or one that failed), and kept under the
    /// call's own sign-in: another profile's "not found" says nothing of it.
    /// By the id it names, in any thread; when it names none, the thread's
    /// only running one, else its only one.
    async fn ending_rows(&self, plan: &crate::mcp_proxy::RemotePlan, thread: &ThreadId, named: Option<&str>) -> Vec<IntegrationSessionRow> {
        let profile = profile_of(&plan.token_key);
        let rows = self.rows().await.into_iter().filter(|row| row.state.live() && row.integration_id == plan.integration && row.profile_id == profile);
        let Some(id) = named else {
            let (running, owing): (Vec<_>, Vec<_>) = rows.filter(|row| row.thread_id.as_ref() == Some(thread)).partition(|row| row.state == IntegrationSessionState::Active);
            let mine = if running.is_empty() { owing } else { running };
            return if mine.len() == 1 { mine } else { Vec::new() };
        };
        rows.filter(|row| row.provider_session_id == id).collect()
    }

    /// The plan a session's stop would go through, as held: for tests.
    pub fn held_plan(&self, id: &IntegrationSessionId) -> Option<crate::mcp_proxy::RemotePlan> {
        self.live().get(id).and_then(|live| live.plan.clone())
    }

    // ------------------------------------------------- Browser Use Cloud

    /// Whether `host` is asked to look up the live view of the cloud browser
    /// an Agent Browser run is about to drive
    /// (`IntegrationRunSpec::resolve_browser_use_live_view`): a Browser Use
    /// run of a command that may drive one, while none is held for its
    /// session. One held is looked up again as a page is opened, at most
    /// every [`LOOKUP_EVERY_MS`]: a browser that died is started anew under
    /// the same session. One not found is not asked for without end
    /// ([`LOOKUPS_AT_ONCE`]).
    pub async fn needs_agent_browser_live_view(&self, thread: &ThreadId, profile: Option<&IntegrationProfileRow>, host: &NodeId, argv: &[String]) -> bool {
        let call = AgentBrowserCall::read(argv);
        let Some(command) = call.command.filter(|command| !call.info && !NO_LIVE_VIEW.contains(command)) else { return false };
        if !agent_browser_cloud(profile, &call) {
            return false;
        }
        let session = browser_session(argv);
        let indexed = self.indexed_browser(thread, &session);
        let Some(row) = self.held_browser(thread, profile.map(|p| &p.id), host, &session, indexed).await else { return true };
        let held = self.has_live_view(&row.id);
        let (looked_up_at, not_found) = self.live().get(&row.id).map_or((None, 0), |live| (live.looked_up_at, live.not_found));
        let rested = looked_up_at.is_none_or(|at| self.clock.now().saturating_sub(at) >= LOOKUP_EVERY_MS);
        if held { rested && OPENS_PAGE.contains(&command) } else { rested || not_found < LOOKUPS_AT_ONCE }
    }

    /// A machine looked a session's live view up, and whether it found one.
    async fn looked_up(&self, id: &IntegrationSessionId, found: bool) {
        if !self.still_active(id).await {
            return;
        }
        let now = self.clock.now();
        let mut live = self.live();
        let entry = live.entry(id.clone()).or_default();
        entry.looked_up_at = Some(now);
        entry.not_found = if found { 0 } else { entry.not_found.saturating_add(1) };
    }

    /// The id last kept for an Agent Browser session of `thread`.
    fn indexed_browser(&self, thread: &ThreadId, session: &str) -> Option<IntegrationSessionId> {
        self.index().get(&(AGENT_BROWSER.to_owned(), Some(thread.clone()), session.to_owned())).cloned()
    }

    /// The running cloud browser of an Agent Browser session of `thread` on
    /// `host`, with `profile`: its `indexed` one, else as the record keeps
    /// it.
    async fn held_browser(&self, thread: &ThreadId, profile: Option<&IntegrationProfileId>, host: &NodeId, session: &str, indexed: Option<IntegrationSessionId>) -> Option<IntegrationSessionRow> {
        let its = |row: &IntegrationSessionRow| row.state == IntegrationSessionState::Active && row.node_id.as_ref() == Some(host) && row.profile_id.as_ref() == profile;
        if let Some(id) = indexed {
            if let Some(row) = self.row(&id).await.filter(its) {
                return Some(row);
            }
        }
        self.active_of(AGENT_BROWSER, thread).await.into_iter().find(|row| row.provider_session_id == session && its(row))
    }

    /// An Agent Browser run: one that asks for a Browser Use cloud browser
    /// (`-p browser-use`, or the provider named in its profile) keeps,
    /// touches or ends that browser, and so does a later run of the same
    /// session (`--session`) in that thread; any other run is local and
    /// never read further. `asked`: its machine was asked to look its live
    /// view up ([`Sessions::needs_agent_browser_live_view`]), the only live
    /// view taken: any address the run printed is a page's.
    pub async fn agent_browser_ran(&self, thread: &ThreadId, profile: Option<&IntegrationProfileRow>, host: &NodeId, argv: &[String], asked: bool, out: &IntegrationRunOutput) {
        let cloud = agent_browser_cloud(profile, &AgentBrowserCall::read(argv));
        let session = browser_session(argv);
        let indexed = self.indexed_browser(thread, &session);
        // A local run: no row is read.
        if !cloud && indexed.is_none() {
            return;
        }
        let held = self.held_browser(thread, profile.map(|p| &p.id), host, &session, indexed).await;
        if !cloud && held.is_none() {
            return;
        }
        let ok = out.exit_code == Some(0);
        let verb = subcommand(argv);
        match verb.as_deref() {
            // Closed: only when the run says so (its exit), never read from
            // its words.
            Some(verb) if closes_browser(verb) => {
                if let (Some(row), true) = (held, ok) {
                    self.ended_by_agent(&row.id, IntegrationSessionStopReason::Manual).await;
                }
            }
            // A failed run is no activity.
            _ if !ok => {}
            _ => {
                // The whole live view in memory alone; the row's without its
                // query.
                let full = out.live_view_url.as_ref().filter(|_| asked).and_then(|url| browser_use_whole_viewer_url(url.as_str())).map(Zeroizing::new);
                let full = full.as_deref().map(String::as_str);
                let live = full.and_then(https_url);
                let row = match held {
                    Some(row) => {
                        self.touched(&row.id, 0, live.as_deref()).await;
                        row
                    }
                    None => {
                        let started = Started {
                            kind: IntegrationSessionKind::BrowserUseCloud,
                            integration: AGENT_BROWSER,
                            thread: Some(thread),
                            project: None,
                            profile: profile.map(|p| p.id.clone()),
                            node: Some(host.clone()),
                            provider_id: &session,
                            label: "Cloud Browser",
                            live_url: live.as_deref(),
                            expires_at: None,
                        };
                        let Ok(id) = self.started_with_view(started, full).await else {
                            eprintln!("pill-hub: a cloud browser was not kept");
                            return;
                        };
                        let Some(row) = self.row(&id).await else { return };
                        row
                    }
                };
                if asked {
                    self.looked_up(&row.id, full.is_some()).await;
                }
                self.live_view(&row, full).await;
                let picture = match image_in_text(&out.stdout) {
                    Some(picture) => Some(picture),
                    None if verb.as_deref() == Some("screenshot") => self.saved_picture(host, thread, &out.stdout, screenshot_dir(argv).as_deref()).await,
                    None => None,
                };
                if let Some((mime, data)) = picture {
                    let label = verb.as_deref().map(action_words);
                    self.frame(&row, &mime, &data, label.as_deref(), opened_url(argv).as_deref()).await;
                }
            }
        }
    }

    /// The picture a `screenshot` saved on its machine (`Screenshot saved
    /// to <path>`), read from there within [`pill_proto::cua::PIP_MAX_BASE64`].
    async fn saved_picture(&self, host: &NodeId, thread: &ThreadId, stdout: &str, dir: Option<&str>) -> Option<(String, String)> {
        let path = saved_path(stdout).filter(|path| screenshot_path_ok(path, dir))?;
        let pictures = self.pictures.get()?.clone();
        let most = u64::try_from(pill_proto::cua::PIP_MAX_BASE64 / 4 * 3).unwrap_or(u64::MAX);
        match pictures.read(host, thread, &path, most).await {
            Ok(found) => found,
            Err(err) => {
                eprintln!("pill-hub: a cloud browser's screenshot was not read: {err}");
                None
            }
        }
    }
}

/// The path a run said it saved a screenshot to.
pub fn saved_path(stdout: &str) -> Option<String> {
    stdout.lines().find_map(|line| {
        let lower = line.to_ascii_lowercase();
        let at = lower.find("saved to")?;
        let path = line[at + "saved to".len()..].trim().trim_matches(|c: char| matches!(c, '"' | '\'' | '`'));
        let ext = path.rsplit('.').next().map(str::to_ascii_lowercase);
        (!path.is_empty() && matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg" | "webp"))).then(|| path.to_owned())
    })
}

/// Where a run's screenshot may be read from (P2-6 kept narrow): a path in
/// the thread's own folder (relative), or under the machine's temporary
/// folders, the run's `--screenshot-dir`, or a folder named for
/// screenshots; never with a `..` step.
pub fn screenshot_path_ok(path: &str, dir: Option<&str>) -> bool {
    if path.contains('\0') || path.split(['/', '\\']).any(|step| step == "..") {
        return false;
    }
    if !path.starts_with('/') && !path.starts_with('~') && !path.contains(":\\") {
        return true;
    }
    let lower = path.to_ascii_lowercase();
    let under = |root: &str| lower.starts_with(root);
    let in_dir = dir.filter(|dir| !dir.is_empty() && !dir.split(['/', '\\']).any(|step| step == "..")).is_some_and(|dir| path.starts_with(&format!("{}/", dir.trim_end_matches('/'))));
    in_dir || under("/tmp/") || under("/private/tmp/") || under("/var/folders/") || under("/private/var/folders/") || lower.contains("/screenshots/") || lower.contains("/.agent-browser/")
}

/// The `--screenshot-dir` a run names.
fn screenshot_dir(argv: &[String]) -> Option<String> {
    let mut words = argv.iter();
    while let Some(word) = words.next() {
        if word == "--screenshot-dir" {
            return words.next().cloned();
        }
        if let Some(dir) = word.strip_prefix("--screenshot-dir=") {
            return Some(dir.to_owned());
        }
    }
    None
}

/// Run Cloud's tools that only look at a simulator (an ended one too):
/// never a sign that one runs.
pub const RUN_CLOUD_READS: &[&str] = &["get_simulator", "get_device_logs", "list_recordings", "get_recording", "download_recording", "list_simulators"];

/// A simulator's own id in a launch's result or call: `simulatorId` alone,
/// never the launch's `id`.
pub fn launched_simulator_id(value: &Value) -> Option<String> {
    structured(value).iter().find_map(|v| field(v, &["simulatorId", "simulator_id", "simulatorID"]).and_then(Value::as_str).map(provider_session_id).filter(|s| !s.is_empty()))
}

/// A simulator's status in what Run Cloud said of it, lower case.
fn simulator_status(answer: &Value) -> Option<String> {
    let result = answer.get("result").unwrap_or(answer);
    structured(result).iter().find_map(|v| field(v, &["status", "state"]).and_then(Value::as_str).map(str::to_ascii_lowercase))
}

/// A session's whole live view, held to its own provider's viewer: a Run
/// Cloud simulator's signed one, a cloud browser's Browser Use's, a cloud
/// sandbox's screen instabox.sh's; a vault has none.
fn viewer_of(kind: IntegrationSessionKind, raw: &str) -> Option<Zeroizing<String>> {
    match kind {
        IntegrationSessionKind::RunCloudIos | IntegrationSessionKind::RunCloudAndroid => run_cloud_viewer_url(raw),
        IntegrationSessionKind::BrowserUseCloud => browser_use_viewer_url(raw),
        IntegrationSessionKind::SandboxDesktop | IntegrationSessionKind::SandboxAndroid => pill_proto::sandbox_viewer_url(raw),
        IntegrationSessionKind::VaultUnlock => None,
    }
    .map(Zeroizing::new)
}

/// Whether `get_simulator` says the simulator runs.
pub fn simulator_running(answer: &Value) -> bool {
    simulator_status(answer).is_some_and(|status| matches!(status.as_str(), "running" | "booted" | "active" | "ready" | "starting" | "booting"))
}

/// Whether `get_simulator` says the simulator ended: its status, or an
/// error that says it is gone ([`says_gone`]).
pub fn simulator_ended(answer: &Value) -> bool {
    let failed = answer.get("error").is_some() || answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
    if failed {
        return says_gone(&error_message(answer));
    }
    simulator_status(answer).is_some_and(|status| matches!(status.as_str(), "stopped" | "ended" | "terminated" | "deleted" | "expired" | "shutdown" | "shut_down" | "shutoff" | "not_found" | "destroyed" | "released"))
}

/// A picture's type from its first bytes.
pub fn sniff_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// The Agent Browser commands after which no live view is looked up: those
/// that close its browser, and those that never drive one.
const NO_LIVE_VIEW: &[&str] = &["close", "quit", "exit", "stop", "read", "skills", "session", "profiles", "state", "auth", "install", "doctor"];
/// Those that open a page: a browser that died is started anew by them.
const OPENS_PAGE: &[&str] = &["open", "goto", "navigate"];

/// Whether an Agent Browser run is of a Browser Use cloud browser: it names
/// that provider itself, or names none and its profile does; never one that
/// names a browser of its own (`--cdp`).
fn agent_browser_cloud(profile: Option<&IntegrationProfileRow>, call: &AgentBrowserCall<'_>) -> bool {
    !call.cdp && call.provider.map_or_else(|| profile.is_some_and(provider_in_profile), browser_use_name)
}

/// Whether an Agent Browser command closes its browser.
fn closes_browser(verb: &str) -> bool {
    matches!(verb, "close" | "quit" | "exit" | "stop")
}

/// Whether an Agent Browser profile names Browser Use as its provider
/// (`AGENT_BROWSER_PROVIDER`).
fn provider_in_profile(profile: &IntegrationProfileRow) -> bool {
    profile.fields.iter().any(|(name, value)| name.eq_ignore_ascii_case("agent_browser_provider") && browser_use_name(value))
}

/// A provider's name that is Browser Use's.
fn browser_use_name(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "browser-use" | "browseruse" | "browser_use")
}

/// A JSON-RPC answer's error message alone: its `error.message`, or the
/// text of a result that is an error. Never its ids.
pub fn error_message(answer: &Value) -> String {
    if let Some(message) = answer.pointer("/error/message").and_then(Value::as_str) {
        return message.to_owned();
    }
    answer.pointer("/result/content").and_then(Value::as_array).map(|blocks| blocks.iter().filter_map(|b| b.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

/// Why an active session is due a stop now, if it is: its thread archived
/// or gone (`thread`: `Some(None)` gone), a metered one's thread asleep or
/// parked, its hard limit (a vault's time) reached, or (metered) idle past
/// its limit. A cloud sandbox's screen a person drives is in use, whatever
/// the hub hears of it: never idle, nor let go as its thread sleeps; its
/// hard limit holds.
pub fn decide(row: &IntegrationSessionRow, thread: Option<Option<ThreadState>>, now: Millis) -> Option<IntegrationSessionStopReason> {
    if row.state != IntegrationSessionState::Active {
        return None;
    }
    let driven = row.controller == Some(ScreenController::Human);
    match thread {
        Some(None | Some(ThreadState::Archived)) => return Some(IntegrationSessionStopReason::ThreadArchived),
        Some(Some(ThreadState::Asleep | ThreadState::Parked)) if row.kind.metered() && !driven => return Some(IntegrationSessionStopReason::ThreadSettled),
        _ => {}
    }
    if row.expires_at.is_some_and(|at| now >= at) {
        return Some(IntegrationSessionStopReason::HardTtl);
    }
    if row.kind.metered() && !driven && now >= row.last_activity_at.saturating_add(i64::try_from(row.idle_ttl_ms).unwrap_or(i64::MAX)) {
        return Some(IntegrationSessionStopReason::IdleTtl);
    }
    None
}

// ------------------------------------------------------------ reading calls

/// An MCP `tools/call`'s tool and arguments.
pub fn tool_call(message: &Value) -> Option<(String, Value)> {
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }
    let params = message.get("params")?;
    Some((params.get("name")?.as_str()?.to_owned(), params.get("arguments").cloned().unwrap_or(Value::Null)))
}

/// What a result says in JSON: its structured content, or a text block
/// that is JSON.
fn structured(value: &Value) -> Vec<Value> {
    let mut found = vec![value.clone()];
    if let Some(content) = value.get("structuredContent") {
        found.push(content.clone());
    }
    for block in value.get("content").and_then(Value::as_array).into_iter().flatten() {
        if let Some(text) = block.get("text").and_then(Value::as_str) {
            if let Ok(parsed) = serde_json::from_str::<Value>(text.trim()) {
                found.push(parsed);
            }
        }
    }
    found
}

fn field<'a>(value: &'a Value, names: &[&str]) -> Option<&'a Value> {
    let map = value.as_object()?;
    for name in names {
        if let Some(found) = map.get(*name) {
            return Some(found);
        }
    }
    // One level down: `{ "simulator": { "id": … } }`.
    for nested in ["simulator", "device", "session", "data"] {
        if let Some(inner) = map.get(nested).and_then(Value::as_object) {
            for name in names {
                if let Some(found) = inner.get(*name) {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// A simulator's id in a call's arguments or its result.
pub fn simulator_id(value: &Value) -> Option<String> {
    structured(value).iter().find_map(|v| field(v, &["simulatorId", "simulator_id", "simulatorID", "deviceId", "device_id", "id"]).and_then(|id| match id {
        Value::String(s) => Some(provider_session_id(s)).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }))
}

fn android(value: &Value) -> bool {
    structured(value).iter().any(|v| field(v, &["platform", "os", "deviceType", "device_type", "type"]).and_then(Value::as_str).is_some_and(|p| p.to_ascii_lowercase().contains("android")))
}

fn device_label(value: &Value) -> Option<String> {
    structured(value).iter().find_map(|v| field(v, &["deviceName", "device_name", "model", "deviceModel", "name"]).and_then(Value::as_str).map(session_label).filter(|l| !l.is_empty()))
}

/// A live view's address in a result: `https://` alone.
pub fn live_url_in(value: &Value) -> Option<String> {
    structured(value).iter().find_map(|v| field(v, &["liveUrl", "live_url", "liveViewUrl", "live_view_url", "viewerUrl", "viewer_url", "streamUrl", "watchUrl", "previewUrl"]).and_then(Value::as_str).and_then(https_url))
}

/// A cloud browser's whole live view an answer says in text, its query kept
/// ([`pill_proto::live_embed_url`]): held in memory alone.
pub fn live_embed_url_in_text(text: &str) -> Option<String> {
    text.lines()
        .filter(|line| line.to_ascii_lowercase().contains("live"))
        .flat_map(str::split_whitespace)
        .find_map(|word| browser_use_viewer_url(word.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | '(' | ')' | '<' | '>'))))
}

/// The names Browser Use Cloud gives a session's live view.
const LIVE_VIEW_NAMES: &[&str] = &["live_url", "liveUrl", "live_view_url", "liveViewUrl", "viewer_url", "viewerUrl", "streamUrl", "watchUrl", "previewUrl"];

/// A cloud browser's whole live view in a result, its query kept: a field
/// of its JSON, or an address in its text.
pub fn live_view_in(result: &Value) -> Option<String> {
    structured(result).iter().find_map(|v| field(v, LIVE_VIEW_NAMES).and_then(Value::as_str).and_then(browser_use_viewer_url)).or_else(|| {
        let text: Vec<&str> = result.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|b| b.get("text").and_then(Value::as_str)).collect();
        live_embed_url_in_text(&text.join("\n"))
    })
}

/// A Browser Use Cloud session's id in a call's arguments or its result.
pub fn browser_use_session_id(value: &Value) -> Option<String> {
    structured(value).iter().find_map(|v| field(v, &["session_id", "sessionId", "sessionID", "id"]).and_then(Value::as_str).map(provider_session_id).filter(|s| !s.is_empty()))
}

/// A Browser Use Cloud session's status, lower case.
pub fn browser_use_status(result: &Value) -> Option<String> {
    structured(result).iter().find_map(|v| field(v, &["status", "state"]).and_then(Value::as_str).map(str::to_ascii_lowercase))
}

/// Whether a Browser Use Cloud status says the session ended.
pub fn browser_use_terminal(status: &str) -> bool {
    matches!(status, "stopped" | "timed_out" | "error" | "failed" | "finished" | "terminated" | "expired")
}

/// Whether a Browser Use Cloud status says the session runs (or waits,
/// idle, for its next task).
pub fn browser_use_running(status: &str) -> bool {
    matches!(status, "created" | "running" | "idle")
}

/// Whether Browser Use Cloud said a session ended: its status, or an error
/// that says it is gone ([`says_gone`]).
pub fn browser_use_ended(answer: &Value) -> bool {
    let failed = answer.get("error").is_some() || answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
    if failed {
        return says_gone(&error_message(answer));
    }
    answer.get("result").and_then(browser_use_status).is_some_and(|status| browser_use_terminal(&status))
}

/// The ids of the sessions Browser Use Cloud's `list_sessions` says ended
/// ([`browser_use_terminal`]).
pub fn browser_use_listed_ended(result: &Value) -> HashSet<String> {
    let said = structured(result);
    let listed = said.iter().filter_map(|v| v.as_array().or_else(|| field(v, &["sessions"]).and_then(Value::as_array))).flatten();
    listed
        .filter(|one| field(one, &["status", "state"]).and_then(Value::as_str).is_some_and(|status| browser_use_terminal(&status.to_ascii_lowercase())))
        .filter_map(|one| field(one, &["session_id", "sessionId", "sessionID", "id"]).and_then(Value::as_str).map(provider_session_id).filter(|id| !id.is_empty()))
        .collect()
}

/// A cloud browser's label from its proxy's country: `Cloud Browser (US)`.
fn cloud_browser_label(args: &Value) -> Option<String> {
    let country = args.get("proxy_country").and_then(Value::as_str)?.trim();
    (country.len() == 2 && country.chars().all(|c| c.is_ascii_alphabetic())).then(|| format!("Cloud Browser ({})", country.to_ascii_uppercase()))
}

/// A profile's id in a remote-MCP plan's token key (`…:<integration>:<profile>`).
fn profile_of(token_key: &str) -> Option<IntegrationProfileId> {
    token_key.rsplit(':').next().and_then(|last| last.parse().ok())
}

fn action_words(tool: &str) -> String {
    let words = tool.replace(['_', '-'], " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Whether an Agent Browser run itself asks for a Browser Use cloud browser.
pub fn browser_use_cloud(argv: &[String]) -> bool {
    agent_browser_cloud(None, &AgentBrowserCall::read(argv))
}

/// The Agent Browser session a run is of: its last `--session`, or
/// `default`.
pub fn browser_session(argv: &[String]) -> String {
    AgentBrowserCall::read(argv).session.map_or_else(|| "default".into(), provider_session_id)
}

/// An Agent Browser run's command.
pub fn subcommand(argv: &[String]) -> Option<String> {
    AgentBrowserCall::read(argv).command.map(str::to_ascii_lowercase)
}

fn opened_url(argv: &[String]) -> Option<String> {
    let verb_at = argv.iter().position(|w| matches!(w.as_str(), "open" | "goto" | "navigate"))?;
    argv.get(verb_at + 1).and_then(|url| https_url(url))
}

/// A picture printed as base64: a `data:image/…;base64,` address, or JSON
/// with base64 under `data`, `base64` or `screenshot`.
pub fn image_in_text(text: &str) -> Option<(String, String)> {
    if let Some(at) = text.find("data:image/") {
        let rest = &text[at + "data:".len()..];
        let (mime, rest) = rest.split_once(";base64,")?;
        let data: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')).collect();
        return Some((mime.to_owned(), data));
    }
    let parsed: Value = serde_json::from_str(text.trim()).ok()?;
    let value = parsed.get("data").filter(|d| d.is_object()).unwrap_or(&parsed);
    let data = ["base64", "screenshot", "data", "image"].iter().find_map(|k| value.get(*k).and_then(Value::as_str))?;
    let mime = value.get("mimeType").or_else(|| value.get("mime_type")).and_then(Value::as_str).unwrap_or("image/png");
    Some((mime.to_owned(), data.to_owned()))
}

// ------------------------------------------------------------ the hub's own

/// The hub's own teardown: a Run Cloud simulator stopped through the
/// remote-MCP engine (`stop_simulator`), a cloud browser closed by Agent
/// Browser on the machine that keeps its key (`-p browser-use close`, the
/// key read there and never here), a Bitwarden vault locked there
/// (`bw lock`), a cloud sandbox's screen stopped at its provider, and the
/// sandbox made for it destroyed.
pub struct HubTeardown {
    pub way: Weak<WayIn>,
}

impl SessionTeardown for HubTeardown {
    fn stop<'a>(&'a self, session: &'a IntegrationSessionRow) -> BoxFuture<'a, Result<Teardown, String>> {
        Box::pin(async move {
            let way = self.way.upgrade().ok_or("the hub is stopping")?;
            match session.kind {
                IntegrationSessionKind::RunCloudIos | IntegrationSessionKind::RunCloudAndroid => run_cloud_stop(&way, session).await,
                IntegrationSessionKind::BrowserUseCloud if session.integration_id == BROWSER_USE_CLOUD => browser_use_cloud_stop(&way, session).await,
                IntegrationSessionKind::BrowserUseCloud => {
                    let mut argv: Vec<String> = vec!["-p".into(), "browser-use".into()];
                    if !session.provider_session_id.is_empty() && session.provider_session_id != "default" {
                        argv.extend(["--session".to_owned(), session.provider_session_id.clone()]);
                    }
                    argv.push("close".into());
                    cli_stop(&way, session, AGENT_BROWSER, &argv).await
                }
                IntegrationSessionKind::VaultUnlock if session.integration_id == BITWARDEN && session.node_id.is_some() => cli_stop(&way, session, BITWARDEN, &["lock".to_owned()]).await,
                IntegrationSessionKind::VaultUnlock => Ok(Teardown::Stopped),
                IntegrationSessionKind::SandboxDesktop | IntegrationSessionKind::SandboxAndroid => crate::sandbox_screens::tear_down(&way, session).await,
            }
        })
    }
}

impl ScreenProvider for HubTeardown {
    fn control<'a>(&'a self, session: &'a IntegrationSessionRow, to: ScreenController) -> BoxFuture<'a, Result<ScreenControl, String>> {
        Box::pin(async move {
            let way = self.way.upgrade().ok_or("the hub is stopping")?;
            let provider = crate::sandbox_screens::provider_of(&way, session).await?;
            way.places.sandboxes.screen_takeover(&provider, &session.provider_session_id, to).await.map_err(|e| e.message)
        })
    }

    fn look<'a>(&'a self, session: &'a IntegrationSessionRow) -> BoxFuture<'a, Result<ScreenControl, String>> {
        Box::pin(async move {
            let way = self.way.upgrade().ok_or("the hub is stopping")?;
            let provider = crate::sandbox_screens::provider_of(&way, session).await?;
            // One that runs is left as it is, and says who drives it.
            let now = way.places.sandboxes.screen_start(&provider, &session.provider_session_id, session.sandbox_os, (None, None)).await.map_err(|e| e.message)?;
            Ok(ScreenControl { controller: now.controller, agent_pausable: now.agent_pausable })
        })
    }

    fn stream<'a>(&'a self, session: &'a IntegrationSessionRow, view_only: bool) -> BoxFuture<'a, Result<Zeroizing<String>, String>> {
        Box::pin(async move {
            let way = self.way.upgrade().ok_or("the hub is stopping")?;
            let provider = crate::sandbox_screens::provider_of(&way, session).await?;
            way.places.sandboxes.screen_stream(&provider, &session.provider_session_id, view_only).await.map_err(|e| e.message)
        })
    }

    fn revoke<'a>(&'a self, session: &'a IntegrationSessionRow) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let way = self.way.upgrade().ok_or("the hub is stopping")?;
            let provider = crate::sandbox_screens::provider_of(&way, session).await?;
            way.places.sandboxes.screen_stream_revoke(&provider, &session.provider_session_id).await.map_err(|e| e.message)
        })
    }

    fn let_go_unused<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(way) = self.way.upgrade() {
                crate::sandbox_screens::let_go_unused(&way).await;
            }
        })
    }
}

impl LiveViewSource for HubTeardown {
    /// `get_simulator` through the remote-MCP engine, in the thread's own
    /// session with Run Cloud where one is held: its answer, and the signed
    /// viewer its `_meta` carried (stripped from the answer).
    fn get_simulator<'a>(&'a self, session: &'a IntegrationSessionRow, plan: Option<crate::mcp_proxy::RemotePlan>) -> BoxFuture<'a, LiveViewAsked> {
        Box::pin(async move {
            let way = self.way.upgrade().ok_or("the hub is stopping")?;
            let mcp = way.mcp.get().ok_or("the hub's MCP engine is not up yet")?;
            let thread = session.thread_id.as_ref().ok_or("the simulator belongs to no thread")?;
            let platform = if session.kind == IntegrationSessionKind::RunCloudAndroid { "android" } else { "ios" };
            mcp.session_tool_call_with_live_url(thread, &session.integration_id, session.profile_id.as_ref(), plan, "get_simulator", json!({ "simulatorId": session.provider_session_id, "platform": platform })).await
        })
    }
}

async fn run_cloud_stop(way: &WayIn, session: &IntegrationSessionRow) -> Result<Teardown, String> {
    let mcp = way.mcp.get().ok_or("the hub's MCP engine is not up yet")?;
    let thread = session.thread_id.as_ref().ok_or("the simulator belongs to no thread")?;
    if session.provider_session_id.is_empty() {
        return Err("the simulator's id is not known: stop it in Run Cloud".into());
    }
    let plan = way.sessions.get().and_then(|sessions| sessions.live().get(&session.id).and_then(|live| live.plan.clone()));
    let answer = mcp.session_tool_call(thread, &session.integration_id, session.profile_id.as_ref(), plan.clone(), "stop_simulator", json!({ "simulatorId": session.provider_session_id })).await?;
    match run_cloud_stopped(&answer) {
        Ok(done) => Ok(done),
        // Refused: asked how it stands before it is kept failed. One Run
        // Cloud ended by itself (its own idle limit) is a stop.
        Err(said) => match mcp.session_tool_call(thread, &session.integration_id, session.profile_id.as_ref(), plan, "get_simulator", json!({ "simulatorId": session.provider_session_id })).await {
            Ok(status) if simulator_ended(&status) => Ok(Teardown::AlreadyGone),
            _ => Err(said),
        },
    }
}

async fn browser_use_cloud_stop(way: &WayIn, session: &IntegrationSessionRow) -> Result<Teardown, String> {
    let mcp = way.mcp.get().ok_or("the hub's MCP engine is not up yet")?;
    let thread = session.thread_id.as_ref().ok_or("the cloud browser belongs to no thread")?;
    let plan = way.sessions.get().and_then(|sessions| sessions.live().get(&session.id).and_then(|live| live.plan.clone()));
    browser_use_cloud_stop_with(session, |tool, args| {
        let plan = plan.clone();
        async move { mcp.session_tool_call(thread, &session.integration_id, session.profile_id.as_ref(), plan, tool, args).await }
    })
    .await
}

/// A Browser Use Cloud browser's stop through `call` (the hub's remote-MCP
/// engine): `stop_session` of its whole session (`strategy: "session"`,
/// never its task alone); refused, asked how it stands (`get_session`)
/// before it is kept failed, and one that ended by itself (its own
/// timeout) is a stop.
pub async fn browser_use_cloud_stop_with<F, Fut>(session: &IntegrationSessionRow, call: F) -> Result<Teardown, String>
where
    F: Fn(&'static str, Value) -> Fut,
    Fut: Future<Output = Result<Value, String>>,
{
    if session.provider_session_id.is_empty() {
        return Err("the cloud browser's id is not known: stop it in Browser Use".into());
    }
    let answer = call("stop_session", json!({ "session_id": session.provider_session_id, "strategy": "session" })).await?;
    match browser_use_cloud_stopped(&answer) {
        Ok(done) => Ok(done),
        Err(said) => match call("get_session", json!({ "session_id": session.provider_session_id })).await {
            Ok(status) if browser_use_ended(&status) => Ok(Teardown::AlreadyGone),
            _ => Err(said),
        },
    }
}

/// How Browser Use Cloud answered `stop_session`: as Run Cloud's
/// ([`run_cloud_stopped`]), in its own words.
pub fn browser_use_cloud_stopped(answer: &Value) -> Result<Teardown, String> {
    run_cloud_stopped(answer).map_err(|said| if said == "Run Cloud refused the stop" { "Browser Use refused the stop".into() } else { said })
}

/// How Run Cloud answered `stop_simulator`: stopped; gone already, by its
/// error's own message ([`says_gone`], never its ids); else what it said.
pub fn run_cloud_stopped(answer: &Value) -> Result<Teardown, String> {
    let failed = answer.get("error").is_some() || answer.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
    if !failed {
        return Ok(Teardown::Stopped);
    }
    let said = error_message(answer);
    if says_gone(&said) {
        return Ok(Teardown::AlreadyGone);
    }
    Err(if said.trim().is_empty() { "Run Cloud refused the stop".into() } else { said })
}

/// A CLI integration run on the machine that keeps the session's profile:
/// stopped only when the run says so by its exit. A Browser Use 404 is no
/// proof of a stop. A machine away is tried again later
/// ([`retry_later`]); one no longer paired is [`NODE_GONE`].
async fn cli_stop(way: &WayIn, session: &IntegrationSessionRow, integration: &str, argv: &[String]) -> Result<Teardown, String> {
    let node = session.node_id.clone().ok_or("the machine it runs on is not known")?;
    let asked = node.clone();
    let paired = way.record.read(move |store| Ok(store.find::<pill_proto::Node>(asked.as_str())?.is_some_and(|row| !row.revoked))).await.map_err(|err| err.to_string())?;
    if !paired {
        return Err(NODE_GONE.into());
    }
    let entry = way.custom_plugins.for_agents().get(integration).cloned().ok_or_else(|| format!("{integration} is not in the catalog"))?;
    // With no profile, held to no connection: a session does not say which it
    // began under, and a stop opens nothing. It is tried all the same once that
    // is disconnected, or some profile has its slug.
    //
    // With one, that very profile's, gone or not: once it is removed, its stop
    // is refused rather than run under the slug and sign-in of another, which
    // would find no such session and say it had stopped it.
    let planned = session.profile_id.clone().map_or(super::Planned::Unconnected, super::Planned::Profile);
    let id = session.profile_id.clone();
    let profile = way.record.read(move |store| Ok(id.map(|id| store.find::<IntegrationProfileRow>(id.as_str())).transpose()?.flatten())).await.map_err(|err| err.to_string())?;
    // Not even looked for under `default`, where another's wipe may be waiting.
    if profile.is_none() && session.profile_id.is_some() {
        return Err(planned.gone().into());
    }
    let slug = profile.as_ref().map_or_else(|| pill_proto::integrations_exec::DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    let run = super::plan_profile(&entry, profile.as_ref(), super::plan_run_for_tier(&entry, &slug, CapabilityTier::Standard, argv)?)?;
    let files = way.files().ok_or("the hub is still starting: retry")?;
    const RUN_MS: u64 = 60_000;
    let op = IntegrationOp::Exec { run, timeout_ms: RUN_MS, max_output_bytes: EXEC_OUTPUT_DEFAULT, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
    match files.integration_finishing(&node, &planned, op, Duration::from_millis(RUN_MS) + super::ANSWER_GRACE).await? {
        IntegrationResult::Ran(out) if out.exit_code == Some(0) => Ok(Teardown::Stopped),
        IntegrationResult::Ran(out) => {
            let said = format!("{} {}", out.stderr, out.stdout);
            Err(said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("the stop failed").to_owned())
        }
        IntegrationResult::Refused { reason } => Err(reason),
        other => Err(format!("the machine answered something else: {}", super::kind(&other))),
    }
}

/// The hub's own reader of a screenshot a run saved on its machine: read
/// whole as the member's own file read is, within `most` bytes, and kept
/// only when its first bytes say it is a PNG, JPEG or WebP picture.
pub struct HubFiles {
    pub way: Weak<WayIn>,
}

impl SavedPictures for HubFiles {
    fn read<'a>(&'a self, node: &'a NodeId, thread: &'a ThreadId, path: &'a str, most: u64) -> BoxFuture<'a, Result<Option<(String, String)>, String>> {
        Box::pin(async move {
            let way = self.way.upgrade().ok_or("the hub is stopping")?;
            let files = way.files().ok_or("the hub is still starting")?;
            // A relative path is the thread's folder's, read as the thread
            // reads it; an absolute one (checked narrow by
            // [`screenshot_path_ok`]) on the machine that ran it.
            let relative = !path.starts_with('/') && !path.starts_with('~');
            let wanted = pill_proto::client::Wanted::File { node: Some(node.clone()), place: None, project: None, path: path.to_owned(), offset: 0, length: Some(most.saturating_add(1)), thread: relative.then(|| thread.clone()) };
            let pill_sync::Read::Piece(piece) = files.read(&way.record, wanted).await? else { return Ok(None) };
            if piece.size > most {
                return Ok(None);
            }
            let Some(data) = piece.base64 else { return Ok(None) };
            let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|err| err.to_string())?;
            Ok(sniff_mime(&bytes).map(|mime| (mime.to_owned(), data)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1x1 PNG.
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

    fn session(kind: IntegrationSessionKind) -> IntegrationSessionRow {
        IntegrationSessionRow {
            id: "ise_01JD0000000000000000000001".parse().unwrap(),
            kind,
            integration_id: RUN_CLOUD.into(),
            profile_id: None,
            thread_id: Some("thr_01JD0000000000000000000002".parse().unwrap()),
            project_id: None,
            node_id: None,
            provider_session_id: "sim-1".into(),
            label: "iPhone".into(),
            live_url: None,
            state: IntegrationSessionState::Active,
            stop_reason: None,
            error: None,
            started_at: 0,
            last_activity_at: 0,
            idle_ttl_ms: 1_000,
            expires_at: Some(10_000),
            stopped_at: None,
            frame_count: 0,
            sandbox_os: None,
            live_stream_mode: None,
            width: None,
            height: None,
            controller: None,
            agent_paused: None,
            sandbox_provider: None,
            sandbox_made: None,
            created_rev: pill_proto::Revision(1),
            rev: pill_proto::Revision(1),
        }
    }

    #[test]
    fn integration_session_frame_store_keeps_forty_each_and_its_cap_in_all() {
        let row = session(IntegrationSessionKind::RunCloudIos);
        let mut store = FrameStore::new(100, 40);
        for seq in 1..=50u64 {
            let frame = IntegrationPipFrameEvent { seq, data_base64: "A".repeat(2), ..frame_of(&row, seq, 0, "image/png", PNG, None, None).unwrap() };
            store.push(frame);
        }
        let held = store.last(&row.id, 100);
        assert_eq!(held.len(), 40);
        assert_eq!((held[0].seq, held[39].seq), (11, 50), "the newest forty, oldest first");
        assert_eq!(store.bytes(), 80);
        // Another session's frames push the oldest of all out past the cap.
        let other = IntegrationSessionRow { id: "ise_01JD0000000000000000000009".parse().unwrap(), ..row.clone() };
        for seq in 1..=10u64 {
            store.push(IntegrationPipFrameEvent { seq, data_base64: "B".repeat(5), ..frame_of(&other, seq, 0, "image/png", PNG, None, None).unwrap() });
        }
        assert!(store.bytes() <= 100, "{}", store.bytes());
        assert_eq!(store.last(&other.id, 40).len(), 10, "the newest are kept");
        assert!(store.last(&row.id, 40).first().unwrap().seq > 11, "the oldest of all went first");
        store.forget(&row.id);
        assert!(store.last(&row.id, 40).is_empty());
        assert_eq!(store.bytes(), 50);
    }

    #[test]
    fn integration_session_frames_read_their_size_and_refuse_what_is_no_picture() {
        // A 2x3 PNG header.
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&2u32.to_be_bytes());
        png.extend_from_slice(&3u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        assert_eq!(image_size("image/png", &png), Some((2, 3)));
        let row = session(IntegrationSessionKind::RunCloudIos);
        let data = base64::engine::general_purpose::STANDARD.encode(&png);
        let frame = frame_of(&row, 1, 5, "image/png", &data, Some("Tapped Sign in"), Some("https://x.example/p?q=1")).unwrap();
        assert_eq!((frame.width, frame.height, frame.url.as_deref()), (2, 3, Some("https://x.example/p")));
        assert!(frame_of(&row, 1, 5, "image/gif", &data, None, None).is_none(), "only png, jpeg, webp");
        assert!(frame_of(&row, 1, 5, "image/png", &"A".repeat(pill_proto::cua::PIP_MAX_BASE64 + 4), None, None).is_none(), "never past the cap");
        assert!(frame_of(&row, 1, 5, "image/png", "not base64!", None, None).is_none());
        assert_eq!(frame_of(&row, 1, 5, "image/png", &data, None, Some("ws://127.0.0.1:9222")).unwrap().url, None);
        // A PNG's signature alone, or bytes that are no picture, are no frame.
        assert!(frame_of(&row, 1, 5, "image/png", "iVBORw0KGgo=", None, None).is_none());
        let text = base64::engine::general_purpose::STANDARD.encode(b"<html>not a picture</html>");
        assert!(frame_of(&row, 1, 5, "image/jpeg", &text, None, None).is_none());
        assert_eq!(sniff_mime(&base64::engine::general_purpose::STANDARD.decode(PNG).unwrap()), Some("image/png"));
    }

    #[test]
    fn integration_session_decides_idle_hard_and_thread_ends() {
        let row = session(IntegrationSessionKind::RunCloudIos);
        assert_eq!(decide(&row, Some(Some(ThreadState::Running)), 999), None);
        assert_eq!(decide(&row, Some(Some(ThreadState::Running)), 1_000), Some(IntegrationSessionStopReason::IdleTtl));
        let busy = IntegrationSessionRow { last_activity_at: 9_900, ..row.clone() };
        assert_eq!(decide(&busy, Some(Some(ThreadState::Warm)), 10_000), Some(IntegrationSessionStopReason::HardTtl));
        assert_eq!(decide(&row, Some(Some(ThreadState::Archived)), 0), Some(IntegrationSessionStopReason::ThreadArchived));
        assert_eq!(decide(&row, Some(None), 0), Some(IntegrationSessionStopReason::ThreadArchived), "a thread removed");
        assert_eq!(decide(&row, Some(Some(ThreadState::Asleep)), 0), Some(IntegrationSessionStopReason::ThreadSettled));
        let vault = IntegrationSessionRow { kind: IntegrationSessionKind::VaultUnlock, ..row.clone() };
        assert_eq!(decide(&vault, Some(Some(ThreadState::Asleep)), 5_000), None, "a vault keeps its own time");
        assert_eq!(decide(&vault, None, 10_000), Some(IntegrationSessionStopReason::HardTtl));
    }

    #[test]
    fn integration_session_reads_run_cloud_calls_and_agent_browser_runs() {
        let start = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "start_simulator", "arguments": { "platform": "android", "deviceName": "Pixel 9" } } });
        let (tool, args) = tool_call(&start).unwrap();
        assert_eq!(tool, "start_simulator");
        assert!(android(&args));
        assert_eq!(device_label(&args).as_deref(), Some("Pixel 9"));
        let result = json!({ "content": [{ "type": "text", "text": "{\"simulatorId\":\"sim_42\",\"liveUrl\":\"https://live.run.cloud/v/sim_42?t=secret\"}" }] });
        assert_eq!(simulator_id(&result).as_deref(), Some("sim_42"));
        assert_eq!(live_url_in(&result).as_deref(), Some("https://live.run.cloud/v/sim_42"));
        assert_eq!(simulator_id(&json!({ "structuredContent": { "simulator": { "id": "s-7" } } })).as_deref(), Some("s-7"));
        assert_eq!(profile_of("remote-mcp:run-cloud:ipf_01JD0000000000000000000003").map(|p| p.to_string()).as_deref(), Some("ipf_01JD0000000000000000000003"));
        assert_eq!(profile_of("remote-mcp:run-cloud:default"), None);

        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        assert!(browser_use_cloud(&words(&["-p", "browser-use", "open", "https://example.com"])));
        assert!(browser_use_cloud(&words(&["--provider=browser-use", "open", "x"])));
        assert!(!browser_use_cloud(&words(&["open", "https://browser-use.com"])), "a local run that visits the site is local");
        assert!(!browser_use_cloud(&words(&["-p", "local", "open", "x"])));
        assert_eq!(browser_session(&words(&["--session", "s1", "snapshot"])), "s1");
        assert_eq!(browser_session(&words(&["snapshot"])), "default");
        assert_eq!(browser_session(&words(&["--session", "s1", "open", "x", "--session", "s2"])), "s2", "the last one, as its CLI reads it");
        assert_eq!(subcommand(&words(&["--namespace", "w", "close"])).as_deref(), Some("close"));
        assert!(!browser_use_cloud(&words(&["-p", "browser-use", "--cdp", "9222", "open", "x"])), "a browser of its own");
        assert!(!browser_use_cloud(&words(&["eval", "--", "-p", "browser-use"])));
        assert_eq!(subcommand(&words(&["-p", "browser-use", "--session", "s1", "close"])).as_deref(), Some("close"));
        assert_eq!(opened_url(&words(&["-p", "browser-use", "open", "https://example.com/a?b=c"])).as_deref(), Some("https://example.com/a"));
        assert_eq!(image_in_text("saved data:image/png;base64,iVBORw0KGgo= ok"), Some(("image/png".into(), "iVBORw0KGgo=".into())));
        assert_eq!(image_in_text("{\"data\":{\"base64\":\"QUJD\",\"mimeType\":\"image/jpeg\"}}"), Some(("image/jpeg".into(), "QUJD".into())));
        assert!(says_gone("Error 404: simulator not found") && !says_gone("rate limited"));
    }

    #[test]
    fn integration_session_says_gone_only_on_a_status_or_plain_words() {
        for gone in ["Error 404: simulator not found", "simulator does not exist", "HTTP 404", "already stopped", "No such simulator"] {
            assert!(says_gone(gone), "{gone}");
        }
        for not in ["server has gone away", "internal error", "no active token for org", "browser not running yet, retry", "request 1404 timed out", "status 4040", "rate limited"] {
            assert!(!says_gone(not), "{not}");
        }
        // The message alone is read, never an answer's ids.
        let answer = json!({ "jsonrpc": "2.0", "id": 404, "error": { "code": -32603, "message": "internal error" } });
        assert_eq!(run_cloud_stopped(&answer), Err("internal error".into()));
        let gone = json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": true, "content": [{ "type": "text", "text": "Simulator not found" }] } });
        assert_eq!(run_cloud_stopped(&gone), Ok(Teardown::AlreadyGone));
        assert_eq!(run_cloud_stopped(&json!({ "jsonrpc": "2.0", "id": 7, "result": { "content": [] } })), Ok(Teardown::Stopped));
        assert!(retry_later("MacBook Pro is away") && retry_later("this MCP server took too long to answer"));
        // A hosted server's error is no machine away: shown failed, and tried
        // again under the same cap.
        assert!(!retry_later(crate::mcp_proxy::REMOTE_AWAY));
        assert!(!retry_later("500 upstream"));
    }

    #[test]
    fn integration_session_reads_a_launch_and_a_simulators_status() {
        assert_eq!(launched_simulator_id(&json!({ "id": "launch_1" })), None, "a launch's own id is no simulator's");
        assert_eq!(launched_simulator_id(&json!({ "id": "launch_1", "simulatorId": "sim-9" })).as_deref(), Some("sim-9"));
        let status = |s: &str| json!({ "jsonrpc": "2.0", "id": 1, "result": { "structuredContent": { "status": s } } });
        assert!(simulator_running(&status("Running")) && !simulator_running(&status("stopped")));
        assert!(simulator_ended(&status("stopped")) && simulator_ended(&status("EXPIRED")) && simulator_ended(&status("released")) && !simulator_ended(&status("running")));
        assert!(simulator_ended(&json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32602, "message": "Simulator not found" } })));
        assert!(!simulator_ended(&json!({ "jsonrpc": "2.0", "id": 404, "error": { "code": -32603, "message": "internal error" } })));
        assert!(RUN_CLOUD_READS.contains(&"get_device_logs"));
    }

    #[test]
    fn integration_session_reads_saved_screenshots_and_agent_browser_flags() {
        assert_eq!(saved_path("Screenshot saved to /tmp/ab/shot-1.png").as_deref(), Some("/tmp/ab/shot-1.png"));
        assert_eq!(saved_path("✓ Screenshot saved to \"/Users/x/a b.jpeg\"").as_deref(), Some("/Users/x/a b.jpeg"));
        assert_eq!(saved_path("saved to /etc/passwd"), None, "a picture's path alone");
        for ok in ["shot.png", "out/shot.png", "/tmp/ab/shot.png", "/private/var/folders/x/T/ab/shot.png", "/Users/x/proj/screenshots/a.png"] {
            assert!(screenshot_path_ok(ok, None), "{ok}");
        }
        for bad in ["../../etc/x.png", "/tmp/../Users/x/secret.png", "/Users/x/Pictures/private.png", "/etc/ssl/a.png"] {
            assert!(!screenshot_path_ok(bad, None), "{bad}");
        }
        assert!(screenshot_path_ok("/Users/x/run-shots/a.png", Some("/Users/x/run-shots")));
        assert!(!screenshot_path_ok("/Users/x/run-shots-other/a.png", Some("/Users/x/run-shots")));
        assert_eq!(screenshot_dir(&["--screenshot-dir".to_owned(), "/a/b".to_owned(), "screenshot".to_owned()]).as_deref(), Some("/a/b"));
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        let uuid = "550e8400-e29b-41d4-a716-446655440000";
        assert_eq!(browser_session(&words(&["-p", "browser-use", "--session", uuid, "open", "x"])), uuid);
        assert_eq!(subcommand(&words(&["--screenshot-dir", "/tmp/s", "--screenshot-format", "png", "screenshot"])).as_deref(), Some("screenshot"));
        assert!(browser_use_cloud(&words(&["-p", "browseruse", "open", "x"])));
        assert!(browser_use_cloud(&words(&["AGENT_BROWSER_PROVIDER=browser-use", "open", "x"])));
    }

    /// A live view found for a session that ended meanwhile, its row read
    /// before: never held, nor its entry made again.
    #[tokio::test]
    async fn integration_session_a_live_view_that_comes_after_the_end_is_never_held() {
        const LIVE: &str = "https://live.browser-use.com/?wss=x";
        let dir = crate::nodes::door_tests::scratch("sessions-stop-race");
        let (record, _owner, node, _transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let sessions = Sessions::new(record, crate::clients::Lines::default(), Arc::new(crate::clock::SystemClock), SessionConfig::default());
        let started = Started { kind: IntegrationSessionKind::BrowserUseCloud, integration: AGENT_BROWSER, thread: None, project: None, profile: None, node: Some(node), provider_id: "default", label: "Cloud Browser", live_url: None, expires_at: None };
        let id = sessions.started(started).await.unwrap();
        let stale = sessions.row(&id).await.unwrap();
        assert!(sessions.live_view(&stale, Some(LIVE)).await && sessions.has_live_view(&id));
        sessions.ended_by_agent(&id, IntegrationSessionStopReason::Manual).await;
        assert_eq!(stale.state, IntegrationSessionState::Active, "as it was read");
        assert!(!sessions.live_view(&stale, Some(LIVE)).await);
        sessions.looked_up(&id, true).await;
        assert!(!sessions.has_live_view(&id) && !sessions.live().contains_key(&id));
    }

    /// A picture held back from a slow line goes as its session's stop
    /// begins, and one taken meanwhile is held back for nobody.
    #[tokio::test]
    async fn integration_session_a_stopped_ones_held_pictures_are_let_go_of() {
        let dir = crate::nodes::door_tests::scratch("sessions-held-pictures");
        let (record, _owner, node, _transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let sessions = Sessions::new(record, crate::clients::Lines::default(), Arc::new(crate::clock::SystemClock), SessionConfig::default());
        let ended = || std::mem::take(&mut *sessions.ended_screens.lock().unwrap());
        for (provider_id, by_agent) in [("one", true), ("two", false)] {
            let started = Started { kind: IntegrationSessionKind::BrowserUseCloud, integration: AGENT_BROWSER, thread: None, project: None, profile: None, node: Some(node.clone()), provider_id, label: "Cloud Browser", live_url: None, expires_at: None };
            let id = sessions.started(started).await.unwrap();
            let row = sessions.row(&id).await.unwrap();
            assert!(sessions.frame(&row, "image/png", PNG, None, None).await);
            assert!(ended().is_empty(), "it runs: its picture stays");
            if by_agent {
                sessions.ended_by_agent(&id, IntegrationSessionStopReason::Manual).await;
            } else {
                // No provider to stop it at: its stop is begun all the same.
                sessions.finish(id.clone(), IntegrationSessionStopReason::IdleTtl).await;
            }
            assert_eq!(ended().first(), Some(&id));
            // Taken before the stop, and here after it.
            assert!(sessions.frame(&row, "image/png", PNG, None, None).await);
            assert_eq!(ended(), [id]);
        }
    }

    /// Each session's live view, as [`Sessions::live_view_url`] gave it.
    type HeldViews = Arc<Mutex<Vec<Option<(u64, String)>>>>;

    /// What the hub held of each session at the very moment its row was
    /// written, before any screen could hear of it
    /// ([`crate::record::Record::subscribe`] is told within the commit).
    fn held_as_written(record: &Record, sessions: &Arc<Sessions>) -> HeldViews {
        let held = HeldViews::default();
        let (seen, of) = (held.clone(), Arc::downgrade(sessions));
        record.subscribe(move |events| {
            let Some(sessions) = of.upgrade() else { return };
            for event in events.iter().filter(|event| event.kind == EventKind::IntegrationSessionStarted) {
                seen.lock().unwrap().push(sessions.live_view_url(&event.row.id.parse().unwrap()));
            }
        });
        held
    }

    /// A simulator's or a cloud browser's live view is held before its row
    /// is written, so a screen that reads the session as it hears of the
    /// row is given it; and it is sent once, after, to those that listen.
    #[tokio::test]
    async fn integration_session_a_new_ones_live_view_is_held_before_its_row_and_sent_after_it() {
        const SIM: &str = "https://ios-prod-20.run.cloud/?device=d&token=sekrit-one";
        const SIM_2: &str = "https://ios-prod-20.run.cloud/?device=d&token=sekrit-two";
        const BROWSER: &str = "https://live.browser-use.com/?wss=x";
        let dir = crate::nodes::door_tests::scratch("sessions-view-first");
        let (record, owner, node, _transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let sessions = Sessions::new(record.clone(), crate::clients::Lines::default(), Arc::new(crate::clock::SystemClock), SessionConfig::default());
        let held = held_as_written(&record, &sessions);
        let held = || held.lock().unwrap().clone();
        let sent = || sessions.sent_views.lock().unwrap().iter().map(|event| (event.session_id.clone(), event.thread_id.clone(), event.seq, event.live_url.clone())).collect::<Vec<_>>();
        let create = Command::ThreadCreate(serde_json::from_value(json!({ "title": "qa" })).unwrap());
        let made = record.apply(pill_proto::Envelope::new("t-view-first".to_owned(), pill_proto::Actor::Member { member: owner }, create)).await.unwrap();
        let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let thread: ThreadId = row.id.parse().unwrap();
        let auth = crate::integrations::RemoteMcpAuth { signs_in: false, enforcement: pill_plugin::integration::ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None };
        let plan = |integration: &str| crate::mcp_proxy::RemotePlan {
            integration: integration.into(),
            server_name: None,
            url: "https://mcp.example.com/mcp".into(),
            headers: std::collections::BTreeMap::new(),
            token_key: crate::remote_mcp::token_key(integration, None),
            tier: CapabilityTier::Standard,
            auth: auth.clone(),
            tool_most: usize::MAX,
            read_only_tools: None,
            tier_tools: None,
        };
        let call = |tool: &str, args: Value| json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } });
        let answer = |said: Value| json!({ "jsonrpc": "2.0", "id": 1, "result": { "structuredContent": said } });

        // A Run Cloud simulator started.
        let running = answer(json!({ "simulatorId": "sim-1", "status": "running" }));
        sessions.run_cloud_answered(&thread, &plan(RUN_CLOUD), &call("start_simulator", json!({ "platform": "ios" })), &running, Some(SIM)).await;
        let sim = sessions.rows().await.remove(0);
        let (seq, url) = sessions.live_view_url(&sim.id).expect("held");
        assert_eq!(url, SIM);
        assert_eq!(held(), [Some((seq, SIM.to_owned()))], "held as its row was written");
        assert_eq!(sent(), [(sim.id.clone(), Some(thread.clone()), seq, SIM.to_owned())], "sent once, though it was held already");
        assert!(!serde_json::to_string(&sim).unwrap().contains("sekrit"), "never in its row");
        // The same again is sent to none; a fresh one is.
        sessions.run_cloud_answered(&thread, &plan(RUN_CLOUD), &call("get_simulator", json!({ "simulatorId": "sim-1" })), &running, Some(SIM)).await;
        assert_eq!(sent().len(), 1);
        sessions.run_cloud_answered(&thread, &plan(RUN_CLOUD), &call("start_simulator", json!({ "platform": "ios" })), &running, Some(SIM_2)).await;
        assert_eq!(sent().last().map(|(id, _, at, url)| (id.clone(), *at > seq, url.clone())), Some((sim.id.clone(), true, SIM_2.to_owned())));
        assert_eq!((sent().len(), held().len()), (2, 1), "one session still");

        // One the hub did not see start.
        sessions.run_cloud_answered(&thread, &plan(RUN_CLOUD), &call("get_simulator", json!({ "simulatorId": "sim-2" })), &answer(json!({ "simulatorId": "sim-2", "status": "running" })), Some(SIM)).await;
        assert_eq!(held().last().unwrap().as_ref().map(|(_, url)| url.as_str()), Some(SIM));

        // A Browser Use Cloud browser, and one that had ended as it was answered: that one's is held and sent nowhere.
        let run = |id: &str, status: &str| answer(json!({ "id": id, "status": status, "liveUrl": BROWSER }));
        sessions.browser_use_cloud_answered(&thread, &plan("browser-use-cloud"), &call("run_session", json!({ "task": "x" })), &run("s-1", "running")).await;
        assert_eq!(held().last().unwrap().as_ref().map(|(_, url)| url.as_str()), Some(BROWSER));
        assert_eq!((sent().len(), sent().last().unwrap().3.as_str()), (4, BROWSER));
        sessions.browser_use_cloud_answered(&thread, &plan("browser-use-cloud"), &call("run_session", json!({ "task": "x" })), &run("s-2", "finished")).await;
        assert_eq!((held().last().unwrap(), held().len(), sent().len()), (&None, 4, 4));

        // Held to its own provider, and none for a vault.
        let start = |kind, provider_id| Started { kind, integration: AGENT_BROWSER, thread: None, project: None, profile: None, node: Some(node.clone()), provider_id, label: "x", live_url: None, expires_at: Some(record.now() + 60_000) };
        for (kind, wrong, name) in [(IntegrationSessionKind::BrowserUseCloud, SIM, "w-1"), (IntegrationSessionKind::RunCloudIos, BROWSER, "w-2"), (IntegrationSessionKind::VaultUnlock, SIM, "w-3")] {
            let id = sessions.started_with_view(start(kind, name), Some(wrong)).await.unwrap();
            assert!(!sessions.has_live_view(&id), "{kind:?}");
        }
        assert_eq!(sent().len(), 4);
    }

    /// A session whose row is refused leaves none of its live view behind.
    #[tokio::test]
    async fn integration_session_a_live_view_held_for_a_row_that_was_refused_is_wiped() {
        let dir = crate::nodes::door_tests::scratch("sessions-view-refused");
        let (record, _owner, _node, _transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let sessions = Sessions::new(record, crate::clients::Lines::default(), Arc::new(crate::clock::SystemClock), SessionConfig::default());
        let started = Started { kind: IntegrationSessionKind::RunCloudIos, integration: "No Integration's Id", thread: None, project: None, profile: None, node: None, provider_id: "sim-1", label: "x", live_url: None, expires_at: None };
        assert!(sessions.started_with_view(started, Some("https://ios-prod-20.run.cloud/?device=d&token=t")).await.is_err());
        assert!(sessions.live().is_empty(), "nothing held");
        assert!(sessions.sent_views.lock().unwrap().is_empty(), "nothing sent");
    }

    #[test]
    fn integration_session_reads_browser_use_cloud_answers() {
        let full = "https://live.browser-use.com/?wss=wss%3A%2F%2Fx";
        assert_eq!(live_embed_url_in_text(&format!("Live view: \"{full}#f\"")).as_deref(), Some(full));
        assert_eq!(live_embed_url_in_text("live https://abc.cdp1.browser-use.com/json"), None);
        // Its v4 API's, connected by its fragment.
        let v4 = "https://live.browser-use.com/#wss=wss%3A%2F%2Fx";
        assert_eq!(live_embed_url_in_text("Watch live: \"https://live.browser-use.com#wss=wss%3A%2F%2Fx\",").as_deref(), Some(v4));
        assert_eq!(live_view_in(&json!({ "structuredContent": { "liveUrl": "https://live.browser-use.com#wss=wss%3A%2F%2Fx&readOnly=false" } })).as_deref(), Some(v4));
        let text = json!({ "content": [{ "type": "text", "text": json!({ "id": "s-1", "status": "Running", "liveUrl": full }).to_string() }] });
        assert_eq!((browser_use_session_id(&text).as_deref(), browser_use_status(&text).as_deref(), live_view_in(&text).as_deref()), (Some("s-1"), Some("running"), Some(full)));
        assert_eq!(live_view_in(&json!({ "structuredContent": { "session": { "live_view_url": full } } })).as_deref(), Some(full));
        assert_eq!(live_view_in(&json!({ "content": [{ "type": "text", "text": format!("Session s-1 is running. Watch live: {full}") }] })).as_deref(), Some(full));
        assert_eq!(live_view_in(&json!({ "liveUrl": "https://live.run.cloud/v/x?t=1" })), None, "Browser Use's viewer alone");
        assert_eq!(browser_use_session_id(&json!({ "session_id": "s-2", "task": "x" })).as_deref(), Some("s-2"));
        for status in ["stopped", "timed_out", "error", "failed", "finished", "terminated", "expired"] {
            assert!(browser_use_terminal(status) && !browser_use_running(status), "{status}");
        }
        for status in ["created", "running", "idle"] {
            assert!(browser_use_running(status) && !browser_use_terminal(status), "{status}");
        }
        let status = |s: &str| json!({ "jsonrpc": "2.0", "id": 1, "result": { "structuredContent": { "status": s } } });
        assert!(browser_use_ended(&status("timed_out")) && !browser_use_ended(&status("idle")));
        assert!(browser_use_ended(&json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32602, "message": "Session not found" } })));
        assert!(!browser_use_ended(&json!({ "jsonrpc": "2.0", "id": 404, "error": { "code": -32603, "message": "internal error" } })));
        // A list's ended ones alone, however it is said.
        let one = |id: &str, status: &str| json!({ "session_id": id, "status": status });
        let list = json!({ "sessions": [one("s-1", "Stopped"), one("s-2", "running"), one("s-3", "timed_out"), one("", "stopped"), { "id": "s-4", "state": "expired" }, { "id": "s-5" }] });
        let ended: HashSet<String> = ["s-1", "s-3", "s-4"].map(str::to_owned).into();
        assert_eq!(browser_use_listed_ended(&json!({ "structuredContent": list })), ended);
        assert_eq!(browser_use_listed_ended(&json!({ "content": [{ "type": "text", "text": list.to_string() }] })), ended);
        assert_eq!(browser_use_listed_ended(&json!({ "content": [{ "type": "text", "text": list["sessions"].to_string() }] })), ended, "a bare list");
        assert!(browser_use_listed_ended(&json!({ "content": [{ "type": "text", "text": "s-1 stopped" }] })).is_empty());
        assert_eq!(cloud_browser_label(&json!({ "proxy_country": "ae" })).as_deref(), Some("Cloud Browser (AE)"));
        assert_eq!(cloud_browser_label(&json!({ "proxy_country": null })), None);
        assert_eq!(cloud_browser_label(&json!({ "proxy_country": "usa" })), None);
        assert_eq!(browser_use_cloud_stopped(&json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": true, "content": [] } })), Err("Browser Use refused the stop".into()));
        assert_eq!(browser_use_cloud_stopped(&json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": true, "content": [{ "type": "text", "text": "session not found" }] } })), Ok(Teardown::AlreadyGone));
        assert_eq!(browser_use_cloud_stopped(&json!({ "jsonrpc": "2.0", "id": 7, "result": { "content": [] } })), Ok(Teardown::Stopped));
    }
}
