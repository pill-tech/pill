//! The optional Vault password's cryptography and its rows in `keys.db`
//! (VP-1, wiki `security/vault-password-unlock`).
//!
//! While a password is on, every vault item is sealed twice: inside, to an
//! X25519 key of the vault's own (`PVE1`: an ephemeral key agreed with it,
//! HKDF-SHA256, XChaCha20-Poly1305), and outside under the hub's master key
//! as every secret is (`PAE1`). What is sealed inside is padded first
//! (`PVE2`), so the file does not say how long a password is; an item from
//! before that (`PVE1`) opens as it always did. The vault's secret key is kept only wrapped,
//! once under Argon2id of the password and once under a one-time recovery
//! key: neither is ever kept, so the hub alone can seal a new item (a sync's
//! pull, a form's secret) but opens none.
//!
//! What the hub itself runs on never moves inside: a secret it keeps for
//! itself, a sign-in it holds, and one a row of the record signs in with
//! (an account's, a channel's, a Git account's, a sandbox provider's: the
//! `infra` names the caller reads). Those stay as they were, read day and
//! night.

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use pill_proto::vault::{OneTimeSecret, VAULT_PASSWORD_LEAST, VAULT_PASSWORD_MOST};
use pill_proto::Millis;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use super::{seal, sealed_of, Kek, Keys};
use crate::vault_unlock::{TypedIn, FREE_TRIES, WAIT_MOST_MS};

/// The first bytes of an item sealed to the vault's key before what it holds
/// was padded: read, never written.
pub const VAULT_MAGIC_V1: &[u8; 4] = b"PVE1";
/// The first bytes of an item sealed to the vault's key, padded
/// ([`padded`]).
pub const VAULT_MAGIC: &[u8; 4] = b"PVE2";
/// The least an item is padded to, and the most that doubles: past it, it
/// is padded to a multiple of this.
const PAD_LEAST: usize = 256;
const PAD_DOUBLES: usize = 4096;
/// What a recovery key begins with.
pub const RECOVERY_PREFIX: &str = "PRK1";
const PW_WRAP_AAD: &str = "pill:vault-lock:v1:pw-wrap";
const RK_WRAP_AAD: &str = "pill:vault-lock:v1:rk-wrap";
const RK_WRAP_INFO: &[u8] = b"pill:vault-lock:v1:recovery";
const ITEM_INFO: &[u8] = b"pill:vault-secret:v1";
const PK: usize = 32;
const NONCE: usize = 24;
const TAG: usize = 16;
const SALT: usize = 16;

/// What a read of an item locked by the Vault password is refused with:
/// what every such error begins with ([`is_vault_locked_err`]).
pub const VAULT_LOCKED: &str = "the vault is locked with a password";
/// Refused where one is on already.
pub const ALREADY_ON: &str = "a Vault password is on already";
/// Refused where none is on.
pub const NOT_ON: &str = "no Vault password is on";
/// Refused where the lock changed after the password was checked against it.
pub const LOCK_CHANGED: &str = "the Vault password changed meanwhile: try again";
/// Where the last lock's generation is kept in `meta`, past the lock itself:
/// a lock set anew never takes a number one before it had.
const GENERATION: &str = "vault_lock_gen";
/// The generation of the lock `backups/` was last brought up to
/// ([`Keys::vault_backups_refreshed`]), in `meta`.
const BACKUPS: &str = "vault_lock_backups";

/// Why `name` is not read now, and what a thread does about it.
pub fn vault_locked_err(name: &str) -> String {
    format!("{VAULT_LOCKED}: `{name}` is used only once the owner unlocks it for one use; raise an ask with a `vault_unlock` part naming it (a `spend` with `card` for a purchase)")
}

/// Whether a read was refused because the Vault password locks the item,
/// never because it is missing or damaged.
pub fn is_vault_locked_err(why: &str) -> bool {
    why.starts_with(VAULT_LOCKED)
}

/// The tables and the column the Vault password adds, made in
/// `Keys::make_schema`'s one transaction.
pub(super) fn make_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS vault_lock (\
            id INTEGER PRIMARY KEY CHECK (id = 1), vpk BLOB NOT NULL,\
            pw_wrapped BLOB NOT NULL, pw_salt BLOB NOT NULL,\
            argon_m INTEGER NOT NULL, argon_t INTEGER NOT NULL, argon_p INTEGER NOT NULL,\
            rk_wrapped BLOB NOT NULL, rk_salt BLOB NOT NULL,\
            enabled_at INTEGER NOT NULL, rotated_at INTEGER NOT NULL,\
            lock_gen INTEGER NOT NULL DEFAULT 1);\
         CREATE TABLE IF NOT EXISTS vault_notice_owed (key TEXT PRIMARY KEY, text TEXT NOT NULL);\
         CREATE TABLE IF NOT EXISTS vault_tries (\
            id INTEGER PRIMARY KEY CHECK (id = 1), wrong INTEGER NOT NULL, until INTEGER NOT NULL);",
    )?;
    for (table, column, start) in [("secret", "vault_sealed", 0), ("secret_intake_token", "attempts", 0), ("vault_lock", "lock_gen", 1)] {
        let has: bool = conn.prepare("SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2").and_then(|mut stmt| stmt.exists([table, column]))?;
        if !has {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} INTEGER NOT NULL DEFAULT {start};"))?;
        }
    }
    Ok(())
}

// ----------------------------------------------------------------- names

/// Which kept secrets' names are told where Settings' Vault is not unlocked
/// ([`Keys::names_told`]): with a Vault password on, those the hub's socket
/// lists (`secrets`), so never one it locks, nor one no longer kept, which it
/// may have locked. With none on, every name.
pub(crate) struct NamesTold(Option<HashSet<String>>);

impl NamesTold {
    /// Every name, for a reader who is told them all.
    pub(crate) const EVERY: NamesTold = NamesTold(None);

    /// No name at all, where which are locked cannot be asked.
    pub(crate) fn none() -> NamesTold {
        NamesTold(Some(HashSet::new()))
    }

    pub(crate) fn tells(&self, name: &str) -> bool {
        self.0.as_ref().is_none_or(|told| told.contains(name))
    }

    /// Leaves out of the workspace's row the policy of each secret whose name
    /// is not told: a policy says whose it is and what may use it besides.
    pub(crate) fn hold_policies(&self, workspace: &mut pill_proto::Workspace) {
        if self.0.is_none() {
            return;
        }
        workspace.vault_policies.retain(|policy| self.tells(&policy.secret));
    }

    /// [`Self::hold_policies`], of the row as JSON: with none left, as one
    /// that has none.
    pub(crate) fn hold_policies_in(&self, workspace: &mut serde_json::Value) {
        if self.0.is_none() {
            return;
        }
        let Some(fields) = workspace.as_object_mut() else { return };
        let Some(policies) = fields.get_mut("vault_policies").and_then(serde_json::Value::as_array_mut) else { return };
        policies.retain(|policy| policy["secret"].as_str().is_some_and(|name| self.tells(name)));
        if policies.is_empty() {
            fields.remove("vault_policies");
        }
    }

    /// Takes the name out of an event that a policy was set or let go, where
    /// it is not told, and says that it did (`locked`). The id of the command
    /// that did it goes too: whoever sent it chose it, and the hub's own once
    /// had the name in them, as events kept from then still do.
    pub(crate) fn hold_event(&self, event: &mut pill_proto::Event) {
        if self.0.is_none() {
            return;
        }
        if event.kind != pill_proto::EventKind::VaultPolicySet || event.detail["secret"].as_str().is_some_and(|name| self.tells(name)) {
            return;
        }
        if let Some(detail) = event.detail.as_object_mut() {
            detail.remove("secret");
            detail.insert("locked".into(), serde_json::json!(true));
        }
        if let pill_proto::Cause::Command { id } = &mut event.cause {
            *id = format!("locked:{}", event.seq);
        }
    }
}

// ------------------------------------------------------------------ keys

/// The vault's secret key: opens every item sealed to it. In memory only
/// while an unlock, a change or Settings needs it; wiped when dropped,
/// never printed.
pub struct VaultSecretKey(Zeroizing<[u8; 32]>);

impl std::fmt::Debug for VaultSecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultSecretKey(..)")
    }
}

impl VaultSecretKey {
    fn random() -> Result<VaultSecretKey, String> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        getrandom::fill(bytes.as_mut()).map_err(|err| format!("no randomness for the vault's key: {err}"))?;
        Ok(VaultSecretKey(bytes))
    }

    fn read(plain: Zeroizing<Vec<u8>>) -> Result<VaultSecretKey, String> {
        if plain.len() != 32 {
            return Err("the vault's key is not 32 bytes: refused".into());
        }
        let mut bytes = Zeroizing::new([0u8; 32]);
        bytes.copy_from_slice(&plain);
        Ok(VaultSecretKey(bytes))
    }

    fn secret(&self) -> StaticSecret {
        StaticSecret::from(*self.0)
    }

    pub(super) fn public(&self) -> [u8; 32] {
        PublicKey::from(&self.secret()).to_bytes()
    }
}

/// How hard a password is to guess at: Argon2id's memory in KiB, passes
/// and lanes, kept beside what they wrapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m: u32,
    pub t: u32,
    pub p: u32,
}

impl KdfParams {
    /// 64 MiB, three passes, one lane: what every hub uses.
    pub const PROD: KdfParams = KdfParams { m: 65_536, t: 3, p: 1 };
    /// The most a kept row may ask for, so a damaged one never takes the
    /// machine's memory.
    const MOST: KdfParams = KdfParams { m: 256 * 1024, t: 16, p: 8 };

    /// What a new password is kept with. This crate's own unit tests alone
    /// use a quick one; no build of the hub has it.
    fn for_new() -> KdfParams {
        #[cfg(test)]
        return KdfParams { m: 64, t: 1, p: 1 };
        #[cfg(not(test))]
        KdfParams::PROD
    }
}

/// Whether `password` may be a Vault password: 8 to 1,024 bytes, not
/// blank. Never cut: what is refused is refused whole.
pub fn password_ok(password: &str) -> Result<(), String> {
    if password.trim().is_empty() {
        return Err("a Vault password is not blank".into());
    }
    if password.len() < VAULT_PASSWORD_LEAST {
        return Err(format!("a Vault password is at least {VAULT_PASSWORD_LEAST} characters"));
    }
    if password.len() > VAULT_PASSWORD_MOST {
        return Err(format!("a Vault password is at most {VAULT_PASSWORD_MOST} bytes"));
    }
    Ok(())
}

/// The key a password makes under `salt`. Blocking, and heavy on purpose.
fn password_key(password: &str, salt: &[u8], kdf: KdfParams) -> Result<Kek, String> {
    let most = KdfParams::MOST;
    if kdf.m > most.m || kdf.t > most.t || kdf.p > most.p {
        return Err("the vault's lock asks for more than this hub gives: refused".into());
    }
    let params = Params::new(kdf.m, kdf.t, kdf.p, Some(32)).map_err(|err| format!("the vault's lock could not be read: {err}"))?;
    let mut memory = vec![Block::default(); params.block_count()];
    let mut out = Zeroizing::new([0u8; 32]);
    let made = Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into_with_memory(password.as_bytes(), salt, out.as_mut(), &mut memory);
    // What it worked in is written over before it goes back.
    memory.fill(Block::default());
    std::hint::black_box(&memory);
    made.map_err(|err| format!("the password could not be read: {err}"))?;
    Ok(Kek::from_bytes(*out))
}

/// The key a recovery key makes under `salt`: it is 256 random bits, so no
/// slow hash is needed.
fn recovery_wrap_key(recovery: &[u8; 32], salt: &[u8]) -> Result<Kek, String> {
    let mut out = Zeroizing::new([0u8; 32]);
    hkdf::Hkdf::<Sha256>::new(Some(salt), recovery).expand(RK_WRAP_INFO, out.as_mut()).map_err(|_| "the recovery key could not be read".to_owned())?;
    Ok(Kek::from_bytes(*out))
}

fn salt() -> Result<[u8; SALT], String> {
    let mut salt = [0u8; SALT];
    getrandom::fill(&mut salt).map_err(|err| format!("no randomness for a salt: {err}"))?;
    Ok(salt)
}

// ----------------------------------------------------------- recovery key

/// Crockford's base32: no I, L, O or U to misread.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// 256 bits, five to a character.
const RECOVERY_CHARS: usize = 52;

/// A recovery key as it is shown, once: `PRK1-` and thirteen groups of four.
fn recovery_said(key: &[u8; 32]) -> OneTimeSecret {
    let mut out = String::with_capacity(RECOVERY_PREFIX.len() + RECOVERY_CHARS + RECOVERY_CHARS / 4);
    out.push_str(RECOVERY_PREFIX);
    let (mut buffer, mut bits, mut written) = (0u32, 0u32, 0usize);
    let mut push = |out: &mut String, value: u32| {
        if written % 4 == 0 {
            out.push('-');
        }
        out.push(ALPHABET[(value & 31) as usize] as char);
        written += 1;
    };
    for byte in key {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            push(&mut out, buffer >> bits);
            buffer &= (1 << bits) - 1;
        }
    }
    if bits > 0 {
        push(&mut out, buffer << (5 - bits));
    }
    OneTimeSecret(out)
}

/// A recovery key read back as it is typed: any case, spaces and hyphens
/// left out, `O` as `0` and `I` or `L` as `1`. None for anything else.
fn recovery_read(text: &str) -> Option<Zeroizing<[u8; 32]>> {
    if text.len() > 512 {
        return None;
    }
    let bare: Zeroizing<String> = Zeroizing::new(text.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '\u{2010}'..='\u{2015}')).map(|c| c.to_ascii_uppercase()).collect());
    let body = bare.strip_prefix(RECOVERY_PREFIX)?;
    if body.chars().count() != RECOVERY_CHARS {
        return None;
    }
    let mut out = Zeroizing::new([0u8; 32]);
    let (mut buffer, mut bits, mut at) = (0u32, 0u32, 0usize);
    for c in body.chars() {
        let c = match c {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        let value = ALPHABET.iter().position(|a| *a as char == c)? as u32;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            *out.get_mut(at)? = (buffer >> bits) as u8;
            at += 1;
            buffer &= (1 << bits) - 1;
        }
    }
    // The last character's spare bits are zero, so one key reads one way.
    (at == 32 && buffer == 0).then_some(out)
}

// ------------------------------------------------------------------ items

fn item_aad(name: &str, version: u64, pads: bool) -> String {
    format!("pill:secret:{}:vault:{name}:{version}", if pads { "v3" } else { "v2" })
}

/// `plain` with its length before it and zeros after, to the next power of
/// two, or past [`PAD_DOUBLES`] the next multiple of it: what is sealed says
/// only which of those it is.
fn padded(plain: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    let len = u32::try_from(plain.len()).map_err(|_| "a value is too long to be sealed".to_owned())?;
    let whole = plain.len() + 4;
    let to = if whole <= PAD_DOUBLES { whole.next_power_of_two().max(PAD_LEAST) } else { whole.next_multiple_of(PAD_DOUBLES) };
    let mut out = Zeroizing::new(Vec::with_capacity(to));
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(plain);
    out.resize(to, 0);
    Ok(out)
}

/// What [`padded`] padded. None for anything it did not make.
fn unpadded(padded: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (len, rest) = padded.split_first_chunk::<4>()?;
    let (plain, zeros) = rest.split_at_checked(u32::from_be_bytes(*len) as usize)?;
    zeros.iter().all(|byte| *byte == 0).then(|| Zeroizing::new(plain.to_vec()))
}

fn item_key(shared: &[u8; 32], ephemeral: &[u8; 32], vpk: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, String> {
    let mut salt = [0u8; PK * 2];
    salt[..PK].copy_from_slice(ephemeral);
    salt[PK..].copy_from_slice(vpk);
    let mut key = Zeroizing::new([0u8; 32]);
    hkdf::Hkdf::<Sha256>::new(Some(&salt), shared).expand(ITEM_INFO, key.as_mut()).map_err(|_| "an item's key could not be made".to_owned())?;
    Ok(key)
}

/// Seals `plain` to the vault's public key, bound to its name and version.
pub(super) fn seal_item(vpk: &[u8; 32], plain: &[u8], name: &str, version: u64) -> Result<Vec<u8>, String> {
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(seed.as_mut()).map_err(|err| format!("no random bytes: {err}"))?;
    let ephemeral = StaticSecret::from(*seed);
    let public = PublicKey::from(&ephemeral).to_bytes();
    let shared = ephemeral.diffie_hellman(&PublicKey::from(*vpk));
    if !shared.was_contributory() {
        return Err("the vault's key is no key: nothing is sealed to it".into());
    }
    let key = item_key(shared.as_bytes(), &public, vpk)?;
    let mut nonce = [0u8; NONCE];
    getrandom::fill(&mut nonce).map_err(|err| format!("no random bytes: {err}"))?;
    let sealed = XChaCha20Poly1305::new((&*key).into())
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: &padded(plain)?, aad: item_aad(name, version, true).as_bytes() })
        .map_err(|_| "a value could not be sealed".to_owned())?;
    let mut out = Vec::with_capacity(VAULT_MAGIC.len() + PK + NONCE + sealed.len());
    out.extend_from_slice(VAULT_MAGIC);
    out.extend_from_slice(&public);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// `seal_item` as it was before what it seals was padded.
#[cfg(test)]
pub(super) fn seal_item_v1(vpk: &[u8; 32], plain: &[u8], name: &str, version: u64) -> Vec<u8> {
    let ephemeral = StaticSecret::from([7; 32]);
    let public = PublicKey::from(&ephemeral).to_bytes();
    let shared = ephemeral.diffie_hellman(&PublicKey::from(*vpk));
    let key = item_key(shared.as_bytes(), &public, vpk).unwrap();
    let aad = format!("pill:secret:v2:vault:{name}:{version}");
    let sealed = XChaCha20Poly1305::new((&*key).into()).encrypt(XNonce::from_slice(&[9; NONCE]), Payload { msg: plain, aad: aad.as_bytes() }).unwrap();
    [b"PVE1".as_slice(), &public, &[9; NONCE], &sealed].concat()
}

/// Opens an item sealed to the vault's key, under its own name and version.
pub(super) fn open_item(vsk: &VaultSecretKey, sealed: &[u8], name: &str, version: u64) -> Result<Zeroizing<Vec<u8>>, String> {
    let (rest, pads) = match (sealed.strip_prefix(VAULT_MAGIC.as_slice()), sealed.strip_prefix(VAULT_MAGIC_V1.as_slice())) {
        (Some(rest), _) => (rest, true),
        (None, Some(rest)) => (rest, false),
        (None, None) => return Err("it is not sealed to the vault's key".into()),
    };
    if rest.len() < PK + NONCE + TAG {
        return Err("it is not sealed to the vault's key".into());
    }
    let (public, rest) = rest.split_at(PK);
    let (nonce, body) = rest.split_at(NONCE);
    let public: [u8; 32] = public.try_into().map_err(|_| "it is not sealed to the vault's key".to_owned())?;
    let shared = vsk.secret().diffie_hellman(&PublicKey::from(public));
    if !shared.was_contributory() {
        return Err("it is sealed with no key: refused".into());
    }
    let key = item_key(shared.as_bytes(), &public, &vsk.public())?;
    // Which of the two it is is bound: a padded one read as one that is not
    // opens to no value.
    let plain = XChaCha20Poly1305::new((&*key).into())
        .decrypt(XNonce::from_slice(nonce), Payload { msg: body, aad: item_aad(name, version, pads).as_bytes() })
        .map(Zeroizing::new)
        .map_err(|_| "its sealed value does not open: another vault's, another row's value, or changed".to_owned())?;
    if pads {
        unpadded(&plain).ok_or_else(|| "its sealed value is not padded as one is: refused".into())
    } else {
        Ok(plain)
    }
}

// --------------------------------------------------------------- the lock

/// The lock as it is kept: nothing in it opens an item without the
/// password or the recovery key.
#[derive(Clone)]
pub struct LockRow {
    pub(super) vpk: [u8; 32],
    pw_wrapped: Vec<u8>,
    pw_salt: Vec<u8>,
    kdf: KdfParams,
    rk_wrapped: Vec<u8>,
    rk_salt: Vec<u8>,
    pub enabled_at: Millis,
    pub rotated_at: Millis,
    /// Which lock this is: one higher each time a password is set or
    /// changed. What a password opened holds only while it is still this
    /// one ([`Keys::while_lock_is`]). 0 for one not written yet.
    pub lock_gen: i64,
}

/// What locking the vault did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Locked {
    /// How many items were locked.
    pub migrated: u32,
    /// How many of the owner's items were left out: the hub signs in with
    /// them, so it reads them still.
    pub exempt: u32,
    pub lock_gen: i64,
}

/// What the owner shows to open the vault. Wiped when dropped, never
/// printed.
pub enum Proof {
    Password(Zeroizing<String>),
    Recovery(Zeroizing<String>),
}

impl std::fmt::Debug for Proof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Proof::Password(_) => "Password(..)",
            Proof::Recovery(_) => "Recovery(..)",
        })
    }
}

/// Why the vault did not open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenFailed {
    /// Not the password, or not the recovery key.
    Wrong,
    /// It could not be tried: never counted as a wrong one.
    Broken(String),
}

fn wrap_password(vsk: &VaultSecretKey, password: &str) -> Result<(Vec<u8>, [u8; SALT], KdfParams), String> {
    password_ok(password)?;
    let (salt, kdf) = (salt()?, KdfParams::for_new());
    Ok((password_key(password, &salt, kdf)?.seal(vsk.0.as_ref(), PW_WRAP_AAD)?, salt, kdf))
}

fn wrap_recovery(vsk: &VaultSecretKey) -> Result<(Vec<u8>, [u8; SALT], OneTimeSecret), String> {
    let mut key = Zeroizing::new([0u8; 32]);
    getrandom::fill(key.as_mut()).map_err(|err| format!("no randomness for a recovery key: {err}"))?;
    let salt = salt()?;
    Ok((recovery_wrap_key(&key, &salt)?.seal(vsk.0.as_ref(), RK_WRAP_AAD)?, salt, recovery_said(&key)))
}

impl LockRow {
    /// A new lock over a new vault key, with its secret key and the
    /// recovery key told once. Blocking (Argon2id).
    pub fn make(password: &str, now: Millis) -> Result<(LockRow, VaultSecretKey, OneTimeSecret), String> {
        password_ok(password)?;
        let vsk = VaultSecretKey::random()?;
        let (pw_wrapped, pw_salt, kdf) = wrap_password(&vsk, password)?;
        let (rk_wrapped, rk_salt, recovery) = wrap_recovery(&vsk)?;
        let row = LockRow { vpk: vsk.public(), pw_wrapped, pw_salt: pw_salt.to_vec(), kdf, rk_wrapped, rk_salt: rk_salt.to_vec(), enabled_at: now, rotated_at: now, lock_gen: 0 };
        Ok((row, vsk, recovery))
    }

    /// The vault's secret key, unwrapped with the password or the recovery
    /// key. Blocking (Argon2id, for a password).
    pub fn open(&self, proof: &Proof) -> Result<VaultSecretKey, OpenFailed> {
        let plain = match proof {
            Proof::Password(password) => {
                // One that could never have been set is wrong, untried.
                if password_ok(password).is_err() {
                    return Err(OpenFailed::Wrong);
                }
                password_key(password, &self.pw_salt, self.kdf).map_err(OpenFailed::Broken)?.open(&self.pw_wrapped, PW_WRAP_AAD)
            }
            Proof::Recovery(text) => {
                let key = recovery_read(text).ok_or(OpenFailed::Wrong)?;
                recovery_wrap_key(&key, &self.rk_salt).map_err(OpenFailed::Broken)?.open(&self.rk_wrapped, RK_WRAP_AAD)
            }
        }
        .map(Zeroizing::new)
        .map_err(|_| OpenFailed::Wrong)?;
        let vsk = VaultSecretKey::read(plain).map_err(OpenFailed::Broken)?;
        // The public key beside it is the one it makes: one put there by
        // hand would have new items sealed to someone else.
        if vsk.public() != self.vpk {
            return Err(OpenFailed::Broken("the vault's keys do not match: keys.db was changed by hand".into()));
        }
        Ok(vsk)
    }

    /// The vault wrapped under a new password. With a new recovery key asked
    /// for too, nothing that opened it before is to open it again: it gets a
    /// new key of its own, which [`Keys::vault_lock_change`] seals every item
    /// to, so an older copy of `keys.db` with an older password opens nothing
    /// kept since. Without, the key stays: the recovery key the owner holds
    /// wraps it, and is not here to wrap another. Blocking (Argon2id).
    pub fn rewrap(&self, vsk: &VaultSecretKey, password: &str, rotate_recovery: bool, now: Millis) -> Result<(LockRow, Option<OneTimeSecret>), String> {
        if rotate_recovery {
            let (row, _, recovery) = LockRow::make(password, now)?;
            return Ok((LockRow { enabled_at: self.enabled_at, ..row }, Some(recovery)));
        }
        let (pw_wrapped, pw_salt, kdf) = wrap_password(vsk, password)?;
        Ok((LockRow { pw_wrapped, pw_salt: pw_salt.to_vec(), kdf, rotated_at: now, ..self.clone() }, None))
    }

    /// Writes it as the lock there is now, under the next generation.
    fn write(&self, conn: &Connection) -> Result<i64, String> {
        let lock_gen = next_generation(conn)?;
        conn.execute(
            "INSERT INTO vault_lock (id, vpk, pw_wrapped, pw_salt, argon_m, argon_t, argon_p, rk_wrapped, rk_salt, enabled_at, rotated_at, lock_gen) \
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT(id) DO UPDATE SET vpk = excluded.vpk, pw_wrapped = excluded.pw_wrapped, pw_salt = excluded.pw_salt, argon_m = excluded.argon_m, \
             argon_t = excluded.argon_t, argon_p = excluded.argon_p, rk_wrapped = excluded.rk_wrapped, rk_salt = excluded.rk_salt, \
             enabled_at = excluded.enabled_at, rotated_at = excluded.rotated_at, lock_gen = excluded.lock_gen",
            params![self.vpk.as_slice(), self.pw_wrapped, self.pw_salt, self.kdf.m, self.kdf.t, self.kdf.p, self.rk_wrapped, self.rk_salt, self.enabled_at, self.rotated_at, lock_gen],
        )
        .map(|_| lock_gen)
        .map_err(|err| format!("keys.db: {err}"))
    }
}

/// The next lock's generation, kept as the last one given: above the lock
/// there is and above every one before it, let go since or not.
fn next_generation(conn: &Connection) -> Result<i64, String> {
    let failed = |err: rusqlite::Error| format!("keys.db: {err}");
    let last: i64 = conn
        .query_row("SELECT MAX(COALESCE((SELECT value FROM meta WHERE name = ?1), 0), COALESCE((SELECT lock_gen FROM vault_lock WHERE id = 1), 0))", [GENERATION], |row| row.get(0))
        .map_err(failed)?;
    let next = last + 1;
    conn.execute("INSERT INTO meta (name, value) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value = excluded.value", params![GENERATION, next]).map_err(failed)?;
    Ok(next)
}

/// The generation of the lock there is now. None when no password is on.
fn generation_of(conn: &impl super::Reads) -> Result<Option<i64>, String> {
    conn.query_row("SELECT lock_gen FROM vault_lock WHERE id = 1", [], |row| row.get(0)).optional().map_err(|err| format!("keys.db: {err}"))
}

/// Owes the owner a notice of what was done to the password (`how`), in the
/// same write as that: posted and let go after ([`Keys::vault_notices_owed`]),
/// however soon the one who asked, or the hub, is gone. Its key has the
/// time in it beside the lock's generation, which counts on from an older
/// one where `keys.db` was put back from a copy. Its words say when too, as
/// it may be told long after, and `then` after that.
fn owe_notice(conn: &Connection, how: &str, lock_gen: i64, now: Millis, text: &str, then: &str) -> Result<(), String> {
    let key = format!("{}{how}:{lock_gen}:{now}", pill_proto::VAULT_PASSWORD_NOTICE);
    conn.execute("INSERT OR REPLACE INTO vault_notice_owed (key, text) VALUES (?1, ?2)", [key, format!("{text}{}{then}", said_at(now))]).map(|_| ()).map_err(|err| format!("keys.db: {err}"))
}

/// What a notice that a recovery key was made ends with: a line that dropped
/// for good, a form closed or a hub started again may have shown it to nobody.
const NOT_SHOWN: &str = ". If you were not shown a recovery key, make a new one in Settings → Vault.";

/// When something was done, as a notice says it after its words.
fn said_at(at: Millis) -> String {
    chrono::DateTime::from_timestamp_millis(at).map(|at| at.format(" (%-d %B %Y, %H:%M UTC)").to_string()).unwrap_or_default()
}

/// Spends every open link that sets a first password: the lock it was made
/// for is not the one there is any more.
fn burn_setup_links(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM secret_intake_token WHERE CASE WHEN json_valid(spec) THEN json_extract(spec, '$.mode') END = 'vault_password_setup'", []).map(|_| ()).map_err(|err| format!("keys.db: {err}"))
}

/// The vault's public key, when a password is on.
pub(super) fn vpk_of(conn: &impl super::Reads) -> Result<Option<[u8; 32]>, String> {
    let row: Option<Vec<u8>> = conn.query_row("SELECT vpk FROM vault_lock WHERE id = 1", [], |row| row.get(0)).optional().map_err(|err| format!("keys.db: {err}"))?;
    row.map(|bytes| bytes.try_into().map_err(|_| "keys.db: the vault's public key is not 32 bytes: refused".to_owned())).transpose()
}

/// Whether the secret under `name`, holding `value`, is one the hub keeps
/// for itself (`way_in::hub_keeps`, read inside a transaction): never
/// locked by the Vault password.
pub(super) fn hub_keeps_in(conn: &Connection, name: &str, value: &str) -> Result<bool, String> {
    if crate::way_in::hub_reserved_name(name) || crate::signed_in::Held::is_held(value) {
        return Ok(true);
    }
    conn.query_row("SELECT 1 FROM hub_secret WHERE name = ?1", [name], |_| Ok(())).optional().map(|row| row.is_some()).map_err(|err| format!("keys.db: {err}"))
}

/// Whether the owner named a secret what the hub now keeps for a job's
/// leases (`lease:`, NI-W4), in any case. The hub never keeps one there
/// itself, so any that is was kept before the name was reserved: nothing
/// uses it any more, and it is left out of the lock, and counted so.
pub(crate) fn named_as_a_lease(name: &str) -> bool {
    let prefix = crate::integrations::vault_lease::JOB_LEASE_PREFIX;
    name.trim().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

impl Keys {
    /// Whether a Vault password is on. A file that cannot be read is taken
    /// as locked (fail closed).
    pub fn vault_lock_on(&self) -> bool {
        !matches!(vpk_of(&self.conn()), Ok(None))
    }

    /// The lock as it is kept, when a password is on.
    pub(crate) fn vault_lock_row(&self) -> Result<Option<LockRow>, String> {
        self.conn()
            .query_row("SELECT vpk, pw_wrapped, pw_salt, argon_m, argon_t, argon_p, rk_wrapped, rk_salt, enabled_at, rotated_at, lock_gen FROM vault_lock WHERE id = 1", [], |row| {
                let vpk: Vec<u8> = row.get(0)?;
                Ok((
                    vpk,
                    LockRow {
                        vpk: [0; 32],
                        pw_wrapped: row.get(1)?,
                        pw_salt: row.get(2)?,
                        kdf: KdfParams { m: row.get(3)?, t: row.get(4)?, p: row.get(5)? },
                        rk_wrapped: row.get(6)?,
                        rk_salt: row.get(7)?,
                        enabled_at: row.get(8)?,
                        rotated_at: row.get(9)?,
                        lock_gen: row.get(10)?,
                    },
                ))
            })
            .optional()
            .map_err(|err| format!("keys.db: {err}"))?
            .map(|(vpk, row)| Ok(LockRow { vpk: vpk.try_into().map_err(|_| "keys.db: the vault's public key is not 32 bytes: refused".to_owned())?, ..row }))
            .transpose()
    }

    /// Runs `work` only while the lock is still generation `lock_gen`, with
    /// no change of it, nor of any secret, between the two: a password
    /// changed or turned off holds the same file, and ends every unlock
    /// before it lets go. None when it is another lock now, or none.
    pub(crate) fn while_lock_is<T>(&self, lock_gen: i64, work: impl FnOnce() -> T) -> Option<T> {
        let conn = self.conn();
        matches!(generation_of(&conn), Ok(Some(now)) if now == lock_gen).then(work)
    }

    /// Runs `work` with the lock's generation and the version `name` is kept
    /// at, neither changing meanwhile. None where either is not there.
    pub(crate) fn with_kept_version<T>(&self, name: &str, work: impl FnOnce(i64, u64) -> T) -> Option<T> {
        let conn = self.conn();
        let lock_gen = generation_of(&conn).ok().flatten()?;
        let version: i64 = conn.query_row("SELECT version FROM secret WHERE name = ?1", [name], |row| row.get(0)).optional().ok().flatten()?;
        Some(work(lock_gen, version as u64))
    }

    /// The names of every item the Vault password locks.
    pub(crate) fn vault_sealed_names(&self) -> HashSet<String> {
        let conn = self.conn();
        let Ok(mut stmt) = conn.prepare("SELECT name FROM secret WHERE vault_sealed != 0") else { return HashSet::new() };
        let rows = stmt.query_map([], |row| row.get::<_, String>(0));
        rows.map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Which kept secrets' names are told to whoever has not unlocked
    /// Settings' Vault.
    pub(crate) fn names_told(&self) -> NamesTold {
        // Whether one is on and which it locks, read as they are at one time.
        let conn = self.conn();
        if matches!(vpk_of(&conn), Ok(None)) {
            return NamesTold::EVERY;
        }
        let told = || -> rusqlite::Result<HashSet<String>> { conn.prepare("SELECT name FROM secret WHERE vault_sealed = 0")?.query_map([], |row| row.get(0))?.collect() };
        // Not read: none is told.
        let mut told = told().unwrap_or_default();
        told.retain(|name| !crate::way_in::never_listed(name) && !crate::way_in::staged_setup_secret(name));
        NamesTold(Some(told))
    }

    /// Whether the secret kept under `name` is locked by the Vault password.
    /// False too where that was not read: never what lets one be written over,
    /// let go or told of ([`Keys::try_vault_sealed`], [`Keys::names_told`]).
    pub(crate) fn vault_sealed(&self, name: &str) -> bool {
        self.try_vault_sealed(name).unwrap_or(false)
    }

    /// [`Keys::vault_sealed`], or why it could not be read.
    pub(crate) fn try_vault_sealed(&self, name: &str) -> Result<bool, String> {
        let sealed = self.conn().query_row("SELECT vault_sealed FROM secret WHERE name = ?1", [name], |row| row.get::<_, i64>(0)).optional().map_err(super::read_err)?;
        Ok(sealed.is_some_and(|sealed| sealed != 0))
    }

    /// `value` sealed as a vault item's new version is kept, and whether
    /// under the vault's key: with a password on, every item but the hub's
    /// own. One kept outside the lock already is written over as it is kept
    /// only while a row of the record signs in with it (`infra`, the names
    /// they do; none given: it is taken for one, and [`Keys::vault_lock_strays`]
    /// locks it later if it is not).
    pub(super) fn sealed_for_vault(&self, conn: &Connection, name: &str, version: u64, value: &str, infra: Option<&HashSet<String>>) -> Result<(Vec<u8>, bool), String> {
        let locked = match vpk_of(conn)? {
            Some(vpk) if !hub_keeps_in(conn, name, value)? => {
                let kept: Option<i64> = conn.query_row("SELECT vault_sealed FROM secret WHERE name = ?1", [name], |row| row.get(0)).optional().map_err(|err| format!("keys.db: {err}"))?;
                let outside = kept == Some(0) && infra.is_none_or(|infra| infra.contains(name));
                if kept == Some(0) && !outside {
                    backups_behind(conn)?;
                }
                (!outside).then_some(vpk)
            }
            _ => None,
        };
        let aad = seal::secret_aad(name, version);
        match locked {
            Some(vpk) => Ok((self.kek.seal(&seal_item(&vpk, value.as_bytes(), name, version)?, &aad)?, true)),
            None => Ok((self.kek.seal(value.as_bytes(), &aad)?, false)),
        }
    }

    /// A vault item opened with the vault's key, whatever it is sealed
    /// under: for one unlock, and Settings while it is unlocked. None when
    /// none is kept. Locked to `vsk` ([`vault_locked_err`]) where the vault
    /// has another key now: one changed while its holder waited opens nothing
    /// any more, and is never taken for an item that is damaged or gone.
    pub(crate) fn open_vault_secret(&self, name: &str, vsk: &VaultSecretKey) -> Result<Option<(Zeroizing<String>, u64)>, String> {
        let row = self
            .conn()
            .query_row("SELECT value, version, vault_sealed, (SELECT vpk FROM vault_lock WHERE id = 1) FROM secret WHERE name = ?1", [name], |row| {
                Ok((sealed_of(row.get_ref(0)?, &format!("secret `{name}`")), row.get::<_, i64>(1)? as u64, row.get::<_, i64>(2)? != 0, row.get::<_, Option<Vec<u8>>>(3)?))
            })
            .optional()
            .map_err(|err| format!("{}: {err}", super::UNREAD))?;
        let Some((sealed, version, locked, vpk)) = row else { return Ok(None) };
        if locked && vpk.is_some_and(|vpk| vpk != vsk.public()) {
            return Err(vault_locked_err(name));
        }
        let sealed = sealed.map_err(|err| format!("keys.db: {err}"))?;
        self.opened(&sealed, name, version, locked.then_some(vsk)).map(|value| Some((value, version)))
    }

    pub(super) fn opened(&self, sealed: &[u8], name: &str, version: u64, vsk: Option<&VaultSecretKey>) -> Result<Zeroizing<String>, String> {
        let failed = |err: String| format!("keys.db: secret `{name}`: {err}");
        let mut plain = Zeroizing::new(self.kek.open(sealed, &seal::secret_aad(name, version)).map_err(failed)?);
        if let Some(vsk) = vsk {
            plain = open_item(vsk, &plain, name, version).map_err(failed)?;
        }
        let bytes = std::mem::take(&mut *plain);
        String::from_utf8(bytes).map(Zeroizing::new).map_err(|err| {
            drop(Zeroizing::new(err.into_bytes()));
            format!("keys.db: secret `{name}` is not text")
        })
    }

    /// Turns the Vault password on: every vault item sealed to the vault's
    /// key, in one write with the lock itself, or nothing at all. `infra`:
    /// the names rows of the record sign in with, left as they are and
    /// counted. `from`: where it was set, which the owner is told. Refused
    /// where one is on already.
    pub(crate) fn vault_lock_enable(&self, lock: &LockRow, infra: &HashSet<String>, from: TypedIn) -> Result<Locked, String> {
        let mut conn = self.conn_to_write()?;
        // What an item was sealed as before is written over where it lay,
        // never left in the file's free pages.
        let _ = conn.pragma_update(None, "secure_delete", "ON");
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|err| format!("keys.db: {err}"))?;
        if vpk_of(&tx)?.is_some() {
            return Err(ALREADY_ON.into());
        }
        // An earlier version still sealed to a vault's key, with no password
        // on: a hub from before they were kept turned that one off, and left
        // it. Its key is gone, so nothing opens it, and it would stop this
        // password from ever being turned off (AVW-1).
        let lost = super::authored::drop_locked_history(&tx)?;
        if lost > 0 {
            eprintln!("pill-hub: {lost} earlier versions of agents' secrets were sealed to a Vault password that is gone, and were let go");
        }
        let (names, exempt, _) = self.lock_rows(&tx, &lock.vpk, infra, None)?;
        let lock_gen = lock.write(&tx)?;
        burn_setup_links(&tx)?;
        owe_notice(&tx, "on", lock_gen, lock.enabled_at, &format!("The Vault password was set {}", from.said()), NOT_SHOWN)?;
        tx.commit().map_err(|err| format!("keys.db: {err}"))?;
        self.unlocks.clear();
        scrub(&conn);
        refresh_backups_or_say(&conn);
        drop(conn);
        // What runs with one's value (a routine's watcher) stops at once.
        for name in &names {
            self.secret_changed(name);
        }
        Ok(Locked { migrated: names.len() as u32, exempt, lock_gen })
    }

    /// Seals each vault item not locked yet to `vpk`, at its same version:
    /// all of them, or only those last set before `before`. Their names, and
    /// how many of the owner's own were left out: as `infra`, or by a name
    /// reserved since ([`named_as_a_lease`]). Last, how many earlier versions
    /// were sealed.
    fn lock_rows(&self, tx: &Connection, vpk: &[u8; 32], infra: &HashSet<String>, before: Option<Millis>) -> Result<(Vec<String>, u32, u32), String> {
        let rows: Vec<(String, Result<Vec<u8>, String>, u64)> = {
            let mut stmt = tx.prepare("SELECT name, value, version FROM secret WHERE vault_sealed = 0 AND (?1 IS NULL OR set_at < ?1) ORDER BY name").map_err(|err| format!("keys.db: {err}"))?;
            let rows = stmt
                .query_map([before], |row| {
                    let name: String = row.get(0)?;
                    let sealed = sealed_of(row.get_ref(1)?, &format!("secret `{name}`"));
                    Ok((name, sealed, row.get::<_, i64>(2)? as u64))
                })
                .map_err(|err| format!("keys.db: {err}"))?;
            rows.collect::<Result<_, _>>().map_err(|err| format!("keys.db: {err}"))?
        };
        let mut locked = Vec::new();
        let mut exempt = 0;
        for (name, sealed, version) in rows {
            if named_as_a_lease(&name) {
                exempt += 1;
                continue;
            }
            if crate::way_in::hub_reserved_name(&name) {
                continue;
            }
            // Each minute's look for strays opens none of those still signed
            // in with. (As the password is set each is opened: one that holds
            // a sign-in is not counted as left out.)
            if before.is_some() && infra.contains(name.as_str()) {
                continue;
            }
            let value = self.opened(&sealed.map_err(|err| format!("keys.db: {err}"))?, &name, version, None)?;
            if hub_keeps_in(tx, &name, &value)? {
                continue;
            }
            if infra.contains(name.as_str()) {
                exempt += 1;
                continue;
            }
            let inner = seal_item(vpk, value.as_bytes(), &name, version)?;
            let outer = self.kek.seal(&inner, &seal::secret_aad(&name, version))?;
            let changed = tx.execute("UPDATE secret SET value = ?1, vault_sealed = 1 WHERE name = ?2 AND version = ?3", params![outer, name, version as i64]).map_err(|err| format!("keys.db: {err}"))?;
            if changed != 1 {
                return Err(format!("keys.db: secret `{name}` changed while it was locked"));
            }
            // Told from its value while it was open: no sign-in.
            Self::note_held(tx, &name, &value)?;
            locked.push(name);
        }
        // Every earlier version of a locked item is locked with it (AVW-1).
        let earlier = self.lock_history(tx, vpk, None)?;
        Ok((locked, exempt, earlier))
    }

    /// Locks the vault items kept outside the lock with nothing of the
    /// hub's needing them any more (a channel removed, its key left), set
    /// before `before`: sealing needs no password. How many.
    pub(crate) fn vault_lock_strays(&self, infra: &HashSet<String>, before: Millis) -> Result<u32, String> {
        let mut conn = self.conn_to_write()?;
        let _ = conn.pragma_update(None, "secure_delete", "ON");
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|err| format!("keys.db: {err}"))?;
        let Some(vpk) = vpk_of(&tx)? else { return Ok(0) };
        let (names, _, earlier) = self.lock_rows(&tx, &vpk, infra, Some(before))?;
        if !names.is_empty() || earlier > 0 {
            backups_behind(&tx)?;
        }
        tx.commit().map_err(|err| format!("keys.db: {err}"))?;
        if !names.is_empty() || earlier > 0 {
            scrub(&conn);
        }
        drop(conn);
        // The same value at the same version: an unlock of it stands.
        for name in &names {
            self.secret_told(name);
        }
        Ok(names.len() as u32)
    }

    /// Writes the lock rewrapped ([`LockRow::rewrap`]) over the one it was
    /// made from, every item sealed anew where the vault's key is another
    /// (`vsk`: the one before, which opens them), and ends every unlock in
    /// the same step. Refused when that one changed, or went, meanwhile, or
    /// `vsk` is not the key the file locks to now: nothing is sealed anew
    /// before both are known.
    pub(crate) fn vault_lock_change(&self, was: &LockRow, next: &LockRow, vsk: &VaultSecretKey) -> Result<i64, String> {
        let mut conn = self.conn_to_write()?;
        let _ = conn.pragma_update(None, "secure_delete", "ON");
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|err| format!("keys.db: {err}"))?;
        if generation_of(&tx)? != Some(was.lock_gen) || vpk_of(&tx)? != Some(vsk.public()) || was.vpk != vsk.public() {
            return Err(LOCK_CHANGED.into());
        }
        if next.vpk != was.vpk {
            for (name, sealed, version) in sealed_rows(&tx)? {
                let value = self.opened(&sealed, &name, version, Some(vsk))?;
                let outer = self.kek.seal(&seal_item(&next.vpk, value.as_bytes(), &name, version)?, &seal::secret_aad(&name, version))?;
                tx.execute("UPDATE secret SET value = ?1 WHERE name = ?2 AND version = ?3", params![outer, name, version as i64]).map_err(|err| format!("keys.db: {err}"))?;
            }
            // And every earlier version of them (AVW-1).
            self.rekey_history(&tx, vsk, Some(&next.vpk))?;
        }
        let lock_gen = next.write(&tx)?;
        burn_setup_links(&tx)?;
        let (what, then) = if was.rk_wrapped == next.rk_wrapped { ("The Vault password was", "") } else { ("The Vault password and its recovery key were", NOT_SHOWN) };
        owe_notice(&tx, "changed", lock_gen, next.rotated_at, &format!("{what} changed {}", TypedIn::App.said()), then)?;
        tx.commit().map_err(|err| format!("keys.db: {err}"))?;
        self.unlocks.clear();
        // The wrap before, which the old password still opens, goes too.
        scrub(&conn);
        refresh_backups_or_say(&conn);
        Ok(lock_gen)
    }

    /// Brings `backups/` up to the lock there is, where it was not yet: one
    /// set or changed whose backups could not be written then, or before this
    /// hub did so at all. Whether there was anything to do.
    pub(crate) fn vault_backups_refreshed(&self) -> Result<bool, String> {
        let conn = self.conn_to_write()?;
        refresh_backups(&conn)
    }

    /// Turns the Vault password off: every item back under the master key
    /// alone, in one write with the lock let go, or nothing at all, and
    /// every unlock ended. How many were unlocked. `was`: the lock its key
    /// was opened from, refused when it is another now.
    pub(crate) fn vault_lock_disable(&self, was: &LockRow, vsk: &VaultSecretKey, now: Millis) -> Result<u32, String> {
        let mut conn = self.conn_to_write()?;
        let _ = conn.pragma_update(None, "secure_delete", "ON");
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|err| format!("keys.db: {err}"))?;
        match (generation_of(&tx)?, vpk_of(&tx)?) {
            (Some(now), Some(vpk)) if now == was.lock_gen && vpk == vsk.public() => {}
            (None, _) => return Err(NOT_ON.into()),
            _ => return Err(LOCK_CHANGED.into()),
        }
        let rows = sealed_rows(&tx)?;
        let mut names = Vec::with_capacity(rows.len());
        for (name, sealed, version) in rows {
            let value = self.opened(&sealed, &name, version, Some(vsk))?;
            let outer = self.kek.seal(value.as_bytes(), &seal::secret_aad(&name, version))?;
            tx.execute("UPDATE secret SET value = ?1, vault_sealed = 0 WHERE name = ?2 AND version = ?3", params![outer, name, version as i64]).map_err(|err| format!("keys.db: {err}"))?;
            names.push(name);
        }
        self.rekey_history(&tx, vsk, None)?;
        tx.execute("DELETE FROM vault_lock", []).map_err(|err| format!("keys.db: {err}"))?;
        burn_setup_links(&tx)?;
        sweep_fresh(&tx);
        owe_notice(&tx, "off", was.lock_gen, now, &format!("The Vault password was turned off {}", TypedIn::App.said()), "")?;
        tx.commit().map_err(|err| format!("keys.db: {err}"))?;
        self.unlocks.clear();
        scrub(&conn);
        drop(conn);
        for name in &names {
            self.secret_changed(name);
        }
        Ok(names.len() as u32)
    }

    /// Leaves nothing in the file of values just written over ([`scrub`]).
    /// Whether nothing is left: not while another program reads the file. Once
    /// one was waited for in vain, the next tries wait for it no more, and
    /// write nothing anew until it has ended.
    pub(crate) fn written_over_scrubbed(&self) -> Result<bool, String> {
        let conn = self.conn_to_write()?;
        Ok(self.scrubbed_on(&conn))
    }

    /// [`Keys::written_over_scrubbed`], on the connection the caller holds.
    pub(super) fn scrubbed_on(&self, conn: &Connection) -> bool {
        if self.scrub_owed.load(Ordering::SeqCst) && !journal_empties_now(conn) {
            return false;
        }
        let done = scrub(conn);
        self.scrub_owed.store(!done, Ordering::SeqCst);
        if done {
            super::let_go::note_scrubbed(conn);
            super::synced::note_none_left(conn);
        }
        done
    }

    /// The notices of the password still owed the owner (each its key and
    /// its words), oldest first.
    pub(crate) fn vault_notices_owed(&self) -> Result<Vec<(String, String)>, String> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT key, text FROM vault_notice_owed ORDER BY rowid").map_err(|err| format!("keys.db: {err}"))?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).map_err(|err| format!("keys.db: {err}"))?;
        rows.collect::<Result<_, _>>().map_err(|err| format!("keys.db: {err}"))
    }

    /// The notice owed under `key` is owed no more: the record has it, or
    /// never will.
    pub(crate) fn vault_notice_settled(&self, key: &str) -> Result<(), String> {
        self.conn_to_write()?.execute("DELETE FROM vault_notice_owed WHERE key = ?1", [key]).map(|_| ()).map_err(|err| format!("keys.db: {err}"))
    }

    /// A notice owed under `key`, as a change owes one.
    #[cfg(test)]
    pub(crate) fn owe_vault_notice(&self, key: &str, text: &str) {
        self.file().execute("INSERT INTO vault_notice_owed (key, text) VALUES (?1, ?2)", [key, text]).unwrap();
    }

    /// The next lock numbered from the first again, as in a `keys.db` put
    /// back from a copy made before any.
    #[cfg(test)]
    pub(crate) fn forget_vault_generations(&self) {
        self.file().execute("DELETE FROM meta WHERE name = ?1", [GENERATION]).unwrap();
    }

    /// As a hub from before the backups were brought up to a lock left it.
    #[cfg(test)]
    pub(crate) fn forget_vault_backups(&self) {
        self.file().execute("DELETE FROM meta WHERE name = ?1", [BACKUPS]).unwrap();
    }

    #[cfg(test)]
    pub(crate) fn data_folder(&self) -> std::path::PathBuf {
        std::path::Path::new(self.file().path().unwrap()).parent().unwrap().to_path_buf()
    }

    /// How many wrong passwords in a row are counted.
    #[cfg(test)]
    pub(crate) fn vault_tries(&self) -> u32 {
        self.conn().query_row("SELECT wrong FROM vault_tries WHERE id = 1", [], |row| row.get(0)).optional().unwrap().unwrap_or(0)
    }

    /// The value under `name` as it is kept, sealed. None when none is.
    #[cfg(test)]
    pub(crate) fn sealed_row(&self, name: &str) -> Option<Vec<u8>> {
        self.conn().query_row("SELECT value FROM secret WHERE name = ?1", [name], |row| row.get(0)).optional().unwrap()
    }

    /// Counts one try of the Vault password (or its recovery key) as wrong
    /// before it is checked, wherever it was typed: one the hub stops in the
    /// middle of is counted too, and the count outlives the hub. Answers what
    /// was counted before it, for [`Keys::vault_tries_are`]; or how long to
    /// wait, nothing counted. Tries are made one at a time
    /// ([`crate::vault_unlock`]).
    pub(crate) fn vault_try(&self, now: Millis) -> Result<Result<Tries, Millis>, String> {
        let failed = |err: rusqlite::Error| format!("keys.db: {err}");
        let mut conn = self.conn_to_write()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(failed)?;
        let was = tx.query_row("SELECT wrong, until FROM vault_tries WHERE id = 1", [], |row| Ok(Tries { wrong: row.get(0)?, until: row.get(1)? })).optional().map_err(failed)?.unwrap_or_default();
        let (kept, answer) = match was.wait(now) {
            // Set by a clock since put back: one wait from now, no longer.
            Some(left) if left > WAIT_MOST_MS => (Tries { until: now + WAIT_MOST_MS, ..was }, Err(WAIT_MOST_MS)),
            Some(left) => return Ok(Err(left)),
            None => (was.wrong_again(now), Ok(was)),
        };
        write_tries(&tx, kept)?;
        tx.commit().map_err(failed)?;
        Ok(answer)
    }

    /// Sets the count: none once a password was right, or what it was before
    /// a try that was never checked.
    pub(crate) fn vault_tries_are(&self, was: Tries) -> Result<(), String> {
        let conn = self.conn_to_write()?;
        write_tries(&conn, was)
    }

    /// Counts one try of an unlock link's token before its password is
    /// checked, in one write: two tries at once never share a count. How
    /// many are left after it; none when all are spent, or it lapsed.
    pub(crate) fn intake_try(&self, digest: &str, most: u32, now: Millis) -> Result<Option<u32>, String> {
        let conn = self.conn_to_write()?;
        let counted = conn
            .execute("UPDATE secret_intake_token SET attempts = attempts + 1 WHERE digest = ?1 AND expires_at > ?2 AND attempts < ?3", params![digest, now, most])
            .map_err(|err| err.to_string())?;
        if counted != 1 {
            return Ok(None);
        }
        conn.query_row("SELECT attempts FROM secret_intake_token WHERE digest = ?1", [digest], |row| row.get::<_, u32>(0)).optional().map(|n| n.map(|n| most.saturating_sub(n))).map_err(|err| err.to_string())
    }

    /// A try given back: its password was never checked.
    pub(crate) fn intake_try_back(&self, digest: &str) {
        let _ = self.conn_to_write().map(|conn| conn.execute("UPDATE secret_intake_token SET attempts = attempts - 1 WHERE digest = ?1 AND attempts > 0", [digest]));
    }

    /// How many tries an unlock link's token has had: none when it is kept no
    /// more, and an error, never "no tries yet", where it could not be read.
    pub(crate) fn intake_tries(&self, digest: &str) -> Result<Option<u32>, String> {
        self.conn().query_row("SELECT attempts FROM secret_intake_token WHERE digest = ?1", [digest], |row| row.get(0)).optional().map_err(|err| format!("keys.db: {err}"))
    }
}

/// Wrong passwords in a row, and until when the next waits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tries {
    pub wrong: u32,
    pub until: Millis,
}

impl Tries {
    /// How long the next try waits, if it does.
    fn wait(self, now: Millis) -> Option<Millis> {
        Some(self.until.saturating_sub(now)).filter(|left| *left > 0)
    }

    /// One more wrong one at `now`: after [`FREE_TRIES`] in a row each next
    /// one waits, twice as long each time, to [`WAIT_MOST_MS`].
    fn wrong_again(self, now: Millis) -> Tries {
        let wrong = self.wrong.saturating_add(1);
        let until = if wrong >= FREE_TRIES { now + (1_000i64 << (wrong - FREE_TRIES).min(5)).min(WAIT_MOST_MS) } else { self.until };
        Tries { wrong, until }
    }
}

fn write_tries(conn: &Connection, tries: Tries) -> Result<(), String> {
    conn.execute("INSERT INTO vault_tries (id, wrong, until) VALUES (1, ?1, ?2) ON CONFLICT(id) DO UPDATE SET wrong = excluded.wrong, until = excluded.until", params![tries.wrong, tries.until])
        .map(|_| ())
        .map_err(|err| format!("keys.db: {err}"))
}

/// Every item the Vault password locks, as it is kept: its name, its sealed
/// value and its version.
fn sealed_rows(conn: &Connection) -> Result<Vec<(String, Vec<u8>, u64)>, String> {
    let failed = |err: rusqlite::Error| format!("keys.db: {err}");
    let mut stmt = conn.prepare("SELECT name, value, version FROM secret WHERE vault_sealed = 1 ORDER BY name").map_err(failed)?;
    let rows = stmt
        .query_map([], |row| {
            let name: String = row.get(0)?;
            let sealed = sealed_of(row.get_ref(1)?, &format!("secret `{name}`"));
            Ok((name, sealed, row.get::<_, i64>(2)? as u64))
        })
        .map_err(failed)?;
    rows.map(|row| {
        let (name, sealed, version) = row.map_err(failed)?;
        Ok((name, sealed.map_err(|err| format!("keys.db: {err}"))?, version))
    })
    .collect()
}

/// Notes that `backups/` holds an item as it was before it was locked, so
/// the next look ([`refresh_backups`]) brings it up to the lock again.
pub(super) fn backups_behind(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM meta WHERE name = ?1", [BACKUPS]).map(|_| ()).map_err(|err| format!("keys.db: {err}"))
}

/// The folder `keys.db` is in.
pub(super) fn folder_of(conn: &Connection) -> Option<&std::path::Path> {
    conn.path().map(std::path::Path::new).and_then(std::path::Path::parent)
}

/// What the whole copy [`refresh_backups`] makes is named, before random hex.
const FRESH: &str = ".keys.db.fresh-";

/// Deletes the copies a hub stopped in the middle of [`refresh_backups`]
/// left. The caller holds the file, so none is being made.
fn sweep_fresh(conn: &Connection) {
    let Some(entries) = folder_of(conn).and_then(|data| std::fs::read_dir(data).ok()) else { return };
    for entry in entries.flatten().filter(|entry| entry.file_name().to_str().is_some_and(|name| name.starts_with(FRESH))) {
        if let Err(err) = std::fs::remove_file(entry.path()) {
            eprintln!("pill-hub: {} could not be deleted: {err}", entry.path().display());
        }
    }
}

/// [`refresh_backups`] right after the lock was written: the change stands
/// whatever becomes of it, and the tick tries it again.
fn refresh_backups_or_say(conn: &Connection) {
    if let Err(why) = refresh_backups(conn) {
        eprintln!("pill-hub: the backups made before the Vault password was set or changed still hold what it replaced; it is tried again: {why}");
    }
}

/// Leaves nothing in `<data>/backups` that is sealed as it was before the
/// lock there is ([`pill_watchdog::refresh_key_backups`]), once for each
/// lock. A snapshot a rollback may put back is given this `keys.db` as it is
/// now. Whether there was anything to do: none while no password is on.
fn refresh_backups(conn: &Connection) -> Result<bool, String> {
    let failed = |err: rusqlite::Error| format!("keys.db: {err}");
    let Some(lock_gen) = generation_of(conn)? else { return Ok(false) };
    sweep_fresh(conn);
    let done: Option<i64> = conn.query_row("SELECT value FROM meta WHERE name = ?1", [BACKUPS], |row| row.get(0)).optional().map_err(failed)?;
    if done == Some(lock_gen) {
        return Ok(false);
    }
    let Some(data) = folder_of(conn) else { return Ok(false) };
    if data.join("backups").is_dir() {
        // One whole file, with no log: made private before SQLite writes it,
        // which it does into an empty one that is there.
        let fresh = data.join(format!("{FRESH}{}", super::random_hex(8)?));
        let copied = super::private_file(&fresh)
            // Let go first: on Windows it is shared with nobody while open.
            .map(drop)
            .and_then(|()| conn.execute("VACUUM INTO ?1", [fresh.to_string_lossy()]).map_err(failed))
            .and_then(|_| pill_watchdog::refresh_key_backups(data, &fresh).map_err(|err| err.to_string()));
        let _ = std::fs::remove_file(&fresh);
        copied?;
    }
    conn.execute("INSERT INTO meta (name, value) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value = excluded.value", params![BACKUPS, lock_gen]).map_err(failed)?;
    Ok(true)
}

/// Writes the file anew without its free pages, and empties its journal, so
/// no earlier seal of an item is left in either. Best effort: the change
/// itself is kept already. Whether both were done.
fn scrub(conn: &Connection) -> bool {
    match conn.execute_batch("VACUUM").and_then(|()| journal_emptied(conn)) {
        Ok(true) => true,
        Ok(false) => {
            eprintln!("pill-hub: keys.db is read by another program: its journal is emptied once that ends");
            false
        }
        Err(err) => {
            eprintln!("pill-hub: keys.db could not be written anew, so what was sealed before may stay in its free pages a while: {err}");
            false
        }
    }
}

/// Empties the file's journal. Whether it did: not while another program reads
/// it, which is waited for as long as any lock is.
fn journal_emptied(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get::<_, i64>(0)).map(|busy| busy == 0)
}

/// [`journal_emptied`], waiting for no one.
fn journal_empties_now(conn: &Connection) -> bool {
    let waits = conn.query_row("PRAGMA busy_timeout", [], |row| row.get::<_, u32>(0)).unwrap_or(5_000);
    let _ = conn.busy_timeout(std::time::Duration::ZERO);
    let emptied = journal_emptied(conn).unwrap_or(false);
    let _ = conn.busy_timeout(std::time::Duration::from_millis(waits.into()));
    emptied
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Typed;
    use pill_proto::vault::SecretKind;

    const PASSWORD: &str = "correct horse battery";

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-vault-lock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn opened(dir: &std::path::Path) -> Keys {
        Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::from_hex(&"01".repeat(32)).unwrap()).unwrap()
    }

    fn pw(text: &str) -> Proof {
        Proof::Password(Zeroizing::new(text.to_owned()))
    }

    fn rk(text: &str) -> Proof {
        Proof::Recovery(Zeroizing::new(text.to_owned()))
    }

    fn lock(keys: &Keys, infra: &[&str]) -> (LockRow, VaultSecretKey, OneTimeSecret, u32) {
        let (row, vsk, recovery) = LockRow::make(PASSWORD, 10).unwrap();
        let locked = keys.vault_lock_enable(&row, &infra.iter().map(|s| (*s).to_owned()).collect(), TypedIn::App).unwrap();
        assert_eq!(locked.exempt as usize, infra.len(), "each is counted as left out");
        (keys.vault_lock_row().unwrap().unwrap(), vsk, recovery, locked.migrated)
    }

    fn typed(kind: SecretKind) -> Typed {
        Typed { kind, ..Typed::default() }
    }

    #[test]
    fn a_password_is_held_to_its_length_and_never_cut() {
        for bad in ["", "        ", "\t\n \u{a0}      ", "short", &"a".repeat(1025), &"é".repeat(513)] {
            assert!(password_ok(bad).is_err(), "{} bytes", bad.len());
        }
        for good in ["12345678", "pass word", &"a".repeat(1024), &"é".repeat(512), "пароль12"] {
            assert_eq!(password_ok(good), Ok(()), "{} bytes", good.len());
        }
        // The last byte counts.
        let long = "a".repeat(1024);
        let (row, ..) = LockRow::make(&long, 1).unwrap();
        assert!(row.open(&pw(&long)).is_ok());
        assert_eq!(row.open(&pw(&long[..1023])).unwrap_err(), OpenFailed::Wrong);
        assert_eq!(row.open(&pw(&format!("{long}a"))).unwrap_err(), OpenFailed::Wrong);
    }

    /// The hub's own cost, whatever this crate's quick tests use: Argon2id
    /// (v1.3) at 64 MiB, three passes, one lane.
    #[test]
    fn the_hubs_password_hash_is_argon2id_at_64_mib() {
        assert_eq!(KdfParams::PROD, KdfParams { m: 65_536, t: 3, p: 1 });
        let ours = password_key(PASSWORD, &[7; SALT], KdfParams::PROD).unwrap();
        let mut theirs = [0u8; 32];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(65_536, 3, 1, Some(32)).unwrap()).hash_password_into(PASSWORD.as_bytes(), &[7; SALT], &mut theirs).unwrap();
        assert_eq!(ours.to_hex(), super::super::hex(&theirs));
        // A damaged row never asks for the machine's memory.
        assert_eq!(KdfParams::MOST.m, 256 * 1024);
        assert!(password_key(PASSWORD, &[7; SALT], KdfParams { m: u32::MAX, t: 3, p: 1 }).is_err());
    }

    #[test]
    fn a_recovery_key_is_256_bits_and_reads_back_however_it_is_typed() {
        for key in [[0u8; 32], [0xff; 32], std::array::from_fn(|i| (i * 7 + 3) as u8)] {
            let said = recovery_said(&key);
            let text = said.expose();
            assert!(text.starts_with("PRK1-") && text.len() == 4 + 13 * 5, "{text}");
            assert!(text.split('-').all(|group| group.len() == 4), "{text}");
            for typed in [text.to_owned(), text.to_lowercase(), text.replace('-', ""), text.replace('-', " "), format!("  {}\n", text.replace('-', " - ")), text.replace('0', "O").replace("PRK1", "prk1")] {
                assert_eq!(recovery_read(&typed).as_deref(), Some(&key), "{typed}");
            }
        }
        let good = recovery_said(&[9; 32]).expose().to_owned();
        for bad in ["", "PRK1", &good[..good.len() - 1], &format!("{good}0"), &good.replace("PRK1", "PRK2"), &good.replacen('4', "U", 1).replacen("PRK1", "XRK1", 1)] {
            assert!(recovery_read(bad).is_none(), "{bad}");
        }
        // Its spare bits are never ignored.
        let mut last = good.clone();
        let end = last.pop().unwrap();
        let next = ALPHABET[(ALPHABET.iter().position(|a| *a as char == end).unwrap() + 1) % 32] as char;
        last.push(next);
        assert!(recovery_read(&last).is_none());
    }

    #[test]
    fn a_lock_opens_with_its_password_or_its_recovery_key_alone() {
        let (row, vsk, recovery) = LockRow::make(PASSWORD, 5).unwrap();
        assert_eq!(row.open(&pw(PASSWORD)).unwrap().public(), vsk.public());
        assert_eq!(row.open(&rk(&recovery.expose().to_lowercase())).unwrap().public(), vsk.public());
        for wrong in ["correct horse batterY", "correct horse battery ", "", "x"] {
            assert_eq!(row.open(&pw(wrong)).unwrap_err(), OpenFailed::Wrong, "{wrong:?}");
        }
        let (_, _, others) = LockRow::make(PASSWORD, 5).unwrap();
        assert_eq!(row.open(&rk(others.expose())).unwrap_err(), OpenFailed::Wrong);
        // A public key put there by hand is told, never sealed to on.
        let forged = LockRow { vpk: [9; 32], ..row.clone() };
        assert!(matches!(forged.open(&pw(PASSWORD)), Err(OpenFailed::Broken(_))));
        // Neither wrap opens as the other.
        let swapped = LockRow { pw_wrapped: row.rk_wrapped.clone(), rk_wrapped: row.pw_wrapped.clone(), ..row.clone() };
        assert!(swapped.open(&pw(PASSWORD)).is_err() && swapped.open(&rk(recovery.expose())).is_err());
        // Nothing of them is printed.
        assert_eq!(format!("{vsk:?} {recovery:?} {:?}", pw(PASSWORD)), "VaultSecretKey(..) OneTimeSecret(..) Password(..)");
    }

    #[test]
    fn an_item_opens_under_its_own_name_version_and_vault_alone() {
        let (vsk, other) = (VaultSecretKey::random().unwrap(), VaultSecretKey::random().unwrap());
        let sealed = seal_item(&vsk.public(), b"4242", "CARD", 3).unwrap();
        assert!(sealed.starts_with(VAULT_MAGIC) && !sealed.windows(4).any(|w| w == b"4242"));
        assert_eq!(open_item(&vsk, &sealed, "CARD", 3).unwrap().as_slice(), b"4242");
        assert_ne!(sealed, seal_item(&vsk.public(), b"4242", "CARD", 3).unwrap(), "a new key and nonce each time");
        assert!(open_item(&vsk, &sealed, "CARD", 4).is_err());
        assert!(open_item(&vsk, &sealed, "CARD2", 3).is_err());
        assert!(open_item(&other, &sealed, "CARD", 3).is_err());
        for at in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[at] ^= 1;
            // X25519 leaves the key's top bit unread; HKDF binds it.
            assert!(open_item(&vsk, &bad, "CARD", 3).is_err(), "byte {at}");
        }
        assert!(open_item(&vsk, &sealed[..PK + NONCE + TAG], "CARD", 3).is_err());
        // A key of low order agrees on nothing: refused both ways.
        assert!(seal_item(&[0; 32], b"x", "CARD", 1).is_err());
        let mut low = sealed.clone();
        low[4..36].fill(0);
        assert!(open_item(&vsk, &low, "CARD", 3).is_err());
    }

    /// Turned on, each vault item reads as locked, never as what is sealed;
    /// the hub's own stay read; it all comes back as it was turned off.
    #[test]
    fn enabling_locks_every_item_but_the_hubs_own_and_disabling_brings_them_back() {
        let dir = scratch("round-trip");
        let keys = opened(&dir);
        let card = r#"{"v":1,"kind":"card","number":"4242424242424242"}"#;
        keys.put_typed_secret("CARD", card, 1, None, &typed(SecretKind::Card), false).unwrap();
        keys.put_typed_secret("API", "sk-plain-0123456789", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        keys.put_secret("OLD", "old-value", 1).unwrap();
        keys.put_secret("OLD", "newer-value", 2).unwrap();
        keys.put_hub_secret("channel:telegram", "bot-token", 1).unwrap();
        keys.put_secret("api:acme", "provider-key", 1).unwrap();
        keys.put_secret("GIT_KEY", "a git account signs in with it", 1).unwrap();
        keys.put_secret("claude", &serde_json::json!({ "pill_sign_in": 1, "access": "tok" }).to_string(), 1).unwrap();
        keys.put_secret(&pill_proto::vault::source_secret_name("vs_a"), "{}", 1).unwrap();
        assert!(!keys.vault_lock_on());

        let (row, vsk, recovery, n) = lock(&keys, &["GIT_KEY"]);
        assert_eq!(n, 3);
        assert!(keys.vault_lock_on());
        for name in ["CARD", "API", "OLD"] {
            let why = keys.try_secret_raw(name).unwrap_err();
            assert!(is_vault_locked_err(&why) && why.contains(name), "{why}");
            assert!(keys.vault_sealed(name) && !keys.holds_sign_in(name) && keys.secret(name).is_none());
        }
        assert!(is_vault_locked_err(&keys.try_secret("API").unwrap_err()));
        for (name, value) in [("channel:telegram", "bot-token"), ("api:acme", "provider-key"), ("GIT_KEY", "a git account signs in with it")] {
            assert_eq!(keys.try_secret_raw(name).unwrap().unwrap().0, value);
        }
        assert!(keys.holds_sign_in("claude") && !keys.vault_sealed("claude"));
        assert_eq!(keys.secret_typed("CARD").unwrap().kind, SecretKind::Card, "what is noted of it stays");
        assert_eq!(keys.open_vault_secret("CARD", &vsk).unwrap().unwrap().0.as_str(), card);
        assert_eq!(keys.open_vault_secret("OLD", &vsk).unwrap().unwrap(), (Zeroizing::new("newer-value".to_owned()), 2), "its version is its own");
        assert_eq!(keys.open_vault_secret("api:acme", &vsk).unwrap().unwrap().0.as_str(), "provider-key");
        assert!(keys.open_vault_secret("NONE", &vsk).unwrap().is_none());
        assert_eq!(keys.vault_lock_enable(&row, &HashSet::new(), TypedIn::App).unwrap_err(), ALREADY_ON);

        // It holds across a restart, and opens with either.
        drop(keys);
        let keys = opened(&dir);
        let kept = keys.vault_lock_row().unwrap().unwrap();
        assert!(kept.open(&pw("not the password")).is_err());
        assert_eq!(keys.open_vault_secret("API", &kept.open(&rk(recovery.expose())).unwrap()).unwrap().unwrap().0.as_str(), "sk-plain-0123456789");
        // Another vault's key turns nothing off.
        assert!(keys.vault_lock_disable(&kept, &VaultSecretKey::random().unwrap(), 20).is_err() && keys.vault_lock_on());
        assert_eq!(keys.vault_lock_disable(&kept, &kept.open(&pw(PASSWORD)).unwrap(), 20).unwrap(), 3);
        assert!(!keys.vault_lock_on() && keys.vault_lock_row().unwrap().is_none());
        assert_eq!(keys.try_secret_raw("CARD").unwrap().unwrap().0, card);
        assert_eq!(keys.try_secret_raw("OLD").unwrap().unwrap(), ("newer-value".to_owned(), 2));
        assert_eq!(keys.vault_lock_disable(&kept, &vsk, 20).unwrap_err(), NOT_ON);
    }

    /// Kept while it is locked, an item is sealed with nothing opened; the
    /// hub's own, and one it signs in with, stay as they are.
    #[test]
    fn an_item_kept_while_locked_is_sealed_to_the_vault() {
        let dir = scratch("write-locked");
        let keys = opened(&dir);
        keys.put_secret("GIT_KEY", "git-1", 1).unwrap();
        let (_, vsk, ..) = lock(&keys, &["GIT_KEY"]);
        keys.put_typed_secret("NEW", "typed-in", 5, None, &typed(SecretKind::ApiKey), true).unwrap();
        keys.put_synced_secret("1p/github", "{\"kind\":\"password\"}", 5, &typed(SecretKind::Password), &crate::keys::synced::Provenance { source_id: "vs_a".into(), external_id: "1".into(), ..Default::default() }).unwrap();
        for name in ["NEW", "1p/github"] {
            assert!(keys.vault_sealed(name) && is_vault_locked_err(&keys.try_secret_raw(name).unwrap_err()), "{name}");
        }
        assert_eq!(keys.open_vault_secret("NEW", &vsk).unwrap().unwrap().0.as_str(), "typed-in");
        // Written over: a newer version, opened under it alone.
        let version = keys.put_typed_secret("NEW", "again", 6, None, &typed(SecretKind::ApiKey), false).unwrap().unwrap();
        assert_eq!(keys.open_vault_secret("NEW", &vsk).unwrap().unwrap(), (Zeroizing::new("again".to_owned()), version));
        // The hub's own, by name, by who kept it, or by holding a sign-in.
        keys.put_typed_secret("GIT_KEY", "git-2", 6, None, &typed(SecretKind::ApiKey), false).unwrap();
        assert_eq!(keys.secret("GIT_KEY").unwrap().0, "git-2", "still read, day and night");
        keys.put_typed_secret("api:x", "k", 6, None, &Typed::default(), false).unwrap();
        keys.put_hub_secret("sandbox-1", "k", 6).unwrap();
        keys.put_secret("account:x", &serde_json::json!({ "pill_sign_in": 1, "access": "t" }).to_string(), 6).unwrap();
        assert!(!keys.vault_sealed("api:x") && !keys.vault_sealed("sandbox-1") && !keys.vault_sealed("account:x"));
        // The hub's own way of keeping one never leaves the mark behind.
        keys.put_secret("NEW", "the hub's now", 7).unwrap();
        assert_eq!(keys.secret("NEW").unwrap().0, "the hub's now");
        // Nothing signs in with it any more: locked, once it is old enough.
        assert_eq!(keys.vault_lock_strays(&["GIT_KEY".to_owned()].into(), 7).unwrap(), 0);
        assert_eq!(keys.vault_lock_strays(&HashSet::new(), 7).unwrap(), 1);
        assert!(keys.vault_sealed("GIT_KEY") && !keys.vault_sealed("NEW"));
    }

    /// Where Settings' Vault is not unlocked, every name is told until a
    /// password is on; then only one kept outside the lock, and none the hub
    /// keeps to itself, locked or no longer kept.
    #[test]
    fn a_locked_items_name_is_told_by_no_policy() {
        let dir = scratch("names-told");
        let keys = opened(&dir);
        let staged = format!("{}held", pill_proto::INTEGRATION_SETUP_SECRET_PREFIX);
        for name in ["GIT_KEY", "CARD", staged.as_str()] {
            keys.put_secret(name, "synthetic-0123", 1).unwrap();
        }
        let asked = ["GIT_KEY", "CARD", staged.as_str(), "GONE"];
        let tells = |told: &NamesTold| asked.map(|name| told.tells(name));
        assert_eq!(tells(&keys.names_told()), [true; 4]);
        // (The staged one is left outside the lock too, as the hub's own.)
        lock(&keys, &["GIT_KEY"]);
        let told = keys.names_told();
        assert_eq!(tells(&told), [true, false, false, false]);

        let mut row = serde_json::json!({ "name": "A workspace", "vault_policies": [{ "secret": "CARD" }, { "secret": "GIT_KEY" }, {}] });
        told.hold_policies_in(&mut row);
        assert_eq!(row, serde_json::json!({ "name": "A workspace", "vault_policies": [{ "secret": "GIT_KEY" }] }));
        let mut row = serde_json::json!({ "vault_policies": [{ "secret": "CARD" }] });
        told.hold_policies_in(&mut row);
        assert_eq!(row, serde_json::json!({}), "as one with none");

        // An event that one was set: neither its name nor the id of the
        // command that set it, whatever that says. One told is as it was.
        let set = |detail: serde_json::Value, cause: serde_json::Value| -> pill_proto::Event {
            serde_json::from_value(serde_json::json!({ "seq": 7, "rev": 3, "at": 1, "actor": { "kind": "hub" }, "cause": cause, "kind": pill_proto::EventKind::VaultPolicySet.as_str(), "row": { "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }, "detail": detail })).unwrap()
        };
        let by = |id: &str| serde_json::json!({ "kind": "command", "id": id });
        let held = |told: &NamesTold, event: &pill_proto::Event| {
            let mut event = event.clone();
            told.hold_event(&mut event);
            event
        };
        for id in ["vault-first:CARD:01JD0000000000000000000001", "01JD:policy:CARD", "mine"] {
            let event = set(serde_json::json!({ "secret": "CARD", "cleared": false }), by(id));
            assert_eq!(held(&told, &event), set(serde_json::json!({ "cleared": false, "locked": true }), by("locked:7")));
        }
        let ticked = set(serde_json::json!({ "secret": "CARD", "cleared": true }), serde_json::json!({ "kind": "tick" }));
        assert_eq!(held(&told, &ticked), set(serde_json::json!({ "cleared": true, "locked": true }), serde_json::json!({ "kind": "tick" })));
        let open = set(serde_json::json!({ "secret": "GIT_KEY", "cleared": false }), by("01JD:policy:GIT_KEY"));
        assert_eq!(held(&told, &open), open);

        // Told every name, nothing is changed, not even what names none; told
        // none, not one policy is left.
        let mut odd = serde_json::json!({ "vault_policies": [{}, { "secret": "CARD" }] });
        let nameless = set(serde_json::json!({ "cleared": false }), by("01JD:policy:CARD"));
        assert_eq!(held(&NamesTold::EVERY, &nameless), nameless);
        NamesTold::EVERY.hold_policies_in(&mut odd);
        assert_eq!(odd["vault_policies"].as_array().unwrap().len(), 2);
        assert_eq!(tells(&NamesTold::none()), [false; 4]);
        NamesTold::none().hold_policies_in(&mut odd);
        assert_eq!(odd, serde_json::json!({}));
    }

    /// A secret the owner had named `lease:...` before the hub kept that name
    /// for a job's leases is left out, and counted with what is.
    #[test]
    fn a_secret_named_as_a_lease_is_counted_as_left_out() {
        let dir = scratch("lease-named");
        let keys = opened(&dir);
        for name in ["lease:flat", "Lease:Office", "leased-car"] {
            keys.put_typed_secret(name, "a value", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        }
        let (row, ..) = LockRow::make(PASSWORD, 10).unwrap();
        let locked = keys.vault_lock_enable(&row, &HashSet::new(), TypedIn::App).unwrap();
        assert_eq!((locked.migrated, locked.exempt), (1, 2));
        assert_eq!(keys.vault_sealed_names(), HashSet::from(["leased-car".to_owned()]));
    }

    #[test]
    fn a_sealed_row_is_put_back_as_it_was_and_opens() {
        let dir = scratch("put-back");
        let keys = opened(&dir);
        keys.put_typed_secret("A", "one", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        let (_, vsk, ..) = lock(&keys, &[]);
        let before = keys.put_typed_secret_over("A", "two", 2, None, &typed(SecretKind::ApiKey), false, None).unwrap().unwrap();
        assert!(before.locked());
        assert!(keys.undo_write("A", &before).unwrap());
        assert_eq!(keys.open_vault_secret("A", &vsk).unwrap().unwrap(), (Zeroizing::new("one".to_owned()), 1));
        assert_eq!(keys.put_typed_secret("A", "three", 3, None, &typed(SecretKind::ApiKey), false).unwrap(), Some(3), "the next is newer than any before");
    }

    /// A row moved, changed, or marked as something it is not, is refused.
    #[test]
    fn a_locked_row_moved_or_unmarked_never_opens() {
        let dir = scratch("tamper");
        let keys = opened(&dir);
        keys.put_typed_secret("A", "value-a", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        keys.put_typed_secret("B", "value-b", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        let (row, vsk, ..) = lock(&keys, &[]);
        keys.file().execute("UPDATE secret SET value = (SELECT value FROM secret WHERE name = 'A') WHERE name = 'B'", []).unwrap();
        assert!(keys.open_vault_secret("B", &vsk).is_err(), "another row's");
        assert!(keys.vault_lock_disable(&row, &vsk, 20).is_err() && keys.vault_lock_on(), "all of it or none");
        assert!(keys.vault_sealed("A"));
        // The hub holds the outer key: an inner seal moved under it is still
        // bound to its own name.
        let inner = {
            let conn = keys.file();
            let sealed: Vec<u8> = conn.query_row("SELECT value FROM secret WHERE name = 'A'", [], |row| row.get(0)).unwrap();
            keys.kek.open(&sealed, &seal::secret_aad("A", 1)).unwrap()
        };
        let moved = keys.kek.seal(&inner, &seal::secret_aad("B", 1)).unwrap();
        keys.file().execute("UPDATE secret SET value = ?1 WHERE name = 'B'", [moved]).unwrap();
        assert!(keys.open_vault_secret("B", &vsk).unwrap_err().contains("another row's value"));
        // Unmarked by hand, it still gives no value: what is inside is no text.
        keys.file().execute("UPDATE secret SET vault_sealed = 0 WHERE name = 'A'", []).unwrap();
        assert!(!matches!(keys.try_secret_raw("A"), Ok(Some((ref v, _))) if v.contains("value-a")));
    }

    #[test]
    fn a_changed_password_opens_the_same_vault_and_the_one_before_nothing() {
        let dir = scratch("change");
        let keys = opened(&dir);
        keys.put_typed_secret("A", "value-a", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        let (row, vsk, recovery, _) = lock(&keys, &[]);
        let (next, none) = row.rewrap(&vsk, "another password", false, 20).unwrap();
        assert!(none.is_none());
        keys.vault_lock_change(&row, &next, &vsk).unwrap();
        let kept = keys.vault_lock_row().unwrap().unwrap();
        assert_eq!((kept.enabled_at, kept.rotated_at), (10, 20));
        assert!(kept.open(&pw(PASSWORD)).is_err() && kept.open(&pw("another password")).is_ok());
        assert!(kept.open(&rk(recovery.expose())).is_ok(), "not asked to change");
        assert!(keys.vault_lock_change(&row, &next, &vsk).is_err(), "changed since it was read");
        let (last, told) = kept.rewrap(&vsk, "a third password", true, 30).unwrap();
        keys.vault_lock_change(&kept, &last, &vsk).unwrap();
        let kept = keys.vault_lock_row().unwrap().unwrap();
        assert!(kept.open(&rk(recovery.expose())).is_err() && kept.open(&rk(told.unwrap().expose())).is_ok());
        assert_eq!(keys.open_vault_secret("A", &kept.open(&pw("a third password")).unwrap()).unwrap().unwrap().0.as_str(), "value-a");
        assert!(row.rewrap(&vsk, "short", false, 40).is_err());
    }

    /// M-7: with a new recovery key, the vault has a new key of its own: one
    /// an older copy of the file gives up opens nothing kept now.
    #[test]
    fn a_new_recovery_key_is_a_new_key_for_every_item() {
        let dir = scratch("rekey");
        let keys = opened(&dir);
        keys.put_typed_secret("A", "value-a", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        keys.put_typed_secret("B", "value-b", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        keys.put_secret("GIT_KEY", "git-1", 1).unwrap();
        let (row, old, ..) = lock(&keys, &["GIT_KEY"]);
        let (next, told) = row.rewrap(&old, "another password", true, 20).unwrap();
        assert!(told.is_some() && next.vpk != row.vpk && next.enabled_at == 10 && next.rotated_at == 20);
        // Not opened by the key it was sealed to: nothing is changed.
        assert!(keys.vault_lock_change(&row, &next, &VaultSecretKey::random().unwrap()).is_err());
        assert_eq!(keys.open_vault_secret("A", &old).unwrap().unwrap().0.as_str(), "value-a");
        keys.vault_lock_change(&row, &next, &old).unwrap();
        let now = keys.vault_lock_row().unwrap().unwrap().open(&pw("another password")).unwrap();
        for (name, value) in [("A", "value-a"), ("B", "value-b")] {
            assert!(keys.open_vault_secret(name, &old).is_err(), "{name}");
            assert_eq!(keys.open_vault_secret(name, &now).unwrap().unwrap(), (Zeroizing::new(value.to_owned()), 1), "its version stands");
        }
        assert_eq!(keys.secret("GIT_KEY").unwrap().0, "git-1");
        keys.put_typed_secret("C", "value-c", 30, None, &typed(SecretKind::ApiKey), true).unwrap();
        assert_eq!(keys.open_vault_secret("C", &now).unwrap().unwrap().0.as_str(), "value-c");
    }

    /// A change goes by the key the file locks to as it is written, not the
    /// one the lock was read with: where the two are not the same (the file
    /// written over beside the hub), nothing is sealed anew, neither an item
    /// nor an earlier version, whether or not the vault's key is to change.
    #[test]
    fn a_change_over_another_vault_key_than_the_files_is_refused() {
        let dir = scratch("rekey-another");
        let keys = opened(&dir);
        keys.put_typed_secret("A", "one", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        let (row, key, ..) = lock(&keys, &[]);
        let another = VaultSecretKey::random().unwrap();
        let write = |vpk: [u8; 32]| assert_eq!(keys.file().execute("UPDATE vault_lock SET vpk = ?1", [vpk.to_vec()]).unwrap(), 1);
        write(another.public());
        let was = (keys.sealed_row("A"), keys.vault_lock_row().unwrap().unwrap());
        assert_eq!(was.1.lock_gen, row.lock_gen, "the premise: the lock is the same one, by its number");
        for rotate in [false, true] {
            let (next, _) = row.rewrap(&key, "another password", rotate, 20).unwrap();
            for vsk in [&key, &another] {
                assert_eq!(keys.vault_lock_change(&row, &next, vsk).unwrap_err(), LOCK_CHANGED, "rotate: {rotate}");
            }
        }
        assert!(keys.sealed_row("A") == was.0 && keys.vault_lock_row().unwrap().unwrap().vpk == was.1.vpk, "nothing written");
        // As it was, the same change is made.
        write(row.vpk);
        let (next, _) = row.rewrap(&key, "another password", true, 20).unwrap();
        keys.vault_lock_change(&row, &next, &key).unwrap();
        let now = keys.vault_lock_row().unwrap().unwrap().open(&pw("another password")).unwrap();
        assert_eq!(keys.open_vault_secret("A", &now).unwrap().unwrap().0.as_str(), "one");
    }

    /// Review 1 P2-1: a key the vault had before opens nothing and says so as
    /// locked, never as damaged; and a row read under it is not put back over
    /// what is kept now, where nothing would ever open it.
    #[test]
    fn a_key_or_a_row_from_before_a_new_vault_key_is_locked_and_refused() {
        let dir = scratch("rekey-held");
        let keys = opened(&dir);
        keys.put_typed_secret("A", "one", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        let (row, old, ..) = lock(&keys, &[]);
        let held = keys.put_typed_secret_over("A", "two", 15, None, &typed(SecretKind::ApiKey), false, None).unwrap().unwrap();
        // The password alone changed: the vault's key is the same one.
        let (next, _) = row.rewrap(&old, "another password", false, 20).unwrap();
        keys.vault_lock_change(&row, &next, &old).unwrap();
        assert!(keys.undo_write("A", &held).unwrap());
        assert_eq!(keys.secret_for_upkeep("A", Some(&old)).unwrap().unwrap().as_str(), "one");

        // A new recovery key: another one.
        let held = keys.put_typed_secret_over("A", "three", 25, None, &typed(SecretKind::ApiKey), false, None).unwrap().unwrap();
        let row = keys.vault_lock_row().unwrap().unwrap();
        let (next, _) = row.rewrap(&old, "a third password", true, 30).unwrap();
        keys.vault_lock_change(&row, &next, &old).unwrap();
        for why in [keys.open_vault_secret("A", &old).unwrap_err(), keys.secret_for_upkeep("A", Some(&old)).unwrap_err()] {
            assert!(is_vault_locked_err(&why), "{why}");
        }
        assert_eq!(keys.undo_write("A", &held).unwrap_err(), LOCK_CHANGED);
        let now = keys.vault_lock_row().unwrap().unwrap();
        let vsk = now.open(&pw("a third password")).unwrap();
        assert_eq!(keys.secret_for_upkeep("A", Some(&vsk)).unwrap().unwrap().as_str(), "three", "what is kept stands");
        // Turned off, it is refused too, and the lock can be let go.
        let held = keys.put_typed_secret_over("A", "four", 35, None, &typed(SecretKind::ApiKey), false, None).unwrap().unwrap();
        keys.vault_lock_disable(&now, &vsk, 40).unwrap();
        assert_eq!(keys.undo_write("A", &held).unwrap_err(), LOCK_CHANGED);
        assert_eq!(keys.secret("A").unwrap().0, "four");
        // One read while there is no lock is no locked row: put back as ever.
        let held = keys.put_typed_secret_over("A", "five", 41, None, &typed(SecretKind::ApiKey), false, None).unwrap().unwrap();
        assert!(!held.locked());
        assert!(keys.undo_write("A", &held).unwrap());
        assert_eq!(keys.secret("A").unwrap().0, "four");
    }

    /// Review 1 Minors 1 to 3: an item locked after the backups were brought
    /// up to the lock, as a stray or by a save over it, goes from them too;
    /// one still signed in with is not opened to be told so; and a copy left
    /// by a hub stopped in the middle is swept.
    #[test]
    fn what_is_locked_later_goes_from_the_backups_too() {
        let dir = scratch("backups-later");
        let keys = opened(&dir);
        for name in ["STRAY", "SAVED", "GIT_KEY"] {
            keys.put_secret(name, &format!("{name}-{}", "x".repeat(200)), 1).unwrap();
        }
        let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        lock(&keys, &["STRAY", "SAVED", "GIT_KEY"]);
        let sealed = |name: &str| keys.sealed_row(name).unwrap();
        let (stray, saved, git) = (sealed("STRAY"), sealed("SAVED"), sealed("GIT_KEY"));
        let holds = |what: &[u8]| std::fs::read(snap.join("keys.db")).unwrap().windows(48).any(|w| w == &what[..48]);
        assert!(!keys.vault_backups_refreshed().unwrap() && holds(&stray) && holds(&saved) && holds(&git), "the premise");

        assert_eq!(keys.vault_lock_strays(&["SAVED".to_owned(), "GIT_KEY".to_owned()].into(), 5).unwrap(), 1);
        assert!(keys.vault_backups_refreshed().unwrap() && !holds(&stray) && holds(&saved));
        assert!(!keys.vault_backups_refreshed().unwrap(), "once");
        keys.put_typed_secret_as("SAVED", "new", 6, None, &typed(SecretKind::ApiKey), false, Some(&["GIT_KEY".to_owned()].into())).unwrap();
        std::fs::write(dir.join(".keys.db.fresh-0123"), "half a copy").unwrap();
        assert!(keys.vault_backups_refreshed().unwrap() && !holds(&saved) && holds(&git));
        assert!(!dir.join(".keys.db.fresh-0123").exists() && dir.join("keys.db").exists());

        // One that would not open is not looked into while it is signed in with.
        keys.file().execute("UPDATE secret SET value = x'00' WHERE name = 'GIT_KEY'", []).unwrap();
        assert_eq!(keys.vault_lock_strays(&["GIT_KEY".to_owned()].into(), 9).unwrap(), 0);
        assert!(keys.vault_lock_strays(&HashSet::new(), 9).is_err());
    }

    /// M-7: no backup keeps an item as it was before the password, nor the
    /// wrap an old password opens; the one a rollback puts back opens as the
    /// live file does.
    #[test]
    fn the_backups_hold_nothing_from_before_the_lock_there_is() {
        let dir = scratch("backups");
        let keys = opened(&dir);
        keys.put_typed_secret("A", &format!("value-a-{}", "x".repeat(200)), 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        let before = keys.sealed_row("A").unwrap();
        let snap = pill_watchdog::snapshot(&dir, "0.2.0").unwrap();
        let left = dir.join("backups/failed-0.1.0-7");
        std::fs::create_dir_all(&left).unwrap();
        for name in ["keys.db", "keys.db-wal"] {
            let _ = std::fs::copy(snap.join(name), left.join(name));
        }
        let holding = |what: &[u8]| {
            [&snap, &left].iter().flat_map(|dir| std::fs::read_dir(dir).unwrap().flatten()).filter(|file| std::fs::read(file.path()).unwrap().windows(what.len()).any(|w| w == what)).count()
        };
        assert!(holding(&before[..48]) >= 2, "the premise");
        let (row, vsk, ..) = lock(&keys, &[]);
        assert_eq!(holding(&before[..48]), 0);
        assert!(holding(&row.pw_wrapped) >= 1, "it holds the lock there is");
        let (next, _) = row.rewrap(&vsk, "another password", false, 20).unwrap();
        keys.vault_lock_change(&row, &next, &vsk).unwrap();
        assert_eq!(holding(&row.pw_wrapped), 0);
        assert!(!keys.vault_backups_refreshed().unwrap(), "done already");
        assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|file| !file.file_name().to_string_lossy().contains("fresh")), "no copy left beside it");
        drop(keys);
        pill_watchdog::restore(&dir, &snap, "0.2.0").unwrap();
        let keys = opened(&dir);
        let kept = keys.vault_lock_row().unwrap().unwrap();
        assert!(keys.open_vault_secret("A", &kept.open(&pw("another password")).unwrap()).unwrap().unwrap().0.starts_with("value-a-"));
    }

    /// L-4: what the owner saves over a secret kept outside the lock is
    /// locked at once, unless something still signs in with it.
    #[test]
    fn a_save_over_one_nothing_signs_in_with_any_more_is_locked() {
        let dir = scratch("saved-over");
        let keys = opened(&dir);
        for name in ["GIT_KEY", "OLD_KEY"] {
            keys.put_secret(name, "one", 1).unwrap();
        }
        let (_, vsk, ..) = lock(&keys, &["GIT_KEY", "OLD_KEY"]);
        let infra = HashSet::from(["GIT_KEY".to_owned()]);
        for name in ["GIT_KEY", "OLD_KEY", "NEW"] {
            keys.put_typed_secret_as(name, "two", 5, None, &typed(SecretKind::ApiKey), false, Some(&infra)).unwrap();
        }
        assert_eq!(keys.secret("GIT_KEY").unwrap().0, "two", "still read, day and night");
        for name in ["OLD_KEY", "NEW"] {
            assert!(keys.vault_sealed(name), "{name}");
            assert_eq!(keys.open_vault_secret(name, &vsk).unwrap().unwrap().0.as_str(), "two");
        }
    }

    /// L-7: what is sealed says no more of a value's length than its size
    /// class.
    #[test]
    fn an_item_is_padded_and_one_from_before_still_opens() {
        let vsk = VaultSecretKey::random().unwrap();
        let sealed = |len: usize| seal_item(&vsk.public(), &vec![b'x'; len], "A", 1).unwrap();
        let lens: Vec<usize> = [0, 1, 8, 64, 252, 253, 1000, 4092, 4093, 9000].iter().map(|len| sealed(*len).len() - VAULT_MAGIC.len() - PK - NONCE - TAG).collect();
        assert_eq!(lens, [256, 256, 256, 256, 256, 512, 1024, 4096, 8192, 12_288]);
        for len in [0, 1, 252, 253, 5000] {
            assert_eq!(open_item(&vsk, &sealed(len), "A", 1).unwrap().len(), len);
        }
        for bad in [&[][..], &[0, 0, 0], &[0, 0, 0, 9, 1], &[0, 0, 0, 1, b'x', 1], &[0xff; 8]] {
            assert!(unpadded(bad).is_none(), "{bad:?}");
        }

        // One as an earlier hub sealed it, bytes and all.
        let old = seal_item_v1(&vsk.public(), b"4242", "CARD", 3);
        assert_eq!(old.len(), 4 + PK + NONCE + 4 + TAG);
        assert_eq!(open_item(&vsk, &old, "CARD", 3).unwrap().as_slice(), b"4242");
        assert!(open_item(&vsk, &old, "CARD", 4).is_err());
        // Neither reads as the other.
        let mut relabelled = old.clone();
        relabelled[..4].copy_from_slice(VAULT_MAGIC);
        assert!(open_item(&vsk, &relabelled, "CARD", 3).is_err());
        let mut relabelled = seal_item(&vsk.public(), b"4242", "CARD", 3).unwrap();
        relabelled[..4].copy_from_slice(VAULT_MAGIC_V1);
        assert!(open_item(&vsk, &relabelled, "CARD", 3).is_err());

        // Kept in a file, it opens, and is padded as the lock changes.
        let dir = scratch("v1-kept");
        let keys = opened(&dir);
        keys.put_typed_secret("CARD", "4242", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        let (row, vsk, ..) = lock(&keys, &[]);
        let inner = seal_item_v1(&row.vpk, b"4242", "CARD", 1);
        keys.file().execute("UPDATE secret SET value = ?1", [keys.kek.seal(&inner, &seal::secret_aad("CARD", 1)).unwrap()]).unwrap();
        assert_eq!(keys.open_vault_secret("CARD", &vsk).unwrap().unwrap().0.as_str(), "4242");
        let (next, _) = row.rewrap(&vsk, "another password", true, 20).unwrap();
        keys.vault_lock_change(&row, &next, &vsk).unwrap();
        assert!(keys.sealed_row("CARD").unwrap().len() > 256);
    }

    /// Each password set or changed is another lock: what one opened does
    /// nothing under the next, not even after the vault was unlocked and
    /// locked anew, and the change ends every unlock in its own step.
    #[test]
    fn what_a_lock_opened_does_nothing_once_it_is_another() {
        let dir = scratch("generation");
        let keys = opened(&dir);
        keys.put_typed_secret("A", "value-a", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        let (first, vsk, ..) = lock(&keys, &[]);
        assert_eq!(keys.while_lock_is(first.lock_gen, || 1), Some(1));
        let (next, _) = first.rewrap(&vsk, "another password", false, 20).unwrap();
        let second = keys.vault_lock_change(&first, &next, &vsk).unwrap();
        assert!(second > first.lock_gen);
        assert_eq!(keys.while_lock_is(first.lock_gen, || 1), None);
        // The vault's key is the same one: only the generation tells a
        // retired password's work from the present one's.
        assert_eq!(keys.vault_lock_disable(&first, &vsk, 20).unwrap_err(), LOCK_CHANGED);
        assert_eq!(keys.vault_lock_change(&first, &next, &vsk).unwrap_err(), LOCK_CHANGED);
        let now = keys.vault_lock_row().unwrap().unwrap();
        keys.vault_lock_disable(&now, &vsk, 20).unwrap();
        assert_eq!(keys.while_lock_is(now.lock_gen, || 1), None, "none is on");
        let (third, ..) = lock(&keys, &[]);
        assert!(third.lock_gen > now.lock_gen, "a number is never given twice");
        assert_eq!(keys.while_lock_is(first.lock_gen, || 1).or(keys.while_lock_is(now.lock_gen, || 1)), None);
    }

    /// A link that sets a first password is spent by any change of the
    /// lock; one for something else is not.
    #[test]
    fn a_setup_link_is_spent_by_any_change_of_the_lock() {
        let dir = scratch("setup-links");
        let keys = opened(&dir);
        let links = || {
            keys.put_intake_token("setup", r#"{"mode":"vault_password_setup"}"#, "m", 1, 100).unwrap();
            let _ = keys.burn_intake_token("form", 2);
            keys.put_intake_token("form", r#"{"name":"A"}"#, "m", 1, 100).unwrap();
        };
        let left = |digest: &str| keys.intake_spec(digest, 2).unwrap().is_some();
        links();
        let (row, vsk, ..) = lock(&keys, &[]);
        assert!(!left("setup") && left("form"));
        links();
        let (next, _) = row.rewrap(&vsk, "another password", false, 20).unwrap();
        keys.vault_lock_change(&row, &next, &vsk).unwrap();
        assert!(!left("setup") && left("form"));
        links();
        keys.vault_lock_disable(&keys.vault_lock_row().unwrap().unwrap(), &vsk, 20).unwrap();
        assert!(!left("setup") && left("form"));
    }

    /// What an item was sealed as before (which the hub's master key alone
    /// opens) is left nowhere in the file or its journal, nor is the
    /// password, the recovery key or the vault's secret key.
    #[test]
    fn nothing_sealed_before_or_told_once_stays_in_the_file() {
        let dir = scratch("at-rest");
        let keys = opened(&dir);
        keys.put_typed_secret("GONE", "dropped-before", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        let mut before: Vec<Vec<u8>> = vec![keys.sealed_row("GONE").unwrap()];
        keys.drop_secret("GONE").unwrap();
        for i in 0..40 {
            let name = format!("ITEM_{i}");
            keys.put_typed_secret(&name, &format!("value-{i}-{}", "x".repeat(200)), 1, None, &typed(SecretKind::ApiKey), false).unwrap();
            before.push(keys.sealed_row(&name).unwrap());
        }
        let (row, vsk, recovery, _) = lock(&keys, &[]);
        let in_files = |what: &[u8]| {
            ["keys.db", "keys.db-wal"].iter().any(|file| std::fs::read(dir.join(file)).unwrap_or_default().windows(what.len()).any(|w| w == what))
        };
        assert!(in_files(&row.pw_wrapped), "the premise: what is kept is found");
        for (i, sealed) in before.iter().enumerate() {
            assert!(!in_files(&sealed[..48]), "an earlier seal ({i}) is still in the file");
        }
        assert!(!in_files(PASSWORD.as_bytes()) && !in_files(recovery.expose().as_bytes()) && !in_files(&vsk.0[..]));
        // Nor the wrap an old password opens, once it is changed.
        let (next, _) = row.rewrap(&vsk, "another password", true, 20).unwrap();
        keys.vault_lock_change(&row, &next, &vsk).unwrap();
        assert!(!in_files(&row.pw_wrapped) && !in_files(&row.rk_wrapped));
        // Nor, once it is off, the last one.
        let last = keys.vault_lock_row().unwrap().unwrap();
        let vsk = last.open(&pw("another password")).unwrap();
        keys.vault_lock_disable(&last, &vsk, 20).unwrap();
        assert!(!in_files(&last.pw_wrapped) && !in_files(&last.rk_wrapped));
    }

    /// The migration runs again on a store that has it, adding nothing; a
    /// link's tries are counted once each, up to the most.
    #[test]
    fn the_migration_is_idempotent_and_a_links_tries_are_counted() {
        let dir = scratch("migrate");
        drop(opened(&dir));
        let keys = opened(&dir);
        assert!(!keys.vault_lock_on());
        keys.put_intake_token("d", "{}", "m", 1, 100).unwrap();
        assert_eq!(keys.intake_try("d", 3, 2).unwrap(), Some(2));
        keys.intake_try_back("d");
        assert_eq!((0..5).map(|_| keys.intake_try("d", 3, 2).unwrap()).collect::<Vec<_>>(), [Some(2), Some(1), Some(0), None, None]);
        assert_eq!((keys.intake_tries("d"), keys.intake_tries("none")), (Ok(Some(3)), Ok(None)));
        assert_eq!(keys.intake_try("d", 9, 100).unwrap(), None, "lapsed");
        assert_eq!(keys.intake_try("none", 3, 2).unwrap(), None);
    }
}
