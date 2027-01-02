//! Commands on channels, contacts, the workspace, its members and devices, and the hub's own.

use super::*;

// ------------------------------------------------------ channel and contact

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelAdd {
    pub name: String,
    /// Which adapter serves it. Left out for a plugin's channel: the
    /// plugin's id.
    #[serde(default, deserialize_with = "null_as_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub settings: ChannelSettings,
    /// The installed plugin that runs it, by its id.
    #[serde(default)]
    pub plugin: Option<String>,
    /// Each of the plugin's auth names, to the name of a kept secret.
    #[serde(default, deserialize_with = "null_as_default")]
    pub secrets: Vec<SecretName>,
    // Refused: only the hub runs channels, so one set to a place would
    // stop. Still read, so whoever sends it is told why, and kept out of
    // the tools' schemas.
    #[serde(default)]
    #[schemars(skip)]
    pub place: Option<PlaceId>,
    /// The member's assistant line.
    #[serde(default, deserialize_with = "null_as_default")]
    pub assistant: bool,
    /// The channel's own line: the number it sends from, the speaker it
    /// speaks on.
    #[serde(default)]
    pub own_address: Option<ChannelAddress>,
    /// The member's own address on it: what he writes from.
    #[serde(default)]
    pub member_address: Option<ChannelAddress>,
    #[serde(default)]
    pub style: Option<ChannelStyle>,
    // Added by a setup screen and not finished yet: closed to everyone but
    // the member until `channel.update` sets it false. (Plain comments: a
    // doc comment is sent to every worker with the tool's schema.)
    #[serde(default, deserialize_with = "null_as_default")]
    pub setting_up: bool,
}

/// Each field left out stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelUpdate {
    pub channel: String,
    #[serde(default)]
    pub settings: Option<ChannelSettings>,
    #[serde(default)]
    pub secrets: Option<Vec<SecretName>>,
    // Refused, unless it is the place the channel has already (set before
    // places were refused, and sent back by an app's settings form): only
    // the hub runs channels. Kept out of the tools' schemas.
    #[serde(default)]
    #[schemars(skip)]
    pub place: Option<PlaceId>,
    /// Moves a channel an older version set to a place, which stopped it,
    /// back to the hub, the only one that runs channels.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear_place: bool,
    #[serde(default)]
    pub assistant: Option<bool>,
    #[serde(default)]
    pub own_address: Option<ChannelAddress>,
    #[serde(default)]
    pub member_address: Option<ChannelAddress>,
    // Whether it is still being set up (`channel.add`'s `setting_up`).
    #[serde(default)]
    pub setting_up: Option<bool>,
    // Another installed plugin to run it, by its id: only while it is
    // being set up, or before anything went in or out on it and no contact
    // is reached on it. Its own addresses and health start over.
    #[serde(default)]
    pub plugin: Option<String>,
}

/// Tries what was pasted for a channel before any of it is kept: the
/// plugin, run on its own in a throwaway folder, signs in and says how it
/// would be. Nothing is written, to the record or to the key store.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelCheck {
    /// The installed plugin, by its id.
    pub plugin: String,
    /// The channel being changed, when it is one already: a secret left
    /// blank is its kept one.
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub settings: ChannelSettings,
    /// Each of the plugin's auth names, with the value pasted (never
    /// written, shown or offered to a tool).
    #[serde(default, deserialize_with = "null_as_default")]
    pub secrets: Vec<SecretName>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnChannel {
    pub channel: String,
}

/// A channel's style: any preset on any channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelStyleSet {
    pub channel: String,
    /// Left out: `texting`, the default.
    #[serde(default)]
    pub style: Option<ChannelStyle>,
}

/// A contact's own style on a channel they have an address on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactChannelStyleSet {
    pub contact: ContactId,
    pub channel: String,
    /// Left out: the channel's.
    #[serde(default)]
    pub style: Option<ChannelStyle>,
}

/// A contact's voice on a channel whose plugin lists voices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactChannelVoiceSet {
    pub contact: ContactId,
    pub channel: String,
    /// A voice the plugin lists, by its name. Left out: the plugin's own.
    #[serde(default)]
    pub voice: Option<String>,
}

/// How Pill cards reach a contact on a channel they have an address on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactChannelCardsSet {
    pub contact: ContactId,
    pub channel: String,
    /// `auto`, `native_card` or `plain_link`. Left out: `auto`.
    #[serde(default)]
    pub cards_mode: Option<crate::cards::CardsMode>,
    /// Whether they have the line's iMessage card app. Left out: as it is.
    #[serde(default)]
    pub cards_app_installed: Option<bool>,
}

/// A message sent on a channel, by the sender's own choice: nothing a
/// turn ends with goes out on a channel by itself. To whom: the thread's
/// own correspondent (where its last message on a channel came from), a
/// contact by id or name, or the member on his assistant line. A message
/// to another person's agent is a message to the contact who is that
/// agent; their answer comes back to the thread that wrote to them last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelSend {
    /// The channel, by its name. Left out: the one the thread replies on
    /// when the recipient is reached there, else the first the contact
    /// has an address on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Who it goes to: a contact's id (`ctc_...`) or name, or `member` (his assistant line).
    /// Left out: whoever the thread's last channel message came from.
    ///
    /// Who it goes to: a contact's id (`ctc_...`) or name, or `member` for
    /// the member on his assistant line. Left out: whoever the thread's
    /// last message on a channel came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// What is sent, in order. On a channel written in `texting` each is
    /// its own message; every other style sends them as one.
    #[serde(default, deserialize_with = "null_as_default")]
    pub messages: Vec<String>,
    /// Files: `att_...` ids, card ids (`crd_...`) or paths on the thread's machine it may read. Its
    /// line refuses a type it cannot carry; at most ten.
    ///
    /// Files sent with it: an attachment id (`att_...`, from `render_image`
    /// or a channel), or a file's path on the thread's own machine (in its
    /// folder, or absolute inside what it may read), read there by the hub.
    /// The line's plugin uploads them; one of a type its line cannot carry
    /// (read from its bytes) is refused with why. To the owner, one too
    /// large for the line, or past ten in one send, goes by its path in the
    /// words instead; a contact's conversation is held to the line's size
    /// (25 MiB at most) and ten files.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    /// The provider's id (`[id: ...]`) of a message it answers, threaded where the channel
    /// threads replies. Several messages: one send each, each with its `reply_to`.
    ///
    /// The provider's id of a message it answers, threaded onto it where
    /// the channel's plugin threads replies: any `[id: ...]` heard or sent
    /// in this conversation. To answer several messages one by one, send
    /// once for each, each with its own `reply_to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// Tappable choices (1 to 16 short, different labels) where the channel shows buttons; a
    /// tap comes back as the label. Only with `messages` or `attachments`.
    ///
    /// Tappable choices under the message, where the channel's plugin
    /// shows buttons there: 1 to 16 short labels, each different. A tap
    /// comes back as a message whose words are the label. Only with
    /// something sent (`messages` or `attachments`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// A message this thread sent on a channel, given new words (and new
/// choices, or none), where the channel's plugin edits there. Named by the
/// id `channel.send` answered with; only a message the thread itself sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelEdit {
    /// The provider's id of the message, as `channel.send` answered it
    /// (`message_ids`).
    pub message_id: String,
    /// Its new words.
    pub text: String,
    /// Its choices now, as `channel.send`'s; left out, none.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// A message this thread sent on a channel, taken back, where the
/// channel's plugin deletes there. Named by the id `channel.send`
/// answered with; only a message the thread itself sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelUnsend {
    /// The provider's id of the message, as `channel.send` answered it
    /// (`message_ids`).
    pub message_id: String,
}

/// The tapbacks a message takes on the In-app channel, by name.
pub const IN_APP_TAPBACKS: &[&str] = &["love", "like", "dislike", "laugh", "emphasize", "question"];

/// A message the member texts his assistant on the In-app channel: into
/// his assistant thread at once, as a message on any of his lines lands,
/// with no plugin between. Only the member's own In-app channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelInAppSend {
    /// The In-app channel, by its name.
    pub channel: String,
    /// Its words; empty for a message that is only files.
    #[serde(default, deserialize_with = "null_as_default")]
    pub text: String,
    /// Kept files (`att_…` from `attachment.upload`) sent with it, at most ten.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentId>,
    /// The id of the message it answers there (`inapp_…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// The app's own id for it, said back in the feed so an echo drawn
    /// before the hub answered is matched to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_msg_id: Option<String>,
    /// What the hub keeps of each file named in `attachments`, in order.
    /// Filled by the hub; anything sent is replaced.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub stored: Vec<crate::assistant::AttachmentMeta>,
}

/// A tapback the member puts on (or takes off) a message on his In-app
/// channel: his assistant's, or his own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelInAppReact {
    /// The In-app channel, by its name.
    pub channel: String,
    /// The message, by its id there (`inapp_…`).
    pub message_id: String,
    /// A tapback by name: `love`, `like`, `dislike`, `laugh`, `emphasize`
    /// or `question`; or one emoji.
    pub emoji: String,
    /// Take it off instead.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub remove: bool,
}

/// A reaction to a message on a channel (a tapback on iMessage), where the
/// channel's plugin sends reactions. To whom, and on which channel, as
/// `channel.send` resolves them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelReact {
    /// The channel, by its name. Left out: as `channel.send`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Whose message: as `channel.send`'s `to`. Left out: whoever the
    /// thread's last channel message came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// An emoji, or a tapback by name: `love`, `like`, `dislike`, `laugh`,
    /// `emphasize`, `question`.
    pub emoji: String,
    /// The provider's id of the message (`[id: ...]` on a message). Left
    /// out: the last message that came in from whoever the thread answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

/// A request that someone share their location with a channel's line
/// (1:1 only, never a group), where its plugin requests locations. To
/// whom, and on which channel, as `channel.send` resolves them, under the
/// same checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelLocationRequest {
    /// The channel, by its name. Left out: the line the thread answers on, else the one line that requests locations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Whom: a contact (id or name) or `member`. Left out: whoever the thread answers, else the member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// What became of a message recorded as sent on a channel: how many of
/// the messages it went out as did, and why the rest did not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelSendFailed {
    pub channel: String,
    /// The thread that sent it, if a thread did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The id of the `channel.send` command it was.
    pub send: String,
    /// How many went out, of how many.
    #[serde(default, deserialize_with = "null_as_default")]
    pub sent: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub of: u32,
    /// The messages that did not go out, in order.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub unsent: Vec<String>,
    pub reason: String,
    /// It stopped at a message the provider may or may not have taken:
    /// never told to be sent again blind, whatever `reason` says.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub uncertain: bool,
    /// Where it went: the address its messages went to (a group's for a
    /// group). With `ids`, what of it the thread may edit or take back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<ChannelAddress>,
    /// The provider's ids of the messages that did go out, in order.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// What each of those said, beside its id in `ids`
    /// ([`ChannelDelivered::previews`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub previews: Vec<String>,
}

/// A message recorded as sent on a channel went out, all of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelDelivered {
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The id of the `channel.send` command it was.
    pub send: String,
    /// How many messages it went out as.
    pub sent: u32,
    /// Where it went: the address its messages went to (a group's for a
    /// group). With `ids`, what the thread may edit or take back later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<ChannelAddress>,
    /// The provider's ids of the messages it went out as, in order.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// What each of those said, beside its id in `ids` (a file's name for
    /// a file): kept as a short preview, so a reply to one is told what it
    /// answers. Shorter than `ids` where the hub could not say.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub previews: Vec<String>,
}

/// A message a channel received, in words: the hub writes a voice note
/// down before it sends this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelReceived {
    pub channel: String,
    pub from: ChannelAddress,
    /// Its words; empty for a message that is only attachments.
    #[serde(default, deserialize_with = "null_as_default")]
    pub text: String,
    /// When it was sent.
    pub at: Millis,
    /// The provider's id for it (plugin spec 2): held messages and
    /// reveals name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A 1:1 or a group (spec 2). Left out: 1:1.
    #[serde(default, deserialize_with = "null_as_default")]
    pub conversation: crate::assistant::Conversation,
    /// Only `message` starts a turn.
    #[serde(default, deserialize_with = "null_as_default")]
    pub event: crate::assistant::InboundEvent,
    /// Attachments, by reference: never fetched by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<crate::assistant::InboundPart>,
    /// Attachments already stored on the conversation's place (by the hub,
    /// through the plugin's `fetch_media`, for a known contact).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::assistant::AttachmentMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<crate::assistant::Transport>,
    /// The sender's name as the line gives it, if it does: matched against
    /// name-only pre-approvals, which never approve by it alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_name: Option<String>,
    /// The sender's public handle on the line (Telegram's `@username`),
    /// as the provider vouches for it beside `from`, never taken from the
    /// name they show: only a waiting pre-approval by handle on the line
    /// matches it, and the contact it makes keeps `from`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_handle: Option<String>,
    /// The provider's id of the message this one answers, when the line
    /// says (a reply, or a tap on a button under it): an ask's reply is
    /// matched to the prompt it answers by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// What the message it answers said, where the line quotes it (a
    /// Telegram reply: the part quoted, else that message as it is now).
    /// Told to the thread before its own preview of that message, which is
    /// only the fallback (the line's quote is the part meant, and current
    /// after an edit). Only beside `reply_to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_text: Option<String>,
    /// Locations shared in it, as the line gave them; its words say them
    /// too (`[Shared location] ...`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub locations: Vec<crate::assistant::InboundLocation>,
}

impl ChannelReceived {
    /// A 1:1 text message, as spec 1 plugins sent them.
    pub fn text(channel: impl Into<String>, from: ChannelAddress, text: impl Into<String>, at: Millis) -> ChannelReceived {
        ChannelReceived {
            channel: channel.into(),
            from,
            text: text.into(),
            at,
            id: None,
            conversation: crate::assistant::Conversation::Direct,
            event: crate::assistant::InboundEvent::Message,
            parts: Vec::new(),
            attachments: Vec::new(),
            transport: None,
            from_name: None,
            from_handle: None,
            reply_to: None,
            reply_to_text: None,
            locations: Vec::new(),
        }
    }
}

/// A plugin package to install: what its manifest says, where it came
/// from, the folder the hub put it in, and the permissions approved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PluginInstall {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default = "channel_kind", deserialize_with = "null_as_channel_kind")]
    pub kind: String,
    pub manifest_hash: String,
    pub source: PluginSource,
    pub package: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub permissions: PluginPermissions,
    #[serde(default, deserialize_with = "null_as_default")]
    pub offers: PluginOffers,
}

pub(super) fn channel_kind() -> String {
    "channel".into()
}

/// A new version of an installed plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PluginUpdate {
    pub plugin: String,
    pub version: String,
    pub manifest_hash: String,
    pub package: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub permissions: PluginPermissions,
    #[serde(default, deserialize_with = "null_as_default")]
    pub offers: PluginOffers,
}

/// Who may use a resource: an account, a place, a connection, a Git
/// account or a line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReachSet {
    pub target: ReachTarget,
    /// Who may use it. Left out only with `inherit`.
    ///
    /// Who may use it. Left out only with `inherit` (refused otherwise, so
    /// a reach left out never widens it to everywhere).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
    /// Narrow it even past threads that stand on it now: each is unbound, placed again by its
    /// next turn and told so. Owed work and routines waiting on it stay.
    ///
    /// Narrow it even past threads that stand on it now: each is unbound
    /// and placed again by its next turn, and told so. Owed work and
    /// routines that wait on it are never left out.
    #[serde(default, deserialize_with = "null_as_default")]
    pub force: bool,
    /// `node_vm`: follows its machine's reach again; `sandbox_provider`:
    /// serves all work again. `reach` is not read.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub inherit: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CompartmentCreate {
    #[serde(default)]
    pub id: Option<CompartmentId>,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub sealed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CompartmentUpdate {
    pub compartment: CompartmentId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub sealed: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnCompartment {
    pub compartment: CompartmentId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetCompartment {
    pub project: ProjectId,
    /// Empty: in no compartment.
    #[serde(default)]
    pub compartment: Option<CompartmentId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnPlugin {
    pub plugin: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelRuleSet {
    pub channel: String,
    /// Who it matches, as the channel understands it.
    pub matches: String,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    pub on: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reply: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactAdd {
    #[serde(default)]
    pub id: Option<ContactId>,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub addresses: Vec<Address>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub projects: Vec<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactUpdate {
    pub contact: ContactId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub addresses: Option<Vec<Address>>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    #[serde(default)]
    pub projects: Option<Vec<ProjectId>>,
    /// Whether their conversation may publish public pill.link cards (default on). The member's
    /// alone to approve, unless on his direct word outside an Isolated VM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_public_links: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnContact {
    pub contact: ContactId,
}

// ------------------------------------- workspace, member, device and node

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Named {
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetAssistantPicture {
    /// Where the hub keeps the picture (`sha256:<64 hex>`), as
    /// `picture.upload` answered. Left out or null: no picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetTimezone {
    /// A name from the time zone database, such as `Europe/Paris`.
    pub timezone: String,
}

/// How much a thread's harness asks before it acts, for every role that
/// does not say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetAsksFirst {
    pub asks_first: AsksFirst,
}

/// What the workspace's threads' file tools reach on its machines, where
/// neither the machine nor the project says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetFolderAccess {
    pub mode: FolderAccessMode,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetRulesBudget {
    /// Left out, there is no budget.
    #[serde(default)]
    pub words: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MemberRename {
    pub member: MemberId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MemberWhatsNewSeen {
    /// The release version whose What's New the member dismissed, such as
    /// `1.6.0` or `1.6.0-redpill.2` (`pill_proto::release_version`): at
    /// most 64 characters.
    pub version: String,
}

/// The longest version `member.whats_new_seen` keeps.
pub const WHATS_NEW_SEEN_MAX: usize = 64;

/// `member.mark_in_app_read`: the member has read his In-app chat with his
/// assistant up to `read_at`, on every device of his.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberMarkInAppRead {
    /// The time (milliseconds) of the newest assistant message he has seen.
    /// Only moves forward: one at or before the mark kept is skipped, and
    /// one ahead of the hub's clock is kept as now.
    pub read_at: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MemberSeen {
    /// Which list: `needs_you` (the Inbox), or `what_changed`, a legacy
    /// wire key no screen writes.
    pub list: crate::rows::SeenList,
    /// The revision the member has read it up to.
    pub rev: Revision,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DevicePair {
    #[serde(default)]
    pub id: Option<DeviceId>,
    pub name: String,
    pub public_key: String,
    /// The machine it runs on, where that is a node of the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceRename {
    pub device: DeviceId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceSetNode {
    pub device: DeviceId,
    /// The machine it runs on. Left out: none.
    #[serde(default)]
    pub node: Option<NodeId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnDevice {
    pub device: DeviceId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodePair {
    #[serde(default)]
    pub id: Option<NodeId>,
    pub name: String,
    pub public_key: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeRename {
    pub node: NodeId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnNode {
    pub node: NodeId,
}

// ---------------------------------------------------------- the hub's own

/// The node the hub runs on its own machine, once it is paired: the place
/// that is the hub's machine runs its threads there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubLocalNode {
    pub node: NodeId,
}

/// The hub started at the address a move was under way to: the move is
/// done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubMoved {
    /// The address the hub started at.
    pub at: String,
    /// The digest of the token it took the hub over with, for a move to a
    /// new machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}
