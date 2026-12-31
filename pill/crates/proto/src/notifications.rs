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

/// The feature that says a hub keeps in-app and push apart (`in_app` and
/// `push` in [`MemberSetNotificationPrefs`] and in a device's
/// [`OverrideChoices`]). A hub that did not say so drops the member's and
/// refuses a device's, so a client sends neither to one: it writes the
/// `categories` both ways share and `device.set_push_meta` instead. What the
/// hub's track offers is said apart, as `feat:notification_channels`.
pub const NOTIFICATION_CHANNELS_FEATURE: &str = "notification_channels_v1";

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

    /// Whether it is on for `channel` when the member chose nothing: a
    /// push as [`NotificationCategory::on_by_default`] says; in the app,
    /// calmer, blocking asks and agent pings alone (the rest opt-in).
    pub fn on_by_default_for(self, channel: NotificationChannel) -> bool {
        match channel {
            NotificationChannel::Push => self.on_by_default(),
            NotificationChannel::InApp => matches!(self, NotificationCategory::InboxAsksBlocking | NotificationCategory::AgentPings),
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

/// How a notification reaches a device: `in_app` (a toast on a screen in
/// use) or `push` (the system's own: a lock-screen push on a phone or a
/// tablet, a desktop's or a browser's notification while it is not in use).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationChannel {
    InApp,
    Push,
}

impl NotificationChannel {
    pub const ALL: [NotificationChannel; 2] = [NotificationChannel::InApp, NotificationChannel::Push];

    pub fn as_str(self) -> &'static str {
        match self {
            NotificationChannel::InApp => "in_app",
            NotificationChannel::Push => "push",
        }
    }
}

/// One channel's choices ([`NotificationChannel`]), for the member or a
/// device: its switch and its categories, over the shared ones.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelNotificationPrefs {
    /// Off: nothing comes this way. None: as the member's (else on).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_option")]
    pub enabled: Option<bool>,
    /// Categories this channel takes or not, over the shared ones.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "tolerant_categories")]
    pub categories: BTreeMap<NotificationCategory, bool>,
}

impl ChannelNotificationPrefs {
    pub fn is_empty(&self) -> bool {
        self.enabled.is_none() && self.categories.is_empty()
    }
}

// A change to one channel's choices, as a member sends it: strict. A field
// left out stays as it was; `null` lets it go (inherits again); categories
// merged in, `null` letting one go. (Said here, not in the schema: every
// agent's tool list carries it.)
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChannelOverrideChoices {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub enabled: Option<Option<bool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<BTreeMap<NotificationCategory, Option<bool>>>,
}

impl ChannelOverrideChoices {
    /// `self` applied over `held`: none when nothing is left.
    fn applied(&self, held: Option<&ChannelNotificationPrefs>) -> Option<ChannelNotificationPrefs> {
        let mut out = held.cloned().unwrap_or_default();
        if let Some(enabled) = self.enabled {
            out.enabled = enabled;
        }
        for (category, on) in self.categories.iter().flatten() {
            match on {
                Some(on) => {
                    out.categories.insert(*category, *on);
                }
                None => {
                    out.categories.remove(category);
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

/// A channel's block in a patch: left out, as it was; `null`, let go;
/// else applied over what is kept.
fn patched_channel(held: Option<&ChannelNotificationPrefs>, patch: &Option<Option<ChannelOverrideChoices>>) -> Option<ChannelNotificationPrefs> {
    match patch {
        None => held.cloned(),
        Some(None) => None,
        Some(Some(choices)) => choices.applied(held),
    }
}

/// The `kind` of a notification that takes another off the member's
/// devices: an ask answered, a notice dismissed.
pub const DISMISS_KIND: &str = "dismiss";

/// What the app's badge counts.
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

/// On a lock screen: `private` hides the words.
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

// A notification's sound. (Said here, not in the schema, which repeats it
// for every category.)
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

/// In minutes after midnight.
///
/// When notifications keep quiet: from `start_minute` to `end_minute`, in
/// `timezone` (else the workspace's). Across midnight when the end is
/// before the start. Equal start and end: all day.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QuietHours {
    #[serde(default = "yes")]
    pub enabled: bool,
    pub start_minute: u16,
    pub end_minute: u16,
    /// IANA; default: the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    // Blocking asks still come through.
    #[serde(default)]
    pub allow_blocking_asks: bool,
    // The assistant's In-app messages still come through.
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
    /// This device's in-app toasts, over the member's.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_option")]
    pub in_app: Option<ChannelNotificationPrefs>,
    /// This device's pushes (the system's own notifications), over the
    /// member's.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_option")]
    pub push: Option<ChannelNotificationPrefs>,
}

impl DeviceNotificationPrefs {
    pub fn is_empty(&self) -> bool {
        self.enabled.is_none()
            && self.categories.is_empty()
            && self.badge_source.is_none()
            && self.preview_privacy.is_none()
            && self.sound.is_none()
            && self.category_sounds.is_empty()
            && self.in_app.is_none()
            && self.push.is_none()
    }

    /// This device's choices for `channel`, if any.
    pub fn channel(&self, channel: NotificationChannel) -> Option<&ChannelNotificationPrefs> {
        match channel {
            NotificationChannel::InApp => self.in_app.as_ref(),
            NotificationChannel::Push => self.push.as_ref(),
        }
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
    /// In-app toasts on every device that chose nothing.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_option")]
    pub in_app: Option<ChannelNotificationPrefs>,
    /// Pushes (the system's own notifications) on every device that chose
    /// nothing.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_option")]
    pub push: Option<ChannelNotificationPrefs>,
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
            in_app: None,
            push: None,
        }
    }
}

impl MemberNotificationPrefs {
    /// Whether the member's own switch for `category` is on (no override),
    /// as a push has it.
    pub fn category_on(&self, category: NotificationCategory) -> bool {
        self.category_on_for(None, None, NotificationChannel::Push, category)
    }

    /// The member's own choices for `channel`, if any.
    pub fn channel(&self, channel: NotificationChannel) -> Option<&ChannelNotificationPrefs> {
        match channel {
            NotificationChannel::InApp => self.in_app.as_ref(),
            NotificationChannel::Push => self.push.as_ref(),
        }
    }

    /// These with no way's own choices, the member's or a device's: what a
    /// hub that does not tune in-app and push apart weighs.
    pub fn without_channels(mut self) -> MemberNotificationPrefs {
        (self.in_app, self.push) = (None, None);
        for device in self.device_overrides.values_mut() {
            (device.in_app, device.push) = (None, None);
        }
        self
    }

    /// Whether `channel` is on for `device`: the device's switch for it,
    /// else the member's, else on.
    pub fn channel_enabled_for(&self, device: Option<&DeviceId>, channel: NotificationChannel) -> bool {
        device
            .and_then(|d| self.device_overrides.get(d))
            .and_then(|o| o.channel(channel))
            .and_then(|c| c.enabled)
            .or_else(|| self.channel(channel).and_then(|c| c.enabled))
            .unwrap_or(true)
    }

    /// Whether `category` is on for `channel` on `device`, of `project`:
    /// the nearest choice says, in this order: the device's for the
    /// channel, the device's, the project's, the member's for the channel,
    /// the member's, the channel's default
    /// ([`NotificationCategory::on_by_default_for`]).
    pub fn category_on_for(&self, device: Option<&DeviceId>, project: Option<&ProjectId>, channel: NotificationChannel, category: NotificationCategory) -> bool {
        let device_override = device.and_then(|d| self.device_overrides.get(d));
        let project_override = project.and_then(|p| self.project_overrides.get(p));
        device_override
            .and_then(|o| o.channel(channel))
            .and_then(|c| c.categories.get(&category).copied())
            .or_else(|| device_override.and_then(|o| o.categories.get(&category).copied()))
            .or_else(|| project_override.and_then(|o| o.categories.get(&category).copied()))
            .or_else(|| self.channel(channel).and_then(|c| c.categories.get(&category).copied()))
            .or_else(|| self.categories.get(&category).copied())
            .unwrap_or_else(|| category.on_by_default_for(channel))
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
    // The master switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Merged into what is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<BTreeMap<NotificationCategory, bool>>,
    /// Whole; `enabled: false` turns them off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<QuietHours>,
    // Quiet while another of his devices is in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppress_when_focused_elsewhere: Option<bool>,
    /// Each whole; `null` lets go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_overrides: Option<BTreeMap<DeviceId, Option<OverrideChoices>>>,
    /// Each whole; `null` lets go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_overrides: Option<BTreeMap<ProjectId, Option<ProjectOverrideChoices>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_source: Option<BadgeSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_privacy: Option<PreviewPrivacy>,
    /// For categories with none of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<NotificationSound>,
    /// Merged; `null` lets one go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_sounds: Option<BTreeMap<NotificationCategory, Option<NotificationSound>>>,
    // Whether the open app says a new release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates_in_app: Option<bool>,
    /// Toasts, over the shared (default: blocking asks, agent pings);
    /// `null` lets go.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub in_app: Option<Option<ChannelOverrideChoices>>,
    /// As `in_app`.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub push: Option<Option<ChannelOverrideChoices>>,
}

// One device's choices as a member sends them: strict, so a category
// this build does not know is refused, never dropped.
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
    // The device's in-app toasts and pushes apart, whole; `null`, none.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub in_app: Option<Option<ChannelOverrideChoices>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub push: Option<Option<ChannelOverrideChoices>>,
}

impl OverrideChoices {
    /// The device's choices it stands for, whole, as they are kept.
    fn kept(&self) -> DeviceNotificationPrefs {
        DeviceNotificationPrefs {
            enabled: self.enabled,
            categories: self.categories.clone(),
            badge_source: self.badge_source,
            preview_privacy: self.preview_privacy,
            sound: self.sound,
            category_sounds: self.category_sounds.clone(),
            in_app: patched_channel(None, &self.in_app),
            push: patched_channel(None, &self.push),
        }
    }
}

// One project's choices as a member sends them: its switches alone. What a
// badge counts, what a lock screen shows and a sound are a device's or the
// member's; strict as a device's.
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
    /// Off: the device is sent nothing, in the app or as a push.
    Off,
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
            DevicePreset::Off => Some(OverrideChoices { enabled: Some(false), ..OverrideChoices::default() }),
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
            && self.in_app.is_none()
            && self.push.is_none()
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
        // A shared switch reaches both ways: let go only where it is each
        // way's default (kept where a push's and the app's differ).
        for (category, on) in categories {
            if *on == category.on_by_default_for(NotificationChannel::Push) && *on == category.on_by_default_for(NotificationChannel::InApp) {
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
    out.in_app = patched_channel(out.in_app.as_ref(), &patch.in_app);
    out.push = patched_channel(out.push.as_ref(), &patch.push);
    if let Some(devices) = &patch.device_overrides {
        for (device, prefs) in devices {
            match prefs.as_ref().map(OverrideChoices::kept) {
                Some(kept) if !kept.is_empty() => {
                    out.device_overrides.insert(device.clone(), kept);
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
    /// How a live line is to show it ([`NotificationChannel`]): `in_app` to
    /// a screen in use, `push` (the system's own) to one that is not. None
    /// in a sealed push (`pill.push.v1`), always the system's own.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_option")]
    pub channel: Option<NotificationChannel>,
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

/// Notifications with this collapse id leave the member's devices; an empty
/// one names none, and only the badge is set.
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

    /// A shared switch reaches both ways: one on by default as a push but
    /// not in the app is kept, so it turns the app's on too; one each way's
    /// default is let go.
    #[test]
    fn a_shared_switch_is_kept_where_the_two_ways_defaults_differ() {
        let on = |c, v| MemberSetNotificationPrefs { categories: Some(BTreeMap::from([(c, v)])), ..Default::default() };
        let kept = apply_patch(None, &on(NotificationCategory::ThreadDone, true)).unwrap().expect("kept: off in the app by default");
        assert_eq!(kept.categories, BTreeMap::from([(NotificationCategory::ThreadDone, true)]));
        assert!(kept.category_on_for(None, None, NotificationChannel::InApp, NotificationCategory::ThreadDone));
        assert!(kept.category_on_for(None, None, NotificationChannel::Push, NotificationCategory::ThreadDone));
        assert!(!MemberNotificationPrefs::default().category_on_for(None, None, NotificationChannel::InApp, NotificationCategory::ThreadDone));
        // Off both ways by default: let go.
        assert_eq!(apply_patch(None, &on(NotificationCategory::TaskDone, false)).unwrap(), None);
        // On both ways by default: let go.
        assert_eq!(apply_patch(None, &on(NotificationCategory::InboxAsksBlocking, true)).unwrap(), None);
        assert_eq!(apply_patch(Some(&kept), &on(NotificationCategory::TaskDone, false)).unwrap(), Some(kept));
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
            categories: Some(BTreeMap::from([(NotificationCategory::TaskDone, true), (NotificationCategory::InboxAsksBlocking, false)])),
            device_overrides: Some(BTreeMap::from([(DeviceId::parse(DEV).unwrap(), Some(OverrideChoices { enabled: Some(false), ..Default::default() }))])),
            project_overrides: Some(BTreeMap::from([(ProjectId::parse(PRJ).unwrap(), Some(ProjectOverrideChoices::default()))])),
            ..Default::default()
        };
        let kept = apply_patch(None, &patch).unwrap().unwrap();
        assert!(kept.category_on(NotificationCategory::TaskDone));
        assert!(!kept.category_on(NotificationCategory::InboxAsksBlocking));
        assert!(kept.category_on(NotificationCategory::AgentPings));
        assert_eq!(kept.device_overrides.len(), 1);
        assert!(kept.project_overrides.is_empty(), "an empty override is not kept");
        // Back to the defaults: nothing kept.
        let undo = MemberSetNotificationPrefs {
            categories: Some(BTreeMap::from([(NotificationCategory::TaskDone, false), (NotificationCategory::InboxAsksBlocking, true)])),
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

    // ------------------------------------------------- in-app and push apart

    const IPAD: &str = "dev_01JD0000000000000000000016";

    #[test]
    fn channels_read_and_write_as_the_spec_names_them() {
        assert_eq!(serde_json::to_value(NotificationChannel::InApp).unwrap(), json!("in_app"));
        assert_eq!(serde_json::to_value(NotificationChannel::Push).unwrap(), json!("push"));
        for c in NotificationChannel::ALL {
            assert_eq!(serde_json::to_value(c).unwrap(), json!(c.as_str()));
        }
        assert_eq!(serde_json::to_value(DevicePreset::Off).unwrap(), json!("off"));
    }

    #[test]
    fn in_app_is_calmer_than_push_by_default() {
        for c in NotificationCategory::ALL {
            assert_eq!(c.on_by_default_for(NotificationChannel::Push), c.on_by_default(), "{c:?}: a push as before");
        }
        let in_app: Vec<NotificationCategory> = NotificationCategory::ALL.into_iter().filter(|c| c.on_by_default_for(NotificationChannel::InApp)).collect();
        assert_eq!(in_app, [NotificationCategory::InboxAsksBlocking, NotificationCategory::AgentPings]);
        let prefs = MemberNotificationPrefs::default();
        for ch in NotificationChannel::ALL {
            assert!(prefs.channel_enabled_for(None, ch));
        }
        assert!(prefs.category_on(NotificationCategory::ThreadDone), "category_on is a push's");
    }

    /// Rows written before channels read as they did, and nothing new is
    /// written while no channel is chosen.
    #[test]
    fn old_rows_read_as_before_and_empty_channels_are_never_kept() {
        let old = json!({ "enabled": true, "categories": { "task_done": true }, "device_overrides": { DEV: { "enabled": false } } });
        let kept: MemberNotificationPrefs = serde_json::from_value(old.clone()).unwrap();
        assert_eq!((kept.in_app.as_ref(), kept.push.as_ref()), (None, None));
        assert_eq!(kept.device_overrides.values().next().unwrap().in_app, None);
        let written = serde_json::to_value(&kept).unwrap();
        assert!(written.get("in_app").is_none() && written.get("push").is_none(), "{written}");
        // A block emptied by a patch goes.
        let patch: MemberSetNotificationPrefs = serde_json::from_value(json!({ "in_app": { "enabled": false } })).unwrap();
        let on = apply_patch(Some(&kept), &patch).unwrap().unwrap();
        assert_eq!(on.in_app, Some(ChannelNotificationPrefs { enabled: Some(false), categories: BTreeMap::new() }));
        let patch: MemberSetNotificationPrefs = serde_json::from_value(json!({ "in_app": { "enabled": null } })).unwrap();
        assert_eq!(patch.in_app, Some(Some(ChannelOverrideChoices { enabled: Some(None), categories: None })));
        let off = apply_patch(Some(&on), &patch).unwrap().unwrap();
        assert_eq!(off.in_app, None, "emptied, let go");
        assert_eq!(off, kept);
        // `null` lets the whole block go; left out keeps it.
        let both: MemberSetNotificationPrefs = serde_json::from_value(json!({ "push": { "categories": { "inbox_asks_nonblocking": true } } })).unwrap();
        let both = apply_patch(Some(&on), &both).unwrap().unwrap();
        assert!(both.in_app.is_some() && both.push.is_some());
        let gone: MemberSetNotificationPrefs = serde_json::from_value(json!({ "push": null })).unwrap();
        assert_eq!(gone.push, Some(None));
        let gone = apply_patch(Some(&both), &gone).unwrap().unwrap();
        assert_eq!((gone.in_app.is_some(), gone.push.is_none()), (true, true));
        // A later release's words in a kept block are dropped, never failing the row.
        let later: MemberNotificationPrefs = serde_json::from_value(json!({ "in_app": { "enabled": "maybe", "categories": { "calendar": true, "task_done": true }, "style": "banner" }, "push": 7 })).unwrap();
        assert_eq!(later.in_app, Some(ChannelNotificationPrefs { enabled: None, categories: BTreeMap::from([(NotificationCategory::TaskDone, true)]) }));
        assert_eq!(later.push, None);
    }

    #[test]
    fn a_members_channel_choices_stay_strict() {
        for sent in [
            json!({ "in_app": { "enabld": false } }),
            json!({ "push": { "categories": { "calendar": true } } }),
            json!({ "push": { "categories": { "task_done": "yes" } } }),
            json!({ "device_overrides": { DEV: { "in_app": { "style": "banner" } } } }),
            json!({ "device_overrides": { DEV: { "pushes": { "enabled": false } } } }),
        ] {
            assert!(serde_json::from_value::<MemberSetNotificationPrefs>(sent.clone()).is_err(), "{sent}");
        }
    }

    /// The nearest choice says: the device's for the channel, the device's,
    /// the project's, the member's for the channel, the member's, the
    /// channel's default.
    #[test]
    fn the_nearest_channel_choice_wins() {
        use NotificationCategory::TaskDone as C;
        use NotificationChannel::{InApp, Push};
        let dev = DeviceId::parse(DEV).unwrap();
        let prj = ProjectId::parse(PRJ).unwrap();
        let set = |v: Value| apply_patch(None, &serde_json::from_value::<MemberSetNotificationPrefs>(v).unwrap()).unwrap().unwrap_or_default();
        let on = |p: &MemberNotificationPrefs, ch| p.category_on_for(Some(&dev), Some(&prj), ch, C);
        // 6. the channel's default.
        let p = MemberNotificationPrefs::default();
        assert!(!on(&p, InApp) && !on(&p, Push));
        assert!(p.category_on_for(None, None, Push, NotificationCategory::ThreadDone) && !p.category_on_for(None, None, InApp, NotificationCategory::ThreadDone));
        // 5. the member's shared.
        let p = set(json!({ "categories": { "task_done": true } }));
        assert!(on(&p, InApp) && on(&p, Push));
        // 4. the member's for the channel, over his shared.
        let p = set(json!({ "categories": { "task_done": true }, "in_app": { "categories": { "task_done": false } } }));
        assert!(!on(&p, InApp) && on(&p, Push));
        // 3. the project's, over the member's for the channel.
        let p = set(json!({ "in_app": { "categories": { "task_done": false } }, "project_overrides": { PRJ: { "categories": { "task_done": true } } } }));
        assert!(on(&p, InApp) && on(&p, Push));
        assert!(!p.category_on_for(Some(&dev), None, InApp, C), "another project: the member's for the channel");
        // 2. the device's shared, over the project's.
        let p = set(json!({ "project_overrides": { PRJ: { "categories": { "task_done": true } } }, "device_overrides": { DEV: { "categories": { "task_done": false } } } }));
        assert!(!on(&p, InApp) && !on(&p, Push));
        // 1. the device's for the channel, over everything.
        let p = set(json!({
            "categories": { "task_done": false },
            "push": { "categories": { "task_done": false } },
            "project_overrides": { PRJ: { "categories": { "task_done": false } } },
            "device_overrides": { DEV: { "categories": { "task_done": false }, "push": { "categories": { "task_done": true } } } }
        }));
        assert!(!on(&p, InApp) && on(&p, Push));
        // A channel's switch: the device's, else the member's, else on.
        let p = set(json!({ "in_app": { "enabled": false }, "device_overrides": { DEV: { "in_app": { "enabled": true }, "push": { "enabled": false } } } }));
        assert!(p.channel_enabled_for(Some(&dev), InApp) && !p.channel_enabled_for(Some(&dev), Push));
        assert!(!p.channel_enabled_for(None, InApp) && p.channel_enabled_for(None, Push));
    }

    /// The owner's own: in the app, blocking asks alone; pushed, blocking
    /// and non-blocking asks; the iPad, nothing.
    #[test]
    fn in_app_blocking_alone_push_every_ask_and_the_ipad_off() {
        use NotificationCategory::*;
        use NotificationChannel::{InApp, Push};
        let dev = DeviceId::parse(DEV).unwrap();
        let ipad = DeviceId::parse(IPAD).unwrap();
        let only = |on: &[NotificationCategory]| NotificationCategory::ALL.iter().map(|c| (c.as_str().to_owned(), json!(on.contains(c)))).collect::<serde_json::Map<_, _>>();
        let patch: MemberSetNotificationPrefs = serde_json::from_value(json!({
            "in_app": { "categories": only(&[InboxAsksBlocking]) },
            "push": { "categories": only(&[InboxAsksBlocking, InboxAsksNonBlocking]) },
            "device_overrides": { IPAD: serde_json::to_value(DevicePreset::Off.choices().unwrap()).unwrap() }
        }))
        .unwrap();
        let p = apply_patch(None, &patch).unwrap().unwrap();
        let on = |device: &DeviceId, ch| NotificationCategory::ALL.into_iter().filter(|c| p.channel_enabled_for(Some(device), ch) && p.category_on_for(Some(device), None, ch, *c)).collect::<Vec<_>>();
        assert_eq!(on(&dev, InApp), [InboxAsksBlocking]);
        assert_eq!(on(&dev, Push), [InboxAsksBlocking, InboxAsksNonBlocking]);
        assert_eq!(p.device_overrides[&ipad].enabled, Some(false), "the iPad: Off");
        assert_eq!(serde_json::to_value(&p.device_overrides[&ipad]).unwrap(), json!({ "enabled": false }));
    }

    #[test]
    fn a_devices_channels_are_kept_whole_and_off_is_a_preset() {
        let dev = DeviceId::parse(DEV).unwrap();
        let sent = json!({ "device_overrides": { DEV: { "badge_source": "inbox_only", "in_app": { "enabled": false }, "push": { "categories": { "task_done": true, "thread_done": null } } } } });
        let p = apply_patch(None, &serde_json::from_value(sent).unwrap()).unwrap().unwrap();
        let o = &p.device_overrides[&dev];
        assert_eq!(o.in_app, Some(ChannelNotificationPrefs { enabled: Some(false), categories: BTreeMap::new() }));
        assert_eq!(o.push, Some(ChannelNotificationPrefs { enabled: None, categories: BTreeMap::from([(NotificationCategory::TaskDone, true)]) }));
        // Whole: sent again without its channels, they go.
        let again = apply_patch(Some(&p), &serde_json::from_value(json!({ "device_overrides": { DEV: { "badge_source": "inbox_only" } } })).unwrap()).unwrap().unwrap();
        assert_eq!((again.device_overrides[&dev].in_app.as_ref(), again.device_overrides[&dev].push.as_ref()), (None, None));
        // Empty channel blocks alone keep nothing for the device.
        let empty = apply_patch(Some(&p), &serde_json::from_value(json!({ "device_overrides": { DEV: { "in_app": {}, "push": null } } })).unwrap()).unwrap();
        assert_eq!(empty, None);
        // Off: the device's switch off, every other choice of its let go.
        let off = apply_patch(Some(&p), &MemberSetNotificationPrefs { device_overrides: Some(BTreeMap::from([(dev.clone(), DevicePreset::Off.choices())])), ..Default::default() }).unwrap().unwrap();
        assert_eq!(off.device_overrides[&dev], DeviceNotificationPrefs { enabled: Some(false), ..Default::default() });
    }
}
