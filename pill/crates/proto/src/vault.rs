//! Typed vault secrets (VC-1): what kind of secret a name holds (a card, a
//! password, a TOTP key, an API key, the member's own fields), the safe
//! metadata told of one (a card's brand and last four, never its number),
//! who may use a vaulted card without being asked each time
//! ([`VaultPolicy`]), and the E2EE secret intake frames a
//! `secrets.pill.link` form speaks ([`SecretIntake`],
//! [`SecretIntakeReply`]).
//!
//! Nothing here holds a value at rest: a secret's value lives sealed in the
//! hub's `keys.db` alone (`pill_hub::keys`), parsed in wiped buffers
//! (`pill_hub::vault`). These are the shapes and the checks every side
//! shares.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::ProjectId;
use crate::Millis;

/// What a secret's label, and a field's, may be at most, in characters.
pub const SECRET_LABEL_MOST: usize = 80;
/// The most fields a `custom` secret, or a form, may ask for.
pub const SECRET_FIELDS_MOST: usize = 16;
/// A field's key at most, in bytes (`[a-z0-9_.-]`).
pub const SECRET_FIELD_KEY_MOST: usize = 64;
/// A note on a grant at most, in characters.
pub const GRANT_NOTE_MOST: usize = 400;
/// The most projects one card's policy names.
pub const POLICY_PROJECTS_MOST: usize = 64;
/// An intake link lives this long when none is asked (15 minutes).
pub const INTAKE_TTL_DEFAULT_SECS: u64 = 15 * 60;
/// And at most this long (60 minutes).
pub const INTAKE_TTL_MOST_SECS: u64 = 60 * 60;
/// What an intake link's token begins with.
pub const INTAKE_TOKEN_PREFIX: &str = "sit_";
/// The wire feature a node says once it fills a vaulted card's field into
/// a page itself ([`crate::wire::HubFrame::VaultCardFill`]). A node without
/// it is never sent one.
pub const VAULT_CARD_FILL_FEATURE: &str = "vault_card_fill";
/// What a hub that offers the Vault password says in its welcome
/// ([`crate::client::Welcome::features`]): `vault_password` in
/// [`crate::features::PRODUCT_FEATURES`], offered by every hub but one told
/// to leave it out (`PILL_HUB_FEATURES=-vault_password`, unless
/// `PILL_HUB_VAULT_PASSWORD=1` turns it on by itself).
pub const VAULT_PASSWORD_FEATURE: &str = "feat:vault_password";
/// A Vault password at least, in bytes.
pub const VAULT_PASSWORD_LEAST: usize = 8;
/// And at most: a longer one is refused, never cut.
pub const VAULT_PASSWORD_MOST: usize = 1024;
/// How long one unlock given a thread lasts, unused (4 hours).
pub const VAULT_UNLOCK_TTL_MS: Millis = 4 * 60 * 60 * 1000;
/// How long Settings stays unlocked with nothing done in it (15 minutes).
pub const VAULT_SETTINGS_IDLE_MS: Millis = 15 * 60 * 1000;
/// What a Settings unlock's token begins with.
pub const VAULT_SETTINGS_TOKEN_PREFIX: &str = "vsu_";
/// The assistant's picture on a form at most, in bytes: a larger one is left
/// out, so its base64 (about 683 KiB) and the rest of the reply stay under
/// the 1 MiB one message of a form's line may hold.
pub const SECRET_INTAKE_PICTURE_MOST: usize = 512 * 1024;
/// The most wrong passwords one unlock link takes before it is spent.
pub const VAULT_UNLOCK_TRIES_MOST: u32 = 3;
/// A `vault_unlock` part's `reason` at most, in characters.
pub const VAULT_UNLOCK_REASON_MOST: usize = 200;
/// A `vault_unlock` part's `target` at most, in characters.
pub const VAULT_UNLOCK_TARGET_MOST: usize = 253;
/// The product feature that offers a `card_save` part
/// ([`crate::features::PRODUCT_FEATURES`]): a vaulted card put on file with
/// a merchant, on an approval of its own. A hub that does not say it lists
/// the kind in no tool and raises none.
pub const VAULT_CARD_SAVE_FEATURE: &str = "vault_card_save";
/// What saying yes to a `card_save` part risks, word for word on every
/// screen and form that asks it (the app's copy is `CARD_SAVE_RISK` in
/// `secret-form/vaultWords.ts`; its tests hold the two alike). It names no
/// merchant on purpose: a name is the asker's to write, and one could turn
/// the sentence into its opposite.
pub const CARD_SAVE_RISK: &str = "The merchant can charge this card later, for any amount, and Pill can't stop it.";
/// A `card_save` part's `vendor` at most, in characters.
pub const CARD_SAVE_VENDOR_MOST: usize = 80;
/// A `card_save` part's `purpose` at most, in characters.
pub const CARD_SAVE_PURPOSE_MOST: usize = 200;
/// A `card_save` part's `billing_terms` at most, in characters.
pub const CARD_SAVE_TERMS_MOST: usize = 120;
/// What a yes given with the Vault password says it came through: the
/// hub's alone to say, once the password opened the vault. With the
/// password on, a `vault_unlock` or `card_save` part and a spend naming a
/// card take no other yes.
pub const VAULT_UNLOCK_THROUGH: &str = "vault_password";

/// What kind of secret a name holds. `generic` is every secret kept before
/// kinds were (a plain value): one kept with no kind reads as it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretKind {
    #[default]
    Generic,
    ApiKey,
    Password,
    Totp,
    Card,
    Custom,
}

impl SecretKind {
    pub const ALL: [SecretKind; 6] = [SecretKind::Generic, SecretKind::ApiKey, SecretKind::Password, SecretKind::Totp, SecretKind::Card, SecretKind::Custom];

    pub fn as_str(self) -> &'static str {
        match self {
            SecretKind::Generic => "generic",
            SecretKind::ApiKey => "api_key",
            SecretKind::Password => "password",
            SecretKind::Totp => "totp",
            SecretKind::Card => "card",
            SecretKind::Custom => "custom",
        }
    }

    pub fn parse(text: &str) -> Option<SecretKind> {
        SecretKind::ALL.into_iter().find(|kind| kind.as_str() == text.trim())
    }

    /// Whether its value is a plain string (`generic`, `api_key`): what a
    /// job's or a routine's secret env takes as it is. Every other kind is
    /// sealed as typed JSON.
    pub fn is_plain(self) -> bool {
        matches!(self, SecretKind::Generic | SecretKind::ApiKey)
    }
}

/// How a form field is typed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretFieldInput {
    #[default]
    Secret,
    Text,
    CardNumber,
    Expiry,
    Cvv,
    Totp,
    Multiline,
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

/// One field a typed secret's form asks for (a `custom` secret's own).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretFieldSpec {
    /// `[a-z0-9_.-]`, 1 to 64 bytes.
    pub key: String,
    /// What the member sees, at most 80 characters.
    pub label: String,
    #[serde(default)]
    pub input: SecretFieldInput,
    #[serde(default = "yes")]
    pub required: bool,
}

/// Whether `label` is a label: 1 to 80 characters, none of them a control
/// or format character (no line breaks, bidi overrides or zero widths).
pub fn label_ok(label: &str) -> bool {
    let count = label.chars().count();
    (1..=SECRET_LABEL_MOST).contains(&count) && !label.trim().is_empty() && !label.chars().any(|c| c.is_control() || crate::outward::is_format(c))
}

/// Whether `key` is a field's key: `[a-z0-9_.-]`, 1 to 64 bytes.
pub fn field_key_ok(key: &str) -> bool {
    !key.is_empty() && key.len() <= SECRET_FIELD_KEY_MOST && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
}

/// A form's fields, checked: at most 16, each key and label good, no key
/// twice. Why not, in one line naming the field.
pub fn check_fields(fields: &[SecretFieldSpec]) -> Result<(), String> {
    if fields.len() > SECRET_FIELDS_MOST {
        return Err(format!("at most {SECRET_FIELDS_MOST} fields"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for field in fields {
        if !field_key_ok(&field.key) {
            return Err(format!("a field's key is `[a-z0-9_.-]`, 1 to {SECRET_FIELD_KEY_MOST} bytes: `{}` is not", field.key.chars().take(64).collect::<String>()));
        }
        if !label_ok(&field.label) {
            return Err(format!("field `{}`: a label is 1 to {SECRET_LABEL_MOST} characters on one line", field.key));
        }
        if !seen.insert(field.key.as_str()) {
            return Err(format!("field `{}` is named twice", field.key));
        }
    }
    Ok(())
}

/// Whether `digits` (ASCII digits alone) pass the Luhn check.
pub fn luhn_ok(digits: &str) -> bool {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    for (i, b) in digits.bytes().rev().enumerate() {
        let mut d = u32::from(b - b'0');
        if i % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    sum.is_multiple_of(10)
}

/// Whether `digits` is a card number: 12 to 19 ASCII digits that pass the
/// Luhn check.
pub fn card_number_ok(digits: &str) -> bool {
    (12..=19).contains(&digits.len()) && luhn_ok(digits)
}

/// A card's brand from its number's first digits (IIN ranges): `visa`,
/// `mastercard`, `amex`, `discover`, `jcb`, `diners`, `unionpay`, else
/// `card`. Reads no more than the first six digits.
pub fn card_brand(digits: &str) -> &'static str {
    let lead = |n: usize| digits.get(..n).and_then(|s| s.parse::<u32>().ok());
    let in_range = |n: usize, lo: u32, hi: u32| lead(n).is_some_and(|v| (lo..=hi).contains(&v));
    if digits.starts_with("34") || digits.starts_with("37") {
        "amex"
    } else if in_range(2, 51, 55) || in_range(4, 2221, 2720) {
        "mastercard"
    } else if digits.starts_with("6011") || digits.starts_with("65") || in_range(3, 644, 649) {
        "discover"
    } else if in_range(4, 3528, 3589) {
        "jcb"
    } else if digits.starts_with("36") || digits.starts_with("38") || digits.starts_with("39") || in_range(3, 300, 305) {
        "diners"
    } else if digits.starts_with("62") {
        "unionpay"
    } else if digits.starts_with('4') {
        "visa"
    } else {
        "card"
    }
}

/// Whether a card's expiry is one: month 1 to 12, year 2000 to 2099.
pub fn expiry_ok(month: u32, year: u32) -> bool {
    (1..=12).contains(&month) && (2000..=2099).contains(&year)
}

/// Whether `cvv` is a card's security code: 3 or 4 ASCII digits.
pub fn cvv_ok(cvv: &str) -> bool {
    (3..=4).contains(&cvv.len()) && cvv.bytes().all(|b| b.is_ascii_digit())
}

/// The safe metadata of a vaulted card: never its number or its code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardMeta {
    pub brand: String,
    pub last4: String,
    pub exp_month: u32,
    pub exp_year: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cardholder: String,
}

/// One field of a vaulted card that may be filled into a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardField {
    Cardholder,
    CardNumber,
    /// `MM/YY`.
    CardExpiry,
    CardExpMonth,
    CardExpYear,
    CardCvv,
    /// A field of a newer side's, never filled (and never advertised).
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl CardField {
    pub fn as_str(self) -> &'static str {
        match self {
            CardField::Cardholder => "cardholder",
            CardField::CardNumber => "card_number",
            CardField::CardExpiry => "card_expiry",
            CardField::CardExpMonth => "card_exp_month",
            CardField::CardExpYear => "card_exp_year",
            CardField::CardCvv => "card_cvv",
            CardField::Unknown => "unknown",
        }
    }
}

// ------------------------------------------------------------- policies

/// Whether a card's use is asked each time or granted outright.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GrantMode {
    /// Every use is asked (`spend` naming the card), the default.
    #[default]
    AskEachTime,
    /// Used without asking, within `max_amount_minor` when one is set.
    Blanket,
}

/// One grant of a card: to the owner's assistant, or to a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GrantRule {
    #[serde(default)]
    pub mode: GrantMode,
    /// The most one use may spend, in minor units, with `currency`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_amount_minor: Option<i64>,
    /// ISO 4217, upper case (`EUR`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl GrantRule {
    pub fn is_blanket(&self) -> bool {
        self.mode == GrantMode::Blanket
    }

    /// Whether it grants and says nothing: what one left out is.
    pub fn is_plain(&self) -> bool {
        self.mode == GrantMode::AskEachTime && self.max_amount_minor.is_none() && self.note.is_empty()
    }

    fn check(&self, whose: &str) -> Result<(), String> {
        if self.max_amount_minor.is_some_and(|most| most <= 0) {
            return Err(format!("{whose}: `max_amount_minor` is above zero"));
        }
        if let Some(currency) = &self.currency {
            if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(format!("{whose}: `currency` is three upper-case letters (`EUR`)"));
            }
        }
        if self.max_amount_minor.is_some() != self.currency.is_some() {
            return Err(format!("{whose}: `max_amount_minor` and `currency` go together"));
        }
        if self.note.chars().count() > GRANT_NOTE_MOST || self.note.chars().any(|c| c.is_control() && c != '\n') {
            return Err(format!("{whose}: a note is at most {GRANT_NOTE_MOST} characters"));
        }
        Ok(())
    }
}

/// Who may use one vaulted secret (a card) without being asked each time,
/// and whether the owner's channels may approve a use. Kept on the
/// workspace (`Workspace::vault_policies`), set by the owner alone
/// (`secret.set_policy`). A secret with none asks each time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultPolicy {
    /// The vault secret's name.
    pub secret: String,
    /// The owner's Personal Assistant.
    #[serde(default)]
    pub assistant: GrantRule,
    /// Whether the owner's assistant may approve a `spend` naming this
    /// card on the owner's word in a channel (iMessage, Telegram...).
    #[serde(default)]
    pub channels_may_approve: bool,
    /// Home's other threads: work in no project, outside every sealed
    /// compartment, that is not the assistant's own (AVW-1).
    #[serde(default, skip_serializing_if = "GrantRule::is_plain")]
    pub home: GrantRule,
    /// Projects, each with its grant. A project left out asks each time.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<ProjectId, GrantRule>,
    /// Whether open projects are told it is there (metadata alone) in
    /// `secrets_list`.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub allow_projects_list: bool,
    /// A login's (VS-1): it fills only on pages of these domains (and
    /// their subdomains), narrowing its own urls further; none: its urls
    /// alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_domains: Vec<String>,
    /// Let its policy go, whatever the rest says: the secret has none (a
    /// synced login then has its source's default). Without it, a synced
    /// login's `ask_each_time` is kept as its own (VS-1R2).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear: bool,
    /// Settings' unlock (`vault.settings_unlock`), needed while a Vault
    /// password is on: taken out by the hub, never kept.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// What a secret with no policy has: every use asked, no channel
/// approves, open projects told of it (as `allow_projects_list` reads when
/// left out).
impl Default for VaultPolicy {
    fn default() -> VaultPolicy {
        VaultPolicy { secret: String::new(), assistant: GrantRule::default(), channels_may_approve: false, home: GrantRule::default(), projects: BTreeMap::new(), allow_projects_list: true, allow_domains: Vec::new(), clear: false, settings_token: None }
    }
}

impl VaultPolicy {
    /// Checked as `secret.set_policy` takes it.
    pub fn check(&self) -> Result<(), String> {
        if !crate::ask::secret_name_ok(&self.secret) {
            return Err("`secret` is a kept secret's name".into());
        }
        self.assistant.check("assistant")?;
        self.home.check("home")?;
        if self.projects.len() > POLICY_PROJECTS_MOST {
            return Err(format!("at most {POLICY_PROJECTS_MOST} projects"));
        }
        for (project, rule) in &self.projects {
            rule.check(project.as_str())?;
        }
        if self.allow_domains.len() > VAULT_SCOPE_MOST {
            return Err(format!("`allow_domains`: at most {VAULT_SCOPE_MOST}"));
        }
        if let Some(domain) = self.allow_domains.iter().find(|domain| !domain_ok(domain)) {
            return Err(format!("`{domain}` is no domain (`example.com`)"));
        }
        Ok(())
    }

    /// Whether it grants nothing (every use asked, no channel approves,
    /// projects told): what a secret with no policy has, so it is kept as
    /// none.
    pub fn is_plain(&self) -> bool {
        self.assistant.is_plain() && self.home.is_plain() && !self.channels_may_approve && self.allow_projects_list && self.allow_domains.is_empty() && self.projects.values().all(GrantRule::is_plain)
    }

    /// The grant a caller has: the assistant's, a project's, or, in no
    /// project, Home's. That work in no project is Home's at all (and not a
    /// project's helper, nor behind a sealed wall) is the hub's to tell.
    pub fn grant_for(&self, project: Option<&ProjectId>, assistant: bool) -> Option<&GrantRule> {
        match (assistant, project) {
            (true, _) => Some(&self.assistant),
            (false, Some(project)) => self.projects.get(project),
            (false, None) => Some(&self.home),
        }
    }
}

/// A policy's summary for one caller, as `secrets_list` tells it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PolicySeen {
    pub mode: GrantMode,
    pub channels_may_approve: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_amount_minor: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

// ------------------------------------------------------------- commands

/// `secret.save`: the owner keeps a typed secret (a card, a password...)
/// in the vault, from Settings or the local import. Its value is taken out
/// by the hub before anything is written: never serialized, never in a
/// schema, never shown by `Debug`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SecretSave {
    pub name: String,
    #[serde(default)]
    pub kind: SecretKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The value: a string for `generic` and `api_key`, else the typed
    /// JSON payload, as a string.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub value: Option<crate::dictation::PastedKey>,
    /// `workspace` (the default) or `project:<id>`: who reaches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Write over one kept under the name already. What the owner's client
    /// is never shown of it stays, where the new one is of its kind and
    /// leaves it out or blank: a `password`'s notes and TOTP key
    /// (`totp_uri`), a `card`'s billing details and notes. Every other field,
    /// one cleared included, is the new value's, and so is the whole of any
    /// other kind, or of one written over another kind. Refused, with nothing
    /// written, where what is kept cannot be read to tell. A synced login is
    /// changed the same way, and is then owed to its manager. `pill-hub
    /// vault-import --replace` is this.
    #[serde(default)]
    pub replace: bool,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `secret.delete`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretDelete {
    pub name: String,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `secret.store` (AVW-1): a thread keeps a credential it was given or made
/// (a service login, an API key, a TOTP key) in the vault, or writes a new
/// version over one an agent made (`replace`). Never a payment card. Its
/// value is taken out by the hub before anything is written: never
/// serialized, never shown by `Debug`, never said back.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SecretStore {
    /// No spaces (`acme/login`).
    pub name: String,
    #[schemars(schema_with = "stored_kind_schema")]
    pub kind: SecretKind,
    /// 1 to 80 characters. Left out on `replace`: kept as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `password`: JSON {username, password, urls, totp_uri, notes}. `custom`:
    /// JSON {fields: {key: value}}. `totp`: an otpauth:// URI or key. Else
    /// plain text.
    #[serde(skip_serializing, deserialize_with = "stored_value")]
    #[schemars(with = "String")]
    pub value: crate::dictation::PastedKey,
    /// Write a new version over one an agent of this project (or of Home)
    /// made; the one before is kept for the owner.
    #[serde(default)]
    pub replace: bool,
}

impl std::fmt::Debug for SecretStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretStore").field("name", &self.name).field("kind", &self.kind).field("label", &self.label).field("value", &"[redacted]").field("replace", &self.replace).finish()
    }
}

/// The kinds an agent may keep: every one but a payment card, which a
/// call naming is still read as, so it is told why it is refused.
pub const STORED_KINDS: [SecretKind; 5] = [SecretKind::Password, SecretKind::ApiKey, SecretKind::Totp, SecretKind::Generic, SecretKind::Custom];

fn stored_kind_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "enum": STORED_KINDS.map(SecretKind::as_str) })
}

/// A stored value as a model sends it: text, or a typed one's JSON object
/// written out as an object, read as the text it stands for. Anything else
/// is refused in fixed words: serde's own would say a number back, and that
/// may be the secret.
fn stored_value<'de, D: serde::Deserializer<'de>>(from: D) -> Result<crate::dictation::PastedKey, D::Error> {
    use serde::de::{Error, MapAccess, Visitor};
    struct Text;
    const WANTED: &str = "a secret's `value` is text: write a number in quotes, and a login or custom fields as a JSON object";
    impl<'de> Visitor<'de> for Text {
        type Value = crate::dictation::PastedKey;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a secret's value, as text")
        }
        fn visit_str<E: Error>(self, text: &str) -> Result<Self::Value, E> {
            Ok(crate::dictation::PastedKey(text.to_owned()))
        }
        fn visit_string<E: Error>(self, text: String) -> Result<Self::Value, E> {
            Ok(crate::dictation::PastedKey(text))
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut fields = serde_json::Map::new();
            while let Some((key, value)) = map.next_entry::<String, Value>()? {
                fields.insert(key, value);
            }
            let mut fields = Value::Object(fields);
            let text = fields.to_string();
            wipe(&mut fields);
            Ok(crate::dictation::PastedKey(text))
        }
        fn visit_bool<E: Error>(self, _: bool) -> Result<Self::Value, E> {
            Err(E::custom(WANTED))
        }
        fn visit_i64<E: Error>(self, _: i64) -> Result<Self::Value, E> {
            Err(E::custom(WANTED))
        }
        fn visit_u64<E: Error>(self, _: u64) -> Result<Self::Value, E> {
            Err(E::custom(WANTED))
        }
        fn visit_i128<E: Error>(self, _: i128) -> Result<Self::Value, E> {
            Err(E::custom(WANTED))
        }
        fn visit_u128<E: Error>(self, _: u128) -> Result<Self::Value, E> {
            Err(E::custom(WANTED))
        }
        fn visit_f64<E: Error>(self, _: f64) -> Result<Self::Value, E> {
            Err(E::custom(WANTED))
        }
        fn visit_unit<E: Error>(self) -> Result<Self::Value, E> {
            Err(E::custom(WANTED))
        }
        fn visit_none<E: Error>(self) -> Result<Self::Value, E> {
            Err(E::custom(WANTED))
        }
    }
    from.deserialize_any(Text)
}

/// Every string in `value` written over in memory.
fn wipe(value: &mut Value) {
    match value {
        Value::String(text) => zeroize::Zeroize::zeroize(text),
        Value::Array(list) => list.iter_mut().for_each(wipe),
        Value::Object(map) => map.values_mut().for_each(wipe),
        _ => {}
    }
}

/// `secret.restore_version` (AVW-1): the owner puts an earlier version of
/// an agent-made secret back, as a new version; the one it takes the place
/// of is kept beside the others.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretRestoreVersion {
    pub name: String,
    /// One `secret.history` lists.
    pub version: u64,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `secret.set_owner` (AVW-1): the owner says whose a kept secret is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretSetOwner {
    pub name: String,
    /// `workspace`, `home` or `project:<id>`: who reaches it.
    pub owner: String,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `secret.history` (AVW-1): the earlier versions kept of one secret, by
/// their safe metadata. The member's app's alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretHistoryArgs {
    pub name: String,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// What a one-use E2EE form is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretIntakeMode {
    // Said on the field that takes it, not here: a description on each word
    // would cost every thread's tool list.
    #[default]
    Intake,
    VaultUnlock,
    VaultPasswordSetup,
    /// A `pill.link` card's share, approved or declined (PC-2 N3d).
    CardApprove,
}

/// [`SecretIntakeLink::mode`] as a tool lists it: the words worth saying. A
/// hub that offers no Vault password, or no cards, takes theirs out
/// (`Catalog::without_vault_password`, `Catalog::without_cards`).
fn intake_mode_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "enum": ["vault_unlock", "vault_password_setup", SecretIntakeMode::CARD_APPROVE] })
}

impl SecretIntakeMode {
    /// [`SecretIntakeMode::CardApprove`], as it is written.
    pub const CARD_APPROVE: &'static str = "card_approve";

    pub fn is_intake(&self) -> bool {
        *self == SecretIntakeMode::Intake
    }
}

/// `secret.intake_link`: a one-use E2EE form link the member opens to type
/// a secret in, never in a chat.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SecretIntakeLink {
    // What else a form is for, left out for a secret's (`intake`): an
    // unlock names its `ask` and `part`, as its refusal and `secrets_list`
    // say. Said in as few bytes as it takes: every worker is listed it
    // where a Vault password is offered (`hub/tests/tool_budgets.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "intake_mode_schema")]
    pub mode: Option<SecretIntakeMode>,
    /// An open ask's `secret` part the form answers (with `part`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<crate::ids::AskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Without an ask: the name it is kept under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_kind: Option<SecretKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What it is for, shown on the form.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub what: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<SecretFieldSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<crate::ask::SecretAskScope>,
    /// 60 to 3600; 900 left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_secs: Option<u64>,
}

/// `secret.totp_code`: the current code of a vaulted TOTP key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretTotpCode {
    pub name: String,
    /// A synced item's code, or a login's own TOTP key's (VS-1): an
    /// approved ask naming it, when no blanket grant covers the caller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<crate::ids::AskId>,
}

/// `secret.card_fill`: one field of a vaulted card typed into a page by the
/// node, never told to the caller.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SecretCardFill {
    /// The card's vault name.
    pub card: String,
    pub field: CardField,
    /// The machine whose browser it fills; left out: the thread's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<crate::ids::NodeId>,
    /// Required: the tab it fills, a `targetId` from `dia_tab_create`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// A CSS selector; left out: the focused field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    /// Only a frame whose host is, or ends with, this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    /// An approved `spend` or `card_save` ask naming the card; left out: a
    /// blanket grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<crate::ids::AskId>,
    /// Part id of `ask` when it holds more than one approved part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// What is paid, in minor units: required on a capped grant, held to
    /// a spend's approved amount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_minor: Option<i64>,
    /// ISO 4217 (`EUR`), with `amount_minor`; alone, still held to the
    /// spend's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

// ------------------------------------------------- intake (client <-> hub)

/// From a `secrets.pill.link` form, in place of a hello: the form's spec,
/// or the secret typed in. The line closes after its answer, and at once
/// on any refusal. Never a device's line: no rows, feed or command.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SecretIntake {
    GetSpec {
        token: String,
        /// The hub's key the link named (`#k=`): a link of another hub's is
        /// refused before its token is looked up.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hub_key: Option<String>,
    },
    Submit {
        token: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hub_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// A string for `generic`/`api_key`, else the typed payload; for an
        /// unlock or a setup, the Vault password (or recovery key); for a
        /// card's share, `{ "choice": …, "password"?: … }`.
        #[serde(default)]
        payload: Value,
        /// An unlock's: say no, with no password.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        deny: bool,
        /// An unlock's: `payload` is the recovery key.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        use_recovery_key: bool,
    },
}

impl SecretIntake {
    pub fn token(&self) -> &str {
        match self {
            SecretIntake::GetSpec { token, .. } | SecretIntake::Submit { token, .. } => token,
        }
    }

    pub fn hub_key(&self) -> Option<&str> {
        match self {
            SecretIntake::GetSpec { hub_key, .. } | SecretIntake::Submit { hub_key, .. } => hub_key.as_deref(),
        }
    }
}

/// A form's frame whose payload (what was typed) is written over in memory
/// as it goes, whichever way it does.
pub struct WipedIntake(pub SecretIntake);

impl WipedIntake {
    fn wipe(&mut self) {
        if let SecretIntake::Submit { payload, .. } = &mut self.0 {
            wipe_json(payload);
        }
    }
}

impl Drop for WipedIntake {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// Never the token or the payload: a frame printed is a frame logged.
impl std::fmt::Debug for SecretIntake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SecretIntake::GetSpec { .. } => f.write_str("SecretIntake::GetSpec(..)"),
            SecretIntake::Submit { .. } => f.write_str("SecretIntake::Submit(..)"),
        }
    }
}

/// What an intake form is shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecretIntakeSpec {
    pub title: String,
    pub what: String,
    /// Who asks: a thread's title, or the owner's assistant.
    pub requester: String,
    pub name: String,
    pub secret_kind: SecretKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub fields: Vec<SecretFieldSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<crate::ask::SecretAskScope>,
    pub expires_at: Millis,
    /// What the form is for.
    #[serde(default, skip_serializing_if = "SecretIntakeMode::is_intake")]
    pub mode: SecretIntakeMode,
    /// An unlock's: what the item is unlocked for, and where.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<VaultUnlockAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// A spend's, in minor units, with its currency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// A `card_save` part's terms, in the asker's words. The form that knows
    /// it draws these; one from before shows `what`, which the hub makes
    /// [`CARD_SAVE_RISK`] here, and `target`, the merchant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_save: Option<CardSaveSpec>,
    /// The card's label (`Visa 4242`), never its number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_label: Option<String>,
    /// An unlock's: how many wrong passwords it still takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempts_remaining: Option<u32>,
    /// The workspace assistant's name (`Workspace::effective_assistant_name`),
    /// said on the form as where the secret goes (`Send to {name}`). None
    /// from a hub before it: the form names the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_name: Option<String>,
    /// The assistant's picture, as `data:image/...;base64,...`, where one is
    /// set and holds at most [`SECRET_INTAKE_PICTURE_MOST`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_picture: Option<String>,
    /// A card's share, as it stands now ([`SecretIntakeMode::CardApprove`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<CardApprovalSpec>,
}

/// Who a vaulted card is put on file with, why, and what they say they will
/// charge ([`crate::ask::PartSpec::CardSave`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardSaveSpec {
    pub vendor: String,
    pub purpose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_terms: Option<String>,
}

/// A card's share as its approval form shows it: the hub's own record of
/// the link's terms, read each time the form asks, never an agent's words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardApprovalSpec {
    /// The card's title and kind (`stat`, `interactive_html`), as the hub
    /// drew it.
    pub title: String,
    pub kind: String,
    /// None: the link never ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_days: Option<u32>,
    /// The same in words: `In 7 days`, `Never`.
    pub expires_label: String,
    /// Whose password the link has as asked; none: it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<crate::cards::PasswordBy>,
    /// The member's own password is taken off, or replaced by the agent's.
    #[serde(default)]
    pub replaces_yours: bool,
    /// The link's preview names nothing of the card.
    #[serde(default)]
    pub preview_hidden: bool,
    /// The link is out already: a no leaves it out, and only keeping the
    /// card in Pill takes it down.
    #[serde(default)]
    pub already_public: bool,
    /// The answers its ask takes now, in order.
    pub options: Vec<CardApprovalOption>,
}

/// One answer to a card's share: `allow_once`, `always` (only where its ask
/// offers it), `in_app_only` or `decline`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardApprovalOption {
    pub id: String,
    pub label: String,
}

/// What a form's submit kept: never the value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecretIntakeKept {
    pub name: String,
    pub kind: SecretKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
    /// An unlock's: until when the thread may use it, once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlocked_until: Option<Millis>,
    /// An unlock, or a card's share, said no to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub denied: bool,
    /// A setup's one-time recovery key: shown on the form alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_key: Option<OneTimeSecret>,
}

/// The hub's answer to a [`SecretIntake`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecretIntakeReply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<SecretIntakeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<SecretIntakeKept>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl SecretIntakeReply {
    pub fn refused(error: impl Into<String>) -> SecretIntakeReply {
        SecretIntakeReply { ok: false, spec: None, kept: None, error: Some(error.into()) }
    }
}

/// The URL an intake link opens: `secrets.pill.link/<hub_id>` for the
/// default relay (or `secrets_url` when the owner set one), else the
/// relay's own `/secret/<hub_id>`, else the hub's own `/secret`; the hub's
/// key and the token ride after the `#`, which no server is sent.
pub fn intake_url(relay_origin: Option<&str>, hub_id: Option<&str>, relay_key: Option<&str>, secrets_url: Option<&str>, direct_base: &str, direct_key: &str, token: &str) -> String {
    match (relay_origin, hub_id, relay_key) {
        (Some(origin), Some(hub_id), Some(key)) => {
            let origin = origin.trim_end_matches('/');
            match secrets_url.map(|url| url.trim_end_matches('/')).filter(|url| !url.is_empty()) {
                Some(url) => format!("{url}/{hub_id}#k={key}&t={token}"),
                None if origin == crate::places::DEFAULT_RELAY => format!("{DEFAULT_SECRETS_ORIGIN}/{hub_id}#k={key}&t={token}"),
                None => format!("{origin}/secret/{hub_id}#k={key}&t={token}"),
            }
        }
        _ => format!("{}/secret#k={direct_key}&t={token}", direct_base.trim_end_matches('/')),
    }
}

/// The hosted secret form's own origin, apart from the app's.
pub const DEFAULT_SECRETS_ORIGIN: &str = "https://secrets.pill.link";

// ------------------------------------------- Vault password (VP-1)

/// Whether a Vault password locks the vault, kept on the workspace
/// (`Workspace::vault_lock`): never the password or anything made from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultLockSettings {
    #[serde(default)]
    pub enabled: bool,
    /// Whether a one-use link may unlock an item from a channel; false:
    /// the app's Inbox alone.
    #[serde(default = "yes")]
    pub channels_may_unlock: bool,
}

impl Default for VaultLockSettings {
    fn default() -> VaultLockSettings {
        VaultLockSettings { enabled: false, channels_may_unlock: true }
    }
}

impl VaultLockSettings {
    pub fn is_default(&self) -> bool {
        *self == VaultLockSettings::default()
    }
}

/// What a vault item is unlocked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VaultUnlockAction {
    /// `secret_card_fill`.
    CardFill,
    /// `secret_login_fill`.
    LoginFill,
    /// `secret_totp_code`, once.
    Totp,
    /// One `job_start`'s `secrets`.
    // A plain secret's value, or a login's password alone, where the hub gives
    // a job one.
    SecretEnv,
    /// Whichever of these its kind takes.
    #[default]
    Use,
}

impl VaultUnlockAction {
    pub fn as_str(self) -> &'static str {
        match self {
            VaultUnlockAction::CardFill => "card_fill",
            VaultUnlockAction::LoginFill => "login_fill",
            VaultUnlockAction::Totp => "totp",
            VaultUnlockAction::SecretEnv => "secret_env",
            VaultUnlockAction::Use => "use",
        }
    }

    /// The use this is of an item of `kind` (`has_totp`: a login with its
    /// own TOTP key): `use` made its kind's own. None where the kind has no
    /// such use; a `custom` secret has none at all.
    pub fn of_kind(self, kind: SecretKind, has_totp: bool) -> Option<VaultUnlockAction> {
        use VaultUnlockAction as A;
        match (kind, self) {
            (SecretKind::Card, A::CardFill | A::Use) => Some(A::CardFill),
            (SecretKind::Password, A::LoginFill | A::Use) => Some(A::LoginFill),
            (SecretKind::Password, A::Totp) if has_totp => Some(A::Totp),
            // Its password alone, as one job's variable: asked for by name,
            // never what `use` is taken for.
            (SecretKind::Password, A::SecretEnv) => Some(A::SecretEnv),
            (SecretKind::Totp, A::Totp | A::Use) => Some(A::Totp),
            (SecretKind::Generic | SecretKind::ApiKey, A::SecretEnv | A::Use) => Some(A::SecretEnv),
            _ => None,
        }
    }
}

/// A value the hub tells once, straight to the owner's own screen (a
/// recovery key, a Settings unlock's token): never shown by `Debug`, and
/// wiped when dropped.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct OneTimeSecret(pub String);

impl OneTimeSecret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for OneTimeSecret {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

impl std::fmt::Debug for OneTimeSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OneTimeSecret(..)")
    }
}

/// Whether a command's arguments may hold a Vault password, a recovery key,
/// Settings' token or a kept item's value: every one of the vault's, and an
/// answer in Inbox (one gives a secret an ask is for). Its arguments are
/// never kept nor hashed as they came, only as the command is written (which
/// leaves each of those out), and wiped once it is read.
pub fn guarded_command(name: &str) -> bool {
    name.starts_with("vault.") || name.starts_with("secret.") || matches!(name, "ask.answer" | "ask.answer_many")
}

/// Whether a read's arguments may hold Settings' token.
pub fn guarded_read(name: &str) -> bool {
    matches!(name, "secrets.list" | crate::reads::SECRET_HISTORY_READ)
}

/// Whether the answer to a command may hold what is told once (a recovery
/// key, Settings' token, a link's token, a code), or it was given the Vault
/// password: kept for a repeat of its id only a short while, and wiped then.
pub fn told_once_command(name: &str) -> bool {
    name.starts_with("vault.password_") || matches!(name, "vault.settings_unlock" | "vault.unlock_for_ask" | "vault.replace_secret_for_ask" | "secret.intake_link" | "secret.totp_code")
}

/// Bytes that hold a secret, written over in memory once they go.
pub struct WipedBytes(pub Vec<u8>);

impl WipedBytes {
    fn wipe(&mut self) {
        wipe_bytes(&mut self.0);
    }
}

impl AsRef<[u8]> for WipedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for WipedBytes {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl std::fmt::Debug for WipedBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WipedBytes({} bytes)", self.0.len())
    }
}

/// Writes over bytes that held a secret.
pub fn wipe_bytes(bytes: &mut [u8]) {
    zeroize::Zeroize::zeroize(bytes);
}

/// Writes over every string in a JSON tree before it goes.
pub fn wipe_json(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => zeroize::Zeroize::zeroize(text),
        serde_json::Value::Array(items) => items.iter_mut().for_each(wipe_json),
        serde_json::Value::Object(map) => map.values_mut().for_each(wipe_json),
        _ => {}
    }
}

/// `vault.lock_status`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultLockStatus {
    /// Settings' unlock, to be told whether it still holds.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `vault.password_enable`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultPasswordEnable {
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub password: Option<crate::dictation::PastedKey>,
}

/// `vault.password_change`: the current password or the recovery key, and
/// the new password.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultPasswordChange {
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub current_password: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub recovery_key: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub new_password: Option<crate::dictation::PastedKey>,
    /// Make a new recovery key too; the one before opens nothing more.
    #[serde(default)]
    pub rotate_recovery_key: bool,
}

/// `vault.password_disable`: the password or the recovery key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultPasswordDisable {
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub password: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub recovery_key: Option<crate::dictation::PastedKey>,
}

/// `vault.password_set_options`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultPasswordSetOptions {
    pub channels_may_unlock: bool,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `vault.settings_unlock`: the password or the recovery key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSettingsUnlock {
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub password: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub recovery_key: Option<crate::dictation::PastedKey>,
}

/// `vault.settings_lock`: this unlock ended; with no token, every one of
/// the owner's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSettingsLock {
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `vault.unlock_for_ask`: the owner's yes to a `vault_unlock` part, a
/// `card_save` part, or a spend naming a card, with the password (or the recovery key) in the
/// same step; or his no, with neither.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultUnlockForAsk {
    pub ask: crate::ids::AskId,
    pub part: String,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub password: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub recovery_key: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deny: bool,
    /// The part's revision as the owner read it: refused when it was
    /// rewritten since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_rev: Option<crate::Revision>,
}

/// `vault.replace_secret_for_ask`: the owner's answer to a `secret` part
/// asking for a login, written over the login the Vault password locks,
/// with the password (or the recovery key) in the same step. The vault is
/// opened for that one login alone, to carry over what the answer's form
/// never shows of it (its label, the addresses it has, its notes and TOTP
/// key, and its username where that is left blank), and stays locked:
/// nothing is unlocked for Settings or for the asking thread, which is told
/// the name it is kept under, as of any `secret` part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultReplaceSecretForAsk {
    pub ask: crate::ids::AskId,
    pub part: String,
    /// The new login, as `ask.answer`'s `given` carries one. Never written.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub secret: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub password: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub recovery_key: Option<crate::dictation::PastedKey>,
    /// The part's revision as the owner read it: refused when it was
    /// rewritten since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_rev: Option<crate::Revision>,
}

// ------------------------------------- password manager sync (VS-1)

/// The wire feature a node says once it runs password managers' syncs for
/// the hub ([`crate::wire::HubFrame::VaultSyncProbe`],
/// [`crate::wire::HubFrame::VaultSyncPull`],
/// [`crate::wire::HubFrame::VaultSyncPush`]): only on a machine of the
/// owner's, never in a cloud sandbox (the hub drops it from a sandbox's
/// hello whatever it says). A node without it is never sent one.
pub const VAULT_SYNC_FEATURE: &str = "vault_sync";

/// What a node says (beside [`VAULT_SYNC_FEATURE`]) when it fetches one
/// item's values when used for a `jit_metadata` source of its pool
/// ([`crate::wire::HubFrame::VaultSyncJitFetch`], VS-1R3): never in a cloud
/// sandbox. A machine without it is never sent one.
pub const VAULT_SYNC_JIT_FEATURE: &str = "vault_sync_jit";
/// The wire feature a node says once it fills a vaulted login's field
/// into a page itself, origin-pinned
/// ([`crate::wire::HubFrame::VaultLoginFill`]): only where a person may
/// browse, never in a cloud sandbox. A node without it is never sent one.
pub const VAULT_LOGIN_FILL_FEATURE: &str = "vault_login_fill";
/// What a node says (beside [`VAULT_LOGIN_FILL_FEATURE`]) when it fills a
/// login wherever its owner allows it, not on the login's own sites alone:
/// into any secure page, when the order names no `origins`, and into a
/// native app or the system's own prompt through computer use
/// ([`crate::wire::VaultLoginFill::cua`]). A node without it is sent an order
/// pinned to the login's sites, and never one for computer use: it would
/// refuse the first and pass the second over.
pub const VAULT_LOGIN_ANYWHERE_FEATURE: &str = "vault_login_anywhere";
/// What a node says (beside [`VAULT_CARD_FILL_FEATURE`] and
/// [`VAULT_LOGIN_FILL_FEATURE`]) when it reads which frame of the page a
/// fill is for ([`crate::wire::VaultCardFill::frame_host`]). A node without
/// it is sent no fill that names one: it would pass the name over and might
/// fill another frame.
pub const VAULT_FILL_FRAME_HOST_FEATURE: &str = "vault_fill_frame_host";
/// The codes a node refuses a fill with only before anything of the value
/// is in the page, and whatever the value is: a hub gives such a fill back
/// to what allowed it. One that may follow the typing, or that says
/// something of the value, is never here ([`CHARGED_FILL_ERRORS`]).
pub const PRE_ENTRY_FILL_ERRORS: &[&str] = &[
    "node_stopping",
    "no_browser",
    "not_loopback",
    "no_target",
    "no_tab",
    "no_frame",
    "bad_selector",
    "no_field",
    "no_focused_field",
    "which_field",
    "not_a_field",
    "field_locked",
    "wrong_field",
    "field_mismatch",
    "not_https",
    "not_this_machine",
    // Computer use's own, each before its driver is given the value, or as
    // the driver refused it having typed none of it.
    "cua_disabled",
    "no_cua",
    "cua_stopped",
    "cua_permission_denied",
    "cua_busy",
    "cua_bad_target",
];
/// The codes a hub counts as a fill made: the page may have read the value
/// first (`insecure_page` and `origin_mismatch` are also how a field that
/// left as it was typed in is refused), or was told something of it
/// (`no_choice`: none of its choices is the value). `cua_refused`: the
/// computer-use driver was given the value, and did not say it typed it.
pub const CHARGED_FILL_ERRORS: &[&str] = &["not_taken", "no_choice", "insecure_page", "origin_mismatch", "timed_out", "browser_refused", "cua_refused"];

/// The code a node refused a fill with, of those there are, from what it
/// said (`code: words`): none for any other, so what is written down of it
/// is one of these alone.
pub fn fill_error_code(error: Option<&str>) -> Option<&'static str> {
    let error = error?;
    let code = error.split_once(':').map_or(error, |(code, _)| code);
    PRE_ENTRY_FILL_ERRORS.iter().chain(CHARGED_FILL_ERRORS).find(|known| **known == code).copied()
}

/// Whether what a node refused a fill with proves that nothing of the value
/// reached the page ([`PRE_ENTRY_FILL_ERRORS`]): never for a code not known,
/// nor for none.
pub fn is_pre_entry_fill_error(error: Option<&str>) -> bool {
    fill_error_code(error).is_some_and(|code| PRE_ENTRY_FILL_ERRORS.contains(&code))
}
/// The most password manager sources one workspace keeps.
pub const VAULT_SOURCES_MOST: usize = 32;
/// The most machines one source's pool names, first first.
pub const VAULT_SOURCE_POOL_MOST: usize = 8;
/// The most vaults, or domains, one source's scope names.
pub const VAULT_SCOPE_MOST: usize = 64;
/// How long an item deleted upstream keeps its policies, fail-closed for
/// every use from the moment it is seen gone (7 days).
pub const VAULT_TOMBSTONE_GRACE_MS: Millis = 7 * 24 * 60 * 60 * 1000;
/// What the hub keeps a source's own credential under (sealed, never
/// listed, never handed to a thread): this and the source's id.
pub const VAULT_SOURCE_SECRET_PREFIX: &str = "pill.vault_source.";
/// What a source's id begins with.
pub const VAULT_SOURCE_ID_PREFIX: &str = "vs_";
/// The most items one pull carries back.
pub const VAULT_PULL_ITEMS_MOST: usize = 10_000;

/// A password manager Pill syncs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub enum VaultProvider {
    #[serde(rename = "apple_passwords")]
    ApplePasswords,
    #[serde(rename = "onepassword")]
    OnePassword,
    #[serde(rename = "bitwarden")]
    Bitwarden,
    #[serde(rename = "proton_pass")]
    ProtonPass,
    #[serde(rename = "keeper")]
    Keeper,
    #[serde(rename = "dashlane")]
    Dashlane,
    #[serde(rename = "keepassxc")]
    KeePassXc,
    /// A provider of a newer side's: never synced, never advertised.
    #[serde(other, rename = "unknown")]
    #[schemars(skip)]
    Unknown,
}

impl VaultProvider {
    pub const ALL: [VaultProvider; 7] = [
        VaultProvider::ApplePasswords,
        VaultProvider::OnePassword,
        VaultProvider::Bitwarden,
        VaultProvider::ProtonPass,
        VaultProvider::Keeper,
        VaultProvider::Dashlane,
        VaultProvider::KeePassXc,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            VaultProvider::ApplePasswords => "apple_passwords",
            VaultProvider::OnePassword => "onepassword",
            VaultProvider::Bitwarden => "bitwarden",
            VaultProvider::ProtonPass => "proton_pass",
            VaultProvider::Keeper => "keeper",
            VaultProvider::Dashlane => "dashlane",
            VaultProvider::KeePassXc => "keepassxc",
            VaultProvider::Unknown => "unknown",
        }
    }

    pub fn parse(text: &str) -> Option<VaultProvider> {
        VaultProvider::ALL.into_iter().find(|p| p.as_str() == text.trim())
    }

    /// What its items' vault names begin with (`apw/<slug>`): never a name
    /// the member keeps by hand.
    pub fn key_prefix(self) -> &'static str {
        match self {
            VaultProvider::ApplePasswords => "apw",
            VaultProvider::OnePassword => "1p",
            VaultProvider::Bitwarden => "bw",
            VaultProvider::ProtonPass => "pp",
            VaultProvider::Keeper => "kp",
            VaultProvider::Dashlane => "dl",
            VaultProvider::KeePassXc => "kpx",
            VaultProvider::Unknown => "unknown",
        }
    }

    /// The provider whose items' names begin `<prefix>/`, if any.
    pub fn of_name(name: &str) -> Option<VaultProvider> {
        let (head, rest) = name.split_once('/')?;
        (!rest.is_empty()).then_some(())?;
        VaultProvider::ALL.into_iter().find(|p| p.key_prefix() == head)
    }

    /// What the member sees.
    pub fn label(self) -> &'static str {
        match self {
            VaultProvider::ApplePasswords => "Apple Passwords",
            VaultProvider::OnePassword => "1Password",
            VaultProvider::Bitwarden => "Bitwarden",
            VaultProvider::ProtonPass => "Proton Pass",
            VaultProvider::Keeper => "Keeper",
            VaultProvider::Dashlane => "Dashlane",
            VaultProvider::KeePassXc => "KeePassXC",
            VaultProvider::Unknown => "Unknown",
        }
    }
}

/// Whether a source's values are mirrored sealed into the hub, or fetched
/// only when used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    /// Safe metadata and sealed values kept in the hub's `keys.db`: usable
    /// while the source's machines sleep.
    #[default]
    Mirror,
    /// Safe metadata alone; a value is fetched when used and dropped: on
    /// the hub, or on a machine of the source's pool that is online
    /// (VS-1R3), never anywhere else.
    JitMetadata,
}

/// Whether a source is only read, or written back to as well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncDirection {
    #[default]
    PullOnly,
    TwoWay,
}

/// How often a source is pulled unattended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "every", rename_all = "snake_case")]
pub enum SyncSchedule {
    /// Only when the owner says (`vault.source_sync`).
    Manual,
    /// Every six hours.
    #[serde(rename = "6h")]
    Every6h,
    /// Once a day, at `hour_utc` when one is given.
    Daily {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hour_utc: Option<u8>,
    },
}

impl Default for SyncSchedule {
    fn default() -> SyncSchedule {
        SyncSchedule::Daily { hour_utc: None }
    }
}

const HOUR_MS: Millis = 60 * 60 * 1000;
const DAY_MS: Millis = 24 * HOUR_MS;

impl SyncSchedule {
    /// Checked as a command takes it.
    pub fn check(&self) -> Result<(), String> {
        match self {
            SyncSchedule::Daily { hour_utc: Some(hour) } if *hour > 23 => Err("`hour_utc` is 0 to 23".into()),
            _ => Ok(()),
        }
    }

    /// When the next unattended pull is due after one at `last` (or, never
    /// pulled, from `now`). None: manual.
    pub fn next_after(&self, last: Option<Millis>, now: Millis) -> Option<Millis> {
        match self {
            SyncSchedule::Manual => None,
            SyncSchedule::Every6h => Some(last.map_or(now, |last| last + 6 * HOUR_MS)),
            SyncSchedule::Daily { hour_utc: None } => Some(last.map_or(now, |last| last + DAY_MS)),
            SyncSchedule::Daily { hour_utc: Some(hour) } => {
                let from = last.map_or(now, |last| last + HOUR_MS);
                let day = from - from.rem_euclid(DAY_MS);
                let at = day + Millis::from(*hour) * HOUR_MS;
                Some(if at >= from { at } else { at + DAY_MS })
            }
        }
    }
}

/// Where a source is synced from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncLocality {
    /// By the hub itself, with the provider's credential sealed in its
    /// `keys.db`: 24/7, no machine needed.
    Hub,
    /// On the highest machine of its pool that is online.
    #[default]
    MachinePool,
}

/// Which of a manager's items a source takes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSourceScope {
    /// The manager's vaults (folders, collections) taken; none: all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vaults: Vec<String>,
    /// Only items for these domains (and their subdomains); none: all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_domains: Vec<String>,
    /// Never items for these domains, over `allow_domains`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deny_domains: Vec<String>,
}

impl VaultSourceScope {
    pub fn check(&self) -> Result<(), String> {
        for (what, list) in [("vaults", &self.vaults), ("allow_domains", &self.allow_domains), ("deny_domains", &self.deny_domains)] {
            if list.len() > VAULT_SCOPE_MOST {
                return Err(format!("`{what}`: at most {VAULT_SCOPE_MOST}"));
            }
            if list.iter().any(|entry| !label_ok(entry)) {
                return Err(format!("`{what}`: each is 1 to {SECRET_LABEL_MOST} characters on one line"));
            }
        }
        for domain in self.allow_domains.iter().chain(&self.deny_domains) {
            if !domain_ok(domain) {
                return Err(format!("`{domain}` is no domain (`example.com`)"));
            }
        }
        Ok(())
    }

    /// Whether an item whose urls' hosts are `hosts` is taken: none denied,
    /// and one allowed when any are named (an item with no url is taken
    /// only when none are).
    pub fn takes_hosts<'a>(&self, hosts: impl IntoIterator<Item = &'a str> + Clone) -> bool {
        let under = |host: &str, domain: &str| {
            let (host, domain) = (host.trim_end_matches('.').to_ascii_lowercase(), domain.trim().trim_end_matches('.').to_ascii_lowercase());
            host == domain || host.strip_suffix(&domain).is_some_and(|head| head.ends_with('.'))
        };
        if hosts.clone().into_iter().any(|host| self.deny_domains.iter().any(|d| under(host, d))) {
            return false;
        }
        self.allow_domains.is_empty() || hosts.into_iter().any(|host| self.allow_domains.iter().any(|d| under(host, d)))
    }
}

/// Whether `domain` reads as a host name: ASCII letters, digits, `-` and
/// dots, at least one dot, no label empty, at most 253 bytes.
pub fn domain_ok(domain: &str) -> bool {
    let domain = domain.trim().trim_end_matches('.');
    domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|label| !label.is_empty() && label.len() <= 63 && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !label.starts_with('-') && !label.ends_with('-'))
}

/// Whose error a source's status tells ([`VaultSourceStatus::last_error_source`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VaultErrorSource {
    /// Its pull's: over once a pull goes through, and by nothing else.
    Pull,
    /// A write-back's: over once one goes through, or is let go.
    Push,
}

/// How a source's sync goes now: metadata and counts alone, never a value.
/// Kept by the hub (`hub.vault_source_status`), shown as status tokens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSourceStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_pull_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_pull_at: Option<Millis>,
    /// Since when a due pull has waited (every machine of its pool away).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_behind_since: Option<Millis>,
    /// Scheduled pulls missed since the last that ran.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub missed_pulls: u32,
    /// A pull is owed the moment a machine of its pool comes back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub due_when_online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_push_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pending_writebacks: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failed_writebacks: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub conflict_count: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub item_count: u32,
    /// A short code (`machine_away`, `provider_locked`), never a value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_at: Option<Millis>,
    /// Whose `last_error_code` is; none where none is told. A hub from before
    /// says it of none, and it is then a pull's unless known to be a
    /// write-back's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_source: Option<VaultErrorSource>,
    /// The machine the last sync ran on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_node: Option<crate::ids::NodeId>,
    /// Whether the provider, as last probed, writes back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub supports_writeback: bool,
    /// Runs failed in a row since the last that ran: what the next try's
    /// backoff is counted from.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub consecutive_failures: u32,
    /// Stopped trying on its own after an error only the owner can mend
    /// (a refused credential, a permission, a provider not supported yet, a
    /// vault its credential opens no more):
    /// it runs again once the owner syncs it, or changes how it reaches its
    /// manager (its credential, place, machines, scope, mode or settings);
    /// `last_error_code` stays until a sync says otherwise.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub halted: bool,
    /// Something of it kept here, a login or a change owed, cannot be read:
    /// said beside `last_error_code`, which may tell of another failure. A hub
    /// from before says it by that code alone (`store_failed`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    /// While `last_error_code` is `share_not_found`: the vaults its last pull
    /// could not open, or not by the name its scope has, where the pull tells
    /// them. The owner says which are gone for good (`vault.source_sync`'s
    /// `gone_vaults`). An edit of the source, which lifts its halt, leaves
    /// them: they stand until its next sync tells them anew, or none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost_vaults: Vec<LostVault>,
}

/// A manager's vault a source synced, and can open no more, or not by the
/// name its scope has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LostVault {
    /// The manager's own id of it; empty where none is known, and then it is
    /// none a sync can be told is gone.
    #[serde(default)]
    pub id: String,
    /// Its name as last synced; empty where none is known.
    #[serde(default)]
    pub name: String,
    /// How many of its logins are kept here.
    #[serde(default)]
    pub items: u32,
    /// The source's scope names it: nothing is pulled until it is there
    /// again, or that name is taken out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_scope: bool,
    /// It is lost by that name alone: the credential opens it still, as this.
    /// Its logins are never let go as those of one gone are; its scope is to
    /// name it as it is called now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed_to: Option<String>,
}

/// The most vaults a status, or a sync's `gone_vaults`, names.
pub const LOST_VAULTS_MOST: usize = VAULT_SCOPE_MOST;

/// How long a source waits before its next try after `failures` runs that
/// failed in a row: 5 minutes, 15, an hour, 4 hours, then a day.
pub fn retry_backoff_ms(failures: u32) -> Millis {
    const MIN: Millis = 60 * 1000;
    match failures {
        0 | 1 => 5 * MIN,
        2 => 15 * MIN,
        3 => 60 * MIN,
        4 => 4 * 60 * MIN,
        _ => 24 * 60 * MIN,
    }
}

/// Whether a sync's error code is one only the owner can mend: the
/// scheduler stops trying on its own until the owner changes how the source
/// reaches its manager, or syncs it.
pub fn error_halts(code: &str) -> bool {
    matches!(code, "bad_credential" | "needs_permission" | "not_yet_implemented" | "source_key_missing" | "share_not_found")
}

/// The most settings one source (or one machine of its pool) names.
pub const SOURCE_SETTINGS_MOST: usize = 32;
/// A setting's value at most, in characters.
pub const SOURCE_SETTING_VALUE_MOST: usize = 1024;

/// A source's non-secret settings (a vault server's address, a region, a
/// database file's path), checked: at most 32, each key `[a-z0-9_.-]`
/// (1 to 64 bytes) naming no secret, each value one line of at most 1024
/// characters. A secret goes in the sealed credential, never here.
pub fn check_settings(settings: &BTreeMap<String, String>) -> Result<(), String> {
    if settings.len() > SOURCE_SETTINGS_MOST {
        return Err(format!("at most {SOURCE_SETTINGS_MOST} settings"));
    }
    for (key, value) in settings {
        if !field_key_ok(key) {
            return Err(format!("a setting's key is `[a-z0-9_.-]`, 1 to {SECRET_FIELD_KEY_MOST} bytes: `{}` is not", key.chars().take(64).collect::<String>()));
        }
        if ["password", "passphrase", "secret", "token", "credential", "api_key", "apikey", "private_key", "otp"].iter().any(|word| key.contains(word)) {
            return Err(format!("`{key}` names a secret: a secret goes in the source's sealed `credential`, never its settings"));
        }
        if value.chars().count() > SOURCE_SETTING_VALUE_MOST || value.chars().any(char::is_control) {
            return Err(format!("setting `{key}`: one line of at most {SOURCE_SETTING_VALUE_MOST} characters"));
        }
        if url_has_userinfo(value) {
            return Err(format!("setting `{key}` holds a credential in its address (`user:pass@`): a secret goes in the source's sealed `credential`, never its settings"));
        }
    }
    Ok(())
}

/// Whether a value reads as an address carrying credentials before its
/// host (`https://user:pass@host`, `https://token@host`).
fn url_has_userinfo(value: &str) -> bool {
    let value = value.trim();
    match value.split_once("://") {
        Some((_, rest)) => {
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            authority.contains('@')
        }
        // With no scheme, `user:pass@host` (a colon before the `@`, no path
        // separator before it): never a file's path (`/Users/me/a@b.kdbx`)
        // or a plain address (`me@example.com`).
        None => value.split_once('@').is_some_and(|(before, after)| before.contains(':') && !before.contains(['/', '\\']) && !after.is_empty()),
    }
}

/// The settings a source's sync runs with on `node` (none: the hub): its
/// own, each one the machine's own overrides put over them.
pub fn effective_settings(settings: &BTreeMap<String, String>, node_settings: &BTreeMap<crate::ids::NodeId, BTreeMap<String, String>>, node: Option<&crate::ids::NodeId>) -> BTreeMap<String, String> {
    let mut out = settings.clone();
    if let Some(own) = node.and_then(|node| node_settings.get(node)) {
        out.extend(own.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    out
}

/// One field of a synced item, as a write-back names what changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemField {
    Label,
    Username,
    Password,
    Urls,
    TotpUri,
    Notes,
    /// A field of a newer side's: never written.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl ItemField {
    pub const ALL: [ItemField; 6] = [ItemField::Label, ItemField::Username, ItemField::Password, ItemField::Urls, ItemField::TotpUri, ItemField::Notes];
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Whether `code` reads as a status's error code: `[a-z0-9_]`, 1 to 40.
pub fn error_code_ok(code: &str) -> bool {
    (1..=40).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// One password manager the workspace syncs from: metadata alone. Its
/// credential (a service account token, a database's password) is sealed
/// in the hub's `keys.db` under [`VAULT_SOURCE_SECRET_PREFIX`] and its id,
/// never here. Kept on the workspace, sorted by id; changed by the owner
/// alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSource {
    /// `vs_` and up to 32 of `[a-z0-9]`, the hub's.
    pub id: String,
    pub provider: VaultProvider,
    pub label: String,
    #[serde(default)]
    pub mode: SyncMode,
    #[serde(default)]
    pub direction: SyncDirection,
    #[serde(default)]
    pub schedule: SyncSchedule,
    #[serde(default)]
    pub locality: SyncLocality,
    /// The owner's machines it syncs on, first first (`machine_pool`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machine_pool: Vec<crate::ids::NodeId>,
    #[serde(default)]
    pub scope: VaultSourceScope,
    /// What its items' uses are by default: asked each time unless the
    /// owner grants more.
    #[serde(default)]
    pub default_policy: GrantMode,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// Whether the hub keeps a credential for it (never the credential).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_credential: bool,
    /// Non-secret settings the provider's adapter reads (a vault server's
    /// address, a region, an account): [`check_settings`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, String>,
    /// Each pool machine's own settings over them (a database file's path
    /// on that machine).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub node_settings: BTreeMap<crate::ids::NodeId, BTreeMap<String, String>>,
    /// How many times the owner changed how it reaches its manager (its
    /// credential, settings, scope, mode or where it syncs): what a failed run
    /// is judged on ([`VaultSourceStatusSet::if_reach`]).
    #[serde(default, skip_serializing_if = "never_changed")]
    pub reach: u64,
    #[serde(default)]
    pub created_at: Millis,
    #[serde(default)]
    pub status: VaultSourceStatus,
}

fn never_changed(reach: &u64) -> bool {
    *reach == 0
}

/// Whether `id` reads as a source's id: `vs_` and 1 to 32 of `[a-z0-9]`.
pub fn source_id_ok(id: &str) -> bool {
    id.strip_prefix(VAULT_SOURCE_ID_PREFIX).is_some_and(|rest| (1..=32).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

impl VaultSource {
    /// Checked as `vault.source_add` and `vault.source_update` take it.
    pub fn check(&self) -> Result<(), String> {
        if !source_id_ok(&self.id) {
            return Err("a source's id is `vs_` and up to 32 of `[a-z0-9]`".into());
        }
        if self.provider == VaultProvider::Unknown {
            return Err("`provider` is one of onepassword, bitwarden, proton_pass, keeper, dashlane, keepassxc".into());
        }
        if !label_ok(&self.label) {
            return Err(format!("a label is 1 to {SECRET_LABEL_MOST} characters on one line"));
        }
        self.schedule.check()?;
        self.scope.check()?;
        if self.machine_pool.len() > VAULT_SOURCE_POOL_MOST {
            return Err(format!("at most {VAULT_SOURCE_POOL_MOST} machines in a pool"));
        }
        let mut seen = std::collections::BTreeSet::new();
        if !self.machine_pool.iter().all(|node| seen.insert(node)) {
            return Err("a machine is named twice in the pool".into());
        }
        if self.locality == SyncLocality::MachinePool && self.machine_pool.is_empty() {
            return Err("a machine-pool source names at least one machine (`machine_pool`)".into());
        }
        if self.status.last_error_code.as_deref().is_some_and(|code| !error_code_ok(code)) {
            return Err("an error code is `[a-z0-9_]`, 1 to 40".into());
        }
        check_settings(&self.settings)?;
        if self.node_settings.len() > VAULT_SOURCE_POOL_MOST {
            return Err(format!("at most {VAULT_SOURCE_POOL_MOST} machines' own settings"));
        }
        for (node, settings) in &self.node_settings {
            if !self.machine_pool.contains(node) {
                return Err(format!("{node} has settings of its own but is no machine of the pool"));
            }
            check_settings(settings)?;
        }
        Ok(())
    }

    /// The name its credential is sealed under.
    pub fn secret_name(&self) -> String {
        source_secret_name(&self.id)
    }
}

/// The name a source's credential is sealed under.
pub fn source_secret_name(id: &str) -> String {
    format!("{VAULT_SOURCE_SECRET_PREFIX}{id}")
}

/// Whether `name` is one a source's credential is kept under: the hub's
/// own, never listed, never asked for.
pub fn source_secret_reserved(name: &str) -> bool {
    let name = name.trim();
    name.get(..VAULT_SOURCE_SECRET_PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(VAULT_SOURCE_SECRET_PREFIX))
}

/// Whether `name` is in a synced provider's namespace (`apw/...`,
/// `1p/...`): kept by a source's sync, never by hand.
pub fn synced_name(name: &str) -> bool {
    VaultProvider::of_name(name.trim()).is_some()
}

/// A synced item's state, as `secrets_list` tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    #[default]
    Synced,
    /// Changed here, waiting to be written back.
    Pending,
    /// Changed here and upstream since the last sync: never clobbered,
    /// the owner resolves it (`vault.conflict_resolve`).
    Conflict,
    /// Gone upstream: unusable at once, its policies kept a grace period.
    Tombstoned,
    /// A write-back that failed past its retries.
    Failed,
}

impl SyncState {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncState::Synced => "synced",
            SyncState::Pending => "pending",
            SyncState::Conflict => "conflict",
            SyncState::Tombstoned => "tombstoned",
            SyncState::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Option<SyncState> {
        [SyncState::Synced, SyncState::Pending, SyncState::Conflict, SyncState::Tombstoned, SyncState::Failed].into_iter().find(|s| s.as_str() == text)
    }
}

/// One item as a manager holds it, normalized, with its values: in memory
/// alone, on its way between an adapter and the hub's sealed store. Every
/// secret field is written over when it goes; `Debug` prints none.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalItem {
    /// The manager's own id for it.
    pub external_id: String,
    pub label: String,
    #[serde(default)]
    pub kind: SecretKind,
    /// The manager's vault (folder, collection) it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_updated_at: Option<Millis>,
    /// The manager's revision of it (its version, or a keyed fingerprint
    /// where it has none): what a write-back checks upstream against.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub external_hash: String,
}

impl ExternalItem {
    /// One with its id and label, every other field empty. (It wipes itself
    /// when dropped, so it is never built with `..Default::default()`.)
    pub fn new(external_id: impl Into<String>, label: impl Into<String>) -> ExternalItem {
        let mut item = ExternalItem::default();
        item.external_id = external_id.into();
        item.label = label.into();
        item
    }

    /// Itself, changed by `change`: `ExternalItem::new(..).with(|i| i.password = ..)`.
    pub fn with(mut self, change: impl FnOnce(&mut ExternalItem)) -> ExternalItem {
        change(&mut self);
        self
    }
}

impl zeroize::Zeroize for ExternalItem {
    fn zeroize(&mut self) {
        self.username.zeroize();
        self.password.zeroize();
        if let Some(uri) = self.totp_uri.as_mut() {
            uri.zeroize();
        }
        if let Some(notes) = self.notes.as_mut() {
            notes.zeroize();
        }
    }
}

impl Drop for ExternalItem {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(self);
    }
}

impl std::fmt::Debug for ExternalItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalItem")
            .field("external_id", &self.external_id)
            .field("kind", &self.kind)
            .field("urls", &self.urls.len())
            .field("has_totp", &self.totp_uri.is_some())
            .finish_non_exhaustive()
    }
}

/// What a node, or the hub, found of a manager on a machine: whether it is
/// there and ready, with no value in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderProbe {
    pub provider: VaultProvider,
    pub state: ProbeState,
    /// One short line with no value in it (`op 2.30 · signed in`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub supports_writeback: bool,
    /// Where it was found: the machine, or none for the hub itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<crate::ids::NodeId>,
}

/// How a manager stands on a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProbeState {
    Ready,
    /// Installed, but locked or signed out.
    Locked,
    /// Installed, but the OS has not granted what it needs.
    NeedsPermission,
    /// Not installed here.
    Missing,
    /// Cannot run here (another OS, a sandbox).
    Unavailable,
    /// Not yet implemented by this side.
    NotYetImplemented,
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// `vault.source_probe`: which managers the hub and the owner's machines
/// online have, and whether each is ready.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSourceProbe {
    /// Only this machine; left out: the hub and every machine of the
    /// owner's online.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<crate::ids::NodeId>,
    /// Only this manager.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<VaultProvider>,
}

/// `vault.source_add`: the owner connects a password manager. Its
/// credential is taken out by the hub before anything is written: never
/// serialized, never in a schema, never shown by `Debug`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSourceAdd {
    /// Left out: the hub's (`vs_…`). The record takes only the hub's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub provider: VaultProvider,
    pub label: String,
    #[serde(default)]
    pub mode: SyncMode,
    #[serde(default)]
    pub direction: SyncDirection,
    #[serde(default)]
    pub schedule: SyncSchedule,
    #[serde(default)]
    pub locality: SyncLocality,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machine_pool: Vec<crate::ids::NodeId>,
    #[serde(default)]
    pub scope: VaultSourceScope,
    #[serde(default)]
    pub default_policy: GrantMode,
    /// Non-secret settings ([`check_settings`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, String>,
    /// Each pool machine's own settings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub node_settings: BTreeMap<crate::ids::NodeId, BTreeMap<String, String>>,
    /// The provider's credential (a token, a database's password; several
    /// fields as one JSON object).
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub credential: Option<crate::dictation::PastedKey>,
    /// Whether the hub keeps a credential for it: the hub's to say.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub has_credential: bool,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `vault.source_update`: each field given replaces the one kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSourceUpdate {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<SyncMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<SyncDirection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<SyncSchedule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locality: Option<SyncLocality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_pool: Option<Vec<crate::ids::NodeId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<VaultSourceScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_policy: Option<GrantMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    /// Replaces its settings whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<BTreeMap<String, String>>,
    /// Replaces its machines' own settings whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_settings: Option<BTreeMap<crate::ids::NodeId, BTreeMap<String, String>>>,
    /// A new credential, written over the one kept.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub credential: Option<crate::dictation::PastedKey>,
    /// Whether the hub keeps a credential for it now: the hub's to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub has_credential: Option<bool>,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `vault.source_delete`: the source, its credential and every item it synced
/// go. With `keep_items` its items stay, as the owner's own, but for those
/// with no value here (fetched live) and those deleted already, here or
/// upstream, which go all the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSourceDelete {
    pub id: String,
    #[serde(default)]
    pub keep_items: bool,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// What a `vault.source_sync` runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncRunMode {
    Pull,
    Push,
    #[default]
    Both,
}

/// `vault.source_sync`: sync a source now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSourceSync {
    pub id: String,
    #[serde(default)]
    pub mode: SyncRunMode,
    /// Lets go of however many items its manager no longer lists. Left out,
    /// a pull that is missing most of them lets go of none
    /// (`mass_tombstone_guard`), until the owner says it may.
    #[serde(default)]
    pub allow_mass: bool,
    /// The vaults (each [`LostVault::id`]) the owner says are gone for good:
    /// what is kept of them is let go, however much it is, and the mass guard
    /// holds for the rest. None its credential opens still is, nor one its
    /// scope names while that refuses the pull; an empty id names none. Waits
    /// for a sync under way, never lost to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone_vaults: Vec<String>,
    /// Settings' unlock: with a Vault password on, what is owed to the
    /// source is opened and sent with it; without it, that waits. Needed then
    /// with `allow_mass` or `gone_vaults`, which let logins go.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// How the owner settles a synced item changed on both sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConflictResolution {
    /// Upstream's version is kept here; the local change goes.
    KeepUpstream,
    /// The local version is written over upstream's.
    PushLocal,
}

/// `vault.conflict_resolve`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultConflictResolve {
    /// The synced item's vault name (`1p/github`).
    pub name: String,
    pub resolution: ConflictResolution,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// Why a source is not disconnected with its logins kept, as the owner reads
/// it: no name and no path in it, which a screen would leave out with the rest.
/// The app says it in its own words (`@pill/sync` `KEEP_LOGINS_UNREAD`).
pub const KEEP_LOGINS_UNREAD: &str = "Part of a login can't be read, so Pill can't tell if it was already deleted. Nothing was changed. Turn off Keep its logins to disconnect anyway.";

/// What the owner agrees to lose as an item is taken again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RetakeAgreed {
    /// A change made here that its manager may not have.
    Change,
    /// Pill's copy, and any change to it: its manager has no such item.
    NotFound,
}

/// What came of `vault.item_retake`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RetakeOutcome {
    /// Taken again, under the same name, with the access it had.
    Taken,
    /// Nothing changed: a change made here may be lost. Done once agreed to
    /// ([`RetakeAgreed::Change`]).
    ChangeMayBeLost,
    /// Nothing changed: no item there was matched to it. Pill's copy is let
    /// go once agreed to ([`RetakeAgreed::NotFound`]).
    NotFound,
    /// Pill's copy let go, with its access.
    Removed,
    /// Nothing changed: its manager could not be asked.
    Failed,
}

/// `vault.item_retake`: a synced item whose provenance can't be read
/// (`provenance_unread`), taken again from its manager.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultItemRetake {
    /// The synced item's vault name (`1p/github`).
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreed: Option<RetakeAgreed>,
    /// Settings' unlock, needed while a Vault password is on.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// `hub.vault_source_status`: the hub notes how a source's sync stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultSourceStatusSet {
    pub id: String,
    pub status: VaultSourceStatus,
    /// Kept only while the source still syncs here: where it did as this
    /// status was judged. None: wherever it syncs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_locality: Option<SyncLocality>,
    /// Kept only while the source still reaches its manager as it did when
    /// this status was judged: its [`VaultSource::reach`] then. None: however
    /// it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_reach: Option<u64>,
}

/// The one field typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoginField {
    Username,
    Password,
    // The current code of its TOTP key, computed on the hub.
    Totp,
    /// A field of a newer side's, never filled.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl LoginField {
    pub fn as_str(self) -> &'static str {
        match self {
            LoginField::Username => "username",
            LoginField::Password => "password",
            LoginField::Totp => "totp",
            LoginField::Unknown => "unknown",
        }
    }
}

// What types a login's field on the machine. No doc comments, here or on its
// variants: each would be sent to a model, after `via`'s own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoginFillVia {
    // A tab of its browser, over DevTools.
    Browser,
    // Computer use: whatever takes text on its desktop.
    Cua,
    /// A newer side's, never filled.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// How its keys are sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CuaDeliveryMode {
    // The window stays where it is.
    Background,
    // The window is brought to the front first.
    Foreground,
}

impl CuaDeliveryMode {
    pub fn as_str(self) -> &'static str {
        match self {
            CuaDeliveryMode::Background => "background",
            CuaDeliveryMode::Foreground => "foreground",
        }
    }
}

/// Where computer use types a login's field: the field of a window it is
/// named by, else a password into the window's one password field. A password
/// goes nowhere else, and never into a field that shows it, unless `focused`
/// says that what has the focus is meant (a terminal, the system's own
/// prompt). A username or a code with no field named goes there as it is: in
/// the window or the app named, else in front.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VaultLoginCuaTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u64>,
    /// The field's name, as an agent reads it on the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<String>,
    /// Into whatever has the focus, unseen: no field is looked for. By real
    /// keys alone, so never beside `control` or a background delivery.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_mode: Option<CuaDeliveryMode>,
}

/// `secret.login_fill`: one field of a vaulted login typed by the node into
/// a secure page or, through computer use, whatever takes text on its
/// desktop; only on the sites the owner names for it, when he names any
/// ([`VaultPolicy::allow_domains`]); never told to the caller. The login is
/// named `login` (no tool takes a field named `secret`:
/// `crate::SECRET_FIELDS`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SecretLoginFill {
    /// A `password` secret's name.
    pub login: String,
    pub field: LoginField,
    /// `cua`: a native app or system prompt, targeted as `pill_cua` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<LoginFillVia>,
    /// The browser tab, a `targetId` from `dia_tab_create`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// A CSS selector; left out: the focused field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    /// Only a frame whose host is, or ends with, this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    /// An approved ask naming the login; left out: a blanket grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<crate::ids::AskId>,
    /// The machine it is typed on; left out: the thread's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<crate::ids::NodeId>,
    /// `cua`: the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u64>,
    /// `cua`: the field's name in `window_id`, as `computer` shows it; left
    /// out: its one password field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<String>,
    /// `cua`: type where the focus is, unchecked: only for a terminal or
    /// prompt with no password field to find.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_mode: Option<CuaDeliveryMode>,
}

/// The safe metadata of a vaulted login (`Password` v2): never its
/// password, TOTP seed or notes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoginMeta {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    /// Its first url, as a v1 login told it (screens before VS-3 read it).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub domains: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_totp: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What only the owner can mend stops a source; what passes does not.
    #[test]
    fn an_error_only_the_owner_can_mend_halts() {
        for code in ["bad_credential", "needs_permission", "not_yet_implemented", "source_key_missing", "share_not_found"] {
            assert!(error_halts(code), "{code}");
        }
        for code in ["machine_away", "provider_locked", "timed_out", "rate_limited", "server_unreachable", "mass_tombstone_guard", "not_found", "provider_error", ""] {
            assert!(!error_halts(code), "{code}");
        }
    }

    /// A fill is given back only for a code known to come before anything is
    /// typed, read whole: never one like it, one not known, or none.
    #[test]
    fn a_fills_refusal_is_read_by_its_whole_code() {
        assert_eq!((PRE_ENTRY_FILL_ERRORS.len(), CHARGED_FILL_ERRORS.len()), (22, 7));
        for code in PRE_ENTRY_FILL_ERRORS {
            assert!(!CHARGED_FILL_ERRORS.contains(code), "{code}: one or the other");
            for said in [(*code).to_owned(), format!("{code}: nothing was typed"), format!("{code}: a: b")] {
                assert!(is_pre_entry_fill_error(Some(&said)) && fill_error_code(Some(&said)) == Some(*code), "{said}");
            }
            for said in [format!("{code}s: x"), format!(" {code}: x"), format!("{code} : x"), code.to_uppercase(), format!("not_taken: {code}: x")] {
                assert!(!is_pre_entry_fill_error(Some(&said)), "{said}");
            }
        }
        for code in CHARGED_FILL_ERRORS {
            assert!(!is_pre_entry_fill_error(Some(&format!("{code}: x"))) && fill_error_code(Some(&format!("{code}: x"))) == Some(*code), "{code}");
        }
        for said in [None, Some(""), Some(":"), Some("4242424242424242"), Some("the machine said no")] {
            assert!(!is_pre_entry_fill_error(said) && fill_error_code(said).is_none(), "{said:?}");
        }
    }

    #[test]
    fn luhn_and_card_numbers() {
        assert!(card_number_ok("4242424242424242"));
        assert!(card_number_ok("378282246310005"));
        assert!(card_number_ok("5555555555554444"));
        assert!(!card_number_ok("4242424242424241"), "a bad check digit");
        assert!(!card_number_ok("42424242424"), "11 digits");
        assert!(!card_number_ok("4242 4242 4242 4242"), "spaces are the caller's to strip");
        assert!(!card_number_ok("42424242424242424242"), "20 digits");
        assert!(!luhn_ok(""));
    }

    #[test]
    fn brands_by_their_first_digits() {
        for (number, brand) in [
            ("4242424242424242", "visa"),
            ("5555555555554444", "mastercard"),
            ("2223003122003222", "mastercard"),
            ("378282246310005", "amex"),
            ("6011111111111117", "discover"),
            ("3530111333300000", "jcb"),
            ("36227206271667", "diners"),
            ("6200000000000005", "unionpay"),
            ("9999999999999995", "card"),
        ] {
            assert_eq!(card_brand(number), brand, "{number}");
        }
    }

    #[test]
    fn expiry_cvv_labels_and_fields() {
        assert!(expiry_ok(12, 2028) && !expiry_ok(0, 2028) && !expiry_ok(13, 2028) && !expiry_ok(1, 1999) && !expiry_ok(1, 2100));
        assert!(cvv_ok("123") && cvv_ok("1234") && !cvv_ok("12") && !cvv_ok("12a") && !cvv_ok("12345"));
        assert!(label_ok("Travel card") && !label_ok("") && !label_ok("two\nlines") && !label_ok("rtl\u{202E}x") && !label_ok(&"x".repeat(81)));
        let field = |key: &str| SecretFieldSpec { key: key.into(), label: "A field".into(), input: SecretFieldInput::Secret, required: true };
        assert!(check_fields(&[field("pin"), field("account.id")]).is_ok());
        assert!(check_fields(&[field("Pin")]).is_err());
        assert!(check_fields(&[field("pin"), field("pin")]).is_err());
        assert!(check_fields(&(0..17).map(|i| field(&format!("f{i}"))).collect::<Vec<_>>()).is_err());
        let read: SecretFieldSpec = serde_json::from_value(serde_json::json!({ "key": "pin", "label": "PIN" })).unwrap();
        assert!(read.required && read.input == SecretFieldInput::Secret, "required and secret by default");
    }

    #[test]
    fn a_policy_is_checked_and_reads_who_it_grants() {
        let project = ProjectId::parse("prj_01JD0000000000000000000002").unwrap();
        let mut policy: VaultPolicy = serde_json::from_value(serde_json::json!({
            "secret": "TRAVEL_CARD",
            "assistant": { "mode": "blanket", "max_amount_minor": 50000, "currency": "EUR" },
            "channels_may_approve": true,
            "projects": { project.as_str(): { "mode": "ask_each_time" } }
        }))
        .unwrap();
        assert!(policy.check().is_ok());
        assert!(policy.allow_projects_list, "projects are told of it by default");
        assert!(policy.grant_for(None, true).is_some_and(GrantRule::is_blanket));
        assert!(policy.grant_for(Some(&project), false).is_some_and(|g| !g.is_blanket()));
        assert!(policy.grant_for(None, false).is_some_and(|g| !g.is_blanket()), "Home asks each time unless granted");
        policy.assistant.currency = None;
        assert!(policy.check().is_err(), "an amount needs its currency");
        policy.assistant.currency = Some("eur".into());
        assert!(policy.check().is_err());
        assert_eq!(serde_json::to_value(VaultPolicy { secret: "X".into(), ..Default::default() }).unwrap()["assistant"]["mode"], "ask_each_time");
        assert!(VaultPolicy { secret: "X".into(), ..Default::default() }.is_plain(), "the default grants nothing");
        assert!(!VaultPolicy { secret: "X".into(), channels_may_approve: true, ..Default::default() }.is_plain());
        assert!(!VaultPolicy { secret: "X".into(), allow_projects_list: false, ..Default::default() }.is_plain());
        // The default is what a policy left out reads as: projects told of it.
        let read: VaultPolicy = serde_json::from_value(serde_json::json!({ "secret": "X" })).unwrap();
        assert_eq!(read, VaultPolicy { secret: "X".into(), ..Default::default() });
    }

    #[test]
    fn a_saved_value_is_never_written_or_shown() {
        let save: SecretSave = serde_json::from_value(serde_json::json!({ "name": "CARD", "kind": "card", "value": "{\"number\":\"4242424242424242\"}" })).unwrap();
        assert!(save.value.is_some());
        assert!(!serde_json::to_string(&save).unwrap().contains("4242"));
        assert!(!format!("{save:?}").contains("4242"));
    }

    /// VS-1R4 P1-2: a sync lets go of most of a source's items only where it
    /// says so: one from before the word is one that does not.
    #[test]
    fn a_sync_allows_a_mass_removal_only_where_it_says_so() {
        for (args, allows) in [(serde_json::json!({ "id": "vs_a" }), false), (serde_json::json!({ "id": "vs_a", "allow_mass": false }), false), (serde_json::json!({ "id": "vs_a", "mode": "both", "allow_mass": true }), true)] {
            let sync: VaultSourceSync = serde_json::from_value(args.clone()).unwrap();
            assert_eq!(sync.allow_mass, allows, "{args}");
            let written = serde_json::to_value(&sync).unwrap();
            assert_eq!(written["allow_mass"], allows, "{written}");
            assert_eq!(serde_json::from_value::<VaultSourceSync>(written).unwrap(), sync);
        }
    }

    /// What names no lost vault is written as it was before there were any,
    /// and one from before reads as naming none.
    #[test]
    fn lost_and_gone_vaults_are_said_only_where_there_are_some() {
        let status: VaultSourceStatus = serde_json::from_value(serde_json::json!({ "halted": true, "last_error_code": "share_not_found" })).unwrap();
        assert_eq!(status.lost_vaults, []);
        assert!(serde_json::to_value(&status).unwrap().get("lost_vaults").is_none());
        let sync: VaultSourceSync = serde_json::from_value(serde_json::json!({ "id": "vs_a" })).unwrap();
        assert!(sync.gone_vaults.is_empty() && serde_json::to_value(&sync).unwrap().get("gone_vaults").is_none());
        let lost = LostVault { id: "vHome".into(), name: "Home".into(), items: 2, ..Default::default() };
        assert_eq!(serde_json::to_value(&lost).unwrap(), serde_json::json!({ "id": "vHome", "name": "Home", "items": 2 }));
        let renamed = LostVault { in_scope: true, renamed_to: Some("House".into()), ..lost };
        assert_eq!(serde_json::to_value(&renamed).unwrap(), serde_json::json!({ "id": "vHome", "name": "Home", "items": 2, "in_scope": true, "renamed_to": "House" }));
    }

    /// Whose error a status tells is written only where it is known: one from
    /// before reads as it did, and is written as it was.
    #[test]
    fn whose_error_is_told_is_said_only_where_it_is_known() {
        let before = serde_json::json!({ "last_error_code": "timed_out", "last_error_at": 1 });
        let status: VaultSourceStatus = serde_json::from_value(before.clone()).unwrap();
        assert_eq!((status.last_error_code.as_deref(), status.last_error_source), (Some("timed_out"), None));
        assert_eq!(serde_json::to_value(&status).unwrap(), before);
        assert_eq!(serde_json::to_value(VaultSourceStatus::default()).unwrap(), serde_json::json!({}));
        for (source, said) in [(VaultErrorSource::Pull, "pull"), (VaultErrorSource::Push, "push")] {
            let told = VaultSourceStatus { last_error_source: Some(source), ..status.clone() };
            let written = serde_json::to_value(&told).unwrap();
            assert_eq!(written["last_error_source"], said);
            assert_eq!(serde_json::from_value::<VaultSourceStatus>(written).unwrap(), told);
        }
    }

    /// AVW-1: what a thread stores is never written, printed or said back,
    /// however it is sent; a card is no kind its tool names.
    #[test]
    fn a_stored_value_is_never_written_shown_or_said_back() {
        use crate::command::Command;
        let read = |value: Value| serde_json::from_value::<Command>(serde_json::json!({ "name": "secret.store", "args": { "name": "acme", "kind": "api_key", "value": value } }));
        let Ok(Command::SecretStore(store)) = read("sk-live-0451".into()) else { panic!("read") };
        assert_eq!(store.value.0, "sk-live-0451");
        let command = Command::SecretStore(store);
        assert!(!serde_json::to_string(&command).unwrap().contains("0451") && !format!("{command:?}").contains("0451"));
        assert!(format!("{command:?}").contains("[redacted]"));
        // A login's object is read as its text.
        let Ok(Command::SecretStore(store)) = read(serde_json::json!({ "username": "a", "password": "hunter-0451" })) else { panic!("read") };
        assert_eq!(serde_json::from_str::<Value>(&store.value.0).unwrap()["password"], "hunter-0451");
        // What is no text is refused without being said.
        for bad in [serde_json::json!(80451), serde_json::json!(-80451), serde_json::json!(8.0451), serde_json::json!([80451]), serde_json::json!(true), Value::Null] {
            let why = read(bad.clone()).unwrap_err().to_string();
            assert!(!why.contains("0451") && !why.contains("true"), "{bad}: {why}");
        }
        // Nor a whole number wider than JSON's own, from any other reader.
        use serde::de::{value::Error, IntoDeserializer};
        for why in [stored_value(IntoDeserializer::<Error>::into_deserializer(-80451i128)), stored_value(IntoDeserializer::<Error>::into_deserializer(80451u128))] {
            let why = why.map(drop).unwrap_err().to_string();
            assert!(why.contains("is text") && !why.contains("0451"), "{why}");
        }
        assert!(serde_json::from_value::<Command>(serde_json::json!({ "name": "secret.store", "args": { "name": "acme", "kind": "api_key" } })).is_err(), "a value is needed");
        let spec = crate::registry().into_iter().find(|spec| spec.name == "secret.store").unwrap();
        assert_eq!(spec.args["properties"]["kind"]["enum"], serde_json::json!(["password", "api_key", "totp", "generic", "custom"]), "{}", spec.args);
        assert_eq!(spec.args["required"], serde_json::json!(["name", "kind", "value"]), "{}", spec.args);
        assert_eq!(spec.args["properties"]["value"]["type"], "string", "{}", spec.args);
    }

    /// AVW-1: Home's grant is silent until given, and read as none before.
    #[test]
    fn homes_grant_is_silent_until_given() {
        let plain = VaultPolicy { secret: "X".into(), allow_projects_list: false, ..Default::default() };
        assert!(serde_json::to_value(&plain).unwrap().get("home").is_none());
        let home = VaultPolicy { secret: "X".into(), home: GrantRule { mode: GrantMode::Blanket, ..Default::default() }, ..Default::default() };
        assert!(!home.is_plain() && home.grant_for(None, false).is_some_and(GrantRule::is_blanket));
        assert!(home.grant_for(None, true).is_some_and(|g| !g.is_blanket()), "never the assistant's");
        assert!(home.grant_for(Some(&ProjectId::parse("prj_01JD0000000000000000000002").unwrap()), false).is_none(), "nor a project's");
        assert_eq!(serde_json::from_value::<VaultPolicy>(serde_json::to_value(&home).unwrap()).unwrap(), home);
        let bad = VaultPolicy { home: GrantRule { max_amount_minor: Some(1), ..Default::default() }, ..home };
        assert!(bad.check().unwrap_err().contains("home"));
    }

    /// VP-1: no command carrying a password, a recovery key or a Settings
    /// token is ever written with it, printed with it, or offers a field
    /// for it to a tool.
    #[test]
    fn a_vault_password_is_never_written_shown_or_offered() {
        use crate::command::Command;
        let typed = "a-typed-password";
        for (name, args, fields) in [
            ("vault.lock_status", serde_json::json!({ "settings_token": typed }), &["settings_token"][..]),
            ("vault.password_enable", serde_json::json!({ "password": typed }), &["password"]),
            ("vault.password_change", serde_json::json!({ "current_password": typed, "recovery_key": typed, "new_password": typed }), &["current_password", "recovery_key", "new_password"]),
            ("vault.password_disable", serde_json::json!({ "password": typed, "recovery_key": typed }), &["password", "recovery_key"]),
            ("vault.password_set_options", serde_json::json!({ "channels_may_unlock": false, "settings_token": typed }), &["settings_token"]),
            ("vault.settings_unlock", serde_json::json!({ "password": typed, "recovery_key": typed }), &["password", "recovery_key"]),
            ("vault.settings_lock", serde_json::json!({ "settings_token": typed }), &["settings_token"]),
            ("vault.unlock_for_ask", serde_json::json!({ "ask": "ask_01JD0000000000000000000001", "part": "p1", "password": typed, "recovery_key": typed }), &["password", "recovery_key"]),
            ("vault.replace_secret_for_ask", serde_json::json!({ "ask": "ask_01JD0000000000000000000001", "part": "p1", "secret": typed, "password": typed, "recovery_key": typed }), &["secret", "password", "recovery_key"]),
            ("vault.source_add", serde_json::json!({ "provider": "onepassword", "label": "A", "settings_token": typed }), &["settings_token"]),
            ("vault.source_update", serde_json::json!({ "id": "vs_a", "settings_token": typed }), &["settings_token"]),
            ("vault.source_delete", serde_json::json!({ "id": "vs_a", "settings_token": typed }), &["settings_token"]),
            ("vault.source_sync", serde_json::json!({ "id": "vs_a", "settings_token": typed }), &["settings_token"]),
            ("vault.conflict_resolve", serde_json::json!({ "name": "1p/a", "resolution": "keep_upstream", "settings_token": typed }), &["settings_token"]),
            ("vault.item_retake", serde_json::json!({ "name": "1p/a", "settings_token": typed }), &["settings_token"]),
            ("secret.save", serde_json::json!({ "name": "A", "settings_token": typed }), &["settings_token"]),
            ("secret.delete", serde_json::json!({ "name": "A", "settings_token": typed }), &["settings_token"]),
            ("secret.set_policy", serde_json::json!({ "secret": "A", "settings_token": typed }), &["settings_token"]),
            ("secret.restore_version", serde_json::json!({ "name": "A", "version": 1, "settings_token": typed }), &["settings_token"]),
            ("secret.set_owner", serde_json::json!({ "name": "A", "owner": "home", "settings_token": typed }), &["settings_token"]),
        ] {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
            assert!(!serde_json::to_string(&command).unwrap().contains(typed), "{name}");
            assert!(!format!("{command:?}").contains(typed), "{name}");
            let spec = crate::registry().into_iter().find(|spec| spec.name == name).unwrap();
            for field in fields {
                assert!(spec.args["properties"].get(field).is_none(), "{name} offers `{field}`: {}", spec.args);
            }
        }
        let list: crate::reads::SecretsListArgs = serde_json::from_value(serde_json::json!({ "settings_token": typed })).unwrap();
        assert!(list.settings_token.is_some() && !serde_json::to_string(&list).unwrap().contains(typed));
        assert!(!serde_json::to_string(&schemars::schema_for!(crate::reads::SecretsListArgs)).unwrap().contains("settings_token"));
        // Told once, a recovery key is on the wire and never in a log.
        let once = OneTimeSecret("PRK1-TOLD".into());
        assert_eq!(serde_json::to_value(&once).unwrap(), "PRK1-TOLD");
        assert_eq!(format!("{once:?}"), "OneTimeSecret(..)");
    }

    #[test]
    fn what_held_a_secret_is_written_over() {
        let mut held = WipedBytes(b"PRK1-TOLD".to_vec());
        assert_eq!(format!("{held:?}"), "WipedBytes(9 bytes)");
        held.wipe();
        assert_eq!(held.as_ref(), [0u8; 9]);
        let mut args = serde_json::json!({ "password": "typed", "deep": [{ "value": "typed" }, 7, null] });
        wipe_json(&mut args);
        assert_eq!(args, serde_json::json!({ "password": "", "deep": [{ "value": "" }, 7, null] }));
        for typed in [serde_json::json!("typed"), serde_json::json!({ "number": "typed" })] {
            let mut form = WipedIntake(SecretIntake::Submit { token: "sit_a".into(), hub_key: None, label: None, payload: typed, deny: false, use_recovery_key: false });
            form.wipe();
            let SecretIntake::Submit { payload, .. } = &form.0 else { unreachable!() };
            assert!(!payload.to_string().contains("typed"), "{payload}");
        }
    }

    /// Off is what a workspace from before reads as, and is written as
    /// nothing; a form from before modes reads and is written as it was.
    #[test]
    fn the_vault_lock_and_a_forms_mode_are_silent_until_used() {
        assert!(VaultLockSettings::default().is_default() && VaultLockSettings::default().channels_may_unlock);
        assert_eq!(serde_json::from_value::<VaultLockSettings>(serde_json::json!({ "enabled": true })).unwrap(), VaultLockSettings { enabled: true, channels_may_unlock: true });
        let old = serde_json::json!({ "title": "t", "what": "w", "requester": "r", "name": "n", "secret_kind": "card", "fields": [], "expires_at": 1 });
        let spec: SecretIntakeSpec = serde_json::from_value(old.clone()).unwrap();
        assert!(spec.mode.is_intake());
        assert_eq!(serde_json::to_value(&spec).unwrap(), old);
        let kept = serde_json::json!({ "name": "n", "kind": "card" });
        assert_eq!(serde_json::to_value(serde_json::from_value::<SecretIntakeKept>(kept.clone()).unwrap()).unwrap(), kept);
        let submit = serde_json::json!({ "op": "submit", "token": "sit_x", "payload": "v" });
        assert_eq!(serde_json::to_value(serde_json::from_value::<SecretIntake>(submit.clone()).unwrap()).unwrap(), submit);
        // A no carries nothing typed.
        let deny: SecretIntake = serde_json::from_value(serde_json::json!({ "op": "submit", "token": "sit_x", "deny": true })).unwrap();
        assert!(matches!(deny, SecretIntake::Submit { deny: true, use_recovery_key: false, payload: Value::Null, .. }));
    }

    /// A card's share is said on its own form alone, and none of it is said
    /// where it is not so.
    #[test]
    fn a_cards_share_is_said_on_its_own_form_alone() {
        assert_eq!(serde_json::to_value(SecretIntakeMode::CardApprove).unwrap(), SecretIntakeMode::CARD_APPROVE);
        let link: SecretIntakeLink = serde_json::from_value(serde_json::json!({ "mode": "card_approve", "ask": "ask_01JD0000000000000000000001" })).unwrap();
        assert_eq!(link.mode, Some(SecretIntakeMode::CardApprove));
        let told = serde_json::json!({
            "title": "t", "what": "", "requester": "r", "name": "card-share", "secret_kind": "generic", "fields": [], "expires_at": 1, "mode": "card_approve",
            "card": { "title": "Q3", "kind": "stat", "expires_in_days": 7, "expires_label": "In 7 days", "password": "agent", "replaces_yours": false, "preview_hidden": true, "already_public": true, "options": [{ "id": "allow_once", "label": "Allow once" }] },
        });
        let spec: SecretIntakeSpec = serde_json::from_value(told.clone()).unwrap();
        assert_eq!(spec.card.as_ref().and_then(|card| card.password), Some(crate::cards::PasswordBy::Agent));
        assert_eq!(serde_json::to_value(&spec).unwrap(), told);
        // The password typed on it goes as every form's does.
        let mut form = WipedIntake(SecretIntake::Submit { token: "sit_a".into(), hub_key: None, label: None, payload: serde_json::json!({ "choice": "allow_once", "password": "typed" }), deny: false, use_recovery_key: false });
        form.wipe();
        let SecretIntake::Submit { payload, .. } = &form.0 else { unreachable!() };
        assert!(!payload.to_string().contains("typed"), "{payload}");
    }

    /// A hub from before the assistant was named on a form says neither, and
    /// is read and written as it was; a hub that names it says both.
    #[test]
    fn a_forms_assistant_is_silent_until_named() {
        let old = serde_json::json!({ "title": "t", "what": "w", "requester": "r", "name": "n", "secret_kind": "card", "fields": [], "expires_at": 1 });
        let spec: SecretIntakeSpec = serde_json::from_value(old.clone()).unwrap();
        assert_eq!((&spec.assistant_name, &spec.assistant_picture), (&None, &None));
        assert_eq!(serde_json::to_value(&spec).unwrap(), old);
        let mut new = old;
        new["assistant_name"] = "Atlas".into();
        new["assistant_picture"] = "data:image/png;base64,iVBORw0KGgo=".into();
        let spec: SecretIntakeSpec = serde_json::from_value(new.clone()).unwrap();
        assert_eq!((spec.assistant_name.as_deref(), spec.assistant_picture.as_deref()), (Some("Atlas"), Some("data:image/png;base64,iVBORw0KGgo=")));
        assert_eq!(serde_json::to_value(&spec).unwrap(), new);
        // The largest picture leaves room for the rest under a line's 1 MiB.
        assert!(SECRET_INTAKE_PICTURE_MOST.div_ceil(3) * 4 < 700 * 1024);
    }

    #[test]
    fn an_unlocks_use_is_its_kinds_own() {
        use VaultUnlockAction as A;
        assert_eq!(A::Use.of_kind(SecretKind::Card, false), Some(A::CardFill));
        assert_eq!(A::Use.of_kind(SecretKind::Password, true), Some(A::LoginFill));
        assert_eq!(A::Use.of_kind(SecretKind::Totp, false), Some(A::Totp));
        assert_eq!(A::Use.of_kind(SecretKind::ApiKey, false), Some(A::SecretEnv));
        assert_eq!((A::Totp.of_kind(SecretKind::Password, true), A::Totp.of_kind(SecretKind::Password, false)), (Some(A::Totp), None));
        for action in [A::CardFill, A::LoginFill, A::Totp, A::SecretEnv, A::Use] {
            assert_eq!(action.of_kind(SecretKind::Custom, false), None);
            assert_eq!(serde_json::to_value(action).unwrap(), action.as_str());
        }
        assert_eq!(A::SecretEnv.of_kind(SecretKind::Password, true), Some(A::SecretEnv), "a login's password is a job's variable when asked for by name");
        for kind in [SecretKind::Card, SecretKind::Totp, SecretKind::Custom] {
            assert_eq!(A::SecretEnv.of_kind(kind, true), None, "{kind:?} is never a variable");
        }
    }

    #[test]
    fn a_card_field_of_a_newer_side_reads_as_unknown_and_is_never_advertised() {
        assert_eq!(serde_json::from_value::<CardField>(serde_json::json!("card_pin")).unwrap(), CardField::Unknown);
        assert_eq!(serde_json::from_value::<CardField>(serde_json::json!("card_cvv")).unwrap(), CardField::CardCvv);
        let schema = serde_json::to_string(&schemars::schema_for!(CardField)).unwrap();
        assert!(!schema.contains("unknown"), "{schema}");
    }

    #[test]
    fn intake_frames_read_by_op_and_links_by_relay() {
        let get: SecretIntake = serde_json::from_value(serde_json::json!({ "op": "get_spec", "token": "sit_x" })).unwrap();
        assert_eq!(get.token(), "sit_x");
        let submit: SecretIntake = serde_json::from_value(serde_json::json!({ "op": "submit", "token": "sit_x", "payload": "a-pasted-value" })).unwrap();
        assert!(matches!(submit, SecretIntake::Submit { .. }));
        assert!(!format!("{submit:?}").contains("a-pasted-value") && !format!("{submit:?}").contains("sit_x"), "never printed");
        let hosted = intake_url(Some("https://pill.link"), Some("abc"), Some("KEY"), None, "http://127.0.0.1:1", "hpk_x", "sit_t");
        assert_eq!(hosted, "https://secrets.pill.link/abc#k=KEY&t=sit_t");
        let own = intake_url(Some("https://relay.example.com/"), Some("abc"), Some("KEY"), None, "http://127.0.0.1:1", "hpk_x", "sit_t");
        assert_eq!(own, "https://relay.example.com/secret/abc#k=KEY&t=sit_t");
        let configured = intake_url(Some("https://relay.example.com"), Some("abc"), Some("KEY"), Some("https://forms.example.com/"), "", "", "sit_t");
        assert_eq!(configured, "https://forms.example.com/abc#k=KEY&t=sit_t");
        let direct = intake_url(None, None, None, None, "https://hub.tail/", "hpk_x", "sit_t");
        assert_eq!(direct, "https://hub.tail/secret#k=hpk_x&t=sit_t");
    }

    #[test]
    fn providers_read_by_name_and_own_their_namespaces() {
        for provider in VaultProvider::ALL {
            assert_eq!(VaultProvider::parse(provider.as_str()), Some(provider));
            assert_eq!(serde_json::to_value(provider).unwrap(), serde_json::json!(provider.as_str()));
            assert_eq!(VaultProvider::of_name(&format!("{}/x", provider.key_prefix())), Some(provider));
        }
        assert_eq!(serde_json::from_value::<VaultProvider>(serde_json::json!("lastpass")).unwrap(), VaultProvider::Unknown);
        assert!(!serde_json::to_string(&schemars::schema_for!(VaultProvider)).unwrap().contains("unknown"));
        assert!(synced_name("1p/work/github") && !synced_name("GITHUB") && !synced_name("1p/"));
        assert!(source_secret_reserved("pill.vault_source.vs_a") && source_secret_reserved(" PILL.VAULT_SOURCE.x") && !source_secret_reserved("vault_source"));
        assert!(source_id_ok("vs_abc123") && !source_id_ok("vs_") && !source_id_ok("vs_ABC") && !source_id_ok("abc"));
    }

    #[test]
    fn schedules_say_when_the_next_pull_is_due() {
        const H: Millis = 60 * 60 * 1000;
        let day0 = 1_900_000_000_000 - 1_900_000_000_000 % (24 * H);
        assert_eq!(SyncSchedule::Manual.next_after(None, day0), None);
        assert_eq!(SyncSchedule::Every6h.next_after(None, day0), Some(day0));
        assert_eq!(SyncSchedule::Every6h.next_after(Some(day0), day0), Some(day0 + 6 * H));
        assert_eq!(SyncSchedule::Daily { hour_utc: None }.next_after(Some(day0), day0), Some(day0 + 24 * H));
        let at3 = SyncSchedule::Daily { hour_utc: Some(3) };
        assert_eq!(at3.next_after(None, day0 + H), Some(day0 + 3 * H));
        assert_eq!(at3.next_after(Some(day0 + 3 * H), day0 + 3 * H), Some(day0 + 27 * H));
        assert!(SyncSchedule::Daily { hour_utc: Some(24) }.check().is_err());
        assert_eq!(serde_json::to_value(SyncSchedule::default()).unwrap(), serde_json::json!({ "every": "daily" }));
        assert_eq!(serde_json::from_value::<SyncSchedule>(serde_json::json!({ "every": "6h" })).unwrap(), SyncSchedule::Every6h);
    }

    #[test]
    fn a_source_is_checked_and_holds_no_credential() {
        let node = crate::ids::NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        let source: VaultSource = serde_json::from_value(serde_json::json!({ "id": "vs_a1", "provider": "keepassxc", "label": "KeePassXC", "machine_pool": [node] })).unwrap();
        assert!(source.check().is_ok());
        assert_eq!((source.mode, source.direction, source.locality, source.default_policy), (SyncMode::Mirror, SyncDirection::PullOnly, SyncLocality::MachinePool, GrantMode::AskEachTime), "fail-closed defaults");
        let mut bad = source.clone();
        bad.machine_pool.clear();
        assert!(bad.check().is_err(), "a pool names a machine");
        // A pool's source fetches live on its machines too (VS-1R3 X2).
        let mut jit = source.clone();
        jit.mode = SyncMode::JitMetadata;
        assert!(jit.check().is_ok(), "live fetch on a pool's machine");
        let mut bad = source.clone();
        bad.scope.allow_domains = vec!["not a domain".into()];
        assert!(bad.check().is_err());
        let add: VaultSourceAdd = serde_json::from_value(serde_json::json!({ "provider": "bitwarden", "label": "BW", "credential": "bw-secret-token-123" })).unwrap();
        assert!(add.credential.is_some());
        assert!(!serde_json::to_string(&add).unwrap().contains("bw-secret") && !format!("{add:?}").contains("bw-secret"), "never written or shown");
        let scope = VaultSourceScope { allow_domains: vec!["github.com".into()], deny_domains: vec!["evil.github.com".into()], ..Default::default() };
        assert!(scope.takes_hosts(["api.github.com"]) && !scope.takes_hosts(["evil.github.com"]) && !scope.takes_hosts(["notgithub.com"]) && !scope.takes_hosts(std::iter::empty::<&str>()));
    }

    #[test]
    fn settings_never_carry_a_credential() {
        let ok: BTreeMap<String, String> = [("server_url".to_owned(), "https://vault.example.com/api".to_owned()), ("database_path".to_owned(), "/Users/me/a@b.kdbx".to_owned())].into_iter().collect();
        assert!(check_settings(&ok).is_ok(), "an @ outside an address's authority is fine");
        let fine: BTreeMap<String, String> = [("username".to_owned(), "me@example.com".to_owned()), ("windows_path".to_owned(), "C:\\Users\\me\\a@b.kdbx".to_owned())].into_iter().collect();
        assert!(check_settings(&fine).is_ok());
        for value in ["https://user:pass@vault.example.com", "https://token@vault.example.com/x", "ssh://me@host", "user:pass@vault.example.com"] {
            let bad: BTreeMap<String, String> = [("server_url".to_owned(), value.to_owned())].into_iter().collect();
            assert!(check_settings(&bad).is_err(), "{value}");
        }
        let named: BTreeMap<String, String> = [("api_token".to_owned(), "x".to_owned())].into_iter().collect();
        assert!(check_settings(&named).is_err(), "a key naming a secret");
    }

    #[test]
    fn an_external_item_wipes_and_never_prints_its_values() {
        let item = ExternalItem::new("x", "GitHub").with(|i| {
            i.password = "hunter2-secret".into();
            i.totp_uri = Some("otpauth://totp/x?secret=GEZDGNBV".into());
            i.notes = Some("a note".into());
        });
        let shown = format!("{item:?}");
        assert!(!shown.contains("hunter2") && !shown.contains("GEZDG") && !shown.contains("a note"), "{shown}");
        let mut wiped = item.clone();
        zeroize::Zeroize::zeroize(&mut wiped);
        assert!(wiped.password.is_empty() && wiped.totp_uri.as_deref() == Some(""));
        assert_eq!(serde_json::from_value::<LoginField>(serde_json::json!("pin")).unwrap(), LoginField::Unknown);
        let fill: SecretLoginFill = serde_json::from_value(serde_json::json!({ "login": "1p/github", "field": "totp", "target": "T1" })).unwrap();
        assert_eq!(fill.field, LoginField::Totp);
        assert_eq!((fill.via, fill.pid), (None, None));
        // Through computer use, and by a way of a newer side's.
        let typed: SecretLoginFill = serde_json::from_value(serde_json::json!({ "login": "mac", "field": "password", "via": "cua", "pid": 7, "window_id": 9, "control": "Password", "delivery_mode": "foreground" })).unwrap();
        assert!(!typed.focused && !serde_json::to_string(&typed).unwrap().contains("focused"));
        assert_eq!((typed.via, typed.pid, typed.window_id, typed.control.as_deref(), typed.delivery_mode), (Some(LoginFillVia::Cua), Some(7), Some(9), Some("Password"), Some(CuaDeliveryMode::Foreground)));
        assert_eq!(serde_json::from_value::<LoginFillVia>(serde_json::json!("keyboard")).unwrap(), LoginFillVia::Unknown);
        assert!(!serde_json::to_string(&schemars::schema_for!(LoginFillVia)).unwrap().contains("nknown"));
        for mode in [CuaDeliveryMode::Background, CuaDeliveryMode::Foreground] {
            assert_eq!(serde_json::to_value(mode).unwrap(), mode.as_str());
        }
        let policy: VaultPolicy = serde_json::from_value(serde_json::json!({ "secret": "1p/github", "allow_domains": ["github.com"] })).unwrap();
        assert!(policy.check().is_ok() && !policy.is_plain());
        assert!(VaultPolicy { secret: "x".into(), allow_domains: vec!["nope".into()], ..Default::default() }.check().is_err());
    }

    /// What saving a card risks names nobody, so nothing an asker writes
    /// changes it; and a form's spec from a hub before it, or of anything
    /// else, reads and is written without `card_save`.
    #[test]
    fn a_card_saves_risk_is_fixed_and_its_terms_are_left_out_of_every_other_form() {
        assert_eq!(CARD_SAVE_RISK, "The merchant can charge this card later, for any amount, and Pill can't stop it.");
        assert!(!CARD_SAVE_RISK.contains(['{', '}']));
        let old = serde_json::json!({ "title": "Pay", "what": "A flight", "requester": "You", "name": "CARD", "secret_kind": "card", "expires_at": 1, "mode": "vault_unlock", "action": "card_fill" });
        let mut spec: SecretIntakeSpec = serde_json::from_value(old).unwrap();
        assert!(spec.card_save.is_none() && serde_json::to_value(&spec).unwrap().get("card_save").is_none());
        spec.card_save = Some(CardSaveSpec { vendor: "A shop".into(), purpose: "Later orders".into(), billing_terms: None });
        let said = serde_json::to_value(&spec).unwrap();
        assert_eq!(said["card_save"], serde_json::json!({ "vendor": "A shop", "purpose": "Later orders" }));
        assert_eq!(serde_json::from_value::<SecretIntakeSpec>(said).unwrap(), spec);
    }
}
