//! A card's answers to the web (`CardHttp`): what `https://pill.link/c/{hub_id}/{token}`
//! and its subpaths give, as the relay forwards them (`architecture/pill-link-cards` §2).
//!
//! The relay sends the request's head (method, token, the path under the
//! card, query, origin, an allowlist of headers) and a body of at most
//! 64 KiB; the hub answers a status, headers and a body, which it streams
//! ([`CardBody`]). What each path gives:
//!
//! - `GET`/`HEAD /`: the card's page. A password-guarded card without a
//!   good unlock cookie gives its unlock form instead.
//! - `GET`/`HEAD /og.png`: its link preview picture.
//! - `POST /unlock`: a password (form or JSON) checked with Argon2id; right,
//!   a signed day-long cookie on the card's own path and a `303` to the
//!   page; wrong, the form again. Either way `x-pill-card-auth: ok|fail`,
//!   which the relay's brute-force guard reads and strips. `GET /unlock`
//!   goes back to the page.
//! - `POST /action`: an interactive card's structured callback, one of the
//!   actions it declares, delivered to its owning thread as an attributed
//!   card-action event.
//! - `GET`/`HEAD /assets/<path>`: a file the card serves (an interactive
//!   card's or a site's, or a preview's own at `assets/source`), with
//!   single `Range` requests answered `206`, read a piece at a time.
//!
//! **Opaque origin.** The relay serves every card under CSP `sandbox
//! allow-scripts allow-forms`, so a card's page has a `null` origin: its
//! subresources and posts carry no cookie, and a JSON `fetch` would need a
//! preflight the relay refuses. So an unlocked guarded page's own links
//! carry a capability (`?t=`, [`secret::CookieKey::sign_cap`]) the hub
//! takes beside the cookie on `assets/` and `action`, every `assets/` link
//! the hub serves is absolute, and an interactive card's page is given
//! `window.pillCard.action(obj)`, which posts its JSON as `text/plain`
//! (`no-cors`: a simple request, no preflight).
//!
//! **What the cross-site check stops, and what it does not.** Any page can
//! send that same simple request. On a card with no password the check
//! stops another site's page that has not got the card's link or key. A
//! form's url-encoded or multipart post answers `415`; a `text/plain`
//! action, a form's or a script's, carries the page's key (`?t=`,
//! [`secret::CookieKey::sign_page`]) or answers `403`; and an
//! `application/json` one from another origin needs a preflight, which the
//! relay answers `405`. Such a page cannot take the key from a visitor's
//! browser either: the card's page is served with no
//! `Access-Control-Allow-Origin`, framed by the relay and the app alone
//! (`frame-ancestors`), and with `Referrer-Policy: no-referrer`.
//!
//! It does **not** stop whoever holds the public link. The key is the same
//! for every visitor and lasts as long as the link, so they can fetch the
//! page outside a browser, take the key, and post with it, from a site of
//! theirs in its visitors' browsers too; or post `application/json`
//! directly, with no key. No header tells those posts from the card's own:
//! its page is an opaque origin, so it says `Origin: null` and
//! `Sec-Fetch-Site: cross-site` as any site's may, and the relay passes
//! neither on. (An `Origin` that does come and names another site is
//! refused.) What bounds a holder of the link is the declared actions,
//! their schema, the card's rate, and that the thread is told of them as
//! untrusted data. A card with a password asks its unlock as well.
//!
//! Invariants, each held by a test:
//!
//! - **Only public cards answer.** An in-app card, or a token no card has,
//!   is the same `404`.
//! - **Locked OG.** While a card has a password its link preview names
//!   nothing of it, whoever asks and whatever cookie they hold:
//!   `og:title` *Shared via Pill*, `og:description` *Password required to
//!   view*, and the generic lock picture. An agent's own page has its
//!   `<title>` and `og:`/`twitter:` tags taken out and the hub's put in.
//! - **Only declared actions.** A public card that declares no `actions`
//!   takes none, and one that does takes those alone.
//! - **Private answers say so.** Every answer about a guarded, expired or
//!   revoked card carries `x-pill-card-private: 1`.
//! - **No cache of what is guarded** (the relay adds `no-store` too), and
//!   an unlocked page is `no-cache`, so a revoke holds at once.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use pill_proto::cards::{Card, CardOgMode, CardPayload, CardSource, CardStatus, CardVisibility, PreviewKind};
use pill_proto::{CardId, Millis};
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Whether an action's body fits its card's schema, in full.
pub use super::schema::action_fits;
use super::schema::{declared, NO_ACTIONS};
use super::secret;
use super::templates;
use super::Cards;

/// The most bytes a request body may carry (the relay's own cap).
pub const BODY_MOST: usize = 64 * 1024;
/// The most bytes an action's body may carry.
pub const ACTION_BODY_MOST: usize = 8 * 1024;
/// The longest string anywhere in an action, in bytes.
pub const ACTION_STRING_MOST: usize = 2 * 1024;
/// The deepest an action's JSON may nest.
pub const ACTION_DEPTH_MOST: usize = 8;
/// Actions one card may take a minute, from everyone together.
pub const ACTIONS_PER_MINUTE: usize = 30;
/// Actions one card may take a day.
pub const ACTIONS_PER_DAY: u32 = 200;
/// The longest a served file may be: the relay's cap on a card's body.
pub const SERVED_MOST: u64 = 64 << 20;
/// The largest page the hub reads to put its tags and links in; a larger
/// one is served as it is.
pub const HTML_REWRITE_MOST: u64 = 8 << 20;
/// How much of a file is read and sent at a time.
pub const CHUNK: usize = 64 * 1024;
/// What a locked card's link preview says.
pub const LOCKED_TITLE: &str = "Shared via Pill";
pub const LOCKED_DESCRIPTION: &str = "Password required to view";
/// What a minimal one says.
pub const MINIMAL_DESCRIPTION: &str = "Open to view";

/// A request for a card, as the relay forwards it (`CardOpen`'s head and
/// body). `path` is what follows `/c/{hub_id}/{token}`: `/`, `/og.png`,
/// `/unlock`, `/action` or `/assets/<file>` (a path that still starts with
/// `/c/{hub_id}/{token}` is read as that too).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardRequest {
    pub method: String,
    pub token: String,
    pub path: String,
    pub query: String,
    /// Where the card is served (`https://pill.link`): absolute
    /// `og:image` and `assets/` links are made from it.
    pub origin: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl CardRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// A header sent at most once: sent again, the same or not, it is
    /// refused, for whoever reads the other one would read it differently.
    fn header_once(&self, name: &str) -> Result<Option<&str>, ()> {
        let mut sent = self.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
        let first = sent.next();
        if sent.next().is_some() { Err(()) } else { Ok(first) }
    }

    /// A query parameter's value, as given (a capability needs no decoding).
    fn query_value(&self, name: &str) -> Option<&str> {
        self.query.trim_start_matches('?').split('&').find_map(|pair| pair.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')))
    }
}

/// What an answer carries: bytes made here, or a piece of a kept file,
/// read when it is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardBody {
    Bytes(Vec<u8>),
    File { path: PathBuf, start: u64, len: u64 },
}

impl Default for CardBody {
    fn default() -> CardBody {
        CardBody::Bytes(Vec::new())
    }
}

impl CardBody {
    pub fn len(&self) -> u64 {
        match self {
            CardBody::Bytes(bytes) => bytes.len() as u64,
            CardBody::File { len, .. } => *len,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The body in [`CHUNK`]-sized pieces, read off the runtime; the
    /// channel closes at its end (or after an error).
    pub fn into_chunks(self) -> tokio::sync::mpsc::Receiver<std::io::Result<Vec<u8>>> {
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        match self {
            CardBody::Bytes(bytes) => {
                tokio::spawn(async move {
                    for piece in bytes.chunks(CHUNK) {
                        if tx.send(Ok(piece.to_vec())).await.is_err() {
                            return;
                        }
                    }
                });
            }
            CardBody::File { path, start, len } => {
                tokio::task::spawn_blocking(move || {
                    use std::io::{Read, Seek, SeekFrom};
                    let opened = std::fs::File::open(&path).and_then(|mut file| file.seek(SeekFrom::Start(start)).map(|_| file));
                    let mut file = match opened {
                        Ok(file) => file,
                        Err(err) => {
                            let _ = tx.blocking_send(Err(err));
                            return;
                        }
                    };
                    let mut left = len;
                    while left > 0 {
                        let mut piece = vec![0u8; CHUNK.min(left as usize)];
                        match file.read_exact(&mut piece) {
                            Ok(()) => {
                                left -= piece.len() as u64;
                                if tx.blocking_send(Ok(piece)).is_err() {
                                    return;
                                }
                            }
                            Err(err) => {
                                let _ = tx.blocking_send(Err(err));
                                return;
                            }
                        }
                    }
                });
            }
        }
        rx
    }

    /// The whole body, read now. Blocking for a file: for tests, and for a
    /// page the hub rewrites.
    pub fn read_all(&self) -> std::io::Result<Vec<u8>> {
        match self {
            CardBody::Bytes(bytes) => Ok(bytes.clone()),
            CardBody::File { path, start, len } => {
                use std::io::{Read, Seek, SeekFrom};
                let mut file = std::fs::File::open(path)?;
                file.seek(SeekFrom::Start(*start))?;
                let mut out = vec![0u8; *len as usize];
                file.read_exact(&mut out)?;
                Ok(out)
            }
        }
    }
}

/// The hub's answer (`CardHead` and its body).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: CardBody,
}

impl CardResponse {
    fn new(status: u16, content_type: &str, body: Vec<u8>) -> CardResponse {
        CardResponse { status, headers: vec![("content-type".into(), content_type.into())], body: CardBody::Bytes(body) }
    }

    fn html(status: u16, page: String) -> CardResponse {
        CardResponse::new(status, "text/html; charset=utf-8", page.into_bytes())
    }

    fn with(mut self, name: &str, value: impl Into<String>) -> CardResponse {
        self.headers.push((name.to_owned(), value.into()));
        self
    }

    /// Sets a header, replacing any of the same name.
    fn set(mut self, name: &str, value: impl Into<String>) -> CardResponse {
        self.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
        self.with(name, value)
    }

    fn private(self) -> CardResponse {
        self.set("x-pill-card-private", "1").set("cache-control", "no-store")
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The whole body, read now (blocking for a file): for tests.
    pub fn bytes(&self) -> Vec<u8> {
        self.body.read_all().unwrap_or_default()
    }
}

/// Each card's recent actions: [`ACTIONS_PER_MINUTE`] and [`ACTIONS_PER_DAY`].
#[derive(Default)]
pub struct ActionLimiter(Mutex<HashMap<CardId, CardActions>>);

/// One card's actions as the limiter keeps them: the last minute's times,
/// when its day began, and how many it took that day.
type CardActions = (VecDeque<Millis>, Millis, u32);

/// Why an action was not taken by the limiter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limited {
    Minute,
    Day,
}

impl ActionLimiter {
    pub(crate) fn take(&self, card: &CardId, now: Millis) -> Result<(), Limited> {
        let mut map = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if map.len() > 10_000 {
            map.retain(|_, (_, day, _)| now - *day < 86_400_000);
        }
        let (times, day, count) = map.entry(card.clone()).or_insert_with(|| (VecDeque::new(), now, 0));
        if now - *day >= 86_400_000 {
            *day = now;
            *count = 0;
        }
        while times.front().is_some_and(|first| now - first >= 60_000) {
            times.pop_front();
        }
        if *count >= ACTIONS_PER_DAY {
            return Err(Limited::Day);
        }
        if times.len() >= ACTIONS_PER_MINUTE {
            return Err(Limited::Minute);
        }
        times.push_back(now);
        *count += 1;
        Ok(())
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// The path under the card, without a repeated `/c/{hub_id}/{token}`.
fn subpath<'a>(req: &'a CardRequest, hub_id: &str) -> &'a str {
    let prefix = format!("/c/{hub_id}/{}", req.token);
    let path = req.path.strip_prefix(prefix.as_str()).unwrap_or(&req.path);
    if path.is_empty() {
        "/"
    } else {
        path
    }
}

fn not_found() -> CardResponse {
    CardResponse::html(404, templates::plain_page("Not found", "", "<section class=\"field\"><div class=\"head\">Not available</div></section><p class=\"note\">This card is not available.</p>"))
        .with("cache-control", "no-store")
}

/// Whether a card's link preview is the generic one: locked, minimal, or
/// no longer active.
fn generic_preview(card: &Card, now: Millis) -> bool {
    card.locked() || card.og_mode == CardOgMode::Minimal || card.status(now) != CardStatus::Active
}

/// Whether the hub drew the card's preview picture itself (its size known).
fn hub_drawn(card: &Card, now: Millis) -> bool {
    generic_preview(card, now) || !matches!(&card.payload, CardPayload::InteractiveHtml { og_attachment: Some(_), .. } | CardPayload::Preview { og_attachment: Some(_), .. })
}

/// The head tags of a card's page: `no-referrer` (the relay passes no
/// `Referrer-Policy` header on, and a card's link is its key), and the
/// Open Graph tags: always the locked ones while it has a password, the
/// minimal ones while it hides its preview.
fn og_tags(card: &Card, now: Millis, image: &str, title: &str, description: &str) -> String {
    let (title, description) = if card.locked() {
        (LOCKED_TITLE, LOCKED_DESCRIPTION)
    } else if card.og_mode == CardOgMode::Minimal {
        (LOCKED_TITLE, MINIMAL_DESCRIPTION)
    } else {
        (title, description)
    };
    let size = if hub_drawn(card, now) {
        format!("<meta property=\"og:image:width\" content=\"{}\"><meta property=\"og:image:height\" content=\"{}\">\n", templates::OG_WIDTH, templates::OG_HEIGHT)
    } else {
        String::new()
    };
    format!(
        "<meta name=\"referrer\" content=\"no-referrer\">\n<meta property=\"og:title\" content=\"{t}\">\n<meta property=\"og:description\" content=\"{d}\">\n<meta property=\"og:image\" content=\"{i}\">\n{size}<meta property=\"og:type\" content=\"website\">\n<meta name=\"twitter:card\" content=\"summary_large_image\">\n<meta name=\"robots\" content=\"noindex, nofollow\">\n",
        t = escape(title),
        d = escape(description),
        i = escape(image),
    )
}

/// The page's own title: generic while it is locked or minimal.
fn page_title(card: &Card, title: &str) -> String {
    if card.locked() || card.og_mode == CardOgMode::Minimal {
        LOCKED_TITLE.to_owned()
    } else {
        title.to_owned()
    }
}

/// A single `bytes=` range of a file `len` long: `None` for no (or a
/// multiple) range, `Some(Err)` for one it cannot satisfy.
fn range_of(header: Option<&str>, len: u64) -> Option<Result<(u64, u64), ()>> {
    let spec = header?.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (start, end) = spec.split_once('-')?;
    let (start, end) = (start.trim(), end.trim());
    let range = if start.is_empty() {
        let n: u64 = end.parse().ok()?;
        if n == 0 || len == 0 {
            return Some(Err(()));
        }
        (len.saturating_sub(n), len - 1)
    } else {
        let s: u64 = start.parse().ok()?;
        let e: u64 = if end.is_empty() { len.saturating_sub(1) } else { end.parse().ok()? };
        if s >= len || e < s {
            return Some(Err(()));
        }
        (s, e.min(len - 1))
    };
    Some(Ok(range))
}

/// The generic previews, drawn once per process.
fn generic_png(locked: bool) -> Result<Vec<u8>, String> {
    static LOCKED: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    static MINIMAL: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    let cell = if locked { &LOCKED } else { &MINIMAL };
    cell.get_or_init(|| templates::og_png(&if locked { templates::locked_og_svg() } else { templates::minimal_og_svg() })).clone()
}

/// The capability query a guarded page's own links carry (`?t=`), or none.
fn cap_query(cap: Option<&str>) -> String {
    cap.map(|cap| format!("?t={cap}")).unwrap_or_default()
}

struct Rewrite {
    title: Regex,
    meta: Regex,
    assets: Regex,
}

fn rewrite_patterns() -> &'static Rewrite {
    static PATTERNS: OnceLock<Rewrite> = OnceLock::new();
    PATTERNS.get_or_init(|| Rewrite {
        title: Regex::new(r"(?is)<title\b[^>]*>.*?</title\s*>").expect("compiles"),
        meta: Regex::new(r#"(?is)<meta\b[^>]*\b(?:property|name)\s*=\s*["']?\s*(?:og:|twitter:|referrer\b)[^>]*>"#).expect("compiles"),
        assets: Regex::new(r#"(?i)\b(src|href|poster|action)\s*=\s*(["'])(?:\./)?assets/([^"'#?]*)([?#][^"']*)?(["'])"#).expect("compiles"),
    })
}

/// What a page starts with, read as a browser reads it: where its doctype
/// ends, and where its own `<head>` tag does. Only blanks, comments, a
/// doctype and `<html>` come before that tag; anything else has opened the
/// head by itself, and a `<head>` said later (in a script's string, a
/// comment, a title) is none.
pub(super) fn start_of(page: &str) -> (Option<usize>, Option<usize>) {
    let named = |rest: &str, tag: &str| rest.get(..tag.len()).is_some_and(|t| t.eq_ignore_ascii_case(tag)) && rest[tag.len()..].starts_with([' ', '\t', '\n', '\r', '\x0c', '/', '>']);
    // A tag's own `>`, not one in an attribute's quotes.
    let tag_end = |rest: &str| {
        let mut quote = None;
        rest.bytes().position(|b| match (quote, b) {
            (Some(q), b) => {
                if q == b {
                    quote = None;
                }
                false
            }
            (None, b'"' | b'\'') => {
                quote = Some(b);
                false
            }
            (None, b) => b == b'>',
        })
    };
    let (mut at, mut doctype) = (0, None);
    loop {
        at = page.len() - page[at..].trim_start_matches([' ', '\t', '\n', '\r', '\x0c']).len();
        let rest = &page[at..];
        let end = if let Some(said) = rest.strip_prefix("<!--") {
            // `<!-->` and `<!--->` are whole, and `--!>` ends one too.
            if said.starts_with('>') {
                Some(4)
            } else if said.starts_with("->") {
                Some(5)
            } else {
                // Each `>` once, by what stands before it: a page may start with any number of comments, each looked no
                // further into than its own end.
                said.bytes().enumerate().find(|&(i, b)| b == b'>' && (said[..i].ends_with("--") || said[..i].ends_with("--!"))).map(|(i, _)| 4 + i)
            }
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            rest.find('>')
        } else if named(rest, "<html") {
            tag_end(rest)
        } else if named(rest, "<head") {
            return (doctype, tag_end(rest).map(|i| at + i + 1));
        } else {
            None
        };
        let Some(end) = end else { return (doctype, None) };
        if doctype.is_none() && rest.get(..9).is_some_and(|t| t.eq_ignore_ascii_case("<!doctype")) {
            doctype = Some(at + end + 1);
        }
        at += end + 1;
    }
}

/// An agent's page as the hub serves it: its own `<title>` taken out when
/// the card is locked or minimal, its `og:`/`twitter:` and `referrer` tags
/// always (the hub's are the card's), the hub's tags put in its `<head>` (or at its
/// top), every `assets/...` link made absolute under `base` (with the
/// capability of a guarded page), and, for an interactive card, the
/// `window.pillCard` helper, which posts with `key` (and has no `action` on
/// a card that declares none), and, where it was made with `kit: 1`, Pill's
/// card kit ([`super::app::KIT`]) after that. The policy a page is held to
/// here is the relay's own header, there before any of it (`PAGE_POLICY` is
/// for the app's frame: it would stop the helper's own post). A page with
/// the kit starts with ours, as in the app ([`super::app::PAGE_HEAD`]): one
/// of its own after that is ignored, so an old one, or one said too late,
/// does not have it drawn by older rules. Any other keeps the one it has, or
/// none.
pub fn rewrite_html(html: &str, card: &Card, tags: &str, base: &str, cap: Option<&str>, key: Option<&str>) -> String {
    let p = rewrite_patterns();
    let generic = card.locked() || card.og_mode == CardOgMode::Minimal;
    // A byte order mark left inside the page would stand before its doctype.
    let mut page = p.meta.replace_all(html.trim_start_matches('\u{feff}'), "").into_owned();
    if generic {
        page = p.title.replace_all(&page, "").into_owned();
    }
    let query = cap_query(cap);
    page = p
        .assets
        .replace_all(&page, |c: &regex::Captures<'_>| {
            let rest = c.get(4).map_or("", |m| m.as_str());
            let joined = match (query.is_empty(), rest.starts_with('?')) {
                (true, _) => rest.to_owned(),
                (false, true) => format!("{query}&{}", &rest[1..]),
                (false, false) => format!("{query}{rest}"),
            };
            format!("{}={}{}/assets/{}{}{}", &c[1], &c[2], escape(base), &c[3], escape(&joined), &c[5])
        })
        .into_owned();
    let mut put = String::new();
    if generic {
        put.push_str(&format!("<title>{LOCKED_TITLE}</title>\n"));
    }
    put.push_str(tags);
    let kit = card.payload.has_kit();
    if let CardPayload::InteractiveHtml { actions, .. } = &card.payload {
        put.push_str(&helper_script(base, cap, key, !actions.is_empty()));
        if kit {
            // At its link it is a page of its own, on a phone at the phone's
            // width; one it gives itself comes later, and wins.
            put.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
            put.push_str(super::app::KIT);
        }
    }
    let (doctype, head) = start_of(&page);
    match (head, doctype) {
        (Some(at), _) => page.insert_str(at, &format!("\n{put}")),
        (None, Some(at)) => page.insert_str(at, &format!("\n<head>\n{put}</head>\n")),
        (None, None) => page.insert_str(0, &format!("<head>\n{put}</head>\n")),
    }
    if kit {
        page.insert_str(0, super::app::PAGE_HEAD);
    }
    page
}

/// `window.pillCard`: `action(obj)` posts its JSON to the card's `action`,
/// with the page's `key`, as `text/plain` with `no-cors` (a simple request:
/// no preflight, which the relay would refuse), and `assetUrl(path)` gives
/// an asset's link. A card that `takes` none has no `action`: the hub would
/// answer each `404`, which its page could not tell from one taken.
fn helper_script(base: &str, cap: Option<&str>, key: Option<&str>, takes: bool) -> String {
    let query = cap_query(cap);
    let js = |text: &str| serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned()).replace("</", "<\\/");
    let action = if takes {
        let to = js(&format!("{base}/action{}", cap_query(key)));
        format!("action:function(p){{return fetch({to},{{method:\"POST\",mode:\"no-cors\",headers:{{\"Content-Type\":\"text/plain;charset=UTF-8\"}},body:JSON.stringify(p)}})}},")
    } else {
        String::new()
    };
    format!(
        "<script>window.pillCard={{{action}assetUrl:function(p){{return {assets}+String(p).replace(/^\\.?\\//,\"\").replace(/^assets\\//,\"\")+{query}}}}};</script>\n",
        assets = js(&format!("{base}/assets/")),
        query = js(&query),
    )
}

/// A `Content-Type`'s media type, lowercase, without its parameters.
fn media_type(content_type: &str) -> String {
    content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
}

/// How deep a JSON value nests, and whether every string in it is within
/// [`ACTION_STRING_MOST`].
pub(super) fn action_shape_ok(value: &Value, depth: usize) -> Result<(), String> {
    if depth > ACTION_DEPTH_MOST {
        return Err(format!("an action nests at most {ACTION_DEPTH_MOST} deep"));
    }
    match value {
        Value::String(s) if s.len() > ACTION_STRING_MOST => Err(format!("a string in an action is at most {} KiB", ACTION_STRING_MOST / 1024)),
        Value::Array(items) => items.iter().try_for_each(|v| action_shape_ok(v, depth + 1)),
        Value::Object(map) => map.iter().try_for_each(|(k, v)| if k.len() > ACTION_STRING_MOST { Err("a key in an action is too long".to_owned()) } else { action_shape_ok(v, depth + 1) }),
        _ => Ok(()),
    }
}

impl Cards {
    /// Answers one request for a card.
    pub async fn serve(&self, req: CardRequest) -> CardResponse {
        let Some(hub_id) = self.hub_id() else { return not_found() };
        if !secret::token_shape_ok(&req.token) {
            return not_found();
        }
        let token = req.token.clone();
        let card = match self.blocking(move |store| store.by_token(&token)).await.and_then(|found| found) {
            // A card of blocks is never public (`Store::put_ending`); were one
            // there, it has no page.
            Ok(Some(card)) if card.visibility == CardVisibility::PublicLink && !super::blocks::stays(&card.payload) => card,
            Ok(_) => return not_found(),
            Err(why) => {
                eprintln!("pill-hub: cards: {why}");
                return CardResponse::new(500, "text/plain; charset=utf-8", b"This card could not be read.".to_vec()).with("cache-control", "no-store");
            }
        };
        let now = self.now();
        let path = subpath(&req, &hub_id).to_owned();
        let method = req.method.to_ascii_uppercase();
        let head = method == "HEAD";
        let base = format!("{}/c/{hub_id}/{}", req.origin.trim_end_matches('/'), card.token);
        let mut answer = match (method.as_str(), path.as_str()) {
            ("GET" | "HEAD", "/og.png") => self.og(&card, now).await,
            (_, "/og.png") => method_not_allowed("GET, HEAD"),
            _ if card.status(now) != CardStatus::Active => gone(&card, now, &base),
            ("GET" | "HEAD", "/") => self.page(&card, &req, now, &base).await,
            ("POST", "/unlock") => self.unlock(&card, &req, now, &base, &hub_id).await,
            ("GET" | "HEAD", "/unlock") => CardResponse::new(303, "text/plain; charset=utf-8", Vec::new()).with("location", format!("{base}/")).with("cache-control", "no-store"),
            ("POST", "/action") => self.action(&card, &req, now).await,
            ("GET" | "HEAD", asset) if asset.starts_with("/assets/") => self.asset(&card, &req, now, &asset["/assets/".len()..]).await,
            (_, "/" | "/unlock" | "/action") => method_not_allowed(if path == "/" { "GET, HEAD" } else { "POST" }),
            _ => not_found(),
        };
        if card.locked() && answer.header("x-pill-card-private").is_none() {
            answer = answer.private();
        }
        // Every answer to an unlock says its verdict, which the relay's
        // brute-force guard reads (and strips): `ok` only where a password
        // was checked right or none guards the card.
        if method == "POST" && path == "/unlock" && answer.header("x-pill-card-auth").is_none() {
            let verdict = if answer.status == 303 { "ok" } else { "fail" };
            answer = answer.with("x-pill-card-auth", verdict);
        }
        if head {
            let len = answer.body.len();
            answer.body = CardBody::default();
            if answer.header("content-length").is_none() {
                answer = answer.with("content-length", len.to_string());
            }
        }
        answer
    }

    /// Whether the request carries a good unlock cookie for a locked card.
    fn unlocked(&self, card: &Card, req: &CardRequest, now: Millis) -> bool {
        let Some(key) = self.cookie_key() else { return false };
        // Every `cookie` header, and every card cookie in each: one that
        // opens this card is enough.
        req.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("cookie"))
            .take(8)
            .flat_map(|(_, v)| secret::cookies_in(v).take(8))
            .any(|value| key.verify(value, card.id.as_str(), &card.token, card.password_epoch, now))
    }

    /// Whether a guarded card's subresource or post may go ahead: an
    /// unlock cookie, or the page's own capability (`?t=`).
    fn authorized(&self, card: &Card, req: &CardRequest, now: Millis) -> bool {
        if self.unlocked(card, req, now) {
            return true;
        }
        let (Some(key), Some(cap)) = (self.cookie_key(), req.query_value("t")) else { return false };
        key.verify_cap(cap, card.id.as_str(), &card.token, card.password_epoch, now)
    }

    /// The key a public card's page posts its actions with: none for a
    /// guarded card (its capability is that), nor one that declares none.
    fn page_key(&self, card: &Card) -> Option<String> {
        let takes = matches!(&card.payload, CardPayload::InteractiveHtml { actions, .. } if !actions.is_empty());
        (takes && !card.locked()).then(|| self.cookie_key().map(|key| key.sign_page(card.id.as_str(), &card.token, card.password_epoch))).flatten()
    }

    /// Whether an action passes the cross-site check, or why not: not of a
    /// type only a form sends, nor a simple post without the page's key. It
    /// is no proof the card's own page sent it: whoever holds the link can
    /// pass it (this module's docs). A guarded card's is
    /// [`authorized`](Self::authorized) already, by its unlock.
    fn cross_site_check(&self, card: &Card, req: &CardRequest) -> Result<(), (u16, &'static str)> {
        const ELSEWHERE: (u16, &str) = (403, "an action comes from the card's own page");
        let (Ok(origin), Ok(content_type)) = (req.header_once("origin"), req.header_once("content-type")) else {
            return Err((400, "an action names its `Origin` and its `Content-Type` once"));
        };
        // `null` is what the card's own page says (and what others may).
        if origin.is_some_and(|from| from != "null" && !from.eq_ignore_ascii_case(req.origin.trim_end_matches('/'))) {
            return Err(ELSEWHERE);
        }
        match media_type(content_type.unwrap_or_default()).as_str() {
            "application/json" => Ok(()),
            "text/plain" if card.locked() => Ok(()),
            "text/plain" => {
                let (Some(key), Some(given)) = (self.cookie_key(), req.query_value("t")) else { return Err(ELSEWHERE) };
                key.verify_page(given, card.id.as_str(), &card.token, card.password_epoch).then_some(()).ok_or(ELSEWHERE)
            }
            _ => Err((415, "an action is sent as application/json")),
        }
    }

    async fn og(&self, card: &Card, now: Millis) -> CardResponse {
        if generic_preview(card, now) {
            return match generic_png(card.locked()) {
                Ok(png) => CardResponse::new(200, "image/png", png).private(),
                Err(why) => {
                    eprintln!("pill-hub: cards: {why}");
                    CardResponse::new(500, "text/plain; charset=utf-8", b"The preview could not be drawn.".to_vec()).with("cache-control", "no-store")
                }
            };
        }
        let id = card.id.clone();
        let found = self.blocking(move |store| store.file(&id, "og").and_then(|file| file.map(|file| store.blob_path(&file).map(|path| (file, path))).transpose())).await;
        match found.and_then(|found| found) {
            Ok(Some((file, path))) => CardResponse { status: 200, headers: vec![("content-type".into(), file.mime.clone())], body: CardBody::File { path, start: 0, len: file.size } }.with("cache-control", "public, max-age=60"),
            _ => match generic_png(false) {
                Ok(png) => CardResponse::new(200, "image/png", png).with("cache-control", "public, max-age=60"),
                Err(_) => not_found(),
            },
        }
    }

    fn lock_form(&self, card: &Card, now: Millis, base: &str, wrong: bool) -> String {
        let head = og_tags(card, now, &format!("{base}/og.png?v={}", card.version), LOCKED_TITLE, LOCKED_DESCRIPTION);
        let said = if wrong { "<p class=\"note\" role=\"alert\">That password is not right.</p>" } else { "" };
        let inner = format!(
            "<section class=\"field\"><div class=\"head\">{LOCKED_TITLE}<span>{LOCKED_DESCRIPTION}</span></div></section>\
             <form method=\"post\" action=\"{base}/unlock\" class=\"note\">{said}\
             <label for=\"pw\" style=\"display:block;font-weight:600;color:var(--ink);margin-bottom:8px\">Password</label>\
             <input id=\"pw\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required autofocus style=\"width:100%;font:inherit;font-size:17px;padding:12px 14px;border:0;border-radius:14px;background:var(--well);color:var(--ink)\">\
             <button type=\"submit\" style=\"margin-top:12px;width:100%;font:inherit;font-size:17px;font-weight:650;padding:12px;border:0;border-radius:999px;background:var(--ink);color:var(--card)\">Open</button></form>",
            base = escape(base),
        );
        templates::plain_page(LOCKED_TITLE, &head, &inner)
    }

    /// An agent's page (an interactive card's, a site's): read, given the
    /// hub's tags, links and helper, or served as it is past
    /// [`HTML_REWRITE_MOST`].
    async fn agent_page(&self, card: &Card, name: &'static str, now: Millis, base: &str, cap: Option<&str>, (title, description): (&str, &str)) -> CardResponse {
        let id = card.id.clone();
        let found = self.blocking(move |store| store.file(&id, name).and_then(|file| file.map(|file| store.blob_path(&file).map(|path| (file, path))).transpose())).await;
        let (file, path) = match found.and_then(|found| found) {
            Ok(Some(found)) => found,
            _ => return not_found(),
        };
        let image = format!("{base}/og.png?v={}", card.version);
        let tags = og_tags(card, now, &image, title, description);
        if file.size > HTML_REWRITE_MOST {
            // Too large to read and rewrite: served as it is. Never for a
            // guarded or minimal card, whose head must not say more.
            if card.locked() || card.og_mode == CardOgMode::Minimal {
                return CardResponse::new(413, "text/plain; charset=utf-8", b"This page is too large to serve.".to_vec());
            }
            return CardResponse { status: 200, headers: vec![("content-type".into(), file.mime.clone())], body: CardBody::File { path, start: 0, len: file.size } };
        }
        // Read and rewritten off the runtime, in the cards' I/O slots.
        let (card, base, cap) = (card.clone(), base.to_owned(), cap.map(str::to_owned));
        let key = cap.clone().or_else(|| self.page_key(&card));
        let rewritten = self
            .blocking(move |_| {
                let bytes = std::fs::read(path).ok()?;
                Some(rewrite_html(&String::from_utf8_lossy(&bytes), &card, &tags, &base, cap.as_deref(), key.as_deref()))
            })
            .await;
        match rewritten {
            Ok(Some(page)) => CardResponse::html(200, page),
            _ => not_found(),
        }
    }

    async fn page(&self, card: &Card, req: &CardRequest, now: Millis, base: &str) -> CardResponse {
        if card.locked() && !self.unlocked(card, req, now) {
            return CardResponse::html(200, self.lock_form(card, now, base, false)).private();
        }
        // A guarded page's own links carry a capability: its origin is
        // opaque, so they carry no cookie.
        let cap = card.locked().then(|| self.cookie_key().map(|key| key.sign_cap(card.id.as_str(), &card.token, card.password_epoch, now))).flatten();
        let image = format!("{base}/og.png?v={}", card.version);
        let answer = match &card.payload {
            CardPayload::Structured { template, title, subtitle, summary, data, accent, .. } => {
                let structured = templates::Structured { template: *template, title, subtitle: subtitle.as_deref(), summary: summary.as_deref(), data, accent: accent.as_deref(), built_at_ms: card.updated_at };
                match templates::render(&structured) {
                    Ok(rendered) => {
                        let head = og_tags(card, now, &image, &rendered.meta.title, &rendered.meta.description);
                        CardResponse::html(200, templates::page_html(&rendered, &page_title(card, &rendered.meta.title), &head))
                    }
                    Err(why) => CardResponse::html(500, templates::plain_page("Card", "", &format!("<p class=\"note\">This card could not be drawn: {}</p>", escape(&why)))),
                }
            }
            CardPayload::InteractiveHtml { title, caption, summary, .. } => {
                let description = caption.clone().or_else(|| summary.clone()).unwrap_or_default();
                self.agent_page(card, "index", now, base, cap.as_deref(), (title, &description)).await
            }
            CardPayload::Preview { preview, title, description, source, .. } => {
                let description = description.clone().unwrap_or_default();
                let head = og_tags(card, now, &image, title, &description);
                match (preview, source) {
                    (_, CardSource::Bundle { .. }) => self.agent_page(card, "index", now, base, cap.as_deref(), (title, &description)).await,
                    (PreviewKind::Website, CardSource::Attachment { .. }) => self.agent_page(card, "source", now, base, cap.as_deref(), (title, &description)).await,
                    (_, CardSource::Inline { data }) => CardResponse::html(200, templates::plain_page(&page_title(card, title), &head, &(preview_header(title, &description) + &data_table(data)))),
                    _ => {
                        let id = card.id.clone();
                        let mime = self.blocking(move |store| store.file(&id, "source")).await.ok().and_then(Result::ok).flatten().map(|f| f.mime).unwrap_or_default();
                        let body = media_html(*preview, &mime, title, base, cap.as_deref());
                        CardResponse::html(200, templates::plain_page(&page_title(card, title), &head, &(preview_header(title, &description) + &body)))
                    }
                }
            }
        };
        if answer.status != 200 {
            return answer;
        }
        if card.locked() {
            return answer.set("referrer-policy", "no-referrer").private();
        }
        // Unlocked: cached only as long as it is still this page, so a
        // revoke or a change holds at once. A large page served as it is
        // is not read here for its tag.
        if matches!(answer.body, CardBody::File { .. }) {
            return answer.set("cache-control", "public, no-cache");
        }
        // Its tag is a digest of the page, worked off the runtime.
        let version = card.version;
        let tagged = self
            .blocking(move |_| {
                let mut digest = Sha256::new();
                if let CardBody::Bytes(bytes) = &answer.body {
                    digest.update(bytes);
                }
                let etag = format!("\"p{version}-{}\"", &super::store::hex(&digest.finalize())[..24]);
                (answer, etag)
            })
            .await;
        let Ok((answer, etag)) = tagged else { return CardResponse::new(503, "text/plain; charset=utf-8", b"The hub is stopping.".to_vec()) };
        if req.header("if-none-match").is_some_and(|tags| tags.split(',').any(|t| t.trim() == etag)) {
            return CardResponse { status: 304, headers: vec![("etag".into(), etag)], body: CardBody::default() }.with("cache-control", "public, no-cache");
        }
        answer.with("etag", etag).set("cache-control", "public, no-cache")
    }

    async fn unlock(&self, card: &Card, req: &CardRequest, now: Millis, base: &str, hub_id: &str) -> CardResponse {
        let Some(hash) = card.password_hash.clone() else {
            return CardResponse::new(303, "text/plain; charset=utf-8", Vec::new()).with("location", format!("{base}/"));
        };
        let password = password_of(req).unwrap_or_default();
        let right = !password.is_empty() && secret::verify_password(hash, password).await;
        let key = self.cookie_key();
        match (right, key) {
            (true, Some(key)) => {
                let value = key.sign(card.id.as_str(), &card.token, card.password_epoch, now);
                CardResponse::new(303, "text/plain; charset=utf-8", Vec::new())
                    .with("location", format!("{base}/"))
                    .with("set-cookie", secret::set_cookie(hub_id, &card.token, &value))
                    .with("x-pill-card-auth", "ok")
                    .private()
            }
            _ => CardResponse::html(401, self.lock_form(card, now, base, true)).with("x-pill-card-auth", "fail").private(),
        }
    }

    /// A card's action, interactive or structured: only one the card
    /// declares, past the cross-site check. What that refuses is refused before the rate is
    /// taken, so it never uses the card's up; every attempt after it
    /// counts, one that does not fit too. The schema check (one compile,
    /// one validation) runs off the runtime. One whose thread was settled by
    /// hand, or is in an archived project, is answered `409`, not taken and
    /// lost: the thread may be restored, so not `410`, which is for a link
    /// that is over. One the hub auto-settled takes it and comes back.
    async fn action(&self, card: &Card, req: &CardRequest, now: Millis) -> CardResponse {
        let Some((actions, action_schema)) = card.payload.actions() else {
            return json_answer(404, serde_json::json!({ "error": NO_ACTIONS }));
        };
        if card.locked() && !self.authorized(card, req, now) {
            return json_answer(401, serde_json::json!({ "error": "unlock the card first" })).private();
        }
        if actions.is_empty() {
            return json_answer(404, serde_json::json!({ "error": NO_ACTIONS }));
        }
        if let Err((status, why)) = self.cross_site_check(card, req) {
            return json_answer(status, serde_json::json!({ "error": why }));
        }
        match self.limiter.take(&card.id, now) {
            Ok(()) => {}
            Err(Limited::Minute) => return json_answer(429, serde_json::json!({ "error": "too many actions: try again in a minute" })).with("retry-after", "60"),
            Err(Limited::Day) => return json_answer(429, serde_json::json!({ "error": "this card took all its actions for today" })).with("retry-after", "86400"),
        }
        if req.body.len() > ACTION_BODY_MOST {
            return json_answer(413, serde_json::json!({ "error": "an action is at most 8 KiB" }));
        }
        let Ok(payload) = serde_json::from_slice::<Value>(&req.body) else {
            return json_answer(400, serde_json::json!({ "error": "an action is a JSON object" }));
        };
        if let Err(why) = action_shape_ok(&payload, 0).and_then(|()| declared(&payload, actions, card.visibility)) {
            return json_answer(400, serde_json::json!({ "error": why }));
        }
        let schema = action_schema.cloned();
        let (fits, payload) = match self.blocking(move |_| (action_fits(&payload, schema.as_ref()), payload)).await {
            Ok(checked) => checked,
            Err(why) => {
                eprintln!("pill-hub: cards: an action could not be checked: {why}");
                return json_answer(503, serde_json::json!({ "error": "the card's owner cannot take actions now" }));
            }
        };
        if let Err(why) = fits {
            return json_answer(400, serde_json::json!({ "error": why }));
        }
        match self.hears(card.thread.as_ref()).await {
            Ok(true) => {}
            Ok(false) => return json_answer(409, serde_json::json!({ "error": "this card takes no actions now" })),
            Err(why) => {
                eprintln!("pill-hub: cards: an action's thread could not be read: {why}");
                return json_answer(503, serde_json::json!({ "error": "the card's owner cannot take actions now" }));
            }
        }
        match self.deliver_action(card, payload) {
            Ok(()) => json_answer(202, serde_json::json!({ "ok": true })),
            Err(why) => {
                eprintln!("pill-hub: cards: an action was not delivered: {why}");
                json_answer(503, serde_json::json!({ "error": "the card's owner cannot take actions now" }))
            }
        }
    }

    async fn asset(&self, card: &Card, req: &CardRequest, now: Millis, path: &str) -> CardResponse {
        if card.locked() && !self.authorized(card, req, now) {
            return CardResponse::new(401, "text/plain; charset=utf-8", b"Unlock the card first.".to_vec()).private();
        }
        // Decoded a segment at a time; a segment that decodes to a
        // separator, a NUL, `.` or `..` names nothing. Files are looked up
        // by name among the card's own (never a path on disk), so nothing
        // outside them can answer.
        let Some(path) = asset_path(path) else { return not_found() };
        let name = if path == "source" { "source".to_owned() } else { format!("asset:{path}") };
        self.file_answer(card, name, req).await
    }

    /// One of the card's files, whole or the one range asked, read when it
    /// is sent.
    async fn file_answer(&self, card: &Card, name: String, req: &CardRequest) -> CardResponse {
        let id = card.id.clone();
        let found = self.blocking(move |store| store.file(&id, &name).and_then(|file| file.map(|file| store.blob_path(&file).map(|path| (file, path))).transpose())).await;
        let (file, path) = match found.and_then(|found| found) {
            Ok(Some(found)) => found,
            _ => return not_found(),
        };
        if file.size > SERVED_MOST {
            return CardResponse::new(413, "text/plain; charset=utf-8", b"This file is too large to serve.".to_vec());
        }
        let etag = format!("\"{}-{}\"", &file.sha256[..32.min(file.sha256.len())], card.version);
        if !card.locked() && req.header("if-none-match").is_some_and(|tags| tags.split(',').any(|t| t.trim() == etag)) {
            return CardResponse { status: 304, headers: vec![("etag".into(), etag)], body: CardBody::default() };
        }
        let len = file.size;
        let answer = |status: u16, body: CardBody| CardResponse { status, headers: vec![("content-type".into(), file.mime.clone())], body }.with("etag", etag.clone()).with("accept-ranges", "bytes");
        // A range applies to the whole file only when `If-Range` (if any) names it.
        let if_range_ok = req.header("if-range").is_none_or(|tag| tag.trim() == etag);
        match if_range_ok.then(|| range_of(req.header("range"), len)).flatten() {
            None => answer(200, CardBody::File { path, start: 0, len }),
            Some(Ok((start, end))) => answer(206, CardBody::File { path, start, len: end - start + 1 }).with("content-range", format!("bytes {start}-{end}/{len}")),
            Some(Err(())) => answer(416, CardBody::default()).with("content-range", format!("bytes */{len}")),
        }
    }
}

/// An asset's path, each segment percent-decoded, or none when a segment
/// is empty, `.`, `..`, or decodes to `/`, `\\`, a NUL or text that is not
/// UTF-8.
pub fn asset_path(raw: &str) -> Option<String> {
    let mut out = Vec::new();
    for seg in raw.split('/') {
        let bytes = seg.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                let pair = bytes.get(i + 1..i + 3)?;
                decoded.push(u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?);
                i += 3;
            } else {
                decoded.push(bytes[i]);
                i += 1;
            }
        }
        let seg = String::from_utf8(decoded).ok()?;
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(['/', '\\', '\0']) {
            return None;
        }
        out.push(seg);
    }
    (!out.is_empty()).then(|| out.join("/"))
}

fn method_not_allowed(allow: &str) -> CardResponse {
    CardResponse::new(405, "text/plain; charset=utf-8", b"Not allowed.".to_vec()).with("allow", allow)
}

fn json_answer(status: u16, body: Value) -> CardResponse {
    CardResponse::new(status, "application/json", body.to_string().into_bytes()).with("cache-control", "no-store")
}

/// An expired or revoked card's page: it names nothing of the card.
fn gone(card: &Card, now: Millis, base: &str) -> CardResponse {
    let words = match card.status(now) {
        CardStatus::Revoked => "This link was turned off.",
        _ => "This link has expired.",
    };
    let head = format!(
        "<meta property=\"og:title\" content=\"{LOCKED_TITLE}\">\n<meta property=\"og:description\" content=\"{words}\">\n<meta property=\"og:image\" content=\"{}\">\n",
        escape(&format!("{base}/og.png?v={}", card.version))
    );
    CardResponse::html(410, templates::plain_page(LOCKED_TITLE, &head, &format!("<section class=\"field\"><div class=\"head\">{LOCKED_TITLE}</div></section><p class=\"note\">{words}</p>"))).private()
}

/// The password a form or a JSON body carries.
fn password_of(req: &CardRequest) -> Option<String> {
    if req.body.len() > BODY_MOST {
        return None;
    }
    let json = req.header("content-type").is_some_and(|t| t.to_ascii_lowercase().starts_with("application/json"));
    if json {
        let value: Value = serde_json::from_slice(&req.body).ok()?;
        return value.get("password").and_then(Value::as_str).map(str::to_owned);
    }
    let body = std::str::from_utf8(&req.body).ok()?;
    body.split('&').find_map(|pair| pair.strip_prefix("password=")).map(form_decode)
}

/// `application/x-www-form-urlencoded` decoding of one value.
fn form_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|pair| u8::from_str_radix(pair, 16).ok()) {
                Some(b) => {
                    out.push(b);
                    i += 2;
                }
                None => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn preview_header(title: &str, description: &str) -> String {
    let sub = if description.is_empty() { String::new() } else { format!("<span>{}</span>", escape(description)) };
    format!("<section class=\"field\"><div class=\"head\">{}{sub}</div></section>", escape(title))
}

/// A preview's media: a picture, a video, or a link to the file, linked
/// absolutely under `base` (with a guarded page's capability).
fn media_html(preview: PreviewKind, mime: &str, title: &str, base: &str, cap: Option<&str>) -> String {
    let src = escape(&format!("{base}/assets/source{}", cap_query(cap)));
    if mime.starts_with("image/") || (preview == PreviewKind::Image && mime.is_empty()) {
        format!("<p class=\"note\"><img src=\"{src}\" alt=\"{}\" style=\"width:100%;height:auto;border-radius:16px\"></p>", escape(title))
    } else if mime.starts_with("video/") || (preview == PreviewKind::Video && mime.is_empty()) {
        format!("<p class=\"note\"><video src=\"{src}\" controls playsinline preload=\"metadata\" style=\"width:100%;border-radius:16px\"></video></p>")
    } else if mime.starts_with("audio/") {
        format!("<p class=\"note\"><audio src=\"{src}\" controls preload=\"metadata\" style=\"width:100%\"></audio></p>")
    } else {
        format!("<p class=\"note\"><a href=\"{src}\">Open {}</a></p>", escape(title))
    }
}

/// Inline data as a table: `{columns, rows}` as given, an array of
/// objects by their keys, else the JSON itself.
pub fn data_table(data: &Value) -> String {
    let cell = |v: &Value| match v {
        Value::String(s) => escape(s),
        Value::Null => String::new(),
        other => escape(&other.to_string()),
    };
    let table = |columns: Vec<String>, rows: Vec<Vec<String>>| {
        let head: String = columns.iter().map(|c| format!("<th>{}</th>", escape(c))).collect();
        let body: String = rows.iter().map(|r| format!("<tr>{}</tr>", r.iter().map(|c| format!("<td>{c}</td>")).collect::<String>())).collect();
        format!("<div class=\"note\" style=\"overflow-x:auto\"><table style=\"width:100%;border-collapse:collapse;font-variant-numeric:tabular-nums\"><thead><tr>{head}</tr></thead><tbody>{body}</tbody></table></div>")
    };
    if let (Some(columns), Some(rows)) = (data.get("columns").and_then(Value::as_array), data.get("rows").and_then(Value::as_array)) {
        let columns = columns.iter().map(|c| c.as_str().map(str::to_owned).unwrap_or_else(|| c.to_string())).collect();
        let rows = rows.iter().take(1_000).map(|r| r.as_array().map(|r| r.iter().map(cell).collect()).unwrap_or_else(|| vec![cell(r)])).collect();
        return table(columns, rows);
    }
    if let Some(items) = data.as_array().filter(|items| !items.is_empty() && items.iter().all(Value::is_object)) {
        let mut columns: Vec<String> = Vec::new();
        for item in items {
            for key in item.as_object().into_iter().flat_map(|o| o.keys()) {
                if !columns.contains(key) {
                    columns.push(key.clone());
                }
            }
        }
        let rows = items.iter().take(1_000).map(|item| columns.iter().map(|c| item.get(c).map(cell).unwrap_or_default()).collect()).collect();
        return table(columns, rows);
    }
    format!("<pre class=\"note\" style=\"white-space:pre-wrap\">{}</pre>", escape(&serde_json::to_string_pretty(data).unwrap_or_default()))
}
