//! Notifications: what reaches a member's devices when something wants him,
//! and how he chooses what may.
//!
//! - [`NotificationCategory`]: the ten kinds of notification, each with
//!   its own switch.
//! - [`MemberNotificationPrefs`]: a member's own choices, kept on his member
//!   row (`notification_prefs`) so every device of his reads the same: a
//!   master switch, each category, quiet hours, focus suppression, what the
//!   app's badge counts ([`BadgeSource`]), what a lock screen shows
//!   ([`PreviewPrivacy`]), each category's sound ([`NotificationSound`]),
//!   and overrides per device and per project. Changed with
//!   `member.set_notification_prefs` ([`MemberSetNotificationPrefs`]), a
//!   patch.
//! - [`ProjectNotificationPolicy`]: whether a project may notify at all
//!   (*Can notify you*) and whether its agents may ping
//!   (`project.set_notifications`).
//! - [`DevicePushMeta`]: what the record knows of a device's push
//!   registration: never its token nor its key, only which provider, which
//!   environment and a short digest of its key. The token and the key stay
//!   sealed in the hub's `keys.db`.
//! - [`ClientNotification`]: one notification as a device shows it, the
//!   same JSON whether it comes over a live line ([`crate::client::FeedFrame::Notify`])
//!   or sealed in a push (`pill.push.v1`).
//!
//! What is kept reads whatever a later release wrote: a category this build
//! does not know is dropped, never failing the member row. What a member
//! sends stays strict.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{AskId, DeviceId, Millis, ProjectId};

/// What a client says in its hello (`features`) when it takes
/// [`crate::client::FeedFrame::Notify`] and [`crate::client::FeedFrame::NotifyDismiss`].
pub const NOTIFICATIONS_FEATURE: &str = "notifications_v1";

/// A kind of notification, each with its own switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationCategory {
    /// Rich notices: delivered reports, deliverables, release notes.
    InboxNotices,
    /// Asks that block work until answered.
    InboxAsksBlocking,
    /// Asks that do not block.
    #[serde(rename = "inbox_asks_nonblocking")]
    InboxAsksNonBlocking,
    /// A Home thread's turn ended.
    ThreadDone,
    /// A project discussion listed under the member's Discussions (his own,
    /// or one Hive or an agent opened that he pinned or replied in): a turn
    /// he asked for ended.
    DiscussionDone,
    /// A project discussion still under the project's Agent Activity (Hive
    /// or an agent opened it, the member never took it up): it settled.
    AgentActivity,
    /// An outcome's task closed or got stuck.
    TaskDone,
    /// An agent pinged the member itself (`notify_user`).
    AgentPings,
    /// The member's assistant wrote him on his In-app chat. Of no project:
    /// a project's overrides never touch it.
    InAppAssistant,
    /// The hub found a release to update to. The workspace's: of no
    /// project, and a project's overrides never touch it.
    Updates,
}

impl NotificationCategory {
    pub const ALL: [NotificationCategory; 10] = [
        NotificationCategory::InboxNotices,
        NotificationCategory::InboxAsksBlocking,
        NotificationCategory::InboxAsksNonBlocking,
        NotificationCategory::ThreadDone,
        NotificationCategory::DiscussionDone,
        NotificationCategory::AgentActivity,
        NotificationCategory::TaskDone,
        NotificationCategory::AgentPings,
        NotificationCategory::InAppAssistant,
        NotificationCategory::Updates,
    ];

    /// Whether it is of no project (Home's or the workspace's own): never a
    /// project's choice.
    pub fn is_projectless(self) -> bool {
        matches!(self, NotificationCategory::InAppAssistant | NotificationCategory::Updates)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            NotificationCategory::InboxNotices => "inbox_notices",
            NotificationCategory::InboxAsksBlocking => "inbox_asks_blocking",
            NotificationCategory::InboxAsksNonBlocking => "inbox_asks_nonblocking",
            NotificationCategory::ThreadDone => "thread_done",
            NotificationCategory::DiscussionDone => "discussion_done",
            NotificationCategory::AgentActivity => "agent_activity",
            NotificationCategory::TaskDone => "task_done",
            NotificationCategory::AgentPings => "agent_pings",
            NotificationCategory::InAppAssistant => "in_app_assistant",
            NotificationCategory::Updates => "updates",
        }
    }

    /// Whether it is on when the member chose nothing: blocking asks,
    /// notices, threads and the member's own discussions done, agent pings
    /// and his assistant's In-app messages. Asks that do not block, Agent
    /// Activity and tasks are many and opt-in; so are updates, which the app
    /// says itself while it is open ([`MemberNotificationPrefs::updates_in_app`]).
    pub fn on_by_default(self) -> bool {
        match self {
            NotificationCategory::InboxAsksBlocking
            | NotificationCategory::InboxNotices
            | NotificationCategory::ThreadDone
            | NotificationCategory::DiscussionDone
            | NotificationCategory::AgentPings
            | NotificationCategory::InAppAssistant => true,
            NotificationCategory::InboxAsksNonBlocking | NotificationCategory::AgentActivity | NotificationCategory::TaskDone | NotificationCategory::Updates => false,
        }
    }

    /// The `kind` a notification of this category carries (`pill.push.v1`).
    pub fn kind(self) -> &'static str {
        match self {
            NotificationCategory::InboxNotices => "inbox_notice",
            NotificationCategory::InboxAsksBlocking => "inbox_ask_blocking",
            NotificationCategory::InboxAsksNonBlocking => "inbox_ask_nonblocking",
            NotificationCategory::ThreadDone => "thread_done",
            NotificationCategory::DiscussionDone => "discussion_done",
            NotificationCategory::AgentActivity => "agent_activity",
            NotificationCategory::TaskDone => "task_done",
            NotificationCategory::AgentPings => "agent_ping",
            NotificationCategory::InAppAssistant => "in_app_assistant",
            NotificationCategory::Updates => "update_available",
        }
    }
}

/// The `kind` of a notification that takes another off the member's
/// devices: an ask answered, a notice dismissed.
pub const DISMISS_KIND: &str = "dismiss";

/// What the app's badge counts: `inbox_and_assistant` (open asks and the
/// assistant's unread In-app messages), `assistant_only`, `inbox_only`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BadgeSource {
    // Open asks waiting for him and his assistant's unread In-app messages.
    #[default]
    InboxAndAssistant,
    // His assistant's unread In-app messages alone (Messaging mode).
    AssistantOnly,
    // Open asks alone.
    InboxOnly,
}

impl BadgeSource {
    /// Whether open asks count.
    pub fn counts_asks(self) -> bool {
        matches!(self, BadgeSource::InboxAndAssistant | BadgeSource::InboxOnly)
    }

    /// Whether the assistant's unread messages count.
    pub fn counts_assistant(self) -> bool {
        matches!(self, BadgeSource::InboxAndAssistant | BadgeSource::AssistantOnly)
    }

    /// The badge, given the open asks and the unread messages.
    pub fn badge(self, open_asks: u32, unread: u32) -> u32 {
        let asks = if self.counts_asks() { open_asks } else { 0 };
        let unread = if self.counts_assistant() { unread } else { 0 };
        asks.saturating_add(unread)
    }
}

/// What a lock screen shows: `full` (the words), `private` (the title,
/// the body `New message`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreviewPrivacy {
    // Its words (a sealed project's still only the hub's own words, never
    // its own).
    #[default]
    Full,
    // Its title alone, the body [`PRIVATE_BODY`].
    Private,
}

/// What a notification's body says when its words are kept off a lock
/// screen ([`PreviewPrivacy::Private`]).
pub const PRIVATE_BODY: &str = "New message";

/// A notification's sound: `default`, `subtle` or `silent`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationSound {
    // The device's own.
    #[default]
    Default,
    // A softer one, where the device has it (else its own).
    Subtle,
    // None.
    Silent,
}

impl NotificationSound {
    /// As [`ClientNotification::sound`] says it: `default`, `subtle` or
    /// `none`.
    pub fn wire(self) -> &'static str {
        match self {
            NotificationSound::Default => "default",
            NotificationSound::Subtle => "subtle",
            NotificationSound::Silent => "none",
        }
    }
}

/// Minutes in a day: a quiet hour's start and end are below it.
pub const MINUTES_IN_DAY: u16 = 1440;
/// The longest time zone name kept, in characters.
pub const TIMEZONE_MAX: usize = 64;
/// The most devices a member overrides.
pub const DEVICE_OVERRIDES_MAX: usize = 64;
/// The most projects a member overrides.
pub const PROJECT_OVERRIDES_MAX: usize = 512;

/// When notifications keep quiet: from `start_minute` to `end_minute`,
/// minutes after midnight, in `timezone` (else the workspace's).
///
/// Across midnight when the end is before the start. Equal start and end:
/// all day.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QuietHours {
    #[serde(default = "yes")]
    pub enabled: bool,
    pub start_minute: u16,
    pub end_minute: u16,
    /// An IANA zone (`Asia/Dubai`); none, the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// Blocking asks still come through.
    #[serde(default)]
    pub allow_blocking_asks: bool,
    /// The assistant's In-app messages still come through.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_in_app_assistant: bool,
}

impl QuietHours {
    /// Whether `minute` (after midnight, local) falls inside.
    pub fn covers(&self, minute: u16) -> bool {
        if !self.enabled {
            return false;
        }
        let (start, end) = (self.start_minute % MINUTES_IN_DAY, self.end_minute % MINUTES_IN_DAY);
        let minute = minute % MINUTES_IN_DAY;
        match start.cmp(&end) {
            std::cmp::Ordering::Equal => true,
            std::cmp::Ordering::Less => minute >= start && minute < end,
            std::cmp::Ordering::Greater => minute >= start || minute < end,
        }
    }
}

/// One device's own choices, over the member's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceNotificationPrefs {
    /// Off: this device is sent nothing. None: as the member's switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Categories this device takes or not, over the member's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "tolerant_categories")]
    pub categories: BTreeMap<NotificationCategory, bool>,
    /// What this device's badge counts. None: as the member's.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_option")]
    pub badge_source: Option<BadgeSource>,
    /// What this device's lock screen shows. None: as the member's.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_option")]
    pub preview_privacy: Option<PreviewPrivacy>,
    /// This device's sound for every category it sets none of. None: as
    /// the member's.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_option")]
    pub sound: Option<NotificationSound>,
    /// This device's sound for a category, over everything else.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "tolerant_categories")]
    pub category_sounds: BTreeMap<NotificationCategory, NotificationSound>,
}

impl DeviceNotificationPrefs {
    pub fn is_empty(&self) -> bool {
        self.enabled.is_none() && self.categories.is_empty() && self.badge_source.is_none() && self.preview_privacy.is_none() && self.sound.is_none() && self.category_sounds.is_empty()
    }
}

/// One project's choices, over the member's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectNotificationPrefs {
    /// Off: nothing of this project notifies. None: as the member's switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "tolerant_categories")]
    pub categories: BTreeMap<NotificationCategory, bool>,
}

impl ProjectNotificationPrefs {
    pub fn is_empty(&self) -> bool {
        self.enabled.is_none() && self.categories.is_empty()
    }
}

/// A member's notification choices. None kept on his row: every default
/// ([`MemberNotificationPrefs::default`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemberNotificationPrefs {
    /// The master switch.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Categories switched from their default ([`NotificationCategory::on_by_default`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "tolerant_categories")]
    pub categories: BTreeMap<NotificationCategory, bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<QuietHours>,
    /// A device is sent nothing while another of the member's is in use
    /// (focused); a live screen still shows it in place.
    #[serde(default = "yes")]
    pub suppress_when_focused_elsewhere: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "tolerant_ids")]
    pub device_overrides: BTreeMap<DeviceId, DeviceNotificationPrefs>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "tolerant_ids")]
    pub project_overrides: BTreeMap<ProjectId, ProjectNotificationPrefs>,
    /// What the app's badge counts on every device that chose nothing.
    #[serde(default, skip_serializing_if = "is_default", deserialize_with = "tolerant_or_default")]
    pub badge_source: BadgeSource,
    /// What a lock screen shows on every device that chose nothing.
    #[serde(default, skip_serializing_if = "is_default", deserialize_with = "tolerant_or_default")]
    pub preview_privacy: PreviewPrivacy,
    /// The sound of every category given none of its own.
    #[serde(default, skip_serializing_if = "is_default", deserialize_with = "tolerant_or_default")]
    pub sound: NotificationSound,
    /// A category's own sound.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "tolerant_categories")]
    pub category_sounds: BTreeMap<NotificationCategory, NotificationSound>,
    /// The app says a new release while it is open. Apart from every push:
    /// neither the master switch nor a device's permission touches it.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub updates_in_app: bool,
}

impl Default for MemberNotificationPrefs {
    fn default() -> Self {
        MemberNotificationPrefs {
            enabled: true,
            categories: BTreeMap::new(),
            quiet_hours: None,
            suppress_when_focused_elsewhere: true,
            device_overrides: BTreeMap::new(),
            project_overrides: BTreeMap::new(),
            badge_source: BadgeSource::default(),
            preview_privacy: PreviewPrivacy::default(),
            sound: NotificationSound::default(),
            category_sounds: BTreeMap::new(),
            updates_in_app: true,
        }
    }
}

impl MemberNotificationPrefs {
    /// Whether the member's own switch for `category` is on (no override).
    pub fn category_on(&self, category: NotificationCategory) -> bool {
        self.categories.get(&category).copied().unwrap_or(category.on_by_default())
    }

    /// Every category with its switch, as the member's settings show it.
    pub fn effective_categories(&self) -> BTreeMap<NotificationCategory, bool> {
        NotificationCategory::ALL.iter().map(|c| (*c, self.category_on(*c))).collect()
    }

    /// Whether every field is its default: nothing worth keeping.
    pub fn is_default(&self) -> bool {
        *self == MemberNotificationPrefs::default()
    }

    /// What `device`'s badge counts: its own choice, else the member's.
    pub fn badge_source_for(&self, device: Option<&DeviceId>) -> BadgeSource {
        device.and_then(|d| self.device_overrides.get(d)).and_then(|o| o.badge_source).unwrap_or(self.badge_source)
    }

    /// What `device`'s lock screen shows: its own choice, else the member's.
    pub fn preview_privacy_for(&self, device: Option<&DeviceId>) -> PreviewPrivacy {
        device.and_then(|d| self.device_overrides.get(d)).and_then(|o| o.preview_privacy).unwrap_or(self.preview_privacy)
    }

    /// The sound of `category` on `device`, the nearest choice saying: the
    /// device's for the category, the device's own, the member's for the
    /// category, the member's own.
    pub fn sound_for(&self, device: Option<&DeviceId>, category: NotificationCategory) -> NotificationSound {
        let own = device.and_then(|d| self.device_overrides.get(d));
        own.and_then(|o| o.category_sounds.get(&category).copied())
            .or_else(|| own.and_then(|o| o.sound))
            .or_else(|| self.category_sounds.get(&category).copied())
            .unwrap_or(self.sound)
    }
}

/// `member.set_notification_prefs`: a patch of the acting member's own
/// notification choices. A field left out stays as it was.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemberSetNotificationPrefs {
    /// The master switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Categories on (`true`) or off (`false`): merged into what is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<BTreeMap<NotificationCategory, bool>>,
    /// Quiet hours, whole; `{"enabled": false, ...}` turns them off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<QuietHours>,
    /// Keep a device quiet while another of the member's is in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppress_when_focused_elsewhere: Option<bool>,
    /// A device's own choices, whole, by its id; `null` lets them go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_overrides: Option<BTreeMap<DeviceId, Option<OverrideChoices>>>,
    /// A project's own choices, whole, by its id; `null` lets them go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_overrides: Option<BTreeMap<ProjectId, Option<ProjectOverrideChoices>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_source: Option<BadgeSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_privacy: Option<PreviewPrivacy>,
    /// For every category with no sound of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<NotificationSound>,
    /// Merged into what is kept; `null` lets one go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_sounds: Option<BTreeMap<NotificationCategory, Option<NotificationSound>>>,
    // Whether the open app says a new release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates_in_app: Option<bool>,
}

/// One device's choices as a member sends them: strict, so a category
/// this build does not know is refused, never dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverrideChoices {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub categories: BTreeMap<NotificationCategory, bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_source: Option<BadgeSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_privacy: Option<PreviewPrivacy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<NotificationSound>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub category_sounds: BTreeMap<NotificationCategory, NotificationSound>,
}

impl OverrideChoices {
    fn is_empty(&self) -> bool {
        self.enabled.is_none() && self.categories.is_empty() && self.badge_source.is_none() && self.preview_privacy.is_none() && self.sound.is_none() && self.category_sounds.is_empty()
    }
}

/// One project's choices as a member sends them: its switches alone.
///
/// What a badge counts, what a lock screen shows and a sound are a
/// device's or the member's; strict as a device's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectOverrideChoices {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub categories: BTreeMap<NotificationCategory, bool>,
}

/// A one-tap set of a device's choices (Settings → Notifications → a
/// device).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DevicePreset {
    /// The device's own choices let go: it does as the member chose.
    Default,
    /// Messaging mode: the assistant's In-app messages alone, and the
    /// badge counting them alone.
    Messaging,
    /// Quiet: blocking asks and the assistant's messages alone, softly.
    Quiet,
}

impl DevicePreset {
    /// The device's choices it stands for, whole, as
    /// `member.set_notification_prefs`'s `device_overrides` takes them:
    /// none lets the device's choices go.
    pub fn choices(self) -> Option<OverrideChoices> {
        let only = |on: &[NotificationCategory]| NotificationCategory::ALL.iter().map(|c| (*c, on.contains(c))).collect::<BTreeMap<_, _>>();
        match self {
            DevicePreset::Default => None,
            DevicePreset::Messaging => Some(OverrideChoices {
                enabled: Some(true),
                categories: only(&[NotificationCategory::InAppAssistant]),
                badge_source: Some(BadgeSource::AssistantOnly),
                ..OverrideChoices::default()
            }),
            DevicePreset::Quiet => Some(OverrideChoices {
                categories: only(&[NotificationCategory::InboxAsksBlocking, NotificationCategory::InAppAssistant]),
                sound: Some(NotificationSound::Subtle),
                ..OverrideChoices::default()
            }),
        }
    }
}

impl MemberSetNotificationPrefs {
    /// Whether the patch changes nothing: every field left out.
    pub fn is_empty(&self) -> bool {
        self.enabled.is_none()
            && self.categories.is_none()
            && self.quiet_hours.is_none()
            && self.suppress_when_focused_elsewhere.is_none()
            && self.device_overrides.is_none()
            && self.project_overrides.is_none()
            && self.badge_source.is_none()
            && self.preview_privacy.is_none()
            && self.sound.is_none()
            && self.category_sounds.is_none()
            && self.updates_in_app.is_none()
    }
}

/// Quiet hours as they are kept, or why they are refused.
pub fn checked_quiet_hours(quiet: &QuietHours) -> Result<QuietHours, String> {
    if quiet.start_minute >= MINUTES_IN_DAY || quiet.end_minute >= MINUTES_IN_DAY {
        return Err(format!("quiet hours' `start_minute` and `end_minute` are below {MINUTES_IN_DAY}"));
    }
    let timezone = match quiet.timezone.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(zone) => {
            if zone.chars().count() > TIMEZONE_MAX || zone.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Err(format!("quiet hours' `timezone` is an IANA zone name of at most {TIMEZONE_MAX} characters"));
            }
            Some(zone.to_owned())
        }
    };
    Ok(QuietHours { timezone, ..quiet.clone() })
}

/// `patch` applied to `held`: what is kept after it, or why it is refused.
/// `None` when every choice is the default again.
pub fn apply_patch(held: Option<&MemberNotificationPrefs>, patch: &MemberSetNotificationPrefs) -> Result<Option<MemberNotificationPrefs>, String> {
    let mut out = held.cloned().unwrap_or_default();
    if let Some(enabled) = patch.enabled {
        out.enabled = enabled;
    }
    if let Some(categories) = &patch.categories {
        for (category, on) in categories {
            if *on == category.on_by_default() {
                out.categories.remove(category);
            } else {
                out.categories.insert(*category, *on);
            }
        }
    }
    if let Some(quiet) = &patch.quiet_hours {
        let quiet = checked_quiet_hours(quiet)?;
        out.quiet_hours = quiet.enabled.then_some(quiet);
    }
    if let Some(suppress) = patch.suppress_when_focused_elsewhere {
        out.suppress_when_focused_elsewhere = suppress;
    }
    if let Some(source) = patch.badge_source {
        out.badge_source = source;
    }
    if let Some(privacy) = patch.preview_privacy {
        out.preview_privacy = privacy;
    }
    if let Some(sound) = patch.sound {
        out.sound = sound;
    }
    if let Some(on) = patch.updates_in_app {
        out.updates_in_app = on;
    }
    if let Some(sounds) = &patch.category_sounds {
        for (category, sound) in sounds {
            match sound {
                Some(sound) => {
                    out.category_sounds.insert(*category, *sound);
                }
                None => {
                    out.category_sounds.remove(category);
                }
            }
        }
    }
    if let Some(devices) = &patch.device_overrides {
        for (device, prefs) in devices {
            match prefs {
                Some(prefs) if !prefs.is_empty() => {
                    out.device_overrides.insert(
                        device.clone(),
                        DeviceNotificationPrefs {
                            enabled: prefs.enabled,
                            categories: prefs.categories.clone(),
                            badge_source: prefs.badge_source,
                            preview_privacy: prefs.preview_privacy,
                            sound: prefs.sound,
                            category_sounds: prefs.category_sounds.clone(),
                        },
                    );
                }
                _ => {
                    out.device_overrides.remove(device);
                }
            }
        }
        if out.device_overrides.len() > DEVICE_OVERRIDES_MAX {
            return Err(format!("at most {DEVICE_OVERRIDES_MAX} devices are overridden"));
        }
    }
    if let Some(projects) = &patch.project_overrides {
        // The assistant's In-app chat is Home's alone, and updates the
        // workspace's: never a project's choice (a kept one is read as it
        // was, and never counts).
        if let Some(own) = projects.values().flatten().flat_map(|prefs| prefs.categories.keys()).find(|c| c.is_projectless()) {
            let whose = if *own == NotificationCategory::Updates { "the workspace's" } else { "Home's" };
            return Err(format!("{} is {whose} alone: never a project's choice", own.as_str()));
        }
        for (project, prefs) in projects {
            match prefs {
                Some(prefs) if prefs.enabled.is_some() || !prefs.categories.is_empty() => {
                    out.project_overrides.insert(project.clone(), ProjectNotificationPrefs { enabled: prefs.enabled, categories: prefs.categories.clone() });
                }
                _ => {
                    out.project_overrides.remove(project);
                }
            }
        }
        if out.project_overrides.len() > PROJECT_OVERRIDES_MAX {
            return Err(format!("at most {PROJECT_OVERRIDES_MAX} projects are overridden"));
        }
    }
    Ok((!out.is_default()).then_some(out))
}

/// A project's own notification policy, kept on its settings
/// (`notifications`). None kept: both on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectNotificationPolicy {
    /// *Can notify you*: off, nothing of this project notifies anyone, and
    /// any notice not the hub's that involves it (posted by one of its
    /// threads, posted in it, or about one of its threads) is skipped.
    /// The hub's own still post.
    #[serde(default = "yes")]
    pub can_notify: bool,
    /// Its agents may ping the member (`notify_user`).
    #[serde(default = "yes")]
    pub agent_pings_enabled: bool,
}

impl Default for ProjectNotificationPolicy {
    fn default() -> Self {
        ProjectNotificationPolicy { can_notify: true, agent_pings_enabled: true }
    }
}

/// `project.set_notifications`: a project's *Can notify you* and whether its
/// agents may ping. A field left out stays as it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetNotifications {
    pub project: ProjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_notify: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_pings_enabled: Option<bool>,
}

/// Where a device's pushes go through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PushProvider {
    /// Apple Push Notification service.
    Apns,
    /// Firebase Cloud Messaging.
    Fcm,
}

impl PushProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            PushProvider::Apns => "apns",
            PushProvider::Fcm => "fcm",
        }
    }

    pub fn parse(text: &str) -> Option<PushProvider> {
        match text {
            "apns" => Some(PushProvider::Apns),
            "fcm" => Some(PushProvider::Fcm),
            _ => None,
        }
    }
}

/// Which of the provider's environments a device's token is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PushEnvironment {
    Production,
    /// APNs' development environment; `development` reads as it.
    #[serde(alias = "development")]
    Sandbox,
}

impl PushEnvironment {
    pub fn as_str(self) -> &'static str {
        match self {
            PushEnvironment::Production => "production",
            PushEnvironment::Sandbox => "sandbox",
        }
    }

    pub fn parse(text: &str) -> Option<PushEnvironment> {
        match text {
            "production" => Some(PushEnvironment::Production),
            "sandbox" | "development" => Some(PushEnvironment::Sandbox),
            _ => None,
        }
    }
}

/// What the record knows of a device's push registration: never its
/// token nor its key (both sealed in the hub's `keys.db`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DevicePushMeta {
    pub provider: PushProvider,
    pub environment: PushEnvironment,
    /// 16 hex characters: the first 8 bytes of
    /// `SHA-256("pill.push.keyid.v1\0" || device_pub)`.
    pub push_key_id: String,
    pub registered_at: Millis,
    /// Off: this device is sent no push, though it stays registered.
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// `device.set_push_meta`: a device's push registration as the record
/// shows it. The hub keeps it as a device registers (`meta`) or goes
/// (`clear`); the member turns a device's pushes on or off (`enabled`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceSetPushMeta {
    pub device: DeviceId,
    /// The hub's alone: what a registration is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<DevicePushMeta>,
    /// Pushes to the device on or off, while it is registered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The registration is gone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear: bool,
}

/// `notifications.test`: send the member's devices a test notification,
/// through every way he would be sent a real one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NotificationsTest {}

/// A lock-screen answer offered with a notification: only for an ask of
/// one part that is a yes or a no.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QuickApprove {
    pub ask_id: AskId,
    pub approve_label: String,
    pub decline_label: String,
    pub approve_value: String,
    pub decline_value: String,
}

/// One notification as a device shows it (`pill.push.v1`'s payload, and
/// [`crate::client::FeedFrame::Notify`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClientNotification {
    /// The payload's version: 1.
    pub v: u8,
    /// `ntf_` and random hex: unique per notification.
    pub id: String,
    /// A category's kind ([`NotificationCategory::kind`]) or [`DISMISS_KIND`].
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deep_link: Option<String>,
    /// A later notification with the same id takes this one's place, and a
    /// dismissal names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapse_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<u32>,
    /// `default`, `subtle` or `none` ([`NotificationSound::wire`]); none
    /// said, the device's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_approve: Option<QuickApprove>,
    /// A reply typed on the lock screen, sent on the In-app chat
    /// (`channel.in_app_send`): only on the assistant's In-app messages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_reply: Option<QuickReply>,
}

/// A lock-screen reply offered with the assistant's In-app message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QuickReply {
    /// The In-app channel the reply is sent on, by its name.
    pub channel: String,
    /// The reply action's label (`Reply`).
    pub reply_label: String,
    /// What the reply field says while empty.
    pub placeholder: String,
}

/// Notifications with this collapse id leave the member's devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NotifyDismiss {
    pub collapse_id: String,
    /// What is still waiting for him, for the app's badge.
    pub badge: u32,
}

/// What a device says is on screen while the member reads his In-app chat
/// ([`Focus::surface`]): the assistant's In-app messages are not shown nor
/// pushed to it then.
pub const IN_APP_SURFACE: &str = "in-app";

/// A device says whether it is in use now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Focus {
    pub focused: bool,
    /// What is on screen (`inbox`, `thread`, [`IN_APP_SURFACE`]), if it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
}

/// A provider's device token or a device's push key: never printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PushSecret(pub String);

impl std::fmt::Debug for PushSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PushSecret(..)")
    }
}

/// A device registers for pushes, on its own line: its token and its
/// push key go straight to the hub's sealed keys, never the record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterPush {
    pub provider: PushProvider,
    /// None (`null`, as an FCM registration may say): production.
    #[serde(default)]
    pub environment: Option<PushEnvironment>,
    /// The provider's token for the device.
    pub device_token: PushSecret,
    /// The device's X25519 public key, unpadded base64url (32 bytes).
    pub push_public_key: PushSecret,
    /// The app's APNs topic (bundle id), if not the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
}

fn yes() -> bool {
    true
}

fn is_true(on: &bool) -> bool {
    *on
}

/// A kept value this build knows, or one a later release added.
#[derive(Deserialize)]
#[serde(untagged)]
enum Tolerant<T> {
    Known(T),
    Other(serde::de::IgnoredAny),
}

/// Whether a value is its type's default: not worth writing.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// A kept choice: one this build does not know (a later release's) reads
/// as the default.
fn tolerant_or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(match Option::<Tolerant<T>>::deserialize(deserializer)? {
        Some(Tolerant::Known(value)) => value,
        _ => T::default(),
    })
}

/// A kept choice that may be left out: one this build does not know reads
/// as left out.
fn tolerant_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(match Option::<Tolerant<T>>::deserialize(deserializer)? {
        Some(Tolerant::Known(value)) => Some(value),
        _ => None,
    })
}

/// Kept choices by category (a switch, a sound): categories this build
/// does not know, and values it does not, dropped.
fn tolerant_categories<'de, D, V>(deserializer: D) -> Result<BTreeMap<NotificationCategory, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    let given = Option::<BTreeMap<String, Tolerant<V>>>::deserialize(deserializer)?.unwrap_or_default();
    let mut out = BTreeMap::new();
    for (key, on) in given {
        let Ok(category) = serde_json::from_value::<NotificationCategory>(serde_json::Value::String(key)) else { continue };
        if let Tolerant::Known(on) = on {
            out.insert(category, on);
        }
    }
    Ok(out)
}

/// Kept overrides by id: an id that does not read, or a value that does
/// not, dropped.
fn tolerant_ids<'de, D, K, V>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: serde::de::DeserializeOwned + Ord,
    V: Deserialize<'de>,
{
    let given = Option::<BTreeMap<String, Tolerant<V>>>::deserialize(deserializer)?.unwrap_or_default();
    let mut out = BTreeMap::new();
    for (key, value) in given {
        let Ok(key) = serde_json::from_value::<K>(serde_json::Value::String(key)) else { continue };
        if let Tolerant::Known(value) = value {
            out.insert(key, value);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const DEV: &str = "dev_01JD0000000000000000000015";
    const PRJ: &str = "prj_01JD0000000000000000000002";

    #[test]
    fn categories_read_and_write_as_the_spec_names_them() {
        let names: Vec<String> = NotificationCategory::ALL.iter().map(|c| serde_json::to_value(c).unwrap().as_str().unwrap().to_owned()).collect();
        assert_eq!(names, ["inbox_notices", "inbox_asks_blocking", "inbox_asks_nonblocking", "thread_done", "discussion_done", "agent_activity", "task_done", "agent_pings", "in_app_assistant", "updates"]);
        for c in NotificationCategory::ALL {
            assert_eq!(serde_json::to_value(c).unwrap(), json!(c.as_str()));
        }
        let kinds: Vec<&str> = NotificationCategory::ALL.iter().map(|c| c.kind()).collect();
        assert_eq!(kinds, ["inbox_notice", "inbox_ask_blocking", "inbox_ask_nonblocking", "thread_done", "discussion_done", "agent_activity", "task_done", "agent_ping", "in_app_assistant", "update_available"]);
    }

    /// The owner's defaults: these six on, every other off.
    #[test]
    fn only_six_categories_are_on_by_default() {
        let on: Vec<&str> = NotificationCategory::ALL.iter().filter(|c| c.on_by_default()).map(|c| c.as_str()).collect();
        assert_eq!(on, ["inbox_notices", "inbox_asks_blocking", "thread_done", "discussion_done", "agent_pings", "in_app_assistant"]);
        let off: Vec<&str> = NotificationCategory::ALL.iter().filter(|c| !c.on_by_default()).map(|c| c.as_str()).collect();
        assert_eq!(off, ["inbox_asks_nonblocking", "agent_activity", "task_done", "updates"]);
        assert_eq!(MemberNotificationPrefs::default().effective_categories().into_iter().filter(|(_, on)| *on).count(), 6);
    }

    /// An opt-in category turned on is kept; turned off again, let go.
    #[test]
    fn opt_in_categories_are_kept_only_when_on() {
        for c in [NotificationCategory::InboxAsksNonBlocking, NotificationCategory::AgentActivity, NotificationCategory::TaskDone, NotificationCategory::Updates] {
            let kept = apply_patch(None, &MemberSetNotificationPrefs { categories: Some(BTreeMap::from([(c, true)])), ..Default::default() }).unwrap().unwrap();
            assert!(kept.category_on(c), "{c:?}");
            assert_eq!(kept.categories, BTreeMap::from([(c, true)]));
            assert_eq!(apply_patch(Some(&kept), &MemberSetNotificationPrefs { categories: Some(BTreeMap::from([(c, false)])), ..Default::default() }).unwrap(), None);
        }
    }

    #[test]
    fn the_defaults_keep_nothing() {
        assert_eq!(serde_json::to_value(MemberNotificationPrefs::default()).unwrap(), json!({ "enabled": true, "suppress_when_focused_elsewhere": true }));
        let read: MemberNotificationPrefs = serde_json::from_value(json!({})).unwrap();
        assert!(read.is_default());
        assert_eq!(apply_patch(None, &MemberSetNotificationPrefs { categories: Some(BTreeMap::from([(NotificationCategory::TaskDone, false)])), ..Default::default() }).unwrap(), None);
    }

    #[test]
    fn a_patch_merges_categories_and_overrides() {
        let patch = MemberSetNotificationPrefs {
            categories: Some(BTreeMap::from([(NotificationCategory::TaskDone, true), (NotificationCategory::ThreadDone, false)])),
            device_overrides: Some(BTreeMap::from([(DeviceId::parse(DEV).unwrap(), Some(OverrideChoices { enabled: Some(false), ..Default::default() }))])),
            project_overrides: Some(BTreeMap::from([(ProjectId::parse(PRJ).unwrap(), Some(ProjectOverrideChoices::default()))])),
            ..Default::default()
        };
        let kept = apply_patch(None, &patch).unwrap().unwrap();
        assert!(kept.category_on(NotificationCategory::TaskDone));
        assert!(!kept.category_on(NotificationCategory::ThreadDone));
        assert!(kept.category_on(NotificationCategory::AgentPings));
        assert_eq!(kept.device_overrides.len(), 1);
        assert!(kept.project_overrides.is_empty(), "an empty override is not kept");
        // Back to the defaults: nothing kept.
        let undo = MemberSetNotificationPrefs {
            categories: Some(BTreeMap::from([(NotificationCategory::TaskDone, false), (NotificationCategory::ThreadDone, true)])),
            device_overrides: Some(BTreeMap::from([(DeviceId::parse(DEV).unwrap(), None)])),
            ..Default::default()
        };
        assert_eq!(apply_patch(Some(&kept), &undo).unwrap(), None);
    }

    /// The assistant's In-app chat is Home's alone: a project's override of
    /// it is refused, and nothing of the patch is kept; one a row already
    /// keeps still reads.
    #[test]
    fn a_project_never_overrides_the_assistants_chat() {
        let held = apply_patch(None, &MemberSetNotificationPrefs { categories: Some(BTreeMap::from([(NotificationCategory::TaskDone, true)])), ..Default::default() }).unwrap().unwrap();
        let sent: MemberSetNotificationPrefs = serde_json::from_value(json!({
            "enabled": false,
            "project_overrides": { PRJ: { "categories": { "agent_pings": false, "in_app_assistant": false } } }
        }))
        .expect("it reads: it is refused as it is applied");
        let refused = apply_patch(Some(&held), &sent).unwrap_err();
        assert!(refused.contains("in_app_assistant"), "{refused}");
        // Let go of: refused all the same.
        let off: MemberSetNotificationPrefs = serde_json::from_value(json!({ "project_overrides": { PRJ: { "categories": { "in_app_assistant": true } } } })).unwrap();
        assert!(apply_patch(Some(&held), &off).is_err());
        // A project's other choices are kept as ever.
        let fine: MemberSetNotificationPrefs = serde_json::from_value(json!({ "project_overrides": { PRJ: { "categories": { "agent_pings": false } } } })).unwrap();
        assert_eq!(apply_patch(Some(&held), &fine).unwrap().unwrap().project_overrides.len(), 1);
        // Kept by an earlier build: still read.
        let kept: MemberNotificationPrefs = serde_json::from_value(json!({ "project_overrides": { PRJ: { "categories": { "in_app_assistant": false } } } })).unwrap();
        assert_eq!(kept.project_overrides.len(), 1);
    }

    #[test]
    fn quiet_hours_are_checked_and_cross_midnight() {
        let night = QuietHours { enabled: true, start_minute: 22 * 60, end_minute: 7 * 60, timezone: Some(" Asia/Dubai ".into()), allow_blocking_asks: false, allow_in_app_assistant: false };
        let kept = apply_patch(None, &MemberSetNotificationPrefs { quiet_hours: Some(night.clone()), ..Default::default() }).unwrap().unwrap();
        assert_eq!(kept.quiet_hours.as_ref().unwrap().timezone.as_deref(), Some("Asia/Dubai"));
        assert!(night.covers(23 * 60));
        assert!(night.covers(3 * 60));
        assert!(!night.covers(12 * 60));
        assert!(!night.covers(7 * 60), "the end is not quiet");
        let day = QuietHours { start_minute: 9 * 60, end_minute: 17 * 60, ..night.clone() };
        assert!(day.covers(9 * 60) && !day.covers(17 * 60) && !day.covers(8 * 60));
        assert!(QuietHours { start_minute: 5, end_minute: 5, ..night.clone() }.covers(1000), "equal ends: all day");
        assert!(!QuietHours { enabled: false, ..night.clone() }.covers(23 * 60));
        assert!(apply_patch(None, &MemberSetNotificationPrefs { quiet_hours: Some(QuietHours { start_minute: 1440, ..night.clone() }), ..Default::default() }).is_err());
        assert!(apply_patch(None, &MemberSetNotificationPrefs { quiet_hours: Some(QuietHours { timezone: Some("Asia/\u{7}".into()), ..night.clone() }), ..Default::default() }).is_err());
        // Turned off: let go.
        let off = apply_patch(Some(&kept), &MemberSetNotificationPrefs { quiet_hours: Some(QuietHours { enabled: false, ..night }), ..Default::default() }).unwrap();
        assert_eq!(off, None);
    }

    /// A row a later release wrote reads with what this build does not know
    /// dropped; what a member sends stays strict.
    #[test]
    fn kept_prefs_tolerate_a_later_release() {
        let kept: MemberNotificationPrefs = serde_json::from_value(json!({
            "categories": { "task_done": true, "calendar_events": true, "thread_done": "loud" },
            "device_overrides": { DEV: { "enabled": false, "categories": { "later": true } }, "not-an-id": { "enabled": false } },
            "project_overrides": { PRJ: { "categories": { "agent_pings": false } } },
            "later_field": 3
        }))
        .unwrap();
        assert_eq!(kept.categories, BTreeMap::from([(NotificationCategory::TaskDone, true)]));
        assert_eq!(kept.device_overrides.len(), 1);
        assert!(kept.device_overrides.values().next().unwrap().categories.is_empty());
        assert!(kept.enabled && kept.suppress_when_focused_elsewhere);
        assert!(serde_json::from_value::<MemberSetNotificationPrefs>(json!({ "categories": { "calendar_events": true } })).is_err());
        // Inside an override too: a typo is refused, never dropped.
        assert!(serde_json::from_value::<MemberSetNotificationPrefs>(json!({ "device_overrides": { DEV: { "categories": { "thread_dnoe": false } } } })).is_err());
        assert!(serde_json::from_value::<MemberSetNotificationPrefs>(json!({ "project_overrides": { PRJ: { "enabeld": false } } })).is_err());
    }

    #[test]
    fn apns_development_reads_as_sandbox_and_is_written_as_it() {
        assert_eq!(serde_json::from_value::<PushEnvironment>(json!("development")).unwrap(), PushEnvironment::Sandbox);
        assert_eq!(serde_json::to_value(PushEnvironment::Sandbox).unwrap(), json!("sandbox"));
        assert_eq!(PushEnvironment::parse("development"), Some(PushEnvironment::Sandbox));
        assert_eq!(PushEnvironment::parse("staging"), None);
    }

    #[test]
    fn a_registration_without_an_environment_reads_as_none() {
        let register: RegisterPush = serde_json::from_value(json!({ "provider": "fcm", "environment": null, "device_token": "t".repeat(40), "push_public_key": "k".repeat(43) })).unwrap();
        assert_eq!(register.environment, None);
        let left_out: RegisterPush = serde_json::from_value(json!({ "provider": "fcm", "device_token": "t".repeat(40), "push_public_key": "k".repeat(43) })).unwrap();
        assert_eq!(left_out.environment, None);
    }

    #[test]
    fn a_push_secret_never_prints() {
        let register = RegisterPush {
            provider: PushProvider::Apns,
            environment: Some(PushEnvironment::Sandbox),
            device_token: PushSecret("ab".repeat(32)),
            push_public_key: PushSecret("k".repeat(43)),
            topic: None,
        };
        let shown = format!("{register:?}");
        assert!(!shown.contains("abab") && !shown.contains("kkkk"), "{shown}");
        let wire = serde_json::to_value(&register).unwrap();
        assert_eq!(wire["device_token"], json!("ab".repeat(32)));
        assert_eq!(serde_json::from_value::<RegisterPush>(wire).unwrap(), register);
    }

    #[test]
    fn a_notification_reads_as_pill_push_v1() {
        let payload = json!({
            "v": 1, "id": "ntf_1", "kind": "inbox_ask_blocking", "title": "Short title", "body": "Decrypted preview",
            "project_id": PRJ, "project_name": "pill", "deep_link": "pill://inbox/ask_01JD0000000000000000000004",
            "collapse_id": "ask:ask_01JD0000000000000000000004", "badge": 3, "sound": "default",
            "quick_approve": { "ask_id": "ask_01JD0000000000000000000004", "approve_label": "Approve", "decline_label": "Decline", "approve_value": "yes", "decline_value": "no" }
        });
        let read: ClientNotification = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), payload);
    }

    /// The assistant's In-app message carries a lock-screen reply; one of
    /// an older hub (none) reads as before.
    #[test]
    fn an_in_app_notification_carries_its_quick_reply() {
        let payload = json!({
            "v": 1, "id": "ntf_2", "kind": "in_app_assistant", "title": "Robin", "body": "Your table is booked",
            "deep_link": "pill://thread/thr_01JD0000000000000000000003", "collapse_id": "in_app:thr_01JD0000000000000000000003", "badge": 2, "sound": "subtle",
            "quick_reply": { "channel": "In-app", "reply_label": "Reply", "placeholder": "Message Robin" }
        });
        let read: ClientNotification = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(read.quick_reply.as_ref().map(|q| q.channel.as_str()), Some("In-app"));
        assert_eq!(serde_json::to_value(&read).unwrap(), payload);
        let older: ClientNotification = serde_json::from_value(json!({ "v": 1, "id": "ntf_3", "kind": "thread_done" })).unwrap();
        assert_eq!(older.quick_reply, None);
        assert!(serde_json::to_value(&older).unwrap().get("quick_reply").is_none());
    }

    #[test]
    fn the_new_choices_read_and_write_as_the_spec_names_them() {
        assert_eq!(serde_json::to_value(BadgeSource::InboxAndAssistant).unwrap(), json!("inbox_and_assistant"));
        assert_eq!(serde_json::to_value(BadgeSource::AssistantOnly).unwrap(), json!("assistant_only"));
        assert_eq!(serde_json::to_value(BadgeSource::InboxOnly).unwrap(), json!("inbox_only"));
        assert_eq!(serde_json::to_value(PreviewPrivacy::Full).unwrap(), json!("full"));
        assert_eq!(serde_json::to_value(PreviewPrivacy::Private).unwrap(), json!("private"));
        assert_eq!(serde_json::to_value(DevicePreset::Messaging).unwrap(), json!("messaging"));
        let sounds: Vec<(Value, &str)> = [NotificationSound::Default, NotificationSound::Subtle, NotificationSound::Silent].iter().map(|s| (serde_json::to_value(s).unwrap(), s.wire())).collect();
        assert_eq!(sounds, vec![(json!("default"), "default"), (json!("subtle"), "subtle"), (json!("silent"), "none")]);
        assert_eq!(BadgeSource::default(), BadgeSource::InboxAndAssistant);
        assert_eq!(PreviewPrivacy::default(), PreviewPrivacy::Full);
        assert_eq!(NotificationSound::default(), NotificationSound::Default);
    }

    #[test]
    fn a_badge_counts_what_its_source_says() {
        assert_eq!(BadgeSource::InboxAndAssistant.badge(2, 3), 5);
        assert_eq!(BadgeSource::AssistantOnly.badge(2, 3), 3);
        assert_eq!(BadgeSource::InboxOnly.badge(2, 3), 2);
        assert_eq!(BadgeSource::InboxAndAssistant.badge(u32::MAX, 3), u32::MAX, "never wraps");
    }

    /// The defaults keep nothing new: an older row writes as before, and
    /// each new choice is kept only once it is not its default.
    #[test]
    fn the_new_choices_keep_nothing_at_their_defaults() {
        assert_eq!(serde_json::to_value(MemberNotificationPrefs::default()).unwrap(), json!({ "enabled": true, "suppress_when_focused_elsewhere": true }));
        let quiet = QuietHours { enabled: true, start_minute: 0, end_minute: 60, timezone: None, allow_blocking_asks: false, allow_in_app_assistant: false };
        assert!(serde_json::to_value(&quiet).unwrap().get("allow_in_app_assistant").is_none());
        let older: QuietHours = serde_json::from_value(json!({ "start_minute": 0, "end_minute": 60, "allow_blocking_asks": true })).unwrap();
        assert!(older.allow_blocking_asks && !older.allow_in_app_assistant);
        let patch = MemberSetNotificationPrefs {
            badge_source: Some(BadgeSource::AssistantOnly),
            preview_privacy: Some(PreviewPrivacy::Private),
            sound: Some(NotificationSound::Subtle),
            category_sounds: Some(BTreeMap::from([(NotificationCategory::InAppAssistant, Some(NotificationSound::Silent))])),
            quiet_hours: Some(QuietHours { allow_in_app_assistant: true, ..quiet.clone() }),
            ..Default::default()
        };
        let kept = apply_patch(None, &patch).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(&kept).unwrap(),
            json!({
                "enabled": true, "suppress_when_focused_elsewhere": true,
                "quiet_hours": { "enabled": true, "start_minute": 0, "end_minute": 60, "allow_blocking_asks": false, "allow_in_app_assistant": true },
                "badge_source": "assistant_only", "preview_privacy": "private", "sound": "subtle", "category_sounds": { "in_app_assistant": "silent" }
            })
        );
        // Each back to its default, the sound let go by `null`: nothing kept.
        let undo = MemberSetNotificationPrefs {
            badge_source: Some(BadgeSource::InboxAndAssistant),
            preview_privacy: Some(PreviewPrivacy::Full),
            sound: Some(NotificationSound::Default),
            category_sounds: Some(BTreeMap::from([(NotificationCategory::InAppAssistant, None)])),
            quiet_hours: Some(QuietHours { enabled: false, ..quiet }),
            ..Default::default()
        };
        assert_eq!(apply_patch(Some(&kept), &undo).unwrap(), None);
        assert!(!patch.is_empty() && MemberSetNotificationPrefs::default().is_empty());
    }

    /// A device's choices are over the member's; the nearest sound says.
    #[test]
    fn a_devices_choices_are_over_the_members() {
        let dev = DeviceId::parse(DEV).unwrap();
        let other = DeviceId::parse("dev_01JD0000000000000000000016").unwrap();
        let patch = MemberSetNotificationPrefs {
            badge_source: Some(BadgeSource::InboxOnly),
            sound: Some(NotificationSound::Silent),
            category_sounds: Some(BTreeMap::from([(NotificationCategory::TaskDone, Some(NotificationSound::Subtle))])),
            device_overrides: Some(BTreeMap::from([(
                dev.clone(),
                Some(OverrideChoices {
                    badge_source: Some(BadgeSource::AssistantOnly),
                    preview_privacy: Some(PreviewPrivacy::Private),
                    sound: Some(NotificationSound::Default),
                    category_sounds: BTreeMap::from([(NotificationCategory::InAppAssistant, NotificationSound::Subtle)]),
                    ..Default::default()
                }),
            )])),
            ..Default::default()
        };
        let kept = apply_patch(None, &patch).unwrap().unwrap();
        assert_eq!(kept.badge_source_for(Some(&dev)), BadgeSource::AssistantOnly);
        assert_eq!(kept.badge_source_for(Some(&other)), BadgeSource::InboxOnly);
        assert_eq!(kept.badge_source_for(None), BadgeSource::InboxOnly);
        assert_eq!(kept.preview_privacy_for(Some(&dev)), PreviewPrivacy::Private);
        assert_eq!(kept.preview_privacy_for(Some(&other)), PreviewPrivacy::Full);
        // The device's for the category, then the device's own, then the
        // member's for the category, then the member's own.
        assert_eq!(kept.sound_for(Some(&dev), NotificationCategory::InAppAssistant), NotificationSound::Subtle);
        assert_eq!(kept.sound_for(Some(&dev), NotificationCategory::TaskDone), NotificationSound::Default);
        assert_eq!(kept.sound_for(Some(&other), NotificationCategory::TaskDone), NotificationSound::Subtle);
        assert_eq!(kept.sound_for(Some(&other), NotificationCategory::AgentPings), NotificationSound::Silent);
        // A device whose only choice is its badge is still kept.
        let badge_only = apply_patch(None, &MemberSetNotificationPrefs { device_overrides: Some(BTreeMap::from([(other.clone(), Some(OverrideChoices { badge_source: Some(BadgeSource::AssistantOnly), ..Default::default() }))])), ..Default::default() }).unwrap().unwrap();
        assert_eq!(badge_only.badge_source_for(Some(&other)), BadgeSource::AssistantOnly);
        // A project's choices are its switches alone: anything else is refused.
        for sent in [json!({ "badge_source": "assistant_only" }), json!({ "sound": "silent" }), json!({ "preview_privacy": "private" }), json!({ "category_sounds": {} })] {
            assert!(serde_json::from_value::<MemberSetNotificationPrefs>(json!({ "project_overrides": { PRJ: sent.clone() } })).is_err(), "{sent}");
        }
    }

    /// The app's own word of a new release: on until turned off, kept only
    /// then, and apart from the push category and the master switch.
    #[test]
    fn updates_in_app_is_on_by_default_and_apart_from_the_push() {
        let set = |held: Option<&MemberNotificationPrefs>, on| apply_patch(held, &MemberSetNotificationPrefs { updates_in_app: Some(on), ..Default::default() }).unwrap();
        assert!(MemberNotificationPrefs::default().updates_in_app);
        assert!(!MemberSetNotificationPrefs { updates_in_app: Some(true), ..Default::default() }.is_empty());
        assert_eq!(set(None, true), None, "the default keeps nothing");
        let off = set(None, false).unwrap();
        assert_eq!(serde_json::to_value(&off).unwrap(), json!({ "enabled": true, "suppress_when_focused_elsewhere": true, "updates_in_app": false }));
        assert!(off.enabled && !off.category_on(NotificationCategory::Updates));
        assert_eq!(set(Some(&off), true), None);
        let pushed = apply_patch(Some(&off), &MemberSetNotificationPrefs { categories: Some(BTreeMap::from([(NotificationCategory::Updates, true)])), ..Default::default() }).unwrap().unwrap();
        assert!(pushed.category_on(NotificationCategory::Updates) && !pushed.updates_in_app);
    }

    #[test]
    fn updates_are_the_workspaces_never_a_projects_choice() {
        let patch: MemberSetNotificationPrefs = serde_json::from_value(json!({ "project_overrides": { PRJ: { "categories": { "updates": true } } } })).unwrap();
        assert_eq!(apply_patch(None, &patch).unwrap_err(), "updates is the workspace's alone: never a project's choice");
        let device: MemberSetNotificationPrefs = serde_json::from_value(json!({ "device_overrides": { DEV: { "categories": { "updates": true } } } })).unwrap();
        assert!(apply_patch(None, &device).unwrap().is_some(), "a device chooses it");
    }

    #[test]
    fn a_devices_presets_are_whole_choices() {
        assert_eq!(DevicePreset::Default.choices(), None);
        let messaging = DevicePreset::Messaging.choices().unwrap();
        assert_eq!(messaging.enabled, Some(true));
        assert_eq!(messaging.badge_source, Some(BadgeSource::AssistantOnly));
        let on: Vec<NotificationCategory> = messaging.categories.iter().filter(|(_, on)| **on).map(|(c, _)| *c).collect();
        assert_eq!(on, [NotificationCategory::InAppAssistant]);
        assert_eq!(messaging.categories.len(), NotificationCategory::ALL.len(), "every other category off on that device");
        let quiet = DevicePreset::Quiet.choices().unwrap();
        let on: Vec<NotificationCategory> = quiet.categories.iter().filter(|(_, on)| **on).map(|(c, _)| *c).collect();
        assert_eq!(on, [NotificationCategory::InboxAsksBlocking, NotificationCategory::InAppAssistant]);
        assert_eq!(quiet.sound, Some(NotificationSound::Subtle));
        // Sent as a device's choices, each is taken strictly and kept.
        let dev = DeviceId::parse(DEV).unwrap();
        let sent = json!({ "device_overrides": { DEV: serde_json::to_value(&messaging).unwrap() } });
        let patch: MemberSetNotificationPrefs = serde_json::from_value(sent).unwrap();
        let kept = apply_patch(None, &patch).unwrap().unwrap();
        assert_eq!(kept.badge_source_for(Some(&dev)), BadgeSource::AssistantOnly);
        let back = apply_patch(Some(&kept), &MemberSetNotificationPrefs { device_overrides: Some(BTreeMap::from([(dev, DevicePreset::Default.choices())])), ..Default::default() }).unwrap();
        assert_eq!(back, None, "Default lets the device's choices go");
    }

    /// What a later release wrote of the new choices reads as the default
    /// (or left out) here; what a member sends stays strict.
    #[test]
    fn the_new_choices_tolerate_a_later_release() {
        let kept: MemberNotificationPrefs = serde_json::from_value(json!({
            "badge_source": "everything", "preview_privacy": "blurred", "sound": "chime",
            "category_sounds": { "in_app_assistant": "subtle", "task_done": "chime", "calendar": "silent" },
            "device_overrides": { DEV: { "badge_source": "everything", "preview_privacy": "private", "sound": 3, "category_sounds": { "in_app_assistant": "loud" } } }
        }))
        .unwrap();
        assert_eq!((kept.badge_source, kept.preview_privacy, kept.sound), (BadgeSource::InboxAndAssistant, PreviewPrivacy::Full, NotificationSound::Default));
        assert_eq!(kept.category_sounds, BTreeMap::from([(NotificationCategory::InAppAssistant, NotificationSound::Subtle)]));
        let device = kept.device_overrides.values().next().unwrap();
        assert_eq!((device.badge_source, device.preview_privacy, device.sound), (None, Some(PreviewPrivacy::Private), None));
        assert!(device.category_sounds.is_empty());
        // `null` reads as left out.
        let nulls: MemberNotificationPrefs = serde_json::from_value(json!({ "badge_source": null, "device_overrides": { DEV: { "badge_source": null } } })).unwrap();
        assert_eq!(nulls.badge_source, BadgeSource::InboxAndAssistant);
        for sent in [
            json!({ "badge_source": "everything" }),
            json!({ "sound": "chime" }),
            json!({ "category_sounds": { "calendar": "silent" } }),
            json!({ "device_overrides": { DEV: { "preview_privacy": "blurred" } } }),
            json!({ "device_overrides": { DEV: { "badge_sorce": "assistant_only" } } }),
        ] {
            assert!(serde_json::from_value::<MemberSetNotificationPrefs>(sent.clone()).is_err(), "{sent}");
        }
    }
}
