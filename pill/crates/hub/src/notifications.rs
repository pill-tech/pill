//! The hub's notifications: what reaches a member's devices when something
//! wants him, held to his choices.
//!
//! - **What sets one off.** The record's committed events, read as they are
//!   appended ([`Record::subscribe`]), never from inside a turn: a notice
//!   posted, an ask raised (or passed on to the member, or released), a Home
//!   thread's or a discussion's turn ended (one of the member's Discussions,
//!   or, quietly and within limits, one of the project's Agent Activity), a
//!   task closed or stuck, a release found to update to, a test asked for; and, told by the channels, a
//!   new sender waiting where no line reaches the owner
//!   ([`Notifications::sender_waiting`]). An ask answered or withdrawn, or a notice dismissed, takes
//!   its notification off every device ([`DISMISS_KIND`]); so does a release
//!   whose update began, or that is offered no more.
//! - **Whether it goes, and where.** [`evaluate_notification`], pure: the
//!   member's master switch, the project's *Can notify you* (and its agents'
//!   pings), his per-project and per-device overrides, each category, quiet
//!   hours (blocking asks and the assistant's In-app messages through when
//!   he says so), and a device kept quiet while another of his is in use;
//!   and the assistant's In-app message kept off a device that has the chat
//!   open ([`Suppressed::ViewingChat`]).
//! - **As each device has it.** [`shape`], pure: the badge its
//!   [`BadgeSource`](pill_proto::notifications::BadgeSource) counts (open
//!   asks, the assistant's unread In-app messages), its words kept off a
//!   lock screen when it says so ([`PRIVATE_BODY`]), and its sound.
//! - **The In-app chat.** The assistant's messages notify as
//!   [`NotificationCategory::InAppAssistant`], collapsed on one id
//!   ([`crate::in_app::notification_collapse_id`]) with a lock-screen reply;
//!   the member reading the chat (`member.in_app_read`) takes them off every
//!   device and sets each badge again, as does an edit or an unsend that
//!   leaves none unread; one that moves the unread count otherwise sets the
//!   badges alone, and takes the notification off a device whose
//!   notification says the message taken back. A count that rose is pushed
//!   only where a new message would be. A message the chat draws nothing for
//!   is told of nowhere.
//! - **How.** Live, to each connected screen that takes notifications
//!   (`notifications_v1`: a desktop app shows the system's own); and as a
//!   push to each registered device not connected, sealed for that device
//!   alone (`pill.push.v1`, [`crate::push_crypto`]) and sent through the
//!   pill.link relay the owner keeps on (`POST /v1/push/send`, signed with
//!   the hub's relay key). The relay, Apple and Google see an opaque
//!   envelope. A token the relay says is dead is let go. A push the relay
//!   cannot take now ([`RelayAnswer::busy`]) is tried again, [`PUSH_TRIES`]
//!   times in all, no sooner than its `Retry-After` asks
//!   ([`push_retry_in`]), and only while it is still wanted: held to the
//!   member's choices as they are then ([`Notifications::push_again`]).
//! - **Plain words.** A notification's title and body are read as plain
//!   words before they are cut ([`plain`]): a lock screen, a banner and a
//!   toast draw text as it is, so no `**`, code tick or link target of an
//!   agent's markdown stands there, nor takes the room the words need.
//! - **Sealed projects.** A project in a sealed compartment notifies with
//!   its kind alone: no title, no words, no project name on a lock screen.
//! - **Agents.** [`TOOL`] (`notify_user`): an agent pings the member itself,
//!   held to the same choices plus `agent_pings`, rate limited (3 a thread in
//!   10 minutes, 10 a project in an hour) and deduplicated (15 minutes a
//!   `dedupe_key`). It is told what happened, never a device, a token or a
//!   system.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::notifications::{
    ClientNotification, DevicePushMeta, DeviceSetPushMeta, Focus, MemberNotificationPrefs, NotificationCategory, NotificationChannel, NotifyDismiss, PreviewPrivacy, ProjectNotificationPolicy, PushEnvironment, PushProvider, QuickApprove, QuickReply,
    RegisterPush, DISMISS_KIND, IN_APP_SURFACE, NOTIFICATIONS_FEATURE, PRIVATE_BODY,
};
use pill_proto::wire::ToolSpec;
use pill_proto::{Ask, AskId, AskState, Compartment, DeliverablePin, Device, DeviceId, Event, EventKind, HowEnded, Item, Member, MemberId, Millis, Notice, ParentAs, PartSpec, PinSubject, Project, ProjectId, ProjectRole, Role, RoleId, SidebarPage, Thread, ThreadId, ThreadOrigin, ThreadState, Workspace, WORKSPACE_KEY};
use serde_json::{json, Value};
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

use crate::clients::Lines;
use crate::clock::Clock;
use crate::keys::Keys;
use crate::push_crypto::{self, PushParams, PushPriority};
use crate::record::Record;

/// The tool an agent pings the member with.
pub const TOOL: &str = "notify_user";
/// Why a workspace routine's run (or a helper or handoff under one) is
/// refused [`TOOL`] when it calls it anyway: what it found goes to the
/// owner's assistant, which decides what reaches him.
pub const WORKSPACE_ROUTINE_NOTIFY_REFUSED: &str =
    "workspace routines cannot notify the member directly: hand actionable findings to the owner's assistant with `assistant_a2a_send` (leaving `to` out) so it checks context first";
/// The most characters a ping's title holds.
pub const TITLE_MOST: usize = 80;
/// The most characters a ping's body holds.
pub const BODY_MOST: usize = 240;
/// The most of a view's title an ask's push names (`via view "<Title>"`).
const VIEW_TITLE_MOST: usize = 48;
/// The most characters a `dedupe_key` holds.
pub const DEDUPE_KEY_MOST: usize = 64;
/// The most characters a `deep_link` holds.
pub const DEEP_LINK_MOST: usize = 512;
/// Pings one thread sends in [`THREAD_WINDOW`], at most.
pub const THREAD_PINGS_MOST: usize = 3;
pub const THREAD_WINDOW: Millis = 10 * 60 * 1000;
/// Pings one project's threads send in [`PROJECT_WINDOW`], at most.
pub const PROJECT_PINGS_MOST: usize = 10;
pub const PROJECT_WINDOW: Millis = 60 * 60 * 1000;
/// A ping with a `dedupe_key` sent again within this is not sent.
pub const DEDUPE_WINDOW: Millis = 15 * 60 * 1000;
/// The sound a quiet notification asks for: none (the devices read `none`
/// as silent, anything else as the default sound).
pub const QUIET_SOUND: &str = "none";
/// A device that said it is in use and said nothing since is taken as in
/// use for this long at most (its line closing says it is not, at once).
pub const FOCUS_HELD: Millis = 30 * 60 * 1000;
/// How long a push to the relay may take.
pub const RELAY_WITHIN: Duration = Duration::from_secs(10);
/// How many pushes are on their way at once.
pub const PUSHES_AT_ONCE: usize = 16;
/// How many times one push is posted at most: the first, and again while
/// the relay is too busy for it ([`RelayAnswer::busy`]).
pub const PUSH_TRIES: u32 = 3;
/// How long before a refused push goes again where the relay names no wait:
/// this after the first try, doubled after each.
pub const PUSH_RETRY_FIRST: Duration = Duration::from_secs(2);
/// The shortest wait before a push goes again, whatever the relay asks.
pub const PUSH_RETRY_LEAST: Duration = Duration::from_secs(1);
/// The longest wait a relay's `Retry-After` is taken for (its limits are a
/// minute's): a notification much later than that is worth little.
pub const PUSH_RETRY_MOST: Duration = Duration::from_secs(60);
/// The relay's push path.
pub const PUSH_PATH: &str = "/v1/push/send";
/// The collapse ids of notifications pushed to one member that the hub
/// remembers, newest last: a dismissal is pushed only for one of these.
pub const PUSHED_REMEMBERED: usize = 256;
/// The collapse id of the release found: a newer one takes its place.
pub const UPDATE_COLLAPSE_ID: &str = "fleet:update";
/// What a push that only sets the badge collapses on, at the relay and among
/// those on their way ([`push_place`]): a burst of them leaves the last. No
/// notification's own collapse id, and never in the envelope: it takes
/// nothing off.
const BADGE_COLLAPSE_ID: &str = "badge";
/// The part of the app (`pill_proto::features`) that tunes in-app and push
/// apart: a hub that does not offer it weighs one list for both ways.
pub const FEATURE: &str = "notification_channels";

/// Where a release's notification opens: Settings, Updates.
pub const UPDATES_LINK: &str = "pill://settings/updates";
/// What a notification of a sealed project says.
pub const SEALED_BODY: &str = "In a private project";

// ---------------------------------------------------------------------------
// The policy, pure
// ---------------------------------------------------------------------------

/// Why a notification does not go to a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suppressed {
    /// The member's master switch is off.
    MasterOff,
    /// The project's *Can notify you* is off.
    ProjectCannotNotify,
    /// The project lets no agent ping.
    AgentPingsOff,
    /// The member turned this project's notifications off.
    ProjectOff,
    /// The category is off (for the member, the project or the device).
    CategoryOff,
    /// The member turned this device's notifications off.
    DeviceOff,
    /// The member turned this way of notifying off (in the app, or as a
    /// push), for every device or this one.
    ChannelOff,
    /// Quiet hours.
    QuietHours,
    /// Another of the member's devices is in use.
    FocusedElsewhere,
    /// The member has the In-app chat open on this device: the assistant's
    /// message is on his screen already.
    ViewingChat,
}

/// What a notification is, for the policy.
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub category: NotificationCategory,
    pub project: Option<&'a ProjectId>,
    pub policy: Option<&'a ProjectNotificationPolicy>,
    /// The minute after midnight now, where the member's quiet hours are
    /// read (their own zone, else the workspace's).
    pub local_minute: u16,
}

/// Whether a notification goes to `device` (none: a line that named no
/// device) as a push, and if not, why. `focused_elsewhere`: another of the
/// member's devices is in use now.
pub fn evaluate_notification(prefs: &MemberNotificationPrefs, candidate: &Candidate<'_>, device: Option<&DeviceId>, focused_elsewhere: bool) -> Result<(), Suppressed> {
    evaluate_notification_for(prefs, candidate, device, focused_elsewhere, NotificationChannel::Push)
}

/// Whether a notification goes to `device` by `channel` (in the app, or as
/// a push), and if not, why: the member's master switch, the project's,
/// the device's, the channel's switch, the category (the nearest choice,
/// [`MemberNotificationPrefs::category_on_for`]), quiet hours, another
/// device in use.
pub fn evaluate_notification_for(prefs: &MemberNotificationPrefs, candidate: &Candidate<'_>, device: Option<&DeviceId>, focused_elsewhere: bool, channel: NotificationChannel) -> Result<(), Suppressed> {
    if !prefs.enabled {
        return Err(Suppressed::MasterOff);
    }
    let policy = candidate.policy.cloned().unwrap_or_default();
    if candidate.project.is_some() && !policy.can_notify {
        return Err(Suppressed::ProjectCannotNotify);
    }
    if candidate.category == NotificationCategory::AgentPings && candidate.project.is_some() && !policy.agent_pings_enabled {
        return Err(Suppressed::AgentPingsOff);
    }
    let project_override = candidate.project.and_then(|p| prefs.project_overrides.get(p));
    if project_override.is_some_and(|o| o.enabled == Some(false)) {
        return Err(Suppressed::ProjectOff);
    }
    let device_override = device.and_then(|d| prefs.device_overrides.get(d));
    if device_override.is_some_and(|o| o.enabled == Some(false)) {
        return Err(Suppressed::DeviceOff);
    }
    if !prefs.channel_enabled_for(device, channel) {
        return Err(Suppressed::ChannelOff);
    }
    // The open app says a release by itself (`updates_in_app`): a
    // notification of one is a push's alone, never a second toast there.
    let said_by_the_app = candidate.category == NotificationCategory::Updates && channel == NotificationChannel::InApp;
    if said_by_the_app || !prefs.category_on_for(device, candidate.project, channel, candidate.category) {
        return Err(Suppressed::CategoryOff);
    }
    if let Some(quiet) = &prefs.quiet_hours {
        let through = match candidate.category {
            NotificationCategory::InboxAsksBlocking => quiet.allow_blocking_asks,
            NotificationCategory::InAppAssistant => quiet.allow_in_app_assistant,
            _ => false,
        };
        if quiet.covers(candidate.local_minute) && !through {
            return Err(Suppressed::QuietHours);
        }
    }
    // A device in front says a release itself, unless the member turned that
    // off: then nothing there would, and the others are told all the same.
    let said_there = candidate.category != NotificationCategory::Updates || prefs.updates_in_app;
    if focused_elsewhere && prefs.suppress_when_focused_elsewhere && said_there {
        return Err(Suppressed::FocusedElsewhere);
    }
    Ok(())
}

/// Whether a notification of `category` stays off a device that has
/// `surface` on screen: the assistant's In-app message on one with the chat
/// open ([`IN_APP_SURFACE`]).
pub fn shown_on_screen(category: NotificationCategory, surface: Option<&str>) -> bool {
    category == NotificationCategory::InAppAssistant && surface == Some(IN_APP_SURFACE)
}

/// What the app's badge counts from: open asks waiting for the member, and
/// his assistant's In-app messages he has not read (with the assistant's
/// thread, when it was read to count them).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub open_asks: u32,
    pub unread: u32,
    pub assistant_thread: Option<ThreadId>,
}

/// Whether a notification of `kind` sets the app's badge: an ask's and the
/// assistant's In-app message (each changes what it counts).
pub fn sets_badge(kind: &str) -> bool {
    kind.starts_with("inbox_ask") || kind == NotificationCategory::InAppAssistant.kind()
}

/// `notification` as `device` (none: a line that named none) is sent it,
/// by the member's choices: the badge its source counts (when `counts`
/// says one goes), its words kept off the lock screen when it says so (a
/// sealed project's own words never were), and the sound of `category`
/// where the notification asks for the default one (a quiet one stays
/// quiet; a test, `None`, keeps the device's).
pub fn shape(notification: &ClientNotification, prefs: &MemberNotificationPrefs, device: Option<&DeviceId>, category: Option<NotificationCategory>, counts: Option<&Counts>) -> ClientNotification {
    let mut out = notification.clone();
    if let Some(counts) = counts {
        out.badge = Some(prefs.badge_source_for(device).badge(counts.open_asks, counts.unread));
    }
    if prefs.preview_privacy_for(device) == PreviewPrivacy::Private && !out.body.is_empty() && out.body != SEALED_BODY {
        out.body = PRIVATE_BODY.to_owned();
    }
    if let Some(category) = category {
        if out.sound.as_deref() == Some("default") {
            out.sound = Some(prefs.sound_for(device, category).wire().to_owned());
        }
    }
    out
}

/// The devices whose choices may shape a notification apart from the
/// member's: none (a line that named none, or a device of no choices of
/// its own), each known device and each one with choices.
fn shape_keys<'a>(prefs: &'a MemberNotificationPrefs, known: impl Iterator<Item = &'a DeviceId>) -> Vec<Option<&'a DeviceId>> {
    let mut keys: Vec<Option<&DeviceId>> = vec![None];
    for device in known.chain(prefs.device_overrides.keys()) {
        if !keys.contains(&Some(device)) {
            keys.push(Some(device));
        }
    }
    keys
}

/// The minute after midnight at `now` in `zone` (an IANA name; one that
/// names no zone reads as UTC).
pub fn local_minute(now: Millis, zone: &str) -> u16 {
    use chrono::{TimeZone, Timelike};
    let tz: chrono_tz::Tz = pill_proto::settings::resolved_timezone(zone).parse().unwrap_or(chrono_tz::UTC);
    match tz.timestamp_millis_opt(now).single() {
        Some(at) => (at.hour() * 60 + at.minute()) as u16,
        None => 0,
    }
}

/// The lock-screen answer an ask may carry: only an open ask of exactly one
/// part, that part an approval (answered yes or no), asked of the member
/// (not one a Hive thread answers). A choice, words, a secret, a spend, a
/// draft, a sign-off or several parts open the app instead, and so does an
/// ask with pinned deliverables (`has_pins`): its pinned files are reviewed
/// in Inbox before it is answered.
pub fn quick_approve(ask: &Ask, has_pins: bool) -> Option<QuickApprove> {
    if has_pins {
        return None;
    }
    if ask.state != AskState::Open || ask.for_hive.is_some() || ask.held.is_some() || ask.parts.len() != 1 {
        return None;
    }
    let part = &ask.parts[0];
    if part.when.is_some() || part.answer.is_some() {
        return None;
    }
    match &part.spec {
        PartSpec::Approve { .. } => Some(QuickApprove {
            ask_id: ask.id.clone(),
            approve_label: "Approve".into(),
            decline_label: "Decline".into(),
            approve_value: "yes".into(),
            decline_value: "no".into(),
        }),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Agents' pings: rate limits and repeats
// ---------------------------------------------------------------------------

/// What a ping's limits say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admitted {
    Go,
    RateLimited,
    Deduplicated,
}

/// The pings sent lately, by thread, by project and by key.
#[derive(Default)]
pub struct Limiter {
    threads: HashMap<ThreadId, VecDeque<Millis>>,
    projects: HashMap<String, VecDeque<Millis>>,
    keys: HashMap<(String, String), Millis>,
}

impl Limiter {
    /// Whether a ping from `thread` (in `scope`: its project, else the
    /// thread) with `key` goes now; one that goes is counted.
    pub fn admit(&mut self, thread: &ThreadId, scope: &str, key: Option<&str>, now: Millis) -> Admitted {
        self.keys.retain(|_, at| now - *at < DEDUPE_WINDOW);
        if let Some(key) = key {
            if self.keys.contains_key(&(scope.to_owned(), key.to_owned())) {
                return Admitted::Deduplicated;
            }
        }
        let recent = |times: &mut VecDeque<Millis>, window: Millis| {
            while times.front().is_some_and(|at| now - *at >= window) {
                times.pop_front();
            }
            times.len()
        };
        let by_thread = recent(self.threads.entry(thread.clone()).or_default(), THREAD_WINDOW);
        let by_project = recent(self.projects.entry(scope.to_owned()).or_default(), PROJECT_WINDOW);
        if by_thread >= THREAD_PINGS_MOST || by_project >= PROJECT_PINGS_MOST {
            return Admitted::RateLimited;
        }
        self.threads.entry(thread.clone()).or_default().push_back(now);
        self.projects.entry(scope.to_owned()).or_default().push_back(now);
        if let Some(key) = key {
            self.keys.insert((scope.to_owned(), key.to_owned()), now);
        }
        // Threads and projects quiet for a while are let go.
        self.threads.retain(|_, times| !times.is_empty());
        self.projects.retain(|_, times| !times.is_empty());
        Admitted::Go
    }
}

/// A ping's arguments, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ping {
    pub title: String,
    pub body: String,
    pub high: bool,
    pub dedupe_key: Option<String>,
    pub deep_link: Option<String>,
}

fn text_of(args: &Value, field: &str, most: usize, required: bool) -> Result<Option<String>, String> {
    match args.get(field) {
        None | Some(Value::Null) if required => Err(format!("`{field}` is required")),
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            // Bidi overrides and isolates could make a lock screen read
            // other than what was sent: taken out.
            let stripped: String = text.chars().filter(|c| !is_bidi_control(*c)).collect();
            let text = stripped.trim();
            if required && text.is_empty() {
                return Err(format!("`{field}` is empty"));
            }
            if text.chars().count() > most {
                return Err(format!("`{field}` is at most {most} characters"));
            }
            if text.chars().any(|c| c.is_control() && c != '\n') {
                return Err(format!("`{field}` holds a control character"));
            }
            Ok((!text.is_empty()).then(|| text.to_owned()))
        }
        Some(_) => Err(format!("`{field}` is a string")),
    }
}

/// A keyed ping's collapse id: `ping:` and 32 hex of
/// `SHA-256(scope || 0x00 || key)`, 37 characters whatever the key, within
/// the 64 a device takes; the same for one scope and key, another for
/// another scope.
pub fn ping_collapse_id(scope: &str, key: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::new().chain_update(scope.as_bytes()).chain_update([0u8]).chain_update(key.as_bytes()).finalize();
    format!("ping:{}", digest[..16].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// Text with every bidi override and isolate taken out.
pub fn without_bidi(text: &str) -> String {
    text.chars().filter(|c| !is_bidi_control(*c)).collect()
}

/// A bidi override or isolate (U+202A to U+202E, U+2066 to U+2069).
pub fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// A ping's arguments read and checked, or why not.
pub fn read_ping(args: &Value) -> Result<Ping, String> {
    if !args.is_object() {
        return Err("the arguments are an object: `title`, `body`, and `urgency`, `dedupe_key`, `deep_link` if wanted".into());
    }
    let title = text_of(args, "title", TITLE_MOST, true)?.unwrap_or_default();
    let body = text_of(args, "body", BODY_MOST, false)?.unwrap_or_default();
    let high = match args.get("urgency") {
        None | Some(Value::Null) => false,
        Some(Value::String(u)) if u == "normal" => false,
        Some(Value::String(u)) if u == "high" => true,
        Some(_) => return Err("`urgency` is `normal` or `high`".into()),
    };
    let dedupe_key = text_of(args, "dedupe_key", DEDUPE_KEY_MOST, false)?;
    if dedupe_key.as_deref().is_some_and(|k| !k.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))) {
        return Err("`dedupe_key` holds only letters, digits and `_ . : -`".into());
    }
    let deep_link = text_of(args, "deep_link", DEEP_LINK_MOST, false)?;
    if let Some(link) = &deep_link {
        if !deep_link_ok(link) {
            return Err("`deep_link` is a `pill://` link to an inbox item, a thread, a discussion, a task or `pill://settings/updates`".into());
        }
    }
    Ok(Ping { title, body, high, dedupe_key, deep_link })
}

/// Whether a deep link is one a notification may carry: `pill://` to an
/// inbox item, a thread, a discussion or a task, or Settings' Updates
/// exactly ([`UPDATES_LINK`]); never a pairing link, nor any other setting.
pub fn deep_link_ok(link: &str) -> bool {
    if link == UPDATES_LINK {
        return true;
    }
    let Some(rest) = link.strip_prefix("pill://") else { return false };
    let Some((kind, id)) = rest.split_once('/') else { return false };
    matches!(kind, "inbox" | "thread" | "discussion" | "task") && !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The tool's description and input, as an agent reads them.
pub fn spec() -> ToolSpec {
    ToolSpec {
        name: TOOL.to_owned(),
        description: "Notify the member on his devices (phone, desktop) about something he should see now: a result, a decision you need, a blocker. Held to his notification choices and quiet hours; at most 3 a thread in 10 minutes and 10 a project in an hour; a repeat of a `dedupe_key` within 15 minutes is not sent. Answers `status` (`delivered`; `queued`: not there yet, but a push is being tried again shortly, so do not send it another way; `suppressed_by_prefs`, `rate_limited`, `deduplicated`, `no_capable_device`) and `channels_sent`.".to_owned(),
        input: crate::tools::compact_schema(json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "maxLength": TITLE_MOST, "description": "A short title." },
                "body": { "type": "string", "maxLength": BODY_MOST, "description": "What happened, in a line or two." },
                "urgency": { "type": "string", "enum": ["normal", "high"], "description": "`high` only when it cannot wait. Default `normal`." },
                "dedupe_key": { "type": "string", "maxLength": DEDUPE_KEY_MOST, "description": "Sent again with the same key within 15 minutes, it is not sent." },
                "deep_link": { "type": "string", "description": "Where a tap opens: `pill://thread/<id>`, `pill://discussion/<id>`, `pill://task/<id>` or `pill://inbox/<id>`. Default: this thread." },
            },
            "required": ["title"],
        })),
        label: Some("Notify the member".to_owned()),
        reads: false,
    }
}

// ---------------------------------------------------------------------------
// The relay
// ---------------------------------------------------------------------------

/// What the relay answered a push.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RelayAnswer {
    pub status: u16,
    /// The device's token is dead: forget it.
    pub drop_token: bool,
    /// The relay has no credentials for the device's push service
    /// (`push_not_configured`, a 503): no later try would do better.
    pub not_configured: bool,
    /// The device's push service failed the relay (`provider_unavailable`,
    /// a 502).
    pub unavailable: bool,
    /// How long its `Retry-After` asks to wait, as it was said.
    pub retry_after: Option<Duration>,
}

impl RelayAnswer {
    /// Whether the same push may go through a little later: a limit reached
    /// (429), the relay unable to take it now (503), or the device's push
    /// service unable to (502 `provider_unavailable`) where it said when to
    /// come back. A 502 naming no wait is not: the relay may have lost the
    /// service's answer to a push it took, and a second could show twice.
    pub fn busy(&self) -> bool {
        !self.drop_token
            && match self.status {
                429 => true,
                502 => self.unavailable && self.retry_after.is_some(),
                503 => !self.not_configured,
                _ => false,
            }
    }
}

/// How long a `Retry-After` header asks to wait, from `now`: whole seconds,
/// or an HTTP date (one already past: no wait). None for anything else.
fn retry_after(value: &str, now: Millis) -> Option<Duration> {
    let value = value.trim();
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        // More digits than a number holds is still a very long wait.
        return Some(Duration::from_secs(value.parse().unwrap_or(u64::MAX)));
    }
    let at = chrono::DateTime::parse_from_rfc2822(value).ok()?.timestamp_millis();
    Some(Duration::from_millis(at.saturating_sub(now).max(0) as u64))
}

/// How long to wait before a push the relay was too busy for goes again,
/// after its `tries`th try: what the relay asked ([`PUSH_RETRY_LEAST`] to
/// [`PUSH_RETRY_MOST`]), else [`PUSH_RETRY_FIRST`] doubled each time; and
/// up to a quarter more, by `seed`, so pushes refused together do not all
/// come back together. Never sooner than asked, unless that is past the most.
fn push_retry_in(tries: u32, asked: Option<Duration>, seed: &str) -> Duration {
    let wait = asked.unwrap_or_else(|| PUSH_RETRY_FIRST.saturating_mul(1 << tries.saturating_sub(1).min(16))).clamp(PUSH_RETRY_LEAST, PUSH_RETRY_MOST);
    wait + crate::runner::spread(seed, tries, wait.as_millis() as u64 / 4)
}

/// Where pushes are posted: the relay over HTTPS, or a test's.
pub trait PushRelay: Send + Sync + 'static {
    /// Posts a signed push request (it holds a device's token: never logged)
    /// to `url`. Why not, in words that never carry the body.
    fn post<'a>(&'a self, url: &'a str, body: Zeroizing<String>) -> Pin<Box<dyn Future<Output = Result<RelayAnswer, String>> + Send + 'a>>;

    /// Waits `how_long` before a refused push is posted again: a test's
    /// notes it rather than sleeping.
    fn pause(&self, how_long: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(how_long))
    }
}

/// The relay over HTTPS: the gateway's TLS settings, [`RELAY_WITHIN`] in all.
#[derive(Default)]
pub struct HttpsRelay {
    client: OnceLock<Result<crate::decisions::Https, String>>,
}

impl HttpsRelay {
    fn client(&self) -> Result<&crate::decisions::Https, String> {
        self.client
            .get_or_init(|| {
                let tls = pill_gateway::tls::client_config(&[])?;
                Ok(hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new()).build(hyper_rustls::HttpsConnector::from((crate::decisions::reaching(Duration::from_secs(5)), tls))))
            })
            .as_ref()
            .map_err(Clone::clone)
    }
}

/// The `User-Agent` a push to the relay carries: the one the hub sends
/// where releases are published ([`crate::release::outbound_user_agent`]).
pub fn push_user_agent() -> String {
    crate::release::outbound_user_agent()
}

impl PushRelay for HttpsRelay {
    fn post<'a>(&'a self, url: &'a str, body: Zeroizing<String>) -> Pin<Box<dyn Future<Output = Result<RelayAnswer, String>> + Send + 'a>> {
        Box::pin(async move {
            use http_body_util::{BodyExt, Full, Limited};
            use hyper::header::{HeaderValue, CONTENT_TYPE, RETRY_AFTER, USER_AGENT};
            let client = self.client()?;
            let mut request = hyper::Request::post(url).header(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            // What `releases.pill.dev` is told: `pill-hub/<version>`, the
            // release alone, never a commit or anything naming the hub.
            if let Ok(agent) = HeaderValue::from_str(&push_user_agent()) {
                request = request.header(USER_AGENT, agent);
            }
            let request = request
                .body(Full::new(hyper::body::Bytes::from(body.as_bytes().to_vec())))
                .map_err(|_| "the relay's address cannot be posted to".to_owned())?;
            tokio::time::timeout(RELAY_WITHIN, async {
                let response = client.request(request).await.map_err(|err| if err.is_connect() { "the relay could not be reached".to_owned() } else { "the relay's answer could not be read".to_owned() })?;
                let status = response.status().as_u16();
                let asked = response.headers().get(RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| retry_after(v, crate::clock::SystemClock.now()));
                let body = Limited::new(response.into_body(), 16 * 1024).collect().await.map(|b| b.to_bytes()).unwrap_or_default();
                let said = serde_json::from_slice::<Value>(&body).unwrap_or_default();
                Ok(RelayAnswer { status, drop_token: said["drop_token"] == true, not_configured: said["error"] == "push_not_configured", unavailable: said["error"] == "provider_unavailable", retry_after: asked })
            })
            .await
            .map_err(|_| "the relay did not answer in time".to_owned())?
        })
    }
}

// ---------------------------------------------------------------------------
// The engine
// ---------------------------------------------------------------------------

/// One notification for one member.
#[derive(Clone, Debug)]
struct Outgoing {
    member: MemberId,
    /// None: a test or a dismissal, sent whatever his choices (a badge that
    /// rose names the chat's).
    category: Option<NotificationCategory>,
    /// The project whose choices hold it.
    project: Option<ProjectId>,
    /// The projects its words are of: kept off a lock screen while any is
    /// sealed ([`seal_words`]).
    words_of: Vec<ProjectId>,
    /// As it is before [`shape`] makes it a device's.
    notification: ClientNotification,
    priority: PushPriority,
    ttl_secs: u32,
}

/// What became of one notification.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delivery {
    /// `desktop` (a live screen) and `mobile` (a push), each once.
    pub channels: Vec<&'static str>,
    /// Whether the relay was too busy for a push to one of his devices,
    /// which is tried again: known only where the pushes were waited on.
    pub queued: bool,
    /// Why it went nowhere, where every device was held back.
    pub suppressed: Option<Suppressed>,
    /// The devices it went to, live or as a push on its way.
    devices: HashSet<DeviceId>,
}

/// What setting a member's badges again takes off his devices.
enum TakesOff {
    /// The notification under this collapse id, off every one.
    Everywhere(String),
    /// It, off these alone: any other device only sets its badge.
    From(String, HashSet<DeviceId>),
}

impl TakesOff {
    /// The collapse id taken off `device` (none: a line that named none).
    fn off(&self, device: Option<&DeviceId>) -> Option<&str> {
        match self {
            TakesOff::Everywhere(id) => Some(id),
            TakesOff::From(id, devices) => device.is_some_and(|d| devices.contains(d)).then_some(id),
        }
    }

    /// The devices it names.
    fn devices(&self) -> impl Iterator<Item = &DeviceId> {
        match self {
            TakesOff::Everywhere(_) => None,
            TakesOff::From(_, devices) => Some(devices),
        }
        .into_iter()
        .flatten()
    }
}

/// What the engine reads of the record for one member's notification.
struct Seen {
    prefs: MemberNotificationPrefs,
    policy: Option<ProjectNotificationPolicy>,
    zone: String,
    devices: HashMap<DeviceId, Device>,
    relay: Option<String>,
}

/// The lines in use, by device and line: their member, when they said so,
/// and what they said is on screen.
type FocusHeld = HashMap<(DeviceId, u64), (MemberId, Millis, Option<String>)>;

/// Which push is the newest on its way to each device under each collapse
/// id, by its number.
type Newest = Arc<Mutex<HashMap<(DeviceId, String), u64>>>;

/// A push's place among those of its device and collapse id: a later one (a
/// dismissal, or the same thing said anew) takes it, and the earlier is
/// never sent again after it. Let go once the push is done with.
struct PushTurn {
    newest: Newest,
    /// None: it collapses onto nothing, and nothing takes its place.
    key: Option<(DeviceId, String)>,
    n: u64,
}

impl PushTurn {
    fn take(newest: &Newest, device: &DeviceId, collapse_id: Option<&str>) -> PushTurn {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let key = collapse_id.map(|id| (device.clone(), id.to_owned()));
        if let Some(key) = &key {
            newest.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key.clone(), n);
        }
        PushTurn { newest: newest.clone(), key, n }
    }

    /// Whether no later push took its place (one done with since has too:
    /// it left no number of this one's).
    fn holds(&self) -> bool {
        self.key.as_ref().is_none_or(|key| self.newest.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(key) == Some(&self.n))
    }
}

impl Drop for PushTurn {
    fn drop(&mut self) {
        let Some(key) = &self.key else { return };
        let mut newest = self.newest.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if newest.get(key) == Some(&self.n) {
            newest.remove(key);
        }
    }
}

/// One push on its way to one device: what it takes to check, shape and
/// seal it again.
struct Sending {
    /// The relay's origin, canonical: a push goes to no other than the one
    /// it was first sent through.
    origin: String,
    device: DeviceId,
    out: Outgoing,
    /// Whether it sets the app's badge, counted again each time it goes.
    badged: bool,
    /// Whether the device was sent it live as well ([`shown_in_use`]).
    shown_live: bool,
    turn: PushTurn,
}

/// What became of one post of a push.
#[derive(Clone, Copy)]
enum Posted {
    /// The relay took it.
    Taken,
    /// It did not, and never will; or a later push took its place first.
    Refused,
    /// The relay is too busy for it now; how long it asks to wait.
    Busy(Option<Duration>),
}

/// The notifications of one hub.
pub struct Notifications {
    record: Record,
    keys: Arc<Keys>,
    lines: Lines,
    clock: Arc<dyn Clock>,
    /// The hub's relay key, which signs pushes and names the hub to the
    /// devices (`hub_id` in the envelope). None: no push goes.
    identity: Option<Arc<pill_link_client::HubIdentity>>,
    relay: Arc<dyn PushRelay>,
    /// Whether in-app and push are weighed apart ([`FEATURE`], as the hub's
    /// welcome says it). Not: one list for both ways, as before them, and
    /// what a member or a device chose for one way counts for nothing.
    apart: bool,
    pushes: Arc<Semaphore>,
    /// The pushes on their way, or waiting to go again ([`PushTurn`]).
    newest: Newest,
    /// The lines that said they are in use, by device and line: their
    /// member, when, and what they said is on screen. A device is in use
    /// while any of its lines is.
    focus: Mutex<FocusHeld>,
    /// The collapse ids pushed to each member lately, newest last, at most
    /// [`PUSHED_REMEMBERED`]: only these are dismissed with a push.
    pushed: Mutex<HashMap<MemberId, VecDeque<String>>>,
    /// The ids of the assistant's In-app messages the chat's notification
    /// last said on each device: one taken back leaves its lock screen.
    shown: Mutex<HashMap<DeviceId, Vec<String>>>,
    limiter: Mutex<Limiter>,
    /// Agent activity's own limits, as an agent's pings' (per thread, per
    /// project) but kept apart: a busy coordinator's turns never spend the
    /// pings an agent sends on purpose, nor the other way round.
    activity: Mutex<Limiter>,
    /// The last release told of for the machines alone: offered again each
    /// time a machine behind it comes back, it is told of once.
    catch_up: Mutex<Option<String>>,
    /// Held across each change to what a device's push registration is,
    /// kept and in the record: a registration (from reading the device to
    /// the record taking it, or the kept row let go again), an
    /// unregistration, a clear or a revocation read off the record, a
    /// prune, and a dead token let go. A clear read while a registration
    /// was half done (kept, the record not yet told) would otherwise see no
    /// registration and let the fresh one go, whatever the clock says.
    reg_lock: tokio::sync::Mutex<()>,
    /// The devices whose registration was to be let go while a move copied
    /// the hub, which refused it: let go once the record thaws
    /// ([`Notifications::let_go_as_it_thaws`]), unless the device registers
    /// again first. Changed only with `reg_lock` held. In memory alone:
    /// nothing may be written while the hub is copied.
    unregister_owed: Mutex<HashSet<DeviceId>>,
    /// A test's pause in [`Notifications::register`], between keeping the
    /// registration and the record taking it.
    #[cfg(test)]
    paused: Mutex<Option<RegisterPause>>,
}

/// Where a registration stops, in a test: `reached` is told once the
/// registration is kept (the lock held, the record not yet told), and it
/// goes on once `resume` is.
#[cfg(test)]
struct RegisterPause {
    reached: tokio::sync::oneshot::Sender<()>,
    resume: tokio::sync::oneshot::Receiver<()>,
}

/// The id a push of `notification` takes the place of an earlier one under:
/// its own collapse id, or [`BADGE_COLLAPSE_ID`] for a dismissal that names
/// none (it only sets the badge).
fn push_place(notification: &ClientNotification) -> Option<&str> {
    notification.collapse_id.as_deref().or_else(|| (notification.kind == DISMISS_KIND).then_some(BADGE_COLLAPSE_ID))
}

/// Whether a device was just shown a notification live on a screen in use
/// now (or held it back there, in the app), so it needs no push: a device
/// reached on a line but not in use (a phone's app in the background keeps
/// its line a while) is pushed to.
fn shown_in_use(device: &DeviceId, reached: &HashSet<DeviceId>, in_use: impl Fn(&DeviceId) -> bool) -> bool {
    reached.contains(device) && in_use(device)
}

/// The lines in use now, each with its device, its member and what it says
/// is on screen: one read of them, for a whole delivery.
type FocusSnapshot = [(DeviceId, MemberId, Option<String>)];

/// Whether another device of `member`'s than `device` is in use, by `focus`.
fn focused_elsewhere(focus: &FocusSnapshot, member: &MemberId, device: Option<&DeviceId>) -> bool {
    focus.iter().any(|(d, m, _)| m == member && Some(d) != device)
}

/// Whether `device` has a notification of `category` on screen already, on
/// any line `focus` holds in use ([`shown_on_screen`]).
fn on_screen(focus: &FocusSnapshot, device: &DeviceId, category: NotificationCategory) -> bool {
    focus.iter().any(|(d, _, surface)| d == device && shown_on_screen(category, surface.as_deref()))
}

/// Whether a device's kept registration is one the record says goes: the
/// device not revoked, its pushes on, and the key the record names the one
/// kept (a cleared, switched-off or replaced registration gets nothing).
fn push_eligible(row: &Device, push: &crate::keys::DevicePush) -> bool {
    !row.revoked && row.push.as_ref().is_some_and(|meta| meta.enabled && meta.push_key_id == push.push_key_id)
}

impl Notifications {
    pub fn new(record: Record, keys: Arc<Keys>, lines: Lines, clock: Arc<dyn Clock>, identity: Option<Arc<pill_link_client::HubIdentity>>, relay: Arc<dyn PushRelay>, apart: bool) -> Arc<Notifications> {
        Arc::new(Notifications {
            record,
            keys,
            lines,
            clock,
            identity,
            relay,
            apart,
            pushes: Arc::new(Semaphore::new(PUSHES_AT_ONCE)),
            newest: Newest::default(),
            focus: Mutex::new(HashMap::new()),
            pushed: Mutex::new(HashMap::new()),
            shown: Mutex::default(),
            limiter: Mutex::new(Limiter::default()),
            activity: Mutex::new(Limiter::default()),
            catch_up: Mutex::default(),
            reg_lock: tokio::sync::Mutex::new(()),
            unregister_owed: Mutex::default(),
            #[cfg(test)]
            paused: Mutex::new(None),
        })
    }

    /// Makes the next registration stop once it is kept and before the
    /// record is told: the receiver hears when it got there, and the
    /// sender lets it go on.
    #[cfg(test)]
    pub(crate) fn pause_next_register(&self) -> (tokio::sync::oneshot::Receiver<()>, tokio::sync::oneshot::Sender<()>) {
        let (reached, at) = tokio::sync::oneshot::channel();
        let (go, resume) = tokio::sync::oneshot::channel();
        *self.paused.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(RegisterPause { reached, resume });
        (at, go)
    }

    /// Starts reading the record's events from now on; registrations of
    /// devices no longer paired, or no longer registered, are let go first,
    /// and those a move's copy refused to let go, each time one is called off.
    pub fn start(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<Event>>();
        self.record.subscribe(move |events| {
            let wanted: Vec<Event> = events.iter().filter(|e| wanted(e.kind)).cloned().collect();
            if !wanted.is_empty() {
                let _ = tx.send(wanted);
            }
        });
        // From now, not from the task's first turn: no thaw is missed.
        let mut thaws = self.record.each_thaw();
        let me = self.clone();
        tokio::spawn(async move {
            me.prune().await;
            let mut may_thaw = true;
            loop {
                tokio::select! {
                    events = rx.recv() => {
                        let Some(events) = events else { return };
                        for event in events {
                            me.on_event(event).await;
                        }
                    }
                    thawed = thaws.next(), if may_thaw => {
                        may_thaw = thawed;
                        if thawed {
                            me.let_go_as_it_thaws().await;
                        }
                    }
                }
            }
        })
    }

    /// Lets go of the registrations a move's copy refused to, now that it is
    /// called off. One a next copy refuses again is owed still. Then of
    /// those a clear or a revocation, read off the record as the copy was
    /// made, could not take from `keys.db`.
    async fn let_go_as_it_thaws(&self) {
        // Read in the registrations' turn: one refused just before the thaw
        // is owed only once its own turn is over, and no later thaw comes
        // for it.
        let owed = {
            let _held = self.reg_lock.lock().await;
            self.owed().clone()
        };
        for device in owed {
            let _held = self.reg_lock.lock().await;
            // Registered again since: that stands.
            if self.owed().contains(&device) {
                self.let_go(&device).await;
            }
        }
        self.prune().await;
    }

    fn owed(&self) -> std::sync::MutexGuard<'_, HashSet<DeviceId>> {
        self.unregister_owed.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn now(&self) -> Millis {
        self.clock.now()
    }

    /// Lets go of registrations whose device is gone or revoked, or whose
    /// record no longer names them (cleared, or another key since).
    async fn prune(&self) {
        let _held = self.reg_lock.lock().await;
        let Ok(kept) = self.keys.push_device_ids() else { return };
        if kept.is_empty() {
            return;
        }
        let Ok(devices) = self.record.read(|store| store.all::<Device>()).await else { return };
        let named: HashMap<DeviceId, Option<String>> = devices.into_iter().filter(|d| !d.revoked).map(|d| (d.id, d.push.map(|meta| meta.push_key_id))).collect();
        for (device, _, key_id) in kept {
            if named.get(&device).and_then(Option::as_ref) != Some(&key_id) {
                let _ = self.keys.remove_device_push(&device);
            }
        }
    }

    // ----------------------------------------------------------- the devices

    /// What a device's line said of its notifications.
    pub async fn device_notice(&self, member: MemberId, device: Option<String>, line: u64, notice: pill_sync::DeviceNotice) {
        let Some(device) = device.and_then(|d| DeviceId::parse(&d).ok()) else { return };
        match notice {
            pill_sync::DeviceNotice::Focus(focus) => self.focus(&member, &device, line, &focus),
            pill_sync::DeviceNotice::RegisterPush(register) => {
                if let Err(why) = self.register(&member, &device, register).await {
                    eprintln!("pill-hub: a device's push registration was refused: {why}");
                }
            }
            pill_sync::DeviceNotice::UnregisterPush => self.unregister(&device).await,
        }
    }

    fn focus(&self, member: &MemberId, device: &DeviceId, line: u64, focus: &Focus) {
        let mut held = self.focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if focus.focused {
            held.insert((device.clone(), line), (member.clone(), self.now(), focus.surface.clone()));
        } else {
            held.remove(&(device.clone(), line));
        }
    }

    /// The lines in use now, each with its device, its member and what it
    /// says is on screen.
    fn focused(&self) -> Vec<(DeviceId, MemberId, Option<String>)> {
        let now = self.now();
        let mut held = self.focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.retain(|_, (_, at, _)| now - *at < FOCUS_HELD);
        held.iter().map(|((d, _), (m, _, surface))| (d.clone(), m.clone(), surface.clone())).collect()
    }

    /// Whether `device` is in use now, on any of its lines (a delivery
    /// reads every device in use once instead).
    #[cfg(test)]
    fn device_focused(&self, device: &DeviceId) -> bool {
        self.focused().iter().any(|(d, _, _)| d == device)
    }

    /// Whether another device of `member`'s than `device` is in use now
    /// ([`focused_elsewhere`], on a read of its own).
    #[cfg(test)]
    fn focused_elsewhere(&self, member: &MemberId, device: Option<&DeviceId>) -> bool {
        focused_elsewhere(&self.focused(), member, device)
    }

    /// Whether `device` has a notification of `category` on screen now
    /// ([`on_screen`], on a read of its own).
    #[cfg(test)]
    fn on_screen(&self, device: &DeviceId, category: NotificationCategory) -> bool {
        on_screen(&self.focused(), device, category)
    }

    async fn register(&self, member: &MemberId, device: &DeviceId, register: RegisterPush) -> Result<(), String> {
        let token = register.device_token.0.trim();
        let token_ok = match register.provider {
            PushProvider::Apns => (64..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit()),
            // As the relay takes them: letters, digits and `_ : . -`.
            PushProvider::Fcm => (32..=512).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'.' | b'-')),
        };
        if !token_ok {
            return Err("the device token is not one its provider gives".into());
        }
        let public_key = push_crypto::read_push_key(&register.push_public_key.0).map_err(|e| e.to_string())?;
        if !push_crypto::push_key_ok(&public_key) {
            return Err("the push key is a low-order point: nothing can be sealed for it".into());
        }
        let topic = register.topic.as_deref().map(str::trim).filter(|t| !t.is_empty());
        if topic.is_some_and(|t| t.len() > 255 || !t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))) {
            return Err("the topic is not a bundle id".into());
        }
        let environment = register.environment.unwrap_or(PushEnvironment::Production);
        // From reading the device until the record holds what is kept (or
        // what was kept is let go again), no clear, revocation, prune or
        // dead token reads the registration half done.
        let held = self.reg_lock.lock().await;
        let id = device.clone();
        let row = self.record.read_fast(move |store| store.find::<Device>(id.as_str())).await.map_err(|e| e.to_string())?.ok_or("no such device")?;
        if row.revoked || row.member.as_ref() != Some(member) {
            return Err("not the member's own device".into());
        }
        // The device's last word is that it wants pushes, even where a
        // move's copy refuses this too: no unregistration from before it is
        // carried out after it.
        let was_owed = self.owed().remove(device);
        let now = self.now();
        // Until the record holds it, or it is let go again: a move copies
        // neither one without the other.
        let writing = match self.keys.writing().await {
            Ok(writing) => writing,
            Err(refused) => {
                // Half let go already, its row in `keys.db` gone: there is no
                // registration left to keep, and the record's row still goes.
                if was_owed && self.keys.push_device_ids().is_ok_and(|kept| kept.iter().all(|(id, _, _)| id != device)) {
                    self.owed().insert(device.clone());
                }
                return Err(crate::secret_intake::said(&refused));
            }
        };
        let key_id = self.keys.put_device_push(device, member, register.provider, environment, topic, token, &public_key, now)?;
        #[cfg(test)]
        {
            let pause = self.paused.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            if let Some(pause) = pause {
                let _ = pause.reached.send(());
                let _ = pause.resume.await;
            }
        }
        let enabled = row.push.as_ref().is_none_or(|meta| meta.enabled);
        let meta = DevicePushMeta { provider: register.provider, environment, push_key_id: key_id.clone(), registered_at: now, enabled };
        let same = row.push.as_ref().is_some_and(|kept| kept.provider == meta.provider && kept.environment == meta.environment && kept.push_key_id == meta.push_key_id);
        if !same {
            let command = DeviceSetPushMeta { device: device.clone(), meta: Some(meta), enabled: None, clear: false };
            // An id of its own each time: the same registration again in
            // the same millisecond (after a clear) would otherwise read as
            // a replay of the first, and the record would take nothing.
            if let Err(why) = self.record.hub(push_command_id("device-push", device, now), pill_proto::Command::HubDevicePush(command)).await {
                // The record took none of it: nothing kept by this
                // registration is kept either.
                let _ = self.keys.remove_device_push_if(device, now);
                return Err(why.to_string());
            }
        }
        // Let go before another device's registration is: that takes the
        // lock itself.
        drop(writing);
        drop(held);
        // One phone re-paired as another device keeps one push key: the
        // older device's registration goes, so it is never sent twice.
        for (other, _, other_key) in self.keys.push_device_ids().unwrap_or_default() {
            if other != *device && other_key == key_id {
                self.unregister(&other).await;
            }
        }
        Ok(())
    }

    /// Lets a device's registration go: kept keys and the record's row, both
    /// or, while a move copies the hub, neither until the copy is called off
    /// ([`Notifications::let_go_as_it_thaws`]).
    async fn unregister(&self, device: &DeviceId) {
        let _held = self.reg_lock.lock().await;
        self.let_go(device).await;
    }

    /// [`Notifications::unregister`], with `reg_lock` held.
    async fn let_go(&self, device: &DeviceId) {
        let _writing = match self.keys.writing().await {
            Ok(writing) => writing,
            Err(refused) => return self.not_let_go(device, &refused),
        };
        self.owed().remove(device);
        if let Err(why) = self.keys.remove_device_push(device) {
            eprintln!("pill-hub: {device}'s push registration was not dropped from disk: {why}");
        }
        self.clear_record(device).await;
    }

    /// Clears a device's registration in the record, with `reg_lock` held.
    /// The record can freeze for a move's copy after `keys.db` let the
    /// registration go: the rest is owed then too.
    async fn clear_record(&self, device: &DeviceId) {
        let command = DeviceSetPushMeta { device: device.clone(), meta: None, enabled: None, clear: true };
        if let Err(refused) = self.record.hub(push_command_id("device-push-clear", device, self.now()), pill_proto::Command::HubDevicePush(command)).await {
            self.not_let_go(device, &refused);
        }
    }

    /// A device's registration was not let go, or not all of it: said, and
    /// owed where only a move's copy refused it. Any other refusal is for
    /// good here (the hub moved, or has to be started again).
    fn not_let_go(&self, device: &DeviceId, refused: &pill_proto::Rejected) {
        if crate::record::is_frozen_out(refused) {
            self.owed().insert(device.clone());
            eprintln!("pill-hub: {device}'s push registration is let go once the hub's move is called off: {refused}");
        } else {
            eprintln!("pill-hub: {device}'s push registration was not let go: {refused}");
        }
    }

    // ------------------------------------------------------------ the events

    async fn on_event(self: &Arc<Self>, event: Event) {
        let id = event.row.id.clone();
        match event.kind {
            EventKind::NoticePosted => {
                let Ok(Some(notice)) = self.record.read(move |s| s.find::<Notice>(&id)).await else { return };
                // Only a notice the Inbox lists is pushed (`pill_sync::notice_listed`, the one rule the feed
                // holds and pages notices by): never the hub's own operational alerts, whose push would open a
                // notice the Inbox does not show.
                if !pill_sync::notice_listed(&notice) {
                    return;
                }
                self.notice(notice).await;
            }
            EventKind::AskRaised | EventKind::AskEscalated | EventKind::AskReleased => {
                let Ok(Some(ask)) = self.record.read(move |s| s.find::<Ask>(&id)).await else { return };
                self.ask(ask).await;
            }
            EventKind::AskAnswered | EventKind::AskWithdrawn | EventKind::AskHeld => {
                let Ok(Some(ask)) = self.record.read(move |s| s.find::<Ask>(&id)).await else { return };
                // One still a Hive thread's to answer never notified anyone.
                if ask.for_hive.is_some() {
                    return;
                }
                for member in self.members_for(ask.to.as_ref()).await {
                    self.dismiss(&member, format!("ask:{}", ask.id)).await;
                }
            }
            EventKind::NoticeDismissed | EventKind::NoticeAged | EventKind::NoticeWithdrawn => {
                for member in self.members_for(None).await {
                    self.dismiss(&member, format!("notice:{id}")).await;
                }
            }
            EventKind::TurnEnded => {
                let how = event.detail.get("how").and_then(|h| serde_json::from_value::<HowEnded>(h.clone()).ok());
                if event.detail.get("hidden").and_then(Value::as_bool) == Some(true) || how == Some(HowEnded::Interrupted) {
                    return;
                }
                let reason = event.detail.get("reason").and_then(Value::as_str).map(str::to_owned);
                self.turn_ended(id, how.unwrap_or(HowEnded::Completed), reason).await;
            }
            EventKind::ChannelInAppDelivered => self.in_app(id, event.detail.clone()).await,
            EventKind::ChannelEdited | EventKind::ChannelUnsent => self.in_app_changed(id, event.seq, &event.detail).await,
            EventKind::MemberInAppRead => {
                // Read on one device: the chat's notification leaves every
                // device of his, each badge set again.
                let Ok(member) = MemberId::parse(&id) else { return };
                let Ok(Some(assistant)) = self.record.read(|s| Ok(s.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread))).await else { return };
                self.dismiss(&member, crate::in_app::notification_collapse_id(&assistant)).await;
            }
            EventKind::ItemClosed | EventKind::ItemStuck => {
                let Ok(Some(item)) = self.record.read(move |s| s.find::<Item>(&id)).await else { return };
                self.task(item, event.kind == EventKind::ItemStuck).await;
            }
            EventKind::UpdateAvailable => self.update_available(&event.detail).await,
            // Its update began (by the member or by itself): nothing is left
            // to open Updates for.
            EventKind::FleetSet if event.detail["fleet"] == "started" => self.dismiss_update().await,
            EventKind::NotificationsTestAsked => {
                let Ok(member) = MemberId::parse(&id) else { return };
                let notification = self.notification(NotificationCategory::AgentPings.kind(), "Test notification".into(), "Notifications reach this device.".into(), None, None, None, None);
                let out = Outgoing { member, category: None, project: None, words_of: Vec::new(), notification, priority: PushPriority::High, ttl_secs: 600 };
                self.deliver(out, false).await;
            }
            EventKind::DevicePushMetaSet => {
                // Cleared (by the member or the hub): its token and key go,
                // unless it registered again since.
                if event.detail.get("cleared").and_then(Value::as_bool) != Some(true) {
                    return;
                }
                let Ok(device) = DeviceId::parse(&id) else { return };
                let _held = self.reg_lock.lock().await;
                let read = device.clone();
                let row = self.record.read_fast(move |s| s.find::<Device>(read.as_str())).await.ok().flatten();
                if row.is_none_or(|row| row.push.is_none()) {
                    let _ = self.keys.remove_device_push(&device);
                }
            }
            EventKind::DeviceRevoked => {
                if let Ok(device) = DeviceId::parse(&id) {
                    let _held = self.reg_lock.lock().await;
                    let _ = self.keys.remove_device_push(&device);
                    let _ = self.keys.remove_device_auth(&device);
                    self.focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(d, _), _| *d != device);
                    self.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&device);
                }
            }
            _ => {}
        }
    }

    /// The members a notification is for: `to`, else every member not
    /// revoked.
    async fn members_for(&self, to: Option<&MemberId>) -> Vec<MemberId> {
        let members = match self.record.read(|s| s.all::<Member>()).await {
            Ok(members) => members,
            Err(why) => {
                eprintln!("pill-hub: the members to notify were not read ({why}): nobody is told of this on their devices");
                return Vec::new();
            }
        };
        members.into_iter().filter(|m| !m.revoked && to.is_none_or(|to| *to == m.id)).map(|m| m.id).collect()
    }

    /// A project's name and whether it is sealed.
    async fn project(&self, project: Option<&ProjectId>) -> (Option<String>, bool) {
        let Some(project) = project.cloned() else { return (None, false) };
        let read = self
            .record
            .read(move |s| {
                let Some(row) = s.find::<Project>(project.as_str())? else { return Ok((None, false)) };
                let sealed = is_sealed(s, &row)?;
                Ok((Some(row.name), sealed))
            })
            .await;
        read.unwrap_or((None, false))
    }

    /// Whether any of `projects` is sealed now; where that cannot be read,
    /// yes, so no words go that may be a sealed project's.
    async fn any_sealed(&self, projects: &[ProjectId]) -> bool {
        if projects.is_empty() {
            return false;
        }
        let projects = projects.to_vec();
        self.record
            .read(move |s| {
                for project in &projects {
                    if let Some(row) = s.find::<Project>(project.as_str())? {
                        if is_sealed(s, &row)? {
                            return Ok(true);
                        }
                    }
                }
                Ok(false)
            })
            .await
            .unwrap_or(true)
    }

    #[allow(clippy::too_many_arguments)]
    fn notification(&self, kind: &str, title: String, body: String, project: Option<(ProjectId, Option<String>)>, deep_link: Option<String>, collapse_id: Option<String>, quick: Option<QuickApprove>) -> ClientNotification {
        let (project_id, project_name) = match project {
            Some((id, name)) => (Some(id), name),
            None => (None, None),
        };
        ClientNotification {
            v: 1,
            id: new_id(),
            kind: kind.to_owned(),
            title: capped(&plain_title_or_kind(&without_bidi(&title)), TITLE_MOST),
            body: capped(&plain::plain_body(&without_bidi(&body)), BODY_MOST),
            project_id,
            project_name: project_name.map(|name| without_bidi(&name)),
            deep_link,
            collapse_id,
            badge: None,
            sound: Some("default".into()),
            quick_approve: quick,
            quick_reply: None,
            channel: None,
        }
    }

    /// A notification of a project, its words kept off a lock screen when
    /// the project is sealed.
    #[allow(clippy::too_many_arguments)]
    async fn of_project(&self, category: NotificationCategory, project: Option<&ProjectId>, title: String, body: String, deep_link: String, collapse_id: Option<String>, quick: Option<QuickApprove>) -> ClientNotification {
        let (name, sealed) = self.project(project).await;
        let mut notification = self.notification(category.kind(), title, body, project.map(|p| (p.clone(), name)), Some(deep_link), collapse_id, quick);
        if sealed {
            seal_words(&mut notification, Some(category));
        }
        notification
    }

    /// The projects a notice is of: the one it names, that of the thread
    /// that posted it, and that of the one it is about, each once and in
    /// that order. First the one it goes as: the first sealed one among
    /// them if any is (a notice naming none, or another, may still be a
    /// sealed project's), else the first.
    ///
    /// The Inbox files by the same order, but parts from this in two cases.
    /// It puts no sealed one first: a notice naming an open project about a
    /// sealed project's thread goes as the sealed one's here, and is filed
    /// under the project it names there. And one naming none that a Home
    /// thread posts about a project's thread goes as that project's here,
    /// and is filed as Home's there, which asks the thread it is about only
    /// when no thread posted it (`noticeThreadOf`, the app's
    /// `mobileInbox.ts`).
    async fn notice_projects(&self, notice: &Notice) -> Vec<ProjectId> {
        let threads: Vec<ThreadId> = notice.from.thread().into_iter().chain(&notice.thread).cloned().collect();
        let mut projects: Vec<ProjectId> = notice.project.iter().cloned().collect();
        let of_threads = self.record.read(move |s| threads.iter().map(|t| s.find::<Thread>(t.as_str()).map(|row| row.and_then(|row| row.project))).collect::<Result<Vec<_>, _>>()).await.unwrap_or_default();
        for project in of_threads.into_iter().flatten() {
            if !projects.contains(&project) {
                projects.push(project);
            }
        }
        for n in 0..projects.len() {
            if self.project(Some(&projects[n])).await.1 {
                projects.swap(0, n);
                break;
            }
        }
        projects
    }

    async fn notice(self: &Arc<Self>, notice: Notice) {
        let projects = self.notice_projects(&notice).await;
        let project = projects.first().cloned();
        let title = if project.is_some() { "Notice" } else { "Inbox" };
        let category = NotificationCategory::InboxNotices;
        let body = words_or(notice.text.clone(), sealed_title(category));
        let notification = self.of_project(category, project.as_ref(), title.into(), body, format!("pill://inbox/{}", notice.id), Some(format!("notice:{}", notice.id)), None).await;
        for member in self.members_for(None).await {
            let out = Outgoing { member, category: Some(category), project: project.clone(), words_of: projects.clone(), notification: notification.clone(), priority: PushPriority::Normal, ttl_secs: 3600 };
            self.deliver(out, false).await;
        }
    }

    async fn ask(self: &Arc<Self>, ask: Ask) {
        // A Hive thread's to answer, or held: nothing yet.
        if ask.state != AskState::Open || ask.for_hive.is_some() || ask.held.is_some() {
            return;
        }
        let category = if ask.blocking { NotificationCategory::InboxAsksBlocking } else { NotificationCategory::InboxAsksNonBlocking };
        let view = self.view_title(&ask).await;
        let body = ask_body(&ask, view.as_deref());
        // Only an ask that could carry lock-screen buttons is looked up for
        // pinned deliverables.
        let quick = match quick_approve(&ask, false) {
            Some(_) => quick_approve(&ask, self.ask_has_pins(&ask.id).await),
            None => None,
        };
        let notification = self.of_project(category, ask.project.as_ref(), ask.title.clone(), body, format!("pill://inbox/{}", ask.id), Some(format!("ask:{}", ask.id)), quick).await;
        let priority = if ask.blocking { PushPriority::High } else { PushPriority::Normal };
        for member in self.members_for(ask.to.as_ref()).await {
            let out = Outgoing { member, category: Some(category), project: ask.project.clone(), words_of: ask.project.iter().cloned().collect(), notification: notification.clone(), priority, ttl_secs: 24 * 3600 };
            self.deliver(out, false).await;
        }
    }

    /// Whether an ask shows at least one pinned deliverable. A store that
    /// cannot be read says yes, so the push opens the app rather than carry
    /// buttons that would answer an ask whose pinned files were never seen.
    async fn ask_has_pins(&self, ask: &AskId) -> bool {
        let key = PinSubject::Ask { ask: ask.clone() }.key();
        self.record.read(move |s| Ok(s.find::<DeliverablePin>(&key)?.is_some_and(|pin| !pin.deliverables.is_empty()))).await.unwrap_or(true)
    }

    /// The title of the view that raised an ask (`Actor::Page`), if it is
    /// still there and still on Home or in the ask's own project; none for
    /// anyone else's. A view moved since (across a sealed wall, say) is not
    /// named: the ask stays where it was raised, sealed or not by that
    /// project, and the view's new title is not that project's to show.
    async fn view_title(&self, ask: &Ask) -> Option<String> {
        let (page, _) = ask.raised.by.page()?;
        let (page, place) = (page.clone(), ask.project.clone());
        self.record
            .read(move |s| Ok(s.find::<SidebarPage>(page.as_str())?.filter(|view| view.project.is_none() || view.project == place).map(|view| view.title)))
            .await
            .ok()
            .flatten()
    }

    async fn turn_ended(self: &Arc<Self>, thread: String, how: HowEnded, reason: Option<String>) {
        let read = self
            .record
            .read(move |s| {
                let Some(row) = s.find::<Thread>(&thread)? else { return Ok(None) };
                let roles: HashMap<RoleId, Role> = match &row.project {
                    Some(_) => s.all::<Role>()?.into_iter().map(|r| (r.id.clone(), r)).collect(),
                    None => HashMap::new(),
                };
                Ok(Some((row, roles)))
            })
            .await;
        let Ok(Some((row, roles))) = read else { return };
        self.turn_done(&row, &roles, how, reason).await;
    }

    /// Tells of a thread's ended turn, read as `row` with its project's
    /// `roles`, if [`turn_category`] says it does. Agent activity goes
    /// quietly (no sound), one notification per thread replacing the last,
    /// and within [`Notifications::activity`]'s limits.
    async fn turn_done(self: &Arc<Self>, row: &Thread, roles: &HashMap<RoleId, Role>, how: HowEnded, reason: Option<String>) {
        let Some((category, link)) = turn_category(row, roles) else { return };
        let activity = category == NotificationCategory::AgentActivity;
        if activity {
            let scope = row.project.as_ref().map_or_else(|| format!("thread:{}", row.id), |p| p.to_string());
            let admitted = self.activity.lock().unwrap_or_else(std::sync::PoisonError::into_inner).admit(&row.id, &scope, None, self.now());
            if admitted != Admitted::Go {
                return;
            }
        }
        let body = match how {
            HowEnded::Failed => format!("Stopped: {}", reason.unwrap_or_else(|| "the turn failed".into())),
            // A last line of marks alone (a fence, a rule, a bare picture, a closing tag) says nothing once read
            // plain, so the turn says "Finished"; the line goes as written, read plain once in `notification()`.
            _ if !plain::plain_body(&without_bidi(&row.last_line)).is_empty() => row.last_line.trim().to_owned(),
            _ => "Finished".to_owned(),
        };
        let mut notification = self.of_project(category, row.project.as_ref(), row.title.clone(), body, format!("pill://{link}/{}", row.id), Some(format!("thread:{}", row.id)), None).await;
        if activity {
            notification.sound = Some(QUIET_SOUND.into());
        }
        let to = row.turn_by.as_ref().and_then(|by| by.member().cloned());
        for member in self.members_for(to.as_ref()).await {
            let out = Outgoing { member, category: Some(category), project: row.project.clone(), words_of: row.project.iter().cloned().collect(), notification: notification.clone(), priority: PushPriority::Normal, ttl_secs: 3600 };
            self.deliver(out, false).await;
        }
    }

    /// What the assistant sent the member on his In-app chat, where that
    /// channel's Notifications switch is on: its own category
    /// ([`NotificationCategory::InAppAssistant`]), titled with the
    /// assistant's name and opening its conversation (the app opens the
    /// chat for it), each one taking the last one's place
    /// ([`crate::in_app::notification_collapse_id`]), at once (a message
    /// waits for no batch), with a reply he may type on the lock screen.
    /// Nothing for a delivery the chat draws nothing for
    /// ([`crate::in_app::delivers_nothing`]), which no badge counts either.
    async fn in_app(self: &Arc<Self>, thread: String, detail: Value) {
        if crate::in_app::delivers_nothing(&detail) {
            return;
        }
        let Some(channel) = detail["channel"].as_str().map(str::to_owned) else { return };
        let read = self.record.read(move |s| Ok((s.find::<pill_proto::Channel>(&channel)?, s.find::<Workspace>(WORKSPACE_KEY)?))).await;
        let Ok((Some(line), workspace)) = read else { return };
        if !line.is_in_app() || !crate::in_app::switched_on(&line, "notifications") {
            return;
        }
        let assistant = workspace.as_ref().and_then(|w| w.assistant_thread.clone());
        let Some(link) = crate::in_app::notification_link(assistant.as_ref(), &thread) else { return };
        let Some(assistant) = assistant else { return };
        let title = workspace.map(|w| w.effective_assistant_name()).unwrap_or_else(|| pill_proto::settings::assistant_name_or_default(""));
        let category = NotificationCategory::InAppAssistant;
        // The record keeps nothing of sealed work on the chat
        // (`in_app::sealed_wall`); one kept all the same is pushed as any
        // sealed project's is, its words kept off the lock screen.
        let sender = detail["thread"].as_str().map(str::to_owned);
        let project = match sender {
            Some(sender) => self.record.read(move |s| Ok(s.find::<pill_proto::Thread>(&sender)?.and_then(|row| row.project))).await.ok().flatten(),
            None => None,
        };
        let body = words_or(crate::in_app::notification_body(&detail), sealed_title(category));
        let ids: Vec<String> = detail["ids"].as_array().map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
        let collapse = crate::in_app::notification_collapse_id(&assistant);
        let mut notification = self.notification(category.kind(), title.clone(), body, None, Some(link), Some(collapse), None);
        if self.project(project.as_ref()).await.1 {
            seal_words(&mut notification, Some(category));
        }
        notification.quick_reply = Some(QuickReply { channel: line.name.clone(), reply_label: "Reply".into(), placeholder: capped(&without_bidi(&format!("Message {title}")), TITLE_MOST) });
        for member in self.members_for(line.member.as_ref()).await {
            let out = Outgoing { member, category: Some(category), project: None, words_of: project.iter().cloned().collect(), notification: notification.clone(), priority: PushPriority::High, ttl_secs: 3600 };
            let told = self.deliver(out, false).await;
            let mut shown = self.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            shown.extend(told.devices.into_iter().map(|device| (device, ids.clone())));
        }
    }

    /// A new sender waits in Requests, and no line reached the owner to say
    /// so: notified as a notice, with who and their words
    /// ([`pill_proto::assistant::sender_waiting`]), each taking the last
    /// one's place. `more`: how many others wait with them. One who wrote on
    /// a sealed line (`sealed`), or whose request could not be read (`None`),
    /// is told of without either. To `member` alone.
    pub async fn sender_waiting(self: &Arc<Self>, request: Option<&pill_proto::AssistantRequest>, more: usize, member: &MemberId, sealed: bool) {
        let category = NotificationCategory::InboxNotices;
        let body = match request.filter(|_| !sealed) {
            Some(request) => pill_proto::assistant::sender_waiting(request, more),
            None => "Open Requests in Pill to see it.".to_owned(),
        };
        let notification = self.notification(category.kind(), "New message request".into(), body, None, Some("pill://home".into()), Some("assistant:requests".into()), None);
        for member in self.members_for(Some(member)).await {
            let out = Outgoing { member, category: Some(category), project: None, words_of: Vec::new(), notification: notification.clone(), priority: PushPriority::Normal, ttl_secs: 24 * 3600 };
            self.deliver(out, false).await;
        }
    }

    /// A message kept on `thread` was edited or taken back by the event
    /// `seq` (`detail`). On the member's In-app chat, where that moved his
    /// unread count (words to nothing, nothing to words, or an unread one
    /// taken back), each badge that counts it is set again; with none left
    /// unread, the chat's notification goes too, as when he reads it.
    ///
    /// With others left unread, it goes only off a device whose notification
    /// says the words taken back. Nothing is shown in its place: that would
    /// alert him again of a message he was told of, or bring back what he
    /// swiped away. The badge (and the chat) still says what is unread.
    async fn in_app_changed(self: &Arc<Self>, thread: String, seq: u64, detail: &Value) {
        let channel = detail["channel"].as_str().unwrap_or_default().to_owned();
        let read = self.record.read(move |s| Ok((s.find::<pill_proto::Channel>(&channel)?, s.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread)))).await;
        let Ok((Some(line), Some(assistant))) = read else { return };
        if !line.is_in_app() || assistant.as_str() != thread {
            return;
        }
        for member in self.members_for(line.member.as_ref()).await {
            let of = member.clone();
            let Ok((before, after)) = self.record.read(move |s| crate::in_app::unread_across(s, &of, seq)).await else { continue };
            if before == after {
                continue;
            }
            let rose = after > before;
            let said_on = if rose { HashSet::new() } else { self.shown_on(detail["message_id"].as_str().unwrap_or_default()) };
            // As it is now: a delivery since is unread, and its own
            // notification is not this one's to take off.
            let counts = self.counts(&member).await;
            let collapse_id = crate::in_app::notification_collapse_id(&assistant);
            if counts.unread == 0 {
                self.dismiss(&member, collapse_id).await;
            } else if rose {
                // A message of the chat's he was not told of yet: pushed
                // where one would be, by the chat's switch and his choices.
                let push = crate::in_app::switched_on(&line, "notifications");
                self.set_badges(&member, counts, TakesOff::From(collapse_id, said_on), Some(NotificationCategory::InAppAssistant), |_| push).await;
            } else {
                // Pushed where a push counted the chat before.
                let push = self.was_pushed(&member, &collapse_id);
                self.set_badges(&member, counts, TakesOff::From(collapse_id, said_on), None, |_| push).await;
            }
        }
    }

    async fn task(self: &Arc<Self>, item: Item, stuck: bool) {
        let category = NotificationCategory::TaskDone;
        let body = if stuck { "Stuck: it needs a look".to_owned() } else { "Done".to_owned() };
        let notification = self.of_project(category, item.project.as_ref(), item.title.clone(), body, format!("pill://task/{}", item.id), Some(format!("task:{}", item.id)), None).await;
        for member in self.members_for(None).await {
            let out = Outgoing { member, category: Some(category), project: item.project.clone(), words_of: item.project.iter().cloned().collect(), notification: notification.clone(), priority: PushPriority::Normal, ttl_secs: 3600 };
            self.deliver(out, false).await;
        }
    }

    /// A release the hub found (`workspace.update_available`), told to every
    /// member as [`NotificationCategory::Updates`]: its version, and its
    /// notes' headline. One no longer offered leaves every device, and so
    /// does one read of late: the row holds another, or none, by then.
    async fn update_available(self: &Arc<Self>, detail: &Value) {
        if detail["cleared"] == true {
            return self.dismiss_update().await;
        }
        let Some(version) = detail["version"].as_str() else { return };
        let read = self.record.read(|s| Ok(s.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.update_available))).await;
        let Ok(Some(offer)) = read else { return };
        if plain_version(&offer.version) != plain_version(version) {
            return;
        }
        if !offer.updates_hub {
            let mut told = self.catch_up.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if told.as_deref() == Some(version) {
                return;
            }
            *told = Some(version.to_owned());
        }
        let category = NotificationCategory::Updates;
        let (title, body) = update_words(&offer);
        let notification = self.notification(category.kind(), title, body, None, Some(UPDATES_LINK.into()), Some(UPDATE_COLLAPSE_ID.into()), None);
        for member in self.members_for(None).await {
            let out = Outgoing { member, category: Some(category), project: None, words_of: Vec::new(), notification: notification.clone(), priority: PushPriority::Normal, ttl_secs: 24 * 3600 };
            self.deliver(out, false).await;
        }
    }

    async fn dismiss_update(self: &Arc<Self>) {
        for member in self.members_for(None).await {
            self.dismiss(&member, UPDATE_COLLAPSE_ID.to_owned()).await;
        }
    }

    /// Remembers that `collapse_id` was pushed to `member`.
    fn remember_pushed(&self, member: &MemberId, collapse_id: &str) {
        let mut pushed = self.pushed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let ids = pushed.entry(member.clone()).or_default();
        ids.retain(|id| id != collapse_id);
        ids.push_back(collapse_id.to_owned());
        while ids.len() > PUSHED_REMEMBERED {
            ids.pop_front();
        }
    }

    /// Whether `collapse_id` was pushed to `member` lately; still remembered.
    fn was_pushed(&self, member: &MemberId, collapse_id: &str) -> bool {
        self.pushed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(member).is_some_and(|ids| ids.iter().any(|id| id == collapse_id))
    }

    /// Whether `collapse_id` was pushed to `member` lately; forgotten now.
    fn take_pushed(&self, member: &MemberId, collapse_id: &str) -> bool {
        let mut pushed = self.pushed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(ids) = pushed.get_mut(member) else { return false };
        let before = ids.len();
        ids.retain(|id| id != collapse_id);
        before != ids.len()
    }

    /// The devices whose chat notification last said the message `id`.
    fn shown_on(&self, id: &str) -> HashSet<DeviceId> {
        let shown = self.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        shown.iter().filter(|(_, ids)| ids.iter().any(|said| said == id)).map(|(device, _)| device.clone()).collect()
    }

    /// Takes a notification off every device of `member`'s: live, and with
    /// a silent push where one was pushed. Never held to his choices: it
    /// only takes away.
    async fn dismiss(self: &Arc<Self>, member: &MemberId, collapse_id: String) {
        let counts = self.counts(member).await;
        self.set_badges(member, counts, TakesOff::Everywhere(collapse_id.clone()), None, |me| me.take_pushed(member, &collapse_id)).await;
    }

    /// Sets the badge again on every device of `member`'s, each the one its
    /// source counts, taking off it what `takes_off` says: live, and with a
    /// silent push when `push` says one goes. Where nothing is taken off, a
    /// dismissal that names none (a device then only sets its badge), pushed
    /// only to a device that counts the assistant's messages, and to no
    /// Android one: its app sets no badge from a push.
    ///
    /// `held_as`: the category whose choices hold the pushes, as they would
    /// a notification of it; none, they go whatever he chose, only taking
    /// away. A live line is set right either way: it alerts nobody.
    async fn set_badges(self: &Arc<Self>, member: &MemberId, counts: Counts, takes_off: TakesOff, held_as: Option<NotificationCategory>, push: impl FnOnce(&Self) -> bool) {
        let seen = self.seen(member, None).await;
        let prefs = seen.as_ref().map(|seen| seen.prefs.clone()).unwrap_or_default();
        let badge_of = |device: Option<&DeviceId>| prefs.badge_source_for(device).badge(counts.open_asks, counts.unread);
        // Live: one frame for each badge a device has and what is taken off
        // it, to the lines of the devices that have it so.
        let frame_of = |device: Option<&DeviceId>| NotifyDismiss { collapse_id: takes_off.off(device).unwrap_or_default().to_owned(), badge: badge_of(device) };
        let mut frames: Vec<NotifyDismiss> = Vec::new();
        for key in shape_keys(&prefs, takes_off.devices()) {
            let one = frame_of(key);
            if !frames.contains(&one) {
                frames.push(one);
            }
        }
        for one in frames {
            let allow = |device: Option<&str>| frame_of(device.and_then(|d| DeviceId::parse(d).ok()).as_ref()) == one;
            self.lines.notify_member(member, NOTIFICATIONS_FEATURE, &pill_proto::client::FeedFrame::NotifyDismiss(one.clone()), &allow);
        }
        if !push(self) {
            return;
        }
        let dismissal = ClientNotification { sound: None, ..self.notification(DISMISS_KIND, String::new(), String::new(), None, None, None, None) };
        let Some(seen) = seen else { return };
        let Ok(pushes) = self.keys.get_member_push_devices(member) else { return };
        let focus = self.focused();
        // Whether a dismissal's badge counted the assistant's unread
        // messages: reading the chat must set that badge again too.
        let mut badged_unread = false;
        for push in pushes {
            let counts_chat = prefs.badge_source_for(Some(&push.device)).counts_assistant();
            let taken_off = takes_off.off(Some(&push.device));
            if taken_off.is_none() && (!counts_chat || push.provider == PushProvider::Fcm) {
                continue;
            }
            if !seen.devices.get(&push.device).is_some_and(|row| push_eligible(row, &push)) {
                continue;
            }
            let notification = ClientNotification { badge: Some(badge_of(Some(&push.device))), collapse_id: taken_off.map(str::to_owned), ..dismissal.clone() };
            let out = Outgoing { member: member.clone(), category: held_as, project: None, words_of: Vec::new(), notification: notification.clone(), priority: PushPriority::Silent, ttl_secs: 3600 };
            if self.check(&out, &seen, &focus, Some(&push.device), NotificationChannel::Push).is_err() {
                continue;
            }
            if self.send_push(&seen, push, &out, &notification, false).is_some() {
                badged_unread |= counts.unread > 0 && counts_chat;
            }
        }
        if let Some(assistant) = counts.assistant_thread.as_ref().filter(|_| badged_unread) {
            self.remember_pushed(member, &crate::in_app::notification_collapse_id(assistant));
        }
    }

    /// What `member`'s badge counts from: the open asks waiting for him and
    /// his assistant's In-app messages he has not read.
    async fn counts(&self, member: &MemberId) -> Counts {
        let member = member.clone();
        self.record
            .read(move |s| {
                let open_asks = s.all::<Ask>()?.iter().filter(|a| a.state == AskState::Open && a.for_hive.is_none() && a.held.is_none() && a.to.as_ref().is_none_or(|to| *to == member)).count() as u32;
                let (unread, assistant_thread) = crate::in_app::unread(s, &member)?;
                Ok(Counts { open_asks, unread, assistant_thread })
            })
            .await
            .unwrap_or_default()
    }

    /// [`Notifications::counts`] for the badge of a push going again to
    /// `device`. Where that badge counts unread messages, the chat is
    /// remembered as pushed (as [`Notifications::deliver`] does), so reading
    /// it sets the badge again; and counted once more after, as this runs
    /// beside the events: a read just before was not dismissed here, and is
    /// in the second count.
    async fn counts_again(&self, member: &MemberId, prefs: &MemberNotificationPrefs, device: &DeviceId) -> Counts {
        let counts = self.counts(member).await;
        let counted = counts.unread > 0 && prefs.badge_source_for(Some(device)).counts_assistant();
        let Some(assistant) = counts.assistant_thread.as_ref().filter(|_| counted) else { return counts };
        self.remember_pushed(member, &crate::in_app::notification_collapse_id(assistant));
        self.counts(member).await
    }

    /// Whether `out` may go to `device` (none: a line that named none) by
    /// `channel`, by its member's choices and what `focus` holds in use, and
    /// if not, why. One of no category always may.
    fn check(&self, out: &Outgoing, seen: &Seen, focus: &FocusSnapshot, device: Option<&DeviceId>, channel: NotificationChannel) -> Result<(), Suppressed> {
        let Some(category) = out.category else { return Ok(()) };
        let candidate = Candidate { category, project: out.project.as_ref(), policy: seen.policy.as_ref(), local_minute: local_minute(self.now(), &seen.zone) };
        evaluate_notification_for(&seen.prefs, &candidate, device, focused_elsewhere(focus, &out.member, device), channel)?;
        if device.is_some_and(|device| on_screen(focus, device, category)) {
            return Err(Suppressed::ViewingChat);
        }
        Ok(())
    }

    /// What one notification for `member` reads of the record.
    async fn seen(&self, member: &MemberId, project: Option<&ProjectId>) -> Option<Seen> {
        let (member, project, apart) = (member.clone(), project.cloned(), self.apart);
        self.record
            .read(move |s| {
                let Some(row) = s.find::<Member>(member.as_str())? else { return Ok(None) };
                if row.revoked {
                    return Ok(None);
                }
                let policy = match &project {
                    Some(p) => s.find::<Project>(p.as_str())?.and_then(|p| p.settings.notifications),
                    None => None,
                };
                let ws = s.find::<Workspace>(WORKSPACE_KEY)?;
                let zone = row.notification_prefs.as_ref().and_then(|p| p.quiet_hours.as_ref()).and_then(|q| q.timezone.clone()).or_else(|| ws.as_ref().map(|w| w.timezone.clone())).unwrap_or_default();
                let relay = ws.as_ref().filter(|w| w.connection.relay.on).map(|w| w.connection.relay.origin().to_owned());
                let devices = s.all::<Device>()?.into_iter().filter(|d| d.member.as_ref() == Some(&member)).map(|d| (d.id.clone(), d)).collect();
                let prefs = row.notification_prefs.unwrap_or_default();
                let prefs = if apart { prefs } else { prefs.without_channels() };
                Ok(Some(Seen { prefs, policy, zone, devices, relay }))
            })
            .await
            .ok()
            .flatten()
    }

    /// Sends one notification to every device of its member's that may
    /// have it: live to each screen that takes it, and a push to each
    /// registered device not in use on a screen now. Live frames go at
    /// once; pushes go on tasks of their own, waited on only when `wait`
    /// (an agent's ping, which says where it went).
    ///
    /// Each device is sent it as [`shape`] makes it for that device: its
    /// badge, its words and its sound.
    async fn deliver(self: &Arc<Self>, out: Outgoing, wait: bool) -> Delivery {
        let Some(seen) = self.seen(&out.member, out.project.as_ref()).await else { return Delivery::default() };
        let counts = if sets_badge(&out.notification.kind) { Some(self.counts(&out.member).await) } else { None };
        let shaped = |device: Option<&DeviceId>| shape(&out.notification, &seen.prefs, device, out.category, counts.as_ref());
        // Which devices are in use, read once for the whole delivery (which
        // way each is told, whether another is in use, what is on screen):
        // a device in use is shown it in the app, one not in use (or a line
        // that named no device) the system's own way, so no device is told
        // both ways nor neither as its focus changes mid-way. Not weighed
        // apart: every device by the one list, as a push has it.
        let focus = self.focused();
        let in_use: HashSet<DeviceId> = focus.iter().map(|(device, _, _)| device.clone()).collect();
        let check = |device: Option<&DeviceId>, channel: NotificationChannel| self.check(&out, &seen, &focus, device, channel);
        let channel_of = |device: Option<&DeviceId>| if self.apart && device.is_some_and(|d| in_use.contains(d)) { NotificationChannel::InApp } else { NotificationChannel::Push };
        let mut delivery = Delivery::default();
        let mut last_why = None;
        // Live, to each screen that takes it and may have it: one frame for
        // each way a device has it, to the lines of the devices that do.
        let mut shapes: Vec<ClientNotification> = Vec::new();
        for key in shape_keys(&seen.prefs, seen.devices.keys()) {
            let one = shaped(key);
            if !shapes.contains(&one) {
                shapes.push(one);
            }
        }
        let held_back: Mutex<Option<Suppressed>> = Mutex::new(None);
        // Devices in use that held it back in the app: never pushed to as
        // well, so a phone open with in-app notifications off is not shown a
        // push banner over the app.
        let suppressed_in_use: Mutex<HashSet<DeviceId>> = Mutex::new(HashSet::new());
        // Of those, the ones that held it back by a switch (the in-app way or
        // its category off) while it changes the badge: sent the badge alone.
        let badge_only: Mutex<HashSet<DeviceId>> = Mutex::new(HashSet::new());
        let mut reached: HashSet<DeviceId> = HashSet::new();
        for one in shapes {
            for channel in NotificationChannel::ALL {
                let frame = pill_proto::client::FeedFrame::Notify(ClientNotification { channel: self.apart.then_some(channel), ..one.clone() });
                let allow = |device: Option<&str>| {
                    let device = device.and_then(|d| DeviceId::parse(d).ok());
                    if shaped(device.as_ref()) != one || channel_of(device.as_ref()) != channel {
                        return false;
                    }
                    let hold = |why: Suppressed| {
                        *held_back.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(why);
                        false
                    };
                    // A device whose pushes the member switched off is
                    // shown none on a line it keeps open in the background.
                    if self.apart && channel == NotificationChannel::Push && device.as_ref().and_then(|d| seen.devices.get(d)).and_then(|row| row.push.as_ref()).is_some_and(|meta| !meta.enabled) {
                        return hold(Suppressed::ChannelOff);
                    }
                    match check(device.as_ref(), channel) {
                        Ok(()) => true,
                        Err(why) => {
                            if let (NotificationChannel::InApp, Some(device)) = (channel, &device) {
                                suppressed_in_use.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(device.clone());
                                if counts.is_some() && matches!(why, Suppressed::ChannelOff | Suppressed::CategoryOff) {
                                    badge_only.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(device.clone());
                                }
                            }
                            hold(why)
                        }
                    }
                };
                let lines = self.lines.notify_member(&out.member, NOTIFICATIONS_FEATURE, &frame, &allow);
                reached.extend(lines.into_iter().flatten().filter_map(|d| DeviceId::parse(&d).ok()));
            }
        }
        // Devices in use shown it in the app (a line it reached) or that held
        // it back there: a line in use too full to take it is pushed to.
        let mut handled_in_use: HashSet<DeviceId> = reached.iter().filter(|device| in_use.contains(*device)).cloned().collect();
        handled_in_use.extend(suppressed_in_use.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner));
        // A screen in use that held it back by a switch still has its badge
        // set: a frame that dismisses nothing and says only the badge. It
        // is not where it went, and no push goes for it.
        let badge_only = badge_only.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(counts) = counts.as_ref().filter(|_| !badge_only.is_empty()) {
            let badge_of = |device: Option<&DeviceId>| seen.prefs.badge_source_for(device).badge(counts.open_asks, counts.unread);
            let mut badges: Vec<u32> = Vec::new();
            for device in &badge_only {
                let badge = badge_of(Some(device));
                if !badges.contains(&badge) {
                    badges.push(badge);
                }
            }
            for badge in badges {
                let notification = ClientNotification { sound: None, badge: Some(badge), channel: Some(NotificationChannel::InApp), ..self.notification(DISMISS_KIND, String::new(), String::new(), None, None, None, None) };
                let frame = pill_proto::client::FeedFrame::Notify(notification);
                let allow = |device: Option<&str>| device.and_then(|d| DeviceId::parse(d).ok()).is_some_and(|d| badge_only.contains(&d) && badge_of(Some(&d)) == badge);
                self.lines.notify_member(&out.member, NOTIFICATIONS_FEATURE, &frame, &allow);
            }
        }
        if let Some(why) = *held_back.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            last_why = Some(why);
        }
        // A screen it reached that registers for pushes is a phone's or a
        // tablet's; any other is a desktop's.
        for device in &reached {
            let channel = if seen.devices.get(device).is_some_and(|d| d.push.is_some()) { "mobile" } else { "desktop" };
            if !delivery.channels.contains(&channel) {
                delivery.channels.push(channel);
            }
        }
        // A push to each registered device, unless it is in use now on a
        // screen that was just shown it: a phone whose app is in the
        // background keeps its line a while, and is pushed to as well.
        let mut sending = Vec::new();
        // Whether a push went whose badge counted the assistant's unread
        // messages: reading the chat must set that badge again too.
        let mut badged_unread = false;
        for push in self.keys.get_member_push_devices(&out.member).unwrap_or_default() {
            if shown_in_use(&push.device, &handled_in_use, |device| in_use.contains(device)) {
                continue;
            }
            let Some(row) = seen.devices.get(&push.device) else { continue };
            if !push_eligible(row, &push) {
                continue;
            }
            if let Err(why) = check(Some(&push.device), NotificationChannel::Push) {
                last_why = Some(why);
                continue;
            }
            let notification = shaped(Some(&push.device));
            let counts_unread = counts.as_ref().is_some_and(|counts| counts.unread > 0) && seen.prefs.badge_source_for(Some(&push.device)).counts_assistant();
            let shown_live = reached.contains(&push.device);
            let device = push.device.clone();
            if let Some(task) = self.send_push(&seen, push, &out, &notification, shown_live) {
                sending.push(task);
                delivery.devices.insert(device);
                badged_unread |= counts_unread;
            }
        }
        if !sending.is_empty() {
            if let Some(collapse_id) = &out.notification.collapse_id {
                self.remember_pushed(&out.member, collapse_id);
            }
            // An ask's push that counted the unread chat: a read of the
            // chat dismisses on its device as well, so its badge is set
            // again there.
            if let Some(assistant) = counts.as_ref().and_then(|counts| counts.assistant_thread.as_ref()).filter(|_| badged_unread) {
                self.remember_pushed(&out.member, &crate::in_app::notification_collapse_id(assistant));
            }
        }
        delivery.devices.extend(reached);
        if wait {
            let mut pushed = false;
            for task in sending {
                match task.await.unwrap_or(Posted::Refused) {
                    Posted::Taken => pushed = true,
                    Posted::Busy(_) => delivery.queued = true,
                    Posted::Refused => {}
                }
            }
            if pushed && !delivery.channels.contains(&"mobile") {
                delivery.channels.push("mobile");
            }
        }
        if delivery.channels.is_empty() && !delivery.queued {
            delivery.suppressed = last_why;
        }
        delivery
    }

    /// Seals one push of `out` here, `shaped` for its device, then sends it
    /// on a task of its own. What became of it, from the task; none when
    /// nothing can go (no relay, no key, nothing sealed). One the relay is
    /// too busy for goes again on another task
    /// ([`Notifications::push_later`]), which nobody waits on. `shown_live`:
    /// whether the device was sent it live as well.
    fn send_push(self: &Arc<Self>, seen: &Seen, push: crate::keys::DevicePush, out: &Outgoing, shaped: &ClientNotification, shown_live: bool) -> Option<tokio::task::JoinHandle<Posted>> {
        let origin = pill_link_protocol::canonical_origin(seen.relay.as_deref()?).ok()?;
        let params = self.sealed(&push, shaped, out.priority, out.ttl_secs)?;
        let turn = PushTurn::take(&self.newest, &push.device, push_place(shaped));
        let sending = Sending { origin, device: push.device.clone(), out: out.clone(), badged: shaped.badge.is_some(), shown_live, turn };
        let me = self.clone();
        Some(tokio::spawn(async move {
            let Some(slot) = me.post_slot().await else { return Posted::Refused };
            let posted = me.post_push(slot, &sending, push.updated_at, &params).await;
            if let Posted::Busy(asked) = posted {
                tokio::spawn(async move { me.push_later(sending, asked).await });
            }
            posted
        }))
    }

    /// One of the [`PUSHES_AT_ONCE`] slots a push is posted in, once free.
    async fn post_slot(&self) -> Option<OwnedSemaphorePermit> {
        self.pushes.clone().acquire_owned().await.ok()
    }

    /// `notification`, sealed for the device `push` registers.
    fn sealed(&self, push: &crate::keys::DevicePush, notification: &ClientNotification, priority: PushPriority, ttl_secs: u32) -> Option<PushParams> {
        let hub_id = self.identity.as_ref()?.hub_id().to_string();
        let envelope = match push_crypto::seal_notification(&push.public_key, &hub_id, push.device.as_str(), notification) {
            Ok(envelope) => envelope,
            Err(why) => {
                eprintln!("pill-hub: a notification could not be sealed for a device: {why}");
                return None;
            }
        };
        // Opaque to the relay, APNs and FCM: the real one is in the envelope.
        let collapse_id = push_place(notification).map(|c| push_crypto::relay_collapse_id(&push.public_key, c));
        let topic = match push.provider {
            PushProvider::Apns => push.topic.clone(),
            PushProvider::Fcm => None,
        };
        Some(PushParams { provider: push.provider, environment: push.environment, priority, ttl_secs, device_token: push.token.clone(), ciphertext: envelope, collapse_id, topic })
    }

    /// Posts a push once, in its `slot`: signed now (so its clock is the
    /// moment it goes, and its nonce its own), then posted, unless a later
    /// push (a dismissal among them) took its place while it waited for the
    /// slot. `kept_at`: when the registration it is for was kept.
    async fn post_push(&self, slot: OwnedSemaphorePermit, sending: &Sending, kept_at: Millis, params: &PushParams) -> Posted {
        let Some(identity) = &self.identity else { return Posted::Refused };
        if !sending.turn.holds() {
            return Posted::Refused;
        }
        let mut nonce = [0u8; 16];
        if getrandom::fill(&mut nonce).is_err() {
            return Posted::Refused;
        }
        let body = push_crypto::signed_request(identity.signing_key(), &sending.origin, self.now().max(0) as u64, &nonce, params);
        let url = format!("{}{PUSH_PATH}", sending.origin);
        let answer = self.relay.post(&url, body).await;
        // Let go here: never held while waiting on the registrations' lock
        // below, or to go again.
        drop(slot);
        match answer {
            Ok(answer) if (200..300).contains(&answer.status) => Posted::Taken,
            Ok(answer) if answer.status == 410 || answer.drop_token => {
                // Only the registration this push was for: one made
                // since is kept.
                let _held = self.reg_lock.lock().await;
                // Its row goes with it: while a move copies the hub, neither.
                if let Ok(_writing) = self.keys.writing().await {
                    if self.keys.remove_device_push_if(&sending.device, kept_at).unwrap_or(false) {
                        self.clear_record(&sending.device).await;
                    }
                }
                Posted::Refused
            }
            Ok(answer) => {
                eprintln!("pill-hub: the relay refused a push ({})", answer.status);
                if answer.busy() { Posted::Busy(answer.retry_after) } else { Posted::Refused }
            }
            Err(why) => {
                eprintln!("pill-hub: a push was not sent: {why}");
                Posted::Refused
            }
        }
    }

    /// Sends a push the relay was too busy for again, up to [`PUSH_TRIES`]
    /// in all, waiting before each ([`push_retry_in`]; `asked`: what the
    /// relay asked the first time). Its slot is taken before it is read
    /// anew, so what it goes by is not from before a wait for one.
    async fn push_later(&self, sending: Sending, mut asked: Option<Duration>) {
        let seed = format!("{}:{}", sending.device, sending.turn.n);
        for tries in 1..PUSH_TRIES {
            self.relay.pause(push_retry_in(tries, asked, &seed)).await;
            let Some(slot) = self.post_slot().await else { return };
            let Some((kept_at, params)) = self.push_again(&sending).await else { return };
            match self.post_push(slot, &sending, kept_at, &params).await {
                Posted::Taken | Posted::Refused => return,
                Posted::Busy(again) => asked = again,
            }
        }
        eprintln!("pill-hub: a push was given up after {PUSH_TRIES} tries: the relay is too busy");
    }

    /// A push that waited, checked, shaped and sealed anew as
    /// [`Notifications::deliver`] would now, for the device's registration
    /// as it is, with when that was kept. None when it is no longer wanted:
    /// a later push (a dismissal among them) took its place, the relay was
    /// turned off or changed, the device unpaired or its pushes off, the
    /// member's choices hold it back, or the device it was shown on live is
    /// in use. Its words are kept off a lock screen if their project was
    /// sealed since. Its badge, where it sets one, is counted again: a push
    /// that went ahead of it may have set a newer one.
    async fn push_again(&self, sending: &Sending) -> Option<(Millis, PushParams)> {
        if !sending.turn.holds() {
            return None;
        }
        let out = &sending.out;
        let sealed = self.any_sealed(&out.words_of).await;
        let seen = self.seen(&out.member, out.project.as_ref()).await?;
        if pill_link_protocol::canonical_origin(seen.relay.as_deref()?).ok()? != sending.origin {
            return None;
        }
        let push = self.keys.get_member_push_devices(&out.member).ok()?.into_iter().find(|push| push.device == sending.device)?;
        if !push_eligible(seen.devices.get(&push.device)?, &push) {
            return None;
        }
        let focus = self.focused();
        let in_use = focus.iter().any(|(device, _, _)| *device == push.device);
        if (sending.shown_live && in_use) || self.check(out, &seen, &focus, Some(&push.device), NotificationChannel::Push).is_err() {
            return None;
        }
        let counts = if sending.badged { Some(self.counts_again(&out.member, &seen.prefs, &push.device).await) } else { None };
        let mut notification = out.notification.clone();
        if sealed {
            seal_words(&mut notification, out.category);
        }
        let shaped = shape(&notification, &seen.prefs, Some(&push.device), out.category, counts.as_ref());
        let params = self.sealed(&push, &shaped, out.priority, out.ttl_secs)?;
        Some((push.updated_at, params))
    }

    // ------------------------------------------------------------ agents

    /// `notify_user`, from `thread`: its answer, or why not as the tool's
    /// error.
    pub async fn notify_user(self: &Arc<Self>, thread: &ThreadId, args: &Value) -> (String, Option<String>) {
        let ping = match read_ping(args) {
            Ok(ping) => ping,
            Err(why) => return (String::new(), Some(why)),
        };
        let id = thread.clone();
        let Ok(Some(row)) = self.record.read(move |s| s.find::<Thread>(id.as_str())).await else {
            return (String::new(), Some("this thread is not in the record".into()));
        };
        let scope = row.project.as_ref().map_or_else(|| format!("thread:{}", row.id), |p| p.to_string());
        let admitted = self.limiter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).admit(thread, &scope, ping.dedupe_key.as_deref(), self.now());
        let answer = |status: &str, channels: &[&str]| json!({ "status": status, "channels_sent": channels }).to_string();
        match admitted {
            Admitted::RateLimited => return (answer("rate_limited", &[]), None),
            Admitted::Deduplicated => return (answer("deduplicated", &[]), None),
            Admitted::Go => {}
        }
        let category = NotificationCategory::AgentPings;
        let link = ping.deep_link.clone().unwrap_or_else(|| format!("pill://thread/{}", row.id));
        // A ping collapses onto another only by its key: one with none
        // takes no collapse slot on the device.
        let collapse = ping.dedupe_key.as_deref().map(|k| ping_collapse_id(&scope, k));
        let notification = self.of_project(category, row.project.as_ref(), ping.title.clone(), ping.body.clone(), link, collapse, None).await;
        let to = match &row.origin {
            ThreadOrigin::Member { member } => Some(member.clone()),
            _ => None,
        };
        let priority = if ping.high { PushPriority::High } else { PushPriority::Normal };
        let mut channels: Vec<&str> = Vec::new();
        let (mut queued, mut suppressed) = (false, false);
        for member in self.members_for(to.as_ref()).await {
            let out = Outgoing { member, category: Some(category), project: row.project.clone(), words_of: row.project.iter().cloned().collect(), notification: notification.clone(), priority, ttl_secs: 3600 };
            let delivery = self.deliver(out, true).await;
            queued |= delivery.queued;
            suppressed |= delivery.suppressed.is_some();
            for channel in delivery.channels {
                if !channels.contains(&channel) {
                    channels.push(channel);
                }
            }
        }
        // Nothing reached yet, but a push goes again: it may still arrive,
        // so it is never said to have nowhere to go. Nothing reached and
        // nothing held back: no device takes it (or the relay is off or
        // down, which is as good as none).
        let status = if !channels.is_empty() {
            "delivered"
        } else if queued {
            "queued"
        } else if suppressed {
            "suppressed_by_prefs"
        } else {
            "no_capable_device"
        };
        (answer(status, &channels), None)
    }
}

/// The events that may notify or take a notification away.
fn wanted(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::NoticePosted
            | EventKind::NoticeDismissed
            | EventKind::NoticeAged
            | EventKind::NoticeWithdrawn
            | EventKind::AskRaised
            | EventKind::AskEscalated
            | EventKind::AskReleased
            | EventKind::AskAnswered
            | EventKind::AskWithdrawn
            | EventKind::AskHeld
            | EventKind::TurnEnded
            | EventKind::ChannelInAppDelivered
            | EventKind::ChannelEdited
            | EventKind::ChannelUnsent
            | EventKind::MemberInAppRead
            | EventKind::ItemClosed
            | EventKind::ItemStuck
            | EventKind::UpdateAvailable
            | EventKind::FleetSet
            | EventKind::NotificationsTestAsked
            | EventKind::DevicePushMetaSet
            | EventKind::DeviceRevoked
    )
}

/// Which category a thread's ended turn notifies as, if it does: as
/// [`done_category`]. A Home thread or the member's own discussion only for
/// a turn a member asked for (his message, never a peer's, a board wake, a
/// timer or a check-in); Agent Activity for any turn, the agents' own work
/// being what it reports, but only once the discussion settles: none while
/// a message still waits for a turn of its own, nor once the next turn took
/// it (the row is read after the turn ended, and a turn that ends leaves the
/// thread warm before it says so).
pub fn turn_category(thread: &Thread, roles: &HashMap<RoleId, Role>) -> Option<(NotificationCategory, &'static str)> {
    let done = done_category(thread, roles)?;
    if done.0 == NotificationCategory::AgentActivity {
        let busy = !thread.queued.is_empty() || matches!(thread.state, ThreadState::Running | ThreadState::Queued);
        return (!busy).then_some(done);
    }
    thread.turn_by.as_ref().and_then(|by| by.member())?;
    Some(done)
}

/// Which category a thread's ended turn is, and the deep link's kind: a
/// Home thread a member started (never a helper, a routine's run, the
/// Assistant's, a contact's or the hub's own); in a project, one listed
/// under the member's Discussions ([`crate::thread_search::is_discussion`]:
/// his own, one he brought in, a channel's or a View's, and one Hive or an
/// agent opened that he took up, pinned or replied in) is
/// [`NotificationCategory::DiscussionDone`]; one still under the project's
/// Agent Activity ([`is_agent_discussion`]) is
/// [`NotificationCategory::AgentActivity`]. None for any other: a hidden
/// check-in, a helper, a routine's run, or a worker the hub dispatched on an
/// item.
pub fn done_category(thread: &Thread, roles: &HashMap<RoleId, Role>) -> Option<(NotificationCategory, &'static str)> {
    if thread.origin.is_hidden_hub() || thread.parent.as_ref().is_some_and(|p| p.parent_as == ParentAs::Helper) {
        return None;
    }
    if thread.project.is_none() {
        // A fork (`thread.fork`) is a thread of the member's own: told as any
        // Home thread he started. A helper or a hand-off never is.
        let own = thread.parent.as_ref().is_none_or(|p| p.parent_as == ParentAs::Fork);
        return (matches!(thread.origin, ThreadOrigin::Member { .. }) && thread.assistant.is_none() && own).then_some((NotificationCategory::ThreadDone, "thread"));
    }
    if crate::thread_search::is_discussion(thread, roles) {
        return Some((NotificationCategory::DiscussionDone, "discussion"));
    }
    is_agent_discussion(thread, roles).then_some((NotificationCategory::AgentActivity, "discussion"))
}

/// Whether a project thread is one of the project's Agent Activity
/// discussions, as the app's `isAgentDiscussion` (`thread/hive-activity.ts`)
/// reads it: Hive or an agent opened it, it is in the project's Hive role
/// (one with no role is in neither list), the member has not taken it as
/// his ([`Thread::members_discussion`]), and it is never a worker the hub
/// dispatched on an item (shown in that item's role).
fn is_agent_discussion(thread: &Thread, roles: &HashMap<RoleId, Role>) -> bool {
    matches!(thread.origin, ThreadOrigin::Hub { .. } | ThreadOrigin::Thread { .. })
        && !thread.members_discussion()
        && !thread.origin.is_dispatched_worker()
        && thread.role.as_ref().and_then(|id| roles.get(id)).is_some_and(|role| role.project_role == Some(ProjectRole::Hive))
}

/// An ask's one line: its first part's question, or its title.
fn ask_line(ask: &Ask) -> String {
    let said = ask.parts.first().map(|part| match &part.spec {
        PartSpec::Choice { question, .. } => question.clone(),
        PartSpec::Approve { action, does, .. } => if does.trim().is_empty() { action.clone() } else { format!("{action}: {does}") },
        PartSpec::Text { question, .. } => question.clone(),
        _ => String::new(),
    });
    match said {
        Some(said) if !said.trim().is_empty() => said.trim().to_owned(),
        _ if ask.parts.len() > 1 => format!("{} questions", ask.parts.len()),
        _ => String::new(),
    }
}

/// An ask's body as a push and the lock screen show it: its one line, and
/// for an ask a view raised (`Actor::Page`) the view it came from first
/// (`via view "<Title>" · <line>`), just `via view` when its title is gone.
/// The title is read plain before it is cut, so no mark is cut in two and
/// none takes its room; it goes in escaped, as [`Notifications::notification`]
/// reads the body whole and must say those words as they are.
fn ask_body(ask: &Ask, view: Option<&str>) -> String {
    let line = ask_line(ask);
    if ask.raised.by.page().is_none() {
        return line;
    }
    let via = match view.map(|title| plain::plain_title(&without_bidi(title))).filter(|title| !title.is_empty()) {
        Some(title) => format!("via view \"{}\"", plain::escaped(&capped(&title, VIEW_TITLE_MOST))),
        None => "via view".to_owned(),
    };
    if line.is_empty() { via } else { format!("{via} · {line}") }
}

/// A version as a person reads it: with no `v`, nor a build's commit.
fn plain_version(version: &str) -> &str {
    let version = version.trim().trim_start_matches('v');
    version.split('+').next().unwrap_or(version)
}

/// What a release's notification says: its version, for the machines alone
/// where the hub runs it already, and its notes' headline (their first
/// `## …`), else where to go.
fn update_words(offer: &pill_proto::fleet::UpdateAvailable) -> (String, String) {
    let version = plain_version(&offer.version);
    let title = if offer.updates_hub { format!("Pill {version} available") } else { format!("Pill {version} for machines") };
    let headline = offer.notes.lines().find_map(|line| line.trim().strip_prefix("## ")).map(str::trim).unwrap_or_default();
    (title, words_or(headline.to_owned(), "Open Updates to review and install."))
}

/// Whether a project is in a sealed compartment.
fn is_sealed(store: &pill_record::SqliteStore, project: &Project) -> Result<bool, pill_record::StoreError> {
    Ok(match &project.compartment {
        Some(c) => store.find::<Compartment>(c.as_str())?.is_some_and(|c| c.sealed),
        None => false,
    })
}

/// Takes a sealed project's words out of its notification: it says its
/// kind alone, names no project and is not answered from a lock screen. The
/// assistant's In-app message keeps its title (the assistant's name) and
/// its reply.
fn seal_words(notification: &mut ClientNotification, category: Option<NotificationCategory>) {
    if let Some(category) = category.filter(|category| *category != NotificationCategory::InAppAssistant) {
        notification.title = sealed_title(category).to_owned();
    }
    notification.body = SEALED_BODY.to_owned();
    notification.project_name = None;
    notification.quick_approve = None;
}

fn sealed_title(category: NotificationCategory) -> &'static str {
    match category {
        NotificationCategory::InboxNotices => "New notice",
        NotificationCategory::InboxAsksBlocking | NotificationCategory::InboxAsksNonBlocking => "New ask",
        NotificationCategory::ThreadDone => "Thread finished",
        NotificationCategory::DiscussionDone => "Discussion finished",
        NotificationCategory::AgentActivity => "Agent activity",
        NotificationCategory::TaskDone => "Task update",
        NotificationCategory::AgentPings => "An agent pinged you",
        NotificationCategory::InAppAssistant => "New message",
        NotificationCategory::Updates => "Update available",
    }
}

/// A notification's title in plain words ([`plain::plain_title`]), before
/// it is cut: an empty one stays empty (a dismissal's), and one that was
/// all marks (`---`, `![](x.png)`) says [`PLAIN_TITLE_LEFT`] rather than
/// nothing.
fn plain_title_or_kind(title: &str) -> String {
    if title.trim().is_empty() {
        return String::new();
    }
    let plain = plain::plain_title(title);
    if plain.is_empty() { PLAIN_TITLE_LEFT.to_owned() } else { plain }
}

/// `body` as written, or `left` when it is marks alone (`---`, `![](x.png)`)
/// and would say nothing once read plain.
fn words_or(body: String, left: &str) -> String {
    if plain::plain_body(&without_bidi(&body)).is_empty() { left.to_owned() } else { body }
}

/// What a title that was all marks says.
pub const PLAIN_TITLE_LEFT: &str = "Notification";

/// `text` cut to `most` characters, with `…` where it was cut.
fn capped(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(most.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// A record command id for a device's push registration: what it is, the
/// device, the moment, this process's nonce ([`crate::files::process_nonce`])
/// and a count. Never the same twice: the same registration again in the
/// same millisecond (after a clear) would otherwise read to the record as a
/// replay of the first and be taken for done.
fn push_command_id(what: &str, device: &DeviceId, now: Millis) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("{what}:{device}:{now}:{}:{}", crate::files::process_nonce(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// `ntf_` and 26 random lowercase hex digits.
fn new_id() -> String {
    let mut bytes = [0u8; 13];
    let _ = getrandom::fill(&mut bytes);
    format!("ntf_{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

pub use pill_proto::plain_markdown as plain;

#[cfg(test)]
mod tests;
