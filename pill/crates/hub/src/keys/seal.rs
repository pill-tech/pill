//! Sealing what `keys.db` holds: XChaCha20-Poly1305 under the hub's master
//! key, with what a value is (its name and version, or its thread) bound in
//! as associated data, so a sealed value moved to another row no longer
//! opens.
//!
//! A sealed value is one blob: four bytes saying the format, the 24-byte
//! nonce, and the ciphertext with its 16-byte tag. Anything else, a plain
//! value above all, is refused: nothing falls back to reading it as it is.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

/// The first bytes of every sealed value: the format's version.
pub const MAGIC: &[u8; 4] = b"PAE1";
const NONCE: usize = 24;
const TAG: usize = 16;

/// The master key: 32 bytes. Never printed, and wiped from memory when
/// dropped. On the heap, so handing it on moves a pointer and leaves no copy
/// of the key on the stack behind it.
#[derive(Clone)]
pub struct Kek(Box<Zeroizing<[u8; 32]>>);

impl std::fmt::Debug for Kek {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Kek(..)")
    }
}

impl Kek {
    fn zeroed() -> Kek {
        Kek(Box::new(Zeroizing::new([0u8; 32])))
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Kek {
        let bytes = Zeroizing::new(bytes);
        let mut kek = Kek::zeroed();
        kek.0.copy_from_slice(&*bytes);
        kek
    }

    /// Exactly 64 hex characters.
    pub fn from_hex(text: &str) -> Result<Kek, String> {
        let text = text.trim();
        if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("a master key is 64 hex characters".into());
        }
        let mut kek = Kek::zeroed();
        for (i, byte) in kek.0.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| "a master key is 64 hex characters".to_owned())?;
        }
        Ok(kek)
    }

    pub fn random() -> Result<Kek, String> {
        let mut kek = Kek::zeroed();
        getrandom::fill(kek.0.as_mut_slice()).map_err(|err| format!("no random bytes: {err}"))?;
        Ok(kek)
    }

    pub(crate) fn to_hex(&self) -> String {
        super::hex(self.0.as_slice())
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(self.0.as_slice().into())
    }

    /// Seals `plain`, bound to `aad`.
    pub fn seal(&self, plain: &[u8], aad: &str) -> Result<Vec<u8>, String> {
        let mut nonce = [0u8; NONCE];
        getrandom::fill(&mut nonce).map_err(|err| format!("no random bytes: {err}"))?;
        let sealed = self
            .cipher()
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad: aad.as_bytes() })
            .map_err(|_| "a value could not be sealed".to_owned())?;
        let mut out = Vec::with_capacity(MAGIC.len() + NONCE + sealed.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// Opens a sealed value bound to `aad`. Refuses anything not sealed in
    /// this format, cut short, sealed under another key or for another row.
    pub fn open(&self, sealed: &[u8], aad: &str) -> Result<Vec<u8>, String> {
        if sealed.len() < MAGIC.len() || &sealed[..MAGIC.len()] != MAGIC {
            return Err("it is not sealed (a plain or unknown value)".into());
        }
        if sealed.len() < MAGIC.len() + NONCE + TAG {
            return Err("its sealed value is cut short".into());
        }
        let nonce = &sealed[MAGIC.len()..MAGIC.len() + NONCE];
        let body = &sealed[MAGIC.len() + NONCE..];
        self.cipher()
            .decrypt(XNonce::from_slice(nonce), Payload { msg: body, aad: aad.as_bytes() })
            .map_err(|_| "its sealed value does not open: another master key, another row's value, or changed".into())
    }
}

/// What a secret is bound to.
pub fn secret_aad(name: &str, version: u64) -> String {
    format!("pill:secret:v1:{name}:{version}")
}

/// What a device's push token or push key is bound to: `what` (`token`
/// or `pubkey`) and the device, so neither opens in another's row.
pub fn device_push_aad(what: &str, device: &str) -> String {
    format!("pill:device-push:v1:{what}:{device}")
}

/// What a member's sign-in for Views is bound to: the member, its scope
/// (`page:<spg_id>` or `workspace`), its provider and its version, so it
/// opens in no other member's row, scope, provider or version.
pub fn page_auth_aad(member: &str, scope: &str, provider: &str, version: u64) -> String {
    format!("pill:page-auth:v1:{member}:{scope}:{provider}:{version}")
}

/// What a thread's token is bound to.
pub fn token_aad(thread: &str) -> String {
    format!("pill:thread-token:v1:{thread}")
}

/// What an AppDrop drop's manage key is bound to: its scope
/// (`project:<prj_id>` or `home`), its drop, its app and its platform, each
/// written length first so no two rows' bindings run together. A key moved
/// to another scope's, drop's, app's or platform's row no longer opens.
pub fn appdrop_drop_aad(scope: &str, drop_id: &str, bundle_id: &str, platform: &str) -> String {
    let mut out = String::from("pill:appdrop-drop:v1");
    for part in [scope, drop_id, bundle_id, platform] {
        out.push_str(&format!(":{}:{part}", part.len()));
    }
    out
}

/// What the hub's Ed25519 seed at the pill.link relay is bound to.
pub const RELAY_IDENTITY_AAD: &str = "pill.relay_identity.v1";

/// What the hub's own secret a person's email is keyed under (Muse Code's
/// sign-in, where the provider names no stable id) is bound to.
pub const PERSON_KEY_AAD: &str = "pill.person_key.v1";

/// What the hub's own key the digests of receipts' commands are made with
/// (`crate::job_receipts`) is bound to.
pub const RECEIPT_DIGEST_KEY_AAD: &str = "pill.receipt_digest_key.v1";

/// What the board's held claims (each thread's claim tokens, kept so a
/// restarted hub still fills them in) are bound to.
pub const BOARD_CLAIMS_AAD: &str = "pill.board_claims.v1";

/// What the check that a master key is this file's is bound to.
pub const CHECK_AAD: &str = "pill:kek-check:v1";
pub const CHECK_PLAIN: &[u8] = b"pill keys.db master key";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_value_opens_only_with_its_key_and_its_binding() {
        let key = Kek::random().unwrap();
        let sealed = key.seal(b"the value", "pill:secret:v1:a:1").unwrap();
        assert_eq!(&sealed[..4], MAGIC);
        assert_eq!(key.open(&sealed, "pill:secret:v1:a:1").unwrap(), b"the value");
        assert!(key.open(&sealed, "pill:secret:v1:b:1").is_err());
        assert!(key.open(&sealed, "pill:secret:v1:a:2").is_err());
        assert!(Kek::random().unwrap().open(&sealed, "pill:secret:v1:a:1").is_err());
        let mut flipped = sealed.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 1;
        assert!(key.open(&flipped, "pill:secret:v1:a:1").is_err());
        assert!(key.open(&sealed[..30], "pill:secret:v1:a:1").unwrap_err().contains("cut short"));
        assert!(key.open(b"the value", "pill:secret:v1:a:1").unwrap_err().contains("not sealed"));
        // Two seals of the same value differ: a fresh nonce each time.
        assert_ne!(sealed, key.seal(b"the value", "pill:secret:v1:a:1").unwrap());
    }

    #[test]
    fn a_sign_in_opens_only_in_its_own_members_scopes_providers_and_versions_row() {
        let key = Kek::random().unwrap();
        let aad = page_auth_aad("mem_a", "page:spg_1", "github", 3);
        assert_eq!(aad, "pill:page-auth:v1:mem_a:page:spg_1:github:3");
        let sealed = key.seal(b"{\"kind\":\"bearer\"}", &aad).unwrap();
        assert!(key.open(&sealed, &aad).is_ok());
        for other in [
            page_auth_aad("mem_b", "page:spg_1", "github", 3),
            page_auth_aad("mem_a", "workspace", "github", 3),
            page_auth_aad("mem_a", "page:spg_2", "github", 3),
            page_auth_aad("mem_a", "page:spg_1", "linear", 3),
            page_auth_aad("mem_a", "page:spg_1", "github", 4),
            secret_aad("github", 3),
        ] {
            assert!(key.open(&sealed, &other).is_err(), "{other}");
        }
    }

    #[test]
    fn an_appdrop_key_opens_only_in_its_own_scopes_drops_apps_and_platforms_row() {
        let key = Kek::random().unwrap();
        let aad = appdrop_drop_aad("project:prj_1", "abcde12345", "dev.demo", "ios");
        assert_eq!(aad, "pill:appdrop-drop:v1:13:project:prj_1:10:abcde12345:8:dev.demo:3:ios");
        let sealed = key.seal(b"mk_secret", &aad).unwrap();
        assert_eq!(key.open(&sealed, &aad).unwrap(), b"mk_secret");
        for other in [
            appdrop_drop_aad("project:prj_2", "abcde12345", "dev.demo", "ios"),
            appdrop_drop_aad("home", "abcde12345", "dev.demo", "ios"),
            appdrop_drop_aad("project:prj_1", "zzzzz12345", "dev.demo", "ios"),
            appdrop_drop_aad("project:prj_1", "abcde12345", "dev.other", "ios"),
            appdrop_drop_aad("project:prj_1", "abcde12345", "dev.demo", "android"),
            // Parts that would run together without their lengths.
            appdrop_drop_aad("project:prj_1:abcde12345", "", "dev.demo", "ios"),
        ] {
            assert!(key.open(&sealed, &other).is_err(), "{other}");
        }
    }

    #[test]
    fn a_master_key_in_hex_is_exactly_64_hex_characters() {
        let key = Kek::random().unwrap();
        let again = Kek::from_hex(&key.to_hex()).unwrap();
        let sealed = key.seal(b"x", "a").unwrap();
        assert_eq!(again.open(&sealed, "a").unwrap(), b"x");
        assert!(Kek::from_hex("abc").is_err());
        assert!(Kek::from_hex(&"g".repeat(64)).is_err());
        assert_eq!(format!("{key:?}"), "Kek(..)");
    }
}
