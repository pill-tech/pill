//! Native notifications for the app's window: macOS's User Notifications
//! framework and the desktop's own notifications on Linux (the freedesktop
//! D-Bus service). The app asks for them over IPC from the hub's own page
//! alone (see `capability`): no other page, and no other window, may call
//! them.
//!
//! Clicking a notification brings the window to the front and tells the page
//! which one it was (`pill://notification-tap`, `{ id, deep_link }`), so it can
//! open the Ask, Notice, Discussion, Thread or Task it was about. The
//! assistant's In-app message may carry a reply field (`quick_reply`): a reply
//! typed there is told to the page (`pill://notification-reply`,
//! `{ id, channel, text }`), which sends it on that In-app channel; the window
//! stays where it is. macOS offers the field; Linux shows the notification
//! without it (a click still opens the chat). Whether the
//! person is at Pill is told to the page too (`pill://window-focus`,
//! `{ focused }`, and `pill_window_is_focused`), so the hub can hold back a
//! phone's buzz while Pill is in front here: the window in focus, and the
//! screen neither locked nor asleep (`presence`).
//!
//! What a page asks to show is checked first: the title and body are clipped
//! (120 and 400 characters), control, direction-override and invisible
//! characters go (joiners and direction marks that text needs stay), and a
//! link must stay inside Pill (`pill://…` or a path on the app's own origin),
//! in printable ASCII, and may not open pairing or sharing (`pill://pair`,
//! `pill://share`). Nothing here makes a network call.
//!
//! - macOS (`macos`): `UNUserNotificationCenter`, from the installed app
//!   alone (an unbundled build, `cargo test` among them, never touches it and
//!   reads `unsupported`). Permission is the system's own, asked for with
//!   `pill_notify_request_permission` (or by the first show, if never asked).
//!   A delegate of the app's own, set once at launch, hears each click as it
//!   happens: nothing waits or polls. A notification's key is its request's
//!   identifier, so a second one with the same `collapse_id` takes the first
//!   one's place, and dismissing takes it out of Notification Center; `keys`
//!   keeps a dismissal or newer show from being overtaken by an older show
//!   still on its way.
//! - Linux (`linux`): one persistent session-bus connection for
//!   notifications (made again if the bus goes), subscribed to the service's
//!   own `ActionInvoked` and `NotificationClosed` before anything is shown,
//!   and forgetting what it showed when the service changes owner. Presence
//!   watchers keep connections of their own. Every D-Bus call has a time
//!   limit, and what is on screen is kept in `live`, never locked across a
//!   call.
//! - The screen's lock and sleep come from the distributed notification
//!   center and NSWorkspace on macOS, logind and the screensaver on Linux.

mod keys;
mod live;
mod presence;

#[cfg(target_os = "linux")]
#[path = "notify/linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "notify/macos.rs"]
mod os;

use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow, WindowEvent};

#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(unused_imports))]
use presence::{PresenceState, Source};

/// The one window the app's IPC is given to.
pub const MAIN: &str = "main";
pub const TAP_EVENT: &str = "pill://notification-tap";
pub const FOCUS_EVENT: &str = "pill://window-focus";
pub const REPLY_EVENT: &str = "pill://notification-reply";

pub const TITLE_MAX: usize = 120;
pub const BODY_MAX: usize = 400;
pub const LINK_MAX: usize = 2048;
pub const ID_MAX: usize = 128;
/// A reply field's In-app channel name, its button and its placeholder, in
/// UTF-16 code units (as the phones and the web app count them).
pub const REPLY_CHANNEL_MAX: usize = 64;
pub const REPLY_LABEL_MAX: usize = 64;
pub const REPLY_PLACEHOLDER_MAX: usize = 128;
/// The longest reply told to the page, in UTF-16 code units; a longer one
/// opens the chat instead, to be written there.
pub const REPLY_TEXT_MAX: usize = 4000;
/// Notifications whose click is kept at once on Linux; past this the oldest
/// stays on screen without click-to-focus. (macOS keeps them itself.)
#[allow(dead_code)]
pub const LIVE_MAX: usize = live::LIVE_CAP;

/// The commands the hub's page may call, as `build.rs` names them.
pub const COMMANDS: &[&str] = &[
    "pill_notify_permission",
    "pill_notify_request_permission",
    "pill_notify_show",
    "pill_notify_dismiss",
    "pill_notify_set_badge",
    "pill_window_is_focused",
    "pill_notify_quick_replies",
    "pill_notify_quick_replies_done",
];
/// What the page asks to show. Field names are snake_case; the camelCase
/// spellings the web app uses elsewhere are taken as well. A field this
/// version does not know is refused (the bridge in `script` passes only
/// these, so a newer app still works with an older shell).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopNotifyRequest {
    pub id: String,
    pub title: String,
    /// Missing and `null` both read as no body.
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default, alias = "deepLink")]
    pub deep_link: Option<String>,
    #[serde(default, alias = "collapseId")]
    pub collapse_id: Option<String>,
    #[serde(default)]
    pub sound: Option<Sound>,
    #[serde(default)]
    pub badge: Option<u32>,
    /// A reply field, on the assistant's In-app message alone.
    #[serde(default, alias = "quickReply")]
    pub quick_reply: Option<ReplyRequest>,
}

/// A reply field as the page asks for it (`pill.push.v1`'s `quick_reply`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyRequest {
    pub channel: String,
    /// The hub the page is paired with: a reply typed on the notification
    /// is held for that hub alone. Left out, no field is shown.
    #[serde(default, alias = "hubId")]
    pub hub_id: Option<String>,
    #[serde(default)]
    pub reply_label: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
}

/// Whether a notification plays a sound: `true`/`false`, or `pill.push.v1`'s
/// `"default"`/`"subtle"`/`"none"`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Sound {
    On(bool),
    Named(String),
}

/// How a notification sounds once checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// The system's own sound.
    Default,
    /// A softer one where the system has it: neither macOS nor the
    /// freedesktop service offers one, so the system's own plays.
    Subtle,
    /// None.
    Silent,
}

impl Tone {
    pub fn plays(self) -> bool {
        self != Tone::Silent
    }
}

impl Sound {
    pub fn tone(&self) -> Result<Tone, String> {
        match self {
            Sound::On(true) => Ok(Tone::Default),
            Sound::On(false) => Ok(Tone::Silent),
            Sound::Named(name) if name == "default" => Ok(Tone::Default),
            Sound::Named(name) if name == "subtle" => Ok(Tone::Subtle),
            Sound::Named(name) if name == "none" => Ok(Tone::Silent),
            Sound::Named(_) => Err("sound: true, false, \"default\", \"subtle\" or \"none\"".into()),
        }
    }
}

/// A reply field once checked: the channel exactly as named, the hub it is
/// for, its button and placeholder as one clean line each (else `Reply` and
/// `Message`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Reply {
    pub channel: String,
    pub hub_id: String,
    pub label: String,
    pub placeholder: String,
}

/// A reply typed on a notification, held by the shell until the page has
/// handed it to the hub (`pill_notify_quick_replies_done`): its own id
/// (`client_msg_id`, `qr` and 32 hex, chosen as it is typed), the
/// notification's id, the In-app channel and hub the notification named,
/// the words, and when (ms since the epoch).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Replied {
    pub client_msg_id: String,
    pub id: String,
    pub channel: String,
    pub hub_id: String,
    pub text: String,
    pub at: u64,
}

/// The most replies the shell holds, as a phone holds (`qa.replies`).
pub const REPLIES_MOST: usize = 50;

/// A reply not handed over in a week goes, as on a phone (`QuickReply.maxAge`,
/// `QuickReplyQueue.MAX_AGE_MS`): whatever kept it from the hub will not
/// change now.
pub const REPLY_KEPT_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// Replies typed on notifications and not yet handed to the hub. Kept in
/// the shell, not the page, so one typed while no page listens (Pill
/// launched by the reply, a reload, the pairing screen) is still there when
/// one does. Full, the newest is refused (the chat opens to write it there).
/// The hub last named by the page (a notification shown, or a read) is
/// remembered: a reply typed on an older hub's notification, still in the
/// Notification Center after pairing anew, is refused as it is typed (Pill
/// opens), never held to be let go of unseen.
#[derive(Debug, Default)]
pub struct ReplyBuffer {
    replies: Vec<Replied>,
    hub_id: Option<String>,
}

impl ReplyBuffer {
    /// Holds a reply at `now`; false when full, when one with its id is held,
    /// or when it is for a hub other than the one last named.
    pub fn keep(&mut self, reply: Replied, now: u64) -> bool {
        if self.for_other_hub(&reply.hub_id) {
            return false;
        }
        self.let_go_of_old(now);
        if self.replies.len() >= REPLIES_MOST || self.replies.iter().any(|r| r.client_msg_id == reply.client_msg_id) {
            return false;
        }
        self.replies.push(reply);
        true
    }

    /// The replies for `hub_id`, oldest first, still held until `done` names
    /// them. Any for another hub (typed before pairing anew) is let go of:
    /// it is never sent to this one. Any older than `REPLY_KEPT_MS` at `now`
    /// is let go of too.
    pub fn read(&mut self, hub_id: &str, now: u64) -> Vec<Replied> {
        self.keep_only_hub(hub_id);
        self.let_go_of_old(now);
        self.replies.clone()
    }

    /// Lets go of the replies named (sent, or refused for good).
    pub fn done(&mut self, ids: &[String]) {
        self.replies.retain(|r| !ids.contains(&r.client_msg_id));
    }

    /// Lets go of every reply for a hub other than `hub_id`, and remembers
    /// it as the hub replies are for.
    pub fn keep_only_hub(&mut self, hub_id: &str) {
        self.replies.retain(|r| r.hub_id == hub_id);
        if self.hub_id.as_deref() != Some(hub_id) {
            self.hub_id = Some(hub_id.to_string());
        }
    }

    /// Lets go of every reply typed more than `REPLY_KEPT_MS` before `now`
    /// (one dated after `now`, the clock set back since, stays).
    fn let_go_of_old(&mut self, now: u64) {
        self.replies.retain(|r| now.saturating_sub(r.at) <= REPLY_KEPT_MS);
    }

    /// Lets go of every reply, and refuses any typed from now on until the
    /// page names its hub: the one they were for is no longer this window's.
    pub fn forget(&mut self) {
        self.replies.clear();
        self.hub_id = Some(String::new());
    }

    /// Whether a reply for `hub_id` is for a hub other than the one last
    /// named (a notification left from before pairing anew): `keep` refuses it.
    pub fn for_other_hub(&self, hub_id: &str) -> bool {
        self.hub_id.as_deref().is_some_and(|hub| hub != hub_id)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.replies.len()
    }
}

/// A reply's own id, as the phones make one: `qr` and 32 lowercase hex.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn new_client_msg_id() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(format!("qr{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// Now, in ms since the epoch.
fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A request once checked: safe to hand to the OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    pub title: String,
    pub body: String,
    pub deep_link: Option<String>,
    /// The collapse id, or the notification's own id: a second notice with
    /// the same key takes the first one's place.
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
    pub key: String,
    /// Whether it plays the system's sound (`subtle` does: see `Tone`).
    pub sound: bool,
    pub badge: Option<u32>,
    /// A reply field, where the system offers one (macOS).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub reply: Option<Reply>,
}

/// What the page is told when a notification is clicked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tap {
    pub id: String,
    pub deep_link: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FocusChange {
    pub focused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    Granted,
    Denied,
    /// Not asked yet: `pill_notify_request_permission` asks.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Prompt,
    Unsupported,
}

/// Where notifications go on this machine, when it has no permission of its
/// own to ask for (macOS has: `permission_for_status`).
#[cfg_attr(target_os = "macos", allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The freedesktop notification service, when one answers on the session bus.
    #[cfg_attr(windows, allow(dead_code))]
    Xdg { server: bool },
    /// No notification service this build knows (Windows).
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    None,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn permission_for(backend: Backend) -> Permission {
    match backend {
        Backend::Xdg { server: true } => Permission::Granted,
        Backend::Xdg { server: false } | Backend::None => Permission::Unsupported,
    }
}

/// macOS's `UNAuthorizationStatus`, as the page reads it: authorized,
/// provisional and ephemeral are granted, not determined is a prompt, and
/// denied (or a status this version does not know) is denied.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn permission_for_status(status: i64) -> Permission {
    match status {
        0 => Permission::Prompt,
        2..=4 => Permission::Granted,
        _ => Permission::Denied,
    }
}

/// After asking: there is no prompt left to answer, so a prompt not taken is no.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn after_request(permission: Permission) -> Permission {
    match permission {
        Permission::Prompt => Permission::Denied,
        other => other,
    }
}

/// Characters that would let a title or body show other than it reads:
/// direction embeddings, overrides and isolates, and invisible format and tag
/// characters. Kept: the zero-width joiner and non-joiner (emoji sequences,
/// Persian and Indic shaping) and the left-to-right and right-to-left marks.
fn hidden(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'
            | '\u{061C}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{206A}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// The part of a text worth cleaning: past `max * 8` characters nothing can
/// survive the clip, so it is not read. `true` when something was left off.
fn bounded(text: &str, max: usize) -> (&str, bool) {
    match text.char_indices().nth(max.saturating_mul(8)) {
        Some((at, _)) => (&text[..at], true),
        None => (text, false),
    }
}

/// `out` with an ellipsis at the end when the text it came from was cut.
fn mark_cut(out: String, cut: bool, max: usize) -> String {
    if !cut || out.ends_with('…') || max == 0 {
        return out;
    }
    let mut out: String = out.chars().take(max - 1).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

/// At most `max` characters (not bytes), cut on a character boundary with an
/// ellipsis when anything was cut.
pub fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

/// One line: control characters and runs of white space become one space.
pub fn clean_line(text: &str, max: usize) -> String {
    let (text, cut) = bounded(text, max);
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars().filter(|c| !hidden(*c)) {
        if c.is_control() || c.is_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.push(c);
    }
    mark_cut(clip(&out, max), cut, max)
}

/// Lines kept; other control characters become a space; at most one blank
/// line in a row.
pub fn clean_body(text: &str, max: usize) -> String {
    let (text, cut) = bounded(text, max);
    let text = text.replace("\r\n", "\n");
    let lines: Vec<String> = text.split(['\n', '\r']).map(|line| clean_line(line, max)).collect();
    let mut out: Vec<&str> = Vec::new();
    let mut blank = 0;
    for line in &lines {
        if line.is_empty() {
            blank += 1;
            if blank > 1 || out.is_empty() {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push(line);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    mark_cut(clip(&out.join("\n"), max), cut, max)
}

/// A notification's id or collapse id: letters, digits and `_ - . :`.
pub fn check_id(what: &str, id: &str) -> Result<String, String> {
    let id = id.trim();
    if id.is_empty() || id.len() > ID_MAX {
        return Err(format!("{what}: 1 to {ID_MAX} characters"));
    }
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':')) {
        return Err(format!("{what}: letters, digits, _ - . : only"));
    }
    Ok(id.to_string())
}

/// A link inside Pill alone: `pill://…`, or a path on the app's own origin.
/// Every other scheme (`javascript:`, `http:`, `file:`, `data:` …) and a
/// path that names another host (`//host`, `/\host`) is refused, and so is
/// any character but printable ASCII (no spaces, controls, joiners or
/// direction marks). A notification never pairs a device or shares anything:
/// `pill://pair` and `pill://share` (in any case, alone or followed by `/`,
/// `?` or `#`) are refused, as are the paths `/pair` and `/share`, an
/// escaped route name, and `.` or `..` path segments.
pub fn check_link(link: &str) -> Result<Option<String>, String> {
    let link = link.trim();
    if link.is_empty() {
        return Ok(None);
    }
    if link.len() > LINK_MAX {
        return Err(format!("deep_link: at most {LINK_MAX} bytes"));
    }
    if !link.chars().all(|c| c.is_ascii_graphic()) {
        return Err("deep_link: printable ASCII only, no spaces".into());
    }
    let inside = if let Some(rest) = link.strip_prefix("pill://") {
        !rest.is_empty()
    } else if let Some(rest) = link.strip_prefix('/') {
        !rest.starts_with('/') && !rest.starts_with('\\')
    } else {
        false
    };
    if !inside || link.contains('\\') {
        return Err("deep_link: must start with pill:// or /".into());
    }
    let rest = link.strip_prefix("pill://").unwrap_or(link);
    // `.` and `..` would let a path reach a route it does not name.
    let path = rest.split(['?', '#']).next().unwrap_or("");
    if path.split('/').any(|segment| segment == "." || segment == "..") {
        return Err("deep_link: no . or .. in the path".into());
    }
    let route = rest.trim_start_matches('/').split(['/', '?', '#']).next().unwrap_or("");
    if route.contains('%') || ["pair", "share"].iter().any(|r| route.eq_ignore_ascii_case(r)) {
        return Err("deep_link: a notification may not open pairing or sharing".into());
    }
    Ok(Some(link.to_string()))
}

/// The In-app channel a reply names: 1 to 64 UTF-16 units, no control
/// character (C0, DEL, C1) and not only spaces, kept exactly (a name cleaned
/// up would name another channel). The rule `quickReply.ts` keeps.
pub fn check_reply_channel(channel: &str) -> Option<String> {
    let units = channel.encode_utf16().count();
    if units == 0 || units > REPLY_CHANNEL_MAX || channel.chars().all(|c| c == ' ') {
        return None;
    }
    if channel.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(channel.to_string())
}

/// A label or placeholder: non-empty and at most `max` UTF-16 units, else
/// the default; shown as one clean line.
fn reply_words(text: Option<&str>, max: usize, fallback: &str) -> String {
    match text {
        Some(t) if !t.is_empty() && t.encode_utf16().count() <= max => {
            let line = clean_line(t, max);
            if line.is_empty() {
                fallback.to_string()
            } else {
                line
            }
        }
        _ => fallback.to_string(),
    }
}

/// A reply field, or none when the channel it names is not one a reply may
/// name (the notification shows without the field).
pub fn check_reply(req: &ReplyRequest) -> Option<Reply> {
    Some(Reply {
        channel: check_reply_channel(&req.channel)?,
        hub_id: check_id("hub_id", req.hub_id.as_deref()?).ok()?,
        label: reply_words(req.reply_label.as_deref(), REPLY_LABEL_MAX, "Reply"),
        placeholder: reply_words(req.placeholder.as_deref(), REPLY_PLACEHOLDER_MAX, "Message"),
    })
}

pub fn check(req: DesktopNotifyRequest) -> Result<Notice, String> {
    let id = check_id("id", &req.id)?;
    let key = match req.collapse_id.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(collapse) => check_id("collapse_id", collapse)?,
        None => id.clone(),
    };
    let title = clean_line(&req.title, TITLE_MAX);
    let title = if title.is_empty() { "Pill".to_string() } else { title };
    let tone = req.sound.as_ref().map(Sound::tone).transpose()?.unwrap_or(Tone::Default);
    Ok(Notice {
        id,
        title,
        body: clean_body(req.body.as_deref().unwrap_or(""), BODY_MAX),
        deep_link: check_link(req.deep_link.as_deref().unwrap_or(""))?,
        key,
        sound: tone.plays(),
        badge: req.badge,
        reply: req.quick_reply.as_ref().and_then(check_reply),
    })
}

/// What the notification a reply was typed on carried (macOS's `userInfo`).
#[derive(Debug, Clone, Copy, Default)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct ReplyInfo<'a> {
    pub id: Option<&'a str>,
    pub channel: Option<&'a str>,
    pub hub_id: Option<&'a str>,
    pub deep_link: Option<&'a str>,
}

/// The reply held from what the notification carried and what was typed,
/// under `client_msg_id` and `at`: nothing without a good id, a channel a
/// reply may name and the hub it was for, nor for words that are only white
/// space. Words longer than `REPLY_TEXT_MAX` are `Err` with the tap that
/// opens the chat, to write it there.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn reply_from_user_info(info: ReplyInfo<'_>, text: &str, client_msg_id: String, at: u64) -> Option<Result<Replied, Tap>> {
    let id = check_id("id", info.id?).ok()?;
    let channel = check_reply_channel(info.channel?)?;
    let hub_id = check_id("hub_id", info.hub_id?).ok()?;
    if blank(text) {
        return None;
    }
    if text.encode_utf16().count() > REPLY_TEXT_MAX {
        return Some(Err(Tap { id, deep_link: info.deep_link.and_then(|link| check_link(link).ok().flatten()) }));
    }
    Some(Ok(Replied { client_msg_id, id, channel, hub_id, text: text.to_string(), at }))
}

/// Only white space, as the page reads it too (`String.prototype.trim`):
/// U+FEFF counts, which Rust's `trim` keeps, so a reply the page would
/// refuse is never held for it. `char::is_whitespace` counts U+0085 (NEXT
/// LINE) as well, which `trim` keeps: a safe superset, since a reply of only
/// such characters is never held, and so never sent for the page to refuse.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn blank(text: &str) -> bool {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}').is_empty()
}

/// A reply typed on a notification, as macOS hands it: held, or opened in
/// the chat to write there when it cannot be (too long, the shell full, no
/// id to keep it under). Typed on a notification for a hub paired before,
/// Pill opens without that hub's link, whichever way it is refused.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn typed<R: Runtime>(app: &AppHandle<R>, info: ReplyInfo<'_>, text: &str) {
    let fallback = || tap_from_user_info(info.id, info.deep_link);
    let open = |tap: Tap| {
        let tap = match app.try_state::<Notifier>() {
            Some(notifier) => tap_for_hub(&lock(&notifier.replies), info.hub_id, tap),
            None => tap,
        };
        tapped(app, tap);
    };
    let Some(client_msg_id) = new_client_msg_id() else {
        if let Some(tap) = fallback() {
            open(tap);
        }
        return;
    };
    match reply_from_user_info(info, text, client_msg_id, now_ms()) {
        Some(Ok(reply)) => {
            let tap = fallback();
            replied(app, reply, tap);
        }
        Some(Err(tap)) => open(tap),
        None => {}
    }
}

/// The tap that opens Pill for a reply typed on `hub_id`'s notification:
/// for a hub other than the one replies are for now (paired before), its
/// link left off, since the chat it names is that older hub's.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn tap_for_hub(buffer: &ReplyBuffer, hub_id: Option<&str>, tap: Tap) -> Tap {
    if hub_id.is_some_and(|hub| buffer.for_other_hub(hub)) {
        Tap { deep_link: None, ..tap }
    } else {
        tap
    }
}

/// The tap a click on a notification tells the page of, from what the
/// notification carried (macOS's `userInfo`), checked again as when it was
/// shown: no tap without a good id, and a link that no longer passes is left
/// off.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn tap_from_user_info(id: Option<&str>, deep_link: Option<&str>) -> Option<Tap> {
    let id = check_id("id", id?).ok()?;
    let deep_link = deep_link.and_then(|link| check_link(link).ok().flatten());
    Some(Tap { id, deep_link })
}

/// The body as a freedesktop server is sent it: escaped when the server
/// reads markup (`body-markup`), or when it was not said whether it does.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn xdg_body(body: &str, markup: Option<bool>) -> String {
    match markup {
        Some(false) => body.to_string(),
        Some(true) | None => escape_markup(body),
    }
}

/// Freedesktop servers may read the body as markup: it is shown as text.
/// With `<` escaped no tag can open; quotes stay as they are, since GNOME
/// Shell shows any entity beyond `&amp; &quot; &apos; &lt; &gt;` literally.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn escape_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

/// The IPC the window on the hub's page gets, and nothing else: the commands
/// above and listening to events, for exactly `http://127.0.0.1:<port>` in the
/// `main` window. Local app pages (the failure page) are not covered.
pub fn capability(port: u16) -> String {
    let mut permissions: Vec<String> = COMMANDS.iter().map(|c| format!("allow-{}", c.replace('_', "-"))).collect();
    permissions.push("core:event:allow-listen".into());
    permissions.push("core:event:allow-unlisten".into());
    serde_json::json!({
        "identifier": format!("hub-notifications-{port}"),
        "description": "The hub's own page may show native notifications, set the badge and hear window focus and notification clicks.",
        "local": false,
        "remote": { "urls": [crate::script::origin(port)] },
        "windows": [MAIN],
        "permissions": permissions,
    })
    .to_string()
}

/// Gives the page the `main` window is about to show its IPC, once per port,
/// and checks every call and every event against this port from now on: the
/// hub's while it runs here, else the app's own (`workspace::Page`). Tauri has
/// no way to take a capability back, so one given for a page that is over
/// (`forget_all`) or on a port since left is made to grant nothing here: no
/// command answers a page there (`checked_caller`) and no event is told to one
/// (`tell_page`).
pub fn allow_ipc<R: Runtime>(app: &AppHandle<R>, port: u16) -> Result<(), String> {
    let notifier = app.state::<Notifier>();
    let mut allowed = notifier.allowed.lock().unwrap_or_else(|e| e.into_inner());
    // First, whatever comes of the grant: the port before is over.
    notifier.live_port.store(port, Ordering::SeqCst);
    if allowed.contains(&port) {
        return Ok(());
    }
    app.add_capability(capability(port)).map_err(|e| format!("the notification capability: {e}"))?;
    allowed.push(port);
    Ok(())
}

/// Whether a page is the app's in the `main` window, on the port of the page shown now (0: none is).
fn is_live_page(label: &str, url: &tauri::Url, live_port: u16) -> bool {
    live_port != 0 && crate::host_proof::is_allowed_caller(label, url, live_port)
}

/// Tells the page an event, when the `main` window shows the page that is live now; any other page there hears nothing.
fn tell_page<R: Runtime, P: Serialize + Clone>(app: &AppHandle<R>, event: &str, payload: P) {
    let Some(window) = app.get_webview_window(MAIN) else { return };
    let live_port = app.state::<Notifier>().live_port.load(Ordering::SeqCst);
    if window.url().is_ok_and(|url| is_live_page(MAIN, &url, live_port)) {
        let _ = app.emit_to(MAIN, event, payload);
    }
}

/// What the shell keeps about notifications and presence. Presence is
/// changed, and told to the page, on the main thread alone.
pub struct Notifier {
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
    os: os::State,
    presence: Mutex<PresenceState>,
    /// The ports whose page was given the IPC, and the one of the page shown now (0 while there is none: before the
    /// first, and from one's end to the next, `forget_all` to `allow_ipc`).
    allowed: Mutex<Vec<u16>>,
    live_port: AtomicU16,
    /// Replies typed on notifications, until the page hands them over.
    replies: Mutex<ReplyBuffer>,
}

impl Notifier {
    // `os::State` holds nothing on platforms without notifications.
    #[allow(clippy::default_constructed_unit_structs)]
    pub fn new() -> Notifier {
        Notifier { os: os::State::default(), presence: Mutex::new(PresenceState::default()), allowed: Mutex::new(Vec::new()), live_port: AtomicU16::new(0), replies: Mutex::new(ReplyBuffer::default()) }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// On the main thread, as the app is set up.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    app.manage(Notifier::new());
    os::init(app);
}

/// Tells the page when the window gains or loses focus.
pub fn watch_focus<R: Runtime>(window: &WebviewWindow<R>) {
    let app = window.app_handle().clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(focused) = event {
            // Focused here is focused; losing it may be to a pop-out (`windows`), which keeps the person at Pill.
            let any = *focused || crate::windows::any_window_focused(&app).unwrap_or(false);
            lock(&app.state::<Notifier>().presence).set_window_focused(any);
            tell_presence(&app);
        }
    });
}

/// A pop-out gained or lost the focus, or closed (`windows::watch`): the
/// person is at Pill while any of its windows has it.
pub fn window_focus_changed<R: Runtime>(app: &AppHandle<R>) {
    let Some(notifier) = app.try_state::<Notifier>() else { return };
    if let Some(focused) = crate::windows::any_window_focused(app) {
        lock(&notifier.presence).set_window_focused(focused);
    }
    tell_presence(app);
}

/// Tells the page whether the person is at Pill, when that changed since it
/// was last told.
fn tell_presence<R: Runtime>(app: &AppHandle<R>) {
    let change = lock(&app.state::<Notifier>().presence).take_change();
    if let Some(focused) = change {
        tell_page(app, FOCUS_EVENT, FocusChange { focused });
    }
}

/// One thing that can take the person away came on or went off. On the way
/// back the window's focus is read again (on the main thread) before the
/// page is told anything: it may have changed while the screen was locked.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
fn presence_change<R: Runtime>(app: &AppHandle<R>, source: Source, on: bool) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let notifier = handle.state::<Notifier>();
        let back = lock(&notifier.presence).set(source, on);
        if back {
            if let Some(focused) = crate::windows::any_window_focused(&handle) {
                lock(&notifier.presence).set_window_focused(focused);
            }
        }
        tell_presence(&handle);
    });
}

/// The window to the front, and the page told which notification it was.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
fn tapped<R: Runtime>(app: &AppHandle<R>, tap: Tap) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        #[cfg(target_os = "macos")]
        let _ = handle.show();
        let Some(window) = handle.get_webview_window(MAIN) else {
            // `main` was closed while a pop-out stayed open: it opens again on the tap's link, never dropped.
            crate::windows::reopen_main_for(&handle, tap.deep_link);
            return;
        };
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        tell_page(&handle, TAP_EVENT, tap);
    });
}

/// A reply typed on a notification: held in the shell until the page has
/// handed it to the hub, and the page woken to read it (`REPLY_EVENT`) if
/// one is there; the window stays where it is (the reply goes from there, as
/// a phone's does from its lock screen). With no room left (or held
/// already), the chat it was typed in opens to write it there (`fallback`);
/// typed on a notification for a hub paired before (one left in the
/// Notification Center), Pill opens without that older hub's link (`hold`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn replied<R: Runtime>(app: &AppHandle<R>, reply: Replied, fallback: Option<Tap>) {
    let held = match app.try_state::<Notifier>() {
        Some(notifier) => hold(&mut lock(&notifier.replies), reply.clone(), now_ms(), fallback),
        None => Err(fallback),
    };
    if let Err(tap) = held {
        if let Some(tap) = tap {
            tapped(app, tap);
        }
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        tell_page(&handle, REPLY_EVENT, reply);
    });
}

/// Holds `reply` in `buffer`; refused, `Err` with the tap that opens Pill
/// instead (`fallback`). For a hub paired before, the tap opens Pill alone,
/// its link left off: the chat it names is the older hub's, not this one's.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn hold(buffer: &mut ReplyBuffer, reply: Replied, now: u64, fallback: Option<Tap>) -> Result<(), Option<Tap>> {
    let hub_id = reply.hub_id.clone();
    if buffer.keep(reply, now) {
        return Ok(());
    }
    Err(fallback.map(|tap| tap_for_hub(buffer, Some(&hub_id), tap)))
}

fn set_badge<R: Runtime>(app: &AppHandle<R>, count: u32) {
    if let Some(window) = app.get_webview_window(MAIN) {
        // Unsupported on some platforms (Windows, Linux without a launcher
        // that shows counts): nothing to do there.
        let _ = window.set_badge_count((count > 0).then_some(i64::from(count)));
    }
}

/// Everything told of the Pill the window showed until now, taken back: its
/// badge, its notifications, and the replies typed on them (`workspace`).
/// That page is answered and told nothing more from here on, so it puts none
/// of it back while its window goes: the next one may be on the same port,
/// and has its IPC as it is shown (`allow_ipc`). Not on the main thread.
pub fn forget_all<R: Runtime>(app: &AppHandle<R>) {
    if let Some(notifier) = app.try_state::<Notifier>() {
        // First, as in `allow_ipc`.
        notifier.live_port.store(0, Ordering::SeqCst);
        lock(&notifier.replies).forget();
    }
    set_badge(app, 0);
    let app = app.clone();
    tauri::async_runtime::spawn(async move { os::dismiss_all(&app).await });
}

/// Refuses every caller but the `main` window on the page that is live now.
fn checked_caller<R: Runtime>(app: &AppHandle<R>, webview: &tauri::Webview<R>) -> Result<(), String> {
    let live_port = app.state::<Notifier>().live_port.load(Ordering::SeqCst);
    let url = webview.url().map_err(|_| "no page".to_owned())?;
    if is_live_page(webview.label(), &url, live_port) {
        Ok(())
    } else {
        Err("not allowed".into())
    }
}

#[tauri::command]
pub async fn pill_notify_permission<R: Runtime>(app: AppHandle<R>, webview: tauri::Webview<R>) -> Result<Permission, String> {
    checked_caller(&app, &webview)?;
    Ok(os::probe(&app).await)
}

#[tauri::command]
pub async fn pill_notify_request_permission<R: Runtime>(app: AppHandle<R>, webview: tauri::Webview<R>) -> Result<Permission, String> {
    checked_caller(&app, &webview)?;
    Ok(os::request_permission(&app).await)
}

#[tauri::command]
pub async fn pill_notify_show<R: Runtime>(app: AppHandle<R>, webview: tauri::Webview<R>, payload: DesktopNotifyRequest) -> Result<(), String> {
    checked_caller(&app, &webview)?;
    let notice = check(payload)?;
    if let Some(count) = notice.badge {
        set_badge(&app, count);
    }
    // Paired with another hub since: replies held for the one before never go.
    if let Some(reply) = &notice.reply {
        lock(&app.state::<Notifier>().replies).keep_only_hub(&reply.hub_id);
    }
    os::show(&app, notice).await
}

/// The replies typed on notifications for the hub the page is paired with,
/// oldest first: read, not taken (each stays until
/// `pill_notify_quick_replies_done` names it). Any held for another hub is
/// let go of.
#[tauri::command]
pub async fn pill_notify_quick_replies<R: Runtime>(app: AppHandle<R>, webview: tauri::Webview<R>, hub_id: String) -> Result<Vec<Replied>, String> {
    checked_caller(&app, &webview)?;
    let hub_id = check_id("hub_id", &hub_id)?;
    Ok(lock(&app.state::<Notifier>().replies).read(&hub_id, now_ms()))
}

/// The hub has these replies, or refused them for good: let go of.
#[tauri::command]
pub async fn pill_notify_quick_replies_done<R: Runtime>(app: AppHandle<R>, webview: tauri::Webview<R>, ids: Vec<String>) -> Result<(), String> {
    checked_caller(&app, &webview)?;
    let ids: Vec<String> = ids.into_iter().take(REPLIES_MOST).collect();
    lock(&app.state::<Notifier>().replies).done(&ids);
    Ok(())
}

#[tauri::command]
pub async fn pill_notify_dismiss<R: Runtime>(app: AppHandle<R>, webview: tauri::Webview<R>, collapse_id: String) -> Result<(), String> {
    checked_caller(&app, &webview)?;
    let key = check_id("collapse_id", &collapse_id)?;
    os::dismiss(&app, &key).await;
    Ok(())
}

#[tauri::command]
pub async fn pill_notify_set_badge<R: Runtime>(app: AppHandle<R>, webview: tauri::Webview<R>, count: u32) -> Result<(), String> {
    checked_caller(&app, &webview)?;
    set_badge(&app, count);
    Ok(())
}

/// What the page would be told now: the window's focus read afresh on the
/// main thread (and told, if an event was missed), with the screen's lock
/// and sleep. Read there, with every other change to presence, so a focus
/// event cannot come between this read and what it tells.
#[tauri::command]
pub async fn pill_window_is_focused<R: Runtime>(app: AppHandle<R>, webview: tauri::Webview<R>) -> Result<bool, String> {
    checked_caller(&app, &webview)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        // Any of Pill's windows: a pop-out with the focus keeps the person at Pill.
        let window_focused = crate::windows::any_window_focused(&handle);
        let focused = {
            let notifier = handle.state::<Notifier>();
            let mut presence = lock(&notifier.presence);
            if let Some(window_focused) = window_focused {
                presence.set_window_focused(window_focused);
            }
            presence.effective_focused()
        };
        tell_presence(&handle);
        let _ = tx.send(focused);
    });
    if queued.is_ok() {
        if let Ok(Ok(focused)) = tokio::time::timeout(FOCUS_READ, rx).await {
            return Ok(focused);
        }
    }
    // The main thread did not answer in time: what was last known, unchanged.
    let notifier = app.state::<Notifier>();
    let focused = lock(&notifier.presence).effective_focused();
    Ok(focused)
}

/// How long `pill_window_is_focused` waits on the main thread.
const FOCUS_READ: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod os {
    use super::*;

    #[derive(Default)]
    pub struct State;

    pub fn init<R: Runtime>(_app: &AppHandle<R>) {}

    pub async fn probe<R: Runtime>(_app: &AppHandle<R>) -> Permission {
        permission_for(Backend::None)
    }

    pub async fn request_permission<R: Runtime>(app: &AppHandle<R>) -> Permission {
        after_request(probe(app).await)
    }

    pub async fn show<R: Runtime>(_app: &AppHandle<R>, _notice: Notice) -> Result<(), String> {
        Err("notifications are not supported here".into())
    }

    pub async fn dismiss<R: Runtime>(_app: &AppHandle<R>, _key: &str) {}

    pub async fn dismiss_all<R: Runtime>(_app: &AppHandle<R>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(json: serde_json::Value) -> Result<DesktopNotifyRequest, serde_json::Error> {
        serde_json::from_value(json)
    }

    fn notice(title: &str, body: &str, link: Option<&str>) -> Result<Notice, String> {
        check(DesktopNotifyRequest {
            id: "n1".into(),
            title: title.into(),
            body: Some(body.into()),
            deep_link: link.map(Into::into),
            collapse_id: None,
            sound: None,
            badge: None,
            quick_reply: None,
        })
    }

    #[test]
    fn a_request_reads_snake_and_camel_case_and_nothing_else() {
        let r = req(serde_json::json!({ "id": "a", "title": "T", "deep_link": "/x", "collapse_id": "c", "sound": false, "badge": 3 })).unwrap();
        assert_eq!((r.deep_link.as_deref(), r.collapse_id.as_deref(), r.sound, r.badge), (Some("/x"), Some("c"), Some(Sound::On(false)), Some(3)));
        let r = req(serde_json::json!({ "id": "a", "title": "T", "deepLink": "pill://ask/1", "collapseId": "c" })).unwrap();
        assert_eq!((r.deep_link.as_deref(), r.collapse_id.as_deref(), r.body.as_deref()), (Some("pill://ask/1"), Some("c"), None));
        assert!(req(serde_json::json!({ "id": "a", "title": "T", "script": "x" })).is_err());
        assert!(req(serde_json::json!({ "id": "a" })).is_err());
        assert!(req(serde_json::json!({ "id": "a", "title": "T", "badge": -1 })).is_err());
    }

    #[test]
    fn sound_and_body_read_as_pill_push_v1_has_them() {
        let plays = |sound: serde_json::Value| check(req(serde_json::json!({ "id": "a", "title": "T", "sound": sound })).unwrap()).map(|n| n.sound);
        assert_eq!(plays(serde_json::json!(true)), Ok(true));
        assert_eq!(plays(serde_json::json!(false)), Ok(false));
        assert_eq!(plays(serde_json::json!("default")), Ok(true));
        assert_eq!(plays(serde_json::json!("none")), Ok(false));
        assert_eq!(plays(serde_json::Value::Null), Ok(true));
        assert!(plays(serde_json::json!("Blow")).is_err());
        assert!(req(serde_json::json!({ "id": "a", "title": "T", "sound": 1 })).is_err());
        assert!(check(req(serde_json::json!({ "id": "a", "title": "T" })).unwrap()).unwrap().sound);
        let n = check(req(serde_json::json!({ "id": "a", "title": "T", "body": null })).unwrap()).unwrap();
        assert_eq!(n.body, "");
        let n = check(req(serde_json::json!({ "id": "a", "title": "T", "body": "hi" })).unwrap()).unwrap();
        assert_eq!(n.body, "hi");
        assert!(req(serde_json::json!({ "id": "a", "title": null })).is_err());
    }

    /// `pill.push.v1`'s three sounds: `subtle` plays the system's own (no
    /// softer one on macOS or freedesktop).
    #[test]
    fn the_subtle_sound_plays_the_systems_own() {
        let plays = |sound: serde_json::Value| check(req(serde_json::json!({ "id": "a", "title": "T", "sound": sound })).unwrap()).map(|n| n.sound);
        assert_eq!(plays(serde_json::json!("default")), Ok(true));
        assert_eq!(plays(serde_json::json!("subtle")), Ok(true));
        assert_eq!(plays(serde_json::json!("none")), Ok(false));
        assert!(plays(serde_json::json!("Subtle")).is_err());
        let tone = |sound: serde_json::Value| serde_json::from_value::<Sound>(sound).unwrap().tone();
        assert_eq!(tone(serde_json::json!("default")), Ok(Tone::Default));
        assert_eq!(tone(serde_json::json!("subtle")), Ok(Tone::Subtle));
        assert_eq!(tone(serde_json::json!("none")), Ok(Tone::Silent));
        assert_eq!(tone(serde_json::json!(true)), Ok(Tone::Default));
        assert_eq!(tone(serde_json::json!(false)), Ok(Tone::Silent));
        assert_eq!(Sound::Named("subtle".into()).tone(), Ok(Tone::Subtle));
        assert!(Tone::Subtle.plays() && Tone::Default.plays() && !Tone::Silent.plays());
    }

    #[test]
    fn a_reply_field_names_its_channel_exactly_with_clean_words_or_the_defaults() {
        let reply = |q: serde_json::Value| check(req(serde_json::json!({ "id": "ntf_1", "title": "Robin", "quick_reply": q })).unwrap()).unwrap().reply;
        let field = |channel: &str, label: &str, placeholder: &str| Some(Reply { channel: channel.into(), hub_id: "hub_a".into(), label: label.into(), placeholder: placeholder.into() });
        assert_eq!(reply(serde_json::json!({ "channel": "In-app", "hub_id": "hub_a", "reply_label": "Reply", "placeholder": "Message Robin" })), field("In-app", "Reply", "Message Robin"));
        // The labels fall back; a placeholder of control characters alone is no placeholder.
        assert_eq!(reply(serde_json::json!({ "channel": "In-app", "hub_id": "hub_a" })), field("In-app", "Reply", "Message"));
        assert_eq!(reply(serde_json::json!({ "channel": "In-app", "hub_id": "hub_a", "reply_label": "R".repeat(65), "placeholder": "\u{202E}" })).map(|r| (r.label, r.placeholder)), Some(("Reply".into(), "Message".into())));
        assert_eq!(reply(serde_json::json!({ "channel": "c".repeat(64), "hub_id": "hub_a", "placeholder": "P".repeat(128) })).map(|r| r.placeholder.len()), Some(128));
        // A channel cut short, cleaned up or blank would name another: no field at all.
        for bad in ["", " ", "   ", "In-app\n", "a\u{0085}b", &"c".repeat(65), &"🚀".repeat(33)] {
            assert_eq!(reply(serde_json::json!({ "channel": bad, "hub_id": "hub_a" })), None, "{bad:?}");
        }
        assert_eq!(reply(serde_json::json!({ "channel": "🚀".repeat(32), "hub_id": "hub_a" })).map(|r| r.channel), Some("🚀".repeat(32)));
        // No hub, or one that is not an id: a reply could go to whichever hub is paired later, so no field.
        for bad in [serde_json::json!(null), serde_json::json!(""), serde_json::json!("a b"), serde_json::json!("h".repeat(ID_MAX + 1))] {
            assert_eq!(reply(serde_json::json!({ "channel": "In-app", "hub_id": bad })), None, "{bad:?}");
        }
        assert_eq!(reply(serde_json::json!({ "channel": "In-app" })), None);
        assert_eq!(reply(serde_json::json!({ "channel": "In-app", "hubId": "hub_b" })).map(|r| r.hub_id), Some("hub_b".into()));
        // Strict: a field this shell does not know is refused, as the request's own are.
        assert!(req(serde_json::json!({ "id": "a", "title": "T", "quick_reply": { "channel": "In-app", "send_as": "x" } })).is_err());
        let r = req(serde_json::json!({ "id": "a", "title": "T", "quickReply": { "channel": "In-app" } })).unwrap();
        assert!(r.quick_reply.is_some());
        // None asked: none shown.
        assert_eq!(check(req(serde_json::json!({ "id": "a", "title": "T" })).unwrap()).unwrap().reply, None);
    }

    fn info<'a>(id: Option<&'a str>, channel: Option<&'a str>, hub_id: Option<&'a str>) -> ReplyInfo<'a> {
        ReplyInfo { id, channel, hub_id, deep_link: Some("pill://thread/thr_1") }
    }

    /// When the buffer tests read and keep: a moment after `held`'s replies were typed.
    const NOW: u64 = 10;

    fn held(client_msg_id: &str, hub_id: &str) -> Replied {
        Replied { client_msg_id: client_msg_id.into(), id: "ntf_1".into(), channel: "In-app".into(), hub_id: hub_id.into(), text: "hi".into(), at: 7 }
    }

    #[test]
    fn a_reply_typed_is_held_only_from_what_the_notification_carried() {
        let told = |i: ReplyInfo<'_>, text: &str| reply_from_user_info(i, text, "qr0".into(), 42);
        let ok = Some(Ok(Replied { client_msg_id: "qr0".into(), id: "ntf_1".into(), channel: "In-app".into(), hub_id: "hub_a".into(), text: "On my way".into(), at: 42 }));
        assert_eq!(told(info(Some("ntf_1"), Some("In-app"), Some("hub_a")), "On my way"), ok);
        // The words are the person's own, as typed: lines and spaces kept.
        assert_eq!(told(info(Some("ntf_1"), Some("In-app"), Some("hub_a")), " a\nb ").unwrap().unwrap().text, " a\nb ");
        assert_eq!(told(info(None, Some("In-app"), Some("hub_a")), "x"), None);
        assert_eq!(told(info(Some("bad id"), Some("In-app"), Some("hub_a")), "x"), None);
        assert_eq!(told(info(Some("ntf_1"), None, Some("hub_a")), "x"), None);
        assert_eq!(told(info(Some("ntf_1"), Some(" "), Some("hub_a")), "x"), None);
        assert_eq!(told(info(Some("ntf_1"), Some("In-app"), None), "x"), None);
        assert_eq!(told(info(Some("ntf_1"), Some("In-app"), Some("a b")), "x"), None);
        assert_eq!(told(info(Some("ntf_1"), Some("In-app"), Some("hub_a")), " \n\t"), None);
        // Blank as the page reads it: U+FEFF counts (Rust's `trim` keeps it; `String.prototype.trim` does not).
        assert_eq!(told(info(Some("ntf_1"), Some("In-app"), Some("hub_a")), "\u{feff}"), None);
        assert_eq!(told(info(Some("ntf_1"), Some("In-app"), Some("hub_a")), " \u{feff}\u{3000}\n"), None);
        assert!(told(info(Some("ntf_1"), Some("In-app"), Some("hub_a")), "\u{feff}ok").is_some());
        // Too long to hold: the chat opens, to write it there.
        assert_eq!(told(info(Some("ntf_1"), Some("In-app"), Some("hub_a")), &"x".repeat(REPLY_TEXT_MAX)).map(|r| r.is_ok()), Some(true));
        assert_eq!(told(info(Some("ntf_1"), Some("In-app"), Some("hub_a")), &"x".repeat(REPLY_TEXT_MAX + 1)), Some(Err(Tap { id: "ntf_1".into(), deep_link: Some("pill://thread/thr_1".into()) })));
        assert_eq!(
            serde_json::to_value(held("qr1", "hub_a")).unwrap(),
            serde_json::json!({ "client_msg_id": "qr1", "id": "ntf_1", "channel": "In-app", "hub_id": "hub_a", "text": "hi", "at": 7 })
        );
    }

    #[test]
    fn a_reply_id_is_qr_and_32_hex_and_new_each_time() {
        let a = new_client_msg_id().unwrap();
        let b = new_client_msg_id().unwrap();
        assert_ne!(a, b);
        for id in [&a, &b] {
            assert_eq!(id.len(), 34);
            assert!(id.starts_with("qr") && id[2..].chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{id}");
        }
    }

    #[test]
    fn replies_are_held_before_any_page_listens_and_read_without_being_taken() {
        let mut buffer = ReplyBuffer::default();
        // Typed while no page is there (Pill launched by the reply, a reload, pairing): held.
        assert!(buffer.keep(held("qr1", "hub_a"), NOW));
        assert!(buffer.keep(held("qr2", "hub_a"), NOW));
        // The same reply twice is held once.
        assert!(!buffer.keep(held("qr1", "hub_a"), NOW));
        // Read, not taken: a page that reloads before the hub answered reads them again.
        let ids = |v: Vec<Replied>| v.into_iter().map(|r| r.client_msg_id).collect::<Vec<_>>();
        assert_eq!(ids(buffer.read("hub_a", NOW)), ["qr1", "qr2"]);
        assert_eq!(ids(buffer.read("hub_a", NOW)), ["qr1", "qr2"]);
        // Let go of only those named.
        buffer.done(&["qr1".into(), "qr9".into()]);
        assert_eq!(ids(buffer.read("hub_a", NOW)), ["qr2"]);
        buffer.done(&[]);
        assert_eq!(buffer.len(), 1);
    }

    #[test]
    fn the_shell_holds_at_most_fifty_replies_and_refuses_the_newest() {
        let mut buffer = ReplyBuffer::default();
        for n in 0..REPLIES_MOST {
            assert!(buffer.keep(held(&format!("qr{n}"), "hub_a"), NOW), "{n}");
        }
        assert!(!buffer.keep(held("qr_new", "hub_a"), NOW));
        let read = buffer.read("hub_a", NOW);
        assert_eq!(read.len(), REPLIES_MOST);
        assert_eq!(read.first().map(|r| r.client_msg_id.as_str()), Some("qr0"));
        assert!(read.iter().all(|r| r.client_msg_id != "qr_new"));
        // Room again once the hub has one.
        buffer.done(&["qr0".into()]);
        assert!(buffer.keep(held("qr_new", "hub_a"), NOW));
    }

    #[test]
    fn a_reply_for_another_hub_is_never_read_and_is_let_go_of() {
        let mut buffer = ReplyBuffer::default();
        assert!(buffer.keep(held("qr1", "hub_a"), NOW));
        assert!(buffer.keep(held("qr2", "hub_b"), NOW));
        assert!(buffer.keep(held("qr3", "hub_a"), NOW));
        // Paired with hub B now: hub A's replies are not sent to it, and go.
        let read = buffer.read("hub_b", NOW);
        assert_eq!(read.iter().map(|r| r.client_msg_id.as_str()).collect::<Vec<_>>(), ["qr2"]);
        assert_eq!(buffer.len(), 1);
        assert!(buffer.read("hub_a", NOW).is_empty());
        assert_eq!(buffer.len(), 0);
        // A notification shown for another hub lets go of the ones before it too.
        assert!(buffer.keep(held("qr4", "hub_a"), NOW));
        buffer.keep_only_hub("hub_c");
        assert_eq!(buffer.len(), 0);
        assert!(buffer.keep(held("qr5", "hub_c"), NOW));
        assert_eq!(buffer.read("hub_c", NOW).len(), 1);
    }

    #[test]
    fn a_reply_typed_on_an_older_hubs_notification_is_refused_as_it_is_typed() {
        let mut buffer = ReplyBuffer::default();
        // No hub named yet (Pill launched by the reply): held, and sorted out at the first read.
        assert!(buffer.keep(held("qr1", "hub_a"), NOW));
        assert!(buffer.keep(held("qr2", "hub_b"), NOW));
        // The page shows a notification for hub B (or reads for it): hub B is the one replies are for now.
        buffer.keep_only_hub("hub_b");
        assert_eq!(buffer.len(), 1);
        // A reply on hub A's notification, still in the Notification Center: refused, so the chat opens
        // (`replied` takes the fallback tap) rather than holding one that is never sent.
        assert!(!buffer.keep(held("qr3", "hub_a"), NOW));
        assert!(buffer.keep(held("qr4", "hub_b"), NOW));
        assert_eq!(buffer.read("hub_b", NOW).iter().map(|r| r.client_msg_id.as_str()).collect::<Vec<_>>(), ["qr2", "qr4"]);
        // A read names the hub too: paired anew with hub A, hub B's notifications are the stale ones.
        assert!(buffer.read("hub_a", NOW).is_empty());
        assert!(!buffer.keep(held("qr5", "hub_b"), NOW));
        assert!(buffer.keep(held("qr6", "hub_a"), NOW));
    }

    #[test]
    fn a_reply_refused_for_an_older_hub_opens_pill_without_the_older_hubs_link() {
        let tap = || Some(Tap { id: "ntf_1".into(), deep_link: Some("pill://thread/thr_1".into()) });
        let mut buffer = ReplyBuffer::default();
        buffer.keep_only_hub("hub_b");
        // Held: no tap.
        assert_eq!(hold(&mut buffer, held("qr1", "hub_b"), NOW, tap()), Ok(()));
        // For hub A, paired before: Pill opens, its link left off (that chat is hub A's).
        assert!(buffer.for_other_hub("hub_a") && !buffer.for_other_hub("hub_b"));
        assert_eq!(hold(&mut buffer, held("qr2", "hub_a"), NOW, tap()), Err(Some(Tap { id: "ntf_1".into(), deep_link: None })));
        assert_eq!(hold(&mut buffer, held("qr3", "hub_a"), NOW, None), Err(None));
        // Refused for another reason (held already, or full): the chat it was typed in opens, link kept.
        assert_eq!(hold(&mut buffer, held("qr1", "hub_b"), NOW, tap()), Err(tap()));
        let mut full = ReplyBuffer::default();
        for n in 0..REPLIES_MOST {
            assert_eq!(hold(&mut full, held(&format!("qr{n}"), "hub_a"), NOW, tap()), Ok(()));
        }
        assert_eq!(hold(&mut full, held("qr_new", "hub_a"), NOW, tap()), Err(tap()));
        // No hub named yet: never an older one.
        assert_eq!(hold(&mut ReplyBuffer::default(), held("qr1", "hub_c"), NOW, tap()), Ok(()));
        assert_eq!(buffer.len(), 1);
    }

    #[test]
    fn a_reply_too_long_or_without_an_id_opens_pill_without_an_older_hubs_link() {
        // `typed`'s two taps that never reach `hold` (too long to hold, no id to keep it under) are guarded alike.
        let tap = Tap { id: "ntf_1".into(), deep_link: Some("pill://thread/thr_1".into()) };
        let mut buffer = ReplyBuffer::default();
        // No hub named yet: the link stays.
        assert_eq!(tap_for_hub(&buffer, Some("hub_a"), tap.clone()), tap);
        buffer.keep_only_hub("hub_b");
        // Hub A's notification, paired anew with hub B: Pill opens alone.
        assert_eq!(tap_for_hub(&buffer, Some("hub_a"), tap.clone()), Tap { deep_link: None, ..tap.clone() });
        // This hub's, or a notification that names none: the chat it was typed in opens.
        assert_eq!(tap_for_hub(&buffer, Some("hub_b"), tap.clone()), tap);
        assert_eq!(tap_for_hub(&buffer, None, tap.clone()), tap);
        // The too-long path end to end: `reply_from_user_info`'s tap, guarded.
        let long = "x".repeat(REPLY_TEXT_MAX + 1);
        let Some(Err(refused)) = reply_from_user_info(info(Some("ntf_1"), Some("In-app"), Some("hub_a")), &long, "qr0".into(), 1) else {
            panic!("too long: a tap");
        };
        assert_eq!(tap_for_hub(&buffer, Some("hub_a"), refused), Tap { id: "ntf_1".into(), deep_link: None });
    }

    #[test]
    fn a_reply_not_handed_over_in_a_week_goes() {
        let typed_at = |client_msg_id: &str, at: u64| Replied { at, ..held(client_msg_id, "hub_a") };
        let start = 1_000_000;
        let mut buffer = ReplyBuffer::default();
        assert!(buffer.keep(typed_at("qr1", start), start));
        assert!(buffer.keep(typed_at("qr2", start + 1), start + 1));
        let ids = |v: Vec<Replied>| v.into_iter().map(|r| r.client_msg_id).collect::<Vec<_>>();
        // A week to the ms: still held.
        assert_eq!(ids(buffer.read("hub_a", start + REPLY_KEPT_MS)), ["qr1", "qr2"]);
        // Past it: the older one goes, at a read.
        assert_eq!(ids(buffer.read("hub_a", start + REPLY_KEPT_MS + 1)), ["qr2"]);
        // And at a keep, so a full shell makes room for a new reply rather than refusing it behind stale ones.
        let mut full = ReplyBuffer::default();
        for n in 0..REPLIES_MOST {
            assert!(full.keep(typed_at(&format!("qr{n}"), start), start));
        }
        assert!(!full.keep(typed_at("qr_new", start + 1), start + 1));
        let later = start + REPLY_KEPT_MS + 1;
        assert!(full.keep(typed_at("qr_new", later), later));
        assert_eq!(ids(full.read("hub_a", later)), ["qr_new"]);
        // Dated after now (the clock set back since): kept, never let go of as old.
        let mut back = ReplyBuffer::default();
        assert!(back.keep(typed_at("qr1", start + 5_000), start));
        assert_eq!(back.read("hub_a", start).len(), 1);
    }
    #[test]
    fn a_huge_text_is_read_only_as_far_as_the_clip() {
        let xs = "x".repeat(10_000);
        let (part, cut) = bounded(&xs, BODY_MAX);
        assert_eq!((part.chars().count(), cut), (BODY_MAX * 8, true));
        let (part, cut) = bounded("short", BODY_MAX);
        assert_eq!((part, cut), ("short", false));
        // Mostly invisible or blank: what is left still says it was cut.
        let huge = format!("start{}end", " \u{200B}".repeat(1_000_000));
        let body = clean_body(&huge, BODY_MAX);
        assert_eq!(body, "start…");
        let title = clean_line(&huge, TITLE_MAX);
        assert_eq!(title, "start…");
        let long = "word ".repeat(1_000_000);
        let body = clean_body(&long, BODY_MAX);
        assert_eq!(body.chars().count(), BODY_MAX);
        assert!(body.ends_with('…'));
    }

    #[test]
    fn joiners_and_direction_marks_stay_overrides_go() {
        let technologist = "🧑\u{200D}💻 and 🏳\u{FE0F}\u{200D}🌈";
        assert_eq!(clean_line(technologist, TITLE_MAX), technologist);
        let persian = "می\u{200C}خواهم";
        assert_eq!(clean_line(persian, TITLE_MAX), persian);
        let marks = "a\u{200E}b\u{200F}c";
        assert_eq!(clean_line(marks, TITLE_MAX), marks);
        assert_eq!(clean_body(&format!("{technologist}\n{persian}"), BODY_MAX), format!("{technologist}\n{persian}"));
        for gone in ['\u{200B}', '\u{061C}', '\u{202A}', '\u{202E}', '\u{2060}', '\u{2064}', '\u{2066}', '\u{2069}', '\u{206A}', '\u{206F}', '\u{FEFF}', '\u{E0001}', '\u{E007F}'] {
            assert_eq!(clean_line(&format!("a{gone}b"), TITLE_MAX), "ab", "U+{:04X}", gone as u32);
        }
    }

    #[test]
    fn titles_and_bodies_are_clipped_by_characters_not_bytes() {
        let title = "🙂".repeat(300);
        let n = notice(&title, &"ب".repeat(1000), None).unwrap();
        assert_eq!(n.title.chars().count(), TITLE_MAX);
        assert!(n.title.ends_with('…'));
        assert_eq!(n.body.chars().count(), BODY_MAX);
        assert!(n.body.ends_with('…'));
        let exact = "x".repeat(TITLE_MAX);
        assert_eq!(notice(&exact, "", None).unwrap().title, exact);
        // A combining sequence cut in the middle still leaves valid UTF-8.
        let accents = "e\u{301}".repeat(200);
        let clipped = clip(&accents, 121);
        assert_eq!(clipped.chars().count(), 121);
        assert!(std::str::from_utf8(clipped.as_bytes()).is_ok());
        assert_eq!(clip("", 5), "");
        assert_eq!(clip("abc", 0), "");
    }

    #[test]
    fn control_and_direction_characters_go() {
        let n = notice("  Ask\u{202E}gnp.exe \t\n from\u{0007}  agent  ", "line one\r\n\r\n\r\n\r\nline\u{0000} two\u{200B}\n\n", None).unwrap();
        assert_eq!(n.title, "Askgnp.exe from agent");
        assert_eq!(n.body, "line one\n\nline two");
        assert_eq!(notice(" \n\t ", "", None).unwrap().title, "Pill");
    }

    #[test]
    fn links_must_stay_inside_pill() {
        for ok in [
            "pill://ask/ask_01ABC",
            "pill://thread/thr_1?focus=2#m3",
            "pill://inbox/notices/ntc_1",
            "pill://pairing-help",
            "pill://shares",
            "pill://thread/pair",
            "pill://ask/1?next=share",
            "/asks/ask_1",
            "/",
            "/projects/p/discussions/d?x=1",
            "/pairing",
            "/asks/1%20x",
            "/files/a.b/c..d/.e",
            "/asks/1?next=../pair",
            "pill://ask/1#../x",
        ] {
            assert_eq!(check_link(ok).unwrap().as_deref(), Some(ok), "{ok}");
        }
        assert_eq!(check_link("  /asks/1  ").unwrap().as_deref(), Some("/asks/1"));
        assert_eq!(check_link("").unwrap(), None);
        assert_eq!(check_link("   ").unwrap(), None);
        for bad in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            " javascript:alert(1)",
            "http://evil.example/",
            "https://evil.example/",
            "file:///etc/passwd",
            "data:text/html,<script>alert(1)</script>",
            "vbscript:x",
            "//evil.example/x",
            "/\\evil.example",
            "/a\\b",
            "pill://",
            "pill:/x",
            "PILL://x",
            "pill://a b",
            "/a\u{0000}b",
            "/a\nb",
            "/a\u{202E}b",
            "asks/1",
            "ask_1",
            // Joiners, direction marks and anything past ASCII.
            "/a\u{200D}b",
            "/a\u{200C}b",
            "/a\u{200E}b",
            "/a\u{200F}b",
            "pill://ask/\u{FEFF}1",
            "/asks/é",
            "pill://ask/１",
            // Pairing and sharing, in any case and shape.
            "pill://pair",
            "pill://pair/",
            "pill://pair?code=123",
            "pill://pair#x",
            "pill://PAIR/device",
            "pill://Pair",
            "pill:///pair",
            "pill://share",
            "pill://Share?to=x",
            "pill://SHARE/thread/1",
            "pill://share#a",
            "pill://p%61ir",
            "pill://%73hare/x",
            "/pair",
            "/Share?x=1",
            "/%70air",
            // Dot segments, which could reach pair or share by another path.
            "/./pair",
            "/x/../pair",
            "/x/..",
            "/.",
            "pill://./pair",
            "pill://ask/../pair",
            "pill://ask/./1",
            "pill://..",
        ] {
            assert!(check_link(bad).is_err(), "{bad:?} was let through");
        }
        assert!(check_link(&format!("/{}", "a".repeat(LINK_MAX))).is_err());
        assert!(notice("t", "", Some("javascript:alert(1)")).is_err());
        assert_eq!(notice("t", "", Some("pill://ask/1")).unwrap().deep_link.as_deref(), Some("pill://ask/1"));
    }

    #[test]
    fn ids_and_collapse_ids_are_plain() {
        assert_eq!(check_id("id", " ask_01M9:v1.2-x ").unwrap(), "ask_01M9:v1.2-x");
        for bad in ["", "   ", "a b", "a/b", "<x>", "ä", &"a".repeat(ID_MAX + 1)] {
            assert!(check_id("id", bad).is_err(), "{bad:?}");
        }
        let base = DesktopNotifyRequest { id: "n1".into(), title: "t".into(), body: None, deep_link: None, collapse_id: None, sound: None, badge: Some(4), quick_reply: None };
        let n = check(base.clone()).unwrap();
        assert_eq!((n.key.as_str(), n.sound, n.badge), ("n1", true, Some(4)));
        let n = check(DesktopNotifyRequest { collapse_id: Some("ask_1".into()), sound: Some(Sound::On(false)), ..base.clone() }).unwrap();
        assert_eq!((n.key.as_str(), n.sound), ("ask_1", false));
        assert_eq!(check(DesktopNotifyRequest { collapse_id: Some("  ".into()), ..base.clone() }).unwrap().key, "n1");
        assert!(check(DesktopNotifyRequest { collapse_id: Some("a/b".into()), ..base.clone() }).is_err());
        assert!(check(DesktopNotifyRequest { id: "<img>".into(), ..base }).is_err());
    }

    #[test]
    fn permission_states() {
        assert_eq!(permission_for(Backend::Xdg { server: true }), Permission::Granted);
        assert_eq!(permission_for(Backend::Xdg { server: false }), Permission::Unsupported);
        assert_eq!(permission_for(Backend::None), Permission::Unsupported);
        assert_eq!(after_request(Permission::Prompt), Permission::Denied);
        assert_eq!(after_request(Permission::Granted), Permission::Granted);
        assert_eq!(after_request(Permission::Unsupported), Permission::Unsupported);
        let names: Vec<String> = [Permission::Granted, Permission::Denied, Permission::Prompt, Permission::Unsupported]
            .iter()
            .map(|p| serde_json::to_value(p).unwrap().as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["granted", "denied", "prompt", "unsupported"]);
    }

    #[test]
    fn macos_authorization_statuses_read_as_the_page_reads_them() {
        // UNAuthorizationStatus: NotDetermined, Denied, Authorized, Provisional, Ephemeral.
        assert_eq!(permission_for_status(0), Permission::Prompt);
        assert_eq!(permission_for_status(1), Permission::Denied);
        assert_eq!(permission_for_status(2), Permission::Granted);
        assert_eq!(permission_for_status(3), Permission::Granted);
        assert_eq!(permission_for_status(4), Permission::Granted);
        assert_eq!(permission_for_status(5), Permission::Denied);
        assert_eq!(permission_for_status(-1), Permission::Denied);
    }

    #[test]
    fn a_tap_is_checked_again_from_what_the_notification_carried() {
        let n = notice("t", "", Some("pill://ask/1")).unwrap();
        assert_eq!(tap_from_user_info(Some(&n.id), n.deep_link.as_deref()), Some(Tap { id: "n1".into(), deep_link: Some("pill://ask/1".into()) }));
        assert_eq!(tap_from_user_info(Some("n1"), None), Some(Tap { id: "n1".into(), deep_link: None }));
        assert_eq!(tap_from_user_info(None, Some("pill://ask/1")), None);
        assert_eq!(tap_from_user_info(Some("<img>"), Some("pill://ask/1")), None);
        assert_eq!(tap_from_user_info(Some(""), None), None);
        for bad in ["javascript:alert(1)", "pill://pair?code=1", "/a\u{200D}b", "https://evil.example/"] {
            assert_eq!(tap_from_user_info(Some("n1"), Some(bad)), Some(Tap { id: "n1".into(), deep_link: None }), "{bad:?}");
        }
    }

    #[test]
    fn what_the_page_is_told() {
        let tap = serde_json::to_value(Tap { id: "n1".into(), deep_link: Some("pill://ask/1".into()) }).unwrap();
        assert_eq!(tap, serde_json::json!({ "id": "n1", "deep_link": "pill://ask/1" }));
        let tap = serde_json::to_value(Tap { id: "n1".into(), deep_link: None }).unwrap();
        assert_eq!(tap, serde_json::json!({ "id": "n1", "deep_link": null }));
        assert_eq!(serde_json::to_value(FocusChange { focused: true }).unwrap(), serde_json::json!({ "focused": true }));
        // Tauri takes event names of letters, digits and - / : _ alone.
        for name in [TAP_EVENT, FOCUS_EVENT] {
            assert!(name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '/' | ':' | '_')), "{name}");
        }
    }

    #[test]
    fn a_body_is_escaped_unless_the_server_says_it_reads_no_markup() {
        assert_eq!(xdg_body("a <b> & c", Some(true)), "a &lt;b&gt; &amp; c");
        assert_eq!(xdg_body("a <b> & c", None), "a &lt;b&gt; &amp; c");
        assert_eq!(xdg_body("a <b> & c", Some(false)), "a <b> & c");
    }

    #[test]
    fn markup_is_shown_as_text() {
        assert_eq!(escape_markup(r#"<img src="http://x/a.png"> & <b>'hi'</b>"#), r#"&lt;img src="http://x/a.png"&gt; &amp; &lt;b&gt;'hi'&lt;/b&gt;"#);
        assert_eq!(escape_markup("plain"), "plain");
        // GNOME shows any other entity as written: an apostrophe stays one.
        assert_eq!(escape_markup("You're up"), "You're up");
        assert_eq!(escape_markup(r#"say "hi""#), r#"say "hi""#);
        assert!(!escape_markup("<a href='x'>").contains('<'));
    }

    #[test]
    fn the_capability_names_the_hubs_origin_and_these_commands_alone() {
        let text = capability(7420);
        let cap: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(cap["remote"]["urls"], serde_json::json!(["http://127.0.0.1:7420"]));
        assert_eq!(cap["windows"], serde_json::json!(["main"]));
        assert_eq!(cap["local"], false);
        assert!(cap.get("webviews").is_none());
        let permissions: Vec<&str> = cap["permissions"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
        assert_eq!(
            permissions,
            [
                "allow-pill-notify-permission",
                "allow-pill-notify-request-permission",
                "allow-pill-notify-show",
                "allow-pill-notify-dismiss",
                "allow-pill-notify-set-badge",
                "allow-pill-window-is-focused",
                "allow-pill-notify-quick-replies",
                "allow-pill-notify-quick-replies-done",
                "core:event:allow-listen",
                "core:event:allow-unlisten",
            ]
        );
        // It reads as Tauri reads a capability, and its URL pattern matches the
        // hub's pages alone.
        let parsed: tauri::utils::acl::capability::CapabilityFile = text.parse().unwrap();
        let tauri::utils::acl::capability::CapabilityFile::Capability(parsed) = parsed else { panic!("one capability") };
        let remote = parsed.remote.unwrap();
        assert_eq!(remote.urls.len(), 1);
        let pattern: tauri::utils::url::UrlPattern = remote.urls[0].parse().unwrap();
        for url in ["http://127.0.0.1:7420/", "http://127.0.0.1:7420/asks/1?x=1#y"] {
            assert!(pattern.test(&url.parse().unwrap()), "{url}");
        }
        for url in ["http://127.0.0.1:7421/", "https://127.0.0.1:7420/", "http://localhost:7420/", "http://evil.example:7420/", "http://127.0.0.2:7420/"] {
            assert!(!pattern.test(&url.parse().unwrap()), "{url}");
        }
        assert_ne!(capability(7421), text);
    }

    #[test]
    fn every_permission_the_capability_names_exists_in_the_apps_acl() {
        // The ACL tauri-build made for this app: a name it does not hold would
        // make `add_capability` panic when the window opens.
        let manifests: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/acl-manifests.json"))).unwrap();
        let cap: serde_json::Value = serde_json::from_str(&capability(7420)).unwrap();
        let permissions = cap["permissions"].as_array().unwrap();
        assert_eq!(permissions.len(), COMMANDS.len() + 2);
        for permission in permissions {
            let permission = permission.as_str().unwrap();
            let (plugin, name) = match permission.rsplit_once(':') {
                Some((plugin, name)) => (plugin, name),
                None => ("__app-acl__", permission),
            };
            assert!(manifests[plugin]["permissions"].get(name).is_some(), "{permission} is not in the app's ACL ({plugin})");
        }
        for command in COMMANDS {
            let allowed = &manifests["__app-acl__"]["permissions"][format!("allow-{}", command.replace('_', "-"))]["commands"]["allow"];
            assert_eq!(allowed, &serde_json::json!([command]), "{command}");
        }
    }

    #[test]
    fn the_static_capabilities_give_no_remote_page_ipc() {
        let cap: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        assert!(cap.get("remote").is_none());
        assert_eq!(cap["windows"], serde_json::json!(["failure"]));
        assert_eq!(cap["permissions"], serde_json::json!(["allow-retry"]));
    }

    #[test]
    fn every_command_is_built_and_handled() {
        let build = include_str!("../build.rs");
        let main = include_str!("main.rs");
        for command in COMMANDS {
            assert!(build.contains(&format!("\"{command}\"")), "build.rs does not name {command}");
            assert!(main.contains(&format!("notify::{command}")), "main.rs does not handle {command}");
        }
    }

    #[test]
    fn only_the_main_windows_hub_page_on_the_live_port_is_answered_or_told() {
        let live = |label: &str, url: &str, port: u16| is_live_page(label, &url.parse().unwrap(), port);
        assert!(live("main", "http://127.0.0.1:7420/", 7420));
        assert!(live("main", "http://127.0.0.1:7420/?x=1#/thread/a", 7420));
        // The hub moved to another port: a page left on the one before has nothing, though Tauri's grant for it stands.
        assert!(!live("main", "http://127.0.0.1:7420/", 7421));
        assert!(!live("main", "http://127.0.0.1:7420/", 0), "no hub yet");
        assert!(!live("main", "http://127.0.0.1/", 0));
        for label in ["pop-1", "tray", "failure", "Main", ""] {
            assert!(!live(label, "http://127.0.0.1:7420/", 7420), "{label}");
        }
        for url in [
            "http://127.0.0.1:7420/sandbox/frame.html",
            "http://127.0.0.1:7420/files/stream/abcd",
            "http://localhost:7420/",
            "https://127.0.0.1:7420/",
            "http://user@127.0.0.1:7420/",
            "tauri://localhost/index.html",
            "blob:http://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-123456789abc",
            "about:blank",
        ] {
            assert!(!live("main", url, 7420), "{url}");
        }
    }

    /// A stand-in app and its `main` window, on the page at `port`, through the changes of page `workspace` makes.
    #[test]
    fn a_page_that_is_over_is_refused_and_told_nothing_even_on_the_next_ones_port() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;
        use tauri::Listener;
        // The app's own permissions, as it is built with: the grant below is the real one.
        let acl = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/acl-manifests.json"))).unwrap();
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        *context.runtime_authority_mut() = tauri::ipc::RuntimeAuthority::new(acl, Default::default());
        let app = tauri::test::mock_builder().build(context).unwrap();
        let app = app.handle();
        app.manage(Notifier::new());
        let page = |port: u16| crate::script::origin(port).parse::<tauri::Url>().unwrap();
        let main = tauri::WebviewWindowBuilder::new(app, MAIN, tauri::WebviewUrl::External(page(7420))).build().unwrap();
        let heard = Arc::new(AtomicUsize::new(0));
        let hears = heard.clone();
        main.listen(TAP_EVENT, move |_| {
            hears.fetch_add(1, Ordering::SeqCst);
        });
        // Whether the window's page is answered and told, which are never apart.
        let live = || {
            let webview: &tauri::Webview<_> = main.as_ref();
            let answered = checked_caller(app, webview).is_ok();
            let by_command = tauri::async_runtime::block_on(pill_notify_set_badge(app.clone(), webview.clone(), 3));
            assert_eq!(by_command.is_ok(), answered);
            let before = heard.load(Ordering::SeqCst);
            tell_page(app, TAP_EVENT, Tap { id: "ntf_1".into(), deep_link: None });
            assert_eq!(heard.load(Ordering::SeqCst) > before, answered);
            answered
        };
        let shown = |port: u16| allow_ipc(app, port).unwrap();

        assert!(!live(), "no page was shown yet");
        shown(7420);
        assert!(live(), "the hub's page");
        // Connecting to another device: the hub's page is over while its window is still there.
        forget_all(app);
        assert!(!live(), "over, on the port it was on");
        // The app's own page, on its own port: one left on the hub's stays refused.
        shown(7640);
        assert!(!live(), "left on the port before");
        main.navigate(page(7640)).unwrap();
        assert!(live(), "the app's own page");
        // Disconnecting: the next page is on the same port, and this one is over until it is shown.
        forget_all(app);
        assert!(!live(), "over, on the port of the next");
        shown(7640);
        assert!(live(), "the next, on the same port");
        // Back to the Pill on this computer.
        forget_all(app);
        shown(7420);
        assert!(!live(), "the app's own page, once the hub's is shown");
        main.navigate(page(7420)).unwrap();
        assert!(live(), "the hub's page again");
        // A reply typed for the page that is over is not kept for the next.
        lock(&app.state::<Notifier>().replies).keep_only_hub("hub_a");
        forget_all(app);
        assert!(lock(&app.state::<Notifier>().replies).for_other_hub("hub_a"));
    }

    #[test]
    fn every_command_checks_its_caller_first_and_every_event_is_told_to_the_live_page() {
        let src = include_str!("notify.rs");
        let code = &src[..src.find("#[cfg(test)]\nmod tests").unwrap()];
        for command in COMMANDS {
            let body = &code[code.find(&format!("pub async fn {command}<")).expect(command)..];
            let body = &body[body.find("{\n").unwrap() + 2..];
            assert_eq!(body.lines().next().unwrap().trim(), "checked_caller(&app, &webview)?;", "{command}");
        }
        assert_eq!(code.matches(".emit_to(").count(), 1, "in `tell_page` alone");
    }
}
