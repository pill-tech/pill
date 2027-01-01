//! A plugin's manifest, `pill-plugin.json`: who it is, what it can do,
//! what it needs to sign in, and what it may reach. Capabilities are
//! declared, never guessed: the host refuses what a plugin did not declare.
//!
//! The JSON Schema in `docs/plugins/pill-plugin.schema.json` describes the
//! same shape; [`Manifest::check`] adds what a schema cannot say (patterns
//! that compile, an icon that is an SVG in the package, names that are
//! unique).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The newest protocol version this host speaks. Spec 2 adds
/// conversations (1:1 and groups), media by reference (`fetch_media`),
/// `send` with an idempotency key, `status`, `membership` and `typing`
/// notifications, `backfill`, and the debounce defaults a plugin offers.
pub const SPEC: u32 = 2;
/// The oldest protocol version this host still speaks. A plugin's manifest
/// says the range it speaks (`spec` the newest, `min_version`..`max_version`);
/// the host picks the highest both speak and says it in `configure`.
pub const SPEC_MIN: u32 = 1;
/// What this host can do beyond its protocol version, offered to a plugin
/// that names the same in its manifest's `features`.
pub const FEATURES: &[&str] = &["voices", "pairing", "webhook"];
/// The manifest's file name in a package.
pub const FILE: &str = "pill-plugin.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// The newest protocol version the plugin speaks. A plugin from before
    /// ranges speaks only this one.
    pub spec: u32,
    /// The oldest protocol version the plugin speaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_version: Option<u32>,
    /// The newest protocol version the plugin speaks, where it says so
    /// apart from `spec`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_version: Option<u32>,
    /// What the plugin can do beyond its protocol version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// Reverse-DNS, e.g. `dev.pill.sendblue`.
    pub id: String,
    pub name: String,
    pub version: String,
    /// `channel` now; the same manifest will carry other kinds.
    pub kind: String,
    pub publisher: String,
    /// Only pill.dev's own. The host believes it only of the packages it
    /// ships, never of one installed from elsewhere.
    #[serde(default)]
    pub built_in: bool,
    /// An SVG file in the package.
    pub icon: String,
    /// Where a member signs up with the provider and finds the keys the
    /// plugin needs: an `https://` page, linked from setup. Every built-in
    /// plugin has one; every plugin should.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_url: Option<String>,
    /// One line beside the link: what to fetch from that page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_note: Option<String>,
    /// How the plugin's program is started, from the package's folder.
    pub run: Run,
    pub capabilities: Capabilities,
    /// What it needs to sign in. Values are always secret references.
    #[serde(default)]
    pub auth: Vec<AuthField>,
    /// Settings that are not secret, as a member fills them in.
    #[serde(default)]
    pub settings: Vec<Setting>,
    pub permissions: Permissions,
    /// One line on what the channel is, for a picker: at most 90 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The steps to get its keys, in order, each with what to copy or
    /// where to go.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup_steps: Vec<SetupStep>,
    /// Things worth knowing once it is set up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tips: Vec<PluginTip>,
    /// How a member claims the channel as theirs once it is set up, for a
    /// setup screen to show the right step. Left out: no claim step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing: Option<PairingMeta>,
}

/// How a channel is claimed by its member (`Manifest::pairing`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingMeta {
    /// One of [`PAIRING_MODES`]: `link_or_code` (a link to open, or a
    /// code to send), `code` (a phrase the member sends from their own
    /// account), `first_message` (any message from the member claims it),
    /// `none`.
    pub mode: String,
    /// One line telling the member what to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// The ways a channel may be claimed (`pairing.mode`).
pub const PAIRING_MODES: [&str; 5] = ["link_or_code", "code", "qr", "first_message", "none"];

impl PairingMeta {
    /// Whether the member must claim the channel before it is theirs: a
    /// link, a code or a QR shown by `pair_start`.
    pub fn required(&self) -> bool {
        matches!(self.mode.as_str(), "link_or_code" | "code" | "qr")
    }
}

/// The longest a manifest's `summary` is, in characters.
pub const SUMMARY_MOST: usize = 90;

/// One step of getting a plugin's keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupStep {
    pub text: String,
    /// Words to copy (a command to send a bot).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// Where to go: an `https://` page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Something worth knowing about a plugin once it is set up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginTip {
    pub title: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
}

/// Whether a plugin's `setup_url` is one a member may be sent to: an
/// `https://` address with a host.
pub use pill_proto::places::check_setup_url;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// A program: a path in the package (`./main.mjs`), a name found on
    /// the `PATH`, or for a built-in, a program shipped beside the host.
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    /// The kinds of address it uses, each with how to tell one.
    pub addresses: Vec<AddressKind>,
    /// Whom it can message. Spec 2 may leave it out and say
    /// `conversations` instead; see [`Capabilities::reaches`].
    #[serde(default)]
    pub audience: Audience,
    /// Spec 2: the kinds of conversation it carries. Empty: what
    /// `audience` says (`groups` carries both).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conversations: Vec<ConversationKind>,
    /// Spec 2: what works in each kind of conversation.
    #[serde(default, skip_serializing_if = "ConversationFeatures::is_empty")]
    pub features: ConversationFeatures,
    /// Spec 2: signals it sends the host, which the host may use as
    /// debounce triggers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emits: Vec<Signal>,
    /// Spec 2: its debounce defaults; the host owns the timer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debounce: Option<DebounceDefaults>,
    /// Spec 2: it answers `backfill` with what it missed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub backfill: bool,
    #[serde(default)]
    pub send: Vec<PartKind>,
    #[serde(default)]
    pub receive: Vec<PartKind>,
    /// Whether it can list voices for speech, set per contact or agent.
    #[serde(default)]
    pub voices: bool,
    /// How messages reach it, if they do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound: Option<Inbound>,
    /// It honours `configure`'s `check_only`: checked before it is saved,
    /// it starts no poller or stream, writes no state and sends nothing.
    /// Only a plugin that says so is ever started for a check.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_only: bool,
    /// The setting that picks the line it sends from (`from_number`), where
    /// its `health` lists the account's lines (`Health::lines`) for a setup
    /// screen to offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_setting: Option<String>,
    /// Spec 2: it answers `set_profile_photo`, setting (and clearing) the
    /// picture its line or bot shows from the assistant's picture.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub profile_photo: bool,
    #[serde(default)]
    pub limits: Limits,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddressKind {
    pub kind: Address,
    /// A regular expression a whole address of this kind matches.
    pub pattern: String,
    /// One that matches, for the conformance test and the docs.
    pub example: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Address {
    Phone,
    Email,
    Username,
    Handle,
    UserId,
    GroupId,
    /// A speaker or a room.
    Device,
}

impl Address {
    pub const ALL: [Address; 7] = [Address::Phone, Address::Email, Address::Username, Address::Handle, Address::UserId, Address::GroupId, Address::Device];

    pub fn as_str(self) -> &'static str {
        match self {
            Address::Phone => "phone",
            Address::Email => "email",
            Address::Username => "username",
            Address::Handle => "handle",
            Address::UserId => "user_id",
            Address::GroupId => "group_id",
            Address::Device => "device",
        }
    }
}

/// Whom it can message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// Only the member's own line: a speaker in his room, or a provider
    /// that cannot message others.
    SelfOnly,
    /// One-to-one with others too.
    #[default]
    Contacts,
    /// Groups too.
    Groups,
}

impl Audience {
    pub const ALL: [Audience; 3] = [Audience::SelfOnly, Audience::Contacts, Audience::Groups];

    pub fn as_str(self) -> &'static str {
        match self {
            Audience::SelfOnly => "self_only",
            Audience::Contacts => "contacts",
            Audience::Groups => "groups",
        }
    }
}

/// A kind of conversation (spec 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationKind {
    Direct,
    Group,
}

impl ConversationKind {
    pub const ALL: [ConversationKind; 2] = [ConversationKind::Direct, ConversationKind::Group];

    pub fn as_str(self) -> &'static str {
        match self {
            ConversationKind::Direct => "direct",
            ConversationKind::Group => "group",
        }
    }
}

/// Something a provider may do in one kind of conversation (spec 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    /// Typing shown out, and heard in.
    Typing,
    ReadReceipt,
    Reaction,
    /// A reply threaded onto an earlier message.
    ReplyTo,
    /// Inline choice buttons on a message sent out; a tap comes back as a
    /// message in.
    Buttons,
    /// A message sent out edited later, by the provider's id.
    Edit,
    /// A message sent out deleted (unsent) later, by the provider's id.
    Delete,
    /// The latest location a contact shares with the line, read on demand
    /// (1:1 only).
    LocationRead,
    /// A request that a contact share their location with the line
    /// (1:1 only).
    LocationRequest,
}

impl Feature {
    pub const ALL: [Feature; 9] = [
        Feature::Typing,
        Feature::ReadReceipt,
        Feature::Reaction,
        Feature::ReplyTo,
        Feature::Buttons,
        Feature::Edit,
        Feature::Delete,
        Feature::LocationRead,
        Feature::LocationRequest,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Feature::Typing => "typing",
            Feature::ReadReceipt => "read_receipt",
            Feature::Reaction => "reaction",
            Feature::ReplyTo => "reply_to",
            Feature::Buttons => "buttons",
            Feature::Edit => "edit",
            Feature::Delete => "delete",
            Feature::LocationRead => "location_read",
            Feature::LocationRequest => "location_request",
        }
    }
}

/// What works in each kind of conversation (spec 2): typing, read
/// receipts and threading often work 1:1 only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationFeatures {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub direct: Vec<Feature>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group: Vec<Feature>,
}

impl ConversationFeatures {
    pub fn is_empty(&self) -> bool {
        self.direct.is_empty() && self.group.is_empty()
    }

    pub fn of(&self, kind: ConversationKind) -> &[Feature] {
        match kind {
            ConversationKind::Direct => &self.direct,
            ConversationKind::Group => &self.group,
        }
    }
}

/// A signal a plugin sends the host beside messages (spec 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    Typing,
}

impl Signal {
    pub const ALL: [Signal; 1] = [Signal::Typing];

    pub fn as_str(self) -> &'static str {
        match self {
            Signal::Typing => "typing",
        }
    }
}

/// What may hold a batch of messages before it is answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// The sender is typing.
    Typing,
    /// An attachment of the batch is still being fetched.
    MediaPending,
}

impl Trigger {
    pub const ALL: [Trigger; 2] = [Trigger::Typing, Trigger::MediaPending];

    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::Typing => "typing",
            Trigger::MediaPending => "media_pending",
        }
    }
}

/// When the quiet-only fallback holds instead of the plugin's triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackWhen {
    Group,
    BasicTransport,
}

/// What is never held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipFor {
    Reaction,
    Machine,
}

/// A plugin's debounce defaults (spec 2). The host owns the timer and
/// runs it on what the plugin's manifest says here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebounceDefaults {
    /// Answer this long after the latest message.
    pub quiet_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<Trigger>,
    /// A typing signal older than this is stale.
    #[serde(default = "typing_stale")]
    pub typing_stale_ms: u64,
    /// Never hold longer than this from the oldest message held.
    #[serde(default = "max_hold")]
    pub max_hold_ms: u64,
    /// A shorter wait when steering into a running turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steer_quiet_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<DebounceFallback>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_for: Vec<SkipFor>,
}

fn typing_stale() -> u64 {
    8_000
}

fn max_hold() -> u64 {
    90_000
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebounceFallback {
    pub when: Vec<FallbackWhen>,
    pub quiet_ms: u64,
    #[serde(default)]
    pub triggers: Vec<Trigger>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Text,
    VoiceNote,
    Image,
    File,
    Location,
    Reaction,
    Typing,
    ReadReceipt,
    /// Spoken out loud.
    Speech,
    Call,
    /// An app card (`Part::card`): an iMessage app card opening a
    /// `pill.link` page.
    Card,
}

impl PartKind {
    pub const ALL: [PartKind; 11] = [
        PartKind::Text,
        PartKind::VoiceNote,
        PartKind::Image,
        PartKind::File,
        PartKind::Location,
        PartKind::Reaction,
        PartKind::Typing,
        PartKind::ReadReceipt,
        PartKind::Speech,
        PartKind::Call,
        PartKind::Card,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PartKind::Text => "text",
            PartKind::VoiceNote => "voice_note",
            PartKind::Image => "image",
            PartKind::File => "file",
            PartKind::Location => "location",
            PartKind::Reaction => "reaction",
            PartKind::Typing => "typing",
            PartKind::ReadReceipt => "read_receipt",
            PartKind::Speech => "speech",
            PartKind::Call => "call",
            PartKind::Card => "card",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Inbound {
    /// The provider posts to the hub's one public address,
    /// `/hooks/<channel id>`, and the host passes it on once verified.
    Webhook,
    /// The plugin asks the provider itself, as often as it says.
    Poll,
    /// The plugin keeps a connection to the provider open.
    Socket,
}

impl Inbound {
    pub const ALL: [Inbound; 3] = [Inbound::Webhook, Inbound::Poll, Inbound::Socket];

    pub fn as_str(self) -> &'static str {
        match self {
            Inbound::Webhook => "webhook",
            Inbound::Poll => "poll",
            Inbound::Socket => "socket",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    /// Messages a minute it may be asked to send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_minute: Option<u32>,
    /// The longest text, in characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_length: Option<u32>,
    /// The largest file, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_bytes: Option<u64>,
    /// Spec 2: the file types it carries (`image/*` covers any image).
    /// Empty: any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media_mimes: Vec<String>,
    /// Spec 2: messages a second at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst_per_second: Option<u32>,
}

impl Limits {
    /// Whether a file of this type may go: any when no types are named.
    pub fn takes_mime(&self, mime: &str) -> bool {
        let mime = mime.trim().to_ascii_lowercase();
        self.media_mimes.is_empty()
            || self.media_mimes.iter().any(|allowed| {
                let allowed = allowed.trim().to_ascii_lowercase();
                allowed == mime || allowed == "*/*" || allowed.strip_suffix("/*").is_some_and(|top| mime.split('/').next() == Some(top))
            })
    }
}

impl Capabilities {
    /// The kinds of conversation it carries: the declared ones, else what
    /// its audience says.
    pub fn conversation_kinds(&self) -> Vec<ConversationKind> {
        if !self.conversations.is_empty() {
            return self.conversations.clone();
        }
        match self.audience {
            Audience::Groups => vec![ConversationKind::Direct, ConversationKind::Group],
            Audience::SelfOnly | Audience::Contacts => vec![ConversationKind::Direct],
        }
    }

    /// Whom it can message, all told: its audience, widened to groups when
    /// it declares group conversations.
    pub fn reaches(&self) -> Audience {
        if self.audience != Audience::SelfOnly && self.conversations.contains(&ConversationKind::Group) {
            Audience::Groups
        } else {
            self.audience
        }
    }

    /// Whether a feature works in a kind of conversation. A spec-1 plugin
    /// names none: what it sends (typing, reactions, read receipts) holds
    /// in every conversation it carries.
    pub fn has(&self, kind: ConversationKind, feature: Feature) -> bool {
        if self.features.is_empty() {
            let part = match feature {
                Feature::Typing => PartKind::Typing,
                Feature::ReadReceipt => PartKind::ReadReceipt,
                Feature::Reaction => PartKind::Reaction,
                Feature::ReplyTo | Feature::Buttons | Feature::Edit | Feature::Delete | Feature::LocationRead | Feature::LocationRequest => return false,
            };
            return self.conversation_kinds().contains(&kind) && self.send.contains(&part);
        }
        self.features.of(kind).contains(&feature)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AuthField {
    /// Its name in `configure`'s `secrets`.
    pub name: String,
    pub kind: AuthKind,
    /// What the member is shown.
    #[serde(default)]
    pub label: String,
    #[serde(default = "yes")]
    pub required: bool,
    /// For a `webhook_secret`: how the host checks a webhook with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<Verify>,
    /// One line on where to find it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// What it looks like, shown in the empty field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// A regular expression a whole value matches, checked as it is typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    /// A key or a token.
    Secret,
    Oauth,
    /// A QR or a code shown to the member (`pair_start`, `pair_finish`).
    Pairing,
    /// What a webhook carries to prove it came from the provider.
    WebhookSecret,
}

impl AuthKind {
    pub const ALL: [AuthKind; 4] = [AuthKind::Secret, AuthKind::Oauth, AuthKind::Pairing, AuthKind::WebhookSecret];

    pub fn as_str(self) -> &'static str {
        match self {
            AuthKind::Secret => "secret",
            AuthKind::Oauth => "oauth",
            AuthKind::Pairing => "pairing",
            AuthKind::WebhookSecret => "webhook_secret",
        }
    }
}

/// How a webhook proves itself with the secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verify {
    /// The header that carries the proof.
    pub header: String,
    pub scheme: VerifyScheme,
    /// What comes before the proof in the header, e.g. `sha256=`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifyScheme {
    /// The header is the secret itself.
    Equals,
    /// The header is the HMAC-SHA256 of the body with the secret, in hex.
    HmacSha256,
}

impl VerifyScheme {
    pub const ALL: [VerifyScheme; 2] = [VerifyScheme::Equals, VerifyScheme::HmacSha256];

    pub fn as_str(self) -> &'static str {
        match self {
            VerifyScheme::Equals => "equals",
            VerifyScheme::HmacSha256 => "hmac_sha256",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub name: String,
    #[serde(default)]
    pub label: String,
    /// `text`, `url`, or an address kind's name (`phone`, ...).
    #[serde(default = "text")]
    pub kind: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// The values it may take, each with what the member is shown: a
    /// setup screen offers them as a choice. Empty: any text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SettingOption>,
    /// One line on what to set it to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// What it looks like, shown in the empty field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// A regular expression a whole value matches, checked as it is typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

/// One value a setting may take, and its label.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingOption {
    pub value: String,
    pub label: String,
}

fn text() -> String {
    "text".into()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permissions {
    /// The hosts it may reach: `api.example.com`, or `*.example.com` for
    /// any name under it. Nothing else. On ports 80 and 443, or the one it
    /// names (`matrix.example.com:8448`); this machine's own services only
    /// by `127.0.0.1` or `localhost`, on any port or the one named.
    #[serde(default)]
    pub network: Vec<String>,
    /// Whether it needs the hub's public webhook address.
    #[serde(default)]
    pub public_webhook: bool,
    /// Files outside its own folder it may read.
    #[serde(default)]
    pub files: Vec<String>,
}

impl Permissions {
    /// Whether these ask for more than `before` did: a host, a file or
    /// the webhook address it did not have.
    pub fn grew_from(&self, before: &Permissions) -> Vec<String> {
        let mut more = Vec::new();
        for host in &self.network {
            if !before.network.contains(host) {
                more.push(format!("to reach {host}"));
            }
        }
        if self.public_webhook && !before.public_webhook {
            more.push("a public webhook address".into());
        }
        for file in &self.files {
            if !before.files.contains(file) {
                more.push(format!("to read {file}"));
            }
        }
        more
    }

    /// Whether a host is one of these: exactly, or under a `*.` name
    /// (`network_allows`).
    pub fn allows(&self, host: &str) -> bool {
        self.network.iter().any(|entry| network_allows(&[entry_host(entry).0.to_owned()], host))
    }

    /// Whether it may reach `port` of `host`: a port an entry for the host
    /// names, and for an entry that names none 80 and 443, or any port of
    /// this machine's own ([`Permissions::own_machine`]).
    pub fn allows_port(&self, host: &str, port: u16) -> bool {
        self.network.iter().any(|entry| {
            let (name, named) = entry_host(entry);
            let any = || matches!(port, 80 | 443) || self.own_machine(host);
            network_allows(&[name.to_owned()], host) && named.map_or_else(any, |named| named == port)
        })
    }

    /// Whether `host` is this machine by name or address (`localhost`,
    /// `127.0.0.1`) and an entry says exactly that: the one way to a
    /// loopback address.
    pub fn own_machine(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let loopback = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
        loopback && self.network.iter().any(|entry| entry_host(entry).0.eq_ignore_ascii_case(&host))
    }
}

/// A `permissions.network` entry's host, and its port where it names one.
fn entry_host(entry: &str) -> (&str, Option<u16>) {
    match entry.rsplit_once(':').map(|(host, port)| (host, port.parse::<u16>())) {
        // (`::1` is an address, no port.)
        Some((host, Ok(port))) if !host.contains(':') => (host, Some(port)),
        _ => (entry, None),
    }
}

/// Whether a `permissions.network` list names `host`: exactly (any case, a
/// trailing dot dropped), or under a `*.` name (never the bare base). The
/// one rule a plugin's and an integration's permissions are both read by.
pub(crate) fn network_allows(network: &[String], host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    network.iter().any(|allowed| {
        let allowed = allowed.to_ascii_lowercase();
        match allowed.strip_prefix("*.") {
            Some(base) => host.ends_with(&format!(".{base}")),
            None => host == allowed,
        }
    })
}

/// A package on disk: its manifest and its folder.
#[derive(Clone, Debug)]
pub struct Package {
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl Package {
    /// Reads a package's manifest. Use [`Manifest::check`] before trusting it.
    pub fn open(dir: &Path) -> Result<Package, String> {
        let path = dir.join(FILE);
        let text = std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let manifest: Manifest = serde_json::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))?;
        Ok(Package { dir: dir.to_path_buf(), manifest })
    }

    /// The manifest's own bytes, for the digest an installed package is
    /// known by.
    pub fn manifest_digest(&self) -> Result<String, String> {
        use sha2::Digest;
        let bytes = std::fs::read(self.dir.join(FILE)).map_err(|err| err.to_string())?;
        Ok(crate::hex(&sha2::Sha256::digest(&bytes)))
    }
}

impl Manifest {
    /// The protocol version and features the host and this plugin agree on:
    /// the highest version both speak, the features both name. `Err` says
    /// why there is none, naming both ranges.
    pub fn protocol(&self) -> Result<crate::protocol::Protocol, String> {
        use pill_proto::version::{intersect_features, negotiate, Range};
        // Both name the newest version: they must name the same one.
        if let Some(max) = self.max_version.filter(|max| *max != self.spec) {
            return Err(format!("spec ({}) and max_version ({max}) both name the newest protocol version and differ: give one, or the same in both", self.spec));
        }
        let version = negotiate(Range::new(SPEC_MIN, SPEC), Range::of_peer(self.spec, self.min_version, self.max_version))
            .map_err(|why| format!("no protocol version in common with this host: {why}"))?;
        Ok(crate::protocol::Protocol { version, features: intersect_features(FEATURES, &self.features) })
    }

    /// Everything wrong with it, in words; empty when it is sound. `dir` is
    /// the package's folder, where the icon is looked for.
    pub fn check(&self, dir: Option<&Path>) -> Vec<String> {
        let mut wrong = Vec::new();
        if let Err(why) = self.protocol() {
            wrong.push(why);
        }
        if !pill_proto::places::plugin_id_ok(&self.id) {
            wrong.push(format!("id {:?} is not reverse-DNS, e.g. dev.example.channel", self.id));
        }
        // One rule for every plugin's id, a channel's as an integration's
        // (#33009 M2).
        if self.id.len() > crate::installer::INSTALL_COMPONENT_MAX_LEN {
            wrong.push(format!("id is {} bytes: at most {}", self.id.len(), crate::installer::INSTALL_COMPONENT_MAX_LEN));
        }
        if self.name.trim().is_empty() {
            wrong.push("name is empty".into());
        }
        if let Some(long) = pill_proto::places::plugin_version_long(&self.version) {
            wrong.push(format!("version {long}"));
        } else if !pill_proto::places::plugin_version_ok(&self.version) {
            wrong.push(format!("version {:?} is not MAJOR.MINOR.PATCH", self.version));
        }
        if self.kind != "channel" {
            wrong.push(format!("kind {:?} is not one this host runs (channel)", self.kind));
        }
        if self.publisher.trim().is_empty() {
            wrong.push("publisher is empty".into());
        }
        if self.run.command.trim().is_empty() {
            wrong.push("run.command is empty".into());
        }
        match &self.setup_url {
            Some(url) => {
                if let Err(why) = check_setup_url(url) {
                    wrong.push(why);
                }
            }
            None if self.built_in => wrong.push("a built-in plugin says where it is set up (`setup_url`, an https:// page)".into()),
            None => {}
        }
        if self.setup_note.as_ref().is_some_and(|note| note.trim().is_empty()) {
            wrong.push("setup_note is empty: leave it out or say what to fetch from the setup page".into());
        }
        if !self.icon.ends_with(".svg") || self.icon.contains("..") || self.icon.starts_with('/') {
            wrong.push(format!("icon {:?} is not an SVG file in the package", self.icon));
        } else if let Some(dir) = dir {
            match std::fs::read_to_string(dir.join(&self.icon)) {
                Ok(svg) if svg.contains("<svg") => {}
                Ok(_) => wrong.push(format!("icon {} is not an SVG", self.icon)),
                Err(err) => wrong.push(format!("icon {}: {err}", self.icon)),
            }
        }
        let caps = &self.capabilities;
        if caps.addresses.is_empty() {
            wrong.push("capabilities.addresses is empty: a channel reaches someone by some address".into());
        }
        let mut kinds = BTreeSet::new();
        for address in &caps.addresses {
            if !kinds.insert(address.kind) {
                wrong.push(format!("address kind {} is declared twice", address.kind.as_str()));
            }
            match whole(&address.pattern) {
                Ok(pattern) if pattern.is_match(&address.example) => {}
                Ok(_) => wrong.push(format!("address {}: its example {:?} does not match its pattern", address.kind.as_str(), address.example)),
                Err(err) => wrong.push(format!("address {}: its pattern does not compile: {err}", address.kind.as_str())),
            }
        }
        if caps.reaches() == Audience::Groups && !kinds.contains(&Address::GroupId) {
            wrong.push("audience groups (or group conversations) needs a group_id address kind".into());
        }
        if caps.audience == Audience::SelfOnly && caps.conversations.contains(&ConversationKind::Group) {
            wrong.push("a self_only channel carries no group conversations".into());
        }
        let unique: BTreeSet<_> = caps.conversations.iter().collect();
        if unique.len() != caps.conversations.len() {
            wrong.push("capabilities.conversations lists a kind twice".into());
        }
        for kind in ConversationKind::ALL {
            let named = caps.features.of(kind);
            if !named.is_empty() && !caps.conversation_kinds().contains(&kind) {
                wrong.push(format!("capabilities.features names {} features, and it carries no {} conversations", kind.as_str(), kind.as_str()));
            }
            let unique: BTreeSet<_> = named.iter().collect();
            if unique.len() != named.len() {
                wrong.push(format!("capabilities.features.{} lists a feature twice", kind.as_str()));
            }
            // Buttons, edits, deletes and locations are spec 2's; buttons
            // and edits go on words it sends.
            for feature in [Feature::Buttons, Feature::Edit, Feature::Delete, Feature::LocationRead, Feature::LocationRequest].into_iter().filter(|feature| named.contains(feature)) {
                if self.spec < 2 {
                    wrong.push(format!("capabilities.features.{} names {}, which needs spec 2", kind.as_str(), feature.as_str()));
                } else if matches!(feature, Feature::Buttons | Feature::Edit) && !caps.send.contains(&PartKind::Text) {
                    wrong.push(format!("capabilities.features.{} names {}, which needs text in capabilities.send", kind.as_str(), feature.as_str()));
                }
            }
            // A location is read and asked for 1:1 only, never in a group.
            if kind == ConversationKind::Group {
                for feature in [Feature::LocationRead, Feature::LocationRequest].into_iter().filter(|feature| named.contains(feature)) {
                    wrong.push(format!("capabilities.features.group names {}, which is 1:1 only (capabilities.features.direct)", feature.as_str()));
                }
            }
        }
        if let Some(debounce) = &caps.debounce {
            if debounce.triggers.contains(&Trigger::Typing) && !caps.emits.contains(&Signal::Typing) {
                wrong.push("debounce on typing needs it to emit typing (capabilities.emits)".into());
            }
            if debounce.max_hold_ms < debounce.quiet_ms {
                wrong.push("debounce.max_hold_ms is shorter than its quiet_ms".into());
            }
            if debounce.max_hold_ms > 600_000 || debounce.quiet_ms > 600_000 {
                wrong.push("debounce holds at most 10 minutes".into());
            }
        }
        if caps.limits.media_bytes == Some(0) {
            wrong.push("limits.media_bytes is 0: leave it out, or leave files out of send".into());
        }
        for mime in &caps.limits.media_mimes {
            let parts: Vec<&str> = mime.split('/').collect();
            if parts.len() != 2 || parts.iter().any(|part| part.is_empty()) {
                wrong.push(format!("limits.media_mimes {mime:?} is not a type/subtype (image/* for any image)"));
            }
        }
        if caps.send.is_empty() && caps.receive.is_empty() {
            wrong.push("it neither sends nor receives anything".into());
        }
        for (list, name) in [(&caps.send, "send"), (&caps.receive, "receive")] {
            let unique: BTreeSet<_> = list.iter().collect();
            if unique.len() != list.len() {
                wrong.push(format!("capabilities.{name} lists a kind twice"));
            }
        }
        if caps.voices && !caps.send.contains(&PartKind::Speech) {
            wrong.push("voices are for speech, which it does not send".into());
        }
        if !caps.receive.is_empty() && caps.inbound.is_none() {
            wrong.push("it receives, so it must say how (capabilities.inbound)".into());
        }
        static NAME: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        let name = NAME.get_or_init(|| Regex::new(r"^[a-z][a-z0-9_]*$").expect("a sound pattern"));
        let mut names = BTreeSet::new();
        for field in self.auth.iter().map(|field| &field.name).chain(self.settings.iter().map(|setting| &setting.name)) {
            if !names.insert(field.clone()) {
                wrong.push(format!("{field:?} is named twice in auth and settings"));
            }
            if !name.is_match(field) {
                wrong.push(format!("{field:?} is not a name (lowercase, digits and _)"));
            }
        }
        for setting in &self.settings {
            let mut values = BTreeSet::new();
            for option in &setting.options {
                if option.value.trim().is_empty() || option.label.trim().is_empty() {
                    wrong.push(format!("setting {:?} has an option with no value or no label", setting.name));
                }
                if !values.insert(option.value.as_str()) {
                    wrong.push(format!("setting {:?} offers the option {:?} twice", setting.name, option.value));
                }
            }
            if let (false, Some(Value::String(default))) = (setting.options.is_empty(), &setting.default) {
                if !setting.options.iter().any(|option| &option.value == default) {
                    wrong.push(format!("setting {:?} defaults to {default:?}, which is not one of its options", setting.name));
                }
            }
        }
        let fields = self.auth.iter().map(|field| (&field.name, &field.hint, &field.placeholder, &field.pattern)).chain(self.settings.iter().map(|setting| (&setting.name, &setting.hint, &setting.placeholder, &setting.pattern)));
        for (field, hint, placeholder, pattern) in fields {
            if let Some(pattern) = pattern {
                if let Err(err) = whole(pattern) {
                    wrong.push(format!("{field:?}: its pattern does not compile: {err}"));
                }
            }
            for (what, words) in [("hint", hint), ("placeholder", placeholder)] {
                if words.as_ref().is_some_and(|words| words.trim().is_empty()) {
                    wrong.push(format!("{field:?}: its {what} is empty: leave it out"));
                }
            }
        }
        if let Some(line) = &caps.line_setting {
            if !self.settings.iter().any(|setting| &setting.name == line) {
                wrong.push(format!("capabilities.line_setting names {line:?}, which is not one of its settings"));
            }
        }
        match &self.summary {
            Some(summary) if summary.trim().is_empty() => wrong.push("summary is empty: leave it out or say what the channel is".into()),
            Some(summary) if summary.chars().count() > SUMMARY_MOST => wrong.push(format!("summary is longer than {SUMMARY_MOST} characters")),
            _ => {}
        }
        for step in &self.setup_steps {
            if step.text.trim().is_empty() {
                wrong.push("a setup step says nothing".into());
            }
            if let Some(url) = &step.url {
                if let Err(why) = check_setup_url(url) {
                    wrong.push(format!("a setup step's url: {why}"));
                }
            }
            if step.copy.as_ref().is_some_and(|copy| copy.trim().is_empty()) {
                wrong.push("a setup step's copy is empty: leave it out".into());
            }
        }
        for tip in &self.tips {
            if tip.title.trim().is_empty() || tip.text.trim().is_empty() {
                wrong.push("a tip has no title or no text".into());
            }
            if tip.copy.as_ref().is_some_and(|copy| copy.trim().is_empty()) {
                wrong.push("a tip's copy is empty: leave it out".into());
            }
        }
        if let Some(pairing) = &self.pairing {
            if !PAIRING_MODES.contains(&pairing.mode.as_str()) {
                wrong.push(format!("pairing.mode {:?} is not one of {}", pairing.mode, PAIRING_MODES.join(", ")));
            }
            if pairing.hint.as_ref().is_some_and(|hint| hint.trim().is_empty()) {
                wrong.push("pairing.hint is empty: leave it out or say what the member does".into());
            }
            if pairing.required() && !self.features.iter().any(|feature| feature == "pairing") {
                wrong.push(format!("pairing.mode {} shows a link or a code, which needs the pairing feature (features)", pairing.mode));
            }
        }
        let webhook_secrets: Vec<&AuthField> = self.auth.iter().filter(|field| field.kind == AuthKind::WebhookSecret).collect();
        for field in &webhook_secrets {
            if field.verify.is_none() {
                wrong.push(format!("webhook secret {:?} does not say how a webhook is checked (verify)", field.name));
            }
        }
        if webhook_secrets.len() > 1 {
            wrong.push("more than one webhook secret".into());
        }
        if caps.inbound == Some(Inbound::Webhook) {
            if !self.permissions.public_webhook {
                wrong.push("inbound webhook needs permissions.public_webhook".into());
            }
            if webhook_secrets.is_empty() {
                wrong.push("inbound webhook needs a webhook_secret in auth: the host checks every webhook before the plugin sees it".into());
            }
        }
        // Without its webhook secret a channel's webhook bodies are never
        // read: a webhook only starts a backfill, so one left optional needs it.
        if webhook_secrets.iter().any(|field| !field.required) && !caps.backfill {
            wrong.push("an optional webhook secret needs capabilities.backfill: without the secret a webhook's body is never read, and backfill is how messages come in".into());
        }
        let host = Regex::new(r"^(\*\.)?[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)*(:[1-9][0-9]{0,4})?$").unwrap();
        for allowed in &self.permissions.network {
            if !host.is_match(allowed) || (allowed.contains(':') && entry_host(allowed).1.is_none()) {
                wrong.push(format!("permissions.network {allowed:?} is not a host name or *.name, with a port (:8443) or without"));
            }
        }
        for file in &self.permissions.files {
            if file.split(['/', '\\']).any(|part| part == "..") {
                wrong.push(format!("permissions.files {file:?} goes back up (..): name the file itself"));
            }
            // As the record holds it when the plugin is attached: one that
            // passes here is not refused there.
            if let Err(why) = pill_proto::places::check_plain_name("a file it may read", file) {
                wrong.push(format!("permissions.files {file:?}: {why}"));
            }
        }
        wrong
    }

    /// The address kind a given address is of: the first declared kind
    /// whose pattern it matches wholly, or the one named.
    pub fn address_ok(&self, kind: Address, address: &str) -> Result<(), String> {
        let Some(declared) = self.capabilities.addresses.iter().find(|declared| declared.kind == kind) else {
            return Err(format!("{} uses no {} addresses", self.name, kind.as_str()));
        };
        match whole(&declared.pattern) {
            Ok(pattern) if pattern.is_match(address) => Ok(()),
            Ok(_) => Err(format!("{address:?} is not a {} address {} takes", kind.as_str(), self.name)),
            Err(err) => Err(err),
        }
    }

    pub fn webhook_secret(&self) -> Option<&AuthField> {
        self.auth.iter().find(|field| field.kind == AuthKind::WebhookSecret)
    }
}

/// A pattern that must match the whole text.
pub fn whole(pattern: &str) -> Result<Regex, String> {
    Regex::new(&format!("^(?:{pattern})$")).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_without_going_back_up() {
        let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-channel/pill-plugin.json");
        let mut manifest: Manifest = serde_json::from_str(&std::fs::read_to_string(template).unwrap()).unwrap();
        let wrong = |manifest: &Manifest| manifest.check(None).into_iter().filter(|why| why.starts_with("permissions.files")).count();
        manifest.permissions.files = vec!["/srv/a..b".into(), "~/.config/line".into(), "/srv/...".into()];
        assert_eq!(wrong(&manifest), 0);
        manifest.permissions.files = ["/srv/../hub/keys.db", "~/..", "..", "C:\\a\\..\\hub", "/srv/x/.."].map(String::from).to_vec();
        assert_eq!(wrong(&manifest), 5);
    }

    #[test]
    fn a_file_asked_for_is_plain_text_as_the_record_holds_it() {
        let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-channel/pill-plugin.json");
        let mut manifest: Manifest = serde_json::from_str(&std::fs::read_to_string(template).unwrap()).unwrap();
        for bad in ["", " ", "/srv/a\nforged", "/srv/a\tb", "/srv/\u{202E}a", "/srv/a\u{200B}", "\u{200D}"] {
            manifest.permissions.files = vec![bad.into()];
            let wrong = manifest.check(None);
            assert!(matches!(wrong.as_slice(), [why] if why.starts_with("permissions.files") && why.contains("a file it may read")), "{bad:?}: {wrong:?}");
            assert!(wrong[0].chars().all(pill_proto::places::sandbox_provider_name_takes), "{wrong:?}");
        }
        manifest.permissions.files = vec!["~/Library/Café notes".into(), "/srv/沙箱".into()];
        assert_eq!(manifest.check(None), Vec::<String>::new());
    }

    #[test]
    fn a_permission_allows_its_host_and_names_under_a_star_only() {
        let ported = Permissions { network: vec!["api.example.com".into(), "matrix.example.com:8448".into(), "127.0.0.1".into(), "localhost:3000".into(), "*.localhost".into()], ..Permissions::default() };
        for (host, port, may) in [
            ("api.example.com", 443, true), ("api.example.com", 80, true), ("api.example.com", 22, false), ("matrix.example.com", 8448, true), ("matrix.example.com", 443, false), ("other.example.com", 443, false),
            ("127.0.0.1", 5000, true), ("localhost", 3000, true), ("localhost", 3001, false), ("a.localhost", 443, true), ("a.localhost", 3000, false),
        ] {
            assert_eq!(ported.allows_port(host, port), may, "{host}:{port}");
        }
        assert!(ported.allows("matrix.example.com") && ported.own_machine("localhost") && ported.own_machine("127.0.0.1"));
        assert!(!ported.own_machine("a.localhost") && !ported.own_machine("127.0.0.2") && !ported.own_machine("api.example.com"));
        let permissions = Permissions { network: vec!["api.example.com".into(), "*.cdn.example.com".into()], ..Permissions::default() };
        assert!(permissions.allows("api.example.com") && permissions.allows("API.example.com."));
        assert!(permissions.allows("a.cdn.example.com") && !permissions.allows("cdn.example.com"));
        assert!(!permissions.allows("example.com") && !permissions.allows("api.example.com.evil.test") && !permissions.allows("evilapi.example.com"));
        let more = Permissions { network: vec!["api.example.com".into(), "other.test".into()], public_webhook: true, files: vec![] };
        assert_eq!(more.grew_from(&permissions), vec!["to reach other.test".to_owned(), "a public webhook address".to_owned()]);
    }

    fn template() -> Manifest {
        serde_json::from_str(include_str!("../../../plugins/template-channel/pill-plugin.json")).unwrap()
    }

    /// #33009 M2: a channel's id is held to the same 128 bytes as an
    /// integration's (`INSTALL_COMPONENT_MAX_LEN`).
    #[test]
    fn a_channel_id_is_at_most_128_bytes() {
        let id = |len: usize| format!("dev.example.{}", "a".repeat(len - "dev.example.".len()));
        let at = Manifest { id: id(128), ..template() };
        assert!(!at.check(None).iter().any(|wrong| wrong.starts_with("id ")), "{:?}", at.check(None));
        let past = Manifest { id: id(129), ..template() };
        assert!(past.check(None).iter().any(|wrong| wrong == "id is 129 bytes: at most 128"), "{:?}", past.check(None));
    }

    #[test]
    fn the_host_and_a_plugin_agree_on_the_highest_version_both_speak_and_the_features_both_name() {
        // The template speaks this host's newest and its oldest: the newest.
        let old = template();
        assert_eq!(old.protocol(), Ok(crate::protocol::Protocol { version: SPEC, features: vec![] }));
        // From before ranges, spec 1 only: still spoken.
        let first = Manifest { spec: 1, min_version: None, ..template() };
        assert_eq!(first.protocol().map(|agreed| agreed.version), Ok(1));
        // Newer, and still speaking this host's: the highest both speak.
        let newer = Manifest { spec: SPEC + 2, min_version: Some(SPEC_MIN), max_version: Some(SPEC + 2), features: vec!["webhook".into(), "voices".into(), "later".into()], ..template() };
        assert_eq!(newer.protocol(), Ok(crate::protocol::Protocol { version: SPEC, features: vec!["voices".into(), "webhook".into()] }));
        assert!(!newer.check(None).iter().any(|wrong| wrong.contains("protocol")), "{:?}", newer.check(None));
        // Too new, and too old: refused, naming both ranges.
        let too_new = Manifest { spec: SPEC + 3, min_version: Some(SPEC + 1), ..template() };
        let why = too_new.protocol().unwrap_err();
        assert!(why.contains("too new") && why.contains(&format!("{}-{}", SPEC + 1, SPEC + 3)), "{why}");
        assert!(too_new.check(None).iter().any(|wrong| wrong.contains("no protocol version in common")));
        let too_old = Manifest { spec: 0, min_version: None, ..template() };
        assert!(too_old.protocol().unwrap_err().contains("too old"));
        // `spec` and `max_version` that differ: refused, not one quietly
        // taken over the other.
        let torn = Manifest { spec: SPEC, max_version: Some(SPEC + 1), ..template() };
        let why = torn.protocol().unwrap_err();
        assert!(why.contains("max_version") && why.contains("differ"), "{why}");
        assert!(torn.check(None).iter().any(|wrong| wrong.contains("max_version")));
    }

    fn sendblue() -> Manifest {
        serde_json::from_str(include_str!("../../../plugins/sendblue/pill-plugin.json")).unwrap()
    }

    /// A built-in's folder, each path whole, for the merge train's guard of what tests read.
    fn folder_of(id: &str) -> std::path::PathBuf {
        match id {
            "linq" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/linq"),
            "photon" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/photon"),
            "sendblue" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/sendblue"),
            "telegram" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/telegram"),
            "whatsapp" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/whatsapp"),
            _ => panic!("{id}: give its folder a line here and in RUNTIME_READS"),
        }
    }

    fn built_in(dir: &str) -> Manifest {
        Package::open(&folder_of(dir)).unwrap().manifest
    }

    #[test]
    fn every_built_in_says_how_it_is_set_up_and_claimed_and_takes_no_webhooks() {
        for (dir, mode, line) in [("sendblue", "code", Some("from_number")), ("linq", "code", Some("from_number")), ("photon", "code", Some("from_number")), ("telegram", "link_or_code", None), ("whatsapp", "first_message", None)] {
            let manifest = built_in(dir);
            assert_eq!(manifest.check(Some(&folder_of(dir))), Vec::<String>::new(), "{dir}");
            let pairing = manifest.pairing.as_ref().unwrap_or_else(|| panic!("{dir} says how it is claimed"));
            assert_eq!(pairing.mode, mode, "{dir}");
            assert!(pairing.hint.as_ref().is_some_and(|hint| !hint.is_empty()), "{dir}");
            assert_eq!(pairing.required(), manifest.features.iter().any(|f| f == "pairing"), "{dir}: a code or link needs the pairing feature, and only then");
            assert_eq!(manifest.capabilities.line_setting.as_deref(), line, "{dir}");
            assert!(manifest.summary.as_ref().is_some_and(|summary| summary.chars().count() <= SUMMARY_MOST), "{dir}");
            assert!(!manifest.setup_steps.is_empty() && !manifest.tips.is_empty(), "{dir}");
            assert!(manifest.auth.iter().filter(|field| field.kind == AuthKind::Secret).all(|field| field.hint.is_some()), "{dir}: every key says where it is found");
            assert!(!manifest.permissions.public_webhook && manifest.webhook_secret().is_none() && manifest.capabilities.inbound != Some(Inbound::Webhook), "{dir}: no webhooks");
            assert!(manifest.capabilities.check_only, "{dir}: checked before it is saved");
        }
        let linq = built_in("linq");
        let plan = linq.settings.iter().find(|setting| setting.name == "plan").unwrap();
        assert_eq!(plan.options.iter().map(|option| option.value.as_str()).collect::<Vec<_>>(), ["auto", "sandbox", "hobby", "business", "enterprise"]);
        let photon = built_in("photon");
        assert!(photon.settings.iter().any(|setting| setting.name == "api_mode" && setting.options.len() == 3));
    }

    #[test]
    fn what_a_setup_screen_shows_is_checked() {
        let wrong = |change: &dyn Fn(&mut Manifest)| {
            let mut manifest = built_in("linq");
            change(&mut manifest);
            manifest.check(None)
        };
        let says = |wrong: Vec<String>, words: &str| assert!(wrong.iter().any(|w| w.contains(words)), "{words}: {wrong:?}");
        says(wrong(&|m| m.settings[1].options.push(SettingOption { value: "auto".into(), label: "Again".into() })), "twice");
        says(wrong(&|m| m.settings[1].options.push(SettingOption { value: " ".into(), label: "Blank".into() })), "no value or no label");
        says(wrong(&|m| m.settings[1].default = Some(Value::String("gold".into()))), "not one of its options");
        says(wrong(&|m| m.pairing = Some(PairingMeta { mode: "telepathy".into(), hint: None })), "pairing.mode");
        says(wrong(&|m| m.features.clear()), "needs the pairing feature");
        says(wrong(&|m| m.summary = Some("x".repeat(SUMMARY_MOST + 1))), "summary is longer");
        says(wrong(&|m| m.setup_steps.push(SetupStep { text: "Go".into(), copy: None, url: Some("http://example.com".into()) })), "setup step's url");
        says(wrong(&|m| m.auth[0].pattern = Some("(".into())), "does not compile");
        says(wrong(&|m| m.capabilities.line_setting = Some("nowhere".into())), "line_setting");
        says(wrong(&|m| m.tips.push(PluginTip { title: "".into(), text: "x".into(), copy: None })), "a tip has no title");
        // A QR claim needs the feature too; none needs nothing.
        assert!(PairingMeta { mode: "qr".into(), hint: None }.required() && !PairingMeta { mode: "none".into(), hint: None }.required());
    }

    #[test]
    fn sendblue_takes_no_webhooks_and_an_optional_webhook_secret_still_needs_backfill() {
        let shipped = sendblue();
        assert_eq!(shipped.capabilities.inbound, Some(Inbound::Socket), "Sendblue keeps its own stream open");
        assert!(shipped.webhook_secret().is_none() && !shipped.permissions.public_webhook, "no webhook, no public address");
        assert!(shipped.capabilities.backfill);
        assert_eq!(shipped.check(None), Vec::<String>::new());
        // The rule for a plugin that does take webhooks: an optional secret
        // needs backfill, since nothing would come in without it.
        let mut hooked = sendblue();
        hooked.capabilities.inbound = Some(Inbound::Webhook);
        hooked.permissions.public_webhook = true;
        hooked.auth.push(serde_json::from_str(r#"{ "name": "webhook", "kind": "webhook_secret", "label": "Webhook secret", "required": false, "verify": { "header": "x-signature", "scheme": "equals" } }"#).unwrap());
        assert_eq!(hooked.check(None), Vec::<String>::new());
        hooked.capabilities.backfill = false;
        assert!(hooked.check(None).iter().any(|wrong| wrong.contains("optional webhook secret needs capabilities.backfill")), "{:?}", hooked.check(None));
        // A required one needs no backfill.
        for field in hooked.auth.iter_mut() {
            field.required = true;
        }
        assert!(!hooked.check(None).iter().any(|wrong| wrong.contains("optional webhook secret")));
    }
}
