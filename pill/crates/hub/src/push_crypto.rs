//! The two pieces of cryptography a push takes, byte for byte as the apps
//! and the relay read them:
//!
//! - `pill.push.v1`, the envelope only the device opens: an ephemeral
//!   X25519 key agreed with the device's push key, HKDF-SHA256 to an
//!   AES-256-GCM key bound to the hub and the device, and
//!   `0x01 || eph_pk(32) || nonce(12) || ciphertext+tag`, unpadded
//!   base64url: the hub sends at most [`PUSH_ENVELOPE_MOST`] bytes (under
//!   APNs' and FCM's 4 KiB), a device reads up to [`MAX_ENVELOPE`]. Neither pill.link nor
//!   Apple nor Google can read it.
//! - `pill.link push v1`, the hub's Ed25519 signature over a push request
//!   to the relay (`POST /v1/push/send`): the relay checks that a hub it
//!   knows sent it, and learns nothing else.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use pill_proto::notifications::{ClientNotification, PushEnvironment, PushProvider};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

/// The envelope's first byte.
pub const ENVELOPE_VERSION: u8 = 0x01;
/// The most bytes an envelope holds as the protocol reads it (a device
/// refuses more).
pub const MAX_ENVELOPE: usize = 3072;
/// The most bytes an envelope the hub sends holds: base64url and the
/// relay's JSON around it must fit APNs' and FCM's 4 KiB payload, and the
/// relay answers `413 payload_too_large` above about 2,900. A longer
/// notification is cut to fit ([`seal_notification`]).
pub const PUSH_ENVELOPE_MOST: usize = 2800;
/// What an envelope adds to its plaintext: version, ephemeral key, nonce
/// and tag.
pub const ENVELOPE_OVERHEAD: usize = 1 + 32 + 12 + 16;
/// Domain of the key derivation.
const INFO_CONTEXT: &[u8] = b"pill.push.v1\0";
/// Domain of a push key's id.
const KEY_ID_CONTEXT: &[u8] = b"pill.push.keyid.v1\0";
/// Domain of a collapse id as the relay sees it.
const COLLAPSE_CONTEXT: &[u8] = b"pill.push.collapse.v1\0";
/// Domain of a relay request's signature.
pub const PUSH_SIGN_CONTEXT: &[u8] = b"pill.link push v1\0";
/// The relay counts this much of an origin.
const MAX_ORIGIN: usize = 255;

/// Why an envelope could not be made or opened. Never says more.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PushCryptoError {
    #[error("the push key is not 32 bytes of unpadded base64url")]
    BadKey,
    #[error("the key agreement gave all zeros: refused")]
    ZeroShared,
    #[error("the envelope is not one this hub reads")]
    Envelope,
    #[error("the envelope would be over {PUSH_ENVELOPE_MOST} bytes")]
    TooLarge,
    #[error("no randomness for the envelope")]
    Random,
}

/// A device's push key read from its unpadded base64url form.
pub fn read_push_key(text: &str) -> Result<[u8; 32], PushCryptoError> {
    let text = text.trim();
    if text.len() != 43 || text.contains('=') {
        return Err(PushCryptoError::BadKey);
    }
    let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| PushCryptoError::BadKey)?;
    bytes.try_into().map_err(|_| PushCryptoError::BadKey)
}

/// A push key's id, as the record shows it: the first 8 bytes of
/// `SHA-256("pill.push.keyid.v1\0" || device_pub)`, 16 lowercase hex.
pub fn push_key_id(device_pub: &[u8; 32]) -> String {
    let digest = Sha256::new().chain_update(KEY_ID_CONTEXT).chain_update(device_pub).finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The collapse id a push carries to the relay (and so to APNs and FCM):
/// opaque, never the notification's own (`ask:ask_…` would say an ask's id
/// and kind to them). The first 16 bytes of
/// `HMAC-SHA256(key = device_pub, "pill.push.collapse.v1\0" || collapse_id)`,
/// 32 lowercase hex: the same for one device and one notification, so a
/// later push still takes an earlier one's place, and another device's is
/// another. The real collapse id stays inside the sealed envelope.
pub fn relay_collapse_id(device_pub: &[u8; 32], collapse_id: &str) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, device_pub);
    let mut context = ring::hmac::Context::with_key(&key);
    context.update(COLLAPSE_CONTEXT);
    context.update(collapse_id.as_bytes());
    context.sign().as_ref()[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a push key is one a device can be sealed for: a low-order
/// X25519 point agrees on all zeros with any key, so it is refused when the
/// device registers rather than at every notification.
pub fn push_key_ok(device_pub: &[u8; 32]) -> bool {
    let probe = StaticSecret::from([0x5a; 32]);
    !probe.diffie_hellman(&PublicKey::from(*device_pub)).to_bytes().iter().all(|b| *b == 0)
}

/// Whether a hub id or a device id may go into the key derivation: 1 to
/// 128 printable ASCII characters, no space (as M2's readers check).
fn context_ok(part: &str) -> bool {
    (1..=128).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_graphic())
}

/// `"pill.push.v1\0" || hub_id || "\0" || device_id`.
fn info(hub_id: &str, device_id: &str) -> Vec<u8> {
    let mut info = Vec::with_capacity(INFO_CONTEXT.len() + hub_id.len() + 1 + device_id.len());
    info.extend_from_slice(INFO_CONTEXT);
    info.extend_from_slice(hub_id.as_bytes());
    info.push(0);
    info.extend_from_slice(device_id.as_bytes());
    info
}

/// The AEAD key for an agreed secret.
fn aead_key(shared: &[u8; 32], eph_pk: &[u8; 32], device_pub: &[u8; 32], info: &[u8]) -> Result<LessSafeKey, PushCryptoError> {
    if shared.iter().all(|b| *b == 0) {
        return Err(PushCryptoError::ZeroShared);
    }
    let salt: [u8; 32] = Sha256::new().chain_update(eph_pk).chain_update(device_pub).finalize().into();
    let mut okm = Zeroizing::new([0u8; 32]);
    hkdf::Hkdf::<Sha256>::new(Some(&salt), shared).expand(info, okm.as_mut()).map_err(|_| PushCryptoError::Envelope)?;
    let unbound = UnboundKey::new(&AES_256_GCM, okm.as_ref()).map_err(|_| PushCryptoError::Envelope)?;
    Ok(LessSafeKey::new(unbound))
}

/// Seals `plaintext` for the device whose push key is `device_pub`, with a
/// fresh ephemeral key and nonce: the envelope's raw bytes.
pub fn seal(device_pub: &[u8; 32], hub_id: &str, device_id: &str, plaintext: &[u8]) -> Result<Vec<u8>, PushCryptoError> {
    let mut eph = Zeroizing::new([0u8; 32]);
    let mut nonce = [0u8; 12];
    getrandom::fill(eph.as_mut()).map_err(|_| PushCryptoError::Random)?;
    getrandom::fill(&mut nonce).map_err(|_| PushCryptoError::Random)?;
    seal_with(&eph, &nonce, device_pub, hub_id, device_id, plaintext)
}

/// As [`seal`], with the ephemeral secret and the nonce given: for test
/// vectors.
pub fn seal_with(eph_sk: &[u8; 32], nonce: &[u8; 12], device_pub: &[u8; 32], hub_id: &str, device_id: &str, plaintext: &[u8]) -> Result<Vec<u8>, PushCryptoError> {
    if ENVELOPE_OVERHEAD + plaintext.len() > PUSH_ENVELOPE_MOST {
        return Err(PushCryptoError::TooLarge);
    }
    if !context_ok(hub_id) || !context_ok(device_id) {
        return Err(PushCryptoError::Envelope);
    }
    let secret = StaticSecret::from(*eph_sk);
    let eph_pk = PublicKey::from(&secret).to_bytes();
    let shared = Zeroizing::new(secret.diffie_hellman(&PublicKey::from(*device_pub)).to_bytes());
    let info = info(hub_id, device_id);
    let key = aead_key(&shared, &eph_pk, device_pub, &info)?;
    let mut sealed = plaintext.to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(*nonce), Aad::from(&info), &mut sealed).map_err(|_| PushCryptoError::Envelope)?;
    let mut out = Vec::with_capacity(ENVELOPE_OVERHEAD + plaintext.len());
    out.push(ENVELOPE_VERSION);
    out.extend_from_slice(&eph_pk);
    out.extend_from_slice(nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Opens an envelope with the device's secret: what the apps do. The hub
/// never holds a device's secret; this is for tests and for checking that
/// the hub's envelopes open.
pub fn open(device_sk: &[u8; 32], hub_id: &str, device_id: &str, envelope: &[u8]) -> Result<Vec<u8>, PushCryptoError> {
    if envelope.len() < ENVELOPE_OVERHEAD || envelope.len() > MAX_ENVELOPE || envelope[0] != ENVELOPE_VERSION || !context_ok(hub_id) || !context_ok(device_id) {
        return Err(PushCryptoError::Envelope);
    }
    let eph_pk: [u8; 32] = envelope[1..33].try_into().map_err(|_| PushCryptoError::Envelope)?;
    let nonce: [u8; 12] = envelope[33..45].try_into().map_err(|_| PushCryptoError::Envelope)?;
    let secret = StaticSecret::from(*device_sk);
    let device_pub = PublicKey::from(&secret).to_bytes();
    let shared = Zeroizing::new(secret.diffie_hellman(&PublicKey::from(eph_pk)).to_bytes());
    let info = info(hub_id, device_id);
    let key = aead_key(&shared, &eph_pk, &device_pub, &info)?;
    let mut sealed = envelope[45..].to_vec();
    let plain = key.open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(&info), &mut sealed).map_err(|_| PushCryptoError::Envelope)?;
    Ok(plain.to_vec())
}

/// The longest prefix of `text` of at most `most` bytes that ends on a
/// character's boundary.
fn cut_utf8(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let mut end = most;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A notification sealed for one device: its JSON, with the body (then the
/// title, then the project's name) cut on a character boundary, with `…`,
/// until the envelope fits [`PUSH_ENVELOPE_MOST`].
pub fn seal_notification(device_pub: &[u8; 32], hub_id: &str, device_id: &str, payload: &ClientNotification) -> Result<Vec<u8>, PushCryptoError> {
    let budget = PUSH_ENVELOPE_MOST - ENVELOPE_OVERHEAD;
    let fitted = fit(payload, budget).ok_or(PushCryptoError::TooLarge)?;
    seal(device_pub, hub_id, device_id, &fitted)
}

/// The payload's JSON within `budget` bytes, its longer words cut; none if
/// even cut it does not fit.
pub fn fit(payload: &ClientNotification, budget: usize) -> Option<Vec<u8>> {
    let mut payload = payload.clone();
    let json = |p: &ClientNotification| serde_json::to_vec(p).unwrap_or_default();
    let mut bytes = json(&payload);
    if bytes.len() <= budget {
        return Some(bytes);
    }
    for _ in 0..3 {
        for field in 0..3 {
            let over = bytes.len().saturating_sub(budget);
            if over == 0 {
                return Some(bytes);
            }
            let text = match field {
                0 => &mut payload.body,
                1 => &mut payload.title,
                _ => match payload.project_name.as_mut() {
                    Some(name) => name,
                    None => continue,
                },
            };
            if text.is_empty() {
                continue;
            }
            // `…` is three bytes; JSON may escape a few more, so cut a margin.
            let keep = text.len().saturating_sub(over + 8);
            let cut = cut_utf8(text, keep).to_owned();
            *text = if cut.is_empty() { String::new() } else { format!("{cut}…") };
            bytes = json(&payload);
        }
    }
    (bytes.len() <= budget).then_some(bytes)
}

/// A push request's priority, as the relay reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushPriority {
    High,
    Normal,
    Silent,
}

impl PushPriority {
    pub fn as_str(self) -> &'static str {
        match self {
            PushPriority::High => "high",
            PushPriority::Normal => "normal",
            PushPriority::Silent => "silent",
        }
    }

    fn tag(self) -> u8 {
        match self {
            PushPriority::High => 0x01,
            PushPriority::Normal => 0x02,
            PushPriority::Silent => 0x03,
        }
    }
}

fn provider_tag(provider: PushProvider) -> u8 {
    match provider {
        PushProvider::Apns => 0x01,
        PushProvider::Fcm => 0x02,
    }
}

fn environment_tag(environment: PushEnvironment) -> u8 {
    match environment {
        PushEnvironment::Production => 0x01,
        PushEnvironment::Sandbox => 0x02,
    }
}

/// One push to the relay, before it is signed.
#[derive(Clone)]
pub struct PushParams {
    pub provider: PushProvider,
    pub environment: PushEnvironment,
    pub priority: PushPriority,
    pub ttl_secs: u32,
    pub device_token: Zeroizing<String>,
    /// The envelope's raw bytes.
    pub ciphertext: Vec<u8>,
    pub collapse_id: Option<String>,
    pub topic: Option<String>,
}

impl std::fmt::Debug for PushParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushParams").field("provider", &self.provider).field("priority", &self.priority).finish_non_exhaustive()
    }
}

/// The bytes a hub signs for a push (`pill.link push v1`): the relay's
/// canonical origin (its first 255 bytes, length first), the clock, the
/// nonce, the hub's key, the provider, environment and priority, the time
/// to live, then the SHA-256 of the token, the envelope, the collapse id
/// and the topic (each empty when none).
pub fn push_sign_message(origin: &str, ts: u64, nonce: &[u8; 16], hub_key: &[u8; 32], params: &PushParams) -> Vec<u8> {
    let origin = &origin.as_bytes()[..origin.len().min(MAX_ORIGIN)];
    let digest = |bytes: &[u8]| -> [u8; 32] { Sha256::digest(bytes).into() };
    let mut message = Vec::with_capacity(PUSH_SIGN_CONTEXT.len() + 2 + origin.len() + 8 + 16 + 32 + 7 + 4 * 32);
    message.extend_from_slice(PUSH_SIGN_CONTEXT);
    message.extend_from_slice(&(origin.len() as u16).to_be_bytes());
    message.extend_from_slice(origin);
    message.extend_from_slice(&ts.to_be_bytes());
    message.extend_from_slice(nonce);
    message.extend_from_slice(hub_key);
    message.push(provider_tag(params.provider));
    message.push(environment_tag(params.environment));
    message.push(params.priority.tag());
    message.extend_from_slice(&params.ttl_secs.to_be_bytes());
    message.extend_from_slice(&digest(params.device_token.as_bytes()));
    message.extend_from_slice(&digest(&params.ciphertext));
    message.extend_from_slice(&digest(params.collapse_id.as_deref().unwrap_or("").as_bytes()));
    message.extend_from_slice(&digest(params.topic.as_deref().unwrap_or("").as_bytes()));
    message
}

/// The JSON body of `POST /v1/push/send`, signed: what the relay takes.
/// It holds the device's token: never logged.
pub fn signed_request(signing: &SigningKey, origin: &str, ts: u64, nonce: &[u8; 16], params: &PushParams) -> Zeroizing<String> {
    let hub_key = signing.verifying_key().to_bytes();
    let message = push_sign_message(origin, ts, nonce, &hub_key, params);
    let sig = signing.sign(&message).to_bytes();
    let mut body = serde_json::json!({
        "v": 1,
        "origin": origin,
        "hub_key": URL_SAFE_NO_PAD.encode(hub_key),
        "ts": ts,
        "nonce": URL_SAFE_NO_PAD.encode(nonce),
        "provider": params.provider.as_str(),
        "environment": params.environment.as_str(),
        "device_token": params.device_token.as_str(),
        "ciphertext": URL_SAFE_NO_PAD.encode(&params.ciphertext),
        "priority": params.priority.as_str(),
        "ttl_secs": params.ttl_secs,
        "sig": URL_SAFE_NO_PAD.encode(sig),
    });
    if let Some(collapse) = &params.collapse_id {
        body["collapse_id"] = serde_json::json!(collapse);
    }
    if let Some(topic) = &params.topic {
        body["topic"] = serde_json::json!(topic);
    }
    Zeroizing::new(body.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(text: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD.decode(text).unwrap()
    }

    fn key32(text: &str) -> [u8; 32] {
        b64(text).try_into().unwrap()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
    }

    /// Wave M2's shared vectors, read from the one file every side checks
    /// (`pill/mobile/test-vectors/push-e2e-vectors.json`): the same
    /// envelope, byte for byte, as TypeScript, Swift and Kotlin.
    const SHARED: &str = include_str!("../../../mobile/test-vectors/push-e2e-vectors.json");

    fn shared() -> serde_json::Value {
        serde_json::from_str(SHARED).unwrap()
    }

    fn text<'a>(v: &'a serde_json::Value, key: &str) -> &'a str {
        v[key].as_str().unwrap_or_else(|| panic!("{key} in {}", v["name"]))
    }

    /// Every vector opens to its plaintext; each the hub could send (under
    /// its 2800-byte ceiling, with an ephemeral key it would make) seals to
    /// it byte for byte.
    #[test]
    fn envelopes_match_all_the_shared_vectors_byte_for_byte() {
        let all = shared();
        let vectors = all["vectors"].as_array().unwrap();
        let names: Vec<&str> = vectors.iter().map(|v| text(v, "name")).collect();
        for name in ["ask_blocking_quick_approve", "thread_done_unicode", "dismiss", "eph_pk_msb_set", "max_envelope_3072"] {
            assert!(names.contains(&name), "{name} is pinned");
        }
        for v in vectors {
            let name = text(v, "name");
            let device_pub = key32(text(v, "device_pk"));
            let device_sk = key32(text(v, "device_sk"));
            assert_eq!(PublicKey::from(&StaticSecret::from(device_sk)).to_bytes(), device_pub, "{name}");
            assert_eq!(push_key_id(&device_pub), text(v, "push_key_id"), "{name}");
            assert!(push_key_ok(&device_pub), "{name}");
            let ct = b64(text(v, "ct"));
            let (hub_id, device_id) = (text(v, "hub_id"), text(v, "device_id"));
            assert_eq!(open(&device_sk, hub_id, device_id, &ct).unwrap(), text(v, "plaintext").as_bytes(), "{name} opens");
            let canonical_eph = PublicKey::from(&StaticSecret::from(key32(text(v, "eph_sk")))).to_bytes()[..] == ct[1..33];
            if ct.len() <= PUSH_ENVELOPE_MOST && canonical_eph && v["reseal"].as_bool() != Some(false) {
                let nonce: [u8; 12] = b64(text(v, "nonce")).try_into().unwrap();
                let sealed = seal_with(&key32(text(v, "eph_sk")), &nonce, &device_pub, hub_id, device_id, text(v, "plaintext").as_bytes()).unwrap();
                assert_eq!(URL_SAFE_NO_PAD.encode(&sealed), text(v, "ct"), "{name} seals byte for byte");
            } else {
                assert!(ct.len() > PUSH_ENVELOPE_MOST || name == "eph_pk_msb_set", "{name} is resealed unless it cannot be");
            }
        }
    }

    /// IM-1/IM-3: the In-app vector every device checks is the hub's own
    /// notification of the assistant's message: the payload it builds (its
    /// category's kind, the assistant's name, the chat's link and collapse id,
    /// the unread badge, the chat's sound, the lock-screen reply) fits to the
    /// vector's plaintext and seals to its envelope, byte for byte.
    #[test]
    fn the_in_app_vector_is_the_hubs_own_notification_byte_for_byte() {
        use pill_proto::notifications::{NotificationCategory, NotificationSound, QuickReply};
        let all = shared();
        let v = all["vectors"].as_array().unwrap().iter().find(|v| v["name"] == "in_app_assistant_quick_reply").expect("the In-app vector is pinned");
        // The vector's assistant is a fixture, not a ULID: its link and
        // collapse id are written as the hub's helpers write a real one's.
        let real = pill_proto::ThreadId::parse("thr_01JD0000000000000000000003").unwrap();
        assert_eq!(crate::in_app::notification_link(Some(&real), real.as_str()), Some(format!("pill://thread/{real}")));
        assert_eq!(crate::in_app::notification_collapse_id(&real), format!("in_app:{real}"));
        let assistant = "thr_01M9V5TESTASSISTANT0000000";
        let ours = ClientNotification {
            v: 1,
            id: "ntf_01M9V5TEST0000000000000006".into(),
            kind: NotificationCategory::InAppAssistant.kind().into(),
            title: "Robin".into(),
            body: "New message".into(),
            project_id: None,
            project_name: None,
            deep_link: Some(format!("pill://thread/{assistant}")),
            collapse_id: Some(format!("in_app:{assistant}")),
            badge: Some(2),
            sound: Some(NotificationSound::Subtle.wire().into()),
            quick_approve: None,
            quick_reply: Some(QuickReply { channel: crate::in_app::NAME.into(), reply_label: "Reply".into(), placeholder: "Message Robin".into() }),
            channel: None,
        };
        let plain = fit(&ours, PUSH_ENVELOPE_MOST - ENVELOPE_OVERHEAD).expect("fits uncut");
        assert_eq!(std::str::from_utf8(&plain).unwrap(), text(v, "plaintext"));
        assert_eq!(serde_json::from_str::<ClientNotification>(text(v, "plaintext")).unwrap(), ours, "reads back as the hub built it");
        let nonce: [u8; 12] = b64(text(v, "nonce")).try_into().unwrap();
        let sealed = seal_with(&key32(text(v, "eph_sk")), &nonce, &key32(text(v, "device_pk")), text(v, "hub_id"), text(v, "device_id"), &plain).unwrap();
        assert_eq!(URL_SAFE_NO_PAD.encode(&sealed), text(v, "ct"));
    }

    /// Every envelope the shared vectors refuse, this side refuses.
    #[test]
    fn every_envelope_the_shared_vectors_refuse_is_refused() {
        let all = shared();
        for v in all["invalid"].as_array().unwrap() {
            let name = text(v, "name");
            let device_sk = key32(text(v, "device_sk"));
            let opened = URL_SAFE_NO_PAD.decode(text(v, "ct")).ok().and_then(|ct| open(&device_sk, text(v, "hub_id"), text(v, "device_id"), &ct).ok());
            assert!(opened.is_none(), "{name} ({}) must be refused", text(v, "reason"));
        }
    }

    struct Vector {
        device_sk: &'static str,
        device_pk: &'static str,
        hub_id: &'static str,
        device_id: &'static str,
        ct: &'static str,
    }

    const VECTORS: [Vector; 1] = [Vector {
        device_sk: "P9SMfY30ZCjJYoUBKB54g72mwrBECJknobpNkbCluK0",
        device_pk: "QTLpiZB5Ff1dR348UI3JjZqX0gs7XzT6KAEgXyzncgs",
        hub_id: "abcdefghijklmnopqrstuvwxyz234567",
        device_id: "dev_01M9V5TESTDEVICE00000000",
        ct: "AeiJLC7R1FU1jx3wyGWiyMkHe1E3kHBiEeTBiW5q2iZ8n1A_sNKBOwu78mrgAPn8l_Ou4b4JWcPIk_hB3fTFowlo9WrTufqYRfMRyQ0kh0GzzrUuDahtuTdquCSY97plLs4T2tmi5Bhz8_02sxkis83_I193yC5lQ_jidJxgEMekEumF89yJxWC4WYUKYPXXOMMLBgERe8M2tf-ou180R_H0_YAXaDY1nHxPTOEU6QcLfmp0d7v9ihdq8iyzSH2qE_P7hD_FCMJLuvjj-NUs-DBMCQCeFqejdcWLsZSbGltqjUotOzHcVwMWn5Aekf8RIR0Zq86RGYp3GoR-oRQZU48jocej4Go_g5Z3QjtudmFtqmVfp3yjLZ1DBPiDk_L_bx5h3M4ZO13bKGKlhHHrGzDjKhuAHaV3znrNR0AWFhdoSCNcOimY2NkpBStx3w",
    }];

    #[test]
    fn a_tampered_or_misaddressed_envelope_does_not_open() {
        let v = &VECTORS[0];
        let sk = key32(v.device_sk);
        let good = b64(v.ct);
        for at in [0usize, 1, 33, 45, good.len() - 1] {
            let mut bad = good.clone();
            bad[at] ^= 0x01;
            assert!(open(&sk, v.hub_id, v.device_id, &bad).is_err(), "byte {at}");
        }
        assert!(open(&sk, "another-hub", v.device_id, &good).is_err());
        assert!(open(&sk, v.hub_id, "dev_other", &good).is_err());
        assert!(open(&sk, v.hub_id, v.device_id, &good[..44]).is_err());
        // An all-zero ephemeral key agrees on all zeros: refused both ways.
        let mut zero = good.clone();
        zero[1..33].fill(0);
        assert_eq!(open(&sk, v.hub_id, v.device_id, &zero), Err(PushCryptoError::ZeroShared));
        assert_eq!(seal_with(&[7u8; 32], &[0u8; 12], &[0u8; 32], "h", "d", b"{}"), Err(PushCryptoError::ZeroShared));
        assert!(read_push_key("short").is_err());
        // Low-order keys are refused at registration.
        assert!(!push_key_ok(&[0u8; 32]));
        let mut one = [0u8; 32];
        one[0] = 1;
        assert!(!push_key_ok(&one));
        assert!(push_key_ok(&key32(v.device_pk)));
        assert!(read_push_key(&format!("{}=", &v.device_pk[..42])).is_err());
    }

    #[test]
    fn a_fresh_envelope_opens_and_is_never_the_same_twice() {
        let sk = [9u8; 32];
        let pk = PublicKey::from(&StaticSecret::from(sk)).to_bytes();
        let a = seal(&pk, "hub", "dev", b"{\"v\":1}").unwrap();
        let b = seal(&pk, "hub", "dev", b"{\"v\":1}").unwrap();
        assert_ne!(a, b);
        assert_eq!(open(&sk, "hub", "dev", &a).unwrap(), b"{\"v\":1}");
        assert_eq!(seal(&pk, "hub", "dev", &vec![b'x'; MAX_ENVELOPE]), Err(PushCryptoError::TooLarge));
        // The send ceiling: the most plaintext that fits goes, a byte more does not.
        let most = PUSH_ENVELOPE_MOST - ENVELOPE_OVERHEAD;
        assert_eq!(seal(&pk, "hub", "dev", &vec![b'x'; most]).unwrap().len(), PUSH_ENVELOPE_MOST);
        assert_eq!(seal(&pk, "hub", "dev", &vec![b'x'; most + 1]), Err(PushCryptoError::TooLarge));
        // Encoded, it stays well inside APNs' and FCM's 4 KiB with the relay's JSON around it.
        assert!(URL_SAFE_NO_PAD.encode(vec![0u8; PUSH_ENVELOPE_MOST]).len() <= 3734);
    }

    #[test]
    fn the_relay_sees_an_opaque_collapse_id_per_device() {
        let (a, b) = ([1u8; 32], [2u8; 32]);
        let id = relay_collapse_id(&a, "ask:ask_01JD0000000000000000000004");
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')), "{id}");
        assert!(!id.contains("ask"));
        assert_eq!(id, relay_collapse_id(&a, "ask:ask_01JD0000000000000000000004"), "the same for one device");
        assert_ne!(id, relay_collapse_id(&b, "ask:ask_01JD0000000000000000000004"), "another device's is another");
        assert_ne!(id, relay_collapse_id(&a, "ask:ask_01JD0000000000000000000005"));
    }

    #[test]
    fn a_long_notification_is_cut_on_a_character_to_fit() {
        let sk = [5u8; 32];
        let pk = PublicKey::from(&StaticSecret::from(sk)).to_bytes();
        let payload = ClientNotification {
            v: 1,
            id: "ntf_1".into(),
            kind: "agent_ping".into(),
            title: "é".repeat(600),
            body: "🚀".repeat(2000),
            project_id: None,
            project_name: Some("p".into()),
            deep_link: None,
            collapse_id: None,
            badge: None,
            sound: Some("default".into()),
            quick_approve: None,
            quick_reply: None,
            channel: None,
        };
        let envelope = seal_notification(&pk, "hub", "dev", &payload).unwrap();
        assert!(envelope.len() <= PUSH_ENVELOPE_MOST, "{}", envelope.len());
        assert!(envelope.len() > PUSH_ENVELOPE_MOST - 200, "cut only as far as it must: {}", envelope.len());
        let opened: ClientNotification = serde_json::from_slice(&open(&sk, "hub", "dev", &envelope).unwrap()).unwrap();
        assert!(opened.body.ends_with('…') && opened.body.chars().filter(|c| *c == '🚀').count() > 100);
        assert_eq!(opened.id, "ntf_1");
        // A short one goes whole.
        let short = ClientNotification { title: "Hi".into(), body: "There".into(), ..payload };
        assert_eq!(fit(&short, 3000).unwrap(), serde_json::to_vec(&short).unwrap());
    }

    #[allow(clippy::too_many_arguments)]
    fn params(provider: PushProvider, environment: PushEnvironment, priority: PushPriority, ttl: u32, token: &str, ct: &str, collapse: Option<&str>, topic: Option<&str>) -> PushParams {
        PushParams {
            provider,
            environment,
            priority,
            ttl_secs: ttl,
            device_token: Zeroizing::new(token.to_owned()),
            ciphertext: b64(ct),
            collapse_id: collapse.map(str::to_owned),
            topic: topic.map(str::to_owned),
        }
    }

    /// Wave M1's shared vectors (pill-link `crates/protocol/src/push_vectors.json`):
    /// the signed message and the signature, byte for byte as the relay
    /// (TypeScript and Rust) checks them.
    #[test]
    fn relay_requests_match_the_shared_vectors_byte_for_byte() {
        let signing = SigningKey::from_bytes(&[0x07; 32]);
        let p = params(PushProvider::Fcm, PushEnvironment::Sandbox, PushPriority::Silent, 0, "fMEP0vJqS0:APA91bH-token_value.with:colons", "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyAhIiMkJSYnKCkqKywt", None, None);
        let nonce: [u8; 16] = b64("_v7-_v7-_v7-_v7-_v7-_g").try_into().unwrap();
        let message = push_sign_message("https://relay.example.com:8443", 1797282012345, &nonce, &signing.verifying_key().to_bytes(), &p);
        assert_eq!(hex(&message), "70696c6c2e6c696e6b207075736820763100001e68747470733a2f2f72656c61792e6578616d706c652e636f6d3a38343433000001a2765b1cb9fefefefefefefefefefefefefefefefeea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c0202030000000048c14b960678da251785977e462e5d65fcfda0011fdad089f732ae6a682356927210d8a03cdff8a584b33bf76cff0d6793503861b1e6c2e6b4d44fcfb839efd7e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        let body: serde_json::Value = serde_json::from_str(&signed_request(&signing, "https://relay.example.com:8443", 1797282012345, &nonce, &p)).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "v": 1, "origin": "https://relay.example.com:8443", "hub_key": "6kpsY-KcUgq-9VB7Ey7F-ZVHdq6-vnuSQh7qaRRG0iw", "ts": 1797282012345u64,
                "nonce": "_v7-_v7-_v7-_v7-_v7-_g", "provider": "fcm", "environment": "sandbox", "device_token": "fMEP0vJqS0:APA91bH-token_value.with:colons",
                "ciphertext": "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyAhIiMkJSYnKCkqKywt", "priority": "silent", "ttl_secs": 0,
                "sig": "87XfBaLs7Ly3DlzsaZgp8qg8HgicJBqv7aXsk_C-EeYhjClUwACCMHtcta7XcOCdov5nCFmVK07CQl1DZPXEAA"
            })
        );

        let signing = SigningKey::from_bytes(&[0x42; 32]);
        let p = params(
            PushProvider::Apns,
            PushEnvironment::Production,
            PushPriority::High,
            3600,
            &"a1".repeat(32),
            "WltcXV5fYGFiY2RlZmdoaWprbG1ub3BxcnN0dXZ3eHl6e3x9fn-AgYKDhIWGh4iJiouMjY6PkJGSk5SVlpeYmZqbnJ2en6ChoqOkpaanqKmqq6ytrq-wsbKztLW2t7i5uru8vb6_wMHCw8TFxsfIycrLzM3Oz9DR",
            Some("thread-01"),
            Some("dev.pill.app"),
        );
        let body: serde_json::Value = serde_json::from_str(&signed_request(&signing, "https://pill.link", 1797282000000, &[0x07; 16], &p)).unwrap();
        assert_eq!(body["hub_key"], "IVL40Zt5HSRFMkLhXy6rbLfP-ntqXtMAl5YOBpiB2xI");
        assert_eq!(body["nonce"], "BwcHBwcHBwcHBwcHBwcHBw");
        assert_eq!(body["collapse_id"], "thread-01");
        assert_eq!(body["topic"], "dev.pill.app");
        assert_eq!(body["sig"], "voKnz4Hud3VfOa5z09SONq94il-LDuSd5PVQOfSY0kM_VsBVdw7tvUFmZtJxAnHcEO7sRWMVzy-6qpqK3pEGDw");
        assert_eq!(unhex(&hex(&message)).len(), message.len());
        assert!(!format!("{p:?}").contains("a1a1"), "a token never prints");
    }
}
