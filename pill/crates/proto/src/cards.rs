//! `pill.link` cards and previews (`architecture/pill-link-cards` §3).
//!
//! A card is something an agent shares: a quick structured card (`price`,
//! `stat`, `compare`, `list`, `timeline`, `breakdown`), an interactive HTML
//! mini-app, or a preview of a website, video, picture, report, deliverable
//! or data. It shows in the app's In-App chat, and when it is a
//! `public_link`, at `https://pill.link/c/{hub_id}/{token}`, served by the
//! hub through its outbound relay connection (never an open port).
//!
//! The card itself (its bearer `token` and its password's Argon2id hash) is
//! the hub's alone: kept in the hub's own `cards.db`, never a record row,
//! so neither reaches a client through the change feed. Tools and screens
//! see a [`CardView`], which names no hash and gives the link only for a
//! public card.
//!
//! What is here is shared by the hub (which keeps and serves cards), the
//! tools agents call, and the app (PC-3) and channel plugins (PC-4) that
//! show a card by its id ([`CardRef`]).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::{AskId, AttachmentId, CardId, DeliverableId, Millis, ProjectId, ThreadId};
use crate::rows::Actor;

/// The one part, a choice, of the ask the hub raises before a card gets a
/// public link (`pill_hub::cards`). The hub reads its answer, and the record
/// holds the ask to what it was raised as, by this name: one constant, so
/// neither knows a share the other does not.
pub const APPROVAL_PART: &str = "share";

/// How long a public link lives when nobody says: seven days.
pub const CARD_PUBLIC_EXPIRY_DEFAULT_MS: Millis = 7 * 86_400_000;
/// The default expiry, in days, as `card_create` says it.
pub const CARD_EXPIRY_DAYS_DEFAULT: u32 = 7;
/// The longest expiry a caller may ask, in days.
pub const CARD_EXPIRY_DAYS_MOST: u32 = 365;
/// The longest title, in characters.
pub const CARD_TITLE_MOST: usize = 200;
/// The longest caption, subtitle, description or summary, in characters.
pub const CARD_TEXT_MOST: usize = 2_000;
/// The most bytes a structured card's `data` (as JSON) or a preview's
/// inline data may take.
pub const CARD_DATA_BYTES_MOST: usize = 256 * 1024;
/// The most bytes an interactive card's inline `html` may take.
pub const CARD_HTML_BYTES_MOST: usize = 2 * 1024 * 1024;
/// The most files an interactive card or a website preview names.
pub const CARD_ASSETS_MOST: usize = 64;
/// The longest asset path, in bytes.
pub const CARD_ASSET_PATH_MOST: usize = 200;
/// The shortest password, in characters.
pub const CARD_PASSWORD_LEAST: usize = 6;
/// The longest password, in characters.
pub const CARD_PASSWORD_MOST: usize = 256;
/// How many cards `card_list` gives when not told.
pub const CARD_LIST_DEFAULT: u32 = 50;
/// The most `card_list` gives.
pub const CARD_LIST_MOST: u32 = 200;
/// The random bytes of a card's token: 128 bits, 22 base64url characters.
pub const CARD_TOKEN_BYTES: usize = 16;
/// The longest accent colour (`#rrggbb`).
pub const CARD_ACCENT_MOST: usize = 7;

/// A card link's password as given, held to its length (in characters, not
/// bytes, and never only spaces). Not the Vault password's rule, which is
/// its own.
pub fn password_ok(password: &str) -> Result<(), String> {
    if password.trim().is_empty() {
        return Err("a card's password is not only spaces".into());
    }
    let n = password.chars().count();
    if n < CARD_PASSWORD_LEAST {
        return Err(format!("a card's password is at least {CARD_PASSWORD_LEAST} characters"));
    }
    if n > CARD_PASSWORD_MOST {
        return Err(format!("a card's password is at most {CARD_PASSWORD_MOST} characters"));
    }
    Ok(())
}

/// Who set a link's password.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasswordBy {
    Member,
    Agent,
}

/// A structured card's layout, ported from the `qcard` templates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardTemplate {
    /// A price with its change and a chart per range: `value`, `currency`,
    /// `decimals`, `range`, `series` (`{"1D": {"points": [[ts, v]...], "prev"}}`), `rows`.
    Price,
    /// One figure with its trend: `value`, `unit`, `currency`, `decimals`,
    /// `change`, `change_note`, `points`, `stats`, `rows`.
    Stat,
    /// Two to six options side by side: `options[{name, values, note}]`,
    /// `fields`, `best` or `best_by` + `best_dir`, `best_label`, `verdict`.
    Compare,
    /// Items or a checklist: `items` (text, or `{text, done, value, note}`).
    List,
    /// Steps in order: `events[{when, text, note, state: done|now}]`, `big`.
    Timeline,
    /// A total split up: `items[{label, value, colour}]`, `kind: bar|donut`,
    /// `currency`, `unit`, `total`, `total_label`.
    Breakdown,
}

impl CardTemplate {
    pub const ALL: [CardTemplate; 6] = [
        CardTemplate::Price,
        CardTemplate::Stat,
        CardTemplate::Compare,
        CardTemplate::List,
        CardTemplate::Timeline,
        CardTemplate::Breakdown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CardTemplate::Price => "price",
            CardTemplate::Stat => "stat",
            CardTemplate::Compare => "compare",
            CardTemplate::List => "list",
            CardTemplate::Timeline => "timeline",
            CardTemplate::Breakdown => "breakdown",
        }
    }
}

/// Who may open a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardVisibility {
    /// Shown inside Pill alone; it never leaves the hub. Needs no approval.
    #[default]
    InAppOnly,
    /// Also at a `pill.link` URL anyone with the link may open: allowed
    /// only on the member's explicit word or the scope's blanket approval.
    PublicLink,
}

impl CardVisibility {
    pub fn as_str(self) -> &'static str {
        match self {
            CardVisibility::InAppOnly => "in_app_only",
            CardVisibility::PublicLink => "public_link",
        }
    }
}

/// What a public card's link preview (Open Graph) shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardOgMode {
    /// Title, description and the card's own picture.
    #[default]
    Rich,
    /// *Hide preview metadata*: a generic Pill title and picture.
    Minimal,
}

/// What a preview card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreviewKind {
    /// A website: an HTML snapshot or a built folder's files.
    Website,
    Video,
    Image,
    /// A structured report or table (accounting, finance).
    Accounting,
    /// A deliverable's current revision.
    Deliverable,
    /// Structured JSON or a table.
    Data,
}

impl PreviewKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PreviewKind::Website => "website",
            PreviewKind::Video => "video",
            PreviewKind::Image => "image",
            PreviewKind::Accounting => "accounting",
            PreviewKind::Deliverable => "deliverable",
            PreviewKind::Data => "data",
        }
    }
}

/// One file of an interactive card or a website preview, served at
/// `/c/{hub_id}/{token}/assets/{path}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardAsset {
    /// Its path under `assets/`: `[A-Za-z0-9._-]` segments joined by `/`,
    /// never `.` or `..`.
    pub path: String,
    /// The kept file (`attachment_upload` or `render_image`).
    pub attachment: AttachmentId,
    /// Its type; left out, read from the path's extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
}

/// Where a preview's bytes come from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CardSource {
    /// A file the hub keeps (a video, a picture, an HTML snapshot).
    Attachment { attachment: AttachmentId },
    /// A deliverable, at its current revision.
    Deliverable { deliverable: DeliverableId },
    /// A built site: its `index.html` and the files it loads.
    Bundle {
        index: AttachmentId,
        #[serde(default)]
        assets: Vec<CardAsset>,
    },
    /// Rows given inline: `{"columns": [...], "rows": [[...]...]}`, or any
    /// JSON, shown as a table.
    Inline { data: Value },
}

/// What a card is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CardPayload {
    Structured {
        template: CardTemplate,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subtitle: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        /// The template's own fields (`CardTemplate`'s docs).
        #[serde(default)]
        data: Value,
        /// The header colour, `#rrggbb`; left out, the house colour.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        accent: Option<String>,
    },
    InteractiveHtml {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subcaption: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        /// The kept file its page (`index.html`) came from; none when it
        /// was given inline. The card serves its own copy either way.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        html: Option<AttachmentId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        assets: Vec<CardAsset>,
        /// The picture a link preview shows (1200x630).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        og_attachment: Option<AttachmentId>,
        /// The JSON Schema a `POST /action` body is held to; left out, any
        /// JSON object. It lets each of `actions` through as the body's
        /// `action`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action_schema: Option<Value>,
        /// The actions it declares, by name: a body's `action` is one of
        /// them. With none, its public page wakes no thread.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        actions: Vec<String>,
    },
    Preview {
        preview: PreviewKind,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        source: CardSource,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        og_attachment: Option<AttachmentId>,
    },
}

impl CardPayload {
    pub fn title(&self) -> &str {
        match self {
            CardPayload::Structured { title, .. } | CardPayload::InteractiveHtml { title, .. } | CardPayload::Preview { title, .. } => title,
        }
    }

    /// `structured`, `interactive_html` or `preview`.
    pub fn kind(&self) -> &'static str {
        match self {
            CardPayload::Structured { .. } => "structured",
            CardPayload::InteractiveHtml { .. } => "interactive_html",
            CardPayload::Preview { .. } => "preview",
        }
    }

    /// The template or the preview's kind, if any.
    pub fn subkind(&self) -> Option<&'static str> {
        match self {
            CardPayload::Structured { template, .. } => Some(template.as_str()),
            CardPayload::Preview { preview, .. } => Some(preview.as_str()),
            CardPayload::InteractiveHtml { .. } => None,
        }
    }
}

/// A card as the hub keeps it. Its `token` and `password_hash` never leave
/// the hub but in the link a public card's [`CardView::url`] gives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: CardId,
    /// 128 random bits, base64url: the link's secret.
    pub token: String,
    /// Raised by every change, so screens and sent cards refresh (`?v=`).
    pub version: u32,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub created_by: Actor,
    pub created_at: Millis,
    pub updated_at: Millis,
    pub payload: CardPayload,
    pub visibility: CardVisibility,
    #[serde(default)]
    pub og_mode: CardOgMode,
    /// Argon2id, in its PHC string form.
    #[serde(default)]
    pub password_hash: Option<String>,
    /// The member set that password (approving the link, or sharing it in
    /// the app): an agent changes it only with the member's yes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub password_by_member: bool,
    /// Raised whenever the password is set, changed or cleared: an unlock
    /// cookie signed under an older one no longer opens the card.
    #[serde(default)]
    pub password_epoch: u32,
    #[serde(default)]
    pub expires_at: Option<Millis>,
    #[serde(default)]
    pub revoked_at: Option<Millis>,
}

/// Where a card stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardStatus {
    Active,
    Expired,
    Revoked,
}

impl CardStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CardStatus::Active => "active",
            CardStatus::Expired => "expired",
            CardStatus::Revoked => "revoked",
        }
    }
}

impl Card {
    pub fn status(&self, now: Millis) -> CardStatus {
        if self.revoked_at.is_some() {
            CardStatus::Revoked
        } else if self.expires_at.is_some_and(|at| at <= now) {
            CardStatus::Expired
        } else {
            CardStatus::Active
        }
    }

    pub fn locked(&self) -> bool {
        self.password_hash.is_some()
    }

    /// The card as a tool or a screen sees it: `url` given only for a
    /// public card (`base`: `https://pill.link/c/{hub_id}`, none while the
    /// hub has no relay id).
    pub fn view(&self, now: Millis, base: Option<&str>) -> CardView {
        // A link is given only while it answers: public, active, and with
        // somewhere to serve it.
        let url = match (self.visibility, self.status(now), base) {
            (CardVisibility::PublicLink, CardStatus::Active, Some(base)) => Some(format!("{}/{}/", base.trim_end_matches('/'), self.token)),
            _ => None,
        };
        CardView {
            id: self.id.clone(),
            url,
            version: self.version,
            project: self.project.clone(),
            thread: self.thread.clone(),
            kind: self.payload.kind().to_owned(),
            subkind: self.payload.subkind().map(str::to_owned),
            title: self.payload.title().to_owned(),
            visibility: self.visibility,
            og_mode: self.og_mode,
            password: self.locked(),
            status: self.status(now),
            created_at: self.created_at,
            updated_at: self.updated_at,
            expires_at: self.expires_at,
            revoked_at: self.revoked_at,
        }
    }
}

/// A card as tools and screens see it: never its token's hash or its
/// password's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardView {
    pub id: CardId,
    /// The `pill.link` URL, for a public card alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// `structured`, `interactive_html` or `preview`.
    pub kind: String,
    /// The template, or the preview's kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subkind: Option<String>,
    pub title: String,
    pub visibility: CardVisibility,
    pub og_mode: CardOgMode,
    /// Whether a password guards it.
    pub password: bool,
    pub status: CardStatus,
    pub created_at: Millis,
    pub updated_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<Millis>,
}

/// A card named where it is shown: an In-App chat message's or a channel
/// send's part (PC-3, PC-4). The screen or plugin reads the card itself by
/// its id; `version` says which it was sent at, `url` its public link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardRef {
    pub card: CardId,
    #[serde(default)]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

// ------------------------------------------------- cards on a channel (PC-4)

/// How a Pill card reaches one contact on a channel
/// (`ContactChannel::cards_mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardsMode {
    // Agents read these words (the tool's schema): none names a card app.
    /// Drawn in the chat where that is known to work for them; else its link.
    #[default]
    Auto,
    /// Drawn in the chat wherever the line does that.
    NativeCard,
    /// Always its `pill.link` link, with its rich preview.
    PlainLink,
}

/// How a card goes on a channel: as a native app card, or as its link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardDelivery {
    NativeCard,
    Link,
}

/// What decides how a card reaches someone on a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardRoute {
    /// The line's plugin sends `card` parts.
    pub line_sends_cards: bool,
    /// The line has an iMessage card app set (its `card_app`).
    pub line_has_card_app: bool,
    /// Their own `cards_mode` there; left out, `auto`.
    pub mode: Option<CardsMode>,
    /// Their own `cards_app_installed` there; left out, not known.
    pub app_installed: Option<bool>,
    /// It goes to the member on his own line, not to a contact.
    pub to_member: bool,
}

impl CardRoute {
    /// A native app card only when the line sends cards and has a card
    /// app, they did not ask for links (`plain_link`), and they have the
    /// app: known so (`cards_app_installed`), said so (`native_card`), or
    /// the member himself on the line he set the app up for, unless he
    /// said he has not. Otherwise its link, which works everywhere.
    pub fn delivery(&self) -> CardDelivery {
        let mode = self.mode.unwrap_or_default();
        if !self.line_sends_cards || !self.line_has_card_app || mode == CardsMode::PlainLink {
            return CardDelivery::Link;
        }
        let has_app = match mode {
            CardsMode::NativeCard => true,
            _ if self.to_member => self.app_installed != Some(false),
            _ => self.app_installed == Some(true),
        };
        if has_app {
            CardDelivery::NativeCard
        } else {
            CardDelivery::Link
        }
    }
}

// ------------------------------------------------------------- tool args

/// `card_create`'s arguments. Exactly one of `template`, `html` (or
/// `html_attachment`) and `preview` says what the card is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CardCreate {
    pub title: String,
    /// `in_app_only` (the default, no approval) or `public_link`.
    #[serde(default)]
    pub visibility: CardVisibility,
    /// A structured card's layout; its fields go in `data`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<CardTemplate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// One line the card's bubble shows under its caption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// An interactive card's page, inline (at most 2 MiB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// An interactive card's page, as a kept file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html_attachment: Option<AttachmentId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<CardAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcaption: Option<String>,
    /// The JSON Schema an interactive card's actions are held to: it must
    /// allow `action`, which each carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_schema: Option<Value>,
    /// The actions an interactive card declares, by name: what its public
    /// page may send (each body's `action`). None: it sends nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    /// A preview's kind; its bytes come from `source`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<PreviewKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<CardSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The link preview's picture (1200x630) for an interactive card or a
    /// preview; a structured card draws its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub og_attachment: Option<AttachmentId>,
    /// Guards the public link: Argon2id, never kept as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// A public link's life, 1 to 365 days (default 7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_days: Option<u32>,
    /// A public link that never expires (only on the member's word).
    #[serde(default)]
    pub no_expiry: bool,
    /// *Hide preview metadata*: the link preview names nothing of it.
    #[serde(default)]
    pub hide_preview_metadata: bool,
    /// The member asked for a public link in this turn, in so many words.
    #[serde(default)]
    pub explicit_user_request: bool,
    /// The answered approval ask a refused call raised, to go ahead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<AskId>,
}

/// `card_update`'s arguments: only the fields named change, and the
/// card's `version` rises.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CardUpdate {
    pub card: CardId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html_attachment: Option<AttachmentId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<Vec<CardAsset>>,
    /// An interactive card's declared actions, replaced; empty: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<String>>,
    /// The JSON Schema its actions are held to, replaced (`{}`: any JSON
    /// object): held with the card's `actions` as when it is made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcaption: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<CardSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub og_attachment: Option<AttachmentId>,
    /// A new password (every unlock so far stops opening it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default)]
    pub clear_password: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_preview_metadata: Option<bool>,
    /// From now: 1 to 365 days.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_days: Option<u32>,
    #[serde(default)]
    pub no_expiry: bool,
    /// `public_link` makes an in-app card public: the gate as for a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<CardVisibility>,
    #[serde(default)]
    pub explicit_user_request: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<AskId>,
}

/// `card_revoke`: the link and every unlock stop working at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardRevoke {
    pub card: CardId,
}

/// `card_list`: a scope's cards, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardList {
    /// Left out: the caller's project (a thread's), or every card (the
    /// member's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<CardStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `card.set_public_links` (the record's): a project's, or with no
/// `project` the Assistant's, blanket approval for public `pill.link`
/// shares. The member's alone: a thread's call applies on his direct word,
/// else is asked of him.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardSetPublicLinks {
    /// Left out: the member's own Assistant line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    pub allow: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Card {
        Card {
            id: CardId::parse("crd_01JD0000000000000000000001").unwrap(),
            token: "AAAAAAAAAAAAAAAAAAAAAA".into(),
            version: 1,
            project: None,
            thread: None,
            created_by: Actor::Hub,
            created_at: 10,
            updated_at: 10,
            payload: CardPayload::Structured { template: CardTemplate::Stat, title: "Weight".into(), subtitle: None, summary: None, data: serde_json::json!({ "value": 81.4 }), accent: None },
            visibility: CardVisibility::PublicLink,
            og_mode: CardOgMode::Rich,
            password_hash: Some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA".into()),
            password_by_member: false,
            password_epoch: 1,
            expires_at: Some(100),
            revoked_at: None,
        }
    }

    /// A view names the link of a public card alone, and never the hash.
    #[test]
    fn a_view_hides_the_hash_and_gives_the_link_of_a_public_card() {
        let mut c = card();
        let view = c.view(50, Some("https://pill.link/c/hub1"));
        assert_eq!(view.url.as_deref(), Some("https://pill.link/c/hub1/AAAAAAAAAAAAAAAAAAAAAA/"));
        assert!(view.password);
        assert_eq!(view.status, CardStatus::Active);
        let text = serde_json::to_string(&view).unwrap();
        assert!(!text.contains("argon2"), "{text}");
        assert_eq!(c.view(100, Some("https://pill.link/c/hub1")).url, None, "expired: no link");
        c.visibility = CardVisibility::InAppOnly;
        assert_eq!(c.view(50, Some("https://pill.link/c/hub1")).url, None);
    }

    #[test]
    fn status_is_revoked_then_expired_then_active() {
        let mut c = card();
        assert_eq!(c.status(99), CardStatus::Active);
        assert_eq!(c.status(100), CardStatus::Expired);
        c.revoked_at = Some(5);
        assert_eq!(c.status(0), CardStatus::Revoked);
    }

    #[test]
    fn the_seven_day_default_is_seven_days() {
        assert_eq!(CARD_PUBLIC_EXPIRY_DEFAULT_MS, i64::from(CARD_EXPIRY_DAYS_DEFAULT) * 86_400_000);
    }

    #[test]
    fn payloads_read_by_kind() {
        let p: CardPayload = serde_json::from_value(serde_json::json!({ "kind": "preview", "preview": "data", "title": "Q3", "source": { "kind": "inline", "data": { "rows": [] } } })).unwrap();
        assert_eq!(p.kind(), "preview");
        assert_eq!(p.subkind(), Some("data"));
        for t in CardTemplate::ALL {
            let back: CardTemplate = serde_json::from_value(serde_json::json!(t.as_str())).unwrap();
            assert_eq!(back, t);
        }
    }

    /// PC-4's delivery rule: a native app card only where the line sends
    /// cards and has a card app, they did not ask for links, and they
    /// have the app; their link everywhere else.
    #[test]
    fn a_card_goes_native_only_where_the_line_and_they_can_show_it() {
        use CardDelivery::{Link, NativeCard};
        let ready = CardRoute { line_sends_cards: true, line_has_card_app: true, mode: None, app_installed: Some(true), to_member: false };
        assert_eq!(ready.delivery(), NativeCard);
        // An unknown contact, by default: the link.
        assert_eq!(CardRoute { app_installed: None, ..ready }.delivery(), Link);
        assert_eq!(CardRoute { app_installed: Some(false), ..ready }.delivery(), Link);
        // Said to have it.
        assert_eq!(CardRoute { app_installed: None, mode: Some(CardsMode::NativeCard), ..ready }.delivery(), NativeCard);
        // Links asked for, whatever else.
        assert_eq!(CardRoute { mode: Some(CardsMode::PlainLink), ..ready }.delivery(), Link);
        // The line cannot.
        assert_eq!(CardRoute { line_sends_cards: false, mode: Some(CardsMode::NativeCard), ..ready }.delivery(), Link);
        assert_eq!(CardRoute { line_has_card_app: false, mode: Some(CardsMode::NativeCard), ..ready }.delivery(), Link);
        // The member on his own line with its app set up: native unless he said not.
        let member = CardRoute { app_installed: None, to_member: true, ..ready };
        assert_eq!(member.delivery(), NativeCard);
        assert_eq!(CardRoute { app_installed: Some(false), ..member }.delivery(), Link);
        assert_eq!(CardRoute { mode: Some(CardsMode::PlainLink), ..member }.delivery(), Link);
        assert_eq!(serde_json::to_value(CardsMode::NativeCard).unwrap(), serde_json::json!("native_card"));
        assert_eq!(serde_json::from_value::<CardsMode>(serde_json::json!("plain_link")).unwrap(), CardsMode::PlainLink);
    }
}
