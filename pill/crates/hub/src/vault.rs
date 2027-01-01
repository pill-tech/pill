//! The vault (VC-1): typed secrets (a card, a password, a TOTP key, an API
//! key, the member's own fields) kept sealed in `keys.db`, and what may be
//! done with them without their value ever leaving the hub: a TOTP code
//! computed here (`secret.totp_code`), a card's field typed into a page by
//! a node (`secret.card_fill`), a one-use E2EE form to type one in
//! (`secret.intake_link`, answered in [`crate::secret_intake`]).
//!
//! A value is parsed and checked here in buffers wiped when dropped
//! ([`zeroize`]); what is told of it is its safe metadata alone
//! ([`crate::keys::Typed`]): a card's brand, last four and expiry, never
//! its number or its code. Saving, deleting and granting are the owner's
//! alone; a thread uses a card only on a blanket grant or an approved
//! `spend` naming it.

use std::io::Read;

use pill_proto::ask::{secret_name_ok, secret_name_reserved, SecretAskScope, ASSISTANT_THROUGH, SECRET_VALUE_MOST};
use pill_proto::vault::{self as v, CardField, SecretFieldSpec, SecretIntakeMode, SecretKind};
use pill_proto::{Actor, Applied, AskId, Command, Envelope, Member, MemberRole, Output, ProjectId, Rejected, Thread, ThreadId, Workspace, WORKSPACE_KEY};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Digest;
use zeroize::{Zeroize, Zeroizing};

use crate::files::{FillUnanswered, NotSent};
use crate::keys::vault_lock::{is_vault_locked_err, vault_locked_err, VaultSecretKey};
use crate::keys::{is_unread_err, ApprovedUse, Keys, SecretOwner, Typed};
use crate::vault_store::VaultWorks;
use crate::vault_unlock::{Ended, FillLeaseGuard, LeaseId, Material, Place, Use};
use crate::way_in::WayIn;

/// Why a thread in an Isolated VM fills nothing.
pub(crate) const VM_FILLS_NOTHING: &str = "a thread in an isolated VM fills no card or login: a fill types into a browser on a machine outside the VM. Ask your project's Hive (or the member)";

/// Why a thread in an Isolated VM has no item fetched live from a machine.
pub(crate) const VM_FETCHES_NOTHING: &str = "a thread in an isolated VM uses no item fetched live from a machine: that runs its password manager outside the VM. Ask your project's Hive (or the member)";

/// Why a card's fill naming anything but a machine of the owner's (a cloud
/// sandbox, an Agent-Managed server) is refused: a card's value goes only to
/// a machine of the owner's.
pub const NOT_A_MACHINE: &str = "a card is filled only on a machine of the owner's, never in a cloud sandbox or on an Agent-Managed server: name the owner's machine (`node`)";

/// Why a login's fill naming anything but a machine of the owner's is
/// refused (VS-1), as a card's is.
pub const NOT_A_MACHINE_LOGIN: &str = "a login is filled only on a machine of the owner's, never in a cloud sandbox or on an Agent-Managed server: name the owner's machine (`node`)";

/// What a refused owner's command is told.
pub(crate) const OWNER_ONLY: &str = "the vault is the owner's: only the workspace's owner keeps, deletes or grants a vaulted secret";

/// How long an approval holds unused, from its yes: a `spend` naming a card
/// that names no lapse of its own, and an ask naming a login. Four hours, as
/// what the Vault password unlocks; one checkout or sign-in all the same
/// ([`SPEND_CHECKOUT_MS`], [`SPEND_FILLS_MOST`]).
pub(crate) const SPEND_FILL_WINDOW_MS: i64 = v::VAULT_UNLOCK_TTL_MS;

/// Whether the hub answers `command` here, before the record sees it.
pub(crate) fn is_vault_command(command: &Command) -> bool {
    matches!(
        command,
        Command::SecretSave(_) | Command::SecretDelete(_) | Command::SecretSetPolicy(_) | Command::SecretIntakeLink(_) | Command::SecretTotpCode(_) | Command::SecretCardFill(_) | Command::SecretLoginFill(_)
    ) || crate::vault_sync::is_vault_sync_command(command)
        || crate::vault_unlock::is_vault_password_command(command)
        || crate::vault_store::is_store_command(command)
}

// ---------------------------------------------------------------- parsing

/// A typed value checked for its kind: what is sealed (the plain value, or
/// the typed payload's canonical JSON), wiped when dropped, and what is
/// noted beside it.
pub(crate) struct Parsed {
    pub value: Zeroizing<String>,
    pub typed: Typed,
}

/// A number or its digits as text (`12` or `"12"`), for an expiry.
#[derive(Deserialize)]
#[serde(untagged)]
enum Num {
    N(u32),
    T(String),
}

impl Num {
    fn value(&self) -> Option<u32> {
        match self {
            Num::N(n) => Some(*n),
            Num::T(text) => text.trim().parse().ok(),
        }
    }
}

#[derive(Deserialize, Default)]
struct CardIn {
    #[serde(default)]
    cardholder: String,
    #[serde(default)]
    number: String,
    #[serde(default)]
    exp_month: Option<Num>,
    #[serde(default)]
    exp_year: Option<Num>,
    #[serde(default)]
    cvv: String,
    #[serde(default)]
    billing_name: String,
    #[serde(default)]
    billing_address: String,
    #[serde(default)]
    billing_email: String,
    #[serde(default)]
    notes: String,
}

impl Drop for CardIn {
    fn drop(&mut self) {
        self.cardholder.zeroize();
        self.number.zeroize();
        self.cvv.zeroize();
        self.billing_name.zeroize();
        self.billing_address.zeroize();
        self.billing_email.zeroize();
        self.notes.zeroize();
    }
}

/// A card as it is sealed: checked, its number digits alone.
#[derive(Serialize)]
struct CardOut<'a> {
    v: u8,
    kind: &'a str,
    cardholder: &'a str,
    number: &'a str,
    exp_month: u32,
    exp_year: u32,
    cvv: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    billing_name: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    billing_address: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    billing_email: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    notes: &'a str,
}

/// A card read from its payload, checked: its canonical form and its
/// safe metadata.
fn card(raw: &str) -> Result<(Zeroizing<String>, Value), String> {
    let given: CardIn = serde_json::from_str(raw).map_err(|_| "a card is a JSON object: {cardholder, number, exp_month, exp_year, cvv}".to_owned())?;
    card_checked(&given)
}

/// A card checked and sealed.
fn card_checked(card: &CardIn) -> Result<(Zeroizing<String>, Value), String> {
    let digits = Zeroizing::new(card.number.chars().filter(|c| !matches!(c, ' ' | '-')).collect::<String>());
    if !v::card_number_ok(&digits) {
        return Err("the card number is not one: 12 to 19 digits that pass the Luhn check".into());
    }
    let month = card.exp_month.as_ref().and_then(Num::value).unwrap_or(0);
    let year = card.exp_year.as_ref().and_then(Num::value).map(|y| if y < 100 { 2000 + y } else { y }).unwrap_or(0);
    if !v::expiry_ok(month, year) {
        return Err("the expiry is not one: `exp_month` 1 to 12 and `exp_year` 2000 to 2099".into());
    }
    let cvv = Zeroizing::new(card.cvv.trim().to_owned());
    if !v::cvv_ok(&cvv) {
        return Err("the security code is 3 or 4 digits".into());
    }
    let cardholder = card.cardholder.trim();
    if cardholder.chars().count() > 120 || cardholder.chars().any(char::is_control) {
        return Err("the cardholder's name is at most 120 characters on one line".into());
    }
    let out = CardOut {
        v: 1,
        kind: "card",
        cardholder,
        number: &digits,
        exp_month: month,
        exp_year: year,
        cvv: &cvv,
        billing_name: card.billing_name.trim(),
        billing_address: card.billing_address.trim(),
        billing_email: card.billing_email.trim(),
        notes: card.notes.trim(),
    };
    let sealed = Zeroizing::new(serde_json::to_string(&out).map_err(|err| err.to_string())?);
    let meta = v::CardMeta { brand: v::card_brand(&digits).to_owned(), last4: digits[digits.len() - 4..].to_owned(), exp_month: month, exp_year: year, cardholder: cardholder.to_owned() };
    Ok((sealed, serde_json::to_value(meta).map_err(|err| err.to_string())?))
}

/// A login as it is given or sealed: v1 (`url`) or v2 (`urls`, `totp_uri`,
/// `notes`, VS-1). Wiped when dropped.
#[derive(Deserialize, Default)]
pub(crate) struct PasswordIn {
    #[serde(default)]
    pub(crate) username: String,
    #[serde(default)]
    pub(crate) password: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    pub(crate) urls: Vec<String>,
    #[serde(default)]
    pub(crate) totp_uri: String,
    #[serde(default)]
    pub(crate) notes: String,
}

impl Drop for PasswordIn {
    fn drop(&mut self) {
        self.password.zeroize();
        self.username.zeroize();
        self.totp_uri.zeroize();
        self.notes.zeroize();
    }
}

impl PasswordIn {
    /// Its urls, a v1 login's one `url` among them.
    pub(crate) fn all_urls(&self) -> Vec<String> {
        let mut urls: Vec<String> = Vec::new();
        for url in std::iter::once(&self.url).chain(&self.urls).map(|url| url.trim()).filter(|url| !url.is_empty()) {
            if !urls.iter().any(|kept| kept == url) {
                urls.push(url.to_owned());
            }
        }
        urls
    }
}

/// A login as it is sealed (v2), borrowed: no copy of it is left behind.
#[derive(Serialize)]
struct PasswordOut<'a> {
    v: u8,
    kind: &'a str,
    username: &'a str,
    password: &'a str,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    urls: &'a [String],
    #[serde(skip_serializing_if = "str::is_empty")]
    totp_uri: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    notes: &'a str,
}

/// The most urls one login keeps.
pub(crate) const LOGIN_URLS_MOST: usize = 32;
/// A login's notes at most, in bytes.
pub(crate) const LOGIN_NOTES_MOST: usize = 16 * 1024;

/// A TOTP key as it is sealed, borrowed.
#[derive(Serialize)]
struct TotpOut<'a> {
    v: u8,
    kind: &'a str,
    secret: &'a str,
    issuer: &'a str,
    account: &'a str,
    digits: u32,
    period: u64,
    algorithm: &'a str,
}

/// A custom secret as it is sealed, borrowed.
#[derive(Serialize)]
struct CustomOut<'a> {
    v: u8,
    kind: &'a str,
    fields: &'a std::collections::BTreeMap<String, String>,
}

/// A login read from its payload (v1 `{username, password, url}` or v2
/// `{username, password, urls, totp_uri, notes}`), checked: sealed as v2,
/// with its safe metadata (`username`, `urls`, `domains`, `has_totp`).
fn password(raw: &str) -> Result<(Zeroizing<String>, Value), String> {
    let given: PasswordIn = serde_json::from_str(raw).map_err(|_| "a password is a JSON object: {username, password, urls, totp_uri, notes}".to_owned())?;
    login_checked(&given, false)
}

/// A login checked and sealed as v2. `lenient` (a synced item) leaves out
/// a url that is no `http(s)` one rather than refuse it.
pub(crate) fn login_checked(given: &PasswordIn, lenient: bool) -> Result<(Zeroizing<String>, Value), String> {
    if given.password.is_empty() {
        return Err("the password is empty".into());
    }
    let username = given.username.trim();
    if username.chars().count() > 200 || username.chars().any(char::is_control) {
        return Err("a username is at most 200 characters on one line".into());
    }
    let mut urls: Vec<String> = Vec::new();
    for url in given.all_urls() {
        if url.chars().count() > 2048 || url.chars().any(char::is_control) {
            if lenient {
                continue;
            }
            return Err("a url is at most 2048 characters on one line".into());
        }
        match pill_vault_sync::normalize_url(&url) {
            Some(normal) if !urls.contains(&normal) => urls.push(normal),
            Some(_) => {}
            None if lenient => {}
            // Never said back: a value given by mistake may be the password.
            None => return Err("a login's `url` is an http(s) address: one given is not".into()),
        }
    }
    if urls.len() > LOGIN_URLS_MOST {
        if !lenient {
            return Err(format!("a login keeps at most {LOGIN_URLS_MOST} urls"));
        }
        urls.truncate(LOGIN_URLS_MOST);
    }
    let totp_uri = given.totp_uri.trim();
    if !totp_uri.is_empty() {
        // Read as a TOTP key is, so a login's code is one; never kept apart.
        totp(totp_uri).map_err(|why| format!("the login's TOTP key: {why}"))?;
    }
    // A synced login's long notes are cut (never the whole login skipped);
    // one typed in is refused.
    let mut notes = Zeroizing::new(given.notes.clone());
    if notes.len() > LOGIN_NOTES_MOST {
        if !lenient {
            return Err("a login's notes are at most 16 KiB".into());
        }
        let mut at = LOGIN_NOTES_MOST;
        while !notes.is_char_boundary(at) {
            at -= 1;
        }
        let mut cut = Zeroizing::new(notes[..at].to_owned());
        std::mem::swap(&mut notes, &mut cut);
    }
    let out = PasswordOut { v: 2, kind: "password", username, password: &given.password, urls: &urls, totp_uri, notes: &notes };
    let sealed = Zeroizing::new(serde_json::to_string(&out).map_err(|err| err.to_string())?);
    let meta = v::LoginMeta { username: username.to_owned(), url: urls.first().cloned().unwrap_or_default(), domains: pill_vault_sync::domain::domains_of(&urls), urls, has_totp: !totp_uri.is_empty() };
    Ok((sealed, serde_json::to_value(meta).map_err(|err| err.to_string())?))
}

/// One field of a sealed login (v1 or v2), wiped when dropped: its
/// username or password, or its TOTP key's code now.
pub(crate) fn login_field(sealed: &str, field: v::LoginField, now_ms: i64) -> Result<Zeroizing<String>, String> {
    let login: PasswordIn = serde_json::from_str(sealed).map_err(|_| "the kept secret is no login".to_owned())?;
    match field {
        v::LoginField::Username if !login.username.is_empty() => Ok(Zeroizing::new(login.username.clone())),
        v::LoginField::Username => Err("the login keeps no username".into()),
        v::LoginField::Password => Ok(Zeroizing::new(login.password.clone())),
        v::LoginField::Totp => login_totp_code(&login, now_ms).map(|(code, _)| Zeroizing::new(code)),
        v::LoginField::Unknown => Err("no such field of a login".into()),
    }
}

/// The code a login's TOTP key gives at `now_ms`, and for how many seconds
/// more: computed here, never the seed.
fn login_totp_code(login: &PasswordIn, now_ms: i64) -> Result<(String, u64), String> {
    if login.totp_uri.trim().is_empty() {
        return Err("the login keeps no TOTP key".into());
    }
    let (sealed, _) = totp(login.totp_uri.trim()).map_err(|_| "the login's TOTP key is no TOTP key".to_owned())?;
    totp_code(&sealed, now_ms)
}

/// The code a sealed login's TOTP key gives at `now_ms`.
pub(crate) fn password_totp_code(sealed: &str, now_ms: i64) -> Result<(String, u64), String> {
    let login: PasswordIn = serde_json::from_str(sealed).map_err(|_| "the kept secret is no login".to_owned())?;
    login_totp_code(&login, now_ms)
}

/// The hash a TOTP code is made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Algo {
    Sha1,
    Sha256,
    Sha512,
}

impl Algo {
    fn parse(text: &str) -> Option<Algo> {
        match text.trim().to_ascii_uppercase().replace('-', "").as_str() {
            "" | "SHA1" => Some(Algo::Sha1),
            "SHA256" => Some(Algo::Sha256),
            "SHA512" => Some(Algo::Sha512),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Algo::Sha1 => "SHA1",
            Algo::Sha256 => "SHA256",
            Algo::Sha512 => "SHA512",
        }
    }
}

/// A TOTP key as it is sealed.
#[derive(Deserialize, Default)]
struct TotpIn {
    #[serde(default)]
    secret: String,
    #[serde(default)]
    issuer: String,
    #[serde(default)]
    account: String,
    #[serde(default)]
    digits: Option<u32>,
    #[serde(default)]
    period: Option<u64>,
    #[serde(default)]
    algorithm: String,
}

impl Drop for TotpIn {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

/// RFC 4648 base32, any case, spaces, dashes and padding left out.
pub(crate) fn base32(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let mut out = Zeroizing::new(Vec::with_capacity(text.len() * 5 / 8));
    let (mut buffer, mut bits) = (0u64, 0u32);
    for c in text.chars().filter(|c| !matches!(c, ' ' | '-' | '=')) {
        let value = match c.to_ascii_uppercase() {
            c @ 'A'..='Z' => c as u64 - 'A' as u64,
            c @ '2'..='7' => c as u64 - '2' as u64 + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    buffer.zeroize();
    Some(out)
}

/// `%XX` read back, `+` as itself.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(byte) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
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

/// A TOTP key read from a payload: an `otpauth://totp/...` URI, a bare
/// base32 key, or the typed JSON object.
fn totp(raw: &str) -> Result<(Zeroizing<String>, Value), String> {
    let trimmed = raw.trim();
    let mut given: TotpIn = if trimmed.starts_with('{') {
        serde_json::from_str(trimmed).map_err(|_| "a TOTP key is a JSON object: {secret, issuer, account, digits, period, algorithm}".to_owned())?
    } else {
        let mut bare = TotpIn::default();
        bare.secret = trimmed.to_owned();
        bare
    };
    if given.secret.trim().to_ascii_lowercase().starts_with("otpauth://") {
        let uri = Zeroizing::new(std::mem::take(&mut given.secret));
        let rest = uri.trim().get("otpauth://".len()..).unwrap_or_default();
        let (kind_label, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (kind, label) = kind_label.split_once('/').unwrap_or((kind_label, ""));
        if !kind.eq_ignore_ascii_case("totp") {
            return Err("only a time-based (`totp`) key is kept".into());
        }
        let label = percent_decoded(label);
        match label.split_once(':') {
            Some((issuer, account)) => {
                given.issuer = issuer.trim().to_owned();
                given.account = account.trim().to_owned();
            }
            None => given.account = label.trim().to_owned(),
        }
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "secret" => given.secret = percent_decoded(value),
                "issuer" => given.issuer = percent_decoded(value).trim().to_owned(),
                "digits" => given.digits = value.parse().ok(),
                "period" => given.period = value.parse().ok(),
                "algorithm" => given.algorithm = value.to_owned(),
                _ => {}
            }
        }
    }
    totp_checked(&given)
}

/// A TOTP key checked and sealed.
fn totp_checked(given: &TotpIn) -> Result<(Zeroizing<String>, Value), String> {
    let seed = base32(&given.secret).ok_or("a TOTP key is base32 (`A`-`Z`, `2`-`7`)")?;
    if seed.len() < 10 {
        return Err("a TOTP key is at least 16 base32 characters (80 bits)".into());
    }
    let digits = given.digits.unwrap_or(6);
    let period = given.period.unwrap_or(30);
    if !(6..=8).contains(&digits) || !(15..=120).contains(&period) {
        return Err("a TOTP code is 6 to 8 digits, every 15 to 120 seconds".into());
    }
    let algo = Algo::parse(&given.algorithm).ok_or("a TOTP algorithm is SHA1, SHA256 or SHA512")?;
    let (issuer, account) = (given.issuer.trim(), given.account.trim());
    if issuer.chars().count() > 120 || account.chars().count() > 200 || issuer.chars().chain(account.chars()).any(char::is_control) {
        return Err("an issuer is at most 120 characters and an account 200".into());
    }
    let secret: String = given.secret.chars().filter(|c| !matches!(c, ' ' | '-' | '=')).collect::<String>().to_ascii_uppercase();
    let secret = Zeroizing::new(secret);
    let out = TotpOut { v: 1, kind: "totp", secret: &secret, issuer, account, digits, period, algorithm: algo.as_str() };
    let sealed = Zeroizing::new(serde_json::to_string(&out).map_err(|err| err.to_string())?);
    Ok((sealed, json!({ "issuer": issuer, "account": account, "digits": digits, "period": period })))
}

/// A sealed TOTP key as the `otpauth://` URI every other app reads. Refused
/// where what is sealed is no key, or its URI would not read back as the very
/// same one.
pub(crate) fn totp_uri_of(sealed: &str) -> Result<Zeroizing<String>, String> {
    use crate::file_downloads::percent_encode;
    let (sealed, _) = totp(sealed)?;
    let key: TotpIn = serde_json::from_str(&sealed).map_err(|_| "the kept secret is no TOTP key".to_owned())?;
    // `issuer:account`, split at the first colon as it is read: an issuer
    // with one of its own is told whole by its parameter alone.
    let label = match key.issuer.as_str() {
        "" if !key.account.contains(':') => percent_encode(&key.account),
        issuer => format!("{}:{}", percent_encode(&issuer.replace(':', " ")), percent_encode(&key.account)),
    };
    let issuer = if key.issuer.is_empty() { String::new() } else { format!("&issuer={}", percent_encode(&key.issuer)) };
    let uri = Zeroizing::new(format!("otpauth://totp/{label}?secret={}{issuer}&algorithm={}&digits={}&period={}", key.secret, key.algorithm, key.digits.unwrap_or(6), key.period.unwrap_or(30)));
    if *totp(&uri)?.0 != *sealed {
        return Err("the TOTP key cannot be written as an `otpauth://` address".into());
    }
    Ok(uri)
}

#[derive(Deserialize, Default)]
struct CustomIn {
    #[serde(default)]
    fields: std::collections::BTreeMap<String, String>,
}

impl Drop for CustomIn {
    fn drop(&mut self) {
        for value in self.fields.values_mut() {
            value.zeroize();
        }
    }
}

fn custom(raw: &str, spec: &[SecretFieldSpec]) -> Result<(Zeroizing<String>, Value), String> {
    let given: CustomIn = serde_json::from_str(raw).map_err(|_| "a custom secret is a JSON object: {fields: {<key>: <value>}}".to_owned())?;
    custom_checked(&given, spec)
}

/// A custom secret checked and sealed.
fn custom_checked(given: &CustomIn, spec: &[SecretFieldSpec]) -> Result<(Zeroizing<String>, Value), String> {
    if given.fields.is_empty() || given.fields.len() > v::SECRET_FIELDS_MOST {
        return Err(format!("a custom secret has 1 to {} fields", v::SECRET_FIELDS_MOST));
    }
    for key in given.fields.keys() {
        if !v::field_key_ok(key) {
            return Err("a field's key is `[a-z0-9_.-]`, at most 64 bytes".into());
        }
        if !spec.is_empty() && !spec.iter().any(|field| &field.key == key) {
            return Err(format!("`{key}` is no field this secret asks for"));
        }
    }
    for field in spec.iter().filter(|field| field.required) {
        if given.fields.get(&field.key).is_none_or(|value| value.trim().is_empty()) {
            return Err(format!("`{}` is required", field.label));
        }
    }
    let keys: Vec<&String> = given.fields.keys().collect();
    let out = CustomOut { v: 1, kind: "custom", fields: &given.fields };
    let sealed = Zeroizing::new(serde_json::to_string(&out).map_err(|err| err.to_string())?);
    Ok((sealed, json!({ "field_keys": keys })))
}

/// Whether Settings shows only some of what a secret of `kind` keeps, as it
/// is written over there: a login's notes and TOTP key, a card's billing
/// details and notes, are none of them. It shows every field of the others.
fn hides_fields_in_settings(kind: SecretKind) -> bool {
    matches!(kind, SecretKind::Password | SecretKind::Card)
}

/// `its`, left blank by an answer: the one kept.
fn or_kept(its: &mut String, kept: &str) {
    if its.trim().is_empty() {
        its.zeroize();
        its.push_str(kept);
    }
}

/// What is kept does not read as its kind, so nothing is written over it. The
/// app tells it by these words (`client/app/src/asks/refusal.ts`,
/// `client/app/src/settings/vaultRefusal.ts`).
pub(crate) const KEPT_UNREAD: &str = "the kept secret could not be read";

/// `sealed`, made of what was given and what is kept: refused where the two
/// do not fit in one secret, which is never cut.
pub(crate) fn fits_with_kept(sealed: &str) -> Result<(), String> {
    if sealed.len() > SECRET_VALUE_MOST {
        return Err(format!("a secret is at most {} KiB, and with what is kept already this one is more", SECRET_VALUE_MOST / 1024));
    }
    Ok(())
}

/// An ask's answer over a kept secret of its own kind (`given` and `kept`,
/// as they are sealed), with what its form never showed of the kept one: a
/// field it leaves out or blank stays as it was. A login's addresses are not
/// shown either, so the one given goes first and the kept ones stay after
/// it. A TOTP key's seed, digits, period and algorithm are one key's, the
/// answer's alone. Sealed again with its metadata; None where the kind has no
/// such fields. Refused where what is kept does not read as its kind (a login
/// with no password and a card with no number are none), or the two do not fit
/// in one (which the app tells by "at most", and by "kept already"): nothing
/// kept is ever left out unsaid.
fn answered_over(kind: SecretKind, given: &str, kept: &str) -> Result<Option<(Zeroizing<String>, Value)>, String> {
    let unread = |_| "the answer is no secret of its kind".to_owned();
    let kept_unread = |_| KEPT_UNREAD.to_owned();
    let (sealed, meta) = match kind {
        SecretKind::Password => {
            let kept: PasswordIn = serde_json::from_str(kept).map_err(kept_unread)?;
            if kept.password.is_empty() {
                return Err(KEPT_UNREAD.to_owned());
            }
            let mut login: PasswordIn = serde_json::from_str(given).map_err(unread)?;
            or_kept(&mut login.username, &kept.username);
            or_kept(&mut login.totp_uri, &kept.totp_uri);
            or_kept(&mut login.notes, &kept.notes);
            login.urls.extend(kept.all_urls());
            // Counted as they are kept: one written two ways is one.
            let mut urls: Vec<String> = Vec::new();
            for url in login.all_urls().iter().filter_map(|url| pill_vault_sync::normalize_url(url)) {
                if !urls.contains(&url) {
                    urls.push(url);
                }
            }
            login.urls = urls;
            if login.urls.len() > LOGIN_URLS_MOST {
                return Err(format!("a login keeps at most {LOGIN_URLS_MOST} urls, and this one has them already: leave its website blank"));
            }
            login_checked(&login, true)?
        }
        SecretKind::Card => {
            let kept: CardIn = serde_json::from_str(kept).map_err(kept_unread)?;
            if kept.number.is_empty() {
                return Err(KEPT_UNREAD.to_owned());
            }
            let mut card: CardIn = serde_json::from_str(given).map_err(unread)?;
            or_kept(&mut card.billing_name, &kept.billing_name);
            or_kept(&mut card.billing_address, &kept.billing_address);
            or_kept(&mut card.billing_email, &kept.billing_email);
            or_kept(&mut card.notes, &kept.notes);
            card_checked(&card)?
        }
        SecretKind::Custom => {
            let kept: CustomIn = serde_json::from_str(kept).map_err(kept_unread)?;
            let mut custom: CustomIn = serde_json::from_str(given).map_err(unread)?;
            for (key, value) in &kept.fields {
                or_kept(custom.fields.entry(key.clone()).or_default(), value);
            }
            if custom.fields.len() > v::SECRET_FIELDS_MOST {
                return Err(format!("a custom secret has at most {} fields, and with those kept already this one has more: keep it under a new name", v::SECRET_FIELDS_MOST));
            }
            custom_checked(&custom, &[])?
        }
        SecretKind::Totp => {
            let kept: TotpIn = serde_json::from_str(kept).map_err(kept_unread)?;
            totp_named(given, &kept.issuer, &kept.account)?
        }
        SecretKind::Generic | SecretKind::ApiKey => return Ok(None),
    };
    fits_with_kept(&sealed)?;
    Ok(Some((sealed, meta)))
}

/// A TOTP key's answer (`given`, as it is sealed) with the kept key's
/// `issuer` and `account` where it leaves them blank, sealed again.
fn totp_named(given: &str, issuer: &str, account: &str) -> Result<(Zeroizing<String>, Value), String> {
    let mut key: TotpIn = serde_json::from_str(given).map_err(|_| "the answer is no secret of its kind".to_owned())?;
    or_kept(&mut key.issuer, issuer);
    or_kept(&mut key.account, account);
    totp_checked(&key)
}

/// [`totp_named`] over a key that is locked: its names from what is noted
/// beside it (`meta`). None where one the answer leaves blank is not noted, so
/// it may be lost; noted as blank, there is none to lose. Refused where they
/// do not fit in one secret, as an opened one's are ([`answered_over`]).
fn totp_named_as_noted(given: &str, meta: Option<&Value>) -> Result<Option<(Zeroizing<String>, Value)>, String> {
    let key: TotpIn = serde_json::from_str(given).map_err(|_| "the answer is no secret of its kind".to_owned())?;
    let noted = |name: &str| meta.and_then(|meta| meta[name].as_str());
    let (issuer, account) = (noted("issuer"), noted("account"));
    if (key.issuer.trim().is_empty() && issuer.is_none()) || (key.account.trim().is_empty() && account.is_none()) {
        return Ok(None);
    }
    let (sealed, meta) = totp_named(given, issuer.unwrap_or_default(), account.unwrap_or_default())?;
    fits_with_kept(&sealed)?;
    Ok(Some((sealed, meta)))
}

/// Whether a custom secret's answer (`given`, as it is sealed) fills every
/// field noted of the one kept (`meta`), so that writing over it unopened
/// loses none. Not told, or none noted (one is kept with a field at least),
/// it does not.
fn fills_every_field(given: &str, meta: Option<&Value>) -> bool {
    let Ok(given) = serde_json::from_str::<CustomIn>(given) else { return false };
    let Some(keys) = meta.and_then(|meta| meta["field_keys"].as_array()) else { return false };
    !keys.is_empty() && keys.iter().all(|key| key.as_str().and_then(|key| given.fields.get(key)).is_some_and(|value| !value.trim().is_empty()))
}

/// A value given for a secret of `kind`, checked: the plain value for
/// `generic` and `api_key` (one line trimmed, several kept as given), the
/// typed payload's canonical JSON for the others. `label` and `spec` (a
/// custom secret's fields) go with it. Never says the value back in a
/// refusal.
pub(crate) fn parse(kind: SecretKind, raw: &str, label: Option<&str>, spec: &[SecretFieldSpec]) -> Result<Parsed, String> {
    if raw.len() > SECRET_VALUE_MOST {
        return Err(format!("a secret is at most {} KiB", SECRET_VALUE_MOST / 1024));
    }
    if raw.trim().is_empty() {
        return Err("the secret is empty".into());
    }
    let label = match label.map(str::trim).filter(|l| !l.is_empty()) {
        Some(label) if !v::label_ok(label) => return Err(format!("a label is at most {} characters on one line", v::SECRET_LABEL_MOST)),
        label => label.map(str::to_owned),
    };
    let (value, meta) = match kind {
        SecretKind::Generic | SecretKind::ApiKey => {
            let value = if raw.trim().contains('\n') { raw.to_owned() } else { raw.trim().to_owned() };
            (Zeroizing::new(value), None)
        }
        SecretKind::Card => card(raw).map(|(value, meta)| (value, Some(meta)))?,
        SecretKind::Password => password(raw).map(|(value, meta)| (value, Some(meta)))?,
        SecretKind::Totp => totp(raw).map(|(value, meta)| (value, Some(meta)))?,
        SecretKind::Custom => custom(raw, spec).map(|(value, meta)| (value, Some(meta)))?,
    };
    Ok(Parsed { value, typed: Typed { kind, label, meta } })
}

// ------------------------------------------------------------------ TOTP

fn hmac<D: Digest>(key: &[u8], message: &[u8], block: usize) -> Zeroizing<Vec<u8>> {
    let mut padded = Zeroizing::new(if key.len() > block { D::digest(key).to_vec() } else { key.to_vec() });
    padded.resize(block, 0);
    let mut inner = D::new();
    inner.update(padded.iter().map(|b| b ^ 0x36).collect::<Vec<u8>>());
    inner.update(message);
    let inner = inner.finalize();
    let mut outer = D::new();
    outer.update(padded.iter().map(|b| b ^ 0x5c).collect::<Vec<u8>>());
    outer.update(inner);
    Zeroizing::new(outer.finalize().to_vec())
}

/// The RFC 6238 code of `seed` at `unix` seconds: `digits` long, the
/// counter stepping every `period` seconds.
pub(crate) fn totp_at(seed: &[u8], unix: u64, period: u64, digits: u32, algo: Algo) -> String {
    let counter = (unix / period.max(1)).to_be_bytes();
    let mac = match algo {
        Algo::Sha1 => hmac::<sha1::Sha1>(seed, &counter, 64),
        Algo::Sha256 => hmac::<sha2::Sha256>(seed, &counter, 64),
        Algo::Sha512 => hmac::<sha2::Sha512>(seed, &counter, 128),
    };
    let offset = (mac[mac.len() - 1] & 0x0f) as usize;
    let binary = (u32::from(mac[offset] & 0x7f) << 24) | (u32::from(mac[offset + 1]) << 16) | (u32::from(mac[offset + 2]) << 8) | u32::from(mac[offset + 3]);
    let code = binary % 10u32.pow(digits);
    format!("{code:0width$}", width = digits as usize)
}

/// The code a sealed TOTP key gives at `now_ms`, and for how many seconds
/// more it is good.
pub(crate) fn totp_code(sealed: &str, now_ms: i64) -> Result<(String, u64), String> {
    let given: TotpIn = serde_json::from_str(sealed).map_err(|_| "the kept key is no TOTP key".to_owned())?;
    let seed = base32(&given.secret).ok_or("the kept key is no TOTP key")?;
    let period = given.period.unwrap_or(30).clamp(1, 120);
    let unix = (now_ms.max(0) / 1000) as u64;
    let code = totp_at(&seed, unix, period, given.digits.unwrap_or(6).clamp(6, 8), Algo::parse(&given.algorithm).unwrap_or(Algo::Sha1));
    Ok((code, period - unix % period))
}

/// One field of a sealed card, wiped when dropped.
pub(crate) fn card_field(sealed: &str, field: CardField) -> Result<Zeroizing<String>, String> {
    let card: CardIn = serde_json::from_str(sealed).map_err(|_| "the kept secret is no card".to_owned())?;
    let month = card.exp_month.as_ref().and_then(Num::value).unwrap_or(0);
    let year = card.exp_year.as_ref().and_then(Num::value).unwrap_or(0);
    Ok(Zeroizing::new(match field {
        CardField::Cardholder => card.cardholder.clone(),
        CardField::CardNumber => card.number.clone(),
        CardField::CardExpiry => format!("{month:02}/{:02}", year % 100),
        CardField::CardExpMonth => format!("{month:02}"),
        CardField::CardExpYear => format!("{year}"),
        CardField::CardCvv => card.cvv.clone(),
        CardField::Unknown => return Err("no such field of a card".into()),
    }))
}

/// `workspace`, `home` or `project:<id>`, as a secret's owner is said.
pub(crate) fn owner_of(said: Option<&str>) -> Result<SecretOwner, String> {
    match said.map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("workspace") => Ok(SecretOwner::Workspace),
        Some("home") => Ok(SecretOwner::Home),
        Some(text) => text
            .strip_prefix("project:")
            .and_then(SecretOwner::of_project)
            .ok_or_else(|| "`owner` is `workspace`, `home` or `project:<id>`".to_owned()),
    }
}

/// A name a vault secret may be kept under, by the member or a form: a
/// name, none of the hub's own.
pub(crate) fn name_checked(keys: &Keys, name: &str) -> Result<String, Rejected> {
    let name = name.trim();
    if !secret_name_ok(name) {
        return Err(Rejected::invalid(format!("a secret is kept under a name with no spaces or line breaks, at most {} characters", pill_proto::ask::SECRET_NAME_MOST)));
    }
    if secret_name_reserved(name) || crate::way_in::hub_keeps_name(keys, name).map_err(|error| Rejected::Failed { error })? {
        return Err(Rejected::invalid(format!("`{name}` is a name the hub keeps for itself")));
    }
    // A synced manager's namespace (`apw/`, `1p/`...) is its sources' alone
    // (VS-1): a name kept by hand never collides with a synced item. One
    // kept already with no source any more (its source let go with
    // `keep_items`) is the owner's own, written over as any (VS-1R).
    // Not read, it is not known to be: refused.
    if v::synced_name(name) && (synced_in(keys, name)?.is_some() || !keys.try_secret_kept(name).map_err(|error| Rejected::Failed { error })?) {
        return Err(Rejected::invalid(format!("`{name}` is in a password manager's namespace: its items are kept by their source's sync")));
    }
    Ok(name.to_owned())
}

/// Where a password manager source synced `name` from, when one did. Refused
/// where that cannot be read (SEC-7A): taken for the owner's own, it would be
/// changed or let go of here alone, or used though it is gone upstream.
fn synced_in(keys: &Keys, name: &str) -> Result<Option<crate::keys::synced::Provenance>, Rejected> {
    match keys.try_provenance(name) {
        Ok(prov) => Ok(prov.filter(|prov| !prov.source_id.is_empty())),
        Err(why) => {
            eprintln!("pill-hub: where `{name}` was synced from could not be read: {why}");
            Err(Rejected::Failed { error: format!("where `{name}` was synced from could not be read: it is neither used nor changed until it is") })
        }
    }
}

/// A use refused because what is noted of its item (its kind) was not read:
/// never said to be not kept, but of one `hidden` from the asker whose own row
/// is damaged, which would tell that it is there. The store not read is so of
/// any name, kept or not.
fn kind_unread(error: String, hidden: bool, not_kept: impl FnOnce() -> Rejected) -> Rejected {
    if hidden && !is_unread_err(&error) {
        return not_kept();
    }
    Rejected::Failed { error }
}

/// What is noted of an item's kind, or why its own row could not be read: said
/// only to whoever may know it is there ([`WayIn::vault_item_read`]).
pub(crate) type KindRead = Result<Option<Typed>, String>;

/// What `secret.save` and a form answer with, never a value.
pub(crate) fn kept_output(name: &str, version: u64, typed: &Typed) -> Output {
    Output::SecretKept { name: name.to_owned(), version, secret_kind: typed.kind, label: typed.label.clone(), meta: typed.meta.clone() }
}

/// The owner's local import (`pill-hub vault-import`): one typed secret
/// read from `input` (standard input: never an argument, never echoed),
/// sent to the hub as `secret.save` over its local socket as the owner.
/// What it prints is the hub's answer: the name and safe metadata alone.
/// The whole socket request line, wiped when dropped.
pub fn import_request(caller: &Value, name: &str, kind: &str, label: Option<&str>, owner: Option<&str>, replace: bool, mut input: impl Read) -> Result<Zeroizing<String>, String> {
    let kind = SecretKind::parse(kind).ok_or("--kind is one of generic, api_key, password, totp, card, custom")?;
    let mut raw = Zeroizing::new(String::new());
    input.read_to_string(&mut raw).map_err(|err| format!("standard input: {err}"))?;
    if raw.trim().is_empty() {
        return Err("nothing came on standard input: the secret is read from there".into());
    }
    // Checked here first, so a payload that would be refused never leaves
    // this process; the hub checks it again.
    let parsed = parse(kind, raw.trim_end_matches(['\n', '\r']), label, &[]).map_err(|why| format!("refused: {why}"))?;
    #[derive(Serialize)]
    struct Args<'a> {
        name: &'a str,
        kind: &'a str,
        replace: bool,
        value: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<&'a str>,
    }
    #[derive(Serialize)]
    struct Request<'a> {
        r#do: &'a str,
        r#as: &'a Value,
        name: &'a str,
        args: Args<'a>,
    }
    let request = Request { r#do: "command", r#as: caller, name: "secret.save", args: Args { name, kind: kind.as_str(), replace, value: &parsed.value, label, owner } };
    // Written once, from what is borrowed: no copy of the value is left.
    Ok(Zeroizing::new(serde_json::to_string(&request).map_err(|err| err.to_string())?))
}

// --------------------------------------------------------------- the hub

/// A thread's row, and whether it is the owner's assistant or another of
/// Home's.
pub(crate) struct VaultCaller {
    pub(crate) thread: Option<Thread>,
    pub(crate) assistant: bool,
    /// Whose work its is: a policy's grants, and what a project's agents
    /// made for it alone, are read by this, never by the thread's own row
    /// (a helper outside projects works for its nearest parent in one).
    pub(crate) works: VaultWorks,
}

impl VaultCaller {
    /// What `policy` grants it: a thread in no project that is not Home's
    /// has nothing.
    fn grant<'a>(&self, policy: &'a v::VaultPolicy) -> Option<&'a v::GrantRule> {
        self.thread.as_ref()?;
        self.works.grant(policy, self.assistant)
    }
}

/// How long after an approved spend's first fill its other fields may be
/// filled (a checkout form's number, expiry, code and holder).
pub(crate) const SPEND_CHECKOUT_MS: i64 = 5 * 60 * 1000;
/// The most fills one approved spend allows, retries of a form included.
pub(crate) const SPEND_FILLS_MOST: u32 = 10;
/// The most fills of one approved spend, login or unlock given back because
/// the machine refused them before anything of the value reached a page (a
/// wrong selector or frame): past it, the next ones are counted, so a page
/// is never probed without end.
pub(crate) const SPEND_PRE_ENTRY_REFUSALS_MOST: u32 = 30;

/// What a card's approval link is refused with on a hub with cards off.
const CARDS_OFF: &str = "pill.link cards are off on this hub: no approval link is made";

/// The most intake links a thread (or the member) may have open at once.
pub(crate) const INTAKE_OPEN_MOST: usize = 20;

/// How long an approval given before the ledger was kept holds, when it
/// names no lapse of its own ([`ApprovedUses::vouches_for`]).
const UNRECORDED_WINDOW_MS: i64 = 30 * 60 * 1000;

/// The approvals [`ApprovedUses`] counts, as `keys.db` names them: a card's
/// spend, by its ask and part, and an ask naming a login, whole.
const SPEND_USE: &str = "spend";
const LOGIN_USE: &str = "login";

/// An approval, as [`ApprovedUses`] knows it: which of the two it is, its
/// ask, and its part (a login's: none).
type Approval = (&'static str, String, String);

/// Why an approval takes no more uses now.
enum Shut {
    /// Used up, or its window is over.
    Used,
    /// It is another tab's.
    Elsewhere,
    /// Each use it has left is under way.
    Busy,
    /// Its window is over, and each of its uses may yet be given back: good
    /// again if they all are, used up if one is not.
    Held,
}

/// Whether an approval used for `kept` so far, `undecided` of it such as may
/// yet be given back ([`UnderWay::undecided`]), may be used once more, in
/// `place` where it names a tab: within [`SPEND_CHECKOUT_MS`] of the first, in
/// the first's tab, and fewer than [`SPEND_FILLS_MOST`] times. With nothing
/// counted, nothing is begun.
fn open(kept: &ApprovedUse, undecided: u32, place: Option<&Place>, now: i64) -> Result<(), Shut> {
    if kept.count == 0 {
        return Ok(());
    }
    let full = kept.count >= SPEND_FILLS_MOST;
    if now.saturating_sub(kept.first_at) > SPEND_CHECKOUT_MS {
        return Err(if kept.count <= undecided { Shut::Held } else { Shut::Used });
    }
    if full && undecided == 0 {
        return Err(Shut::Used);
    }
    if place.is_some_and(|place| kept.place.as_ref().is_some_and(|its| !its.is(place))) {
        return Err(Shut::Elsewhere);
    }
    if full {
        return Err(Shut::Busy);
    }
    Ok(())
}

/// One use of an approval, held while it is made: counted in `keys.db`, its
/// window begun and its tab pinned, before it is sent. It is given back only
/// where the value is known to have reached no page: it was never sent, or
/// the machine refused it first. Else, dropped once sent
/// ([`UseGuard::sent`]) or the hub stopped meanwhile, it stays counted.
#[must_use = "dropped unsent, the use it holds is given back"]
struct UseGuard<'a> {
    uses: &'a ApprovedUses,
    of: Approval,
    sent: bool,
    settled: bool,
}

impl UseGuard<'_> {
    /// It goes to the machine now.
    fn sent(&mut self) {
        self.sent = true;
    }

    /// It ended so: whether it is counted.
    fn settle(mut self, ended: Ended) -> bool {
        self.settled = true;
        self.uses.ended(&self.of, ended, None)
    }
}

impl Drop for UseGuard<'_> {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        if self.uses.ended(&self.of, if self.sent { Ended::Made } else { Ended::Unsent }, None) && self.sent {
            eprintln!("pill-hub: a fill for ask {} part {:?} was let go once sent, counted as filled", self.of.1, self.of.2);
        }
    }
}

/// The uses of one approval under way in this hub.
#[derive(Default)]
struct UnderWay {
    uses: u32,
    /// Of those, the ones held for a job ([`JobApproval`]): for each, what is
    /// set as its command is handed over.
    jobs: Vec<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl UnderWay {
    /// How many may yet be given back. One a job was handed never is, though
    /// it stays under way as long as the job runs in its sandbox.
    fn undecided(&self) -> u32 {
        let handed_over = self.jobs.iter().filter(|job| job.load(std::sync::atomic::Ordering::Acquire)).count();
        self.uses.saturating_sub(u32::try_from(handed_over).unwrap_or(u32::MAX))
    }
}

/// What approved asks have been used for on this hub
/// ([`WayIn::approved_uses`]): kept in its `keys.db`, so an approval used
/// before a restart is as used after it, and let go only once it has lapsed.
/// What cannot be read or written there is refused.
///
/// Each is asked twice: whether it may be used, as the caller is let in
/// (`_open`, which counts nothing), and for one use to hold, right before it
/// is made (`_reserved`), which alone settles which of two at once has it.
pub(crate) struct ApprovedUses {
    keys: std::sync::Arc<Keys>,
    /// Since when they are kept there.
    since: i64,
    /// The uses of each under way in this hub, each held by its [`UseGuard`]
    /// or [`JobApproval`] and counted there already: only tells one that is
    /// used up from one whose last uses may yet be given back.
    in_flight: std::sync::Mutex<std::collections::HashMap<Approval, UnderWay>>,
}

impl ApprovedUses {
    pub(crate) fn open(keys: std::sync::Arc<Keys>, now: i64) -> Result<ApprovedUses, String> {
        let since = keys.approved_uses_since(now)?;
        Ok(ApprovedUses { keys, since, in_flight: Default::default() })
    }

    /// Whether the yes to `part` may still be used, as far as what was kept
    /// of its uses goes. A hub from before they were kept forgot them as it
    /// stopped, so a yes given to it holds the thirty minutes it was given
    /// for, never four hours: one used and lapsed there is not good again
    /// here. A spend's own lapse is as it was.
    fn vouches_for(&self, part: &pill_proto::Part, now: i64) -> bool {
        let own_lapse = matches!(&part.spec, pill_proto::PartSpec::Spend { expires_at: Some(_), .. });
        part.answer.as_ref().is_some_and(|answer| answer.at >= self.since || own_lapse || now < answer.at.saturating_add(UNRECORDED_WINDOW_MS))
    }

    /// The uses under way. Taken before `keys.db`'s own lock, never after.
    fn under_way(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<Approval, UnderWay>> {
        self.in_flight.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether an approval may be used once more ([`open`]), or why not.
    fn may_use(&self, of: &Approval, place: Option<&Place>, shut: fn(Shut) -> String, now: i64) -> Result<(), String> {
        // Held until `keys.db` is read, so no use ends between the two.
        let under_way = self.under_way();
        let undecided = under_way.get(of).map_or(0, UnderWay::undecided);
        self.keys.approved_use(of.0, &of.1, &of.2, Some(now), |kept| match kept {
            Some(kept) => open(&kept, undecided, place, now).map(|()| None).map_err(shut),
            None => Ok(None),
        })
    }

    /// Holds one use of an approval, counted from here on, in one step with
    /// whether it may be: of two at once, the second sees the first. Kept
    /// past its lapse, four hours from its yes or its own `expires_at`.
    fn reserved(&self, of: Approval, place: Option<&Place>, expires_at: Option<i64>, shut: fn(Shut) -> String, now: i64) -> Result<UseGuard<'_>, String> {
        let mut under_way = self.under_way();
        let undecided = under_way.get(&of).map_or(0, UnderWay::undecided);
        let retain_until = now.saturating_add(SPEND_FILL_WINDOW_MS).max(expires_at.unwrap_or(0));
        self.keys.approved_use(of.0, &of.1, &of.2, Some(now), |kept| {
            let kept = match kept {
                Some(kept) => {
                    open(&kept, undecided, place, now).map_err(shut)?;
                    kept
                }
                None => ApprovedUse { first_at: now, count: 0, refusals: 0, place: None, retain_until },
            };
            let begun = kept.count > 0;
            Ok(Some(ApprovedUse {
                first_at: if begun { kept.first_at } else { now },
                count: kept.count + 1,
                refusals: kept.refusals,
                place: kept.place.filter(|_| begun).or_else(|| place.cloned()),
                retain_until: retain_until.max(kept.retain_until),
            }))
        })?;
        under_way.entry(of.clone()).or_default().uses += 1;
        drop(under_way);
        Ok(UseGuard { uses: self, of, sent: false, settled: false })
    }

    /// One use of an approval ended so: whether it stays counted. It is given
    /// back where it was never sent, and where the machine refused it before
    /// anything of the value reached a page, the first
    /// [`SPEND_PRE_ENTRY_REFUSALS_MOST`] times. The last given back leaves the
    /// approval in no tab, its window not begun. One that cannot be given
    /// back in `keys.db` (as a move copies it, and after) stays counted. `job`: what is set as the command of
    /// the job it was held for is handed over.
    fn ended(&self, of: &Approval, ended: Ended, job: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>) -> bool {
        let mut under_way = self.under_way();
        if let Some(its) = under_way.get_mut(of) {
            its.uses = its.uses.saturating_sub(1);
            if let Some(at) = job.and_then(|job| its.jobs.iter().position(|one| std::sync::Arc::ptr_eq(one, job))) {
                its.jobs.swap_remove(at);
            }
            if its.uses == 0 {
                under_way.remove(of);
            }
        }
        if ended == Ended::Made {
            return true;
        }
        let mut counted = false;
        let kept = self.keys.approved_use(of.0, &of.1, &of.2, None, |kept| {
            let Some(mut kept) = kept else { return Ok(None) };
            if ended == Ended::Refused {
                if kept.refusals >= SPEND_PRE_ENTRY_REFUSALS_MOST {
                    counted = true;
                    return Ok(None);
                }
                kept.refusals += 1;
            }
            kept.count = kept.count.saturating_sub(1);
            if kept.count == 0 {
                kept.place = None;
            }
            Ok(Some(kept))
        });
        if let Err(why) = kept {
            eprintln!("pill-hub: a use of ask {} part {:?} that reached no page stays counted: {why}", of.1, of.2);
            return true;
        }
        counted
    }

    fn spend(ask: &AskId, part: &str) -> Approval {
        (SPEND_USE, ask.to_string(), part.to_owned())
    }

    fn login(ask: &AskId) -> Approval {
        (LOGIN_USE, ask.to_string(), String::new())
    }

    /// Whether an approved spend part may be filled in `place`: refused past
    /// its own checkout window or fill count, whatever the ask's other parts
    /// have left, and in another tab than the one it was filled in or is
    /// being filled in. A fill that names no `place` is refused further on.
    fn spend_open(&self, ask: &AskId, part: &str, place: Option<&Place>, now: i64) -> Result<(), String> {
        self.may_use(&Self::spend(ask, part), place, spend_shut, now)
    }

    /// [`ApprovedUses::spend_open`], of a `card_save` part: counted, windowed
    /// and held to one tab as a spend is, by its own part.
    fn save_open(&self, ask: &AskId, part: &str, place: Option<&Place>, now: i64) -> Result<(), String> {
        self.may_use(&Self::spend(ask, part), place, save_shut, now)
    }

    /// Holds one fill of an approved spend part for `place`, so one yes pays
    /// for one checkout whichever threads fill it: refused as
    /// [`ApprovedUses::spend_open`] refuses, in one step, so of two tabs at
    /// once one has it. Called last, when all else a fill needs is there.
    /// `expires_at`: the spend's own lapse, when it names one.
    fn spend_reserved(&self, ask: &AskId, part: &str, place: &Place, expires_at: Option<i64>, now: i64) -> Result<UseGuard<'_>, String> {
        self.reserved(Self::spend(ask, part), Some(place), expires_at, spend_shut, now)
    }

    /// [`ApprovedUses::spend_reserved`], of a `card_save` part.
    fn save_reserved(&self, ask: &AskId, part: &str, place: &Place, now: i64) -> Result<UseGuard<'_>, String> {
        self.reserved(Self::spend(ask, part), Some(place), None, save_shut, now)
    }

    /// Whether an approved ask's login may be used: refused past its window
    /// ([`SPEND_CHECKOUT_MS`] from the first) or its count
    /// ([`SPEND_FILLS_MOST`]).
    fn login_open(&self, ask: &AskId, now: i64) -> Result<(), String> {
        self.may_use(&Self::login(ask), None, login_shut, now)
    }

    /// Holds one use of an approved ask's login, refused as
    /// [`ApprovedUses::login_open`] refuses.
    fn login_reserved(&self, ask: &AskId, now: i64) -> Result<UseGuard<'_>, String> {
        self.reserved(Self::login(ask), None, None, login_shut, now)
    }

    /// Holds one use of an approved ask's `login` for one job, which sets
    /// `handed_over` as its command is handed over. Refused as
    /// [`ApprovedUses::login_open`] refuses.
    fn login_held_for_job(self: &std::sync::Arc<Self>, ask: AskId, login: &str, handed_over: &std::sync::Arc<std::sync::atomic::AtomicBool>, now: i64) -> Result<JobApproval, String> {
        let mut held = self.login_reserved(&ask, now)?;
        // From here on the job's own, which gives it back or counts it.
        held.settled = true;
        let of = held.of.clone();
        self.under_way().entry(of.clone()).or_default().jobs.push(handed_over.clone());
        Ok(JobApproval { uses: self.clone(), of, login: login.to_owned(), ask, handed_over: handed_over.clone() })
    }

    /// Whether the window of `of`, a use of which is held already, is open
    /// still: that use is counted, so how many are left says nothing of it.
    /// Counts nothing. One no longer kept here has lapsed. Over with each use
    /// of it such as may yet be given back, it is as good as new once they are.
    fn login_held_open(&self, of: &Approval, now: i64) -> Result<(), String> {
        let under_way = self.under_way();
        let undecided = under_way.get(of).map_or(0, UnderWay::undecided);
        self.keys.approved_use(of.0, &of.1, &of.2, Some(now), |kept| match kept {
            Some(kept) if kept.count > 0 && now.saturating_sub(kept.first_at) <= SPEND_CHECKOUT_MS => Ok(None),
            Some(kept) if kept.count <= undecided => Err(login_waited_too_long()),
            _ => Err(login_shut(Shut::Used)),
        })
    }
}

/// One use of an approved ask, held for the one job its login's password is
/// given to: from when the job is taken until its command is handed over.
/// Dropped before that (its machine away, its sandbox never made, stopped
/// while it waited), it goes back as if never asked; after, it is counted.
pub(crate) struct JobApproval {
    uses: std::sync::Arc<ApprovedUses>,
    of: Approval,
    pub(crate) login: String,
    pub(crate) ask: AskId,
    /// Set as the job's command is handed over: one for all the job is given.
    handed_over: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for JobApproval {
    fn drop(&mut self) {
        let made = self.handed_over.load(std::sync::atomic::Ordering::Acquire);
        self.uses.ended(&self.of, if made { Ended::Made } else { Ended::Unsent }, Some(&self.handed_over));
    }
}

/// The approved part a card's fill is counted against: a spend, or a card
/// saved on file (`saves`).
struct SpentOn {
    part: String,
    saves: bool,
    /// The spend's own lapse, when it names one.
    expires_at: Option<i64>,
}

/// What a login or a code is used on.
enum UsedOn {
    /// The owner's own word, or a grant that asks nothing: not counted.
    Grant,
    /// An approved ask, which counts it ([`ApprovedUses::login_reserved`]).
    Ask(AskId),
    /// The owner's unlock, a Vault password being on.
    Unlock(LeaseId),
}

impl UsedOn {
    fn unlock(&self) -> Option<&LeaseId> {
        match self {
            UsedOn::Unlock(unlock) => Some(unlock),
            UsedOn::Grant | UsedOn::Ask(_) => None,
        }
    }
}

/// A use under way (a fill, a code), held on what let it be.
enum FillHeld<'a> {
    /// Nothing counts it: the owner's own, or a blanket grant's.
    Free,
    Approval(UseGuard<'a>),
    Unlock(FillLeaseGuard<'a>),
}

impl FillHeld<'_> {
    /// It goes to the machine now: from here it counts, unless it is settled
    /// as one that does not.
    fn sent(&mut self) {
        match self {
            FillHeld::Free => {}
            FillHeld::Approval(held) => held.sent(),
            FillHeld::Unlock(held) => held.sent(),
        }
    }

    /// It ended so: whether it was counted against anything.
    fn settle(self, ended: Ended) -> bool {
        match self {
            FillHeld::Free => false,
            FillHeld::Approval(held) => held.settle(ended),
            FillHeld::Unlock(held) => held.settle(ended),
        }
    }
}

/// Settles a fill that was sent, on the machine's `answer`: whether it
/// filled the field, and why not. It is given back only where the value is
/// known to have reached no page: it was never sent, or the machine refused
/// it with a code that says so ([`v::is_pre_entry_fill_error`]). Anything
/// else counts as one filled, a page having maybe read it, and is written
/// down (`what`: the field, the machine, who filled it and on which ask;
/// never the value, nor the machine's own words). `cannot`: what a machine
/// whose node fills no such secret is refused with.
fn fill_ended(held: FillHeld<'_>, answer: Result<(bool, Option<String>), FillUnanswered>, what: &str, cannot: &str) -> Result<(), Rejected> {
    let (counted, code, refused) = match answer {
        Ok((true, _)) => {
            held.settle(Ended::Made);
            return Ok(());
        }
        Ok((false, error)) => {
            let ended = if v::is_pre_entry_fill_error(error.as_deref()) { Ended::Refused } else { Ended::Made };
            let code = v::fill_error_code(error.as_deref()).unwrap_or("a reason not known");
            (held.settle(ended), code, Rejected::invalid(format!("the field was not filled: {}", error.unwrap_or_else(|| "the machine said no".into()))))
        }
        Err(FillUnanswered::NotSent(why)) => {
            let refused = match why {
                NotSent::Away => Rejected::Failed { error: crate::files::MACHINE_WENT_AWAY.into() },
                NotSent::CannotFill => Rejected::invalid(cannot),
                NotSent::CannotNameFrame => Rejected::invalid(NO_FRAME_HOST),
            };
            (held.settle(Ended::Unsent), "not sent", refused)
        }
        Err(FillUnanswered::NoAnswer(why)) => (held.settle(Ended::Made), why, Rejected::Failed { error: why.into() }),
    };
    if counted {
        eprintln!("pill-hub: did not fill {what}, counted as filled: {code}");
    }
    Err(refused)
}

/// Why a machine that is away, or whose node fills no card, is refused.
const CANNOT_FILL_CARD: &str = "that machine is away, or its node cannot fill a card yet: update it";
/// The same, for a login.
const CANNOT_FILL_LOGIN: &str = "that machine is away, or its node cannot fill a login yet: update it";
/// The product feature (`pill_proto::features`) that lets a login go anywhere
/// its owner allows it: into any secure page, into an app by computer use, to
/// a job as a variable. Where the hub does not offer it, a login is filled on
/// its own https sites alone, as ever. What a machine's node can do is asked
/// apart from it ([`v::VAULT_LOGIN_ANYWHERE_FEATURE`]).
pub(crate) const LOGIN_ANYWHERE: &str = "vault_login_anywhere";
/// What a fill by computer use, or a job naming an ask for its logins, is
/// refused with where [`LOGIN_ANYWHERE`] is not offered.
pub(crate) const LOGIN_ANYWHERE_OFF: &str = "this hub fills a login into a browser page alone (`secret_login_fill` with `target`): it types none into an app, and gives no job one";

/// Why a login for computer use is refused by a machine whose node types
/// none that way ([`v::VAULT_LOGIN_ANYWHERE_FEATURE`]).
const CANNOT_TYPE_LOGIN: &str = "that machine is away, or its Pill desktop app cannot type a login into an app yet: update it";

/// Refused as a fill naming a frame is by a machine whose node would pass
/// the name over ([`v::VAULT_FILL_FRAME_HOST_FEATURE`]), and might fill
/// another frame.
const NO_FRAME_HOST: &str = "that machine's node cannot target a cross-origin frame yet: update it";

/// Why a `card_save` part is not raised on a hub that does not offer it.
const CARD_SAVE_NOT_OFFERED: &str = "this hub saves no card on file (`card_save`): raise a `spend` naming the `card` for a purchase";

/// Why a spend's fill in another tab than its first is refused.
const SPEND_ELSEWHERE: &str = "this spend's card is pinned to the one tab it was first filled in; another checkout needs a spend of its own";

/// The same, of a card saved on file.
const SAVE_ELSEWHERE: &str = "this ask's card is pinned to the one tab it was first filled in; saving it anywhere else needs a `card_save` of its own";

fn spend_filled_already() -> String {
    format!("this spend's card was filled already: its fields are filled within {} minutes of the first, at most {} times; raise a new spend", SPEND_CHECKOUT_MS / 60_000, SPEND_FILLS_MOST)
}

fn spend_shut(why: Shut) -> String {
    match why {
        // A fill is held for seconds alone, never past its window.
        Shut::Used | Shut::Held => spend_filled_already(),
        Shut::Elsewhere => SPEND_ELSEWHERE.into(),
        Shut::Busy => "this spend's card is being filled now, try again".into(),
    }
}

/// As [`spend_shut`], of a card saved on file.
fn save_shut(why: Shut) -> String {
    match why {
        // A fill is held for seconds alone, never past its window.
        Shut::Used | Shut::Held => format!("this ask's card was filled already: its fields are filled within {} minutes of the first, at most {} times; raise a new `card_save`", SPEND_CHECKOUT_MS / 60_000, SPEND_FILLS_MOST),
        Shut::Elsewhere => SAVE_ELSEWHERE.into(),
        Shut::Busy => "this ask's card is being filled now, try again".into(),
    }
}

fn login_shut(why: Shut) -> String {
    match why {
        // It is held to no one tab.
        Shut::Used | Shut::Elsewhere => login_used_already(),
        Shut::Busy => "this ask's login is being filled now, try again".into(),
        Shut::Held => "this ask's login is held for another job that has not started yet: try again on the same ask once that job has started or ended".into(),
    }
}

fn login_used_already() -> String {
    format!("this ask's login was used already: within {} minutes of the first use, at most {} times; raise a new ask", SPEND_CHECKOUT_MS / 60_000, SPEND_FILLS_MOST)
}

/// Why a job that waited past its ask's window is not given its login,
/// where nothing used the ask.
fn login_waited_too_long() -> String {
    format!("the job waited more than {} minutes to start, so it was not given this ask's login; the ask was not used: start the job again on the same ask", SPEND_CHECKOUT_MS / 60_000)
}

/// Whether two currency codes are the same, case aside.
fn same_currency(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The secret form's own origin the owner set (`PILL_LINK_SECRETS_URL`),
/// when it is one a fragment may go to: `https://`, or this machine's own
/// for tests.
fn secrets_url() -> Option<String> {
    let url = std::env::var("PILL_LINK_SECRETS_URL").ok()?.trim().to_owned();
    let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|base| url.strip_prefix(base).is_some_and(|rest| rest.is_empty() || rest.starts_with(':') || rest.starts_with('/')));
    if url.starts_with("https://") || local {
        Some(url)
    } else {
        if !url.is_empty() {
            eprintln!("pill-hub: PILL_LINK_SECRETS_URL is not an https:// address: left out of secret links");
        }
        None
    }
}

/// An approved spend's terms, for a fill.
#[derive(Debug, PartialEq)]
pub(crate) struct SpendApproval {
    pub amount: Option<i64>,
    pub currency: String,
    pub by: pill_proto::MemberId,
    /// The spend's own lapse, when it names one.
    pub expires_at: Option<i64>,
}

impl SpendApproval {
    /// Whether what `fill` says it pays is within these terms: an amount
    /// above zero, at most the approved one and in its currency; a currency
    /// given alone, the approved one. Neither given: nothing to hold it to.
    fn allows(&self, fill: &v::SecretCardFill) -> bool {
        let same = fill.currency.as_deref().map(|given| same_currency(given, &self.currency));
        match fill.amount_minor {
            Some(asked) => asked > 0 && self.amount.is_some_and(|approved| asked <= approved) && same == Some(true),
            None => same != Some(false),
        }
    }
}

/// What the owner's yes to one part of an ask lets a card be filled for.
#[derive(Debug, PartialEq)]
pub(crate) enum CardApproval {
    /// A purchase, on its terms.
    Spend(SpendApproval),
    /// The card saved on file with one merchant (`card_save`), nothing
    /// charged now, by who said yes.
    Save { by: pill_proto::MemberId },
}

impl CardApproval {
    fn by(&self) -> &pill_proto::MemberId {
        match self {
            CardApproval::Spend(spend) => &spend.by,
            CardApproval::Save { by } => by,
        }
    }

    /// Whether `fill` is within it: a purchase's terms ([`SpendApproval::allows`]);
    /// of a card saved on file, no amount or zero alone, whatever currency
    /// the page names. It approved no charge, so any amount is refused.
    fn allows(&self, fill: &v::SecretCardFill) -> bool {
        match self {
            CardApproval::Spend(spend) => spend.allows(fill),
            CardApproval::Save { .. } => matches!(fill.amount_minor, None | Some(0)),
        }
    }
}

/// The part of an ask a fill is held to and counted against, from its
/// `approved` spends of the card and cards saved on file (at least one). One
/// alone is it, when the fill is within its terms. Of several, only the one
/// the fill's amount and currency single out: never guessed between, and
/// never chosen by how many fills each has left, so a spent part never
/// spills into another's. `saves_offered`: this hub takes a `card_save`
/// part, so a refusal may name it.
fn card_part_for<'a>(approved: &'a [(&'a str, CardApproval)], fill: &v::SecretCardFill, saves_offered: bool) -> Result<&'a str, Rejected> {
    // A spend's fill for nothing, or less: said so, never as an amount past
    // what was approved.
    let for_nothing = fill.amount_minor.is_some_and(|amount| amount <= 0);
    let instead = if saves_offered { "; to save the card on file with nothing charged, raise a `card_save` part" } else { "" };
    if let [(part, approval)] = approved {
        if approval.allows(fill) {
            return Ok(part);
        }
        return Err(Rejected::not_allowed(match approval {
            CardApproval::Spend(spend) if for_nothing => {
                format!("the spend approved {} {}: a `spend` fill's `amount_minor` is above zero and at most that amount{instead}", spend.amount.unwrap_or_default(), spend.currency)
            }
            CardApproval::Spend(spend) => format!("the spend approved {} {}: a fill names that currency and at most that amount", spend.amount.unwrap_or_default(), spend.currency),
            CardApproval::Save { .. } => SAVE_CHARGES_NOTHING.to_owned(),
        }));
    }
    let named = |parts: &[&(&str, CardApproval)]| {
        let each = parts.iter().map(|(part, its)| match its {
            CardApproval::Spend(SpendApproval { amount: Some(amount), currency, .. }) => format!("`{part}` ({amount} {currency})"),
            CardApproval::Spend(SpendApproval { currency, .. }) => format!("`{part}` (no amount, {currency})"),
            CardApproval::Save { .. } => format!("`{part}` (saved on file, no amount)"),
        });
        each.collect::<Vec<_>>().join(", ")
    };
    let fits: Vec<_> = approved.iter().filter(|(_, approval)| approval.allows(fill)).collect();
    match fits.as_slice() {
        [(part, _)] => Ok(part),
        [] => {
            let all = named(&approved.iter().collect::<Vec<_>>());
            let how = if for_nothing { format!("a `spend` fill's `amount_minor` is above zero{instead}. Approved: {all}") } else { format!("a fill names a part's currency and at most its amount, of {all}") };
            Err(Rejected::not_allowed(format!("no approved spend part of this ask allows that amount and currency: {how}")))
        }
        several if several.iter().all(|(_, its)| matches!(its, CardApproval::Spend(_))) => {
            Err(Rejected::not_allowed(format!("more than one approved spend part of this ask fits: pass `part`, one of {}", named(several))))
        }
        several => Err(Rejected::not_allowed(format!("more than one approved part of this ask fits: pass `part`, one of {}", named(several)))),
    }
}

/// Why a fill that names an amount is refused on a card saved on file.
const SAVE_CHARGES_NOTHING: &str = "this ask saves the card on file and approves no charge: leave `amount_minor` out, or raise a `spend` for what is paid";

/// Whether `part` asks to save `card` on file.
fn saves_card(part: &pill_proto::Part, card: &str) -> bool {
    matches!(&part.spec, pill_proto::PartSpec::CardSave { card: named, .. } if named.trim() == card)
}

/// Whether a fill of `card` naming `row` is weighed by that ask alone, never
/// let through by a blanket grant: it has a `card_save` of the card, asked
/// now or not, whatever `part` the fill names. Only one that names a `spend`
/// of the card asked now is let off: a part that is not there, is asked no
/// more or approves no fill opens no grant, or a wrong id would set aside
/// the owner's no.
fn held_to_card_save(row: &pill_proto::Ask, card: &str, part: Option<&str>) -> bool {
    let spends = |part: &pill_proto::Part| matches!(&part.spec, pill_proto::PartSpec::Spend { card: Some(named), .. } if named.trim() == card);
    let names_a_spend = part.is_some() && parts_named(row, part).is_ok_and(|named| !named.is_empty() && named.into_iter().all(spends));
    !names_a_spend && row.parts.iter().any(|part| saves_card(part, card))
}

/// Whether the owner said yes to `part`, a `vault_unlock` of `card`, with
/// the Vault password. Whether what that unlocked is still there is its
/// unlock's to say.
fn card_unlocked(part: &pill_proto::Part, card: &str) -> bool {
    let (pill_proto::PartSpec::VaultUnlock { secret, .. }, Some(answer)) = (&part.spec, &part.answer) else { return false };
    secret.trim() == card && matches!(answer.value, pill_proto::AnswerValue::Yes) && answer.lapsed.is_none() && answer.through == v::VAULT_UNLOCK_THROUGH
}

/// Who said yes to `part`, a `card_save` naming `card`, when it is approved
/// now: not lapsed, and never by his assistant, whatever the card's
/// `channels_may_approve` says of its spends. `unlocked`: it is asked of a
/// yes given with the Vault password, whose unlock says how long it holds (a
/// checkout begun in its four hours has its own window whole), else of one
/// given without, good for 4 hours. Each is good for itself alone, as a
/// spend's is ([`spend_unlocked`], [`spend_approval`]).
fn card_save_approval(part: &pill_proto::Part, card: &str, now: i64, unlocked: bool) -> Option<pill_proto::MemberId> {
    let answer = part.answer.as_ref().filter(|_| saves_card(part, card))?;
    if !matches!(answer.value, pill_proto::AnswerValue::Yes) || answer.lapsed.is_some() || answer.through == ASSISTANT_THROUGH {
        return None;
    }
    if (answer.through == v::VAULT_UNLOCK_THROUGH) != unlocked {
        return None;
    }
    if !unlocked && answer.at.saturating_add(SPEND_FILL_WINDOW_MS) <= now {
        return None;
    }
    answer.by.clone()
}

/// Whether every thread of the project `row` is in may pay with its spends,
/// by naming it: it was raised by a thread of that very project, archived
/// since or not, or outside any thread. An ask about an item is in the
/// item's project, and moves with it while it is open: in another project
/// than its asker's, its spends are its asker's alone.
pub(crate) fn spends_shared(store: &pill_record::SqliteStore, row: &pill_proto::Ask) -> Result<bool, pill_record::StoreError> {
    if row.project.is_none() {
        return Ok(false);
    }
    Ok(match &row.thread {
        Some(asker) => store.find::<Thread>(asker.as_str())?.is_some_and(|asker| asker.project == row.project),
        None => true,
    })
}

/// Whether the owner's yes to `part` was given for `project`'s threads, and
/// its ask `row` is in that project still: where the ask and its asker were
/// as he said it, wherever either went since. A yes that does not say (one
/// from before that was kept) is its asker's alone: where they are now tells
/// nothing of where they were.
fn spend_approved_for(row: &pill_proto::Ask, part: &pill_proto::Part, project: Option<&ProjectId>) -> bool {
    let approved = part.answer.as_ref().and_then(|answer| answer.approved_for.as_ref()).and_then(pill_proto::KeptFor::project);
    approved.is_some_and(|approved| Some(approved) == project && Some(approved) == row.project.as_ref())
}

/// What the ask a fill names is to the thread that names it.
enum NamedAsk {
    /// One whose spends it may pay with: its own, or its project's.
    Ours(Box<pill_proto::Ask>),
    /// One it sees, of another thread, both outside projects.
    AnotherHomes,
    /// None it is told of: not there, withdrawn, another project's, or not
    /// seen by it.
    Unknown,
}

/// Whether `thread` may use what a `vault_unlock` part of `row` opened: its
/// asker alone, or, raised outside a thread, any thread of its project.
fn unlock_is_for(row: &pill_proto::Ask, thread: &Thread) -> bool {
    match &row.thread {
        Some(asker) => *asker == thread.id,
        None => row.project.is_some() && row.project == thread.project,
    }
}

/// The parts of `row` asked now that a fill's `part` names: every one where
/// it names none. An ask keeps its part ids as raised, spaces around them
/// too: the very id named is that part alone, asked now or not, never one
/// that differs by its spaces; only when none is, spaces are set aside. A
/// part no longer asked (what it hung on was answered another way) is never
/// one, whatever answer it holds.
fn parts_named<'a>(row: &'a pill_proto::Ask, named: Option<&str>) -> Result<Vec<&'a pill_proto::Part>, Rejected> {
    if named.is_some_and(|named| named.trim().is_empty()) {
        return Err(Rejected::invalid("`part` must name a part id of `ask`"));
    }
    let exact = named.is_some_and(|named| row.parts.iter().any(|part| part.id == named));
    let is_named = |id: &str| named.is_none_or(|named| if exact { id == named } else { id.trim() == named.trim() });
    Ok(row.active_parts().into_iter().filter(|part| is_named(&part.id)).collect())
}

/// Whether `part` is a spend naming `card` the owner said yes to with the
/// Vault password (VP-1), not lapsed since: its terms when it is. Whether
/// what that unlocked is still there is its unlock's to say.
fn spend_unlocked(part: &pill_proto::Part, card: &str, now: i64) -> Option<SpendApproval> {
    let (pill_proto::PartSpec::Spend { card: Some(named), expires_at, amount, currency, .. }, Some(answer)) = (&part.spec, &part.answer) else { return None };
    let yes = matches!(answer.value, pill_proto::AnswerValue::Yes) && answer.lapsed.is_none() && answer.through == v::VAULT_UNLOCK_THROUGH;
    if named.trim() != card || !yes || expires_at.is_some_and(|at| at <= now) {
        return None;
    }
    Some(SpendApproval { amount: *amount, currency: currency.clone(), by: answer.by.clone()?, expires_at: *expires_at })
}

/// Whether `part` is a spend naming `card` approved now: a member's `yes`,
/// not lapsed, given by the owner in the app or (only while the card lets
/// his channels approve it) through his assistant, within its own lapse or
/// 4 hours of the yes. Its amount, currency and who said yes when it is. A
/// yes given with the Vault password is its unlock's alone
/// ([`spend_unlocked`]), whose uses are not counted here: the password
/// turned off since, it approves nothing more.
pub(crate) fn spend_approval(part: &pill_proto::Part, card: &str, now: i64, channels_may: bool) -> Option<SpendApproval> {
    let (pill_proto::PartSpec::Spend { card: Some(named), expires_at, amount, currency, .. }, Some(answer)) = (&part.spec, &part.answer) else { return None };
    if named != card || !matches!(answer.value, pill_proto::AnswerValue::Yes) || answer.lapsed.is_some() {
        return None;
    }
    // His assistant's yes counts only while the card lets his channels
    // approve it (the record refuses it otherwise).
    if answer.through == ASSISTANT_THROUGH && !channels_may {
        return None;
    }
    if answer.through == v::VAULT_UNLOCK_THROUGH {
        return None;
    }
    if expires_at.unwrap_or(answer.at + SPEND_FILL_WINDOW_MS) <= now {
        return None;
    }
    Some(SpendApproval { amount: *amount, currency: currency.clone(), by: answer.by.clone()?, expires_at: *expires_at })
}

/// Whether `part` is an `approve` naming `login` (in its `action` or
/// `where`), answered yes in the app (never through a channel), not
/// lapsed, within 4 hours of the yes: who said yes when it is.
pub(crate) fn login_approval(part: &pill_proto::Part, login: &str, now: i64) -> Option<pill_proto::MemberId> {
    let (pill_proto::PartSpec::Approve { action, place, .. }, Some(answer)) = (&part.spec, &part.answer) else { return None };
    let names = |text: &str| text.split(|c: char| c.is_whitespace() || matches!(c, '`' | '"' | '\'' | ',' | '(' | ')' | ':' | ';')).any(|word| word.trim_end_matches(['.', '!', '?']) == login);
    if !(names(action) || names(place)) {
        return None;
    }
    if !matches!(answer.value, pill_proto::AnswerValue::Yes) || answer.lapsed.is_some() || answer.through == ASSISTANT_THROUGH {
        return None;
    }
    if answer.at + SPEND_FILL_WINDOW_MS <= now {
        return None;
    }
    answer.by.clone()
}

/// Whether a synced item is gone upstream, so used no more (fail closed):
/// tombstoned, or kept as a conflict because it was deleted upstream while
/// edited here (VS-1R P2-4; its value and its owed write-back are kept for
/// the owner to settle, never filled or read meanwhile).
pub(crate) fn gone_upstream(prov: &crate::keys::synced::Provenance) -> bool {
    prov.tombstoned() || (prov.sync_state == v::SyncState::Conflict && prov.external_hash.is_none())
}

/// Whether what is kept of a synced item is its metadata alone: its value
/// is its manager's, fetched at each use.
pub(crate) fn is_jit(sealed: &str) -> bool {
    serde_json::from_str::<Value>(sealed).is_ok_and(|mut value| {
        let jit = value["kind"] == json!("jit");
        crate::secret_intake::wipe(&mut value);
        jit
    })
}

/// The https origins a machine from before [`v::VAULT_LOGIN_ANYWHERE_FEATURE`]
/// may fill a login on, which fills one on its own sites alone: its urls (a
/// v1 login's one `url` when it keeps no `urls`), each `https://` one's
/// origin, those outside `allow` (when any are named) left out.
pub(crate) fn login_origins(meta: Option<&Value>, allow: &[String]) -> Vec<String> {
    let meta: v::LoginMeta = meta.cloned().and_then(|meta| serde_json::from_value(meta).ok()).unwrap_or_default();
    let urls: Vec<String> = if meta.urls.is_empty() { Some(meta.url.clone()).filter(|url| !url.is_empty()).into_iter().collect() } else { meta.urls };
    let mut origins: Vec<String> = Vec::new();
    for url in &urls {
        let Some(origin) = pill_vault_sync::origin_of(url).filter(|origin| origin.starts_with("https://")) else { continue };
        if !pill_vault_sync::domain::host_within(url, allow) {
            continue;
        }
        if !origins.contains(&origin) {
            origins.push(origin);
        }
    }
    origins
}

/// How a login's field is typed, as its fill says it.
#[derive(Clone, Debug, PartialEq)]
enum FillWay {
    /// Into a tab of the machine's browser.
    Browser,
    /// By computer use, into what this names.
    Cua(v::VaultLoginCuaTarget),
}

impl FillWay {
    /// Which of the two `fill` is for: as `via` says, else as what it names
    /// tells. Refused where that is neither, or both.
    fn of(fill: &v::SecretLoginFill) -> Result<FillWay, String> {
        let given = |text: &Option<String>| text.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let target = v::VaultLoginCuaTarget { pid: fill.pid, window_id: fill.window_id, control: given(&fill.control), focused: fill.focused, delivery_mode: fill.delivery_mode };
        // A field named by nothing but spaces is still one meant.
        let for_cua = target != v::VaultLoginCuaTarget::default() || fill.control.is_some();
        let for_browser = [&fill.target, &fill.selector, &fill.frame].into_iter().any(|text| given(text).is_some());
        if for_browser && (for_cua || fill.via == Some(v::LoginFillVia::Cua)) || for_cua && fill.via == Some(v::LoginFillVia::Browser) {
            return Err("a fill is for a browser tab (`target`, `selector`, `frame`) or for computer use (`pid`, `window_id`, `control`, `focused`, `delivery_mode`), never both".into());
        }
        match fill.via {
            Some(v::LoginFillVia::Unknown) => return Err("`via` is `browser` or `cua`".into()),
            Some(v::LoginFillVia::Cua) => {}
            _ if for_cua => {}
            _ if given(&fill.target).is_some() => return Ok(FillWay::Browser),
            Some(v::LoginFillVia::Browser) => return Err("name the tab it fills (`target`, a `targetId` from `dia_tab_create`)".into()),
            // A tab named by nothing but spaces is still a tab meant.
            None if for_browser || fill.target.is_some() => return Err("name the tab it fills (`target`, a `targetId` from `dia_tab_create`)".into()),
            None => return Err("say where it goes: a browser tab (`target`, a `targetId` from `dia_tab_create`), or `via: \"cua\"` for a native app or a system prompt (the `pid`, `window_id` and `control` you name, or `focused`)".into()),
        }
        if fill.control.is_some() && target.control.is_none() {
            return Err("name the field (`control`) as `computer` shows it, or leave it out".into());
        }
        if target.focused && target.control.is_some() {
            return Err("name the field (`control`) or type where the focus is (`focused`), never both".into());
        }
        if target.focused && target.delivery_mode == Some(v::CuaDeliveryMode::Background) {
            return Err("`focused` types with real keys, in front: leave out `delivery_mode`".into());
        }
        if target.control.is_some() && target.window_id.is_none() {
            return Err("name the window the `control` is in (`pid` and `window_id`)".into());
        }
        if target.window_id.is_some() && target.pid.is_none() {
            return Err("name the `pid` of the app whose `window_id` it is".into());
        }
        // Never what has the focus unless that is said: it may show it.
        if fill.field == v::LoginField::Password && target.window_id.is_none() && !target.focused {
            return Err("name the window the password goes into (`pid` and `window_id`): its password field is found there. For a terminal or a system prompt, which show none, say `focused: true` once it has the focus".into());
        }
        Ok(FillWay::Cua(target))
    }

    /// What it fills, as a checkout or a sign-in is held to it ([`Place`]).
    /// An app's window, its app, or the desktop: never which field, so a
    /// username and a password typed into one dialog are one sign-in.
    fn place<'a>(&self, tab: Option<&'a str>) -> Option<std::borrow::Cow<'a, str>> {
        match self {
            FillWay::Browser => tab.map(Into::into),
            FillWay::Cua(v::VaultLoginCuaTarget { pid: Some(pid), window_id: Some(window), .. }) => Some(format!("cua:win:{pid}:{window}").into()),
            FillWay::Cua(v::VaultLoginCuaTarget { pid: Some(pid), .. }) => Some(format!("cua:pid:{pid}").into()),
            FillWay::Cua(_) => Some("cua:desktop".into()),
        }
    }
}

impl WayIn {
    /// The vault's commands, answered by the hub before (or instead of)
    /// the record ([`is_vault_command`]).
    pub(crate) async fn vault(&self, mut envelope: Envelope) -> Result<Applied, Rejected> {
        // Password manager sources (VS-1), the owner's alone.
        if crate::vault_sync::is_vault_sync_command(&envelope.command) {
            return self.vault_sync_on_heap(envelope).await;
        }
        // The Vault password's own (VP-1), the owner's alone.
        if crate::vault_unlock::is_vault_password_command(&envelope.command) {
            return self.vault_password_on_heap(envelope).await;
        }
        // An agent's own writes, and what the owner does about them (AVW-1):
        // dark until offered.
        if crate::vault_store::is_store_command(&envelope.command) && !self.offers_feature(crate::vault_store::FEATURE) {
            return Err(Rejected::invalid(crate::vault_store::NOT_OFFERED));
        }
        // An agent's value is taken out before anything is copied.
        if let Command::SecretStore(store) = &mut envelope.command {
            let value = Zeroizing::new(std::mem::take(&mut store.value).into_inner());
            let store = std::mem::take(store);
            return self.secret_store_on_heap(envelope.actor.clone(), store, value).await;
        }
        // What Settings changes, the owner's alone, and, while a Vault
        // password is on, only from a screen it is unlocked on: its token
        // is taken out here, before anything is copied.
        let token = match &mut envelope.command {
            Command::SecretSave(save) => Some(save.settings_token.take()),
            Command::SecretDelete(delete) => Some(delete.settings_token.take()),
            Command::SecretSetPolicy(policy) => Some(policy.settings_token.take()),
            Command::SecretRestoreVersion(restore) => Some(restore.settings_token.take()),
            Command::SecretSetOwner(set) => Some(set.settings_token.take()),
            _ => None,
        };
        let mut key = None;
        if let Some(token) = token {
            self.vault_owner_only(&envelope.actor).await?;
            key = self.vault_settings_key(&envelope.actor, token.as_ref())?;
        }
        // A saved value is taken out before anything is copied.
        if let Command::SecretSave(save) = &mut envelope.command {
            let value = save.value.take().map(|key| Zeroizing::new(key.into_inner()));
            let save = v::SecretSave { name: std::mem::take(&mut save.name), kind: save.kind, label: save.label.take(), value: None, owner: save.owner.take(), replace: save.replace, settings_token: None };
            // A synced login changed here (VS-1): owed to its source.
            // Only one a source still syncs: an item kept when its source
            // went (`keep_items`) is the owner's own, saved as any (VS-1R).
            if v::synced_name(&save.name) && self.synced_as(save.name.trim())?.is_some() {
                let value = value.ok_or_else(|| Rejected::invalid("give the secret's `value`"))?;
                return self.vault_synced_save_on_heap(save, value, key).await;
            }
            let name = save.name.clone();
            return self.one_secret(&name, Box::pin(self.secret_save(save, value, key.as_deref()))).await;
        }
        // Each of the rest that changes one secret, or who may use it, is
        // checked and made with nothing else changing it in between.
        let command = envelope.command.clone();
        match command {
            Command::SecretSetPolicy(policy) => {
                self.one_secret(
                    &policy.secret,
                    Box::pin(async {
                        self.policy_names_a_card(&policy)?;
                        self.apply_now(envelope).await
                    }),
                )
                .await
            }
            Command::SecretDelete(delete) => {
                let name = delete.name.clone();
                self.one_secret(&name, Box::pin(self.secret_delete(envelope, delete))).await
            }
            Command::SecretRestoreVersion(restore) => {
                let name = restore.name.clone();
                self.one_secret(&name, Box::pin(self.secret_restore_version(restore, key.as_deref()))).await
            }
            Command::SecretSetOwner(set) => {
                let name = set.name.clone();
                self.one_secret(&name, Box::pin(self.secret_set_owner(set))).await
            }
            Command::SecretIntakeLink(link) => self.secret_intake_link(&envelope.actor, link).await,
            Command::SecretTotpCode(code) => self.secret_totp_code(&envelope.actor, code).await,
            Command::SecretCardFill(fill) => self.secret_card_fill(&envelope.actor, fill).await,
            Command::SecretLoginFill(fill) => self.secret_login_fill_on_heap(envelope.actor.clone(), fill).await,
            _ => Err(Rejected::invalid("not a vault command")),
        }
    }

    /// [`WayIn::vault`], built on the heap here rather than in the frame
    /// of `WayIn::apply`, which awaits it.
    pub(crate) fn vault_on_heap(&self, envelope: Envelope) -> crate::deliverables::OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(self.vault(envelope))
    }

    /// The cards an ask's raise or change names in its `spend` parts,
    /// checked ([`WayIn::check_spend_cards`]) on the heap, built here
    /// rather than in the frame of `WayIn::apply`, which awaits it; and its
    /// `vault_unlock` parts, each stamped with its item's kind
    /// ([`WayIn::check_vault_unlock_parts`]); and a raise's `secret_lease`
    /// parts, each one its target could take
    /// ([`crate::integrations::vault_lease::check_targets`]): a change is
    /// given none, which the record says itself.
    pub(crate) fn spend_cards_checked<'a>(&'a self, envelope: &'a mut Envelope) -> crate::deliverables::OnHeap<'a, Result<(), Rejected>> {
        Box::pin(async move {
            match &mut envelope.command {
                Command::AskRaise(raise) => {
                    self.check_spend_cards(&envelope.actor, &raise.parts).await?;
                    self.check_vault_unlock_parts(&envelope.actor, &mut raise.parts).await?;
                    // Left out, the calling thread, as the record reads it.
                    let thread = raise.thread.as_ref().or(match &envelope.actor {
                        Actor::Thread { thread } => Some(thread),
                        _ => None,
                    });
                    crate::integrations::vault_lease::check_targets(self, thread, &raise.parts).await
                }
                Command::AskUpdate(update) => {
                    for parts in [&mut update.add_parts, &mut update.replace_parts] {
                        self.check_spend_cards(&envelope.actor, parts).await?;
                        self.check_vault_unlock_parts(&envelope.actor, parts).await?;
                    }
                    Ok(())
                }
                _ => Ok(()),
            }
        })
    }

    /// VS-1's own steps, each built on the heap by a plain function, never
    /// in `vault`'s frame (`engineering/hub-debug-stack-headroom`).
    fn vault_synced_save_on_heap(&self, save: v::SecretSave, value: Zeroizing<String>, key: Option<std::sync::Arc<VaultSecretKey>>) -> crate::deliverables::OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(async move { self.vault_synced_save(save, value, key.as_deref()).await })
    }

    fn vault_synced_delete_on_heap(&self, name: String) -> crate::deliverables::OnHeap<'_, Option<Result<Output, Rejected>>> {
        Box::pin(async move { self.vault_synced_delete(&name).await })
    }

    fn secret_login_fill_on_heap(&self, actor: Actor, fill: v::SecretLoginFill) -> crate::deliverables::OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(async move { self.secret_login_fill(&actor, fill).await })
    }

    /// AVW-1's store, on the heap for the same reason.
    fn secret_store_on_heap(&self, actor: Actor, store: v::SecretStore, value: Zeroizing<String>) -> crate::deliverables::OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(async move { self.secret_store(&actor, store, value).await })
    }

    /// [`synced_in`] this hub's own store. One that may be hidden from who asks
    /// is told of by its refusal: the caller sees to that.
    pub(crate) fn synced_as(&self, name: &str) -> Result<Option<crate::keys::synced::Provenance>, Rejected> {
        synced_in(&self.keys, name)
    }

    pub(crate) fn vault_done(&self, output: Output) -> Applied {
        Applied { revision: self.record.revision(), events: Vec::new(), output, replayed: false }
    }

    /// Refused unless `actor` is the workspace's owner.
    pub(crate) async fn vault_owner_only(&self, actor: &Actor) -> Result<(), Rejected> {
        let Actor::Member { member } = actor else { return Err(Rejected::not_allowed(OWNER_ONLY)) };
        let id = member.clone();
        let row = self.record.read_fast(move |store| store.find::<Member>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        match row {
            Some(row) if !row.revoked && row.role == MemberRole::Owner => Ok(()),
            _ => Err(Rejected::not_allowed(OWNER_ONLY)),
        }
    }

    /// A policy that grants anything names a kept card (M6); one that
    /// grants nothing (a secret's policy let go) names whatever it likes.
    fn policy_names_a_card(&self, policy: &v::VaultPolicy) -> Result<(), Rejected> {
        // A synced login's `ask_each_time` is kept (VS-1R2): it names one.
        if policy.clear || (policy.is_plain() && !v::synced_name(&policy.secret)) {
            return Ok(());
        }
        match self.keys.try_secret_typed(policy.secret.trim()).map_err(|error| Rejected::Failed { error })? {
            Some(typed) if typed.kind == SecretKind::Card && policy.allow_domains.is_empty() => Ok(()),
            Some(typed) if typed.kind == SecretKind::Card => Err(Rejected::invalid("`allow_domains` narrows a login's fills: a card has none")),
            // A login's (VS-1): who may fill it without asking, and where.
            Some(typed) if typed.kind == SecretKind::Password => Ok(()),
            // A TOTP key's (VS-1R2, AVW-1): who is given its code without
            // asking, as a login's fill is. With a policy, the owner's own
            // is asked for as it says too.
            Some(typed) if typed.kind == SecretKind::Totp => {
                if policy.allow_domains.is_empty() {
                    Ok(())
                } else {
                    Err(Rejected::invalid("`allow_domains` narrows a login's fills: a TOTP key has none"))
                }
            }
            Some(_) => Err(Rejected::invalid(format!("`{}` is no card or login: a policy grants a vaulted card's or login's use", policy.secret.trim()))),
            None => Err(Rejected::invalid(format!("no card or login is kept under `{}`", policy.secret.trim()))),
        }
    }

    /// Each `spend` part naming a card, and each `card_save`, names a kept
    /// card the raising thread reaches (M6), checked before the record raises
    /// it. A `card_save` is raised only where this hub offers it, and by no
    /// thread in an Isolated VM, which could never fill one: the yes is its
    /// asker's alone. That is said before any card is looked for, so none
    /// learns there which are kept; and one the owner keeps from projects'
    /// lists is to a `card_save` as one not kept.
    pub(crate) async fn check_spend_cards(&self, actor: &Actor, parts: &[pill_proto::NewPart]) -> Result<(), Rejected> {
        let cards: Vec<&str> = parts
            .iter()
            .filter_map(|part| match &part.spec {
                pill_proto::PartSpec::Spend { card: Some(card), .. } | pill_proto::PartSpec::CardSave { card, .. } => Some(card.trim()),
                _ => None,
            })
            .collect();
        if cards.is_empty() {
            return Ok(());
        }
        let saves = parts.iter().any(|part| matches!(part.spec, pill_proto::PartSpec::CardSave { .. }));
        if saves && !self.offers_feature(v::VAULT_CARD_SAVE_FEATURE) {
            return Err(Rejected::invalid(CARD_SAVE_NOT_OFFERED));
        }
        let mut hidden = Vec::new();
        if saves && matches!(actor, Actor::Thread { .. }) {
            self.fills_from_outside_a_vm(actor).await?;
            let caller = self.vault_caller(actor).await?;
            let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
            let kept_from = |card: &str| self.kept_from(&caller, card, ws.as_ref().and_then(|ws| ws.vault_policies.iter().find(|p| p.secret == card)));
            hidden.extend(parts.iter().filter_map(|part| match &part.spec {
                pill_proto::PartSpec::CardSave { card, .. } => Some(card.trim()).filter(|card| kept_from(card)),
                _ => None,
            }));
        }
        for card in cards {
            let refused = || Rejected::invalid(format!("no card is kept under `{card}` that this ask's work reaches: name one `secrets_list` lists"));
            // Each asked whatever the others say, of a name never kept too.
            let (hubs, typed) = self.vault_item_read(card)?;
            let reached = match actor {
                Actor::Thread { thread } => self.vault_reaches(thread, card).await?,
                _ => true,
            };
            if hidden.contains(&card) || hubs || !reached || matches!(&typed, Ok(typed) if typed.as_ref().is_none_or(|typed| typed.kind != SecretKind::Card)) {
                return Err(refused());
            }
            // Its own row not read is not "not kept": said once it is known to
            // be one the thread reaches, so a refusal tells of no other.
            typed.map_err(|error| Rejected::Failed { error })?;
        }
        Ok(())
    }

    /// `parsed`, about to be written from Settings over what is kept under
    /// `name` (`prior`), given what the owner's client is never shown of it:
    /// a login's notes and TOTP key, left out or blank, stay the kept ones,
    /// as a synced login's do (VS-1R4), and so do a card's billing details
    /// and notes. A login's username and addresses are shown there, so
    /// cleared they go. Only over a secret of the same kind: another kind's
    /// fields are none of them. Refused, with nothing written, where they
    /// cannot be told.
    fn unshown_kept(&self, name: &str, prior: &str, parsed: &mut Parsed) -> Result<(), Rejected> {
        let kind = parsed.typed.kind;
        if !hides_fields_in_settings(kind) || self.kind_written_over(name)?.is_none_or(|typed| typed.kind != kind) {
            return Ok(());
        }
        let merged = match kind {
            SecretKind::Password => crate::vault_sync::login_with_unshown_kept(&parsed.value, prior),
            // A card's form shows the same fields in Settings as in an ask.
            SecretKind::Card => answered_over(kind, &parsed.value, prior),
            // Settings shows every field of these (`hides_fields_in_settings`).
            SecretKind::Custom | SecretKind::Totp | SecretKind::Generic | SecretKind::ApiKey => Ok(None),
        };
        if let Some((value, meta)) = merged.map_err(Rejected::invalid)? {
            parsed.value = value;
            parsed.typed.meta = Some(meta);
        }
        Ok(())
    }

    /// `parsed`, an ask's answer about to be written over what is kept under
    /// `name` (`prior`; None: locked by the Vault password, and opened here
    /// with `key`, the vault's, where the owner gave the password with the
    /// answer), given what the ask's form never shows of it: its label, where
    /// the ask names none, and every field left out or blank
    /// ([`answered_over`]).
    /// Only over a secret of the same kind (either plain one is the other's):
    /// another kind's are none of them. Refused, with nothing written, where
    /// they cannot be told: a locked one's not opened, but for a kind with none
    /// to lose and a TOTP key whose issuer and account are each noted beside it
    /// or given by the answer.
    pub(crate) fn unshown_kept_by_answer(&self, name: &str, prior: Option<&str>, key: Option<&VaultSecretKey>, parsed: &mut Parsed) -> Result<(), Rejected> {
        let Some(typed) = self.kind_written_over(name)? else { return Ok(()) };
        let kind = parsed.typed.kind;
        if typed.kind != kind && !(typed.kind.is_plain() && kind.is_plain()) {
            return Ok(());
        }
        if parsed.typed.label.is_none() {
            parsed.typed.label.clone_from(&typed.label);
        }
        let opened = match (prior, key) {
            (None, Some(key)) => Some(self.opened_to_write_over(name, key)?),
            _ => None,
        };
        let Some(prior) = prior.or(opened.as_ref().map(|value| value.as_str())) else {
            if kind == SecretKind::Totp {
                if let Some((value, meta)) = totp_named_as_noted(&parsed.value, typed.meta.as_ref()).map_err(Rejected::invalid)? {
                    parsed.value = value;
                    parsed.typed.meta = Some(meta);
                    return Ok(());
                }
            }
            // The app tells these by "locked by the Vault password"
            // (`client/app/src/asks/refusal.ts`).
            return match kind {
                SecretKind::Generic | SecretKind::ApiKey => Ok(()),
                SecretKind::Custom if fills_every_field(&parsed.value, typed.meta.as_ref()) => Ok(()),
                SecretKind::Password => Err(Rejected::not_allowed(format!(
                    "`{name}` is a login locked by the Vault password: its notes and TOTP key cannot be opened while locked, so it is not written over here; change it in Settings, Vault, then pick it as saved"
                ))),
                SecretKind::Card => Err(Rejected::not_allowed(format!(
                    "`{name}` is a card locked by the Vault password: its billing details and notes cannot be opened while locked, so it is not written over here; change it in Settings, Vault, then pick it as saved"
                ))),
                SecretKind::Custom | SecretKind::Totp => Err(Rejected::not_allowed(format!(
                    "`{name}` is locked by the Vault password and has fields this ask does not fill: they cannot be opened while locked, so it is not written over here; change it in Settings, Vault, then pick it as saved"
                ))),
            };
        };
        if let Some((value, meta)) = answered_over(kind, &parsed.value, prior).map_err(Rejected::invalid)? {
            parsed.value = value;
            parsed.typed.meta = Some(meta);
        }
        Ok(())
    }

    /// What is kept under `name`, locked by the Vault password, opened with
    /// `key`, the vault's, to be written over. Refused, with nothing written,
    /// where it does not open.
    fn opened_to_write_over(&self, name: &str, key: &VaultSecretKey) -> Result<Zeroizing<String>, Rejected> {
        let found = self.keys.open_vault_secret(name, key).map_err(|why| {
            if is_vault_locked_err(&why) {
                Rejected::conflict(crate::keys::vault_lock::LOCK_CHANGED)
            } else if is_unread_err(&why) {
                Rejected::Failed { error: why }
            } else {
                Rejected::invalid(format!("the secret kept under `{name}` could not be read, so it is never written over: keep this one under a new name"))
            }
        })?;
        Ok(found.ok_or_else(|| Rejected::conflict(format!("`{name}` was let go meanwhile: answer the ask again")))?.0)
    }

    /// What is noted of the secret about to be written over. One whose kind
    /// could not be read is not one with nothing to lose: refused as failed,
    /// and nothing is written.
    fn kind_written_over(&self, name: &str) -> Result<Option<Typed>, Rejected> {
        self.keys.try_secret_typed(name).map_err(|error| Rejected::Failed { error: format!("the secret could not be kept: {error}") })
    }

    /// `key`: the vault's, of the owner's own unlocked screen that saves it.
    async fn secret_save(&self, save: v::SecretSave, value: Option<Zeroizing<String>>, key: Option<&VaultSecretKey>) -> Result<Applied, Rejected> {
        let value = value.ok_or_else(|| Rejected::invalid("give the secret's `value`"))?;
        let name = name_checked(&self.keys, &save.name)?;
        let owner = owner_of(save.owner.as_deref()).map_err(Rejected::invalid)?;
        self.project_is_there(&owner).await?;
        let mut parsed = parse(save.kind, &value, save.label.as_deref(), &[]).map_err(Rejected::invalid)?;
        drop(value);
        let infra = crate::reads::secret_infra_while_locked(&self.record, &self.keys).await.map_err(|error| Rejected::Failed { error })?;
        // What a login or a card is written over is opened, locked or not:
        // what is never shown of it is carried over below.
        let carries = save.replace && hides_fields_in_settings(save.kind);
        // One that does not open, or holds a sign-in, is never written over.
        let prior = match self.keys.secret_for_upkeep(&name, key.filter(|_| carries)) {
            Ok(found) => found,
            Err(why) if carries && is_vault_locked_err(&why) => return Err(Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED)),
            // Locked by the Vault password, it is no sign-in (none is ever
            // locked), and is written over with nothing opened.
            Err(why) if is_vault_locked_err(&why) => None,
            // Not read just now, the same save may be sent again: under a
            // new name it would be a second login, without what is kept of
            // the first.
            Err(error) if is_unread_err(&error) => return Err(Rejected::Failed { error }),
            Err(_) => return Err(Rejected::invalid(format!("the secret kept under `{name}` could not be read, so it is never written over: keep this one under a new name"))),
        };
        if prior.as_deref().is_some_and(|prior| crate::signed_in::Held::is_held(prior)) {
            return Err(Rejected::invalid(format!("`{name}` holds a sign-in: it is never written over here")));
        }
        if let Some(prior) = prior.as_deref().filter(|_| carries) {
            self.unshown_kept(&name, prior, &mut parsed)?;
        }
        drop(prior);
        let _writing = self.vault_writing().await?;
        self.stale_policy_dropped(&name).await?;
        let version = self
            .keys
            .put_typed_secret_as(&name, &parsed.value, self.clock.now(), Some(&owner), &parsed.typed, !save.replace, infra.as_ref())
            .map_err(|error| Rejected::Failed { error: format!("the secret could not be kept: {error}") })?;
        let Some(version) = version else {
            // Told beside the refusal alone: not read, it is left unsaid.
            let owner = self.keys.secret_owner(&name).map(|owner| owner.said());
            return Err(Rejected::SecretExists { reason: format!("a secret is kept under `{name}` already: say `replace` to write over it"), name, owner });
        };
        eprintln!("pill-hub: the owner kept a {} secret in the vault as `{name}`", parsed.typed.kind.as_str());
        Ok(self.vault_done(kept_output(&name, version, &parsed.typed)))
    }

    async fn secret_delete(&self, envelope: Envelope, delete: v::SecretDelete) -> Result<Applied, Rejected> {
        let name = delete.name.trim().to_owned();
        if !secret_name_ok(&name) {
            return Err(Rejected::invalid("name a kept secret"));
        }
        if self.hub_keeps(&name)? {
            return Err(Rejected::invalid(format!("`{name}` is a secret the hub keeps for itself: it goes with what it was kept for")));
        }
        let _names = loop {
            // A synced item (VS-1): owed to its two-way source as a delete,
            // refused on a pull-only one.
            if let Some(done) = self.vault_synced_delete_on_heap(name.clone()).await {
                self.let_go_swept(true).await;
                return done.map(|output| self.vault_done(output));
            }
            // One a source let go of, under a name a pull may take again:
            // held until its policy is gone too, so a new item is never kept
            // with what was granted of this one.
            let Some(provider) = v::VaultProvider::of_name(&name) else { break Vec::new() };
            let names = crate::vault_sync::names_held(&self.keys, [provider].into()).await;
            if !self.is_a_sources_item(&name).await? {
                break names;
            }
            // Taken by a pull as this waited: a synced item after all.
        };
        let gone = {
            let _writing = self.vault_writing().await?;
            self.keys.drop_secret(&name).map_err(|error| Rejected::Failed { error })?
        };
        self.let_go_swept(true).await;
        // Its policy goes with it. One that would not go is let go before
        // another is kept under the name (`stale_policy_dropped`).
        let clear = Envelope::new(format!("{}:policy", envelope.id), envelope.actor.clone(), Command::SecretSetPolicy(v::VaultPolicy { secret: name.clone(), clear: true, ..Default::default() }));
        if let Err(err) = self.apply_now(clear).await {
            eprintln!("pill-hub: `{name}` was let go, but its vault policy was not: {err:?}");
        }
        Ok(self.vault_done(Output::SecretDeleted { name, gone }))
    }

    /// Who uses the vault: the owner (never another member, such as a
    /// reviewer link's screen), or a thread that is no contact's
    /// conversation, with whether it is the owner's assistant.
    pub(crate) async fn vault_caller(&self, actor: &Actor) -> Result<VaultCaller, Rejected> {
        match actor {
            Actor::Member { .. } => {
                self.vault_owner_only(actor).await?;
                Ok(VaultCaller { thread: None, assistant: false, works: VaultWorks::default() })
            }
            Actor::Thread { thread } => {
                let id = thread.clone();
                let (row, ws) = self
                    .record
                    .read_fast(move |store| Ok((store.find::<Thread>(id.as_str())?, store.find::<Workspace>(WORKSPACE_KEY)?)))
                    .await
                    .map_err(|err| Rejected::Failed { error: err.to_string() })?;
                let row = row.ok_or_else(|| Rejected::not_allowed("no such thread"))?;
                if row.contact_conversation() {
                    return Err(Rejected::not_allowed("a contact's conversation never reaches the vault"));
                }
                let assistant = ws.and_then(|ws| ws.assistant_thread).is_some_and(|own| own == row.id);
                let works = match &row.project {
                    Some(own) => VaultWorks::of_project(own),
                    // Its chain walked, on the shared readers.
                    None => {
                        let of = row.clone();
                        self.record.read(move |store| VaultWorks::of(store, &of)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?
                    }
                };
                Ok(VaultCaller { thread: Some(row), assistant, works })
            }
            _ => Err(Rejected::not_allowed("the vault is reached by the owner or a thread")),
        }
    }

    /// Refuses a fill to a thread in an Isolated VM: it types into a browser
    /// on a machine outside the VM, whatever grant or yes it holds.
    pub(crate) async fn fills_from_outside_a_vm(&self, actor: &Actor) -> Result<(), Rejected> {
        match crate::file_write::actor_in_vm(&self.record, actor).await {
            Ok(false) => Ok(()),
            Ok(true) => Err(Rejected::not_allowed(VM_FILLS_NOTHING)),
            Err(error) => Err(Rejected::Failed { error }),
        }
    }

    /// Whether the owner keeps `name` from the lists of projects, `caller`'s
    /// among them: said to it as one not kept. Never one its own project's
    /// agents made for it alone (AVW-1).
    pub(crate) fn kept_from(&self, caller: &VaultCaller, name: &str, policy: Option<&v::VaultPolicy>) -> bool {
        caller.thread.is_some() && !caller.assistant && self.kept_from_project(caller.works.project(), name, policy)
    }

    /// [`WayIn::kept_from`], of `project`'s work whoever does it (none: work
    /// in no project).
    pub(crate) fn kept_from_project(&self, project: Option<&ProjectId>, name: &str, policy: Option<&v::VaultPolicy>) -> bool {
        // Not known to be its own, kept from it.
        policy.is_some_and(|p| !p.allow_projects_list) && !self.projects_own_agents(name, project).unwrap_or(false)
    }

    /// The unlock a use of `name` is on while a Vault password is on: none
    /// while it is off (the item's grants decide, as ever). With it on, no
    /// grant does: only the owner's own unlock for this very thread, item
    /// and use, and nobody's word of his own.
    /// `ask` and `part`: the one it names, when it does; `place`: the tab a
    /// fill names.
    async fn vault_unlocked(&self, caller: &VaultCaller, name: &str, action: v::VaultUnlockAction, (ask, part): (Option<&AskId>, Option<&str>), place: Option<&Place>) -> Result<Option<LeaseId>, Rejected> {
        if !self.keys.vault_lock_on() {
            return Ok(None);
        }
        let Some(thread) = &caller.thread else { return Err(Rejected::not_allowed(vault_locked_err(name))) };
        let wanted = Use { thread: &thread.id, project: thread.project.as_ref(), secret: name, action, ask, part, place };
        crate::vault_unlock::unlocked(&self.record, &self.keys, wanted, self.clock.now()).await.map(Some).map_err(Rejected::not_allowed)
    }

    /// What an unlock hands over, used once ([`crate::vault_unlock`]):
    /// taken last, when all else a use needs is there. A fill's (`filling`,
    /// the tab it names) is held, and settled as it ends ([`fill_ended`]).
    fn vault_taken(&self, name: &str, unlock: &LeaseId, filling: Option<Option<&Place>>) -> Result<(Material, Option<FillLeaseGuard<'_>>), Rejected> {
        match filling {
            Some(place) => self.keys.unlock_fill_reserved(unlock, name, place, self.clock.as_ref()).map(|(material, held)| (material, Some(held))),
            None => self.keys.unlock_used(unlock, name, self.clock.now()).map(|material| (material, None)),
        }
        .map_err(|why| Rejected::not_allowed(why.said(name)))
    }

    /// Refuses `thread` (none: the owner) an item of `source` fetched live
    /// when it is in an Isolated VM and the source syncs on the owner's
    /// machines: the fetch runs the manager's program there, outside the VM,
    /// whatever grant or yes it holds. Whether it is in one unread: refused.
    /// What the hub fetches itself reaches no machine, and is refused no one
    /// here.
    pub(crate) async fn fetches_from_outside_a_vm(&self, thread: Option<&ThreadId>, source: &v::VaultSource) -> Result<(), Rejected> {
        let Some(thread) = thread else { return Ok(()) };
        if source.locality == v::SyncLocality::Hub {
            return Ok(());
        }
        match crate::file_write::actor_in_vm(&self.record, &Actor::Thread { thread: thread.clone() }).await {
            Ok(false) => Ok(()),
            Ok(true) => Err(Rejected::not_allowed(VM_FETCHES_NOTHING)),
            Err(error) => Err(Rejected::Failed { error }),
        }
    }

    /// Whether a thread reaches the secret under `name`, as its jobs do
    /// (`reads::secret_uses_of_thread`): never across a compartment's wall.
    pub(crate) async fn vault_reaches(&self, thread: &ThreadId, name: &str) -> Result<bool, Rejected> {
        let (uses, unowned) = crate::reads::secret_uses_of_thread(&self.record, &self.keys, thread).await.map_err(|error| Rejected::Failed { error })?;
        Ok(match uses.get(name) {
            Some(reached) => *reached,
            None => unowned && !matches!(self.keys.try_secret_owner(name).map_err(|error| Rejected::Failed { error })?, Some(SecretOwner::Project(_) | SecretOwner::Home)),
        })
    }

    /// Whether the hub keeps the item under `name` for itself, and what is
    /// noted of its kind: read before a use asks whether its thread reaches
    /// it. The store not read just then is so of any name, kept or not, so it
    /// is refused here, in the same words for each: asked after, it would tell
    /// one kept out of reach from one never kept. The item's own row not read
    /// tells that it is there: its error is the caller's to say, once the
    /// thread is known to reach it ([`kind_unread`]).
    pub(crate) fn vault_item_read(&self, name: &str) -> Result<(bool, KindRead), Rejected> {
        let typed = self.keys.try_secret_typed(name);
        if let Err(error) = &typed {
            if is_unread_err(error) {
                return Err(Rejected::Failed { error: error.clone() });
            }
        }
        Ok((self.hub_keeps(name)?, typed))
    }

    async fn secret_totp_code(&self, actor: &Actor, asked: v::SecretTotpCode) -> Result<Applied, Rejected> {
        let caller = self.vault_caller(actor).await?;
        let name = asked.name.trim().to_owned();
        let not_kept = || Rejected::invalid(format!("no TOTP key is kept under `{name}` that this thread reaches"));
        let (hubs, typed) = self.vault_item_read(&name)?;
        if let Some(thread) = &caller.thread {
            if !self.vault_reaches(&thread.id, &name).await? {
                return Err(not_kept());
            }
        }
        if hubs {
            return Err(not_kept());
        }
        let typed = match typed {
            Ok(typed) => typed.ok_or_else(not_kept)?,
            Err(error) => {
                let policy = self.vault_policy(&name).await?;
                return Err(kind_unread(error, self.kept_from(&caller, &name, policy.as_ref()), not_kept));
            }
        };
        // A login's own TOTP key (VS-1) gives its code too, one login never
        // split into two entries.
        // A live-fetch login's list read no value (VS-1R3 X1): whether it has
        // a TOTP key is the fetched item's to say, one the Vault password
        // locks too (VS-1R4).
        let says_totp = typed.meta.as_ref().is_some_and(|meta| meta["has_totp"] == json!(true));
        let ws = match typed.kind {
            SecretKind::Totp => None,
            SecretKind::Password if says_totp => None,
            _ => self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?,
        };
        let fetched = if typed.kind == SecretKind::Password && !says_totp {
            let policy = ws.as_ref().and_then(|ws| ws.vault_policies.iter().find(|policy| policy.secret == name));
            self.is_synced_jit(&name, ws.as_ref()).map_err(|refused| if self.kept_from(&caller, &name, policy) { not_kept() } else { refused })?
        } else {
            false
        };
        let login_totp = typed.kind == SecretKind::Password && (says_totp || fetched);
        if typed.kind != SecretKind::Totp && !login_totp {
            // A secret kept from projects' lists is to a project's thread as
            // one not kept, whatever its kind (VS-1R): the kind is told only
            // to whoever may know it is there.
            let policy = ws.as_ref().and_then(|ws| ws.vault_policies.iter().find(|policy| policy.secret == name));
            if self.kept_from(&caller, &name, policy) {
                return Err(not_kept());
            }
            return Err(Rejected::invalid(format!("`{name}` is no TOTP key, nor a login with one")));
        }
        // A synced item's code, or a login's own, is a second factor: it is
        // granted as the login's fill is (VS-1 P1-3). A TOTP key the owner
        // kept by hand is as VC-1 has it.
        // With a Vault password on, every code is, by hand or synced: only
        // the owner's own unlock gives one, once.
        // One an agent made, or any with a policy, is granted as a login is
        // too (AVW-1): another project never reads its code unasked.
        // Where it came from not read: as one synced, which refuses it.
        let synced = self.synced_as(&name).map_or(true, |prov| prov.is_some());
        // Who made it not known: as one an agent did, which asks for more.
        let agents = self.keys.agent_made(&name).unwrap_or(true);
        let granted = synced || login_totp || self.keys.vault_lock_on() || agents || self.vault_policy(&name).await?.is_some();
        let (code, valid_for_secs) = if granted {
            self.login_totp_code(&caller, &name, &typed, asked.ask.as_ref()).await?
        } else {
            let sealed = Zeroizing::new(self.keys.try_secret_raw(&name).ok().flatten().ok_or_else(not_kept)?.0);
            totp_code(&sealed, self.clock.now()).map_err(Rejected::invalid)?
        };
        Ok(self.vault_done(Output::TotpCode { name, code, valid_for_secs }))
    }

    /// Whether `caller` may fill `card` now (fail closed):
    /// - the owner himself;
    /// - a blanket grant to it (the assistant's, or its project's), within
    ///   its cap: a capped grant fills only for `amount_minor` and
    ///   `currency` given, in its currency, at or under the cap;
    /// - an approved `spend` naming the card, in an ask it names that its own
    ///   thread raised, or that it sees and its project shares
    ///   ([`spends_shared`]) and shared as he said yes
    ///   ([`spend_approved_for`]), every thread's fills counted together and
    ///   in one tab (`place`): open or answered, never
    ///   withdrawn, its answer not lapsed, approved by the owner in the app
    ///   or, through his assistant, only while the card lets his channels
    ///   approve; within its lapse (4 hours of its yes by default), its
    ///   checkout window and fill count, and its amount and currency when
    ///   given. Of an ask with several such spends, the `part` named, else
    ///   the only one that amount and currency fit (`card_part_for`). Of
    ///   an ask whose parts go together, none until every required one is
    ///   answered;
    /// - an approved `card_save` of the card, in an ask its own thread raised
    ///   ([`card_save_approval`]): for no amount alone, counted, windowed and
    ///   held to one tab as a spend is. A fill naming an ask that has one is
    ///   weighed by that ask, never let through by a blanket grant: the owner
    ///   was asked, and his no holds.
    ///
    /// The part it is counted against, when it is one:
    /// counted only as it ends ([`ApprovedUses::spend_reserved`]).
    async fn vault_may_fill(&self, caller: &VaultCaller, card: &str, fill: &v::SecretCardFill, place: Option<&Place>) -> Result<Option<SpentOn>, Rejected> {
        let Some(thread) = &caller.thread else { return Ok(None) };
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let policy = ws.as_ref().and_then(|ws| ws.vault_policies.iter().find(|p| p.secret == card)).cloned();
        let named = match fill.ask.as_ref() {
            Some(ask) => Some(self.vault_ask_named(thread, ask).await?),
            None => None,
        };
        let saves = matches!(&named, Some(NamedAsk::Ours(row)) if held_to_card_save(row, card, fill.part.as_deref()));
        // A blanket grant fills at once, within its cap; a capped one that
        // misses (or names no amount) falls through to an approved spend
        // when one is named, so the owner's yes to a larger purchase still
        // counts.
        let mut capped: Option<Rejected> = None;
        if let Some(grant) = policy.as_ref().and_then(|p| caller.grant(p)).filter(|grant| grant.is_blanket() && !saves) {
            match grant.max_amount_minor {
                None => return Ok(None),
                Some(most) => {
                    let within = match (fill.amount_minor, fill.currency.as_deref(), grant.currency.as_deref()) {
                        (Some(amount), Some(currency), Some(its)) => amount > 0 && amount <= most && same_currency(currency, its),
                        _ => false,
                    };
                    if within {
                        return Ok(None);
                    }
                    capped = Some(Rejected::not_allowed(format!(
                        "`{card}`'s grant is capped at {most} {}: give `amount_minor` and `currency` within it, or raise a spend and pass its id as `ask`",
                        grant.currency.as_deref().unwrap_or_default()
                    )));
                }
            }
        }
        let refused = || {
            if saves {
                return Rejected::not_allowed(format!("no `card_save` of `{card}` this thread asked for is approved by the owner now in that ask: only its asker fills it, within 4 hours of his yes"));
            }
            capped.clone().unwrap_or_else(|| {
                Rejected::not_allowed(format!(
                    "`{card}` is filled only on a blanket grant or an approved `spend` naming it: raise one (`ask_raise`, kind `spend`, `card: \"{card}\"`) and pass its id as `ask`"
                ))
            })
        };
        let (Some(ask), Some(named)) = (fill.ask.as_ref(), named) else { return Err(refused()) };
        let row = match named {
            NamedAsk::Ours(row) => row,
            NamedAsk::AnotherHomes => {
                return Err(Rejected::not_allowed(format!(
                    "ask `{ask}` belongs to another conversation outside a project: raise a `spend` (`ask_raise`, kind `spend`, `card: \"{card}\"`) from this thread and pass its id as `ask`"
                )));
            }
            NamedAsk::Unknown => return Err(refused()),
        };
        // Parts that go together: a yes to one pays nothing while another
        // may still be refused (as the record has it, `answer_used`).
        if row.together && !row.all_required_answered() {
            return Err(refused());
        }
        let now = self.clock.now();
        let channels_may = policy.as_ref().is_some_and(|p| p.channels_may_approve);
        let mut approved = Vec::new();
        for part in parts_named(&row, fill.part.as_deref())? {
            let own = row.thread.as_ref() == Some(&thread.id);
            // A card saved on file is its asker's alone, whoever else a
            // spend of the same ask is shared with.
            let approval = if saves_card(part, card) {
                card_save_approval(part, card, now, false).filter(|_| own).map(|by| CardApproval::Save { by })
            } else if own || spend_approved_for(&row, part, thread.project.as_ref()) {
                spend_approval(part, card, now, channels_may).map(CardApproval::Spend)
            } else {
                None
            };
            let Some(approval) = approval.filter(|_| self.approved_uses.vouches_for(part, now)) else { continue };
            // Who said yes is the owner, unrevoked (defense in depth: the
            // record lets only a member answer a spend).
            let by = approval.by().clone();
            let owner = self.record.read_fast(move |store| store.find::<Member>(by.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
            if owner.is_some_and(|row| !row.revoked && row.role == MemberRole::Owner) {
                approved.push((part.id.as_str(), approval));
            }
        }
        if approved.is_empty() {
            return Err(refused());
        }
        let part = card_part_for(&approved, fill, self.offers_feature(v::VAULT_CARD_SAVE_FEATURE))?;
        let (saves, expires_at) = match approved.iter().find(|(id, _)| *id == part) {
            Some((_, CardApproval::Spend(spend))) => (false, spend.expires_at),
            _ => (true, None),
        };
        let open = if saves { self.approved_uses.save_open(ask, part, place, now) } else { self.approved_uses.spend_open(ask, part, place, now) };
        open.map_err(Rejected::not_allowed)?;
        Ok(Some(SpentOn { part: part.to_owned(), saves, expires_at }))
    }

    /// The ask `thread` names for a fill, as far as it may know of it. One it
    /// did not raise it must see as it sees any ask (`reads::ask_seen`:
    /// never across a sealed wall, its own project's included when it
    /// straddles one, nor one of a conversation held from it), all read at
    /// once.
    async fn vault_ask_named(&self, thread: &Thread, ask: &AskId) -> Result<NamedAsk, Rejected> {
        let (thread, id) = (thread.clone(), ask.clone());
        self.record
            .read(move |store| {
                let Some(row) = store.find::<pill_proto::Ask>(id.as_str())?.filter(|row| row.state != pill_proto::AskState::Withdrawn) else { return Ok(NamedAsk::Unknown) };
                if row.thread.as_ref() == Some(&thread.id) {
                    return Ok(NamedAsk::Ours(Box::new(row)));
                }
                let ours = row.project == thread.project && spends_shared(store, &row)?;
                let homes = row.thread.is_some() && row.project.is_none() && thread.project.is_none();
                if !(ours || homes) || !crate::reads::ask_seen(store, &crate::reads::sight_of(store, thread)?, &row)? {
                    return Ok(NamedAsk::Unknown);
                }
                Ok(if ours { NamedAsk::Ours(Box::new(row)) } else { NamedAsk::AnotherHomes })
            })
            .await
            .map_err(|err| Rejected::Failed { error: err.to_string() })
    }

    /// The unlock a card's fill is on while a Vault password is on; none
    /// while it is off. Which part of its ask is settled as on a spend
    /// approved with no password (`card_part_for`), from what the owner
    /// said yes to and never from which unlocks are left: a spent part, or
    /// one begun in another tab, never spills into another's. With no ask
    /// named, that of the thread's own oldest unlock of the card.
    async fn vault_card_unlocked(&self, caller: &VaultCaller, card: &str, fill: &v::SecretCardFill, place: Option<&Place>) -> Result<Option<LeaseId>, Rejected> {
        let action = v::VaultUnlockAction::CardFill;
        let ask = match &fill.ask {
            Some(ask) => ask.clone(),
            None => match self.vault_unlocked(caller, card, action, (None, None), place).await? {
                Some(unlock) => unlock.ask,
                None => return Ok(None),
            },
        };
        if !self.keys.vault_lock_on() {
            return Ok(None);
        }
        let locked = || Rejected::not_allowed(vault_locked_err(card));
        let thread = caller.thread.as_ref().ok_or_else(locked)?;
        // Another's ask is told of as none: never what it approved, nor
        // which parts it has.
        let NamedAsk::Ours(row) = self.vault_ask_named(thread, &ask).await? else { return Err(locked()) };
        let now = self.clock.now();
        let parts = parts_named(&row, fill.part.as_deref())?;
        // Each part said yes to with the password: a card saved on file is
        // its asker's alone, unlike a spend, which its project shares.
        let own = row.thread.as_ref() == Some(&thread.id);
        let approval = |part: &pill_proto::Part| {
            if saves_card(part, card) {
                return card_save_approval(part, card, now, true).filter(|_| own).map(|by| CardApproval::Save { by });
            }
            spend_unlocked(part, card, now).map(CardApproval::Spend)
        };
        let approved: Vec<_> = parts.iter().filter_map(|part| Some((part.id.as_str(), approval(part)?))).collect();
        // The card's own unlock, in an ask of its own, names no amount. One
        // not said yes to unlocks nothing, and stands in no other's way.
        let part = match parts.iter().find(|part| card_unlocked(part, card)) {
            // Its asker's alone, unlike a spend, which its project shares.
            Some(_) if !unlock_is_for(&row, thread) => return Err(locked()),
            // Beside a card saved on file, which takes no charge, the two
            // are told apart by name alone.
            Some(_) if fill.part.is_none() && approved.iter().any(|(_, its)| matches!(its, CardApproval::Save { .. })) => {
                return Err(Rejected::not_allowed("more than one part of this ask unlocks the card: pass `part`"));
            }
            Some(part) => part.id.clone(),
            None => {
                if approved.is_empty() {
                    return Err(locked());
                }
                card_part_for(&approved, fill, self.offers_feature(v::VAULT_CARD_SAVE_FEATURE))?.to_owned()
            }
        };
        self.vault_unlocked(caller, card, action, (Some(&ask), Some(&part)), place).await
    }

    async fn secret_card_fill(&self, actor: &Actor, fill: v::SecretCardFill) -> Result<Applied, Rejected> {
        // A field of a newer client's is none this hub fills: refused before
        // anything is read.
        if fill.field == CardField::Unknown {
            return Err(Rejected::invalid("`field` is one of cardholder, card_number, card_expiry, card_exp_month, card_exp_year, card_cvv"));
        }
        self.fills_from_outside_a_vm(actor).await?;
        let caller = self.vault_caller(actor).await?;
        let card = fill.card.trim().to_owned();
        let not_kept = || Rejected::invalid(format!("no card is kept under `{card}` that this thread reaches"));
        // A card the owner keeps from projects' lists is still theirs to use
        // on a grant or an approved spend; with neither, it is to them as
        // one not kept (the same words, so none learns it is there).
        let mut hidden = false;
        let (hubs, typed) = self.vault_item_read(&card)?;
        if let Some(thread) = &caller.thread {
            if !self.vault_reaches(&thread.id, &card).await? {
                return Err(not_kept());
            }
            if !caller.assistant {
                let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
                hidden = ws.is_some_and(|ws| ws.vault_policies.iter().any(|p| p.secret == card && !p.allow_projects_list));
            }
        }
        if hubs {
            return Err(not_kept());
        }
        let typed = typed.map_err(|error| kind_unread(error, hidden, not_kept))?.ok_or_else(not_kept)?;
        if typed.kind != SecretKind::Card {
            return Err(not_kept());
        }
        let place = fill_place(&caller, fill.node.as_ref(), fill.target.as_deref());
        let may = match self.vault_card_unlocked(&caller, &card, &fill, place.as_ref()).await {
            Ok(Some(unlock)) => Ok((Some(unlock), None)),
            Ok(None) => self.vault_may_fill(&caller, &card, &fill, place.as_ref()).await.map(|spent| (None, spent)),
            Err(refused) => Err(refused),
        };
        let (unlock, spent) = match may {
            Ok(may) => may,
            Err(_) if hidden => return Err(not_kept()),
            Err(refused) => return Err(refused),
        };
        // The tab it fills is named (VC-4: a `targetId` from
        // `dia_tab_create`): never a focused window of the owner's.
        if fill.target.as_deref().is_none_or(|target| target.trim().is_empty()) {
            return Err(Rejected::invalid("name the tab it fills (`target`, a `targetId` from `dia_tab_create`)"));
        }
        let node = fill.node.clone().or_else(|| caller.thread.as_ref().and_then(|t| t.node.clone())).ok_or_else(|| Rejected::invalid("name the machine whose browser it fills (`node`)"))?;
        let nodes = self.places.nodes.get().ok_or_else(|| Rejected::Failed { error: "the hub has no machines yet".into() })?;
        // Only on a machine of the owner's (VC-4, Reviews #41679 and #42065):
        // never a cloud sandbox's link, a node whose hello named its
        // provider, or one the record does not keep, or keeps as no machine of the owner's (a
        // provider's sandbox, an Agent-Managed server an agent runs, a
        // revoked node: `Node::is_machine`). Asked before what it says and
        // before the card is unsealed: its own word that it fills counts
        // for nothing.
        let row_not_machine = {
            let id = node.clone();
            self.record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?.is_none_or(|row| !row.is_machine())
        };
        if nodes.is_sandbox_link(&node) || nodes.in_sandbox(&node) || row_not_machine {
            return Err(Rejected::invalid(NOT_A_MACHINE));
        }
        if !nodes.says(&node, v::VAULT_CARD_FILL_FEATURE) {
            return Err(Rejected::invalid(CANNOT_FILL_CARD));
        }
        let frame_host = fill.frame.filter(|frame| !frame.trim().is_empty());
        if frame_host.is_some() && !nodes.says(&node, v::VAULT_FILL_FRAME_HOST_FEATURE) {
            return Err(Rejected::invalid(NO_FRAME_HOST));
        }
        let files = self.files.get().ok_or_else(|| Rejected::Failed { error: "the hub cannot reach machines yet".into() })?;
        let last4 = typed.meta.as_ref().and_then(|m| m["last4"].as_str()).unwrap_or_default().to_owned();
        // Lost to another fill since it was let in, it is told no more of a
        // hidden card than one refused then.
        let lost = |refused: Rejected| if hidden { not_kept() } else { refused };
        // Held last, right before it goes to the machine: counted from here
        // on, and given back only if it ends as one that reached no page
        // ([`fill_ended`]). Not while a move copies the hub, nor once it has
        // moved: a count kept here alone would let the same yes pay again
        // there. Let go of before the machine is asked.
        let writing = self.vault_writing().await?;
        let (mut value, mut held) = match &unlock {
            Some(unlock) => {
                let (material, held) = self.vault_taken(&card, unlock, Some(place.as_ref())).map_err(lost)?;
                let Material::Value(sealed) = material else { return Err(not_kept()) };
                (card_field(&sealed, fill.field).map_err(Rejected::invalid)?, held.map_or(FillHeld::Free, FillHeld::Unlock))
            }
            None => {
                let sealed = Zeroizing::new(self.keys.try_secret_raw(&card).ok().flatten().ok_or_else(not_kept)?.0);
                let value = card_field(&sealed, fill.field).map_err(Rejected::invalid)?;
                let held = match (&fill.ask, &spent) {
                    (Some(ask), Some(on)) => {
                        let elsewhere = if on.saves { SAVE_ELSEWHERE } else { SPEND_ELSEWHERE };
                        let held = place.as_ref().ok_or_else(|| elsewhere.to_owned()).and_then(|place| {
                            let now = self.clock.now();
                            if on.saves { self.approved_uses.save_reserved(ask, &on.part, place, now) } else { self.approved_uses.spend_reserved(ask, &on.part, place, on.expires_at, now) }
                        });
                        FillHeld::Approval(held.map_err(|why| lost(Rejected::not_allowed(why)))?)
                    }
                    _ => FillHeld::Free,
                };
                (value, held)
            }
        };
        drop(writing);
        // The order owns the one copy, wiped when it goes (`VaultCardFill`'s
        // `Drop`).
        let order = pill_proto::wire::VaultCardFill {
            id: String::new(),
            card: card.clone(),
            field: fill.field,
            value: std::mem::take(&mut *value),
            thread: caller.thread.as_ref().map(|t| t.id.clone()),
            target: fill.target,
            selector: fill.selector,
            frame_host,
        };
        // The spend it is counted against, when no grant covered it; the
        // part's id is the asker's own words, so escaped.
        let on = match (&unlock, &fill.ask, &spent) {
            (Some(unlock), ..) => format!(" for ask {} part {:?}", unlock.ask, unlock.part),
            (None, Some(ask), Some(on)) => format!(" for ask {ask} part {:?}", on.part),
            _ => String::new(),
        };
        // Who fills it: no longer always the ask's own thread.
        let by = caller.thread.as_ref().map(|thread| format!(" by thread {}", thread.id)).unwrap_or_default();
        let what = format!("`{}` of card `{card}` on {node}{by}{on}", fill.field.as_str());
        held.sent();
        let answer = files.vault_card_fill(&node, order).await.map(|mut filled| (filled.ok, filled.error.take()));
        fill_ended(held, answer, &what, CANNOT_FILL_CARD)?;
        eprintln!("pill-hub: filled {what}");
        Ok(self.vault_done(Output::CardFilled { ok: true, card, field: fill.field, last4 }))
    }

    /// Whether `caller` may use the login or synced item `name` now (fail
    /// closed): the owner himself; else, where the item has a policy of its
    /// own, that policy alone decides (a blanket grant to the assistant or
    /// its project); with none, the assistant on its source's default of
    /// `blanket`; or an approved `approve` ask naming the item (in its
    /// `action` or `where`) that its own thread raised, answered yes by the
    /// owner in the app within 4 hours, at most [`SPEND_FILLS_MOST`]
    /// uses within [`SPEND_CHECKOUT_MS`] of the first. Of an ask whose parts
    /// go together, none until every required one is answered.
    ///
    /// The use itself is counted as it is made ([`WayIn::login_held`]).
    async fn vault_may_use_login(&self, caller: &VaultCaller, name: &str, ask: Option<&AskId>, policy: Option<&v::VaultPolicy>) -> Result<UsedOn, Rejected> {
        let Some(thread) = &caller.thread else { return Ok(UsedOn::Grant) };
        match policy {
            Some(policy) => {
                if caller.grant(policy).is_some_and(v::GrantRule::is_blanket) {
                    return Ok(UsedOn::Grant);
                }
            }
            None if caller.assistant && self.source_blanket(name).await? => return Ok(UsedOn::Grant),
            None => {}
        }
        let refused = || {
            Rejected::not_allowed(format!(
                "`{name}` is used only on a blanket grant or an approved ask naming it: raise one (`ask_raise`, kind `approve`, naming `{name}` in its `action`) and pass its id as `ask` (`job_start`: as `secret_ask`)"
            ))
        };
        let Some(ask) = ask else { return Err(refused()) };
        if !self.login_approved(&thread.id, name, ask).await? {
            return Err(refused());
        }
        self.approved_uses.login_open(ask, self.clock.now()).map_err(Rejected::not_allowed)?;
        Ok(UsedOn::Ask(ask.clone()))
    }

    /// Whether the owner's yes to `thread`'s own `ask` lets it use the login
    /// `name` now, whatever it was used for already.
    async fn login_approved(&self, thread: &ThreadId, name: &str, ask: &AskId) -> Result<bool, Rejected> {
        let id = ask.clone();
        let row = self.record.read_fast(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let Some(row) = row.filter(|row| row.state != pill_proto::AskState::Withdrawn && row.thread.as_ref() == Some(thread)) else { return Ok(false) };
        // Parts that go together: a yes to one unlocks nothing while another
        // required part may still be refused (as `vault_may_fill` and the
        // record's `answer_used` have it).
        if row.together && !row.all_required_answered() {
            return Ok(false);
        }
        let now = self.clock.now();
        // Each part asked now is weighed on its own: another member's yes to
        // one never stands in the way of the owner's to another.
        for part in row.active_parts() {
            let Some(by) = login_approval(part, name, now).filter(|_| self.approved_uses.vouches_for(part, now)) else { continue };
            let owner = self.record.read_fast(move |store| store.find::<Member>(by.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
            if owner.is_some_and(|row| !row.revoked && row.role == MemberRole::Owner) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The password of the login `name`, for one variable of a job of
    /// `thread` (`job.start`'s `secrets`), and the use of the approved ask it
    /// is given on, when it is on one. Held to what a fill of it is (the
    /// thread's reach, its grant or its own approved `ask`, the owner's
    /// unlock with a Vault password on), and to more: one its owner keeps to
    /// named sites is given to no command, which is on none.
    ///
    /// `unlocks`: what the owner unlocked for this very job, with a Vault
    /// password on. `start`: this is the job's one start, and what is set as
    /// its command is handed over; none where the hub reads again what a job
    /// that runs was given, to hide it. That is no use of its own: it is
    /// refused (and what the job prints is not shown) wherever it would be
    /// one, on an ask, an unlock or a live fetch.
    ///
    /// Why not, else, by its name alone. One the thread may not know of is
    /// said as one not kept is (`routines::secret_env`).
    pub(crate) async fn vault_password_for_job(&self, thread: &ThreadId, name: &str, ask: Option<&AskId>, unlocks: Option<&crate::vault_unlock::JobUnlocks>, start: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>) -> Result<(Zeroizing<String>, Option<JobApproval>), String> {
        let said = |refused: Rejected| crate::secret_intake::said(&refused);
        let not_kept = || format!("no secret `{name}` is kept");
        let caller = self.vault_caller(&Actor::Thread { thread: thread.clone() }).await.map_err(said)?;
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| err.to_string())?;
        let (hidden, policy) = self.job_login_kept(&caller, thread, name, ws.as_ref()).await?;
        let told = |why: String| if hidden { not_kept() } else { why };
        let prov = self.synced_as(name).map_err(|refused| told(said(refused)))?;
        let locked = || told(vault_locked_err(name));
        // Read again for a job that runs: whether it is fetched live is asked
        // where no unlock or ask says already that it was given once.
        let once = start.is_none() && (ask.is_some() || (unlocks.is_none() && !self.keys.vault_lock_on() && self.is_synced_jit(name, ws.as_ref()).map_err(|refused| told(said(refused)))?));
        let (sealed, on) = match unlocks {
            Some(_) if start.is_none() => return Err(locked()),
            // Fetched live: what unlocked it may have ended meanwhile.
            Some(unlocks) if unlocks.is_jit(name) => {
                let prov = prov.as_ref().ok_or_else(not_kept)?;
                let sealed = self.jit_sealed(&caller, prov).await.map_err(|refused| told(said(refused)))?;
                unlocks.stand(&self.record, std::slice::from_ref(&name.to_owned())).await.map_err(told)?;
                (sealed, None)
            }
            Some(unlocks) => (Zeroizing::new(unlocks.value(name).ok_or_else(locked)?.to_owned()), None),
            None if self.keys.vault_lock_on() => return Err(locked()),
            None if once => return Err(told(format!("`{name}` was given once, as the job started"))),
            None => {
                let on = self.vault_may_use_login(&caller, name, ask, policy).await.map_err(|refused| told(said(refused)))?;
                let (sealed, _) = self.item_sealed(&caller, name, prov.as_ref(), None, None).await.map_err(|refused| told(said(refused)))?;
                (sealed, Some(on))
            }
        };
        let password = login_field(&sealed, v::LoginField::Password, self.clock.now()).map_err(told)?;
        if password.is_empty() {
            return Err(told(format!("the login `{name}` keeps no password")));
        }
        if password.contains('\0') {
            return Err(told(format!("the secret `{name}` holds a NUL, which no environment can")));
        }
        // Held last, as a fill's is: counted from here on, and given back if
        // the job is never handed it.
        let held = match (on, start) {
            (Some(UsedOn::Ask(ask)), Some(handed_over)) => {
                let _writing = self.vault_writing().await.map_err(|refused| told(said(refused)))?;
                Some(self.approved_uses.login_held_for_job(ask, name, handed_over, self.clock.now()).map_err(told)?)
            }
            _ => None,
        };
        Ok((password, held))
    }

    /// Whether the login `name` may still be given to a job of `thread` that
    /// waited (for a provider, for its folder), right before it is handed it:
    /// all [`WayIn::vault_password_for_job`] held it to, asked again of now.
    /// The thread reaches it, it is kept, by its manager too, and to no named
    /// sites; and what it was let out on stands. `held`: the owner's yes to an
    /// ask, not taken back nor lapsed, its five minutes not over (the use held
    /// is this job's own, so none is asked for anew). `unlocked`: his unlock,
    /// which [`JobUnlocks::stand`] answers for. Else a grant, there still. The
    /// last two on no hub locked since. Why not, else.
    ///
    /// [`JobUnlocks::stand`]: crate::vault_unlock::JobUnlocks::stand
    pub(crate) async fn job_login_stands(&self, thread: &ThreadId, name: &str, held: Option<&JobApproval>, unlocked: bool) -> Result<(), String> {
        let said = |refused: Rejected| crate::secret_intake::said(&refused);
        let caller = self.vault_caller(&Actor::Thread { thread: thread.clone() }).await.map_err(said)?;
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| err.to_string())?;
        let (hidden, policy) = self.job_login_kept(&caller, thread, name, ws.as_ref()).await?;
        let told = |why: String| if hidden { format!("no secret `{name}` is kept") } else { why };
        if unlocked {
            return Ok(());
        }
        if self.keys.vault_lock_on() {
            return Err(told(vault_locked_err(name)));
        }
        let Some(held) = held else {
            return self.vault_may_use_login(&caller, name, None, policy).await.map(drop).map_err(|refused| told(said(refused)));
        };
        if !self.login_approved(thread, name, &held.ask).await.map_err(said)? {
            return Err(told(format!("the ask it was given `{name}` on no longer allows it: raise a new one")));
        }
        self.approved_uses.login_held_open(&held.of, self.clock.now()).map_err(told)
    }

    /// Whether a job of `thread` may be given the login `name` at all, whatever
    /// lets it out: the thread reaches it, it is kept, by its manager too, and
    /// its owner keeps it to no named sites. Whether it is kept from the
    /// thread's sight, and its policy; else why not, told of one the thread may
    /// not know of as of one not kept (`routines::secret_env`).
    async fn job_login_kept<'a>(&self, caller: &VaultCaller, thread: &ThreadId, name: &str, ws: Option<&'a Workspace>) -> Result<(bool, Option<&'a v::VaultPolicy>), String> {
        let not_kept = || format!("no secret `{name}` is kept");
        let said = |refused: Rejected| crate::secret_intake::said(&refused);
        let (hubs, typed) = self.vault_item_read(name).map_err(said)?;
        if !self.vault_reaches(thread, name).await.map_err(said)? || hubs {
            return Err(not_kept());
        }
        let policy = ws.and_then(|ws| ws.vault_policies.iter().find(|p| p.secret == name));
        let hidden = self.kept_from(caller, name, policy);
        let typed = typed.map_err(|error| said(kind_unread(error, hidden, || Rejected::invalid(not_kept()))))?;
        if typed.is_none_or(|typed| typed.kind != SecretKind::Password) {
            return Err(not_kept());
        }
        let prov = self.synced_as(name).map_err(|refused| if hidden { not_kept() } else { crate::secret_intake::said(&refused) })?;
        if prov.as_ref().is_some_and(gone_upstream) {
            return Err(not_kept());
        }
        if policy.is_some_and(|policy| !policy.allow_domains.is_empty()) {
            return Err(if hidden { not_kept() } else { kept_to_sites(name, "given to no command") });
        }
        Ok((hidden, policy))
    }

    /// Whether `caller` may use a login or a code now: with a Vault
    /// password on, on the owner's own unlock alone (which); off, as
    /// [`WayIn::vault_may_use_login`] says.
    async fn vault_may_use(&self, caller: &VaultCaller, name: &str, action: v::VaultUnlockAction, ask: Option<&AskId>, place: Option<&Place>, policy: Option<&v::VaultPolicy>) -> Result<UsedOn, Rejected> {
        match self.vault_unlocked(caller, name, action, (ask, None), place).await? {
            Some(unlock) => Ok(UsedOn::Unlock(unlock)),
            None => self.vault_may_use_login(caller, name, ask, policy).await,
        }
    }

    /// One use of a login or a code held on what lets it be, right before it
    /// is made: `unlocked` is what its unlock handed over with it, if one
    /// did ([`WayIn::item_sealed`]). One an ask counts is not made while a
    /// move copies the hub, nor once it has moved.
    async fn login_held<'a>(&'a self, on: &UsedOn, unlocked: Option<FillLeaseGuard<'a>>) -> Result<FillHeld<'a>, Rejected> {
        match on {
            UsedOn::Ask(ask) => {
                let _writing = self.vault_writing().await?;
                self.approved_uses.login_reserved(ask, self.clock.now()).map(FillHeld::Approval).map_err(Rejected::not_allowed)
            }
            UsedOn::Grant | UsedOn::Unlock(_) => Ok(unlocked.map_or(FillHeld::Free, FillHeld::Unlock)),
        }
    }

    /// Whether a synced item's source grants the owner's assistant its use
    /// without asking (its default `blanket`).
    async fn source_blanket(&self, name: &str) -> Result<bool, Rejected> {
        let Some(prov) = self.synced_as(name)? else { return Ok(false) };
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        Ok(ws.is_some_and(|ws| ws.vault_sources.iter().any(|source| source.id == prov.source_id && source.default_policy == v::GrantMode::Blanket)))
    }

    /// The code of a synced TOTP key, or of a login's own (VS-1): reach,
    /// a live item, and the same grant a login's fill needs.
    async fn login_totp_code(&self, caller: &VaultCaller, name: &str, typed: &Typed, ask: Option<&AskId>) -> Result<(String, u64), Rejected> {
        let not_kept = || Rejected::invalid(format!("no TOTP key is kept under `{name}` that this thread reaches"));
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let policy = ws.as_ref().and_then(|ws| ws.vault_policies.iter().find(|p| p.secret == name)).cloned();
        let hidden = self.kept_from(caller, name, policy.as_ref());
        let prov = self.synced_as(name).map_err(|refused| if hidden { not_kept() } else { refused })?;
        if prov.as_ref().is_some_and(gone_upstream) {
            return Err(not_kept());
        }
        // Before its grant or its unlock is asked, so a refusal uses up
        // neither; asked again where it is fetched (`item_sealed`). An item
        // the Vault password locks cannot say whether it is fetched live:
        // its source's mode does.
        let source = prov.as_ref().and_then(|prov| ws.as_ref()?.vault_sources.iter().find(|source| source.id == prov.source_id));
        if let Some(source) = source {
            let live = match self.keys.try_secret_raw(name) {
                Ok(kept) => kept.is_some_and(|(text, _)| is_jit(&Zeroizing::new(text))),
                Err(_) => source.mode == v::SyncMode::JitMetadata,
            };
            if live {
                match self.fetches_from_outside_a_vm(caller.thread.as_ref().map(|thread| &thread.id), source).await {
                    Ok(()) => {}
                    Err(_) if hidden => return Err(not_kept()),
                    Err(refused) => return Err(refused),
                }
            }
        }
        let on = match self.vault_may_use(caller, name, v::VaultUnlockAction::Totp, ask, None, policy.as_ref()).await {
            Ok(on) => on,
            Err(_) if hidden => return Err(not_kept()),
            Err(refused) => return Err(refused),
        };
        // Lost to another use since it was let in, it is told no more of a
        // hidden item than one refused then.
        let lost = |refused: Rejected| if hidden && matches!(refused, Rejected::NotAllowed { .. }) { not_kept() } else { refused };
        let (sealed, _) = self.item_sealed(caller, name, prov.as_ref(), on.unlock(), None).await.map_err(lost)?;
        let held = self.login_held(&on, None).await.map_err(lost)?;
        let now = self.clock.now();
        let code = match typed.kind {
            SecretKind::Password => password_totp_code(&sealed, now),
            _ => totp_code(&sealed, now),
        }
        .map_err(Rejected::invalid)?;
        held.settle(Ended::Made);
        Ok(code)
    }

    async fn secret_login_fill(&self, actor: &Actor, fill: v::SecretLoginFill) -> Result<Applied, Rejected> {
        if fill.field == v::LoginField::Unknown {
            return Err(Rejected::invalid("`field` is one of username, password, totp"));
        }
        let offered = self.offers_feature(LOGIN_ANYWHERE);
        let way = FillWay::of(&fill);
        let way = match way {
            way if offered => way.map_err(Rejected::invalid)?,
            // A tab not named is said below, as ever.
            Ok(FillWay::Cua(_)) => return Err(Rejected::invalid(LOGIN_ANYWHERE_OFF)),
            Err(_) if fill.via.is_some_and(|via| via != v::LoginFillVia::Browser) || fill.focused || fill.control.is_some() || fill.pid.is_some() || fill.window_id.is_some() || fill.delivery_mode.is_some() => return Err(Rejected::invalid(LOGIN_ANYWHERE_OFF)),
            _ => FillWay::Browser,
        };
        self.fills_from_outside_a_vm(actor).await?;
        let caller = self.vault_caller(actor).await?;
        let login = fill.login.trim().to_owned();
        let not_kept = || Rejected::invalid(format!("no login is kept under `{login}` that this thread reaches"));
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let policy = ws.as_ref().and_then(|ws| ws.vault_policies.iter().find(|p| p.secret == login)).cloned();
        let mut hidden = false;
        let (hubs, typed) = self.vault_item_read(&login)?;
        if let Some(thread) = &caller.thread {
            if !self.vault_reaches(&thread.id, &login).await? {
                return Err(not_kept());
            }
            hidden = self.kept_from(&caller, &login, policy.as_ref());
        }
        if hubs {
            return Err(not_kept());
        }
        let typed = typed.map_err(|error| kind_unread(error, hidden, not_kept))?.ok_or_else(not_kept)?;
        if typed.kind != SecretKind::Password {
            return Err(not_kept());
        }
        // Gone upstream: used no more (fail closed, VS-1).
        let prov = self.synced_as(&login).map_err(|refused| if hidden { not_kept() } else { refused })?;
        if prov.as_ref().is_some_and(gone_upstream) {
            return Err(not_kept());
        }
        // The only sites its owner lets it be filled on, when he names any;
        // the node holds the live page to them. An app is on none: refused
        // before its yes or its unlock is asked, so neither is used up.
        let allow = policy.as_ref().map(|p| p.allow_domains.clone()).unwrap_or_default();
        if matches!(way, FillWay::Cua(_)) && !allow.is_empty() {
            return Err(if hidden { not_kept() } else { Rejected::not_allowed(kept_to_sites(&login, "typed into no app")) });
        }
        let tab = fill.target.as_deref();
        let place = fill_place(&caller, fill.node.as_ref(), way.place(tab).as_deref());
        let on = match self.vault_may_use(&caller, &login, v::VaultUnlockAction::LoginFill, fill.ask.as_ref(), place.as_ref(), policy.as_ref()).await {
            Ok(on) => on,
            Err(_) if hidden => return Err(not_kept()),
            Err(refused) => return Err(refused),
        };
        if way == FillWay::Browser && tab.is_none_or(|tab| tab.trim().is_empty()) {
            return Err(Rejected::invalid("name the tab it fills (`target`, a `targetId` from `dia_tab_create`)"));
        }
        // Where a login goes nowhere but its own sites, one with none has
        // nowhere to go, whatever the machine could do.
        if !offered && login_origins(typed.meta.as_ref(), &allow).is_empty() {
            return Err(Rejected::invalid(format!("`{login}` names no https site it may be filled on")));
        }
        let node = fill.node.clone().or_else(|| caller.thread.as_ref().and_then(|t| t.node.clone())).ok_or_else(|| Rejected::invalid("name the machine it is typed on (`node`)"))?;
        let nodes = self.places.nodes.get().ok_or_else(|| Rejected::Failed { error: "the hub has no machines yet".into() })?;
        // Only on a machine of the owner's, as a card (VC-4), and failing
        // closed on a node the record does not keep: asked before what it
        // says and before the login is unsealed.
        let row_machine = {
            let id = node.clone();
            self.record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?.is_some_and(|row| row.is_machine())
        };
        if nodes.is_sandbox_link(&node) || nodes.in_sandbox(&node) || !row_machine {
            return Err(Rejected::invalid(NOT_A_MACHINE_LOGIN));
        }
        if !self.owner_machine_says(&node, v::VAULT_LOGIN_FILL_FEATURE).await? {
            return Err(Rejected::invalid(CANNOT_FILL_LOGIN));
        }
        // A machine from before fills it on its own https sites alone, and
        // through no computer use; as every one does where the hub offers no
        // more.
        let anywhere = offered && nodes.says(&node, v::VAULT_LOGIN_ANYWHERE_FEATURE);
        let (origins, cannot) = match &way {
            FillWay::Cua(_) if !anywhere => return Err(Rejected::invalid(CANNOT_TYPE_LOGIN)),
            FillWay::Cua(_) => (Vec::new(), CANNOT_TYPE_LOGIN),
            FillWay::Browser if anywhere => (Vec::new(), CANNOT_FILL_LOGIN),
            FillWay::Browser => (login_origins(typed.meta.as_ref(), &allow), CANNOT_FILL_LOGIN),
        };
        if !anywhere && origins.is_empty() {
            return Err(Rejected::invalid(format!("`{login}` names no https site it may be filled on, and that machine's Pill desktop app fills a login on its own sites alone: update it to fill it anywhere")));
        }
        // Typed on a desktop only where the thread's own computer use would
        // be let act.
        if let (FillWay::Cua(_), Some(thread)) = (&way, &caller.thread) {
            nodes.may_type_on(&thread.id, &node).await.map_err(Rejected::not_allowed)?;
        }
        let frame_host = fill.frame.filter(|frame| !frame.trim().is_empty());
        if frame_host.is_some() && !nodes.says(&node, v::VAULT_FILL_FRAME_HOST_FEATURE) {
            return Err(Rejected::invalid(NO_FRAME_HOST));
        }
        let files = self.files.get().ok_or_else(|| Rejected::Failed { error: "the hub cannot reach machines yet".into() })?;
        // Lost to another fill since it was let in, it is told no more of a
        // hidden login than one refused then.
        let lost = |refused: Rejected| if hidden && matches!(refused, Rejected::NotAllowed { .. }) { not_kept() } else { refused };
        // Held last, once a live item is fetched: counted from there on, and
        // given back only if it ends as one that reached no page
        // ([`fill_ended`]).
        let (sealed, unlocked) = self.item_sealed(&caller, &login, prov.as_ref(), on.unlock(), Some(place.as_ref())).await.map_err(lost)?;
        let mut value = login_field(&sealed, fill.field, self.clock.now()).map_err(Rejected::invalid)?;
        drop(sealed);
        let mut held = self.login_held(&on, unlocked).await.map_err(lost)?;
        let order = pill_proto::wire::VaultLoginFill {
            id: String::new(),
            login: login.clone(),
            field: fill.field,
            value: std::mem::take(&mut *value),
            origins,
            allow_domains: allow,
            thread: caller.thread.as_ref().map(|t| t.id.clone()),
            target: fill.target,
            selector: fill.selector,
            frame_host,
            cua: match way {
                FillWay::Browser => None,
                FillWay::Cua(target) => Some(target),
            },
        };
        let on = match &on {
            UsedOn::Unlock(unlock) => format!(" for ask {} part {:?}", unlock.ask, unlock.part),
            UsedOn::Ask(ask) => format!(" for ask {ask}"),
            UsedOn::Grant => String::new(),
        };
        let by = caller.thread.as_ref().map(|thread| format!(" by thread {}", thread.id)).unwrap_or_default();
        let what = format!("the {} of login `{login}` on {node}{by}{on}", fill.field.as_str());
        held.sent();
        let answer = files.vault_login_fill(&node, order).await.map(|mut filled| (filled.ok, filled.error.take()));
        fill_ended(held, answer, &what, cannot)?;
        eprintln!("pill-hub: filled {what}");
        Ok(self.vault_done(Output::LoginFilled { ok: true, login, field: fill.field }))
    }

    /// Whether `name` is a synced item kept as metadata alone (a
    /// `jit_metadata` source's): its values fetched when used. One the Vault
    /// password locks cannot say so itself: its source's mode does, as `ws`
    /// has it, and of one that does not open. Refused where it could not be
    /// read: a "no" passes the check of where it is fetched from.
    pub(crate) fn is_synced_jit(&self, name: &str, ws: Option<&Workspace>) -> Result<bool, Rejected> {
        let Some(prov) = self.synced_as(name)? else { return Ok(false) };
        match self.keys.try_secret_raw(name) {
            Ok(kept) => Ok(kept.is_some_and(|(text, _)| is_jit(&Zeroizing::new(text)))),
            Err(error) if is_unread_err(&error) => Err(Rejected::Failed { error }),
            Err(_) => Ok(ws.is_some_and(|ws| ws.vault_sources.iter().any(|source| source.id == prov.source_id && source.mode == v::SyncMode::JitMetadata))),
        }
    }

    /// An item's sealed value: kept here, or for a source that keeps
    /// metadata alone (`jit_metadata`) fetched from its manager now (within
    /// [`crate::vault_sync::HUB_ADAPTER_WAIT`]) and dropped after:
    /// never on a machine for a `caller` in an Isolated VM. On
    /// `unlock` (a Vault password on), what it hands over, used once: one
    /// that is fetched is used only once its manager gave it, so a manager
    /// that did not answer leaves the unlock whole. For a fill (`filling`,
    /// the tab it names) the unlock is held, not used
    /// ([`WayIn::vault_taken`]).
    async fn item_sealed(&self, caller: &VaultCaller, name: &str, prov: Option<&crate::keys::synced::Provenance>, unlock: Option<&LeaseId>, filling: Option<Option<&Place>>) -> Result<(Zeroizing<String>, Option<FillLeaseGuard<'_>>), Rejected> {
        let not_kept = || Rejected::invalid(format!("nothing is kept under `{name}` that this thread reaches"));
        let sealed = match unlock {
            Some(unlock) if self.keys.unlocks.is_jit(unlock) => None,
            Some(unlock) => match self.vault_taken(name, unlock, filling)? {
                (Material::Value(value), held) => return Ok((value, held)),
                (Material::Jit, _) => return Err(not_kept()),
            },
            None => Some(Zeroizing::new(self.keys.try_secret_raw(name).ok().flatten().ok_or_else(not_kept)?.0)),
        };
        let prov = match (prov, sealed) {
            (None, Some(sealed)) => return Ok((sealed, None)),
            (Some(_), Some(sealed)) if !is_jit(&sealed) => return Ok((sealed, None)),
            (Some(prov), _) => prov,
            (None, None) => return Err(not_kept()),
        };
        let fetched = self.jit_sealed(caller, prov).await?;
        // Ended, or used by another, while it was fetched: what was fetched
        // goes to nobody.
        let held = match unlock {
            Some(unlock) => self.vault_taken(name, unlock, filling)?.1,
            None => None,
        };
        Ok((fetched, held))
    }

    /// The value of an item its source keeps ([`WayIn::item_sealed`]), as it
    /// would be sealed here, fetched from its manager now.
    async fn jit_sealed(&self, caller: &VaultCaller, prov: &crate::keys::synced::Provenance) -> Result<Zeroizing<String>, Rejected> {
        let source = self.vault_source(&prov.source_id).await?;
        self.fetches_from_outside_a_vm(caller.thread.as_ref().map(|thread| &thread.id), &source).await?;
        // Where the source syncs: on the hub, or on a machine of its pool
        // (VS-1R3 X2), fail closed when none is online.
        let item = match self.jit_fetch_item(&source, prov).await {
            Ok(item) => item,
            Err(refused) => return Err(Rejected::invalid(format!("it could not be fetched from {}: {}", source.provider.label(), refused.status_code()))),
        };
        Ok(crate::vault_sync::normalize(&item).map_err(|_| Rejected::invalid("the fetched item could not be read"))?.sealed)
    }

    async fn secret_intake_link(&self, actor: &Actor, link: v::SecretIntakeLink) -> Result<Applied, Rejected> {
        let caller = self.vault_caller(actor).await?;
        let now = self.clock.now();
        let mode = link.mode.unwrap_or_default();
        let minter = match (&caller.thread, actor) {
            (Some(thread), _) => thread.id.to_string(),
            (None, Actor::Member { member }) => member.to_string(),
            (None, _) => String::new(),
        };
        if self.keys.open_intake_tokens(&minter, now) >= INTAKE_OPEN_MOST {
            return Err(Rejected::invalid(format!("at most {INTAKE_OPEN_MOST} secret links are open at once: let one be used or lapse first")));
        }
        let ttl = link.ttl_secs.unwrap_or(v::INTAKE_TTL_DEFAULT_SECS).clamp(60, v::INTAKE_TTL_MOST_SECS);
        let expires_at = now + (ttl as i64) * 1000;
        let requester = match &caller.thread {
            Some(_) if caller.assistant => "Your assistant".to_owned(),
            Some(thread) => thread.title.chars().take(80).collect(),
            None => "You".to_owned(),
        };
        let ticket = match (&link.ask, &link.part) {
            (Some(ask), Some(part)) if mode == SecretIntakeMode::VaultUnlock => self.ticket_for_unlock(&caller, actor, ask, part, requester).await?,
            _ if mode == SecretIntakeMode::VaultUnlock => return Err(Rejected::invalid("`mode: vault_unlock` names the `ask` and `part` it unlocks for")),
            (None, None) if mode == SecretIntakeMode::VaultPasswordSetup => self.ticket_for_setup(&caller, actor, requester)?,
            _ if mode == SecretIntakeMode::VaultPasswordSetup => return Err(Rejected::invalid("`mode: vault_password_setup` names no ask: give the mode alone")),
            (Some(ask), part) if mode == SecretIntakeMode::CardApprove && part.as_deref().is_none_or(|part| part == crate::cards::APPROVAL_PART) => self.ticket_for_card(&caller, actor, ask, requester).await?,
            _ if mode == SecretIntakeMode::CardApprove => return Err(Rejected::invalid("`mode: card_approve` names the card share's `ask` alone")),
            (Some(ask), Some(part)) => self.ticket_for_part(&caller, actor, ask, part, requester).await?,
            (None, None) => self.ticket_for_new(&caller, actor, &link, requester).await?,
            _ => return Err(Rejected::invalid("`ask` and `part` go together: name both, or neither and a `name`")),
        };
        let spec = serde_json::to_string(&ticket).map_err(|err| Rejected::Failed { error: err.to_string() })?;
        // One that answers as the owner is never told to whoever asks for
        // it: a placeholder is, and the link is made as it goes to him.
        if mode == SecretIntakeMode::CardApprove {
            let id = crate::cards::approve_link::new_id().map_err(|error| Rejected::Failed { error })?;
            let _writing = self.vault_writing().await?;
            self.keys.put_intake_token(&crate::cards::approve_link::row_of(&id), &spec, &minter, now, expires_at).map_err(|error| Rejected::Failed { error })?;
            return Ok(self.vault_done(Output::SecretIntakeLink { url: crate::cards::approve_link::placeholder(&id), name: ticket.name, expires_at }));
        }
        let token = format!("{}{}", v::INTAKE_TOKEN_PREFIX, crate::keys::random_hex(32).map_err(|error| Rejected::Failed { error })?);
        {
            let _writing = self.vault_writing().await?;
            self.keys.put_intake_token(&crate::keys::digest(&token), &spec, &minter, now, expires_at).map_err(|error| Rejected::Failed { error })?;
        }
        let url = self.intake_address(&token).await.map_err(|error| Rejected::Failed { error })?;
        Ok(self.vault_done(Output::SecretIntakeLink { url, name: ticket.name, expires_at }))
    }

    /// The address a form's `token` opens at, as the hub's connection
    /// stands: whoever has it has what the form may do.
    pub(crate) async fn intake_address(&self, token: &str) -> Result<String, String> {
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| err.to_string())?;
        Ok(match ws {
            Some(ws) => {
                let relay = &ws.connection.relay;
                let ready = relay.ready();
                let direct = ws.connection.base(ws.connection.default_via()).unwrap_or_default();
                let secrets_url = secrets_url();
                v::intake_url(
                    ready.then(|| relay.origin()),
                    relay.hub_id.as_deref().filter(|_| ready),
                    relay.hub_key.as_deref().filter(|_| ready),
                    secrets_url.as_deref(),
                    &direct,
                    &self.places.hub_key(),
                    token,
                )
            }
            None => v::intake_url(None, None, None, None, "", &self.places.hub_key(), token),
        })
    }

    async fn ticket_for_part(&self, caller: &VaultCaller, actor: &Actor, ask: &AskId, part: &str, requester: String) -> Result<Ticket, Rejected> {
        let id = ask.clone();
        let row = self.record.read_fast(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let Some(row) = row.filter(|row| matches!(row.state, pill_proto::AskState::Open | pill_proto::AskState::Answered)) else {
            return Err(Rejected::invalid("no open ask by that id"));
        };
        // A thread makes one for its own ask; the owner's assistant, for
        // any open ask it brings to him on a channel.
        let others = caller.thread.as_ref().is_some_and(|thread| row.thread.as_ref() != Some(&thread.id));
        if others && !caller.assistant {
            return Err(Rejected::not_allowed("a thread makes a form link for its own ask alone"));
        }
        let Some(found) = row.part(part).filter(|found| found.answer.is_none() && row.part_is_active(part)) else {
            return Err(Rejected::invalid("no open part by that id"));
        };
        let pill_proto::PartSpec::Secret { name, what, scope, secret_kind, label, fields, .. } = &found.spec else {
            return Err(Rejected::invalid("only a `secret` part takes a form"));
        };
        // The owner's assistant makes one for another thread's ask only
        // outside every sealed compartment, as `secrets.list { ask, part }`
        // reads its reach: a sealed project's asks stay its own.
        if others {
            let reach = crate::way_in::secret_ask_reach(&self.record, &row, *scope).await.map_err(|error| Rejected::Failed { error })?;
            if reach.sealed {
                return Err(Rejected::not_allowed("a sealed compartment's ask is answered in the app: no form link is made for it"));
            }
        }
        Ok(Ticket {
            title: row.title.clone(),
            what: what.clone(),
            requester,
            name: name.clone(),
            kind: secret_kind.unwrap_or_default(),
            label: label.clone(),
            fields: fields.clone(),
            scope: *scope,
            owner: None,
            ask: Some(row.id.clone()),
            part: Some(part.to_owned()),
            part_rev: Some(found.updated_rev),
            minted_by: actor.member().cloned(),
            ..Ticket::default()
        })
    }

    /// A link that takes the Vault password for one ask's part (VP-1): a
    /// `vault_unlock`, a `card_save`, or a spend naming a card. The asking thread's own, or
    /// the owner's assistant's for any ask outside every sealed
    /// compartment, only while the owner lets his channels unlock, and
    /// never of an item its holder may not be told of
    /// ([`WayIn::vault_unlock_for_link`]).
    async fn ticket_for_unlock(&self, caller: &VaultCaller, actor: &Actor, ask: &AskId, part: &str, requester: String) -> Result<Ticket, Rejected> {
        let id = ask.clone();
        let row = self.record.read_fast(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let row = row.ok_or_else(|| Rejected::invalid("no open ask by that id"))?;
        let others = caller.thread.as_ref().is_some_and(|thread| row.thread.as_ref() != Some(&thread.id));
        if others && !caller.assistant {
            return Err(Rejected::not_allowed("a thread makes an unlock link for its own ask alone"));
        }
        if others && crate::way_in::secret_ask_reach(&self.record, &row, None).await.map_err(|error| Rejected::Failed { error })?.sealed {
            return Err(Rejected::not_allowed("a sealed compartment's ask is answered in the app: no unlock link is made for it"));
        }
        // The link shows its item to whoever has it, its asker's own too:
        // what was read of one its holder may not be told of, a refusal's
        // words among it, goes unsaid.
        let found = row.part(part);
        let target = self.vault_unlock_target(ask, part, found.map(pill_proto::ask::Part::changed_rev), false).await;
        let typed = match found.and_then(crate::vault_unlock::unlocks_item) {
            Some((secret, _)) => {
                let typed = self.keys.try_secret_typed(secret);
                self.vault_unlock_for_link(&row, part, secret, typed, caller.thread.is_none() || caller.assistant).await?
            }
            None => Typed::default(),
        };
        let target = target?;
        self.channels_may_unlock().await?;
        Ok(Ticket {
            title: row.title.clone(),
            what: target.reason.clone(),
            requester,
            name: target.secret.clone(),
            kind: typed.kind,
            label: typed.label.clone(),
            ask: Some(row.id.clone()),
            part: Some(part.to_owned()),
            part_rev: Some(target.part_rev),
            minted_by: actor.member().cloned(),
            mode: SecretIntakeMode::VaultUnlock,
            action: Some(target.action),
            target: target.target,
            amount: target.amount,
            currency: target.currency,
            card_save: target.card_save,
            card_label: card_label(&typed),
            ..Ticket::default()
        })
    }

    /// An unlock link's ticket brought up to its item as it is now: its
    /// kind, label and card, and the use a yes would be of, all of one read.
    /// Left as it was made once its part is answered, withdrawn or
    /// rewritten. Refused, whatever is asked of the link: made by `minter`
    /// for another thread's ask, once a sealed compartment holds that ask
    /// ([`WayIn::ticket_for_unlock`] makes none for one either); and while
    /// its item is not `minter`'s to be told of
    /// ([`WayIn::vault_unlock_for_link`]). A refusal is read on the form, by
    /// whoever has the link: it never names the item.
    pub(crate) async fn unlock_ticket_shown(&self, ticket: &mut Ticket, minter: &str) -> Result<(), Rejected> {
        let gone = || Rejected::invalid("no open ask by that id");
        let (Some(ask), Some(part)) = (&ticket.ask, &ticket.part) else { return Err(gone()) };
        let id = ask.clone();
        let read = self.record.read_fast(move |store| Ok((store.find::<pill_proto::Ask>(id.as_str())?, store.find::<Workspace>(WORKSPACE_KEY)?)));
        let (row, ws) = read.await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let row = row.ok_or_else(gone)?;
        // Read before any wall is looked at: what is shown is never of an
        // item saved behind one put up meanwhile.
        let typed = self.keys.try_secret_typed(&ticket.name);
        // The member's own link, or the asking thread's: any other thread's
        // is outside the ask's walls.
        let members = pill_proto::MemberId::parse(minter).is_ok();
        let own = members || row.thread.as_ref().is_some_and(|thread| thread.as_str() == minter);
        if !own && crate::cards::approve_link::walled(self, &row).await.map_err(|error| Rejected::Failed { error })? {
            return Err(Rejected::not_allowed("a sealed compartment's ask is answered in the app: no unlock link is taken for it"));
        }
        // His assistant by the workspace's own word, as `vault_caller` reads
        // it: any other thread outside projects is not.
        let assistants = ws.as_ref().and_then(|ws| ws.assistant_thread.as_ref()).is_some_and(|thread| thread.as_str() == minter);
        // Not read is not "not kept": asked for again, the link as good as it was.
        let typed = self.vault_unlock_for_link(&row, part, &ticket.name, typed, members || assistants).await.map_err(|rejected| match rejected {
            unread @ Rejected::Failed { .. } => unread,
            _ => Rejected::invalid("nothing is kept for this request"),
        })?;
        let waits = matches!(row.state, pill_proto::AskState::Open | pill_proto::AskState::Answered) && row.part_is_active(part);
        let found = row.part(part).filter(|found| waits && found.answer.is_none() && ticket.part_rev == Some(found.changed_rev()));
        let Some((_, action)) = found.and_then(crate::vault_unlock::unlocks_item) else { return Ok(()) };
        match self.vault_unlock_use(&ticket.name, &typed, action, ws.as_ref()) {
            Ok(action) => ticket.action = Some(action),
            Err(unread @ Rejected::Failed { .. }) => return Err(unread),
            // Of no use its kind has now: a yes is refused, and says so.
            Err(_) => {}
        }
        ticket.kind = typed.kind;
        ticket.card_label = card_label(&typed);
        ticket.label = typed.label;
        Ok(())
    }

    /// A link that answers a card's share (PC-2 N3d): its approval ask, as
    /// the member it is to. The asking thread's own, or the owner's
    /// assistant's for another thread's; never for a sealed compartment's,
    /// nor on a hub with cards off. The ticket names the ask alone: what the
    /// form shows is read as it asks.
    async fn ticket_for_card(&self, caller: &VaultCaller, actor: &Actor, ask: &AskId, requester: String) -> Result<Ticket, Rejected> {
        if !self.cards_enabled() {
            return Err(Rejected::not_allowed(CARDS_OFF));
        }
        let cards = self.cards().map_err(|error| Rejected::Failed { error })?;
        let found = crate::cards::app::waiting(self, &cards, ask).await.map_err(|error| Rejected::Failed { error })?;
        let Some(crate::cards::app::Waiting { row, .. }) = found else {
            return Err(Rejected::invalid("no card share waits for an answer on an ask by that id"));
        };
        match &caller.thread {
            Some(thread) => {
                if row.thread.as_ref() != Some(&thread.id) && !caller.assistant {
                    return Err(Rejected::not_allowed("a thread makes an approval link for its own ask alone"));
                }
                if crate::cards::approve_link::walled(self, &row).await.map_err(|error| Rejected::Failed { error })? {
                    return Err(Rejected::not_allowed("a sealed compartment's ask is answered in the app: no approval link is made for it"));
                }
            }
            None if row.to.is_some() && row.to.as_ref() != actor.member() => return Err(Rejected::not_allowed("this ask is for another member")),
            None => {}
        }
        Ok(Ticket { title: "Approve a public link".into(), requester, name: "card-share".into(), ask: Some(row.id), minted_by: actor.member().cloned(), mode: SecretIntakeMode::CardApprove, ..Ticket::default() })
    }

    /// Refused while the owner keeps unlocking to the app's Inbox.
    pub(crate) async fn channels_may_unlock(&self) -> Result<(), Rejected> {
        if self.vault_lock_settings().await?.channels_may_unlock {
            return Ok(());
        }
        Err(Rejected::not_allowed(crate::secret_intake::IN_THE_APP_ALONE))
    }

    /// A link that sets the Vault password for the first time (VP-1): the
    /// owner's, or his assistant's for him to open on a channel.
    fn ticket_for_setup(&self, caller: &VaultCaller, actor: &Actor, requester: String) -> Result<Ticket, Rejected> {
        if caller.thread.is_some() && !caller.assistant {
            return Err(Rejected::not_allowed("a Vault password is set up by the owner, or on a link his own assistant sends him"));
        }
        self.vault_password_offered()?;
        Ok(Ticket {
            title: "Set a Vault password".into(),
            requester,
            name: "vault-password".into(),
            minted_by: actor.member().cloned(),
            mode: SecretIntakeMode::VaultPasswordSetup,
            ..Ticket::default()
        })
    }

    async fn ticket_for_new(&self, caller: &VaultCaller, actor: &Actor, link: &v::SecretIntakeLink, requester: String) -> Result<Ticket, Rejected> {
        let name = name_checked(&self.keys, link.name.as_deref().unwrap_or_default())?;
        if self.keys.secret_names().iter().any(|(kept, _)| *kept == name) {
            return Err(Rejected::invalid(format!("a secret is kept under `{name}` already: ask for it under a new name")));
        }
        let kind = link.secret_kind.unwrap_or_default();
        if let Some(label) = &link.label {
            if !v::label_ok(label) {
                return Err(Rejected::invalid("a label is at most 80 characters on one line"));
            }
        }
        if !link.fields.is_empty() && kind != SecretKind::Custom {
            return Err(Rejected::invalid("`fields` only with `secret_kind: custom`"));
        }
        if kind == SecretKind::Custom && link.fields.is_empty() {
            return Err(Rejected::invalid("a `custom` secret's form names its `fields`"));
        }
        v::check_fields(&link.fields).map_err(Rejected::invalid)?;
        if link.what.chars().count() > pill_proto::ask::SECRET_WHAT_MOST {
            return Err(Rejected::invalid(format!("a `what` of at most {} characters", pill_proto::ask::SECRET_WHAT_MOST)));
        }
        // Whose a new one is: the asking thread's project unless it asks for
        // the workspace's from outside every sealed compartment.
        let owner = match &caller.thread {
            None => match link.scope {
                Some(SecretAskScope::Project) => return Err(Rejected::invalid("the member keeps a new one for the workspace: give no `scope`")),
                _ => SecretOwner::Workspace,
            },
            Some(thread) => {
                let row = thread.clone();
                let sealed = self.record.read(move |store| crate::reach::reaching(store, &row).map(|r| r.sealed())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
                match (&thread.project, link.scope) {
                    (Some(_), Some(SecretAskScope::Workspace)) if sealed => return Err(Rejected::not_allowed("a sealed compartment's thread keeps a new secret for its own project")),
                    (Some(_), Some(SecretAskScope::Workspace)) | (None, _) => SecretOwner::Workspace,
                    (Some(project), _) => SecretOwner::Project(project.clone()),
                }
            }
        };
        Ok(Ticket {
            title: link.label.clone().unwrap_or_else(|| format!("A secret for {name}")),
            what: link.what.clone(),
            requester,
            name,
            kind,
            label: link.label.clone(),
            fields: link.fields.clone(),
            scope: link.scope,
            owner: Some(owner.said()),
            ask: None,
            part: None,
            part_rev: None,
            minted_by: actor.member().cloned(),
            ..Ticket::default()
        })
    }
}

/// Why a login its owner keeps to named sites is refused where there is no
/// site to hold it to.
pub(crate) fn kept_to_sites(login: &str, refused: &str) -> String {
    format!("`{login}` is kept by its owner to the sites its policy names (`allow_domains`): it is {refused}, only filled into a browser page there")
}

/// The one tab on one machine a fill names (or what computer use types it
/// into, [`FillWay::place`]): its own `node`, or its thread's. None where it
/// names no tab, or no machine is known: such a fill is refused further on.
fn fill_place(caller: &VaultCaller, node: Option<&pill_proto::NodeId>, target: Option<&str>) -> Option<Place> {
    let node = node.or_else(|| caller.thread.as_ref().and_then(|thread| thread.node.as_ref()))?;
    let target = target.map(str::trim).filter(|target| !target.is_empty())?;
    // A tab is known by its id whatever its case, as the node finds it.
    Some(Place { node: node.to_string(), target: target.to_ascii_lowercase() })
}

/// What an intake token is kept with in `keys.db`: the form's spec and
/// where its answer goes. Never a value.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Ticket {
    pub title: String,
    pub what: String,
    pub requester: String,
    pub name: String,
    pub kind: SecretKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<SecretFieldSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<SecretAskScope>,
    /// A new one's owner (`workspace`, `project:<id>`); none for an ask's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// The part's revision at mint: one rewritten since is refused, so a
    /// value is never kept under a name or kind the form did not show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_rev: Option<pill_proto::Revision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minted_by: Option<pill_proto::MemberId>,
    /// What the form is for; one kept before modes were is an intake.
    #[serde(default, skip_serializing_if = "SecretIntakeMode::is_intake")]
    pub mode: SecretIntakeMode,
    /// An unlock's: the use, where, and a spend's amount and card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<v::VaultUnlockAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// A card saved on file: with whom, why and on what terms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_save: Option<v::CardSaveSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_label: Option<String>,
}

/// A card as a form shows it (`Visa 4242`), from its safe metadata.
fn card_label(typed: &Typed) -> Option<String> {
    let meta: v::CardMeta = serde_json::from_value(typed.meta.clone().filter(|_| typed.kind == SecretKind::Card)?).ok()?;
    let mut brand = meta.brand;
    if let Some(first) = brand.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    Some(format!("{brand} {}", meta.last4).trim().to_owned())
}

impl Ticket {
    pub(crate) fn owner(&self) -> SecretOwner {
        owner_of(self.owner.as_deref()).unwrap_or(SecretOwner::Workspace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cloud sandbox's link that says it fills a card, served as the hub
    /// serves one, on a card granted to the thread's project: the fill
    /// naming it is refused as a sandbox's before anything is unsealed, the
    /// hub never takes its word that it fills, and nothing of the card goes
    /// down its line (VC-4, Review #41679 P2).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_card_is_never_filled_through_a_cloud_sandboxs_link() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::{protocol::Role, Message};
        const PAN: &str = "4242424242424242";
        let dir = std::env::temp_dir().join(format!("pill-hub-vault-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        config.master_key = Some(crate::keys::Kek::from_hex(&"01".repeat(32)).unwrap());
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let member = Actor::Member { member: owner };
        let send = |actor: Actor, name: &'static str, args: Value| {
            let way = hub.way.clone();
            async move { way.send(actor, None, name, args, vec![]).await }
        };
        let created = |applied: Applied| match applied.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = created(send(member.clone(), "project.create", json!({ "name": "Trips" })).await.unwrap());
        let thread = created(send(member.clone(), "thread.create", json!({ "project": project, "title": "Book a flight" })).await.unwrap());
        let card = json!({ "cardholder": "A Member", "number": PAN, "exp_month": 12, "exp_year": 2030, "cvv": "987" }).to_string();
        send(member.clone(), "secret.save", json!({ "name": "TRAVEL_CARD", "kind": "card", "value": card })).await.unwrap();
        send(member.clone(), "secret.set_policy", json!({ "secret": "TRAVEL_CARD", "projects": { project.as_str(): { "mode": "blanket" } } })).await.unwrap();

        // The link, saying it fills.
        let link: pill_proto::NodeId = pill_proto::IdGen::new().id(1);
        let (hub_end, sandbox_end) = tokio::io::duplex(1 << 20);
        let (hub_end, progress) = crate::nodes::Tracked::new(hub_end);
        let socket: crate::nodes::Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn crate::nodes::Line>, Role::Client, None).await;
        let mut sandbox = tokio_tungstenite::WebSocketStream::from_raw_socket(sandbox_end, Role::Server, None).await;
        let (welcomed_tx, welcomed_rx) = tokio::sync::oneshot::channel();
        let serving = {
            let (nodes, link, thread) = (hub.nodes.clone(), link.clone(), ThreadId::parse(&thread).unwrap());
            tokio::spawn(async move { nodes.serve_sandbox(link, thread, socket, progress, None, welcomed_tx, false, false, crate::config::VERSION).await })
        };
        let hello = json!({
            "frame": "hello", "wire": pill_proto::wire::WIRE_VERSION, "min_version": pill_proto::wire::WIRE_MIN_VERSION, "max_version": pill_proto::wire::WIRE_VERSION,
            "node": link, "key": "a-sandbox-link", "engine": "stand-in", "version": crate::config::VERSION,
            "features": ["durable_steer", v::VAULT_CARD_FILL_FEATURE, v::VAULT_SYNC_FEATURE, v::VAULT_LOGIN_FILL_FEATURE, v::VAULT_FILL_FRAME_HOST_FEATURE, v::VAULT_SYNC_JIT_FEATURE],
        });
        sandbox.send(Message::Text(hello.to_string())).await.unwrap();
        assert_eq!(tokio::time::timeout(std::time::Duration::from_secs(10), welcomed_rx).await.expect("welcomed in time").unwrap(), Ok(crate::config::VERSION.to_owned()));
        assert!(hub.nodes.is_sandbox_link(&link), "a sandbox's link, connected");
        assert!(hub.nodes.says(&link, "durable_steer"), "its other features are taken");
        assert!(!hub.nodes.says(&link, v::VAULT_CARD_FILL_FEATURE), "its word that it fills is not");
        // Nor that it syncs, fills a login or a frame it is told of, or
        // fetches live (VS-1, VS-1R3).
        for feature in [v::VAULT_SYNC_FEATURE, v::VAULT_LOGIN_FILL_FEATURE, v::VAULT_FILL_FRAME_HOST_FEATURE, v::VAULT_SYNC_JIT_FEATURE] {
            assert!(!hub.nodes.says(&link, feature), "{feature}: not taken from a sandbox");
        }

        // The fill naming it: refused as a sandbox's.
        let fill = json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": link, "target": "T1", "selector": "#cc" });
        let refused = send(Actor::Thread { thread: ThreadId::parse(&thread).unwrap() }, "secret.card_fill", fill).await.expect_err("never into a sandbox");
        let said = refused.to_string();
        assert!(said.contains(NOT_A_MACHINE) && !said.contains(PAN), "{said}");
        // Nor into one the record does not keep: refused before its word is.
        let unknown: pill_proto::NodeId = pill_proto::IdGen::new().id(2);
        let fill = json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": unknown, "target": "T1", "selector": "#cc" });
        let refused = send(Actor::Thread { thread: ThreadId::parse(&thread).unwrap() }, "secret.card_fill", fill).await.expect_err("never into an unknown node");
        assert!(refused.to_string().contains(NOT_A_MACHINE), "{refused}");
        // Nothing of the card goes down its line.
        let heard = tokio::time::timeout(std::time::Duration::from_millis(500), async {
            while let Some(Ok(message)) = sandbox.next().await {
                if let Message::Text(text) = message {
                    assert!(!text.contains("\"vault_card_fill\"") && !text.contains(PAN), "sent to the sandbox: {text}");
                }
            }
        })
        .await;
        assert!(heard.is_err(), "the line stays up, with nothing of the card on it");
        drop(sandbox);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), serving).await;
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rfc_6238_codes() {
        // RFC 6238 appendix B: the ASCII seeds, 8 digits, T0 = 0, 30 s.
        let sha1 = b"12345678901234567890";
        let sha256 = b"12345678901234567890123456789012";
        let sha512 = b"1234567890123456789012345678901234567890123456789012345678901234";
        for (time, one, two, five) in [
            (59u64, "94287082", "46119246", "90693936"),
            (1111111109, "07081804", "68084774", "25091201"),
            (1234567890, "89005924", "91819424", "93441116"),
            (20000000000, "65353130", "77737706", "47863826"),
        ] {
            assert_eq!(totp_at(sha1, time, 30, 8, Algo::Sha1), one, "{time}");
            assert_eq!(totp_at(sha256, time, 30, 8, Algo::Sha256), two, "{time}");
            assert_eq!(totp_at(sha512, time, 30, 8, Algo::Sha512), five, "{time}");
        }
        assert_eq!(totp_at(sha1, 59, 30, 6, Algo::Sha1), "287082");
    }

    #[test]
    fn base32_reads_any_case_and_padding() {
        // "12345678901234567890" in base32.
        let key = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(&**base32(key).unwrap(), b"12345678901234567890");
        assert_eq!(&**base32(&key.to_lowercase()).unwrap(), b"12345678901234567890");
        assert!(base32("not base32!").is_none());
    }

    #[test]
    fn a_card_is_checked_and_told_by_its_metadata_alone() {
        let parsed = parse(
            SecretKind::Card,
            r#"{"cardholder":"A Member","number":"4242 4242 4242 4242","exp_month":"12","exp_year":28,"cvv":"123"}"#,
            Some("Travel card"),
            &[],
        )
        .unwrap();
        let meta = parsed.typed.meta.clone().unwrap();
        assert_eq!(meta, json!({ "brand": "visa", "last4": "4242", "exp_month": 12, "exp_year": 2028, "cardholder": "A Member" }));
        assert!(meta.get("number").is_none() && meta.get("cvv").is_none() && !meta.to_string().contains("4242424242424242"), "no number or code in it");
        assert_eq!(parsed.typed.label.as_deref(), Some("Travel card"));
        assert_eq!(&*card_field(&parsed.value, CardField::CardNumber).unwrap(), "4242424242424242");
        assert_eq!(&*card_field(&parsed.value, CardField::CardExpiry).unwrap(), "12/28");
        assert_eq!(&*card_field(&parsed.value, CardField::CardExpYear).unwrap(), "2028");
        assert_eq!(&*card_field(&parsed.value, CardField::CardCvv).unwrap(), "123");
        for (bad, why) in [
            (r#"{"number":"4242424242424241","exp_month":12,"exp_year":2028,"cvv":"123"}"#, "Luhn"),
            (r#"{"number":"4242424242424242","exp_month":13,"exp_year":2028,"cvv":"123"}"#, "expiry"),
            (r#"{"number":"4242424242424242","exp_month":12,"exp_year":2028,"cvv":"12"}"#, "3 or 4"),
            ("4242424242424242", "JSON object"),
        ] {
            let err = parse(SecretKind::Card, bad, None, &[]).err().expect(why);
            assert!(err.contains(why), "{err}");
            assert!(!err.contains("4242"), "a refusal never says the value: {err}");
        }
    }

    #[test]
    fn totp_keys_from_a_uri_a_bare_key_or_json() {
        let uri = "otpauth://totp/Example%20Co:member%40example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Example%20Co&digits=6&period=30";
        let parsed = parse(SecretKind::Totp, uri, None, &[]).unwrap();
        assert_eq!(parsed.typed.meta.unwrap(), json!({ "issuer": "Example Co", "account": "member@example.com", "digits": 6, "period": 30 }));
        let (code, left) = totp_code(&parsed.value, 59_000).unwrap();
        assert_eq!((code.as_str(), left), ("287082", 1));
        assert!(parse(SecretKind::Totp, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", None, &[]).is_ok());
        assert!(parse(SecretKind::Totp, "otpauth://hotp/x?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", None, &[]).is_err());
        assert!(parse(SecretKind::Totp, "GEZDG", None, &[]).is_err(), "too short");
    }

    /// A locked TOTP key's answer, with the names noted beside it, is held to
    /// what one secret holds as an opened one's is, and refused alike.
    #[test]
    fn a_totp_key_named_as_noted_is_held_to_a_secrets_size() {
        let sealed = |seed: usize| totp(&json!({ "secret": "A".repeat(seed) }).to_string()).unwrap().0;
        let most = sealed(SECRET_VALUE_MOST - (sealed(16).len() - 16));
        assert_eq!(most.len(), SECRET_VALUE_MOST, "the premise: one that just fits");
        let noted = |issuer: &str, account: &str| json!({ "issuer": issuer, "account": account });
        let (kept, _) = totp_named_as_noted(&most, Some(&noted("", ""))).unwrap().expect("noted as blank");
        assert_eq!(*kept, *most, "as large as one may be");
        let locked = totp_named_as_noted(&most, Some(&noted("Bank", "me"))).expect_err("past it");
        assert!(locked.contains("at most 64 KiB") && locked.contains("kept already"), "{locked}");
        let opened = totp(&json!({ "secret": "A".repeat(16), "issuer": "Bank", "account": "me" }).to_string()).unwrap().0;
        assert_eq!(answered_over(SecretKind::Totp, &most, &opened).expect_err("past it, opened"), locked);
    }

    /// A login written over from Settings is held, with the notes kept of it,
    /// to what one secret holds, as an ask's answer over it is.
    #[test]
    fn a_login_with_its_kept_notes_is_held_to_a_secrets_size() {
        let sealed = |long: usize, notes: &str| password(&json!({ "password": "p".repeat(long), "notes": notes }).to_string()).unwrap().0;
        let filling = |notes: &str| SECRET_VALUE_MOST - (sealed(16, notes).len() - 16);
        let (bare, kept) = (sealed(16, ""), sealed(16, "PIN hint"));
        let over = crate::vault_sync::login_with_unshown_kept;
        let most = sealed(filling(""), "");
        assert_eq!(most.len(), SECRET_VALUE_MOST, "the premise: one that just fits");
        assert!(over(&most, &bare).unwrap().is_none(), "nothing is kept of it");
        let (both, _) = over(&sealed(filling("PIN hint"), ""), &kept).unwrap().expect("its notes are kept");
        assert_eq!(both.len(), SECRET_VALUE_MOST, "as large as one may be");
        let refused = over(&most, &kept).expect_err("past it");
        assert!(refused.contains("at most 64 KiB") && refused.contains("kept already"), "{refused}");
        assert_eq!(answered_over(SecretKind::Password, &most, &kept).expect_err("past it, by an ask"), refused);
    }

    /// A kept login that does not read is refused by the two ways it is
    /// written over, alike: never taken for one with nothing to carry over.
    #[test]
    fn a_kept_login_that_does_not_read_is_refused_by_settings_and_an_ask_alike() {
        let given = parse(SecretKind::Password, r#"{"username":"me","password":"new-0123"}"#, None, &[]).unwrap().value;
        for kept in ["", "not json", r#"{"v":2,"kind":"password","notes":"cut sho"#, r#"{"password":7}"#, "{}", r#"{"v":2,"kind":"jit"}"#] {
            assert_eq!(crate::vault_sync::login_with_unshown_kept(&given, kept).expect_err(kept), KEPT_UNREAD);
            assert_eq!(answered_over(SecretKind::Password, &given, kept).expect_err(kept), KEPT_UNREAD);
        }
        assert!(crate::vault_sync::login_with_unshown_kept(&given, r#"{"username":"me","password":"old-0123"}"#).unwrap().is_none(), "one with nothing unshown");
    }

    /// A kept card that does not read is refused, by Settings and an ask
    /// alike: both write over one through [`answered_over`].
    #[test]
    fn a_kept_card_that_does_not_read_is_refused() {
        let card = |billing: &str| json!({ "cardholder": "A Member", "number": "4242424242424242", "exp_month": 12, "exp_year": 2030, "cvv": "123", "billing_name": billing }).to_string();
        let given = parse(SecretKind::Card, &card(""), None, &[]).unwrap().value;
        for kept in ["", "not json", r#"{"v":1,"kind":"card","notes":"cut sho"#, r#"{"number":7}"#, "{}"] {
            assert_eq!(answered_over(SecretKind::Card, &given, kept).expect_err(kept), KEPT_UNREAD);
        }
        let (kept, _) = answered_over(SecretKind::Card, &given, &card("Northwind")).unwrap().expect("one that reads");
        assert!(kept.contains("Northwind"), "its billing details stay");
    }

    #[test]
    fn passwords_custom_fields_and_plain_values() {
        let parsed = parse(SecretKind::Password, r#"{"username":"me","password":"hunter2","url":"https://example.com"}"#, None, &[]).unwrap();
        assert_eq!(parsed.typed.meta.unwrap(), json!({ "username": "me", "url": "https://example.com/", "urls": ["https://example.com/"], "domains": ["example.com"] }));
        assert!(parse(SecretKind::Password, r#"{"username":"me"}"#, None, &[]).is_err());
        let spec = [SecretFieldSpec { key: "pin".into(), label: "PIN".into(), input: v::SecretFieldInput::Secret, required: true }];
        let parsed = parse(SecretKind::Custom, r#"{"fields":{"pin":"0000"}}"#, None, &spec).unwrap();
        assert_eq!(parsed.typed.meta.unwrap(), json!({ "field_keys": ["pin"] }));
        assert!(parse(SecretKind::Custom, r#"{"fields":{"other":"x"}}"#, None, &spec).is_err());
        assert!(parse(SecretKind::Custom, r#"{"fields":{"pin":" "}}"#, None, &spec).is_err());
        let plain = parse(SecretKind::ApiKey, "  sk-abc  \n", None, &[]).unwrap();
        assert_eq!(&*plain.value, "sk-abc");
        assert!(plain.typed.meta.is_none());
        assert!(parse(SecretKind::Generic, "x", Some("two\nlines"), &[]).is_err());
    }

    #[test]
    fn a_spend_is_approved_only_by_a_live_unlapsed_yes() {
        let owner = "mem_01JD0000000000000000000003";
        let part = |answer: Value| -> pill_proto::Part {
            serde_json::from_value(json!({
                "id": "pay",
                "spec": { "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": 25000, "currency": "EUR", "how_often": "once", "card": "CARD" },
                "answer": answer,
            }))
            .unwrap()
        };
        let yes = |extra: Value| {
            let mut answer = json!({ "value": { "kind": "yes" }, "by": owner, "at": 1_000, "through": "the app" });
            answer.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            answer
        };
        let approved = spend_approval(&part(yes(json!({}))), "CARD", 2_000, false).expect("approved");
        assert_eq!((approved.amount, approved.currency.as_str(), approved.by.as_str()), (Some(25000), "EUR", owner));
        assert!(spend_approval(&part(yes(json!({}))), "OTHER", 2_000, false).is_none(), "another card");
        assert!(spend_approval(&part(yes(json!({ "lapsed": "the item moved on" }))), "CARD", 2_000, false).is_none(), "lapsed");
        assert!(spend_approval(&part(yes(json!({}))), "CARD", 1_000 + SPEND_FILL_WINDOW_MS, false).is_none(), "past its lapse");
        // Four hours from the yes, to the millisecond.
        assert_eq!((SPEND_FILL_WINDOW_MS, pill_proto::vault::VAULT_UNLOCK_TTL_MS), (14_400_000, 14_400_000));
        for held in [30 * 60_000, 31 * 60_000, SPEND_FILL_WINDOW_MS - 1] {
            assert!(spend_approval(&part(yes(json!({}))), "CARD", 1_000 + held, false).is_some(), "{held} ms on");
        }
        // Its own lapse is kept to, sooner or later than that.
        for lapse in [60_000, 10 * SPEND_FILL_WINDOW_MS] {
            let mut own = part(yes(json!({})));
            let pill_proto::PartSpec::Spend { expires_at, .. } = &mut own.spec else { panic!("a spend") };
            *expires_at = Some(lapse);
            assert_eq!(spend_approval(&own, "CARD", lapse - 1, false).expect("held").expires_at, Some(lapse));
            assert!(spend_approval(&own, "CARD", lapse, false).is_none());
        }
        // The Vault password's yes is its unlock's, never counted here: with
        // the password turned off since, it pays for nothing more.
        assert!(spend_approval(&part(yes(json!({ "through": v::VAULT_UNLOCK_THROUGH }))), "CARD", 2_000, true).is_none(), "its unlock's");
        assert!(spend_approval(&part(yes(json!({ "through": "assistant" }))), "CARD", 2_000, false).is_none(), "the assistant's yes, channels not allowed");
        assert!(spend_approval(&part(yes(json!({ "through": "assistant" }))), "CARD", 2_000, true).is_some(), "the assistant's yes, channels allowed");
        assert!(spend_approval(&part(json!({ "value": { "kind": "no" }, "by": owner, "at": 1_000, "through": "the app" })), "CARD", 2_000, false).is_none(), "a no");
    }

    #[test]
    fn a_logins_yes_holds_four_hours() {
        const AT: i64 = 1_000;
        let part = |through: &str| -> pill_proto::Part {
            serde_json::from_value(json!({
                "id": "go",
                "spec": { "kind": "approve", "action": "Fill `SITE_LOGIN`.", "does": "Signs in once.", "where": "example.com", "undo": "Sign out." },
                "answer": { "value": { "kind": "yes" }, "by": "mem_01JD0000000000000000000003", "at": AT, "through": through },
            }))
            .unwrap()
        };
        for held in [0, 30 * 60_000, 31 * 60_000, SPEND_FILL_WINDOW_MS - 1] {
            assert!(login_approval(&part("the app"), "SITE_LOGIN", AT + held).is_some(), "{held} ms on");
        }
        assert!(login_approval(&part("the app"), "SITE_LOGIN", AT + SPEND_FILL_WINDOW_MS).is_none(), "past its lapse");
        assert!(login_approval(&part("the app"), "OTHER_LOGIN", AT).is_none(), "another login");
        assert!(login_approval(&part(ASSISTANT_THROUGH), "SITE_LOGIN", AT).is_none(), "never through a channel");
    }

    /// A hub's folder, its `keys.db` opened as often as a hub starts on it.
    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("pill-hub-approved-uses-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        /// What a hub started now counts approvals with.
        fn uses(&self, now: i64) -> ApprovedUses {
            let kek = crate::keys::Kek::from_hex(&"07".repeat(32)).unwrap();
            let keys = Keys::open_with_key(&self.0.join("keys.db"), &self.0.join("local.key"), kek).unwrap();
            ApprovedUses::open(std::sync::Arc::new(keys), now).unwrap()
        }

        fn raw(&self) -> rusqlite::Connection {
            rusqlite::Connection::open(self.0.join("keys.db")).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const NOW: i64 = 1_900_000_000_000;

    fn ask(n: u8) -> AskId {
        AskId::parse(&format!("ask_01JD00000000000000000000{n:02}")).unwrap()
    }

    /// The tab `target` of one machine.
    fn tab(target: &str) -> Place {
        Place { node: "nod_a".into(), target: target.into() }
    }

    /// A spend's fill in `T1` and a login's use, each made and come through.
    type Used<'a> = &'a dyn Fn(&ApprovedUses, &AskId, i64) -> Result<(), String>;
    const SPENT: Used = &|uses, ask, now| spent(uses, ask, "T1", now);
    const USED: Used = &|uses, ask, now| {
        assert!(uses.login_reserved(ask, now)?.settle(Ended::Made));
        Ok(())
    };

    /// A spend's fill in `target`, made and come through.
    fn spent(uses: &ApprovedUses, ask: &AskId, target: &str, now: i64) -> Result<(), String> {
        assert!(uses.spend_reserved(ask, "pay", &tab(target), None, now)?.settle(Ended::Made));
        Ok(())
    }

    /// What is kept of one approval of a kind: its count, its refusals, and
    /// its tab.
    type Row = (u32, u32, Option<String>);

    impl Folder {
        fn rows(&self, kind: &str) -> Vec<Row> {
            let raw = self.raw();
            let mut rows = raw.prepare("SELECT count, refusals, target FROM vault_approved_use WHERE kind = ?1 ORDER BY ask, part").unwrap();
            rows.query_map([kind], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap().collect::<Result<_, _>>().unwrap()
        }

        /// That nothing at all is kept.
        #[track_caller]
        fn untouched(&self) {
            assert_eq!((self.rows(SPEND_USE), self.rows(LOGIN_USE)), (vec![], vec![]), "as if never asked");
        }
    }

    /// While a move copies the hub no use is held, and one that ends as one
    /// that would be given back stays counted: here as in the copy, never
    /// good again there alone.
    #[tokio::test]
    async fn an_approval_is_neither_used_nor_given_back_as_a_move_copies_the_hub() {
        let folder = Folder::new("moving");
        let uses = folder.uses(NOW);
        let unsent = uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, NOW).unwrap();
        let turned_down = uses.login_reserved(&ask(1), NOW).unwrap();
        uses.keys.closed_for_copy().await;
        assert!(uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, NOW).is_err());
        assert!(uses.login_reserved(&ask(2), NOW).is_err());
        drop(unsent);
        assert!(turned_down.settle(Ended::Refused), "counted");
        assert_eq!((folder.rows(SPEND_USE), folder.rows(LOGIN_USE)), (vec![(1, 0, Some("T1".into()))], vec![(1, 0, None)]));
        // The copy called off: used on from there.
        uses.keys.opened_after_copy();
        SPENT(&uses, &ask(1), NOW).unwrap();
        assert_eq!(folder.rows(SPEND_USE), [(2, 0, Some("T1".into()))]);
    }

    /// A restart gives nothing back: neither the uses, nor the window, nor
    /// the tab, as long as the approval could still be good.
    #[test]
    fn a_restart_never_forgets_what_an_approval_was_used_for() {
        let folder = Folder::new("restart");
        let uses = folder.uses(NOW);
        for _ in 0..SPEND_FILLS_MOST {
            SPENT(&uses, &ask(1), NOW).unwrap();
            USED(&uses, &ask(1), NOW).unwrap();
        }
        // One use each, in one tab.
        SPENT(&uses, &ask(2), NOW).unwrap();
        USED(&uses, &ask(2), NOW).unwrap();
        drop(uses);

        let uses = folder.uses(NOW + 60_000);
        assert!(SPENT(&uses, &ask(1), NOW + 60_000).unwrap_err().contains("filled already"));
        assert!(USED(&uses, &ask(1), NOW + 60_000).unwrap_err().contains("used already"));
        // Its checkout goes on where it was, in its own tab alone.
        assert!(uses.spend_open(&ask(2), "pay", Some(&tab("T2")), NOW + 60_000).unwrap_err().contains("the one tab"));
        assert!(spent(&uses, &ask(2), "T2", NOW + 60_000).unwrap_err().contains("the one tab"));
        spent(&uses, &ask(2), "t1", NOW + 60_000).expect("its next field, its tab's id in another case");
        USED(&uses, &ask(2), NOW + 60_000).expect("its next use");
        drop(uses);

        // The window is the first use's, restarted or not.
        for later in [SPEND_CHECKOUT_MS + 1, 60 * 60_000, SPEND_FILL_WINDOW_MS] {
            let uses = folder.uses(NOW + later);
            for n in [1, 2] {
                assert!(SPENT(&uses, &ask(n), NOW + later).unwrap_err().contains("filled already"), "{later} ms on");
                assert!(USED(&uses, &ask(n), NOW + later).unwrap_err().contains("used already"), "{later} ms on");
            }
        }
    }

    /// A hub that stops with a fill on its way, sent or about to be, has it
    /// counted as it starts again, its tab the one tab and its window begun:
    /// the page may have read the value. Nothing is under way there any more,
    /// so one with all its uses gone is used up, never to be tried again.
    #[test]
    fn a_use_under_way_as_the_hub_stops_stays_counted() {
        for sent in [false, true] {
            let folder = Folder::new(if sent { "stopped-sent" } else { "stopped" });
            let uses = folder.uses(NOW);
            // The hub gone, nothing settles what it held.
            let left = |mut held: UseGuard<'_>| {
                if sent {
                    held.sent();
                }
                std::mem::forget(held);
            };
            left(uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, NOW).unwrap());
            left(uses.login_reserved(&ask(1), NOW).unwrap());
            for _ in 0..SPEND_FILLS_MOST {
                left(uses.spend_reserved(&ask(2), "pay", &tab("T1"), None, NOW).unwrap());
                left(uses.login_reserved(&ask(2), NOW).unwrap());
            }
            assert!(uses.spend_open(&ask(2), "pay", Some(&tab("T1")), NOW).unwrap_err().contains("being filled now"));
            drop(uses);

            let uses = folder.uses(NOW + 1_000);
            assert_eq!(folder.rows(SPEND_USE), [(1, 0, Some("T1".into())), (10, 0, Some("T1".into()))]);
            assert_eq!(folder.rows(LOGIN_USE), [(1, 0, None), (10, 0, None)]);
            assert!(spent(&uses, &ask(1), "T2", NOW + 1_000).unwrap_err().contains("the one tab"));
            for _ in 0..SPEND_FILLS_MOST - 1 {
                SPENT(&uses, &ask(1), NOW + SPEND_CHECKOUT_MS).unwrap();
                USED(&uses, &ask(1), NOW + SPEND_CHECKOUT_MS).unwrap();
            }
            for n in [1, 2] {
                assert!(uses.spend_open(&ask(n), "pay", Some(&tab("T1")), NOW + 1_000).unwrap_err().contains("filled already"));
                assert!(uses.login_open(&ask(n), NOW + 1_000).unwrap_err().contains("used already"));
            }
        }
    }

    /// A job that waits holds its use of an ask past the window: told to
    /// start again on the same ask where every use was only held, which then
    /// works; and that it was used where one was made, before a restart too.
    #[test]
    fn a_held_use_past_its_window_says_whether_the_ask_is_still_good() {
        const LATER: i64 = NOW + SPEND_CHECKOUT_MS + 1;
        let folder = Folder::new("held");
        let uses = folder.uses(NOW);
        let of = ApprovedUses::login(&ask(1));
        let [first, second] = [NOW, NOW + 60_000].map(|at| uses.login_reserved(&ask(1), at).unwrap());
        uses.login_held_open(&of, NOW + SPEND_CHECKOUT_MS).expect("its last moment");
        let why = uses.login_held_open(&of, LATER).unwrap_err();
        assert!(why.contains("more than 5 minutes") && why.contains("the same ask") && !why.contains("used already"), "{why}");
        // Given back, both of them, it is as told.
        drop((first, second));
        let again = uses.login_reserved(&ask(1), LATER).expect("the same ask, again");
        uses.login_held_open(&of, LATER).expect("a window of its own");
        // One made beside the one held: used, whatever becomes of that.
        assert!(uses.login_reserved(&ask(1), LATER).unwrap().settle(Ended::Made));
        let over = LATER + SPEND_CHECKOUT_MS + 1;
        assert!(uses.login_held_open(&of, over).unwrap_err().contains("used already"));
        // Held as the hub stopped, it is counted: no longer only held.
        std::mem::forget(again);
        drop(uses);
        assert!(folder.uses(over).login_held_open(&of, over).unwrap_err().contains("used already"));
    }

    /// Two jobs waiting on one ask past its window: the first, refused and
    /// started again while the second holds its use still, is told to wait for
    /// that one, not to ask anew. What it is told is true either way: the ask
    /// is good again once the second comes to nothing, and used once it is
    /// made.
    #[test]
    fn an_ask_another_waiting_job_holds_is_not_said_to_be_used() {
        const LATER: i64 = NOW + SPEND_CHECKOUT_MS + 1;
        for made in [false, true] {
            let folder = Folder::new(if made { "both-made" } else { "both-held" });
            let uses = folder.uses(NOW);
            let [first, second] = [NOW, NOW + 60_000].map(|at| uses.login_reserved(&ask(1), at).unwrap());
            assert!(uses.login_held_open(&ApprovedUses::login(&ask(1)), LATER).unwrap_err().contains("the same ask"));
            drop(first);
            for why in [uses.login_open(&ask(1), LATER).unwrap_err(), USED(&uses, &ask(1), LATER).unwrap_err()] {
                assert!(why.contains("another job") && why.contains("the same ask") && !why.contains("used already") && !why.contains("new ask"), "{why}");
            }
            assert_eq!(second.settle(if made { Ended::Made } else { Ended::Unsent }), made);
            let again = USED(&uses, &ask(1), LATER);
            if made {
                assert!(again.unwrap_err().contains("used already"));
            } else {
                again.expect("the same ask, again");
            }
        }
        // Held as the hub stopped, it is counted: used, held by none.
        let folder = Folder::new("held-stopped");
        let uses = folder.uses(NOW);
        std::mem::forget(uses.login_reserved(&ask(1), NOW).unwrap());
        drop(uses);
        assert!(folder.uses(LATER).login_open(&ask(1), LATER).unwrap_err().contains("used already"));
    }

    /// A job in a sandbox keeps its use as long as it runs. Handed over, that
    /// is made: past the window neither a new job nor one that waited is told
    /// that the ask is good still, and with none left none is told to wait.
    #[test]
    fn an_ask_a_running_job_was_given_is_said_to_be_used() {
        const LATER: i64 = NOW + SPEND_CHECKOUT_MS + 1;
        let folder = Folder::new("running");
        let uses = std::sync::Arc::new(folder.uses(NOW));
        let of = ApprovedUses::login(&ask(1));
        let job = || {
            let handed_over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            (uses.login_held_for_job(ask(1), "GH_LOGIN", &handed_over, NOW).unwrap(), handed_over)
        };
        let told = |at: i64| [uses.login_open(&ask(1), at), USED(&uses, &ask(1), at)].map(Result::unwrap_err);
        // Both wait; then one runs, and is running still.
        let ((runs, handed_over), (waits, _)) = (job(), job());
        assert!(told(LATER).iter().all(|why| why.contains("has not started yet")));
        assert!(uses.login_held_open(&of, LATER).unwrap_err().contains("was not used"));
        handed_over.store(true, std::sync::atomic::Ordering::Release);
        assert!(told(LATER).iter().all(|why| why.contains("used already")));
        assert!(uses.login_held_open(&of, LATER).unwrap_err().contains("used already"));
        uses.login_held_open(&of, NOW + SPEND_CHECKOUT_MS).expect("its window open, the one that waits is given it");
        // The one that waited gives its own back alone.
        drop(waits);
        assert_eq!(folder.rows(LOGIN_USE), [(1, 0, None)]);
        assert!(told(LATER).iter().all(|why| why.contains("used already")));
        // None left in the window: busy while one may come back, else used.
        let mut more: Vec<_> = (1..SPEND_FILLS_MOST).map(|_| job()).collect();
        assert!(told(NOW).iter().all(|why| why.contains("try again")));
        more.iter().for_each(|(_, handed_over)| handed_over.store(true, std::sync::atomic::Ordering::Release));
        assert!(told(NOW).iter().all(|why| why.contains("used already")));
        more.clear();
        drop(runs);
        assert_eq!(folder.rows(LOGIN_USE), [(10, 0, None)]);
        assert!(uses.under_way().is_empty());
    }

    /// A spend with a lapse of its own, days off, is remembered until then.
    #[test]
    fn a_spend_is_remembered_as_long_as_it_could_be_paid_with() {
        const LAPSE: i64 = NOW + 3 * 24 * 60 * 60_000;
        let folder = Folder::new("own-lapse");
        assert!(folder.uses(NOW).spend_reserved(&ask(1), "pay", &tab("T1"), Some(LAPSE), NOW).unwrap().settle(Ended::Made));
        assert!(!folder.uses(NOW).spend_reserved(&ask(2), "pay", &tab("T1"), Some(LAPSE), NOW).unwrap().settle(Ended::Refused));
        for later in [NOW + SPEND_FILL_WINDOW_MS + 1, LAPSE - 1, LAPSE] {
            assert!(folder.uses(later).spend_open(&ask(1), "pay", Some(&tab("T1")), later).unwrap_err().contains("filled already"), "{later}");
            assert_eq!(folder.rows(SPEND_USE), [(1, 0, Some("T1".into())), (0, 1, None)], "{later}");
        }
    }

    /// What it was used for unread or unwritten, an approval is not used; and
    /// a use that cannot be given back stays counted.
    #[test]
    fn an_approval_whose_uses_cannot_be_kept_is_refused() {
        let folder = Folder::new("unkept");
        let uses = folder.uses(NOW);
        SPENT(&uses, &ask(1), NOW).unwrap();
        for (column, bad) in [("count", -1), ("refusals", -1)] {
            folder.raw().execute(&format!("UPDATE vault_approved_use SET {column} = ?1"), [bad]).unwrap();
            assert!(SPENT(&uses, &ask(1), NOW).unwrap_err().contains("could not be read or kept"), "{column}");
            folder.raw().execute(&format!("UPDATE vault_approved_use SET {column} = 1"), []).unwrap();
        }
        // Half a tab is no tab: it lets none in.
        folder.raw().execute("UPDATE vault_approved_use SET node = 'nod_a', target = NULL", []).unwrap();
        assert!(SPENT(&uses, &ask(1), NOW).unwrap_err().contains("the one tab"));

        let held = [Ended::Unsent, Ended::Refused].map(|ended| (uses.spend_reserved(&ask(2), "pay", &tab("T1"), None, NOW).unwrap(), uses.login_reserved(&ask(2), NOW).unwrap(), ended));
        folder.raw().execute_batch("ALTER TABLE vault_approved_use RENAME TO aside").unwrap();
        for refused in [SPENT(&uses, &ask(1), NOW), uses.spend_open(&ask(1), "pay", None, NOW), USED(&uses, &ask(1), NOW), uses.login_open(&ask(1), NOW)] {
            assert!(refused.unwrap_err().contains("could not be read or kept"));
        }
        for (spend, login, ended) in held {
            assert!(spend.settle(ended) && login.settle(ended), "{ended:?}: counted, for want of giving it back");
        }
        folder.raw().execute_batch("ALTER TABLE aside RENAME TO vault_approved_use").unwrap();
        assert_eq!((folder.rows(SPEND_USE)[1].clone(), folder.rows(LOGIN_USE)), ((2, 0, Some("T1".into())), vec![(2, 0, None)]));
        assert!(uses.under_way().is_empty(), "none is under way any more");
    }

    /// A yes given to a hub that kept no uses holds the thirty minutes it
    /// had there: it may have been used, and nothing says so. One given
    /// since holds its four hours, however often the hub starts again.
    #[test]
    fn a_yes_from_before_uses_were_kept_holds_no_longer_than_it_did() {
        const NOW: i64 = 1_900_000_000_000;
        const MINUTE: i64 = 60_000;
        let folder = Folder::new("unrecorded");
        drop(folder.uses(NOW));
        let uses = folder.uses(NOW + 60 * MINUTE);
        let given = |at: i64, expires_at: Option<i64>| -> pill_proto::Part {
            serde_json::from_value(json!({
                "id": "pay",
                "spec": { "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": 25000, "currency": "EUR", "how_often": "once", "card": "CARD", "expires_at": expires_at },
                "answer": { "value": { "kind": "yes" }, "by": "mem_01JD0000000000000000000003", "at": at, "through": "the app" },
            }))
            .unwrap()
        };
        let before = given(NOW - 10 * MINUTE, None);
        assert!(uses.vouches_for(&before, NOW + 20 * MINUTE - 1));
        assert!(!uses.vouches_for(&before, NOW + 20 * MINUTE));
        assert!(uses.vouches_for(&given(NOW - 10 * MINUTE, Some(NOW + 600 * MINUTE)), NOW + 60 * MINUTE), "its own lapse");
        assert!(uses.vouches_for(&given(NOW, None), NOW + 239 * MINUTE), "given since");
    }

    /// Another thread's yes is a project's threads' only as it was given:
    /// for that project, with the ask in it still. One that does not say is
    /// nobody's but its asker's.
    #[test]
    fn a_yes_is_for_the_project_it_was_given_in() {
        let id = |n: u8| format!("prj_01JD00000000000000000000{n:02}");
        let ours = |approved: Value, ask_in: u8, by: Option<u8>| {
            let row: pill_proto::Ask = serde_json::from_value(json!({
                "id": "ask_01JD0000000000000000000001",
                "title": "Pay for the flight",
                "state": "open",
                "project": id(ask_in),
                "parts": [{
                    "id": "pay",
                    "spec": { "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": 25000, "currency": "EUR", "how_often": "once", "card": "CARD" },
                    "answer": { "value": { "kind": "yes" }, "at": 1_000, "through": "the app", "approved_for": approved },
                }],
                "raised": { "by": { "kind": "hub" }, "at": 1 },
                "rev": 1,
                "created_rev": 1,
            }))
            .unwrap();
            let by = by.map(|n| ProjectId::parse(&id(n)).unwrap());
            spend_approved_for(&row, &row.parts[0], by.as_ref())
        };
        let of = |n: u8| json!({ "kind": "project", "project": id(n) });
        assert!(ours(of(1), 1, Some(1)));
        assert!(!ours(of(1), 2, Some(2)) && !ours(of(1), 2, Some(1)) && !ours(of(1), 1, Some(2)) && !ours(of(1), 1, None));
        assert!(!ours(json!({ "kind": "workspace" }), 1, Some(1)) && !ours(json!({ "kind": "workspace" }), 1, None));
        assert!(!ours(Value::Null, 1, Some(1)) && !ours(Value::Null, 1, Some(2)) && !ours(Value::Null, 1, None));
    }

    /// A spend is the one tab's a fill of it is under way in, and for good
    /// once one came through; one that fills nothing leaves it to any tab,
    /// and leaves nothing behind.
    #[test]
    fn a_spend_is_pinned_only_by_a_fill_that_came_through() {
        let folder = Folder::new("pinned");
        let uses = folder.uses(NOW);
        let hold = |part: &str, target: &str| uses.spend_reserved(&ask(1), part, &tab(target), None, NOW);
        let elsewhere = |target: &str| {
            assert!(uses.spend_open(&ask(1), "pay", Some(&tab(target)), NOW).unwrap_err().contains("the one tab"));
            assert!(hold("pay", target).map(drop).unwrap_err().contains("the one tab"));
        };
        // Under way in one, two of them: no other's until both are over.
        let (one, two) = (hold("pay", "T1").unwrap(), hold("pay", "T1").unwrap());
        elsewhere("T2");
        drop(one);
        elsewhere("T2");
        uses.spend_open(&ask(1), "pay", Some(&tab("T1")), NOW).expect("its own tab");
        uses.spend_open(&ask(1), "pay", None, NOW).expect("refused further on");
        drop(two);
        folder.untouched();
        // Another part is another checkout.
        let other = hold("tip", "T9").unwrap();
        assert!(hold("pay", "T2").expect("the first filled nothing").settle(Ended::Made));
        drop(other);
        elsewhere("T1");
        // One that fails later takes nothing back.
        drop(hold("pay", "T2").unwrap());
        elsewhere("T1");
        assert_eq!((0..15).filter(|_| spent(&uses, &ask(1), "T2", NOW).is_ok()).count(), 9, "one was made");
    }

    /// Uses never sent, however many and however long ago, count for nothing
    /// and begin no window; it begins as the first that counts is sent.
    #[test]
    fn a_use_that_comes_to_nothing_counts_for_nothing() {
        let folder = Folder::new("nothing");
        let uses = folder.uses(NOW);
        for _ in 0..3 * SPEND_FILLS_MOST {
            drop(uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, NOW).unwrap());
            assert!(!uses.login_reserved(&ask(1), NOW).unwrap().settle(Ended::Unsent));
        }
        folder.untouched();
        // One refused leaves its row, and no window, for the next.
        assert!(!uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, NOW).unwrap().settle(Ended::Refused));
        assert!(!uses.login_reserved(&ask(1), NOW).unwrap().settle(Ended::Refused));
        let later = NOW + 2 * SPEND_CHECKOUT_MS;
        for used in [SPENT, USED] {
            used(&uses, &ask(1), later).expect("no window was begun");
            used(&uses, &ask(1), later + SPEND_CHECKOUT_MS).expect("in its window");
            assert!(used(&uses, &ask(1), later + SPEND_CHECKOUT_MS + 1).unwrap_err().contains("already"));
        }
    }

    /// Ten at once and no more, each given back or counted: never an
    /// eleventh, however they overlap.
    #[test]
    fn uses_under_way_are_counted_with_those_made() {
        let folder = Folder::new("under-way");
        let uses = folder.uses(NOW);
        let mut spends: Vec<_> = (0..SPEND_FILLS_MOST).map(|_| uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, NOW).unwrap()).collect();
        let mut logins: Vec<_> = (0..SPEND_FILLS_MOST).map(|_| uses.login_reserved(&ask(1), NOW).unwrap()).collect();
        // None is used up yet: told to try again, not to ask anew.
        for busy in [uses.spend_open(&ask(1), "pay", Some(&tab("T1")), NOW), uses.login_open(&ask(1), NOW), SPENT(&uses, &ask(1), NOW), USED(&uses, &ask(1), NOW)] {
            assert!(busy.unwrap_err().contains("being filled now, try again"));
        }
        assert!(uses.spend_open(&ask(1), "pay", Some(&tab("T2")), NOW).unwrap_err().contains("the one tab"));
        // One comes to nothing: one more may be made.
        drop((spends.pop(), logins.pop()));
        SPENT(&uses, &ask(1), NOW).unwrap();
        USED(&uses, &ask(1), NOW).unwrap();
        assert!(SPENT(&uses, &ask(1), NOW).is_err() && USED(&uses, &ask(1), NOW).is_err());
        // Its window over, it is used up, whatever is under way.
        for used_up in [SPENT(&uses, &ask(1), NOW + SPEND_FILL_WINDOW_MS), USED(&uses, &ask(1), NOW + SPEND_FILL_WINDOW_MS)] {
            assert!(used_up.unwrap_err().contains("already"));
        }
        for held in spends.into_iter().chain(logins) {
            assert!(held.settle(Ended::Made));
        }
        assert_eq!((folder.rows(SPEND_USE), folder.rows(LOGIN_USE)), (vec![(10, 0, Some("T1".into()))], vec![(10, 0, None)]));
        for used_up in [SPENT(&uses, &ask(1), NOW), USED(&uses, &ask(1), NOW)] {
            assert!(used_up.unwrap_err().contains("already"));
        }
    }

    /// Sent and never settled (its caller gone), a use stays counted, and a
    /// spend's tab pinned: the page may have read the value. Not sent yet, it
    /// is as if never asked.
    #[test]
    fn a_use_dropped_once_sent_is_counted() {
        let folder = Folder::new("dropped");
        let uses = folder.uses(NOW);
        let send = |sent: bool| {
            for mut held in [uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, NOW).unwrap(), uses.login_reserved(&ask(1), NOW).unwrap()] {
                if sent {
                    held.sent();
                }
            }
        };
        send(false);
        folder.untouched();
        send(true);
        assert_eq!((folder.rows(SPEND_USE), folder.rows(LOGIN_USE)), (vec![(1, 0, Some("T1".into()))], vec![(1, 0, None)]));
        assert!(uses.spend_open(&ask(1), "pay", Some(&tab("T2")), NOW).unwrap_err().contains("the one tab"));
        assert!(uses.under_way().is_empty());
        // Sent, it is given back only where it is told so.
        let mut held = uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, NOW).unwrap();
        held.sent();
        assert!(!held.settle(Ended::Unsent));
        assert_eq!(folder.rows(SPEND_USE)[0].0, 1);
    }

    /// Refused before anything of the value reached a page, a use is given
    /// back, in whichever tab and with no window begun, thirty times, however
    /// often the hub starts again meanwhile; the next is counted, however
    /// they overlap.
    #[test]
    fn refusals_before_entry_are_given_back_thirty_times() {
        let folder = Folder::new("refusals");
        let mut now = NOW;
        for n in 1..SPEND_PRE_ENTRY_REFUSALS_MOST {
            let uses = folder.uses(now);
            assert!(!uses.spend_reserved(&ask(1), "pay", &tab(&format!("T{n}")), None, now).unwrap().settle(Ended::Refused));
            assert!(!uses.login_reserved(&ask(1), now).unwrap().settle(Ended::Refused));
            assert_eq!((folder.rows(SPEND_USE), folder.rows(LOGIN_USE)), (vec![(0, n, None)], vec![(0, n, None)]), "no tab, and none used");
            now += SPEND_CHECKOUT_MS;
        }
        let uses = folder.uses(now);
        // Two at once, with one left: the second is counted, and pins.
        let spends = [(); 2].map(|()| uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, now).unwrap());
        let logins = [(); 2].map(|()| uses.login_reserved(&ask(1), now).unwrap());
        assert_eq!(spends.map(|held| held.settle(Ended::Refused)), [false, true]);
        assert_eq!(logins.map(|held| held.settle(Ended::Refused)), [false, true]);
        drop(uses);
        let uses = folder.uses(now);
        assert!(uses.spend_open(&ask(1), "pay", Some(&tab("T2")), now).unwrap_err().contains("the one tab"));
        // Another part has its own.
        assert!(!uses.spend_reserved(&ask(1), "tip", &tab("T2"), None, now).unwrap().settle(Ended::Refused));
        // One never sent is given back all the same, and is no refusal.
        assert!(!uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, now).unwrap().settle(Ended::Unsent));
        for _ in 0..SPEND_FILLS_MOST - 1 {
            assert!(uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, now).unwrap().settle(Ended::Refused));
            assert!(uses.login_reserved(&ask(1), now).unwrap().settle(Ended::Refused));
        }
        assert!(uses.spend_open(&ask(1), "pay", Some(&tab("T1")), now).unwrap_err().contains("filled already"));
        assert!(uses.login_open(&ask(1), now).unwrap_err().contains("used already"));
        assert_eq!((folder.rows(SPEND_USE), folder.rows(LOGIN_USE)), (vec![(10, 30, Some("T1".into())), (0, 1, None)], vec![(10, 30, None)]));
        // Past its lapse it is as none, and let go with the rest as the next
        // use is written.
        let later = now + SPEND_FILL_WINDOW_MS + 1;
        uses.spend_open(&ask(1), "pay", Some(&tab("T2")), later).unwrap();
        uses.login_open(&ask(1), later).unwrap();
        USED(&uses, &ask(2), later).unwrap();
        assert_eq!((folder.rows(SPEND_USE), folder.rows(LOGIN_USE)), (vec![], vec![(1, 0, None)]));
    }

    /// What a fill sent is settled as, by how it ended: given back only where
    /// it is known that no page had the value.
    #[test]
    fn a_fill_counts_unless_no_page_had_its_value() {
        let folder = Folder::new("ends");
        let uses = folder.uses(NOW);
        let counted = |answer: Result<(bool, Option<String>), FillUnanswered>| {
            folder.raw().execute("DELETE FROM vault_approved_use", []).unwrap();
            let mut held = FillHeld::Approval(uses.spend_reserved(&ask(1), "pay", &tab("T1"), None, NOW).unwrap());
            held.sent();
            let told = fill_ended(held, answer, "a field", CANNOT_FILL_CARD);
            let counted = folder.rows(SPEND_USE).first().map_or(0, |(count, ..)| *count);
            (counted == 1, told.err().map(|refused| refused.to_string()).unwrap_or_default())
        };
        let refused = |error: &str| counted(Ok((false, Some(error.to_owned()))));
        assert_eq!(counted(Ok((true, None))), (true, String::new()));
        for code in v::PRE_ENTRY_FILL_ERRORS {
            assert!(!refused(&format!("{code}: words")).0, "{code}");
        }
        for code in v::CHARGED_FILL_ERRORS.iter().copied().chain(["no_field_yet", "NO_FIELD", " no_field", "", "of_a_later_node"]) {
            let (counted, told) = refused(&format!("{code}: words"));
            assert!(counted && told.contains("the field was not filled"), "{code}: {told}");
        }
        assert!(counted(Ok((false, None))).0, "no reason given");
        for (why, said) in [(NotSent::Away, "went away"), (NotSent::CannotFill, CANNOT_FILL_CARD), (NotSent::CannotNameFrame, NO_FRAME_HOST)] {
            let (counted, told) = counted(Err(FillUnanswered::NotSent(why)));
            assert!(!counted && told.contains(said), "{why:?}: {told}");
        }
        for why in [crate::files::MACHINE_WENT_AWAY, crate::files::MACHINE_DID_NOT_ANSWER] {
            let (counted, told) = counted(Err(FillUnanswered::NoAnswer(why)));
            assert!(counted && told.contains(why), "{told}");
        }
    }

    /// Of first fills in several tabs at once, one tab has the spend.
    #[test]
    fn of_first_fills_in_several_tabs_at_once_one_has_the_spend() {
        let folder = Folder::new("at-once");
        let uses = folder.uses(NOW);
        for n in 10..35 {
            let (start, tried) = (std::sync::Barrier::new(4), std::sync::Barrier::new(4));
            let had = std::thread::scope(|scope| {
                let tries: Vec<_> = (0..4)
                    .map(|t| {
                        let (uses, start, tried) = (&uses, &start, &tried);
                        scope.spawn(move || {
                            start.wait();
                            let held = uses.spend_reserved(&ask(n), "pay", &tab(&format!("T{t}")), None, NOW);
                            tried.wait();
                            held.is_ok_and(|held| held.settle(Ended::Made))
                        })
                    })
                    .collect();
                tries.into_iter().map(|tried| tried.join().unwrap()).filter(|had| *had).count()
            });
            assert_eq!(had, 1);
        }
    }

    /// One hub's approvals: ten uses, within five minutes of the first,
    /// each window's last millisecond in it; forgotten once four hours have
    /// passed.
    #[test]
    fn an_approvals_uses_end_with_their_count_and_their_window() {
        for (used, name) in [(SPENT, "ends-spend"), (USED, "ends-login")] {
            let folder = Folder::new(name);
            let uses = folder.uses(NOW);
            assert_eq!((0..12).filter(|_| used(&uses, &ask(1), NOW).is_ok()).count(), 10);
            // Another ask has its own.
            used(&uses, &ask(2), NOW).expect("its first");
            used(&uses, &ask(2), NOW + SPEND_CHECKOUT_MS).expect("in its window");
            assert!(used(&uses, &ask(2), NOW + SPEND_CHECKOUT_MS + 1).unwrap_err().contains("already"));
            for n in [1, 2] {
                assert!(used(&uses, &ask(n), NOW + SPEND_FILL_WINDOW_MS).unwrap_err().contains("already"), "still kept");
            }
            used(&uses, &ask(1), NOW + SPEND_FILL_WINDOW_MS + 1).expect("forgotten, and begun again");
        }
        // What is past its lapse is let go, not only passed over.
        let folder = Folder::new("let-go");
        let uses = folder.uses(NOW);
        for n in [1, 2] {
            SPENT(&uses, &ask(n), NOW).unwrap();
            USED(&uses, &ask(n), NOW).unwrap();
        }
        SPENT(&uses, &ask(3), NOW + SPEND_FILL_WINDOW_MS + 1).unwrap();
        USED(&uses, &ask(3), NOW + SPEND_FILL_WINDOW_MS + 1).unwrap();
        assert_eq!((folder.rows(SPEND_USE).len(), folder.rows(LOGIN_USE).len()), (1, 1));
    }

    /// Two hubs in one process, their clocks apart: neither lets go of, nor
    /// counts, what the other's approvals were used for, though the asks
    /// have one id.
    #[test]
    fn one_hubs_clock_never_forgets_anothers_uses() {
        const LATER: i64 = NOW + 2 * SPEND_FILL_WINDOW_MS;
        let (one, other) = (Folder::new("early"), Folder::new("late"));
        let (early, late) = (one.uses(NOW), other.uses(LATER));
        // The other's are all there still, and its tab is its own.
        for (uses, now, target) in [(&early, NOW, "T1"), (&late, LATER, "T2")] {
            for _ in 0..SPEND_FILLS_MOST - 1 {
                spent(uses, &ask(1), target, now).unwrap();
                USED(uses, &ask(1), now).unwrap();
            }
        }
        // Each is as used up as it was, and pinned where it was.
        for (uses, now, mine, elsewhere) in [(&early, NOW, "T1", "T2"), (&late, LATER, "T2", "T1")] {
            assert!(uses.spend_open(&ask(1), "pay", Some(&tab(elsewhere)), now).unwrap_err().contains("the one tab"));
            spent(uses, &ask(1), mine, now).expect("its tenth");
            USED(uses, &ask(1), now).expect("its tenth");
            assert!(uses.spend_open(&ask(1), "pay", Some(&tab(mine)), now).unwrap_err().contains("filled already"));
            assert!(uses.login_open(&ask(1), now).unwrap_err().contains("used already"));
        }
    }

    /// A part no longer asked is never a fill's, though it holds a yes: not
    /// by its id, not with none named, and never stood in for by one whose
    /// id differs by its spaces.
    #[test]
    fn a_part_no_longer_asked_is_never_named() {
        let spend = |id: &str, option: &str| {
            json!({
                "id": id,
                "spec": { "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": 25000, "currency": "EUR", "how_often": "once", "card": "CARD" },
                "answer": { "value": { "kind": "yes" }, "by": "mem_01JD0000000000000000000003", "at": 1_000, "through": "the app" },
                "when": { "selected": { "part": "plan", "option": option } },
            })
        };
        let row = |chosen: &str| -> pill_proto::Ask {
            serde_json::from_value(json!({
                "id": "ask_01JD0000000000000000000001",
                "title": "Pay for the flight",
                "state": "answered",
                "parts": [
                    {
                        "id": "plan",
                        "spec": { "kind": "choice", "question": "Which fare?", "options": [{ "id": "saver", "label": "Saver", "consequence": "No changes." }, { "id": "flex", "label": "Flex", "consequence": "Free changes." }] },
                        "answer": { "value": { "kind": "chosen", "options": [chosen] }, "by": "mem_01JD0000000000000000000003", "at": 1_000, "through": "the app" },
                    },
                    spend("pay", "saver"),
                    spend(" pay", "flex"),
                ],
                "raised": { "by": { "kind": "hub" }, "at": 1 },
                "rev": 1,
                "created_rev": 1,
            }))
            .unwrap()
        };
        let named = |chosen: &str, part: Option<&str>| -> Vec<String> { parts_named(&row(chosen), part).unwrap().iter().map(|part| part.id.clone()).collect() };
        assert_eq!(named("saver", None), ["plan", "pay"]);
        assert_eq!(named("flex", None), ["plan", " pay"]);
        assert_eq!(named("saver", Some("pay")), ["pay"]);
        assert!(named("flex", Some("pay")).is_empty() && named("saver", Some(" pay")).is_empty(), "the very id named is not asked now");
        assert_eq!(named("flex", Some("pay ")), [" pay"], "neither's very id: the one asked now");
    }

    /// A spend approved with no amount holds a fill to its currency, and
    /// none that says what it pays.
    #[test]
    fn a_spend_with_no_amount_fits_no_fill_that_names_one() {
        let its = |amount: Option<i64>, currency: &str| CardApproval::Spend(SpendApproval { amount, currency: currency.into(), by: pill_proto::MemberId::parse("mem_01JD0000000000000000000003").unwrap(), expires_at: None });
        let fill = |extra: Value| -> v::SecretCardFill {
            let mut args = json!({ "card": "CARD", "field": "card_cvv" });
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value(args).unwrap()
        };
        let one = [("open", its(None, "EUR"))];
        assert_eq!(card_part_for(&one, &fill(json!({})), false).unwrap(), "open");
        assert_eq!(card_part_for(&one, &fill(json!({ "currency": "eur" })), false).unwrap(), "open");
        assert!(card_part_for(&one, &fill(json!({ "amount_minor": 1, "currency": "EUR" })), false).is_err());
        let two = [("open", its(None, "EUR")), ("set", its(Some(500), "EUR"))];
        assert_eq!(card_part_for(&two, &fill(json!({ "amount_minor": 500, "currency": "EUR" })), false).unwrap(), "set");
        let said = format!("{:?}", card_part_for(&two, &fill(json!({ "currency": "EUR" })), false).unwrap_err());
        assert!(said.contains("`open` (no amount, EUR), `set` (500 EUR)"), "{said}");
    }

    /// A card saved on file takes no charge at all, and beside a spend is
    /// told apart by the amount alone; a spend takes none for nothing, and
    /// says so, naming `card_save` only where this hub offers it.
    #[test]
    fn a_card_saved_on_file_is_filled_for_no_amount_and_a_spend_for_one() {
        let fill = |extra: Value| -> v::SecretCardFill {
            let mut args = json!({ "card": "CARD", "field": "card_number" });
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value(args).unwrap()
        };
        let owner = || pill_proto::MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let spend = |amount: i64| CardApproval::Spend(SpendApproval { amount: Some(amount), currency: "EUR".into(), by: owner(), expires_at: None });
        let save = || CardApproval::Save { by: owner() };
        let said = |approved: &[(&str, CardApproval)], extra: Value, offered: bool| match card_part_for(approved, &fill(extra), offered).unwrap_err() {
            Rejected::NotAllowed { reason } => reason,
            other => panic!("{other:?}"),
        };
        let nothing = [json!({}), json!({ "amount_minor": 0 }), json!({ "amount_minor": 0, "currency": "USD" }), json!({ "currency": "EUR" })];
        let charges = [json!({ "amount_minor": 1, "currency": "EUR" }), json!({ "amount_minor": 1 }), json!({ "amount_minor": -1 }), json!({ "amount_minor": i64::MAX }), json!({ "amount_minor": i64::MIN })];

        let one = [("file", save())];
        for extra in nothing.clone() {
            assert_eq!(card_part_for(&one, &fill(extra), true).unwrap(), "file");
        }
        for extra in charges {
            assert_eq!(said(&one, extra, true), SAVE_CHARGES_NOTHING);
        }

        // With a spend beside it: an amount is the spend's, zero the other's,
        // and none given either's, so neither.
        let both = [("pay", spend(500)), ("file", save())];
        assert_eq!(card_part_for(&both, &fill(json!({ "amount_minor": 500, "currency": "EUR" })), true).unwrap(), "pay");
        assert_eq!(card_part_for(&both, &fill(json!({ "amount_minor": 0, "currency": "EUR" })), true).unwrap(), "file");
        for extra in [json!({}), json!({ "currency": "EUR" })] {
            let why = said(&both, extra, true);
            assert!(why.contains("pass `part`") && why.contains("`pay` (500 EUR), `file` (saved on file, no amount)"), "{why}");
        }
        for extra in [json!({ "amount_minor": 501, "currency": "EUR" }), json!({ "amount_minor": -1, "currency": "EUR" })] {
            assert!(said(&both, extra, true).contains("no approved spend part"));
        }
        assert!(said(&[("one", save()), ("two", save())], json!({}), true).contains("pass `part`"), "never guessed between two");

        // A spend filled for nothing, or less.
        for amount in [0, -1] {
            let extra = json!({ "amount_minor": amount, "currency": "EUR" });
            for (approved, starts) in [(&[("pay", spend(500))][..], "the spend approved 500 EUR"), (&[("pay", spend(500)), ("tip", spend(90))][..], "no approved spend part")] {
                let offered = said(approved, extra.clone(), true);
                assert!(offered.starts_with(starts) && offered.contains("above zero") && offered.contains("raise a `card_save` part"), "{offered}");
                let not = said(approved, extra.clone(), false);
                assert!(not.starts_with(starts) && not.contains("above zero") && !not.contains("card_save"), "{not}");
            }
        }
        assert!(!said(&[("pay", spend(500))], json!({ "amount_minor": 501, "currency": "EUR" }), true).contains("above zero"), "past its amount reads as before");
    }

    /// Whose yes saves a card on file, and until when: a member's own, not
    /// lapsed, for four hours, never his assistant's; and one given with the
    /// Vault password is its unlock's alone, as the other is never one.
    #[test]
    fn a_card_is_saved_on_file_on_the_members_own_yes_for_four_hours() {
        let part = |answer: Value| -> pill_proto::Part {
            serde_json::from_value(json!({ "id": "file", "spec": { "kind": "card_save", "card": "CARD", "vendor": "A shop", "purpose": "Later orders" }, "answer": answer })).unwrap()
        };
        let yes = |through: &str| part(json!({ "value": { "kind": "yes" }, "by": "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV", "at": 1_000, "through": through }));
        let good = |part: &pill_proto::Part, now: i64| [false, true].map(|unlocked| card_save_approval(part, "CARD", now, unlocked).is_some());
        assert_eq!(good(&yes("the app"), 2_000), [true, false]);
        assert_eq!(good(&yes(v::VAULT_UNLOCK_THROUGH), 2_000), [false, true]);
        assert_eq!(good(&yes(ASSISTANT_THROUGH), 2_000), [false, false]);
        assert_eq!(good(&yes("the app"), 1_000 + SPEND_FILL_WINDOW_MS - 1), [true, false]);
        assert_eq!(good(&yes("the app"), 1_000 + SPEND_FILL_WINDOW_MS), [false, false]);
        assert!(card_save_approval(&yes("the app"), "OTHER", 2_000, false).is_none(), "another card");
        for answer in [
            json!({ "value": { "kind": "no" }, "by": "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV", "at": 1_000, "through": "the app" }),
            json!({ "value": { "kind": "yes" }, "by": "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV", "at": 1_000, "through": "the app", "lapsed": "moved on" }),
            json!({ "value": { "kind": "yes" }, "at": 1_000, "through": "the app" }),
            Value::Null,
        ] {
            assert_eq!(good(&part(answer.clone()), 2_000), [false, false], "{answer}");
        }
        assert!(spend_approval(&yes("the app"), "CARD", 2_000, true).is_none() && spend_unlocked(&yes(v::VAULT_UNLOCK_THROUGH), "CARD", 2_000).is_none(), "never a spend's");
    }

    /// Where a live fetch is done (`item_sealed`), past every check before
    /// it: whether its caller is in an Isolated VM unread, a machine pool's
    /// is refused as unread, never taken for a caller outside one, and the
    /// hub's own goes on. One read as outside goes on to the pool.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_live_fetch_for_a_caller_unread_never_goes_to_a_machine() {
        let dir = std::env::temp_dir().join(format!("pill-hub-vault-vm-unread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        config.master_key = Some(crate::keys::Kek::from_hex(&"04".repeat(32)).unwrap());
        config.features_override = Some(crate::vault_sync::DASHLANE_FEATURE.to_owned());
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let way = hub.way.clone();
        let send = |name: &'static str, args: Value| {
            let (way, actor) = (way.clone(), Actor::Member { member: owner.clone() });
            async move { way.send(actor, None, name, args, vec![]).await.unwrap_or_else(|refused| panic!("{name}: {refused:?}")).output }
        };
        let Output::Created { row: node } = send("node.pair", json!({ "name": "the laptop", "public_key": format!("sha256:{}", "cd".repeat(32)) })).await else { panic!() };
        let Output::Created { row: project } = send("project.create", json!({ "name": "Site" })).await else { panic!() };
        let Output::Created { row: thread } = send("thread.create", json!({ "project": project.id, "title": "Read a code" })).await else { panic!() };
        let Output::VaultSourceKept { id } = send("vault.source_add", json!({ "provider": "dashlane", "label": "Dashlane", "locality": "machine_pool", "machine_pool": [node.id], "mode": "jit_metadata", "schedule": { "every": "manual" }, "credential": "dcli-0123456789" })).await else { panic!() };
        let prov = crate::keys::synced::Provenance { source_id: id.clone(), external_id: "d1".into(), ..Default::default() };
        way.keys.put_synced_secret("dl/codes", &json!({ "kind": "jit" }).to_string(), 1, &Typed { kind: SecretKind::Totp, ..Default::default() }, &prov).unwrap();

        let row = hub.record.read(move |store| store.find::<Thread>(&thread.id)).await.unwrap().unwrap();
        let outside = VaultCaller { thread: Some(row.clone()), assistant: false, works: VaultWorks::default() };
        let unread = VaultCaller { thread: Some(Thread { id: pill_proto::IdGen::new().id(3), ..row }), assistant: false, works: VaultWorks::default() };
        let refused = way.item_sealed(&unread, "dl/codes", Some(&prov), None, None).await.map(drop).expect_err("unread: refused");
        assert!(matches!(&refused, Rejected::Failed { error } if error.contains("does not exist")), "{refused:?}");
        let away = way.item_sealed(&outside, "dl/codes", Some(&prov), None, None).await.map(drop).expect_err("no machine is on");
        assert!(away.to_string().contains("machine_away"), "it went looking for the machine: {away}");
        let mut source = way.vault_source(&id).await.unwrap();
        let unread = unread.thread.as_ref().map(|thread| &thread.id);
        assert!(way.fetches_from_outside_a_vm(unread, &source).await.is_err());
        source.locality = v::SyncLocality::Hub;
        way.fetches_from_outside_a_vm(unread, &source).await.expect("the hub's own reaches no machine");
        hub.stop().await;
    }

    #[test]
    fn the_local_import_sends_a_checked_value_and_refuses_a_bad_one_before_sending() {
        let card = r#"{"cardholder":"A Member","number":"4242424242424242","exp_month":12,"exp_year":2028,"cvv":"123"}"#;
        let caller = json!({ "kind": "member" });
        let request = import_request(&caller, "TRAVEL_CARD", "card", Some("Travel"), None, false, card.as_bytes()).unwrap();
        let request: Value = serde_json::from_str(&request).unwrap();
        assert_eq!((request["do"].as_str(), request["name"].as_str()), (Some("command"), Some("secret.save")));
        assert_eq!(request["args"]["kind"], "card");
        assert_eq!(request["args"]["name"], "TRAVEL_CARD");
        let save: v::SecretSave = serde_json::from_value(request["args"].clone()).unwrap();
        assert!(save.value.is_some(), "the hub reads the value from `value`");
        let err = import_request(&caller, "TRAVEL_CARD", "card", None, None, false, r#"{"number":"4242424242424241"}"#.as_bytes()).unwrap_err();
        assert!(err.starts_with("refused:") && !err.contains("4242"), "{err}");
        assert!(import_request(&caller, "X", "nope", None, None, false, "v".as_bytes()).is_err());
    }
}
