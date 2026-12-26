//! A card's secrets: its link's token, its password's Argon2id hash, and
//! the signed cookie an unlock sets.
//!
//! - **Token.** 128 random bits ([`CARD_TOKEN_BYTES`]), base64url without
//!   padding: 22 characters, inside the relay's `[A-Za-z0-9_-]{16,128}`.
//! - **Password.** Argon2id with the crate's defaults (19 MiB, two passes,
//!   one lane: OWASP's first choice), a fresh 16-byte salt, kept as its PHC
//!   string. Checked with `PasswordVerifier`, whose comparison is constant
//!   time. Both are slow by design: run them off the runtime
//!   ([`tokio::task::spawn_blocking`]), at most [`HASHING_AT_ONCE`] at a
//!   time hub-wide.
//! - **Cookie.** `{expires_ms}.{epoch}.{mac}`: HMAC-SHA256 under the hub's
//!   card key over the card's id, its token, the password epoch and the
//!   expiry. A new password, a cleared one or a revoke raises the epoch, so
//!   every cookie set before stops opening the card. The card key is
//!   derived (HKDF-SHA256) from the hub's relay seed, which `keys.db` keeps
//!   sealed: no new secret to keep, and a hub that changes its relay key
//!   (and so its `hub_id`, and every link) lets every cookie go with it.

use std::sync::{Arc, OnceLock};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
pub use pill_proto::cards::password_ok;
use pill_proto::cards::{CARD_PASSWORD_MOST, CARD_TOKEN_BYTES};
use pill_proto::Millis;
use tokio::sync::Semaphore;

/// How long an unlock lasts: a day.
pub const COOKIE_TTL_MS: Millis = 24 * 3_600_000;
/// The cookie's name.
pub const COOKIE_NAME: &str = "pill_card";
/// Argon2id hashes and checks run at once, hub-wide: a burst of guesses
/// waits rather than taking every core.
pub const HASHING_AT_ONCE: usize = 2;

/// A new card's token.
pub fn new_token() -> Result<String, String> {
    let mut bytes = [0u8; CARD_TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|err| format!("no randomness for a card's token: {err}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Whether a token is one the relay could have sent: 16 to 128 of
/// `[A-Za-z0-9_-]`.
pub fn token_shape_ok(token: &str) -> bool {
    (16..=128).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn slots() -> Arc<Semaphore> {
    static SLOTS: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SLOTS.get_or_init(|| Arc::new(Semaphore::new(HASHING_AT_ONCE))).clone()
}

/// The PHC string of `password` under Argon2id and a fresh salt. Blocking.
pub fn hash_password_blocking(password: &str) -> Result<String, String> {
    password_ok(password)?;
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|err| format!("no randomness for a salt: {err}"))?;
    let salt = SaltString::encode_b64(&salt).map_err(|err| format!("a salt could not be made: {err}"))?;
    Argon2::default().hash_password(password.as_bytes(), &salt).map(|hash| hash.to_string()).map_err(|err| format!("the password could not be hashed: {err}"))
}

/// Whether `password` is the one `phc` was made from, in constant time.
/// A hash that does not parse never matches. Blocking.
pub fn verify_password_blocking(phc: &str, password: &str) -> bool {
    if password.len() > CARD_PASSWORD_MOST * 4 {
        return false;
    }
    let Ok(parsed) = PasswordHash::new(phc) else { return false };
    Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok()
}

/// [`hash_password_blocking`] off the runtime, in a slot. The password is
/// written over once it is hashed.
pub async fn hash_password(password: String) -> Result<String, String> {
    let password = zeroize::Zeroizing::new(password);
    let _slot = slots().acquire_owned().await.map_err(|_| "the hub is stopping".to_owned())?;
    tokio::task::spawn_blocking(move || hash_password_blocking(&password)).await.map_err(|err| format!("hashing stopped: {err}"))?
}

/// [`verify_password_blocking`] off the runtime, in a slot.
pub async fn verify_password(phc: String, password: String) -> bool {
    let Ok(_slot) = slots().acquire_owned().await else { return false };
    tokio::task::spawn_blocking(move || verify_password_blocking(&phc, &password)).await.unwrap_or(false)
}

/// The key unlock cookies are signed with.
#[derive(Clone)]
pub struct CookieKey(ring::hmac::Key);

impl CookieKey {
    /// Derived from the hub's relay seed (HKDF-SHA256, its own label).
    pub fn derive(seed: &[u8; 32]) -> CookieKey {
        let mut okm = zeroize::Zeroizing::new([0u8; 32]);
        hkdf::Hkdf::<sha2::Sha256>::new(Some(b"pill.card.cookie.salt.v1"), seed)
            .expand(b"pill.card.cookie.v1", okm.as_mut())
            .expect("32 bytes is a valid HKDF-SHA256 length");
        CookieKey(ring::hmac::Key::new(ring::hmac::HMAC_SHA256, okm.as_ref()))
    }

    fn message(kind: &str, card: &str, token: &str, epoch: u32, expires: Millis) -> String {
        format!("pill.card.{kind}.v1|{card}|{token}|{epoch}|{expires}")
    }

    fn sign_as(&self, kind: &str, card: &str, token: &str, epoch: u32, now: Millis) -> String {
        let expires = now.saturating_add(COOKIE_TTL_MS);
        let tag = ring::hmac::sign(&self.0, Self::message(kind, card, token, epoch, expires).as_bytes());
        format!("{expires}.{epoch}.{}", URL_SAFE_NO_PAD.encode(tag.as_ref()))
    }

    fn verify_as(&self, kind: &str, value: &str, card: &str, token: &str, epoch: u32, now: Millis) -> bool {
        let mut parts = value.splitn(3, '.');
        let (Some(expires), Some(at), Some(tag)) = (parts.next(), parts.next(), parts.next()) else { return false };
        let (Ok(expires), Ok(at)) = (expires.parse::<Millis>(), at.parse::<u32>()) else { return false };
        if at != epoch || expires <= now || expires > now.saturating_add(COOKIE_TTL_MS) {
            return false;
        }
        let Ok(tag) = URL_SAFE_NO_PAD.decode(tag) else { return false };
        ring::hmac::verify(&self.0, Self::message(kind, card, token, epoch, expires).as_bytes(), &tag).is_ok()
    }

    /// The cookie's value for an unlock of `card` at `now`.
    pub fn sign(&self, card: &str, token: &str, epoch: u32, now: Millis) -> String {
        self.sign_as("cookie", card, token, epoch, now)
    }

    /// Whether a cookie's value opens `card` at `epoch` now: well formed,
    /// unexpired, of this epoch, and its tag checked in constant time.
    pub fn verify(&self, value: &str, card: &str, token: &str, epoch: u32, now: Millis) -> bool {
        self.verify_as("cookie", value, card, token, epoch, now)
    }

    /// A capability for an unlocked page's own requests (`?t=`): a card's
    /// page runs in an opaque origin (the relay's CSP `sandbox`), where its
    /// subresources and posts carry no cookie. Same shape and life as the
    /// cookie, under its own label, so neither stands for the other.
    pub fn sign_cap(&self, card: &str, token: &str, epoch: u32, now: Millis) -> String {
        self.sign_as("cap", card, token, epoch, now)
    }

    pub fn verify_cap(&self, value: &str, card: &str, token: &str, epoch: u32, now: Millis) -> bool {
        self.verify_as("cap", value, card, token, epoch, now)
    }

    fn page_message(card: &str, token: &str, epoch: u32) -> String {
        format!("pill.card.page.v1|{card}|{token}|{epoch}")
    }

    /// The key a public page with no password posts its actions with
    /// (`?t=`): it says whoever posts has read the page as the hub served
    /// it, which another site's page cannot do through a visitor's browser.
    /// It is no secret from anyone who holds the link, and no proof of who
    /// posts: the page gives the same key to every visitor, and to a fetch
    /// outside a browser. It opens nothing, so it has no expiry: it ends
    /// with the card's link, its token or its epoch, and the page's `ETag`
    /// stays the same.
    pub fn sign_page(&self, card: &str, token: &str, epoch: u32) -> String {
        URL_SAFE_NO_PAD.encode(ring::hmac::sign(&self.0, Self::page_message(card, token, epoch).as_bytes()).as_ref())
    }

    /// Whether `value` is that key, in constant time.
    pub fn verify_page(&self, value: &str, card: &str, token: &str, epoch: u32) -> bool {
        let Ok(tag) = URL_SAFE_NO_PAD.decode(value) else { return false };
        ring::hmac::verify(&self.0, Self::page_message(card, token, epoch).as_bytes(), &tag).is_ok()
    }
}

/// The value of the card cookie in a `Cookie` header, if any.
pub fn cookie_in(header: &str) -> Option<&str> {
    cookies_in(header).next()
}

/// Every value of the card cookie in a `Cookie` header (a relay may join
/// repeated headers with `; `, and a browser may send more than one of the
/// same name for nested paths).
pub fn cookies_in(header: &str) -> impl Iterator<Item = &str> {
    header.split(';').map(str::trim).filter_map(|pair| pair.strip_prefix(COOKIE_NAME).and_then(|rest| rest.strip_prefix('=')))
}

/// The `Set-Cookie` that unlocks a card for a day, scoped to its own path.
pub fn set_cookie(hub_id: &str, token: &str, value: &str) -> String {
    format!("{COOKIE_NAME}={value}; Path=/c/{hub_id}/{token}; Max-Age={}; HttpOnly; Secure; SameSite=Lax", COOKIE_TTL_MS / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_128_bits_of_base64url() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_eq!(a.len(), 22);
        assert!(token_shape_ok(&a));
        assert_ne!(a, b);
        assert!(!token_shape_ok("short"));
        assert!(!token_shape_ok("AAAAAAAAAAAAAAAAAAAA/A"));
    }

    #[test]
    fn a_password_hashes_to_argon2id_and_checks() {
        for spaces in ["      ", "\t\t\t\t\t\t\t"] {
            assert!(password_ok(spaces).unwrap_err().contains("only spaces"));
        }
        assert!(password_ok(" a b c ").is_ok(), "spaces among others");
        let phc = hash_password_blocking("correct horse").unwrap();
        assert!(phc.starts_with("$argon2id$"), "{phc}");
        assert!(verify_password_blocking(&phc, "correct horse"));
        assert!(!verify_password_blocking(&phc, "correct hors"));
        assert!(!verify_password_blocking("not a hash", "correct horse"));
        // Salted: the same password twice is two hashes.
        assert_ne!(phc, hash_password_blocking("correct horse").unwrap());
        assert!(hash_password_blocking("short").is_err());
    }

    #[test]
    fn a_cookie_opens_its_card_at_its_epoch_until_it_expires() {
        let key = CookieKey::derive(&[7u8; 32]);
        let value = key.sign("crd_1", "tok", 3, 1_000);
        assert!(key.verify(&value, "crd_1", "tok", 3, 1_000));
        assert!(key.verify(&value, "crd_1", "tok", 3, 1_000 + COOKIE_TTL_MS - 1));
        assert!(!key.verify(&value, "crd_1", "tok", 3, 1_000 + COOKIE_TTL_MS), "expired");
        assert!(!key.verify(&value, "crd_1", "tok", 4, 1_000), "a new password's epoch");
        assert!(!key.verify(&value, "crd_2", "tok", 3, 1_000), "another card");
        assert!(!key.verify(&value, "crd_1", "other", 3, 1_000), "another token");
        let other = CookieKey::derive(&[8u8; 32]);
        assert!(!other.verify(&value, "crd_1", "tok", 3, 1_000), "another hub's key");
        // A forged expiry is caught by the tag.
        let (_, rest) = value.split_once('.').unwrap();
        assert!(!key.verify(&format!("{}.{rest}", 1_000 + 5), "crd_1", "tok", 3, 1_000));
        assert!(!key.verify("garbage", "crd_1", "tok", 3, 1_000));
    }

    #[test]
    fn a_capability_is_no_cookie_and_a_cookie_is_no_capability() {
        let key = CookieKey::derive(&[7u8; 32]);
        let cap = key.sign_cap("crd_1", "tok", 2, 1_000);
        assert!(key.verify_cap(&cap, "crd_1", "tok", 2, 1_000));
        assert!(!key.verify(&cap, "crd_1", "tok", 2, 1_000));
        assert!(!key.verify_cap(&key.sign("crd_1", "tok", 2, 1_000), "crd_1", "tok", 2, 1_000));
        assert!(!key.verify_cap(&cap, "crd_1", "tok", 3, 1_000), "a new epoch ends it");
        assert!(!key.verify_cap(&cap, "crd_2", "tok", 2, 1_000), "another card");
        assert!(!key.verify_cap(&cap, "crd_1", "tok", 2, 1_000 + COOKIE_TTL_MS), "expired");
    }

    #[test]
    fn a_page_key_is_its_cards_alone_and_opens_nothing() {
        let key = CookieKey::derive(&[7u8; 32]);
        let page = key.sign_page("crd_1", "tok", 2);
        assert_eq!(page, key.sign_page("crd_1", "tok", 2), "the same page every load");
        assert!(key.verify_page(&page, "crd_1", "tok", 2));
        for (card, token, epoch) in [("crd_2", "tok", 2), ("crd_1", "other", 2), ("crd_1", "tok", 3)] {
            assert!(!key.verify_page(&page, card, token, epoch), "{card} {token} {epoch}");
        }
        assert!(!CookieKey::derive(&[8u8; 32]).verify_page(&page, "crd_1", "tok", 2), "another hub's key");
        assert!(!key.verify_page("", "crd_1", "tok", 2) && !key.verify_page("!!", "crd_1", "tok", 2));
        // Neither a cookie nor a guarded page's capability, nor they it.
        assert!(!key.verify(&page, "crd_1", "tok", 2, 1_000) && !key.verify_cap(&page, "crd_1", "tok", 2, 1_000));
        assert!(!key.verify_page(&key.sign_cap("crd_1", "tok", 2, 1_000), "crd_1", "tok", 2));
    }

    #[test]
    fn the_cookie_is_found_and_set_on_the_card_path_alone() {
        assert_eq!(cookie_in("a=1; pill_card=v.1.x; b=2"), Some("v.1.x"));
        assert_eq!(cookie_in("pill_cardx=1"), None);
        let set = set_cookie("hub1", "tok", "v");
        assert!(set.contains("Path=/c/hub1/tok;") && set.contains("HttpOnly") && set.contains("Secure") && set.contains("SameSite=Lax") && set.contains("Max-Age=86400"), "{set}");
    }
}
