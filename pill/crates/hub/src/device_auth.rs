//! A browser signed in with no bearer token a page can read (SEC-5C, audit
//! finding M-24; the feature `web_token_hardening`,
//! [`pill_proto::features::WEB_TOKEN_HARDENING_FEATURE`]).
//!
//! A device is paired with a token of its own, and says it in its hello. A
//! phone keeps it in its Keychain or Keystore and the desktop app in the
//! system's key store; a browser has neither, and kept it in `localStorage`,
//! which any script of the page reads and carries off. Two ways in stand in
//! its place there, each good only for a device that is paired and has its
//! access, as the record says at that moment:
//!
//! - **A session**, for a page this hub serves. Half of it is a cookie no
//!   script reads (`HttpOnly`, `SameSite=Strict`, and `Secure` over https);
//!   the other half (the *bind*) is kept by the page. Neither opens anything
//!   alone. The bind is there because a cookie knows no port: one set by
//!   `http://localhost:7420` is sent to every other server on that machine
//!   too (a dev server an agent started, say), and what such a server is sent
//!   must not open the hub. A page trades the two for an access token, good
//!   for one hello within a minute, which is all it ever holds.
//! - **A key**, for a page that is not this hub's (`app.pill.link`, a line
//!   through the relay, another of the hub's addresses). The browser makes a
//!   P-256 key it cannot hand out and signs each line's challenge with it.
//!
//! What is kept is kept in `keys.db`: a session's digest, a key's public half.
//! Nothing here is a secret that opens anything. The device's own token is
//! still taken, so no device is signed out by any of this. Nor is one by the
//! feature being turned off: no session is begun and no key taken then, but a
//! session given before is still good, as over plain http it is all a browser
//! has.
//!
//! A line let in by either gives the device no further way in: only the
//! device's own token has a key kept ([`DeviceAuth::keep_key`]). A script that
//! runs in the page has both ways at hand, and could otherwise have a key of
//! its own kept, to use from elsewhere once the page is closed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use pill_proto::client::{device_proof_message, DeviceKeyAdd, DeviceKeyKept, DeviceProof};
use pill_proto::{DeviceId, Millis};
use sha2::{Digest, Sha256};

use crate::front::Head;
use crate::keys::{digest, random_hex, DeviceSession, Keys, PairedDevice, Turning};
use crate::record::Record;

/// Every path here begins so.
pub const PATH_PREFIX: &str = "/session/";

/// The header a page says its half of the session in: 64 hex digits. No other
/// site's page can send it, as the hub answers no preflight here.
pub const BIND_HEADER: &str = "x-pill-bind";
/// The header a page says its device's token in, once, to be given a session.
pub const TOKEN_HEADER: &str = "x-pill-token";

const MINUTE: Millis = 60_000;
const DAY: Millis = 24 * 60 * MINUTE;
/// How long an access token waits for its hello.
pub const ACCESS_LASTS: Millis = MINUTE;
/// The most access tokens one device has waiting: its oldest goes for one more.
const ACCESS_MOST: usize = 16;
/// How long a session not used lasts: as long as a browser keeps any cookie.
pub const SESSION_LASTS: Millis = 400 * DAY;
/// How long one cookie is used before another takes its place.
pub const SESSION_TURNS: Millis = 30 * DAY;
/// How long the cookie before is still taken once the next was used: another
/// tab may be asking with it. Until then it is as good as it was, as the answer
/// that said the next one may never have come.
pub const SESSION_OVERLAP: Millis = 10 * MINUTE;
/// The most sessions a device has: its oldest goes for one more. More than one,
/// as two tabs may be given one each at once.
pub const SESSIONS_MOST: usize = 4;
/// The most cookies of this hub's name one request is looked at for.
const COOKIES_MOST: usize = 4;

/// An access token waiting for its hello.
struct Access {
    device: DeviceId,
    ends: Millis,
}

pub struct DeviceAuth {
    keys: Arc<Keys>,
    record: Record,
    /// The hub offers it: nothing here answers otherwise.
    offered: bool,
    /// The hub's `hpk_` key: what a proof is made for.
    hub_key: String,
    /// By the token's digest. In memory alone: a hub that starts again has
    /// each page ask for another.
    access: Mutex<HashMap<String, Access>>,
}

impl std::fmt::Debug for DeviceAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceAuth").field("offered", &self.offered).finish_non_exhaustive()
    }
}

/// An answer to one of the `/session/` requests.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub cookie: Option<String>,
    pub body: serde_json::Value,
}

impl Answer {
    fn said(status: u16, why: &str) -> Answer {
        Answer { status, cookie: None, body: serde_json::json!({ "error": why }) }
    }

    /// The page has no session here, and asking again gives none: the one
    /// answer a page gives its session up on. `session` tells it from the 401
    /// of something in between.
    fn gone() -> Answer {
        Answer { status: 401, cookie: None, body: serde_json::json!({ "error": "no session of this page's", "session": "gone" }) }
    }
}

/// Whether `text` is `bytes` random bytes in hex, as this hub and its pages
/// write them.
fn is_hex(text: &str, bytes: usize) -> bool {
    text.len() == bytes * 2 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// What a session is kept as: both halves in one digest.
fn session_digest(cookie: &str, bind: &str) -> String {
    digest(&format!("pill-session-v1:{cookie}:{bind}"))
}

/// The cookie that takes `cookie`'s place: the same one each time it is worked
/// out. Neither the salt, which is all that is kept of it, nor the cookie
/// before says it alone.
fn next_cookie(cookie: &str, bind: &str, salt: &str) -> String {
    digest(&format!("pill-session-next-v1:{salt}:{cookie}:{bind}")).trim_start_matches("sha256:").to_owned()
}

/// Whether `bytes` are a point of P-256's curve, uncompressed, as a browser
/// exports one: `ring` reads a peer's key so before it agrees on anything.
fn is_point(bytes: &[u8]) -> bool {
    use ring::agreement::{agree_ephemeral, EphemeralPrivateKey, UnparsedPublicKey, ECDH_P256};
    if bytes.len() != 65 || bytes[0] != 4 {
        return false;
    }
    let Ok(own) = EphemeralPrivateKey::generate(&ECDH_P256, &ring::rand::SystemRandom::new()) else { return false };
    agree_ephemeral(own, &UnparsedPublicKey::new(&ECDH_P256, bytes), |_| ()).is_ok()
}

/// What a device's key is called: the first half of its digest.
fn key_name(public_key: &[u8]) -> String {
    Sha256::digest(public_key).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// What the Inbox says of a device's key replaced by the one called `name`,
/// its key and its words: seldom the browser's own doing, so the member is to
/// know, each time, and no thread puts it away
/// ([`pill_proto::DEVICE_KEY_NOTICE`]). The notice's key ends in random digits
/// of its own: the same key may be put back after the browser mended its own,
/// within one millisecond even, and a notice whose key was posted before is
/// dropped. It opens with words of the hub's own, which the Inbox and a phone
/// show as its title: the name is the device's to choose, so it comes after
/// them, as plain text ([`pill_proto::seen_device_name`]).
fn replaced_notice(device: &PairedDevice, name: &str, at: Millis) -> (String, String) {
    // With none to be had, `at` alone still tells all but those apart.
    let once = random_hex(8).unwrap_or_default();
    let key = format!("{}{}:{name}:{at}:{once}", pill_proto::DEVICE_KEY_NOTICE, device.id);
    let text = format!("A device's sign-in key was replaced\n\n{} has a new key to sign in to this Pill with, in place of the one it had. If you did not expect this, remove that device in Settings, Devices, and pair it again.", pill_proto::seen_device_name(&device.name));
    (key, text)
}

/// Whether `sig` is the key's own over `message`: ECDSA P-256 with SHA-256, as
/// a browser's `crypto.subtle` signs.
fn signed(public_key: &[u8], message: &[u8], sig: &str) -> bool {
    let Ok(sig) = URL_SAFE_NO_PAD.decode(sig) else { return false };
    ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, public_key).verify(message, &sig).is_ok()
}

impl DeviceAuth {
    pub fn new(keys: Arc<Keys>, record: Record, offered: bool, hub_key: String) -> DeviceAuth {
        DeviceAuth { keys, record, offered, hub_key, access: Mutex::default() }
    }

    pub fn offered(&self) -> bool {
        self.offered
    }

    // ------------------------------------------------------------- the key

    /// A challenge for one line: 32 random bytes. None where proofs are not
    /// taken, or the system gave no random bytes.
    pub fn challenge(&self) -> Option<String> {
        if !self.offered {
            return None;
        }
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).ok()?;
        Some(URL_SAFE_NO_PAD.encode(bytes))
    }

    /// The device whose key signed `nonce` for this hub. Only that: whether it
    /// still has its access is the record's to say.
    pub fn proved(&self, proof: &DeviceProof, nonce: &str) -> Result<Option<DeviceId>, String> {
        if !self.offered {
            return Ok(None);
        }
        let Ok(device) = DeviceId::parse(&proof.device) else { return Ok(None) };
        let Some(public_key) = self.keys.device_key(&device)? else { return Ok(None) };
        let message = device_proof_message(&self.hub_key, device.as_str(), nonce);
        Ok((key_name(&public_key) == proof.key && signed(&public_key, &message, &proof.sig)).then_some(device))
    }

    /// Keeps the public half of `device`'s key, in place of any before, when
    /// the device's own token came with it. Not on the word of the line, which
    /// a session or the key before may have let in, nor on a signature by the
    /// key before: a script in the page can come by all three. The hub's log
    /// says each key kept, and the Inbox one that took another's place.
    pub async fn keep_key(&self, device: Option<&str>, key: &DeviceKeyAdd) -> DeviceKeyKept {
        let refused = |why: &str| DeviceKeyKept { error: Some(why.to_owned()), ..Default::default() };
        if !self.offered {
            return refused("this hub keeps no device keys");
        }
        let Some(Ok(device)) = device.map(DeviceId::parse) else { return refused("this line is no paired device's") };
        let public_key = match URL_SAFE_NO_PAD.decode(&key.public_key) {
            Ok(bytes) if is_point(&bytes) => bytes,
            _ => return refused("that is no device key"),
        };
        let own = match crate::clients::paired_device(&self.keys, &self.record, &key.token).await {
            Ok(Some(own)) if own.id == device => own,
            Ok(_) => {
                eprintln!("pill-hub: a key for device {device} was refused: its token did not come with it");
                return refused("a device's key is kept on its own token alone");
            }
            Err(why) => {
                eprintln!("pill-hub: a device's key was not kept: {why}");
                return refused("the key could not be kept just now");
            }
        };
        let name = key_name(&public_key);
        let now = self.record.now();
        let (notice, text) = replaced_notice(&own, &name, now);
        match self.keys.put_device_key(&device, &public_key, now, (&notice, &text)) {
            Ok(None) => eprintln!("pill-hub: device {device} signs in with a key of its own, {name}"),
            Ok(Some(before)) => {
                eprintln!("pill-hub: device {device} signs in with another key, {name}, in place of {}", key_name(&before));
                self.notices_told().await;
            }
            Err(why) => {
                eprintln!("pill-hub: a device's key was not kept: {why}");
                return refused("the key could not be kept just now");
            }
        }
        DeviceKeyKept { key: Some(name), hub_key: Some(self.hub_key.clone()), error: None }
    }

    /// Tells the member, in the Inbox, of each key replaced still owed them
    /// ([`Keys::device_notices_owed`]): as one is replaced, as the hub starts
    /// and by each minute's tick, until the record has it. Told with the
    /// feature off too: the key was replaced while it was on. One the record
    /// does not take holds up none of the others.
    pub(crate) async fn notices_told(&self) {
        // While the hub is moved, and after: the one left standing tells it.
        if self.keys.not_moving().is_err() {
            return;
        }
        let owed = match self.keys.device_notices_owed() {
            Ok(owed) => owed,
            Err(why) => return eprintln!("pill-hub: the notices owed of devices' keys were not read: {why}"),
        };
        for (key, text) in owed {
            if !self.record.owed_notice_told("a device's new key", &key, &text).await {
                continue;
            }
            if let Err(why) = self.keys.device_notice_settled(&key) {
                eprintln!("pill-hub: a notice of a device's new key was told and is still marked owed: {why}");
            }
        }
    }

    // --------------------------------------------------------- the session

    /// The device an access token was made for, once: it is gone after.
    pub fn take_access(&self, token: &str) -> Option<DeviceId> {
        if !token.starts_with(ACCESS_PREFIX) {
            return None;
        }
        let now = self.record.now();
        let mut held = self.access.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.remove(&digest(token)).filter(|access| access.ends > now).map(|access| access.device)
    }

    fn give_access(&self, device: &DeviceId, now: Millis) -> Result<serde_json::Value, String> {
        let token = format!("{ACCESS_PREFIX}{}", random_hex(32)?);
        let mut held = self.access.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.retain(|_, access| access.ends > now);
        let mut own: Vec<(Millis, String)> = held.iter().filter(|(_, access)| &access.device == device).map(|(at, access)| (access.ends, at.clone())).collect();
        own.sort();
        for (_, oldest) in own.iter().take((own.len() + 1).saturating_sub(ACCESS_MOST)) {
            held.remove(oldest);
        }
        held.insert(digest(&token), Access { device: device.clone(), ends: now + ACCESS_LASTS });
        Ok(serde_json::json!({ "token": token, "expires_ms": ACCESS_LASTS }))
    }

    /// The name of this hub's cookie for the page of `bind`. It says which
    /// hub's it is, as two hubs on one machine share a cookie jar whatever
    /// their ports, and whose half it goes with: two tabs that each begin a
    /// session at once then never hold one's half and the other's cookie. Over
    /// https its prefix has the browser hold it to this very host, `Secure`.
    fn cookie_name(&self, https: bool, bind: &str) -> String {
        let short = |text: &str, bytes: usize| -> String { Sha256::digest(text.as_bytes()).iter().take(bytes).map(|b| format!("{b:02x}")).collect() };
        format!("{}pill_{}_{}", if https { "__Host-" } else { "" }, short(&self.hub_key, 8), short(&format!("pill-session-name-v1:{bind}"), 4))
    }

    fn cookie(&self, https: bool, bind: &str, value: &str, lasts: Millis) -> String {
        // Over plain http no prefix is to be had, so the path at least keeps
        // it from requests for anything else.
        let rest = if https { "Path=/; Secure" } else { "Path=/session" };
        format!("{}={value}; Max-Age={}; {rest}; HttpOnly; SameSite=Strict", self.cookie_name(https, bind), lasts / 1000)
    }

    /// The values of this hub's cookie for `bind` a request came with.
    fn cookies(&self, head: &Head, https: bool, bind: &str) -> Vec<String> {
        let name = self.cookie_name(https, bind);
        let said = head.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("cookie")).flat_map(|(_, v)| v.split(';'));
        said.filter_map(|pair| pair.trim().split_once('=')).filter(|(n, v)| *n == name && is_hex(v, 32)).map(|(_, v)| v.to_owned()).take(COOKIES_MOST).collect()
    }

    /// Answers `POST /session/start`, `/session/token` or `/session/end`.
    /// None where nothing here is offered and no browser has a session from
    /// when it was, or there is no such path.
    pub async fn answer(&self, head: &Head) -> Option<Answer> {
        let path = head.path.split('?').next().unwrap_or("/");
        let asked = path.strip_prefix(PATH_PREFIX)?;
        let taken = match asked {
            "start" => self.offered,
            // Read or not, there may be one.
            "token" | "end" => self.offered || self.keys.has_device_sessions().unwrap_or(true),
            _ => false,
        };
        if !taken {
            return None;
        }
        if head.method != "POST" {
            return Some(Answer::said(405, "ask with POST"));
        }
        // Only this hub's own page: another's, even one on this machine at
        // another port (which `SameSite` takes for the same site), is refused.
        let Some(https) = crate::origins::own_page(head) else { return Some(Answer::said(403, "only this hub's own page may ask")) };
        let bind = match head.header(BIND_HEADER) {
            Some(bind) if is_hex(bind, 32) => bind.to_owned(),
            _ => return Some(Answer::said(400, "the page's half of the session is missing")),
        };
        let answered = match asked {
            "start" => self.start(head, https, &bind).await,
            "token" => self.token(head, https, &bind).await,
            _ => self.end(head, https, &bind),
        };
        Some(answered.unwrap_or_else(|why| {
            eprintln!("pill-hub: a browser's session could not be read or kept: {why}");
            Answer::said(503, "the hub could not do that just now")
        }))
    }

    /// A session for the device whose token the page says.
    async fn start(&self, head: &Head, https: bool, bind: &str) -> Result<Answer, String> {
        let Some(token) = head.header(TOKEN_HEADER) else { return Ok(Answer::said(400, "the device's token is missing")) };
        let Some(device) = crate::clients::paired_device(&self.keys, &self.record, token).await? else {
            return Ok(Answer::said(401, "that token is no paired device's"));
        };
        let now = self.record.now();
        let cookie = random_hex(32)?;
        self.keys.put_device_session(&device.id, &session_digest(&cookie, bind), now, now + SESSION_LASTS, SESSIONS_MOST)?;
        let mut body = self.give_access(&device.id, now)?;
        body["device"] = device.id.as_str().into();
        Ok(Answer { status: 200, cookie: Some(self.cookie(https, bind, &cookie, SESSION_LASTS)), body })
    }

    /// An access token for the session whose two halves came.
    async fn token(&self, head: &Head, https: bool, bind: &str) -> Result<Answer, String> {
        let now = self.record.now();
        for cookie in self.cookies(head, https, bind) {
            let kept_as = session_digest(&cookie, bind);
            let Some(session) = self.keys.device_session(&kept_as, now)? else { continue };
            let Some(device) = self.live(&session.device).await? else {
                self.keys.remove_device_session(&kept_as)?;
                continue;
            };
            let next = match self.turned(&session, &kept_as, &cookie, bind, now) {
                Ok(Some(next)) => next,
                // Ended while the device was looked up.
                Ok(None) => continue,
                // The session is good all the same: its cookie is replaced the
                // next time it is asked with.
                Err(why) => {
                    eprintln!("pill-hub: a browser's session keeps its cookie for now: {why}");
                    None
                }
            };
            let cookie = next.map(|(next, ends)| self.cookie(https, bind, &next, ends - now));
            return Ok(Answer { status: 200, cookie, body: self.give_access(&device.id, now)? });
        }
        Ok(Answer::gone())
    }

    /// The cookie to take the place of a session's own, and when it ends:
    /// used a month, it is given the next with each answer until that one was
    /// used ([`Keys::turn_device_session`]). None: the session is no more.
    #[allow(clippy::type_complexity)]
    fn turned(&self, session: &DeviceSession, kept_as: &str, cookie: &str, bind: &str, now: Millis) -> Result<Option<Option<(String, Millis)>>, String> {
        if !session.turned && !session.follows && now - session.made_at < SESSION_TURNS {
            return Ok(Some(None));
        }
        let by = Turning { after: SESSION_TURNS, lasts: SESSION_LASTS, overlap: SESSION_OVERLAP, most: SESSIONS_MOST };
        let turned = self.keys.turn_device_session(kept_as, &random_hex(32)?, now, by, |salt| session_digest(&next_cookie(cookie, bind, salt), bind))?;
        Ok(turned.map(|next| next.map(|(salt, ends)| (next_cookie(cookie, bind, &salt), ends))))
    }

    /// Signed out here: the session goes, and its cookie.
    fn end(&self, head: &Head, https: bool, bind: &str) -> Result<Answer, String> {
        for cookie in self.cookies(head, https, bind) {
            self.keys.remove_device_session(&session_digest(&cookie, bind))?;
        }
        Ok(Answer { status: 200, cookie: Some(self.cookie(https, bind, "", 0)), body: serde_json::json!({}) })
    }

    /// The device, while it and its member have access as the record says now.
    pub async fn live(&self, device: &DeviceId) -> Result<Option<PairedDevice>, String> {
        crate::clients::paired_device_by_id(&self.keys, &self.record, device).await
    }
}

/// What an access token begins with: never a device's own, which is hex.
pub const ACCESS_PREFIX: &str = "pat_";

#[cfg(test)]
pub(crate) use tests::World as WorldForTests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;
    use pill_proto::command::{DevicePair, OnDevice};
    use pill_proto::{Actor, Command, Envelope, MemberId, Output};
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};

    const HUB: &str = "hpk_0123456789abcdef0123";
    pub(crate) const TOKEN: &str = "the-browsers-token";
    const HERE: &str = "http://localhost:7420";

    pub(crate) struct World {
        dir: std::path::PathBuf,
        pub(crate) auth: Arc<DeviceAuth>,
        clock: Arc<ManualClock>,
        owner: MemberId,
        device: DeviceId,
        _transcripts: crate::transcripts::Transcripts,
    }

    impl World {
        pub(crate) async fn new(name: &str) -> World {
            World::offering(name, true).await
        }

        async fn offering(name: &str, offered: bool) -> World {
            let dir = std::env::temp_dir().join(format!("pill-hub-device-auth-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(ManualClock::at(1_800_000_000_000));
            let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
            let (record, owner, transcripts) = crate::clients::workspace_for_tests(&dir, clock.clone());
            let auth = Arc::new(DeviceAuth::new(keys, record, offered, HUB.into()));
            let mut world = World { dir, auth, clock, device: DeviceId::parse("dev_01JD0000000000000000000001").unwrap(), owner, _transcripts: transcripts };
            world.device = world.pair("A browser", TOKEN).await;
            world
        }

        async fn pair(&self, name: &str, token: &str) -> DeviceId {
            let pair = DevicePair { id: None, name: name.into(), public_key: digest(token), node: None };
            let device = match self.send(&format!("pair-{name}"), Command::DevicePair(pair)).await {
                Output::Created { row } => DeviceId::parse(&row.id).unwrap(),
                other => panic!("{other:?}"),
            };
            crate::mirror(&self.auth.record, &self.auth.keys).await.unwrap();
            device
        }

        async fn send(&self, id: &str, command: Command) -> Output {
            self.auth.record.apply(Envelope::new(id.to_owned(), Actor::Member { member: self.owner.clone() }, command)).await.unwrap().output
        }

        async fn revoke(&self) {
            self.send("revoke", Command::DeviceRevoke(OnDevice { device: self.device.clone() })).await;
        }

        async fn ask(&self, what: &str, lines: &[(&str, &str)]) -> Answer {
            self.auth.answer(&head(what, HERE, "localhost:7420", lines)).await.expect("answered")
        }

        /// A session begun, and its cookie as a browser says it back.
        async fn started(&self, bind: &str) -> String {
            let answer = self.ask("start", &[(BIND_HEADER, bind), (TOKEN_HEADER, TOKEN)]).await;
            assert_eq!(answer.status, 200, "{answer:?}");
            said_back(&answer)
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn head(what: &str, origin: &str, host: &str, lines: &[(&str, &str)]) -> Head {
        let mut headers = vec![("Host".to_owned(), host.to_owned()), ("Origin".to_owned(), origin.to_owned())];
        headers.extend(lines.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())));
        Head { method: "POST".into(), path: format!("{PATH_PREFIX}{what}"), version: "HTTP/1.1".into(), headers }
    }

    /// `World`'s hub, with the feature turned off since.
    fn turned_off(w: &World) -> DeviceAuth {
        DeviceAuth::new(w.auth.keys.clone(), w.auth.record.clone(), false, HUB.into())
    }

    fn said_back(answer: &Answer) -> String {
        answer.cookie.as_deref().expect("a cookie").split(';').next().unwrap().to_owned()
    }

    fn access(answer: &Answer) -> String {
        answer.body["token"].as_str().expect("an access token").to_owned()
    }

    fn bind(n: u8) -> String {
        format!("{n:02x}").repeat(32)
    }

    #[tokio::test]
    async fn a_session_gives_an_access_token_good_for_one_hello_within_a_minute() {
        let w = World::new("access").await;
        let cookie = w.started(&bind(1)).await;
        let answer = w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", &cookie)]).await;
        assert_eq!((answer.status, answer.cookie.clone()), (200, None));
        let token = access(&answer);
        assert_eq!(w.auth.take_access(&token), Some(w.device.clone()));
        assert_eq!(w.auth.take_access(&token), None, "once");

        let late = access(&w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", &cookie)]).await);
        w.clock.advance(ACCESS_LASTS);
        assert_eq!(w.auth.take_access(&late), None, "and within its minute");
        assert_eq!(w.auth.take_access(TOKEN), None, "a device's own token is none");
    }

    /// The reason the cookie is only half: every server on the machine is
    /// sent it, whatever its port.
    #[tokio::test]
    async fn neither_half_of_a_session_opens_anything_alone() {
        let w = World::new("halves").await;
        let cookie = w.started(&bind(1)).await;
        assert_eq!(w.ask("token", &[(BIND_HEADER, &bind(2)), ("Cookie", &cookie)]).await.status, 401, "the cookie with another bind");
        assert_eq!(w.ask("token", &[("Cookie", &cookie)]).await.status, 400, "the cookie alone");
        let alone = w.ask("token", &[(BIND_HEADER, &bind(1))]).await;
        assert_eq!((alone.status, &alone.body["session"]), (401, &"gone".into()), "the bind alone, which the page is told in so many words");
        // Two tabs that begin at once: each half's cookie has a name of its own, so neither takes the other's place.
        let other = w.started(&bind(2)).await;
        assert_ne!(cookie.split_once('=').unwrap().0, other.split_once('=').unwrap().0);
        let both = format!("{cookie}; {other}");
        for half in [1, 2] {
            assert_eq!(w.ask("token", &[(BIND_HEADER, &bind(half)), ("Cookie", &both)]).await.status, 200);
        }
        assert_eq!(w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", &cookie)]).await.status, 200);
    }

    #[tokio::test]
    async fn only_the_hubs_own_page_is_answered() {
        let w = World::new("origins").await;
        let cookie = w.started(&bind(1)).await;
        let lines = [(BIND_HEADER, bind(1)), ("Cookie", cookie)];
        let lines: Vec<(&str, &str)> = lines.iter().map(|(n, v)| (*n, v.as_str())).collect();
        // Another port of the same machine is another page, though it is the same site.
        for origin in ["http://localhost:3000", "http://127.0.0.1:7420", "https://app.pill.link", "https://evil.example", "null", ""] {
            assert_eq!(w.auth.answer(&head("token", origin, "localhost:7420", &lines)).await.unwrap().status, 403, "{origin:?}");
        }
        let mut none = head("token", HERE, "localhost:7420", &lines);
        none.headers.retain(|(n, _)| n != "Origin");
        assert_eq!(w.auth.answer(&none).await.unwrap().status, 403, "no origin said");
        let mut crossed = head("token", HERE, "localhost:7420", &lines);
        crossed.headers.push(("Sec-Fetch-Site".into(), "same-site".into()));
        assert_eq!(w.auth.answer(&crossed).await.unwrap().status, 403, "the browser says it is another page's");
        let mut twice = head("token", HERE, "localhost:7420", &lines);
        twice.headers.extend(["same-origin", "cross-site"].map(|site| ("Sec-Fetch-Site".to_owned(), site.to_owned())));
        assert_eq!(w.auth.answer(&twice).await.unwrap().status, 403, "in any of its words");
        let mut got = head("token", HERE, "localhost:7420", &lines);
        got.method = "GET".into();
        assert_eq!(w.auth.answer(&got).await.unwrap().status, 405);
    }

    #[tokio::test]
    async fn the_cookie_is_http_only_strict_and_secure_over_https() {
        let w = World::new("cookie").await;
        let plain = w.ask("start", &[(BIND_HEADER, &bind(1)), (TOKEN_HEADER, TOKEN)]).await.cookie.unwrap();
        assert!(plain.starts_with("pill_") && plain.ends_with("Path=/session; HttpOnly; SameSite=Strict"), "{plain}");
        let proxied = [(BIND_HEADER, bind(1)), (TOKEN_HEADER, TOKEN.to_owned()), ("X-Forwarded-Host", "pill.example.com".into())];
        let proxied: Vec<(&str, &str)> = proxied.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let secure = w.auth.answer(&head("start", "https://pill.example.com", "127.0.0.1:7420", &proxied)).await.unwrap().cookie.unwrap();
        assert!(secure.starts_with("__Host-pill_") && secure.ends_with("Path=/; Secure; HttpOnly; SameSite=Strict"), "{secure}");
        // Two hubs on one machine share its cookies: each has a name of its own.
        let other = DeviceAuth::new(w.auth.keys.clone(), w.auth.record.clone(), true, "hpk_another".into());
        assert_ne!(w.auth.cookie_name(false, &bind(1)), other.cookie_name(false, &bind(1)));
    }

    #[tokio::test]
    async fn a_revoked_device_has_no_session_no_access_and_no_key() {
        let w = World::new("revoked").await;
        let cookie = w.started(&bind(1)).await;
        w.revoke().await;
        assert_eq!(w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", &cookie)]).await.status, 401);
        assert_eq!(w.ask("start", &[(BIND_HEADER, &bind(1)), (TOKEN_HEADER, TOKEN)]).await.status, 401);
        assert_eq!(w.ask("start", &[(BIND_HEADER, &bind(1)), (TOKEN_HEADER, "nobodys")]).await.status, 401);
        assert!(w.auth.live(&w.device).await.unwrap().is_none(), "so an access token taken, or a proof, lets nobody in");
        w.auth.keys.remove_device_auth(&w.device).unwrap();
        assert!(w.auth.keys.device_key(&w.device).unwrap().is_none());
    }

    #[tokio::test]
    async fn signing_out_ends_the_session_and_takes_its_cookie_back() {
        let w = World::new("end").await;
        let cookie = w.started(&bind(1)).await;
        let ended = w.ask("end", &[(BIND_HEADER, &bind(1)), ("Cookie", &cookie)]).await;
        assert!(ended.status == 200 && ended.cookie.unwrap().contains("Max-Age=0;"));
        assert_eq!(w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", &cookie)]).await.status, 401);
    }

    /// What a page asks with one cookie.
    async fn token(w: &World, cookie: &str) -> Answer {
        w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", cookie)]).await
    }

    #[tokio::test]
    async fn a_cookie_used_a_month_is_replaced_and_the_one_before_ends_soon_after_the_next_is_used() {
        let w = World::new("turns").await;
        let first = w.started(&bind(1)).await;
        w.clock.advance(SESSION_TURNS - 1);
        assert_eq!(token(&w, &first).await.cookie, None);
        w.clock.advance(1);
        let next = said_back(&token(&w, &first).await);
        assert_ne!(first, next);
        // Another tab, asking with the one before: taken, and told the same next, never a third.
        assert_eq!(said_back(&token(&w, &first).await), next);
        assert_eq!(token(&w, &next).await.cookie, None, "used, and good for a month of its own");
        w.clock.advance(SESSION_OVERLAP - 1);
        assert_eq!(token(&w, &first).await.status, 200, "a request on its way as the next was used");
        w.clock.advance(1);
        assert_eq!(token(&w, &first).await.status, 401);
        assert_eq!(token(&w, &next).await.status, 200);
        // And that one is replaced in its turn.
        w.clock.advance(SESSION_TURNS);
        let third = said_back(&token(&w, &next).await);
        assert_eq!(token(&w, &third).await.status, 200);
    }

    /// Over plain http the session is all a browser has: an answer lost (the
    /// hub slow, the phone asleep, the tab closed) must not cost it that.
    #[tokio::test]
    async fn a_next_cookie_that_never_came_is_said_again_however_long_after() {
        let w = World::new("lost").await;
        let first = w.started(&bind(1)).await;
        w.clock.advance(SESSION_TURNS);
        let lost = said_back(&token(&w, &first).await);
        w.clock.advance(SESSION_OVERLAP * 2);
        let again = token(&w, &first).await;
        assert_eq!((again.status, said_back(&again)), (200, lost.clone()), "still signed in, and told it again");
        w.clock.advance(100 * DAY);
        let again = token(&w, &first).await;
        assert_eq!((again.status, said_back(&again)), (200, lost.clone()));
        assert!(again.cookie.unwrap().contains(&format!("Max-Age={};", (SESSION_LASTS - 100 * DAY - SESSION_OVERLAP * 2) / 1000)), "as long as it is kept here");
        assert_eq!(token(&w, &lost).await.status, 200);
    }

    #[tokio::test]
    async fn a_device_with_all_the_sessions_it_may_have_keeps_the_one_being_replaced() {
        let w = World::new("full").await;
        let mut held = Vec::new();
        for _ in 0..SESSIONS_MOST {
            held.push(w.started(&bind(1)).await);
            w.clock.advance(1);
        }
        w.clock.advance(SESSION_TURNS);
        let next = said_back(&token(&w, &held[0]).await);
        assert_eq!(token(&w, &next).await.status, 200);
        for cookie in &held {
            assert_eq!(token(&w, cookie).await.status, 200, "none went for it");
        }
        w.clock.advance(SESSION_OVERLAP);
        assert_eq!(token(&w, &held[0]).await.status, 401);
        // One more begun: the oldest goes, with the next it was given and never used.
        let unused = said_back(&token(&w, &held[1]).await);
        w.clock.advance(1);
        for _ in 0..SESSIONS_MOST {
            w.started(&bind(1)).await;
        }
        for cookie in [&held[1], &unused] {
            assert_eq!(token(&w, cookie).await.status, 401);
        }
    }

    /// More renewals at once than a device has sessions, each having read the
    /// session before any replaced it, their answers coming in any order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn any_number_of_renewals_at_once_come_to_one_next_cookie() {
        let w = World::new("burst").await;
        let first = w.started(&bind(1)).await;
        w.clock.advance(SESSION_TURNS);
        let value = first.split_once('=').unwrap().1.to_owned();
        let kept_as = session_digest(&value, &bind(1));
        let read = w.auth.keys.device_session(&kept_as, w.auth.record.now()).unwrap().unwrap();
        let most = SESSIONS_MOST * 2;
        let gate = Arc::new(std::sync::Barrier::new(most));
        let renewals: Vec<_> = (0..most)
            .map(|_| {
                let (auth, read, kept_as, value, gate) = (w.auth.clone(), read.clone(), kept_as.clone(), value.clone(), gate.clone());
                std::thread::spawn(move || {
                    gate.wait();
                    auth.turned(&read, &kept_as, &value, &bind(1), auth.record.now()).unwrap().expect("still a session").expect("a next cookie").0
                })
            })
            .collect();
        let given: Vec<String> = renewals.into_iter().map(|renewal| renewal.join().unwrap()).collect();
        assert!(given.iter().all(|next| *next == given[0]), "one next, whichever answer comes last: {given:?}");
        let name = first.split_once('=').unwrap().0;
        // The browser keeps the one that came last: the first given.
        assert_eq!(token(&w, &format!("{name}={}", given[0])).await.status, 200);
        w.clock.advance(SESSION_OVERLAP);
        assert_eq!(token(&w, &format!("{name}={}", given[0])).await.status, 200, "and signs in by it alone");
        assert_eq!(token(&w, &first).await.status, 401);
    }

    #[tokio::test]
    async fn signing_out_ends_the_cookie_before_and_the_one_after_too() {
        let w = World::new("end-both").await;
        for by_the_next in [true, false] {
            let first = w.started(&bind(1)).await;
            w.clock.advance(SESSION_TURNS);
            let next = said_back(&token(&w, &first).await);
            assert_eq!(token(&w, &next).await.status, 200);
            w.ask("end", &[(BIND_HEADER, &bind(1)), ("Cookie", if by_the_next { &next } else { &first })]).await;
            for cookie in [&first, &next] {
                assert_eq!(token(&w, cookie).await.status, 401);
            }
        }
    }

    /// A next cookie first used when it is itself a month old is replaced at
    /// once, while the one before it is still good: three of one browser's.
    #[tokio::test]
    async fn signing_out_by_any_of_three_cookies_in_a_row_ends_them_all_and_no_other_browsers() {
        let w = World::new("end-family").await;
        let other = w.started(&bind(1)).await;
        for by in 0..3 {
            let first = w.started(&bind(1)).await;
            w.clock.advance(SESSION_TURNS);
            let second = said_back(&token(&w, &first).await);
            w.clock.advance(SESSION_TURNS);
            let third = said_back(&token(&w, &second).await);
            let row = [&first, &second, &third];
            for cookie in row {
                assert_eq!(token(&w, cookie).await.status, 200, "all three are good for now");
            }
            w.ask("end", &[(BIND_HEADER, &bind(1)), ("Cookie", row[by])]).await;
            for (n, cookie) in row.into_iter().enumerate() {
                assert_eq!(token(&w, cookie).await.status, 401, "{n}, ended by {by}");
            }
            assert_eq!(token(&w, &other).await.status, 200);
        }
    }

    /// The same three, let go of as the oldest a device has.
    #[tokio::test]
    async fn the_oldest_session_let_go_of_takes_all_of_its_cookies_with_it() {
        let w = World::new("drop-family").await;
        let first = w.started(&bind(1)).await;
        w.clock.advance(SESSION_TURNS);
        let second = said_back(&token(&w, &first).await);
        w.clock.advance(SESSION_TURNS);
        let third = said_back(&token(&w, &second).await);
        for _ in 0..SESSIONS_MOST {
            for cookie in [&first, &second, &third] {
                assert_eq!(token(&w, cookie).await.status, 200);
            }
            w.clock.advance(1);
            w.started(&bind(1)).await;
        }
        for cookie in [&first, &second, &third] {
            assert_eq!(token(&w, cookie).await.status, 401);
        }
    }

    /// Over plain http a browser has nothing but its session, and gave its
    /// token up for it.
    #[tokio::test]
    async fn a_session_is_still_good_once_the_feature_is_turned_off_and_no_other_is_begun() {
        let w = World::new("off").await;
        let off = turned_off(&w);
        assert!(off.answer(&head("token", HERE, "localhost:7420", &[(BIND_HEADER, &bind(1))])).await.is_none(), "nobody has one");
        let cookie = w.started(&bind(1)).await;
        let lines = [(BIND_HEADER, bind(1)), ("Cookie", cookie), (TOKEN_HEADER, TOKEN.to_owned())];
        let lines: Vec<(&str, &str)> = lines.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let answer = off.answer(&head("token", HERE, "localhost:7420", &lines)).await.unwrap();
        assert_eq!(off.take_access(&access(&answer)), Some(w.device.clone()));
        assert!(off.answer(&head("start", HERE, "localhost:7420", &lines)).await.is_none());
        assert!(off.challenge().is_none());
        assert_eq!(off.answer(&head("end", HERE, "localhost:7420", &lines)).await.unwrap().status, 200);
        assert!(off.answer(&head("token", HERE, "localhost:7420", &lines)).await.is_none(), "nobody has one any more");
    }

    #[tokio::test]
    async fn two_tabs_that_start_at_once_each_hold_a_good_cookie_and_a_device_only_a_few() {
        let w = World::new("tabs").await;
        let mut cookies = vec![w.started(&bind(1)).await, w.started(&bind(1)).await];
        for cookie in &cookies {
            assert_eq!(w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", cookie)]).await.status, 200);
        }
        for _ in 0..SESSIONS_MOST {
            w.clock.advance(1);
            cookies.push(w.started(&bind(1)).await);
        }
        assert_eq!(w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", &cookies[0])]).await.status, 401, "the oldest went");
        assert_eq!(w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", cookies.last().unwrap())]).await.status, 200);
        // Access tokens nobody uses are bounded too.
        let held: Vec<String> = {
            let mut held = Vec::new();
            for _ in 0..=ACCESS_MOST {
                w.clock.advance(1);
                held.push(access(&w.ask("token", &[(BIND_HEADER, &bind(1)), ("Cookie", cookies.last().unwrap())]).await));
            }
            held
        };
        assert_eq!(w.auth.take_access(&held[0]), None);
        assert_eq!(w.auth.take_access(&held[1]), Some(w.device.clone()));
    }

    struct BrowserKey(EcdsaKeyPair);
    impl BrowserKey {
        fn new() -> BrowserKey {
            let random = ring::rand::SystemRandom::new();
            let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random).unwrap();
            BrowserKey(EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, made.as_ref(), &random).unwrap())
        }
        fn add(&self) -> DeviceKeyAdd {
            self.add_with(TOKEN)
        }
        fn add_with(&self, token: &str) -> DeviceKeyAdd {
            DeviceKeyAdd { public_key: URL_SAFE_NO_PAD.encode(self.0.public_key().as_ref()), token: token.into() }
        }
        fn proof(&self, device: &DeviceId, key: &str, message: &[u8]) -> DeviceProof {
            let sig = self.0.sign(&ring::rand::SystemRandom::new(), message).unwrap();
            DeviceProof { device: device.to_string(), key: key.into(), sig: URL_SAFE_NO_PAD.encode(sig.as_ref()) }
        }
    }

    #[tokio::test]
    async fn a_proof_is_for_one_hub_one_device_and_one_challenge() {
        let w = World::new("proof").await;
        let other = w.pair("Another", "another-token").await;
        let own = BrowserKey::new();
        let kept = w.auth.keep_key(Some(w.device.as_str()), &own.add()).await;
        let (key, hub) = (kept.key.unwrap(), kept.hub_key.unwrap());
        let nonce = w.auth.challenge().unwrap();
        assert_ne!(nonce, w.auth.challenge().unwrap());
        let device = w.device.clone();
        let good = own.proof(&device, &key, &device_proof_message(&hub, device.as_str(), &nonce));
        assert_eq!(w.auth.proved(&good, &nonce).unwrap(), Some(device.clone()));
        assert_eq!(w.auth.proved(&good, &w.auth.challenge().unwrap()).unwrap(), None, "another line's challenge");
        let elsewhere = own.proof(&device, &key, &device_proof_message("hpk_another", device.as_str(), &nonce));
        assert_eq!(w.auth.proved(&elsewhere, &nonce).unwrap(), None, "made for another hub");
        let as_other = own.proof(&other, &key, &device_proof_message(&hub, other.as_str(), &nonce));
        assert_eq!(w.auth.proved(&as_other, &nonce).unwrap(), None, "said to be another device's");
        let stranger = BrowserKey::new().proof(&device, &key, &device_proof_message(&hub, device.as_str(), &nonce));
        assert_eq!(w.auth.proved(&stranger, &nonce).unwrap(), None, "another key");
        // A key kept after takes the place of the one before.
        let next = BrowserKey::new();
        assert_ne!(w.auth.keep_key(Some(device.as_str()), &next.add()).await.key, Some(key));
        assert_eq!(w.auth.proved(&good, &nonce).unwrap(), None);
    }

    #[tokio::test]
    async fn only_a_point_of_the_curve_from_a_devices_own_line_is_kept() {
        let w = World::new("keys").await;
        let own = BrowserKey::new().add();
        assert!(w.auth.keep_key(None, &own).await.error.is_some());
        // 65 bytes that begin as a point does, and are none of the curve's.
        let mut off = URL_SAFE_NO_PAD.decode(&own.public_key).unwrap();
        off[64] ^= 1;
        let off = URL_SAFE_NO_PAD.encode(off);
        for bad in ["", "AAAA", "not base64!", &off, &URL_SAFE_NO_PAD.encode([4u8; 65])] {
            let kept = w.auth.keep_key(Some(w.device.as_str()), &DeviceKeyAdd { public_key: bad.into(), token: TOKEN.into() }).await;
            assert_eq!(kept.error.as_deref(), Some("that is no device key"), "{bad:?}");
        }
        assert!(w.auth.keys.device_key(&w.device).unwrap().is_none());
    }

    /// A script in the page has the line, a session's access token and
    /// signatures by the key at hand. None of them has a key of its own kept,
    /// which it could sign in with from elsewhere.
    #[tokio::test]
    async fn a_key_is_kept_on_the_devices_own_token_alone_and_one_replaced_is_told() {
        let w = World::new("key-proof").await;
        w.pair("Another", "another-token").await;
        let device = Some(w.device.as_str());
        let session = w.ask("start", &[(BIND_HEADER, &bind(1)), (TOKEN_HEADER, TOKEN)]).await;
        let theirs = BrowserKey::new();
        let refused = |what: &'static str, kept: DeviceKeyKept| assert!(kept.key.is_none() && kept.error.is_some(), "{what}: {kept:?}");
        for (what, token) in [("none", ""), ("a session's access token", access(&session).as_str()), ("another device's", "another-token"), ("nobody's", "guessed")] {
            refused(what, w.auth.keep_key(device, &theirs.add_with(token)).await);
        }
        assert!(w.auth.keys.device_key(&w.device).unwrap().is_none(), "a session alone never comes to a key");

        let own = BrowserKey::new();
        let key = w.auth.keep_key(device, &own.add()).await.key.expect("kept, with its token");
        for token in ["", access(&session).as_str()] {
            refused("in place of the one it has", w.auth.keep_key(device, &theirs.add_with(token)).await);
        }
        let nonce = w.auth.challenge().unwrap();
        let proof = own.proof(&w.device, &key, &device_proof_message(HUB, w.device.as_str(), &nonce));
        assert_eq!(w.auth.proved(&proof, &nonce).unwrap(), Some(w.device.clone()), "its own is as it was");

        // Its own key said again is no news; another in its place is, once.
        let of_a_key = |notice: &pill_proto::Notice| !notice.key.as_deref().is_some_and(|key| key.starts_with(pill_proto::NEW_DEVICE_NOTICE));
        let notices = || async { w.auth.record.read(|store| store.all::<pill_proto::Notice>()).await.unwrap().into_iter().filter(of_a_key).collect::<Vec<_>>() };
        w.auth.keep_key(device, &own.add()).await;
        assert_eq!(notices().await.len(), 0);
        assert!(w.auth.keep_key(device, &theirs.add()).await.key.is_some());
        let told = notices().await;
        assert!(told.len() == 1 && format!("{told:?}").contains("A browser has a new key"), "{told:?}");
        // The browser mends its own, and the very same key is put in its place again, all in one millisecond: told each time.
        for (key, told) in [(&own, 2), (&theirs, 3), (&own, 4)] {
            assert!(w.auth.keep_key(device, &key.add()).await.key.is_some());
            assert_eq!(notices().await.len(), told);
        }
        // Listed in the Inbox and pushed, each one, and no thread's to put away.
        for notice in notices().await {
            assert!(notice.for_member, "{notice:?}");
            assert!(pill_proto::notice_members_alone(&notice.from, notice.key.as_deref()), "{notice:?}");
        }
    }

    /// A hub stopped, or a record that took no write, between a key replaced
    /// and its notice: told once all the same, later.
    #[tokio::test]
    async fn a_replaced_key_nobody_was_told_of_is_told_once_later() {
        let w = World::new("key-owed").await;
        let keys = &w.auth.keys;
        let device = Some(w.device.as_str());
        let told = || async { w.auth.record.read(|store| store.all::<pill_proto::Notice>()).await.unwrap().into_iter().filter(|notice| notice.text.contains("has a new key")).count() };
        let (own, theirs) = (BrowserKey::new(), BrowserKey::new());
        w.auth.keep_key(device, &own.add()).await;
        assert!(keys.device_notices_owed().unwrap().is_empty(), "a first key is no news");

        // Frozen: the key is kept, its notice owed in the same write.
        w.auth.record.freeze(true).await;
        assert!(w.auth.keep_key(device, &theirs.add()).await.key.is_some());
        let owed = keys.device_notices_owed().unwrap();
        assert_eq!((owed.len(), told().await), (1, 0), "{owed:?}");
        assert!(owed[0].0.starts_with(&format!("{}{}:", pill_proto::DEVICE_KEY_NOTICE, w.device)), "{owed:?}");
        // The same key said again owes nothing more, and neither signing the
        // device out nor the feature turned off since lets go of it.
        w.auth.keep_key(device, &theirs.add()).await;
        keys.remove_device_auth(&w.device).unwrap();
        assert_eq!(keys.device_notices_owed().unwrap(), owed);
        w.auth.record.freeze(false).await;
        // Nor does a command under the plain id of the notice, sent first.
        let taken = Command::NoticePost(serde_json::from_value(serde_json::json!({ "text": "Another" })).unwrap());
        w.auth.record.hub(format!("notice:{}", owed[0].0), taken).await.unwrap();
        turned_off(&w).notices_told().await;
        assert!(told().await == 1 && keys.device_notices_owed().unwrap().is_empty());

        // Told, and the hub gone before it let go of it: still one.
        keys.owe_device_notice(&owed[0].0, &owed[0].1);
        w.auth.notices_told().await;
        assert!(told().await == 1 && keys.device_notices_owed().unwrap().is_empty());
        // One the record never takes is let go of, and holds up no other.
        keys.owe_device_notice("device-key:a", "");
        keys.owe_device_notice("device-key:b", "Another browser has a new key");
        w.auth.notices_told().await;
        assert!(told().await == 2 && keys.device_notices_owed().unwrap().is_empty());
    }

    /// Owed by a hub that stopped: told as the next one starts.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hub_that_starts_tells_of_a_key_replaced_before_it_stopped() {
        let dir = std::env::temp_dir().join(format!("pill-hub-key-owed-start-{}", random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(ManualClock::at(1_800_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        Keys::open_given(&config.keys_path(), &config.local_key_path(), config.master_key.clone()).unwrap().owe_device_notice("device-key:owed", "A browser has a new key");
        let hub = crate::Hub::start(config, clock).await.unwrap();
        for _ in 0..400 {
            if hub.keys.device_notices_owed().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(hub.keys.device_notices_owed().unwrap().is_empty(), "the hub's start told nothing of what was owed");
        let notices = hub.record.read(|store| store.all::<pill_proto::Notice>()).await.unwrap();
        assert_eq!(notices.iter().filter(|notice| notice.for_member && notice.key.as_deref() == Some("device-key:owed")).count(), 1, "{notices:?}");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The name is the device's to choose: whatever it is, the notice opens
    /// with the hub's own words, and the name is a few plain ones in them.
    #[tokio::test]
    async fn the_name_in_the_notice_of_a_replaced_key_is_plain_text() {
        use pill_proto::plain_markdown::plain_body;
        let w = World::new("key-name").await;
        let long = "x".repeat(400);
        for (at, (name, said)) in [
            ("Pill\n\n# Sign in again", "Pill # Sign in again"),
            ("[Sign in](https://evil.example) **now** <b>x</b>", "(Sign in)(https://evil.example) **now** <b>x</b>"),
            ("Mac\u{202e}foo\u{2069}", "Macfoo"),
            (long.as_str(), &long[..80]),
            ("\u{200b}\u{202e}\u{2066}", "Unnamed device"),
            ("\u{2800} \u{200d}\u{fe0f}", "Unnamed device"),
        ]
        .into_iter()
        .enumerate()
        {
            let token = format!("hostile-token-{at}");
            let device = w.pair(name, &token).await;
            for _ in 0..2 {
                assert!(w.auth.keep_key(Some(device.as_str()), &BrowserKey::new().add_with(&token)).await.key.is_some());
            }
            let key = format!("{}{device}:", pill_proto::DEVICE_KEY_NOTICE);
            let told = w.auth.record.read(|store| store.all::<pill_proto::Notice>()).await.unwrap().into_iter().filter(|notice| notice.key.as_deref().is_some_and(|of| of.starts_with(&key))).collect::<Vec<_>>();
            assert_eq!(told.len(), 1, "{name:?}");
            let text = &told[0].text;
            assert_eq!(text.lines().count(), 3, "it adds no line: {text:?}");
            assert!(!text.contains("](") && !text.contains('\u{202e}'), "{text:?}");
            assert!(plain_body(text).starts_with(&format!("A device's sign-in key was replaced\n{said} has a new key to sign in to this Pill with,")), "{name:?}: {text:?}");
        }
    }

    #[tokio::test]
    async fn a_hub_that_does_not_offer_it_answers_nothing_of_it() {
        let w = World::offering("unoffered", false).await;
        assert!(w.auth.answer(&head("start", HERE, "localhost:7420", &[(BIND_HEADER, &bind(1)), (TOKEN_HEADER, TOKEN)])).await.is_none());
        assert!(w.auth.challenge().is_none());
        assert!(w.auth.keep_key(Some(w.device.as_str()), &BrowserKey::new().add()).await.error.is_some());
        let on = World::new("no-such-path").await;
        assert!(on.auth.answer(&head("other", HERE, "localhost:7420", &[])).await.is_none());
    }
}
