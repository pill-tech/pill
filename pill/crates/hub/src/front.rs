//! What the hub answers over plain HTTP, beside the feed and the node line.
//!
//! The hub serves the web client to every screen: browsers, phones, iPads
//! and the desktop app's WebView. So updating the hub updates every
//! client. On the clients' address, a request that is a WebSocket upgrade
//! goes to the feed; any other `GET` is answered here:
//!
//! - `/healthz`: 200 `{"ok":true,"phase":"healthy","version":…,
//!   "app_version":…,"phase_elapsed_ms":…}` while the hub serves, 503 with
//!   the phase while it starts, drains or updates (with the `part` of the
//!   start it is in, while it starts, and how long it has been in it).
//!   `app_version` is what the app's `pill-build.json` says it was built as, read again on each request so a swapped app
//!   shows at once (`null` with no app, no stamp, or none in it).
//!   `gateway_upgrade` is where replacing a gateway on an older program
//!   file after an update is, one word (`none`, `waiting`, `draining`,
//!   `starting`, `ready`, `degraded`; [`crate::gateway::Upgrade`]), never
//!   a process, a path or an error: the watchdog keeps an update on
//!   probation until it is `ready`, and rolls it back if not.
//!   `local_node` is whether this machine's node runs under the hub now
//!   (`false` while it runs none: standalone, a shadow, demoted, revoked or
//!   no `pill-node` beside it), so the desktop app offers a page the
//!   proof that it is on this machine only while there is a node to check
//!   it (Ruling 44). `local_node_connected` is whether that node has its
//!   line to the hub now: `false` with `local_node: true` is a node that
//!   runs and has not connected (yet, just after a start, or at all). It
//!   never decides `ok`: a hub whose node is away still serves every
//!   client, and the node connects only once the hub does. `runner` is
//!   whether the hub's runner still moves, one word (`starting`,
//!   `healthy`, `stalled`, `disabled`;
//!   [`crate::runner::health::RunnerState`]), with `runner_lag_ms` and
//!   `runner_rev_lag`, numbers alone, never its stage or a thread: a hub
//!   whose runner is stalled answers 503 with `ok: false` though its phase
//!   is `healthy`. The
//!   watchdog and every client ask it to know the hub is back. Any origin
//!   may read it, as `/pill.json`: a screen probes each way to its hub
//!   from the origin it was loaded from.
//! - `/pill.json`: where the feed is and which hub this is
//!   (`{"url":"/","hub_key":"hpk_…","relay_hub_key":"…"}`): the `hpk_` key
//!   a direct pairing link names, and, only while the owner keeps the relay
//!   on, the Ed25519 key a relay link names. Both are public; neither is a
//!   token, and a screen checks them before it sends its own token down a
//!   way it has not used. Any page can read them, so they are a stable id
//!   of this hub to any site a screen on its network visits; the relay key
//!   is left out while the relay is off so it says no more than it must
//!   (`SECURITY.md`). Where the hub offers the app in Chinese it says so
//!   too (`"i18n_chinese":true`, left out otherwise), for a screen not
//!   paired yet. Never a token: a screen is paired with a pairing link, or
//!   by the desktop app. Any origin may read it
//!   (`access-control-allow-origin: *`, and an `OPTIONS` preflight
//!   answered): app.pill.link's page asks a hub's address for it from its
//!   own origin. It is one of the only answers here that say anything of
//!   CORS (with `/healthz`, `/whats-new.json` and `/files/stream/<ticket>`),
//!   and none allows credentials.
//! - `/whats-new.json`: the What's New of the release channel the
//!   workspace follows, `{"schema":1,"channel":…,"current_version":…,
//!   "releases":[…]}`: the app's own (`whats-new-<channel>.json` among its
//!   files) and the signed one the hub fetched and verified, merged
//!   ([`crate::release::Releases::whats_new`]). Read from any origin as
//!   `/pill.json` is, never cached, and `"releases":[]` while there is none.
//! - `/files/stream/<ticket>`: a file's raw bytes, by a short-lived ticket
//!   the member's app was given (`files.stream_ticket`), with one byte
//!   `Range` and CORS of its own ([`crate::file_stream`]); answered only to
//!   a peer on this machine or the tailnet, never in the clear over the
//!   local network.
//! - anything else: the app's files (`PILL_HUB_APP`, else `app/` near the
//!   hub's program: beside it, in `share/pill`, or in a macOS app's
//!   `Resources`), `index.html` for a route; the app's sandbox host page
//!   (`/sandbox/frame.html`) under a policy of its own
//!   ([`SANDBOX_FRAME_CSP`], [`SANDBOX_FRAME_CONNECTIONS`]), its twin the
//!   Library draws a file in (`/sandbox/draw.html`) under the same and in a
//!   process of its own ([`SANDBOX_DRAW_ISOLATION`]), and the page an
//!   OAuth server sends a browser back to where the screen has no straight
//!   line to its hub (`/oauth/callback`, [`OAUTH_BOUNCE_CSP`]). A text file of the app (its
//!   pages, scripts, styles, SVG, JSON, WebAssembly) or a raw TrueType font
//!   (`.ttf`, never `.woff2`, which is compressed already) is sent gzipped to a
//!   browser that takes gzip ([`accepts_gzip`]), and every such answer says
//!   `vary: Accept-Encoding`; the hashed `/assets/` are gzipped once and kept
//!   ([`GzipCache`]). A hashed asset the build wrote beside itself brotli'd
//!   (`<name>.br`, by `client/app/vite.config.ts`) is sent as that to a
//!   browser that names `br` at least as gladly as gzip ([`accepts_brotli`]);
//!   gzip, then the bytes as they are, otherwise.
//!
//! On the nodes' address, `GET /fleet/artifact/<name>` gives a paired node
//! a release file the hub fetched and verified once ([`crate::release`]), and
//! `/fleet/artifact/v<version>/<file>` what proves where it was built.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

/// The most a request's head may be.
const HEAD_MOST: usize = 16 * 1024;
/// How long a connection may take to send its request's head.
const HEAD_WITHIN: Duration = Duration::from_secs(10);
/// How long a kept-open connection may sit idle before its next request's
/// first byte; then it is closed (said to the browser as `keep-alive:
/// timeout=30`).
const KEEP_ALIVE_IDLE: Duration = Duration::from_secs(30);
/// The most requests one connection is answered (`keep-alive: max=100`):
/// the last says `connection: close`.
const KEEP_ALIVE_MAX: usize = 100;
/// What a kept-open answer says of the connection, beside `connection:
/// keep-alive`.
const KEEP_ALIVE_SAID: &str = "timeout=30, max=100";
/// How long a closing connection waits for what the peer still sends after
/// the hub's FIN, read and thrown away, so the kernel never answers unread
/// bytes with a reset that could cut off the end of the answer.
const LINGER: Duration = Duration::from_millis(200);

/// The CORS header of `/pill.json`, `/healthz` and `/whats-new.json` (and,
/// with its own, of `/files/stream/<ticket>`: [`crate::file_stream`]), and
/// of no other answer: any page may read where a hub's feed is, which hub
/// it is, whether it is healthy, and its public release notes. They hold no
/// token, set no cookie and read none, so
/// `access-control-allow-credentials` is never sent beside it (and a
/// browser would refuse `*` with credentials anyway).
const ANY_ORIGIN: (&str, &str) = ("access-control-allow-origin", "*");

/// The paths any origin may read ([`ANY_ORIGIN`]), exactly as written.
const PUBLIC_JSON: [&str; 3] = ["/pill.json", "/healthz", "/whats-new.json"];

/// The `content-security-policy` of the app's pages (`index.html`, the
/// page every route is answered with, and any other `.html` of the app's),
/// in place of the `frame-ancestors` alone every other answer says. As the
/// static host's (`client/app/public/_headers`), so a page served by a hub
/// (a browser, a phone, the desktop app's WebView) holds to the same
/// policy: no picture, font, sound, object or frame a page's words name is
/// ever fetched from another address.
/// - `script-src 'self'`, never `'unsafe-inline'` or `'unsafe-eval'`: the
///   app has no inline script, so a script injected into its page never
///   runs. An `html-view`, a wiki page's diagram frame and a Sidebar View
///   run inline scripts, but in a sandboxed frame loaded from `/sandbox/frame.html`,
///   which keeps a policy of its own ([`SANDBOX_FRAME_CSP`]); a `srcdoc`
///   frame would inherit this one. `'wasm-unsafe-eval'`: the Markdown
///   renderer's parser is WebAssembly.
/// - `style-src 'unsafe-inline'`: style attributes and props, injected
///   highlighter styles, and `index.html`'s inline `@font-face`.
/// - `img-src`/`media-src` `data:` `blob:`: pictures come over the line as
///   `data:` addresses; files, recordings and snapshots as `blob:` ones.
///   `media-src http://127.0.0.1:*`: the desktop app's loopback media proxy
///   (`206` by Range, on a port of its own, token-gated) that a video read
///   over pill.link plays from (`files/relayStream.ts`).
/// - `connect-src`: scripts alone reach it, the app's own. A screen tries
///   each way to its hub (this address, another on the network or the
///   tailnet, over `http:` or `https:`, and a relay over `wss:`), so every
///   scheme of those stays open. `ipc:` is the desktop app's own IPC (Tauri
///   2 on macOS and Linux posts to `ipc://localhost/<command>`; on Windows
///   `http://ipc.localhost`, which `http:` covers): without it the webview
///   blocks that request and Tauri falls back to its slower message channel,
///   with an error in the console each time the page loads. A browser has no
///   such scheme, so it opens nothing there.
/// - `worker-src blob:` and `frame-src blob:`: workers a library starts from
///   code it holds, and PDFs opened from `blob:` addresses.
/// - `frame-src https://live.browser-use.com`: a running Browser Use cloud
///   browser's live view (NI-P4), watched in its picture-in-picture and
///   taken over in its expanded view, in a sandboxed frame at an address
///   the app checks is exactly that origin (`thread/liveSession.ts`). That
///   origin alone, never a wildcard nor another of Browser Use's hosts.
/// - `frame-src https://*.run.cloud`: a running Run Cloud simulator's live
///   H.264 stream (its signed viewer on a fleet host of its own,
///   `ios-prod-20.run.cloud`), framed the same way. The app frames only a
///   host it checks is one viewer label deep (`ios-…`, `android-…`) with
///   its signed query (`thread/liveSession.ts`, the hub's
///   `pill_proto::run_cloud_viewer_url`); never `run.cloud` itself (a
///   wildcard never covers its bare domain).
/// - `frame-src https://dashboard.instabox.sh`: a running cloud sandbox's
///   screen in its provider's own viewer, where that is how it is shown
///   (`pill_proto::sandbox_viewer_url`: that origin's `/desktop/<id>` with
///   its token alone). By VNC, the usual way, nothing is framed.
/// - `frame-src https://docs.google.com/{document,spreadsheets,presentation}/`:
///   a Google Doc, Sheet or Slides deck linked as a deliverable (DL-4)
///   shown live in the person's own Google session, in a sandboxed frame at
///   an address the app rebuilds from the document's id
///   (`deliverables/providerUrl.ts`). Those three paths alone: never
///   another of Google's pages (a Form), nor any other site. The app's
///   static host (`public/_headers`) allows the Browser Use origin above
///   but none of these three; there a document's live view says it cannot
///   show, and opens on its panel. The desktop app's windows are on the
///   hub's own page, so this policy is theirs too (`tauri.conf.json`'s is
///   for the page the shell carries itself, which frames nothing).
/// - `frame-ancestors 'self'`, as every answer: see [`respond`].
pub const APP_CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; media-src 'self' data: blob: http://127.0.0.1:*; connect-src 'self' ipc: http: https: ws: wss:; worker-src 'self' blob:; frame-src 'self' blob: https://docs.google.com/document/ https://docs.google.com/spreadsheets/ https://docs.google.com/presentation/ https://live.browser-use.com https://*.run.cloud https://dashboard.instabox.sh; manifest-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'self'";

/// [`APP_CSP`]'s `frame-src`, whole, as it stands there (a test holds the
/// two together, and the app's provider test reads it).
pub const APP_FRAME_SRC: &str = "frame-src 'self' blob: https://docs.google.com/document/ https://docs.google.com/spreadsheets/ https://docs.google.com/presentation/ https://live.browser-use.com https://*.run.cloud https://dashboard.instabox.sh;";

/// The `content-security-policy` of the app's sandbox host page
/// (`/sandbox/frame.html`, [`SANDBOX_FRAME`]), in place of [`APP_CSP`]: the
/// page an `html-view`, the diagram frame and a Sidebar View load, then hand
/// the page they draw. As the static host's (`client/app/public/_headers`).
/// - `sandbox allow-scripts allow-forms`: an opaque origin wherever it is
///   shown, framed or opened on its own, so no storage, cookies or reach
///   into the app. A frame's flags are the ones both its `sandbox`
///   attribute and this say: an `html-view` and the diagram frame are
///   `sandbox="allow-scripts"`, so they never gain forms; a Sidebar View is
///   `sandbox="allow-scripts allow-forms"`, so its `<form>` hears `submit`
///   and `reset`, while `form-action 'none'` (here and in the View's own
///   `<meta>` policy) still sends no form anywhere.
/// - `script-src` and `style-src 'unsafe-inline'` only: its bootstrap and
///   the page it is handed, whose own `<meta>` policy holds as well (the
///   diagram frame's lets only its two nonced scripts run).
/// - nothing loaded from anywhere: `default-src`, `connect-src`,
///   `frame-src 'none'`; pictures and media only from `data:` and `blob:`,
///   fonts from `data:` (none of them reach the network).
/// - `frame-ancestors 'self'`: framed by the app alone (see [`respond`]).
pub const SANDBOX_FRAME_CSP: &str = "sandbox allow-scripts allow-forms; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'self'";

/// Sent beside [`SANDBOX_FRAME_CSP`]: the page connects nowhere at all. No
/// CSP directive covers WebRTC, so a page drawn there could reach a STUN server
/// of its choosing; this names no address (an empty inner list, RFC 9651), and
/// blocks WebRTC and redirects as it does unless told otherwise. `data:` and
/// `blob:` are never held to it. Chrome and Edge 152 and later; another browser
/// passes over it. <https://wicg.github.io/connection-allowlists/>
pub const SANDBOX_FRAME_CONNECTIONS: (&str, &str) = ("connection-allowlist", "()");

/// Where the sandbox host page is in the app's folder.
const SANDBOX_FRAME: [&str; 2] = ["sandbox", "frame.html"];

/// Where the host page of the frame the Deliverables Library draws a file in
/// is: [`SANDBOX_FRAME`]'s twin, under the same policy.
const SANDBOX_DRAW: [&str; 2] = ["sandbox", "draw.html"];

/// Sent with [`SANDBOX_DRAW`] alone. Chrome and Edge run every sandboxed frame
/// of the app in one process between them; a document with this has one to
/// itself, so a file made to hold up the frame it is drawn in holds up no View
/// or card on the screen, and ends with its frame. Chrome and Edge 137 and
/// later; another browser passes over it. <https://wicg.github.io/document-isolation-policy/>
pub const SANDBOX_DRAW_ISOLATION: (&str, &str) = ("document-isolation-policy", "isolate-and-credentialless");

/// The `content-security-policy` of the static page a sign-in's browser
/// comes back to ([`OAUTH_BOUNCE`]), as the static host's
/// (`client/app/public/_headers`): its one script and its style, each pinned
/// by its hash, and nothing else. It connects nowhere either
/// ([`SANDBOX_FRAME_CONNECTIONS`]).
pub const OAUTH_BOUNCE_CSP: &str = "default-src 'none'; script-src 'sha256-vUmR7wlSgw0yTNA4FQNdgXAUn0+QH0rBaDxNnjny3r4='; style-src 'sha256-+LmHPUNLcucfvEDrfTU8TpKRchI57qP2Zxh+abRISvc='; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// Where that page is in the app's folder. Answered at `/oauth/callback`
/// too ([`crate::remote_mcp_oauth::BOUNCE_CALLBACK_PATH`]), never the app's
/// own page there: its address holds the one-time code.
const OAUTH_BOUNCE: [&str; 2] = ["oauth", "callback.html"];

/// Vite's content-hashed files under `/assets/`: a name is never reused for
/// other bytes, so they are kept for a year and never asked about again.
const ASSET_CACHE: &str = "public, max-age=31536000, immutable";

/// Every other file of the app (`index.html`, a route's page, the web
/// manifest): never stored at all. `no-cache` alone lets a browser keep a
/// copy to revalidate, and an iOS home-screen app (WebKit's standalone mode,
/// a WKWebView) has been seen to show that copy again after the hub
/// updated, naming chunks the new build no longer holds. `Pragma` says the
/// same to an HTTP/1.0 cache in between.
const PAGE_CACHE: [(&str, &str); 2] = [("cache-control", "no-store, no-cache, must-revalidate"), ("pragma", "no-cache")];

/// The types of the app's files worth gzipping: text (the licence texts at
/// `/licenses/OFL-*.txt` included), WebAssembly, and raw TrueType fonts
/// (`ttf`: the office viewer needs some byte for byte, so they cannot be
/// `woff2`, and they shrink by half or so). A `woff2` font is compressed
/// already, and pictures, models and unknown bytes are sent as they are.
const GZIP_KINDS: [&str; 9] = ["text/html", "text/javascript", "text/css", "text/plain", "image/svg+xml", "application/json", "application/manifest+json", "application/wasm", "font/ttf"];

/// A file smaller than this is sent as it is: gzip's own header and trailer
/// would eat most of what it saves.
const GZIP_LEAST: usize = 512;

/// A body larger than this is gzipped on the blocking pool, so a big chunk
/// (the app's script is megabytes) never holds up a runtime worker.
const GZIP_ON_POOL_OVER: usize = 16 * 1024;

/// The most files, and bytes of gzipped files, [`GzipCache`] keeps: more
/// files than one build of the app has assets (some 150), so a screen that
/// loads them all never pushes out what the next one asks for.
const GZIP_KEPT_FILES: usize = 256;
const GZIP_KEPT_BYTES: usize = 8 * 1024 * 1024;

/// How long after its last use [`GzipCache`] keeps anything: past the
/// screens that load at once (a new build's), a browser keeps the hashed
/// assets itself, and an idle hub holds none.
const GZIP_KEPT_IDLE: Duration = Duration::from_secs(10);

/// Said on every answer of a type that may be gzipped, gzipped or not: a
/// cache in between keeps each variant apart.
const VARY_ENCODING: (&str, &str) = ("vary", "Accept-Encoding");
const GZIPPED: (&str, &str) = ("content-encoding", "gzip");
const BROTLI: (&str, &str) = ("content-encoding", "br");

/// Whether a file of type `kind` ([`kind_of`]) is worth gzipping.
fn gzips(kind: &str) -> bool {
    let essence = kind.split(';').next().unwrap_or("").trim();
    GZIP_KINDS.iter().any(|k| essence.eq_ignore_ascii_case(k))
}

/// How gladly a request takes a content coding: its `Accept-Encoding`
/// (every line of it), the highest quality it gives any of `names`, and
/// apart the highest it gives `*`; None for what it does not say. Codings
/// are matched whole and in any case; a quality that is not a number from 0
/// to 1 is read as a refusal (0).
fn coding_quality(head: &Head, names: &[&str]) -> (Option<f32>, Option<f32>) {
    let (mut named, mut any) = (None::<f32>, None::<f32>);
    for (name, value) in &head.headers {
        if !name.eq_ignore_ascii_case("accept-encoding") {
            continue;
        }
        for item in value.split(',') {
            let mut parts = item.split(';');
            let coding = parts.next().unwrap_or("").trim();
            let q = parts
                .find_map(|param| param.split_once('=').filter(|(k, _)| k.trim().eq_ignore_ascii_case("q")).map(|(_, v)| v.trim()))
                .map_or(1.0, |v| v.parse::<f32>().ok().filter(|q| (0.0..=1.0).contains(q)).unwrap_or(0.0));
            let slot = if names.iter().any(|n| coding.eq_ignore_ascii_case(n)) {
                &mut named
            } else if coding == "*" {
                &mut any
            } else {
                continue;
            };
            *slot = Some(slot.map_or(q, |was| was.max(q)));
        }
    }
    (named, any)
}

/// How gladly a request takes gzip: as it names `gzip` (or `x-gzip`), else
/// as it names `*`.
fn gzip_quality(head: &Head) -> Option<f32> {
    let (named, any) = coding_quality(head, &["gzip", "x-gzip"]);
    named.or(any)
}

/// Whether a request takes a gzipped answer: its `Accept-Encoding` (every
/// line of it) names `gzip` (or `x-gzip`), or else `*`, with a quality above
/// zero (`gzip;q=0` refuses it). Codings are matched whole and in any case;
/// a quality that is not a number from 0 to 1 is read as a refusal.
pub fn accepts_gzip(head: &Head) -> bool {
    gzip_quality(head).is_some_and(|q| q > 0.0)
}

/// Whether a request is better sent brotli than gzip: its `Accept-Encoding`
/// names `br` itself (a `*` alone is not enough: brotli goes only where it
/// is asked for by name) with a quality above zero, and no lower than what
/// it gives gzip (`br;q=0.5, gzip` takes gzip).
pub fn accepts_brotli(head: &Head) -> bool {
    let (Some(br), _) = coding_quality(head, &["br"]) else { return false };
    br > 0.0 && br >= gzip_quality(head).unwrap_or(0.0)
}

/// What a hashed asset is sent as to a browser that takes brotli: the file
/// the build wrote beside it (`<name>.br`), a plain file in the same folder
/// (never a link, a folder or an empty file). None: there is none, and the
/// asset is sent as it would be otherwise. A hashed name never holds other
/// bytes, so the two never disagree. It is opened without following a link
/// and judged by the handle it was read through, so nothing swapped in
/// between the look and the read is sent.
async fn brotli_beside(file: &Path) -> Option<Vec<u8>> {
    let mut name = file.file_name()?.to_os_string();
    name.push(".br");
    let beside = file.with_file_name(name);
    let mut options = tokio::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW);
    #[cfg(not(unix))]
    if tokio::fs::symlink_metadata(&beside).await.ok()?.file_type().is_symlink() {
        return None;
    }
    let mut opened = options.open(&beside).await.ok()?;
    let meta = opened.metadata().await.ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    opened.read_to_end(&mut bytes).await.ok()?;
    (!bytes.is_empty()).then_some(bytes)
}

/// `bytes` gzipped at `level`, or None when that is no smaller.
fn gzip(bytes: &[u8], level: u32) -> Option<Vec<u8>> {
    let mut out = flate2::write::GzEncoder::new(Vec::with_capacity(bytes.len() / 3), flate2::Compression::new(level));
    out.write_all(bytes).ok()?;
    let mut out = out.finish().ok()?;
    // Often kept: none of what it grew by.
    out.shrink_to_fit();
    (out.len() < bytes.len()).then_some(out)
}

/// [`gzip`], on the blocking pool for a large body. An error: the pool did
/// not run it to the end (it panicked, or the runtime is shutting down),
/// which says nothing of whether gzip shrinks the bytes.
async fn gzip_off_thread(bytes: Arc<Vec<u8>>, level: u32) -> Result<Option<Vec<u8>>, tokio::task::JoinError> {
    if bytes.len() <= GZIP_ON_POOL_OVER {
        return Ok(gzip(&bytes, level));
    }
    tokio::task::spawn_blocking(move || gzip(&bytes, level)).await
}

/// What a file on disk was when it was gzipped: a file changed since (its
/// length or its time) is gzipped again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
}

impl Stamp {
    /// None where the system keeps no time for a file: such a file is never
    /// kept.
    fn of(meta: &std::fs::Metadata) -> Option<Stamp> {
        Some(Stamp { len: meta.len(), modified: meta.modified().ok()? })
    }
}

/// One file gzipped: its bytes, or None when gzip made it no smaller.
struct Gzipped {
    stamp: Stamp,
    bytes: Option<Arc<Vec<u8>>>,
    used: u64,
}

/// The app's hashed `/assets/` files, gzipped once and kept: at most
/// [`GZIP_KEPT_FILES`] files and [`GZIP_KEPT_BYTES`] of gzipped bytes, the
/// least lately used let go first, and all of them once none was used for
/// [`GZIP_KEPT_IDLE`]. A file is known by its path and checked against its
/// length and time on disk at every use.
#[derive(Default)]
pub struct GzipCache {
    kept: Arc<Mutex<GzipKept>>,
}

#[derive(Default)]
struct GzipKept {
    files: HashMap<PathBuf, Gzipped>,
    bytes: usize,
    clock: u64,
    /// When a file was last looked for or kept.
    used_at: Option<Instant>,
    /// Whether a task waits to let all of it go ([`GzipCache::let_go_idle`]).
    watched: bool,
}

impl GzipCache {
    /// What `file`, as `stamp` says it is now, gzipped to: `Some(None)` when
    /// it was no smaller gzipped; None when it is not kept (or has changed).
    fn get(&self, file: &Path, stamp: Stamp) -> Option<Option<Arc<Vec<u8>>>> {
        let mut kept = self.kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.clock += 1;
        kept.used_at = Some(Instant::now());
        let now = kept.clock;
        let entry = kept.files.get_mut(file).filter(|e| e.stamp == stamp)?;
        entry.used = now;
        Some(entry.bytes.clone())
    }

    /// Keeps what `file` (as `stamp`) gzipped to, letting the least lately
    /// used go while there are too many. One too large to keep at all lets
    /// go of what was kept for the file before.
    fn put(&self, file: PathBuf, stamp: Stamp, bytes: Option<Arc<Vec<u8>>>) {
        let size = bytes.as_ref().map_or(0, |b| b.len());
        let mut kept = self.kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if size > GZIP_KEPT_BYTES {
            if let Some(old) = kept.files.remove(&file) {
                kept.bytes -= old.bytes.as_ref().map_or(0, |b| b.len());
            }
            return;
        }
        kept.clock += 1;
        kept.used_at = Some(Instant::now());
        let used = kept.clock;
        if let Some(old) = kept.files.insert(file, Gzipped { stamp, bytes, used }) {
            kept.bytes -= old.bytes.as_ref().map_or(0, |b| b.len());
        }
        kept.bytes += size;
        while kept.files.len() > GZIP_KEPT_FILES || kept.bytes > GZIP_KEPT_BYTES {
            let Some(oldest) = kept.files.iter().min_by_key(|(_, e)| e.used).map(|(path, _)| path.clone()) else { break };
            if let Some(gone) = kept.files.remove(&oldest) {
                kept.bytes -= gone.bytes.as_ref().map_or(0, |b| b.len());
            }
        }
    }

    /// Lets everything kept go, its map's room too, once nothing was used for
    /// `idle`: one task at a time, which ends then, or with the cache.
    fn let_go_idle(&self, idle: Duration) {
        let mut kept = self.kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if kept.watched || kept.files.is_empty() {
            return;
        }
        kept.watched = true;
        let cache = Arc::downgrade(&self.kept);
        tokio::spawn(async move {
            let mut wait = idle;
            loop {
                tokio::time::sleep(wait).await;
                let Some(kept) = cache.upgrade() else { return };
                let mut kept = kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let unused = kept.used_at.map_or(idle, |at| at.elapsed());
                if unused >= idle {
                    *kept = GzipKept::default();
                    return;
                }
                wait = idle - unused;
            }
        });
    }

    #[cfg(test)]
    fn held(&self) -> (usize, usize) {
        let kept = self.kept.lock().unwrap();
        (kept.files.len(), kept.bytes)
    }
}

/// The line this machine's node keeps to the hub that runs it, once the hub
/// started one: read as it is now, never kept as a word that could go stale.
#[derive(Default)]
pub struct LocalLink(std::sync::OnceLock<(crate::outbox::Outbox, pill_proto::NodeId)>);

impl LocalLink {
    /// The hub started `node`, whose line is kept in `outbox`.
    pub(crate) fn follow(&self, outbox: crate::outbox::Outbox, node: pill_proto::NodeId) {
        let _ = self.0.set((outbox, node));
    }

    /// Whether the node the hub started is connected now; `false` with none.
    pub fn connected(&self) -> bool {
        self.0.get().is_some_and(|(outbox, node)| outbox.connected(node))
    }
}

impl std::fmt::Debug for LocalLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalLink").field("connected", &self.connected()).finish()
    }
}

/// What `/healthz` says of this machine's node: whether it runs under the
/// hub now, and whether it is connected to it (never when it does not run).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LocalNodeNow {
    runs: bool,
    connected: bool,
}

/// Which hub this is: what `/pill.json` and every welcome say of it
/// (public keys alone), and what `/healthz` reads of it now (whether its
/// node runs, whether its runner moves), never a secret.
#[derive(Clone, Debug, Default)]
pub struct HubIds {
    /// The `hpk_` key a direct pairing link names, and every welcome says.
    pub hub_key: Option<String>,
    /// The hub's Ed25519 key at the relay, when it has one: in
    /// `/pill.json` only while `relay_on`.
    pub relay_hub_key: Option<String>,
    /// The owner keeps the relay on now ([`crate::relay::Relay::on_flag`]).
    pub relay_on: Arc<AtomicBool>,
    /// The hub's Ed25519 key, said in every welcome (`hub_e2e_key`) while
    /// the hub takes direct end-to-end streams ([`crate::e2e`]): a screen
    /// pins it over a way it already trusts, and checks it on `/e2e`.
    pub e2e_key: Option<String>,
    /// The hub offers the app's languages
    /// ([`pill_proto::ui_prefs::I18N_CHINESE_FEATURE`]): `/pill.json` says
    /// so, to a screen not paired yet, whose welcome is still to come. Where
    /// it does not, `/pill.json` says nothing of it.
    pub i18n_chinese: bool,
    /// This machine's node runs under the hub now: `/healthz`'s
    /// `local_node`. Set once the hub starts it, cleared first thing when a
    /// demotion stops it and when that node is revoked
    /// (`Places::local_node_on`). Not a key: a word of the hub's state,
    /// read by the desktop app before it offers a page this machine's host
    /// proof (Ruling 44).
    pub local_node: Arc<AtomicBool>,
    /// Whether that node has its line to the hub now: `/healthz`'s
    /// `local_node_connected`.
    pub local_link: Arc<LocalLink>,
    /// Whether the hub's runner still moves: `/healthz`'s `runner`,
    /// `runner_lag_ms` and `runner_rev_lag`, and a stalled one fails it.
    /// None (a front with no runner beside it): `disabled`.
    pub runner_health: Option<Arc<crate::runner::health::RunnerHealth>>,
    /// The hub's gateway, for where its replacement after an update is:
    /// `/healthz`'s `gateway_upgrade`. The default (a hub that keeps no
    /// gateway): `none`.
    pub gateway: crate::gateway::SpokenFor,
    /// What answers `/session/…` ([`crate::device_auth`]), where there is one.
    pub device_auth: Option<Arc<crate::device_auth::DeviceAuth>>,
}

impl HubIds {
    /// What `/healthz` says of the runner now: a word and two numbers.
    pub fn runner(&self) -> crate::runner::health::RunnerPublic {
        self.runner_health.as_ref().map(|health| health.public()).unwrap_or(crate::runner::health::RunnerPublic::DISABLED)
    }

    /// What `/healthz` says of this machine's node now.
    fn local_node_now(&self) -> LocalNodeNow {
        let runs = self.local_node.load(Ordering::Acquire);
        LocalNodeNow { runs, connected: runs && self.local_link.connected() }
    }

    /// `/pill.json`'s body: where the feed is, the keys there are, and
    /// whether the app's languages are offered.
    pub fn pill_json(&self) -> Vec<u8> {
        let mut body = serde_json::json!({ "url": "/" });
        if let Some(key) = &self.hub_key {
            body["hub_key"] = serde_json::Value::from(key.as_str());
        }
        if let Some(key) = self.relay_hub_key.as_ref().filter(|_| self.relay_on.load(Ordering::Relaxed)) {
            body["relay_hub_key"] = serde_json::Value::from(key.as_str());
        }
        if self.i18n_chinese {
            body[pill_proto::ui_prefs::I18N_CHINESE_FEATURE] = serde_json::Value::Bool(true);
        }
        serde_json::to_vec(&body).unwrap_or_else(|_| br#"{"url":"/"}"#.to_vec())
    }
}

/// A request's first line and headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub method: String,
    pub path: String,
    /// The request line's protocol (`HTTP/1.1`, `HTTP/1.0`), as written;
    /// empty when it names none.
    pub version: String,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// Any `Connection` header names `token` among its comma-separated
    /// options, case aside (RFC 9110 §7.6.1).
    pub fn connection_has(&self, token: &str) -> bool {
        self.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("connection")).flat_map(|(_, v)| v.split(',')).any(|option| option.trim().eq_ignore_ascii_case(token))
    }

    /// A WebSocket handshake: the feed's, or a node's.
    pub fn is_upgrade(&self) -> bool {
        self.header("upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
    }
}

/// Reads a request head from bytes, once they hold all of it.
pub fn parse_head(bytes: &[u8]) -> Option<Head> {
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n")?;
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_owned();
    let path = first.next()?.to_owned();
    let version = first.next().unwrap_or_default().to_owned();
    let headers = lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned())).collect();
    Some(Head { method, path, version, headers })
}

/// Looks at a new connection's request head without taking it from the
/// stream, so a WebSocket handshake can be handed on untouched. None: it
/// sent no head in time, or one too long.
pub async fn peek_head(stream: &TcpStream) -> Option<Head> {
    let mut buf = vec![0u8; HEAD_MOST];
    let started = tokio::time::Instant::now();
    let mut seen = 0;
    loop {
        let n = tokio::time::timeout(HEAD_WITHIN, stream.peek(&mut buf)).await.ok()?.ok()?;
        if n == 0 {
            return None;
        }
        if let Some(head) = parse_head(&buf[..n]) {
            return Some(head);
        }
        if n >= HEAD_MOST || started.elapsed() > HEAD_WITHIN {
            return None;
        }
        // Nothing new yet: wait a moment before looking again.
        if n == seen {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        seen = n;
    }
}

/// Reads the head off the stream (it was only peeked at).
pub async fn take_head<S: AsyncRead + Unpin>(stream: &mut S) -> Option<Head> {
    let mut buf = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    while buf.len() < HEAD_MOST {
        if stream.read(&mut byte).await.ok()? == 0 {
            return None;
        }
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            return parse_head(&buf);
        }
    }
    None
}

/// Reads a head off a buffered stream: up to and through its blank line,
/// and not a byte past it, so a body that follows stays for whoever reads
/// it. None: the stream ended first, or the head is too long or not one.
async fn read_head<R: AsyncBufRead + Unpin>(stream: &mut R) -> Option<Head> {
    let mut buf = Vec::with_capacity(1024);
    loop {
        let chunk = stream.fill_buf().await.ok()?;
        if chunk.is_empty() {
            return None;
        }
        // The end may straddle what was read before and this chunk.
        let from = buf.len().saturating_sub(3);
        let before = buf.len();
        let take = chunk.len().min(HEAD_MOST - before);
        buf.extend_from_slice(&chunk[..take]);
        if let Some(at) = buf[from..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = from + at + 4;
            stream.consume(end - before);
            buf.truncate(end);
            return parse_head(&buf);
        }
        stream.consume(take);
        if buf.len() >= HEAD_MOST {
            return None;
        }
    }
}

/// The next request's head on a connection: the first within
/// [`HEAD_WITHIN`]; a later one's first byte within [`KEEP_ALIVE_IDLE`],
/// then all of it within [`HEAD_WITHIN`] (a head sent a byte at a time
/// never holds the connection). None: the peer closed it, sat idle, or
/// sent no head in time.
async fn next_head<R: AsyncBufRead + Unpin>(stream: &mut R, first: bool) -> Option<Head> {
    if !first {
        let ready = tokio::time::timeout(KEEP_ALIVE_IDLE, stream.fill_buf()).await.ok()?.ok()?;
        if ready.is_empty() {
            return None;
        }
    }
    tokio::time::timeout(HEAD_WITHIN, read_head(stream)).await.ok()?
}

/// Whether the connection stays open for another request after this one's
/// answer (`served`: the requests read on it, this one counted). Only
/// where nothing of the request could be left unread: a request with a
/// body (any `transfer-encoding`, a `content-length` other than 0), a
/// method other than `GET`, `HEAD` and `OPTIONS`, a file's stream or upload
/// ([`crate::file_stream`]), or a WebSocket handshake closes it, so bytes
/// after a head are never read as a request of their own. HTTP/1.1 keeps
/// it open unless the request says `close`; an older one only when it says
/// `keep-alive`. The [`KEEP_ALIVE_MAX`]th closes it.
fn wants_keep_alive(head: &Head, served: usize) -> bool {
    if served >= KEEP_ALIVE_MAX || head.connection_has("close") {
        return false;
    }
    if !head.version.eq_ignore_ascii_case("HTTP/1.1") && !head.connection_has("keep-alive") {
        return false;
    }
    let has_body = head.headers.iter().any(|(n, v)| n.eq_ignore_ascii_case("transfer-encoding") || (n.eq_ignore_ascii_case("content-length") && v.trim() != "0"));
    if has_body || !matches!(head.method.as_str(), "GET" | "HEAD" | "OPTIONS") || head.is_upgrade() {
        return false;
    }
    let path = head.path.split('?').next().unwrap_or("/");
    !(path.starts_with(crate::file_stream::PATH_PREFIX) || path.starts_with(crate::file_stream::UPLOAD_PREFIX))
}

/// Closes a connection after its last answer: FIN on the hub's side, then
/// what the peer still sends read and dropped until it closes too (for
/// [`LINGER`] at most), so unread bytes never make the kernel reset the
/// connection while the answer's end is still on its way.
async fn graceful_close<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S) {
    let _ = stream.shutdown().await;
    let mut sink = [0u8; 4096];
    let _ = tokio::time::timeout(LINGER, async {
        loop {
            match stream.read(&mut sink).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    })
    .await;
}

/// The reason phrase said beside `status`.
fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        426 => "Upgrade Required",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "",
    }
}

/// One answer, and the connection closed after it.
pub async fn respond<S: AsyncWrite + Unpin>(stream: &mut S, status: u16, kind: &str, extra: &[(&str, &str)], body: &[u8], head_only: bool) {
    let _ = write_response(stream, status, kind, extra, body, head_only, false).await;
    let _ = stream.shutdown().await;
}

/// One answer written and flushed, saying whether the connection stays open
/// after it (`keep_alive`); it is closed, if at all, by the caller.
async fn write_response<S: AsyncWrite + Unpin>(stream: &mut S, status: u16, kind: &str, extra: &[(&str, &str)], body: &[u8], head_only: bool, keep_alive: bool) -> std::io::Result<()> {
    stream.write_all(head_of(status, kind, extra, body.len() as u64, keep_alive).as_bytes()).await?;
    if !head_only {
        stream.write_all(body).await?;
    }
    stream.flush().await
}

/// An answer's head, saying `len` bytes of body follow.
fn head_of(status: u16, kind: &str, extra: &[(&str, &str)], len: u64, keep_alive: bool) -> String {
    let reason = reason(status);
    // A 204 has no content, so says no type or length of it (RFC 9110
    // §8.6). Never shown inside another site's frame: a page of the hub's
    // could otherwise be laid under one and clicked through. Its own frames
    // are allowed (`'self'` / `SAMEORIGIN`, not `'none'` / `DENY`): the app
    // opens PDFs in a same-origin `blob:` <iframe> (Review.tsx, Files.tsx),
    // and under CSP Level 3 a `blob:` document inherits this page's
    // `frame-ancestors`. WebKit (Safari, the Safari web app, iOS, Tauri's
    // WKWebView) enforces that, so `'none'` left every PDF blank there. An
    // answer that says a policy of its own (the app's pages, [`APP_CSP`])
    // says that one alone, which keeps `frame-ancestors 'self'`.
    let content = if status == 204 { String::new() } else { format!("content-type: {kind}\r\ncontent-length: {len}\r\n") };
    let own_policy = extra.iter().any(|(name, _)| name.eq_ignore_ascii_case("content-security-policy"));
    // A policy of its own replaces the default one whole, so it must keep
    // the clickjacking guard itself.
    guards_framing(extra);
    let policy = if own_policy { "" } else { "content-security-policy: frame-ancestors 'self'\r\n" };
    // An answer naming an `upgrade` (the 426 of a handshake on a kept-open
    // connection) lists it in `connection` too (RFC 9110 §7.8).
    let upgrade = extra.iter().any(|(name, _)| name.eq_ignore_ascii_case("upgrade"));
    let connection = match (keep_alive, upgrade) {
        (true, _) => format!("connection: keep-alive\r\nkeep-alive: {KEEP_ALIVE_SAID}\r\n"),
        (false, true) => "connection: upgrade, close\r\n".to_owned(),
        (false, false) => "connection: close\r\n".to_owned(),
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\n{content}{connection}x-content-type-options: nosniff\r\nx-frame-options: SAMEORIGIN\r\n{policy}"
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    head
}

/// The content type of a file of the app.
pub fn kind_of(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        // The licence texts the build ships (`/licenses/OFL-*.txt`): read in
        // the browser, never saved as unknown bytes (`nosniff` is on).
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "wasm" => "application/wasm",
        "glb" => "model/gltf-binary",
        _ => "application/octet-stream",
    }
}

/// The app's file for a path: `index.html` for a route (no extension),
/// None for a path that leaves the folder or a file that is not there.
pub fn app_file(root: &Path, path: &str) -> Option<PathBuf> {
    resolve_app_file(root, path).map(|resolved| resolved.file)
}

/// An app file a path names, as [`app_file`] finds it.
struct AppFile {
    /// Its real path, inside the app's folder.
    file: PathBuf,
    /// One of Vite's content-hashed files: it is under the folder's own
    /// `assets/` once the path is decoded and resolved (so `//assets/…` and
    /// `/%61ssets/…` are, and `/assets/foo`, which falls back to
    /// `index.html`, is not).
    hashed: bool,
    /// One of the app's pages with a policy of its own (the sandbox host
    /// page, [`SANDBOX_FRAME`], and its twin, [`SANDBOX_DRAW`]; a sign-in's
    /// return, [`OAUTH_BOUNCE`]), decided as `hashed` is: from where the file
    /// is on disk.
    own_policy: Option<&'static str>,
    /// It is [`SANDBOX_DRAW`], which has a process of its own.
    isolated: bool,
}

/// [`app_file`], saying too whether the file is a hashed asset: decided
/// from where it is on disk, never from the path as asked.
fn resolve_app_file(root: &Path, path: &str) -> Option<AppFile> {
    let path = path.split(['?', '#']).next().unwrap_or("/");
    let decoded = percent_decode(path)?;
    if decoded.split('/').any(|part| part == ".." || part.starts_with('.') && !part.is_empty() && part != ".well-known") || decoded.contains('\\') || decoded.contains('\0') {
        return None;
    }
    let relative = decoded.trim_start_matches('/');
    let bounce = is_oauth_bounce_path(path);
    // A sign-in's return written some other way: never the app's own page,
    // which would keep the one-time code in its address.
    if !bounce && is_oauth_return_path(path) {
        return None;
    }
    let candidate = if bounce { root.join(OAUTH_BOUNCE.join("/")) } else { root.join(relative) };
    // An app built without that page has none: never its own in its place.
    let is_route = !bounce && (relative.is_empty() || Path::new(relative).extension().is_none());
    let fallback = is_route && !candidate.is_file();
    let file = if fallback { root.join("index.html") } else { candidate };
    // Symlinks out of the folder are not followed out of it.
    let real = file.canonicalize().ok()?;
    let base = root.canonicalize().ok()?;
    if !(real.starts_with(&base) && real.is_file()) {
        return None;
    }
    let inside = real.strip_prefix(&base).ok();
    let hashed = !fallback && inside.and_then(|inside| inside.components().next()).is_some_and(|first| first.as_os_str() == "assets");
    let is = |page: [&str; 2]| !fallback && inside.is_some_and(|inside| inside.components().map(|c| c.as_os_str()).eq(page.iter().map(std::ffi::OsStr::new)));
    let isolated = is(SANDBOX_DRAW);
    let own_policy = if isolated || is(SANDBOX_FRAME) {
        Some(SANDBOX_FRAME_CSP)
    } else if is(OAUTH_BOUNCE) {
        Some(OAUTH_BOUNCE_CSP)
    } else {
        None
    };
    Some(AppFile { file: real, hashed, own_policy, isolated })
}

/// Whether a path names the page a sign-in's browser comes back to, at
/// either of its addresses ([`OAUTH_BOUNCE`]), however it is written
/// (`//oauth/callback`, `/%6fauth/callback`).
fn is_oauth_bounce_path(path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or("/");
    percent_decode(path).is_some_and(|decoded| {
        let relative = decoded.trim_start_matches('/');
        relative == crate::remote_mcp_oauth::BOUNCE_CALLBACK_PATH.trim_start_matches('/') || relative == OAUTH_BOUNCE.join("/")
    })
}

/// Whether a path is one a sign-in comes back to, the hub's own
/// ([`crate::remote_mcp_oauth::CALLBACK_PATH`]) included, however it is
/// written: as [`is_oauth_bounce_path`] reads it, and with slashes to spare
/// anywhere (`/oauth/callback/`) or its ASCII letters in any case
/// (`/OAuth/callback`). Says only which 404 it gets: a flow takes its return
/// at the exact path alone.
fn is_oauth_return_path(path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or("/");
    percent_decode(path).is_some_and(|decoded| {
        let parts = || decoded.split('/').filter(|part| !part.is_empty());
        let is = |known: &str| {
            let mut known = known.split('/').filter(|part| !part.is_empty());
            parts().all(|part| known.next().is_some_and(|known| part.eq_ignore_ascii_case(known))) && known.next().is_none()
        };
        is(crate::remote_mcp_oauth::CALLBACK_PATH) || is(crate::remote_mcp_oauth::BOUNCE_CALLBACK_PATH) || is(&OAUTH_BOUNCE.join("/"))
    })
}

/// The 404 for a `path` with no file of the app's behind it: `why`, in plain
/// text. Where a sign-in comes back it is the page that says the sign-in
/// failed: a browser titles an answer that has no title by its address, the
/// one-time code in it, and that page takes it off.
async fn no_app_file<S: AsyncWrite + Unpin>(stream: &mut S, path: &str, why: &[u8], head_only: bool, keep_alive: bool) -> std::io::Result<()> {
    if !is_oauth_return_path(path) {
        return write_response(stream, 404, "text/plain", &[], why, head_only, keep_alive).await;
    }
    use pill_proto::oauth_page::{Returned, SCRUB_URL_SCRIPT};
    let page = Returned::Failed.page(Some(SCRUB_URL_SCRIPT));
    write_response(stream, 404, "text/html; charset=utf-8", &crate::remote_mcp_oauth::callback_headers_for(404), page.as_bytes(), head_only, keep_alive).await
}

/// A path or query's `%XX` escapes decoded; none when one is not written
/// right or the result is not UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// What the clients' address answers over plain HTTP.
pub struct Front {
    pub app: Option<PathBuf>,
    pub version: String,
    /// The releases the hub holds and the channel the workspace follows,
    /// for `/whats-new.json`; none, and it answers the app's own feed of
    /// `stable`.
    pub fleet: Option<std::sync::Arc<crate::fleet::Fleet>>,
    /// Which hub this is, for `/pill.json`.
    pub ids: HubIds,
    /// The tickets `/files/stream/<ticket>` reads a file with
    /// ([`crate::file_stream`]); none, and every one is not found.
    pub streams: Option<Arc<crate::file_stream::FileStream>>,
    /// The hashed `/assets/` gzipped once, kept for the next screen.
    pub gzipped: GzipCache,
    /// The hosted MCP servers' sign-ins waiting for the browser's return
    /// at [`crate::remote_mcp_oauth::CALLBACK_PATH`]; none, and every
    /// return is refused.
    pub remote_mcp_oauth: Option<Arc<crate::remote_mcp_oauth::RemoteMcpOauthRegistry>>,
}

impl Front {
    /// Answers the plain requests on a connection to the clients' address,
    /// one after another while it is kept open (HTTP/1.1 keep-alive),
    /// from the peer the connection came from. `knock` is its place among
    /// those not known, and how long it may keep it ([`crate::knocks`]): one
    /// that shows a file's ticket is let in, and is not cut from then on.
    pub async fn serve(&self, mut stream: TcpStream, knock: Option<(crate::knocks::Place, crate::knocks::Turn)>) {
        // A file's bytes go in the clear to the tailnet alone, so a peer with
        // an address of its is one only where it came in over it.
        let local = stream.local_addr().ok().map(|addr| addr.ip());
        let peer = stream.peer_addr().ok().and_then(|addr| crate::file_stream::peer_taken_on(addr.ip(), local));
        match knock {
            Some((place, mut turn)) => tokio::select! {
                () = turn.is_over() => {}
                () = self.answer_from(&mut stream, peer, Some(place)) => {}
            },
            None => self.answer_from(&mut stream, peer, None).await,
        }
    }

    /// Answers the request on `stream` as from this machine.
    #[cfg(test)]
    async fn answer<S: AsyncRead + AsyncWrite + Unpin>(&self, stream: &mut S) {
        self.answer_from(stream, Some(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)), None).await
    }

    /// Answers the requests on `stream` from `peer` (none: not known):
    /// [`Front::serve`]'s, on any stream. HTTP/1.1's persistent connection:
    /// one request after another while [`wants_keep_alive`] says so, each
    /// answer whole before the next head is read; the last answer says
    /// `connection: close` and the connection is closed gracefully
    /// ([`graceful_close`]). A connection idle [`KEEP_ALIVE_IDLE`], or
    /// closed by the peer, ends without a word. A stop of the hub ends it
    /// with its task. `place` is let go of at the first request that shows a
    /// file's ticket.
    async fn answer_from<S: AsyncRead + AsyncWrite + Unpin>(&self, stream: &mut S, peer: Option<std::net::IpAddr>, mut place: Option<crate::knocks::Place>) {
        // Buffered, so a head is not read a byte at a time; whatever of a
        // body was read with it stays in the buffer for the file stream.
        let mut stream = BufReader::new(stream);
        let mut served = 0;
        loop {
            let Some(head) = next_head(&mut stream, served == 0).await else { return };
            served += 1;
            // A WebSocket handshake goes to the feed by a connection's first
            // request alone; on one kept open for plain requests, refused.
            if served > 1 && head.is_upgrade() {
                let _ = write_response(&mut stream, 426, "text/plain", &[("upgrade", "websocket")], b"", false, false).await;
                return graceful_close(&mut stream).await;
            }
            // A member's app, by the ticket it was given: its download, or the
            // file it sends, is never cut to make room.
            if place.is_some() && self.streams.as_ref().is_some_and(|streams| streams.knows(&head, peer)) && !place.take().is_none_or(crate::knocks::Place::let_in) {
                return;
            }
            let keep_alive = wants_keep_alive(&head, served);
            let written = self.answer_one(&head, peer, &mut stream, keep_alive).await;
            if !keep_alive {
                return graceful_close(&mut stream).await;
            }
            if written.is_err() {
                return;
            }
        }
    }

    /// Answers one request, its head read off `stream` already, saying
    /// whether the connection stays open after it (`keep_alive`). Err: the
    /// answer could not be written whole.
    async fn answer_one<S: AsyncRead + AsyncWrite + Unpin>(&self, head: &Head, peer: Option<std::net::IpAddr>, stream: &mut S, keep_alive: bool) -> std::io::Result<()> {
        let head_only = head.method == "HEAD";
        let path = head.path.split('?').next().unwrap_or("/");
        // A file's bytes, by a ticket the member's app was given: its own
        // methods, CORS and ranges ([`crate::file_stream`]).
        if path.starts_with(crate::file_stream::PATH_PREFIX) {
            match &self.streams {
                Some(streams) => streams.serve(head, peer, stream).await,
                None => crate::file_stream::not_found(stream, false, head_only).await,
            }
            return Ok(());
        }
        // A whole file sent up, by an upload ticket ([`crate::file_stream`]).
        if path.starts_with(crate::file_stream::UPLOAD_PREFIX) {
            match &self.streams {
                Some(streams) => streams.serve_upload(head, peer, stream).await,
                None => crate::file_stream::not_found(stream, false, false).await,
            }
            return Ok(());
        }
        // A browser's session: only this hub's own page is answered, and
        // nothing here says another origin may read it.
        if path.starts_with(crate::device_auth::PATH_PREFIX) {
            if let Some(auth) = &self.ids.device_auth {
                if let Some(answer) = auth.answer(head).await {
                    let mut headers = vec![("cache-control", "no-store"), ("referrer-policy", "no-referrer")];
                    if let Some(cookie) = &answer.cookie {
                        headers.push(("set-cookie", cookie.as_str()));
                    }
                    return write_response(stream, answer.status, "application/json", &headers, answer.body.to_string().as_bytes(), head_only, keep_alive).await;
                }
            }
        }
        // A screen's VNC is a WebSocket ([`crate::screen_vnc`]): asked as a
        // plain request, never the app's own page; and told to nobody it is
        // not carried to in the clear, as a file's stream is.
        if crate::screen_vnc::is_path(path) {
            if !peer.is_some_and(crate::file_stream::allowed_peer) {
                crate::file_stream::not_found(stream, false, head_only).await;
                return Ok(());
            }
            return write_response(stream, 426, "text/plain", &[("upgrade", "websocket"), ("cache-control", "no-store")], b"", head_only, keep_alive).await;
        }
        let public = PUBLIC_JSON.contains(&path);
        // A browser's preflight before it reads `/pill.json` (or
        // `/healthz`, `/whats-new.json`) from another origin. A plain `fetch` sends
        // none; one with a header of its own would, and any header is
        // allowed.
        if head.method == "OPTIONS" && public {
            let allowed = [ANY_ORIGIN, ("access-control-allow-methods", "GET, HEAD"), ("access-control-allow-headers", "*"), ("access-control-max-age", "600"), ("allow", "GET, HEAD, OPTIONS")];
            return write_response(stream, 204, "text/plain", &allowed, b"", true, keep_alive).await;
        }
        if head.method != "GET" && !head_only {
            let allow = if public { "GET, HEAD, OPTIONS" } else { "GET, HEAD" };
            return write_response(stream, 405, "text/plain", &[("allow", allow)], b"", head_only, keep_alive).await;
        }
        match path {
            // A hosted MCP server's sign-in coming back: its return put
            // beside its flow, once, and nothing more. The code is traded by
            // the owner's own command (`integration.remote_mcp_oauth_poll`),
            // never on a GET (`crate::remote_mcp_oauth`).
            crate::remote_mcp_oauth::CALLBACK_PATH => {
                if head_only {
                    return write_response(stream, 200, "text/html; charset=utf-8", &crate::remote_mcp_oauth::callback_headers(), b"", true, keep_alive).await;
                }
                let (status, body) = crate::remote_mcp_oauth::callback_answer(self.remote_mcp_oauth.as_deref(), &head.path);
                write_response(stream, status, "text/html; charset=utf-8", &crate::remote_mcp_oauth::callback_headers_for(status), body.as_bytes(), false, keep_alive).await
            }
            "/healthz" => {
                let app_version = match &self.app {
                    Some(dir) => tokio::fs::read(dir.join(BUILD_STAMP)).await.ok().and_then(|bytes| AppBuild::parse(&bytes).app_version),
                    None => None,
                };
                let (healthy, body) = healthz_body(&crate::phase::status(), &self.version, app_version, self.ids.gateway.upgrade_now(), self.ids.local_node_now(), self.ids.runner());
                let body = body.to_string();
                write_response(stream, if healthy { 200 } else { 503 }, "application/json", &[("cache-control", "no-store"), ANY_ORIGIN], body.as_bytes(), head_only, keep_alive).await
            }
            "/pill.json" => {
                write_response(stream, 200, "application/json", &[("cache-control", "no-store"), ANY_ORIGIN], &self.ids.pill_json(), head_only, keep_alive).await
            }
            "/whats-new.json" => {
                let body = serde_json::to_vec(&self.whats_new().await).unwrap_or_default();
                write_response(stream, 200, "application/json", &[("cache-control", "no-store"), ANY_ORIGIN], &body, head_only, keep_alive).await
            }
            _ => {
                let Some(root) = &self.app else {
                    return no_app_file(stream, path, b"This hub serves no app (PILL_HUB_APP)", head_only, keep_alive).await;
                };
                let Some(AppFile { file, hashed, own_policy, isolated }) = resolve_app_file(root, path) else {
                    return no_app_file(stream, path, b"", head_only, keep_alive).await;
                };
                let kind = kind_of(&file);
                let referrer = ("referrer-policy", "no-referrer");
                let mut headers = if hashed { vec![("cache-control", ASSET_CACHE), referrer] } else { vec![PAGE_CACHE[0], PAGE_CACHE[1], referrer] };
                if kind.starts_with("text/html") {
                    headers.push(("content-security-policy", own_policy.unwrap_or(APP_CSP)));
                    if own_policy.is_some() {
                        headers.push(SANDBOX_FRAME_CONNECTIONS);
                    }
                    if isolated {
                        headers.push(SANDBOX_DRAW_ISOLATION);
                    }
                }
                if !gzips(kind) {
                    let Ok(body) = tokio::fs::read(&file).await else {
                        return no_app_file(stream, path, b"", head_only, keep_alive).await;
                    };
                    return write_response(stream, 200, kind, &headers, &body, head_only, keep_alive).await;
                }
                headers.push(VARY_ENCODING);
                // A hashed asset the build brotli'd beside itself, to a
                // browser that asks for brotli by name: a fifth or so smaller
                // than gzip for the app's scripts and styles.
                if hashed && accepts_brotli(head) {
                    if let Some(body) = brotli_beside(&file).await {
                        headers.push(BROTLI);
                        return write_response(stream, 200, kind, &headers, &body, head_only, keep_alive).await;
                    }
                }
                let gzip = accepts_gzip(head);
                // A source map is gzipped when asked for, never kept: one is
                // megabytes, and a devtools session would push the app's own
                // chunks out of the cache.
                let keep = gzip && hashed && file.extension().is_none_or(|ext| ext != "map");
                match self.app_text(&file, gzip, keep).await {
                    None => no_app_file(stream, path, b"", head_only, keep_alive).await,
                    Some(Text::Raw(body)) => write_response(stream, 200, kind, &headers, &body, head_only, keep_alive).await,
                    Some(Text::Gzipped(body)) => {
                        headers.push(GZIPPED);
                        write_response(stream, 200, kind, &headers, &body, head_only, keep_alive).await
                    }
                }
            }
        }
    }

    /// A text file of the app's, gzipped when `gzip` and that makes it
    /// smaller; kept gzipped for the next request when `keep` (a hashed
    /// asset, whose bytes never change under its name). None: not read.
    async fn app_text(&self, file: &Path, gzip: bool, keep: bool) -> Option<Text> {
        if !gzip {
            return tokio::fs::read(file).await.ok().map(|body| Text::Raw(Arc::new(body)));
        }
        let stamp = if keep { tokio::fs::metadata(file).await.ok().as_ref().and_then(Stamp::of) } else { None };
        match stamp.and_then(|stamp| self.gzipped.get(file, stamp)) {
            Some(Some(gzipped)) => return Some(Text::Gzipped(gzipped)),
            Some(None) => return tokio::fs::read(file).await.ok().map(|body| Text::Raw(Arc::new(body))),
            None => {}
        }
        let body = Arc::new(tokio::fs::read(file).await.ok()?);
        if body.len() < GZIP_LEAST {
            return Some(Text::Raw(body));
        }
        // A kept file is gzipped once, so it may take gzip's usual level; one
        // gzipped on every request, a faster one.
        let Ok(gzipped) = gzip_off_thread(body.clone(), if stamp.is_some() { 6 } else { 4 }).await else {
            // The blocking pool did not finish it (the runtime is shutting
            // down): sent as it is, and nothing kept, so it is not taken
            // for a file gzip cannot shrink.
            return Some(Text::Raw(body));
        };
        let gzipped = gzipped.map(Arc::new);
        if let Some(stamp) = stamp {
            self.gzipped.put(file.to_owned(), stamp, gzipped.clone());
            self.gzipped.let_go_idle(GZIP_KEPT_IDLE);
        }
        Some(gzipped.map_or(Text::Raw(body), Text::Gzipped))
    }
}

/// A text file's bytes as sent: as on disk, or gzipped.
enum Text {
    Raw(Arc<Vec<u8>>),
    Gzipped(Arc<Vec<u8>>),
}

impl Front {
    /// `/whats-new.json`'s answer: never an error, a path or a secret; an
    /// empty `releases` while no feed is held.
    async fn whats_new(&self) -> crate::release::WhatsNewResponse {
        match &self.fleet {
            Some(fleet) => fleet.whats_new(self.app.as_deref()).await,
            None => {
                let channel = pill_proto::fleet::DEFAULT_CHANNEL;
                let running = crate::release::release_version(&self.version);
                crate::release::merge_whats_new(channel, &running, crate::release::bundled_whats_new(channel, self.app.as_deref()), None)
            }
        }
    }
}

/// The folder of the app's files the hub serves: `PILL_HUB_APP`, else
/// the first near the hub's program that holds an `index.html`
/// ([`app_near`]).
pub fn app_dir() -> Option<PathBuf> {
    if let Some(given) = std::env::var("PILL_HUB_APP").ok().filter(|v| !v.trim().is_empty()) {
        // Read as pill-watchdog reads it: whitespace around it dropped, and
        // a value that is not UTF-8 is none.
        return Some(PathBuf::from(given.trim())).filter(|dir| dir.join("index.html").is_file());
    }
    app_near(std::env::current_exe().ok()?.parent()?)
}

/// The file among the app's files that says what it was built as and from.
pub const BUILD_STAMP: &str = "pill-build.json";

/// What an app's `pill-build.json` says (`pill/client/app/vite.config.ts`
/// writes it): the version it was built as (empty there when none was
/// named, read as `None`) and the commit it was built from.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct AppBuild {
    #[serde(default)]
    pub app_version: Option<String>,
    #[serde(default)]
    pub commit: Option<String>,
}

impl AppBuild {
    /// A stamp's bytes; one that is not read says nothing.
    pub fn parse(bytes: &[u8]) -> AppBuild {
        AppBuild::read(bytes).unwrap_or_default()
    }

    /// A stamp's bytes, or why they are not one. An empty value is none.
    pub fn read(bytes: &[u8]) -> Result<AppBuild, String> {
        let read: AppBuild = serde_json::from_slice(bytes).map_err(|err| err.to_string())?;
        let said = |v: Option<String>| v.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        Ok(AppBuild { app_version: said(read.app_version), commit: said(read.commit) })
    }

    /// The stamp in `app`: `None` when it has none, an error when it has
    /// one that is not read.
    pub fn of(app: &Path) -> Option<Result<AppBuild, String>> {
        std::fs::read(app.join(BUILD_STAMP)).ok().map(|bytes| AppBuild::read(&bytes))
    }
}

/// Whether an app built as `app` is the one a hub of `hub` serves: the
/// same version, or the same release where one names no commit (a release
/// built from `--dist` may stamp `<ver>` alone). An unstamped build's
/// `<ver>-<sha12>` reads as `<ver>+<sha12>`.
pub fn same_release(app: &str, hub: &str) -> bool {
    let (app, hub) = (crate::release::release_version(app), crate::release::release_version(hub));
    if app == hub {
        return true;
    }
    match (app.split_once('+'), hub.split_once('+')) {
        (Some(_), Some(_)) => false,
        (Some((core, _)), None) => core == hub,
        (None, Some((core, _))) => core == app,
        (None, None) => false,
    }
}

/// What to warn of when the app in `app` (its stamp `stamp`, as
/// [`AppBuild::of`] reads it) is not the one a hub of version `hub` should
/// serve: one built as another version; a stamp that names none while the
/// hub is a release (an unstamped `<ver>-<sha12>` build of the hub is not),
/// with the commit it names, if any; or a stamp that is not read at all.
/// `None` when they agree, or there is no app or no stamp.
pub fn app_mismatch(app: &Path, stamp: Option<&Result<AppBuild, String>>, hub: &str) -> Option<String> {
    let hub = hub.trim();
    let build = match stamp? {
        Ok(build) => build,
        Err(err) => {
            return Some(format!(
                "the web app in {} has a {BUILD_STAMP} that is not read ({err}), and this hub is {hub}: which release the app is cannot be told",
                app.display()
            ))
        }
    };
    match build.app_version.as_deref() {
        Some(said) if same_release(said, hub) => None,
        Some(said) => Some(format!(
            "the web app in {} is built as {said}, but this hub is {hub}: screens are served another release's app (did an update put the new app somewhere else? PILL_HUB_APP names the folder served)",
            app.display()
        )),
        None if hub.is_empty() || crate::release::release_version(hub) != hub.trim_start_matches('v') => None,
        None => Some(format!(
            "the web app in {} does not say the version it was built as ({BUILD_STAMP} has no app_version{}), but this hub is {hub}: it may be another release's app",
            app.display(),
            build.commit.as_deref().map(|commit| format!("; it was built from commit {commit}")).unwrap_or_default()
        )),
    }
}

/// Says on stderr, when the hub starts, an app it serves that is not its
/// own release's ([`app_mismatch`]).
pub fn warn_app_mismatch(app: Option<&Path>, hub: &str) {
    let Some(app) = app else { return };
    if let Some(warning) = app_mismatch(app, AppBuild::of(app).as_ref(), hub) {
        eprintln!("pill-hub: warning: {warning}");
    }
}

/// The app's files near a program's folder `bin`: `app/` beside it (a
/// release's folder), `../share/pill/app` (where `install.sh` puts it), or
/// `../Resources/app` (a macOS app bundle, the program in
/// `Contents/MacOS`), the first that holds an `index.html`.
/// Pinned by `pill-watchdog`'s `SEARCH` (test `the_search_order_is_the_hubs`): change both.
pub(crate) fn app_near(bin: &std::path::Path) -> Option<PathBuf> {
    [bin.join("app"), bin.join("../share/pill/app"), bin.join("../Resources/app")].into_iter().find(|dir| dir.join("index.html").is_file())
}

/// Whether a content-security-policy says `frame-ancestors` as one of
/// its directives: its name first in one, in any case (directive names
/// are), never only a word inside another's sources.
fn says_frame_ancestors(policy: &str) -> bool {
    policy.split(';').any(|directive| directive.split_whitespace().next().is_some_and(|name| name.eq_ignore_ascii_case("frame-ancestors")))
}

/// In a debug build, stops on a caller's content-security-policy that
/// would drop the default `frame-ancestors 'self'` ([`respond`]).
fn guards_framing(extra: &[(&str, &str)]) {
    debug_assert!(
        extra.iter().filter(|(name, _)| name.eq_ignore_ascii_case("content-security-policy")).all(|(_, value)| says_frame_ancestors(value)),
        "a caller's content-security-policy replaces the default `frame-ancestors 'self'`: it must say `frame-ancestors` itself"
    );
}

/// What `/healthz` answers in `status`: whether the hub serves, and the
/// body. The part of the start the hub is in, while it has one, and how
/// long it has been in its phase and part, beside the phase: a start
/// held in one part shows which, and for how long. Never the last tick's
/// detail, which is the watchdog's to say. `gateway` is where the
/// gateway's replacement after an update is, as a word alone;
/// `local_node`, whether this machine's node runs under the hub now, and
/// `local_node_connected` whether it is connected: said, never failed on.
/// `runner`, whether its runner still moves, in a word and two numbers
/// alone (never its stage, a thread, a node or an error): a healthy hub
/// whose runner is stalled fails, so whatever supervises it sees the stall.
fn healthz_body(status: &crate::phase::Status, version: &str, app_version: Option<String>, gateway: crate::gateway::Upgrade, local_node: LocalNodeNow, runner: crate::runner::health::RunnerPublic) -> (bool, serde_json::Value) {
    let runner_ok = runner.state != crate::runner::health::RunnerState::Stalled;
    let healthy = status.phase == crate::phase::Phase::Healthy && runner_ok;
    let mut body = serde_json::json!({
        "ok": healthy,
        "phase": status.phase.name(),
        "version": version,
        "app_version": app_version,
        "phase_elapsed_ms": u64::try_from(status.elapsed.as_millis()).unwrap_or(u64::MAX),
        "gateway_upgrade": gateway.name(),
        "local_node": local_node.runs,
        "local_node_connected": local_node.connected,
        "runner": runner.state.name(),
        "runner_lag_ms": runner.lag_ms,
        "runner_rev_lag": runner.rev_lag,
    });
    if let Some(part) = status.phase.part() {
        body["part"] = serde_json::json!(part);
    }
    (healthy, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_NODE: LocalNodeNow = LocalNodeNow { runs: false, connected: false };
    const LINKED: LocalNodeNow = LocalNodeNow { runs: true, connected: true };

    #[test]
    fn a_policy_says_frame_ancestors_only_as_a_directive_of_its_own_in_any_case() {
        assert!(says_frame_ancestors(APP_CSP));
        assert!(says_frame_ancestors("Frame-Ancestors 'self'"));
        assert!(says_frame_ancestors("default-src 'self';  FRAME-ANCESTORS 'none' "));
        assert!(!says_frame_ancestors("default-src 'self' https://frame-ancestors.example"));
        assert!(!says_frame_ancestors("default-src 'self'; frame-ancestorsx 'self'"));
        assert!(!says_frame_ancestors(""));
        guards_framing(&[("Content-Security-Policy", "frame-ancestors 'self'"), ("cache-control", "no-store")]);
        guards_framing(&[]);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "it must say `frame-ancestors` itself")]
    fn a_callers_policy_without_frame_ancestors_stops_a_debug_build() {
        guards_framing(&[("Content-Security-Policy", "default-src 'self' https://frame-ancestors.example")]);
    }

    #[test]
    fn a_head_is_read_and_an_upgrade_known() {
        let head = parse_head(b"GET /x?y HTTP/1.1\r\nHost: a\r\nUpgrade: WebSocket\r\nConnection: Upgrade\r\n\r\n").unwrap();
        assert_eq!((head.method.as_str(), head.path.as_str()), ("GET", "/x?y"));
        assert!(head.is_upgrade());
        assert!(parse_head(b"GET / HTTP/1.1\r\nHost: a\r\n").is_none(), "not all of it yet");
        assert!(!parse_head(b"GET / HTTP/1.1\r\n\r\n").unwrap().is_upgrade());
    }

    #[test]
    fn the_app_is_found_beside_the_program_in_share_or_in_a_mac_bundles_resources() {
        let root = std::env::temp_dir().join(format!("pill-app-near-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("Contents/MacOS");
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(app_near(&bin), None, "no app anywhere");
        std::fs::create_dir_all(root.join("Contents/Resources/app")).unwrap();
        assert_eq!(app_near(&bin), None, "a folder with no index.html is no app");
        std::fs::write(root.join("Contents/Resources/app/index.html"), "<html>").unwrap();
        assert_eq!(app_near(&bin), Some(bin.join("../Resources/app")), "a macOS bundle's Contents/Resources/app");
        std::fs::create_dir_all(root.join("Contents/share/pill/app")).unwrap();
        std::fs::write(root.join("Contents/share/pill/app/index.html"), "<html>").unwrap();
        assert_eq!(app_near(&bin), Some(bin.join("../share/pill/app")), "share/ wins over Resources/");
        std::fs::create_dir_all(bin.join("app")).unwrap();
        std::fs::write(bin.join("app/index.html"), "<html>").unwrap();
        assert_eq!(app_near(&bin), Some(bin.join("app")), "beside the program wins");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_app_serves_its_files_and_index_for_routes_and_nothing_outside() {
        let dir = std::env::temp_dir().join(format!("pill-front-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("app/assets")).unwrap();
        std::fs::write(dir.join("app/index.html"), "<html>").unwrap();
        std::fs::write(dir.join("app/assets/a.js"), "x").unwrap();
        std::fs::write(dir.join("secret"), "no").unwrap();
        let root = dir.join("app");
        assert!(app_file(&root, "/").unwrap().ends_with("index.html"));
        assert!(app_file(&root, "/projects/p1").unwrap().ends_with("index.html"));
        assert!(app_file(&root, "/assets/a.js").unwrap().ends_with("a.js"));
        assert!(app_file(&root, "/assets/missing.js").is_none());
        assert!(app_file(&root, "/../secret").is_none());
        assert!(app_file(&root, "/%2e%2e/secret").is_none());
        assert!(app_file(&root, "/.env").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn no_page_of_the_hub_is_shown_in_another_sites_frame() {
        let mut out = Vec::new();
        respond(&mut out, 200, "text/html; charset=utf-8", &[], b"<html>", false).await;
        let head = String::from_utf8(out).unwrap().to_ascii_lowercase();
        assert!(head.contains("\r\nx-frame-options: sameorigin\r\n"), "{head}");
        assert!(head.contains("\r\ncontent-security-policy: frame-ancestors 'self'\r\n"), "{head}");
    }

    /// What `front` answers `request`: its head (lower case) and its body.
    async fn asked(front: &Front, request: &str) -> (String, String) {
        let (mut client, mut server) = tokio::io::duplex(64 * 1024);
        client.write_all(request.as_bytes()).await.unwrap();
        // Nothing more is asked: the connection, kept open, ends there.
        let _ = client.shutdown().await;
        front.answer(&mut server).await;
        drop(server);
        let mut all = Vec::new();
        client.read_to_end(&mut all).await.unwrap();
        let text = String::from_utf8(all).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        (head.to_ascii_lowercase(), body.to_owned())
    }

    /// Whether a head holds `line`, whole.
    fn has(head: &str, line: &str) -> bool {
        head.split("\r\n").any(|l| l == line)
    }

    fn get(method: &str, path: &str) -> String {
        format!("{method} {path} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\n\r\n")
    }

    /// SEC-5C: a browser's session, as the front says it. Its cookie is set
    /// for the hub's own page, and no other origin is told it may read any of
    /// it, nor, by a preflight, that it may ask.
    #[tokio::test]
    async fn a_browsers_session_is_the_hubs_own_pages_alone_and_no_other_may_read_it() {
        let w = crate::device_auth::WorldForTests::new("front").await;
        let ids = HubIds { device_auth: Some(w.auth.clone()), ..HubIds::default() };
        let front = Front { app: None, version: "0.0.0".into(), fleet: None, ids, streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let ask = |method: &str, what: &str, origin: &str, more: &str| format!("{method} /session/{what} HTTP/1.1\r\nhost: localhost:7420\r\norigin: {origin}\r\nx-pill-bind: {}\r\n{more}content-length: 0\r\n\r\n", "ab".repeat(32));
        let here = "http://localhost:7420";
        let (head, body) = asked(&front, &ask("POST", "start", here, "x-pill-token: the-browsers-token\r\n")).await;
        assert!(head.starts_with("http/1.1 200 "), "{head}");
        assert!(has(&head, "cache-control: no-store") && has(&head, "referrer-policy: no-referrer"), "{head}");
        assert!(!head.contains("access-control-"), "{head}");
        let cookie = head.lines().find_map(|line| line.strip_prefix("set-cookie: ")).expect("its cookie").to_owned();
        assert!(cookie.ends_with("path=/session; httponly; samesite=strict"), "{cookie}");
        assert!(body.contains("\"token\":\"pat_") && !body.contains(cookie.split(['=', ';']).nth(1).unwrap()), "the cookie is said in no body");

        let cookie = format!("cookie: {}\r\n", cookie.split(';').next().unwrap());
        let (head, _) = asked(&front, &ask("POST", "token", here, &cookie)).await;
        assert!(head.starts_with("http/1.1 200 ") && !head.contains("set-cookie") && !head.contains("access-control-"), "{head}");
        let (head, body) = asked(&front, &ask("POST", "token", here, "")).await;
        assert!(head.starts_with("http/1.1 401 ") && body.contains("\"session\":\"gone\""), "{head} {body}");
        // Another port's page, though the browser sends it the cookie too, and its preflight.
        let there = "http://localhost:3000";
        let (head, _) = asked(&front, &ask("POST", "token", there, &cookie)).await;
        assert!(head.starts_with("http/1.1 403 ") && !head.contains("access-control-") && !head.contains("set-cookie"), "{head}");
        let (head, _) = asked(&front, &ask("OPTIONS", "token", there, "access-control-request-method: POST\r\naccess-control-request-headers: x-pill-bind\r\n")).await;
        assert!(head.starts_with("http/1.1 405 ") && !head.contains("access-control-"), "{head}");
        // A hub that offers none of it.
        let bare = Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let (head, _) = asked(&bare, &ask("POST", "token", here, &cookie)).await;
        assert!(head.starts_with("http/1.1 405 "), "{head}");
    }

    /// Bridge 2: a hosted MCP server's sign-in coming back is put beside its
    /// flow once, with a page that says nothing it was sent and is never
    /// cached nor sent on as a referrer; any other return is a 400 with a
    /// page as silent, and nothing is traded on the GET.
    #[tokio::test]
    async fn a_sign_ins_return_is_kept_once_and_never_said_back() {
        let registry = Arc::new(crate::remote_mcp_oauth::waiting_for_tests("state-front-0123456789"));
        let front = Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: Some(registry.clone()) };
        let back = "/oauth/remote-mcp/callback?code=code-front-987654321&state=state-front-0123456789";
        const SCRUBS: &str = "history.replaceState(null,\"\",location.pathname.replace(/^\\/+/,\"/\"))";
        // As `asked` gives a head: in lower case.
        let policy = |status| format!("content-security-policy: {}", crate::remote_mcp_oauth::callback_csp_for(status)).to_ascii_lowercase();
        // A HEAD takes nothing: the flow still waits for its return.
        let (head, body) = asked(&front, &get("HEAD", back)).await;
        assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-type: text/html; charset=utf-8") && has(&head, &policy(200)) && body.is_empty(), "{head}");
        // Nor does the return at its path written another way.
        for odd in [format!("/{back}"), back.replacen("/oauth", "/%6fauth", 1), back.replacen("/oauth", "/OAuth", 1), back.replacen('?', "/?", 1)] {
            let (head, body) = asked(&front, &get("GET", &odd)).await;
            assert!(head.starts_with("http/1.1 404 ") && has(&head, &policy(404)), "{odd}: {head}");
            assert!(body.contains("<title>Sign-in failed</title>") && body.contains(SCRUBS) && !body.contains("BroadcastChannel") && !body.contains("code-front"), "{odd}: {body}");
        }
        let (head, body) = asked(&front, &get("GET", back)).await;
        assert!(head.starts_with("http/1.1 200 "), "{head}");
        for line in ["cache-control: no-store", "referrer-policy: no-referrer", "x-content-type-options: nosniff"] {
            assert!(has(&head, line), "{line}: {head}");
        }
        assert!(head.contains("content-security-policy: default-src 'none'; script-src 'sha256-") && head.contains("frame-ancestors 'none'") && !head.contains("script-src 'unsafe-inline'"), "{head}");
        assert!(!head.contains("access-control-allow-origin"), "{head}");
        assert!(has(&head, "content-type: text/html; charset=utf-8") && has(&head, &policy(200)), "{head}");
        assert!(body.contains("<title>Sign-in received</title>") && body.contains("pill-remote-mcp-oauth") && body.contains(SCRUBS), "{body}");
        assert!(!body.contains("code-front-987654321") && !body.contains("state-front-0123456789"), "{body}");
        // Refused with a page that has a title of its own (a browser makes one
        // of the address, code and all, where there is none).
        let refused = |head: &str, body: &str| {
            assert!(head.starts_with("http/1.1 400 "), "{head}");
            for line in ["content-type: text/html; charset=utf-8", "cache-control: no-store", "referrer-policy: no-referrer", "x-content-type-options: nosniff", &policy(400)] {
                assert!(has(head, line), "{line}: {head}");
            }
            assert!(body.contains("<title>Sign-in failed</title>") && body.contains(SCRUBS) && !body.contains("BroadcastChannel"), "{body}");
            assert!(!body.contains("code-front") && !body.contains("state-front") && !body.contains("other"), "{body}");
        };
        // Once: the same return again, an unknown state, none, a POST.
        for request in [get("GET", back), get("GET", "/oauth/remote-mcp/callback?code=x&state=other"), get("GET", "/oauth/remote-mcp/callback")] {
            let (head, body) = asked(&front, &request).await;
            refused(&head, &body);
        }
        let (head, _) = asked(&front, &get("POST", back)).await;
        assert!(head.starts_with("http/1.1 405 "), "{head}");
        assert_eq!(registry.len(), 1, "kept for its owner's command to finish");
        // A hub with no sign-ins waiting refuses every return.
        let bare = Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let (head, body) = asked(&bare, &get("GET", back)).await;
        refused(&head, &body);
    }

    #[tokio::test]
    async fn any_origin_may_read_pill_json_and_it_never_allows_credentials() {
        let front = Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        for path in ["/pill.json", "/pill.json?x=1"] {
            let (head, body) = asked(&front, &get("GET", path)).await;
            assert!(head.starts_with("http/1.1 200 "), "{head}");
            assert!(has(&head, "access-control-allow-origin: *"), "{head}");
            assert!(!head.contains("access-control-allow-credentials"), "{head}");
            assert!(!head.contains("set-cookie"), "{head}");
            assert_eq!(body, r#"{"url":"/"}"#, "where the feed is, and never a token");
        }
        let (head, body) = asked(&front, &get("HEAD", "/pill.json")).await;
        assert!(has(&head, "access-control-allow-origin: *") && body.is_empty(), "{head}");
        // A preflight, should a page send one.
        let (head, body) = asked(&front, "OPTIONS /pill.json HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\naccess-control-request-method: GET\r\naccess-control-request-headers: x-probe\r\n\r\n").await;
        assert!(head.starts_with("http/1.1 204 "), "{head}");
        assert!(has(&head, "access-control-allow-origin: *"), "{head}");
        assert!(has(&head, "access-control-allow-methods: get, head"), "{head}");
        assert!(has(&head, "access-control-allow-headers: *"), "{head}");
        assert!(!head.contains("access-control-allow-credentials") && body.is_empty(), "{head}");
        assert!(!head.split("\r\n").any(|l| l.starts_with("content-type:") || l.starts_with("content-length:")), "a 204 says nothing of content: {head}");
        // Any other method on it is refused, saying what it takes.
        let (head, _) = asked(&front, &get("POST", "/pill.json")).await;
        assert!(head.starts_with("http/1.1 405 ") && has(&head, "allow: get, head, options"), "{head}");
        assert!(!head.contains("access-control-"), "{head}");
    }

    #[tokio::test]
    async fn pill_json_says_which_hub_this_is_by_its_public_keys_alone() {
        let ids = HubIds { hub_key: Some("hpk_0123456789abcdef0123".into()), relay_hub_key: Some("A".repeat(43)), relay_on: Arc::new(AtomicBool::new(true)), e2e_key: Some("A".repeat(43)), i18n_chinese: false, local_node: Arc::new(AtomicBool::new(true)), local_link: Arc::default(), runner_health: None, gateway: Default::default(), device_auth: None };
        let relay_on = ids.relay_on.clone();
        let front = Front { app: None, version: "0.0.0".into(), fleet: None, ids, streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let (head, body) = asked(&front, &get("GET", "/pill.json")).await;
        assert!(head.starts_with("http/1.1 200 ") && has(&head, "access-control-allow-origin: *") && has(&head, "cache-control: no-store"), "{head}");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json, serde_json::json!({ "url": "/", "hub_key": "hpk_0123456789abcdef0123", "relay_hub_key": "A".repeat(43) }));
        // The relay turned off: its key is no longer said to any page.
        relay_on.store(false, Ordering::Relaxed);
        let (_, body) = asked(&front, &get("GET", "/pill.json")).await;
        assert_eq!(serde_json::from_str::<serde_json::Value>(&body).unwrap(), serde_json::json!({ "url": "/", "hub_key": "hpk_0123456789abcdef0123" }));
        // No relay key: none said.
        let front = Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds { hub_key: Some("hpk_x".into()), ..HubIds::default() }, streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let (_, body) = asked(&front, &get("GET", "/pill.json")).await;
        assert_eq!(serde_json::from_str::<serde_json::Value>(&body).unwrap(), serde_json::json!({ "url": "/", "hub_key": "hpk_x" }));
    }

    /// A screen not paired yet has no welcome to read the features of: a hub
    /// that offers the app's languages says so here, and one that does not
    /// says what it always did, to the byte.
    #[tokio::test]
    async fn pill_json_says_the_apps_languages_only_where_they_are_offered() {
        let said = |i18n_chinese| async move {
            let ids = HubIds { hub_key: Some("hpk_x".into()), i18n_chinese, ..HubIds::default() };
            let front = Front { app: None, version: "0.0.0".into(), fleet: None, ids, streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
            asked(&front, &get("GET", "/pill.json")).await.1
        };
        let (off, on) = (said(false).await, said(true).await);
        assert!(!off.contains("i18n") && off.len() == r#"{"url":"/","hub_key":"hpk_x"}"#.len(), "{off}");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&off).unwrap(), serde_json::json!({ "url": "/", "hub_key": "hpk_x" }));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&on).unwrap(), serde_json::json!({ "url": "/", "hub_key": "hpk_x", "i18n_chinese": true }));
    }

    /// While the hub starts, `/healthz` says the part it is in and how long
    /// it has been in it; once healthy, `ok` and no part. What it said
    /// before stays as it was.
    #[test]
    fn healthz_says_the_part_of_the_start_and_how_long_it_has_been_in_it() {
        use crate::phase::{Phase, Status};
        use std::time::Duration;
        let status = |phase, ms| Status { phase, elapsed: Duration::from_millis(ms), detail: Some("channels 1/2 started".into()) };
        use crate::runner::health::{RunnerPublic, RunnerState};
        let none = crate::gateway::Upgrade::None;
        let starting = RunnerPublic { state: RunnerState::Starting, lag_ms: 0, rev_lag: 0 };
        let runs = RunnerPublic { state: RunnerState::Healthy, lag_ms: 3, rev_lag: 1 };
        let (ok, body) = healthz_body(&status(Phase::Booting { part: "channels_start" }, 2_345), "0.4.0", None, none, NO_NODE, starting);
        assert!(!ok);
        assert_eq!(body, serde_json::json!({ "ok": false, "phase": "booting", "part": "channels_start", "phase_elapsed_ms": 2_345, "version": "0.4.0", "app_version": null, "gateway_upgrade": "none", "local_node": false, "local_node_connected": false, "runner": "starting", "runner_lag_ms": 0, "runner_rev_lag": 0 }));
        assert_eq!(body.as_object().unwrap().len(), 12, "{body}");
        let (_, body) = healthz_body(&status(Phase::Binding { part: "nodes" }, 7), "0.4.0", None, none, NO_NODE, starting);
        assert_eq!((body["phase"].as_str(), body["part"].as_str(), body["phase_elapsed_ms"].as_u64()), (Some("binding"), Some("nodes"), Some(7)), "{body}");
        let (_, body) = healthz_body(&status(Phase::MigratingSchema { step: 2, total: 5 }, 40), "0.4.0", None, none, NO_NODE, starting);
        assert_eq!((body["phase"].as_str(), body.get("part"), body["phase_elapsed_ms"].as_u64()), (Some("migrating_schema"), None, Some(40)), "{body}");
        let (ok, body) = healthz_body(&status(Phase::Healthy, 9_000), "0.4.0", Some("0.4.0+1a2b".into()), none, LINKED, runs);
        assert!(ok);
        assert_eq!(body, serde_json::json!({ "ok": true, "phase": "healthy", "phase_elapsed_ms": 9_000, "version": "0.4.0", "app_version": "0.4.0+1a2b", "gateway_upgrade": "none", "local_node": true, "local_node_connected": true, "runner": "healthy", "runner_lag_ms": 3, "runner_rev_lag": 1 }));
        assert_eq!(body.as_object().unwrap().len(), 11, "{body}");
        assert!(body.get("detail").is_none(), "the tick's detail is never said here: {body}");
    }

    /// `/healthz` is read from any origin: where the gateway's replacement
    /// is goes in one word for each state, and nothing else of it (no
    /// process, no path, no error) is ever said.
    #[test]
    fn healthz_says_where_the_gateways_replacement_is_in_a_word_and_nothing_more() {
        use crate::gateway::Upgrade;
        use crate::phase::{Phase, Status};
        let healthy = Status { phase: Phase::Healthy, elapsed: std::time::Duration::from_millis(1), detail: None };
        for (state, word) in [
            (Upgrade::None, "none"),
            (Upgrade::Waiting, "waiting"),
            (Upgrade::Draining, "draining"),
            (Upgrade::Starting, "starting"),
            (Upgrade::Ready, "ready"),
            (Upgrade::Degraded, "degraded"),
        ] {
            let (ok, body) = healthz_body(&healthy, "0.4.0", None, state, NO_NODE, crate::runner::health::RunnerPublic::DISABLED);
            assert!(ok, "the hub serves whatever the gateway does: {body}");
            assert_eq!(body["gateway_upgrade"], word, "{body}");
            assert_eq!(serde_json::to_value(state).unwrap(), word, "the view says it as /healthz does");
            let keys: Vec<&str> = body.as_object().unwrap().keys().map(String::as_str).collect();
            assert_eq!(keys.len(), 11, "only ok, phase, version, app_version, phase_elapsed_ms, gateway_upgrade, local_node, local_node_connected, runner, runner_lag_ms and runner_rev_lag: {body}");
            let text = body.to_string();
            for never in ["pid", "process", "/", "error", "recycle", "stale"] {
                assert!(!text.contains(never), "`{never}` in {text}");
            }
        }
    }

    /// A hub that is healthy but whose runner is stalled fails `/healthz`
    /// (503, `ok: false`), saying so in a word and two numbers; every other
    /// state of the runner leaves the phase to decide. Whatever the phase,
    /// the gateway and the runner, nothing but those words and numbers is
    /// said: no process, path, thread, node, stage or error.
    #[test]
    fn healthz_fails_a_healthy_hub_whose_runner_is_stalled_and_says_nothing_more() {
        use crate::gateway::Upgrade;
        use crate::phase::{Phase, Status};
        use crate::runner::health::{RunnerPublic, RunnerState};
        let status = |phase| Status { phase, elapsed: std::time::Duration::from_millis(5), detail: Some("thread thr_01MACTW60X99Q0EPR2FB75GQP4 /tmp/x error pid 7".into()) };
        let stalled = RunnerPublic { state: RunnerState::Stalled, lag_ms: 1_653_000, rev_lag: 42 };
        let (ok, body) = healthz_body(&status(Phase::Healthy), "0.4.0", None, Upgrade::None, LINKED, stalled);
        assert!(!ok, "a stalled runner fails a healthy hub: {body}");
        assert_eq!((body["ok"].as_bool(), body["phase"].as_str(), body["runner"].as_str()), (Some(false), Some("healthy"), Some("stalled")), "{body}");
        assert_eq!((body["runner_lag_ms"].as_u64(), body["runner_rev_lag"].as_u64()), (Some(1_653_000), Some(42)), "{body}");
        for state in [RunnerState::Starting, RunnerState::Healthy, RunnerState::Disabled] {
            let (ok, body) = healthz_body(&status(Phase::Healthy), "0.4.0", None, Upgrade::None, NO_NODE, RunnerPublic { state, lag_ms: 10, rev_lag: 0 });
            assert!(ok, "{state:?}: {body}");
            assert_eq!(body["runner"], state.name(), "{body}");
        }
        let phases = [Phase::Booting { part: "record" }, Phase::Binding { part: "nodes" }, Phase::MigratingSchema { step: 1, total: 2 }, Phase::Healthy, Phase::Draining, Phase::Updating { to: "0.5.0".into() }];
        let upgrades = [Upgrade::None, Upgrade::Waiting, Upgrade::Draining, Upgrade::Starting, Upgrade::Ready, Upgrade::Degraded];
        let states = [RunnerState::Starting, RunnerState::Healthy, RunnerState::Stalled, RunnerState::Disabled];
        for phase in &phases {
            for upgrade in upgrades {
                for state in states {
                    let (ok, body) = healthz_body(&status(phase.clone()), "0.4.0", None, upgrade, NO_NODE, RunnerPublic { state, lag_ms: 7, rev_lag: 3 });
                    assert_eq!(ok, *phase == Phase::Healthy && state != RunnerState::Stalled, "{body}");
                    assert_eq!(body["runner"], state.name(), "{body}");
                    let keys: Vec<&str> = body.as_object().unwrap().keys().map(String::as_str).filter(|key| *key != "part").collect();
                    assert_eq!(keys.len(), 11, "{body}");
                    let text = body.to_string();
                    for never in ["pid", "process", "/", "error", "recycle", "stale", "thr_", "nod_", "msg:", "startup:", "tid", "detail", "stage"] {
                        assert!(!text.contains(never), "`{never}` in {text}");
                    }
                }
            }
        }
    }

    /// `/healthz` over the wire, read from any origin: a front whose runner
    /// is stalled answers 503 once the hub is healthy, and a front with no
    /// runner beside it says `disabled`.
    #[tokio::test]
    async fn healthz_over_the_wire_says_the_runner_and_fails_on_a_stall() {
        use crate::runner::health::{RunnerHealth, Thresholds};
        let bare = Front { app: None, version: "0.4.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let (head, body) = asked(&bare, &get("GET", "/healthz")).await;
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!((json["runner"].as_str(), json["runner_lag_ms"].as_u64(), json["runner_rev_lag"].as_u64()), (Some("disabled"), Some(0), Some(0)), "{body}");
        assert!(has(&head, "access-control-allow-origin: *"), "{head}");
        let health = RunnerHealth::new(Thresholds { canary_ms: 0, warn_ms: 0, stall_ms: 30, diag_every_ms: 30 }, true);
        health.started();
        let front = Front { app: None, version: "0.4.0".into(), fleet: None, ids: HubIds { runner_health: Some(health.clone()), ..HubIds::default() }, streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let held = health.enter("msg:pause", Some("thread thr_x".into()));
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let (head, body) = asked(&front, &get("GET", "/healthz")).await;
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(head.starts_with("http/1.1 503 "), "a stalled runner is never served as healthy, whatever the phase: {head}");
        assert_eq!((json["ok"].as_bool(), json["runner"].as_str()), (Some(false), Some("stalled")), "{body}");
        assert!(json["runner_lag_ms"].as_u64().unwrap() >= 30, "{body}");
        assert!(!body.contains("msg:") && !body.contains("thr_"), "{body}");
        drop(held);
        let (_, body) = asked(&front, &get("GET", "/healthz")).await;
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!((json["runner"].as_str(), json["runner_lag_ms"].as_u64()), (Some("healthy"), Some(0)), "{body}");
        if json["phase"] == "healthy" {
            assert_eq!(json["ok"], true, "{body}");
        }
    }

    #[tokio::test]
    async fn healthz_says_the_app_version_its_stamp_says_now_not_at_start() {
        let dir = std::env::temp_dir().join(format!("pill-front-healthz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<html>").unwrap();
        let front = Front { app: Some(dir.clone()), version: "0.4.0+1a2b3c4d5e6f".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let said = |body: &str| serde_json::from_str::<serde_json::Value>(body).unwrap()["app_version"].clone();
        let (_, body) = asked(&front, &get("GET", "/healthz")).await;
        assert_eq!(said(&body), serde_json::Value::Null, "no stamp: {body}");
        std::fs::write(dir.join(BUILD_STAMP), r#"{"commit":"1a2b3c4d5e6f","dirty":false,"app_version":""}"#).unwrap();
        let (_, body) = asked(&front, &get("GET", "/healthz")).await;
        assert_eq!(said(&body), serde_json::Value::Null, "an empty app_version: {body}");
        std::fs::write(dir.join(BUILD_STAMP), r#"{"commit":"1a2b3c4d5e6f","app_version":"0.4.0+1a2b3c4d5e6f"}"#).unwrap();
        let (_, body) = asked(&front, &get("GET", "/healthz")).await;
        assert_eq!(said(&body), "0.4.0+1a2b3c4d5e6f", "{body}");
        // An update swaps the folder on disk: the next answer says it.
        std::fs::write(dir.join(BUILD_STAMP), r#"{"app_version":"0.5.0+aaaaaaaaaaaa"}"#).unwrap();
        let (_, body) = asked(&front, &get("GET", "/healthz")).await;
        assert_eq!(said(&body), "0.5.0+aaaaaaaaaaaa", "{body}");
        let bare = Front { app: None, version: "0.4.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let (_, body) = asked(&bare, &get("GET", "/healthz")).await;
        assert_eq!(said(&body), serde_json::Value::Null, "no app: {body}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `/healthz` says whether this machine's node runs under the hub as
    /// it is now, not as it was at start: a demotion that stops the node
    /// is said at once (Ruling 44, the desktop app's host proof).
    #[tokio::test]
    async fn healthz_says_whether_this_machines_node_runs_now() {
        let ids = HubIds::default();
        let flag = ids.local_node.clone();
        let front = Front { app: None, version: "0.4.0".into(), fleet: None, ids, streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let said = |body: &str| serde_json::from_str::<serde_json::Value>(body).unwrap()["local_node"].clone();
        let (_, body) = asked(&front, &get("GET", "/healthz")).await;
        assert_eq!(said(&body), false, "none started yet: {body}");
        flag.store(true, Ordering::Relaxed);
        let (_, body) = asked(&front, &get("GET", "/healthz")).await;
        assert_eq!(said(&body), true, "{body}");
        flag.store(false, Ordering::Relaxed);
        let (_, body) = asked(&front, &get("GET", "/healthz")).await;
        assert_eq!(said(&body), false, "stopped: {body}");
        // Never on `/pill.json`, which says its keys and whether the app is
        // offered in Chinese, alone.
        flag.store(true, Ordering::Relaxed);
        let (_, body) = asked(&front, &get("GET", "/pill.json")).await;
        assert!(!body.contains("local_node"), "{body}");
    }

    /// A node that runs under the hub and is not connected to it is said so,
    /// as it is now (never hidden behind `local_node: true`), and fails
    /// nothing: the hub serves, and the node connects after it does.
    #[tokio::test]
    async fn healthz_says_whether_this_machines_node_is_connected_now_and_never_fails_on_it() {
        use crate::phase::{Phase, Status};
        let node: pill_proto::NodeId = pill_proto::IdGen::new().id(1);
        let outbox = crate::outbox::Outbox::default();
        let ids = HubIds::default();
        let (runs, link) = (ids.local_node.clone(), ids.local_link.clone());
        let front = Front { app: None, version: "0.4.0".into(), fleet: None, ids: ids.clone(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let said = async || {
            let (_, body) = asked(&front, &get("GET", "/healthz")).await;
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert!(!body.contains("nod_"), "a word, never which node: {body}");
            (json["local_node"].clone(), json["local_node_connected"].clone())
        };
        assert_eq!(said().await, (false.into(), false.into()), "none started yet");
        link.follow(outbox.clone(), node.clone());
        runs.store(true, Ordering::Relaxed);
        assert_eq!(said().await, (true.into(), false.into()), "it runs, and has not connected");
        let healthy = Status { phase: Phase::Healthy, elapsed: std::time::Duration::from_millis(1), detail: None };
        let (ok, body) = healthz_body(&healthy, "0.4.0", None, crate::gateway::Upgrade::None, ids.local_node_now(), crate::runner::health::RunnerPublic::DISABLED);
        assert!(ok && body["ok"] == true, "the hub serves without it: {body}");
        let (line, frames) = outbox.line();
        outbox.put(&node, 1, line);
        assert_eq!(said().await, (true.into(), true.into()), "connected");
        runs.store(false, Ordering::Relaxed);
        assert_eq!(said().await, (false.into(), false.into()), "stopped or revoked: no node of the hub's is connected");
        runs.store(true, Ordering::Relaxed);
        outbox.take(&node, 1);
        assert_eq!(said().await, (true.into(), false.into()), "its line went: said at once");
        drop(frames);
    }

    /// An app folder whose stamp says `text`.
    fn write_stamp(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-front-stamp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(BUILD_STAMP), text).unwrap();
        dir
    }

    #[test]
    fn an_app_of_another_release_than_the_hub_is_warned_of() {
        let app = Path::new("/srv/pill/app");
        let built = |v: &str| Ok(AppBuild { app_version: Some(v.to_owned()), commit: None });
        let unstamped = Ok(AppBuild::default());
        // Agreeing: the same, a dev build's `-<sha12>` read as `+<sha12>`,
        // or one side naming no commit.
        for (app_version, hub) in [("0.4.0+1a2b3c4d5e6f", "0.4.0+1a2b3c4d5e6f"), ("0.4.0+1a2b3c4d5e6f", "0.4.0-1a2b3c4d5e6f"), ("v0.4.0", "0.4.0"), ("0.4.0", "0.4.0+1a2b3c4d5e6f"), ("0.4.0+1a2b3c4d5e6f", "0.4.0")] {
            assert_eq!(app_mismatch(app, Some(&built(app_version)), hub), None, "{app_version} on {hub}");
        }
        // Another release, or another commit of one.
        for (app_version, hub) in [("0.3.0+1a2b3c4d5e6f", "0.4.0+1a2b3c4d5e6f"), ("0.4.0+aaaaaaaaaaaa", "0.4.0+1a2b3c4d5e6f"), ("0.4.0-redpill.1", "0.4.0-redpill.2+1a2b3c4d5e6f")] {
            let warning = app_mismatch(app, Some(&built(app_version)), hub).unwrap_or_else(|| panic!("{app_version} on {hub}"));
            assert!(warning.contains(app_version) && warning.contains(hub) && warning.contains("/srv/pill/app"), "{warning}");
        }
        // A stamp with no version: said for a release hub, not a dev build.
        let warning = app_mismatch(app, Some(&unstamped), "0.4.0+1a2b3c4d5e6f").unwrap();
        assert!(warning.contains("no app_version") && warning.contains("0.4.0+1a2b3c4d5e6f") && warning.contains("/srv/pill/app"), "{warning}");
        assert_eq!(app_mismatch(app, Some(&unstamped), "0.4.0-1a2b3c4d5e6f"), None, "a dev build");
        assert_eq!(app_mismatch(app, None, "0.4.0"), None, "no stamp at all");
        // What a stamp says, as read.
        assert_eq!(AppBuild::parse(br#"{"app_version":" 0.4.0 ","commit":"abc"}"#), AppBuild { app_version: Some("0.4.0".into()), commit: Some("abc".into()) });
        assert_eq!(AppBuild::parse(b"not json"), AppBuild::default());
        // A stale stamp with a commit and no version names the commit.
        let stale = AppBuild::of(&write_stamp("stale", r#"{"commit":"1dfd2dcc3aaa","dirty":false}"#));
        let warning = app_mismatch(app, stale.as_ref(), "0.4.0+1a2b3c4d5e6f").unwrap();
        assert!(warning.contains("no app_version") && warning.contains("built from commit 1dfd2dcc3aaa"), "{warning}");
        // A stamp that is not JSON is said as such, not as one with no version.
        let broken = AppBuild::of(&write_stamp("broken", "{ not json"));
        assert!(broken.as_ref().is_some_and(Result::is_err), "{broken:?}");
        let warning = app_mismatch(app, broken.as_ref(), "0.4.0-1a2b3c4d5e6f").unwrap();
        assert!(warning.contains("not read") && !warning.contains("no app_version") && warning.contains("0.4.0-1a2b3c4d5e6f"), "{warning}");
        // No stamp at all: nothing to read, nothing said.
        let none = std::env::temp_dir().join(format!("pill-front-stamp-none-{}", std::process::id()));
        assert!(AppBuild::of(&none).is_none());
    }

    #[tokio::test]
    async fn any_origin_may_read_healthz_and_preflight_it_never_with_credentials() {
        let front = Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        for path in ["/healthz", "/healthz?probe=1"] {
            let (head, body) = asked(&front, &get("GET", path)).await;
            assert!(head.starts_with("http/1.1 200 ") || head.starts_with("http/1.1 503 "), "{head}");
            assert!(has(&head, "access-control-allow-origin: *") && has(&head, "cache-control: no-store"), "{head}");
            assert!(!head.contains("access-control-allow-credentials") && !head.contains("set-cookie"), "{head}");
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert!(json["phase"].is_string() && json["version"] == "0.0.0", "{body}");
        }
        let (head, body) = asked(&front, "OPTIONS /healthz HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\naccess-control-request-method: GET\r\n\r\n").await;
        assert!(head.starts_with("http/1.1 204 ") && has(&head, "access-control-allow-origin: *") && has(&head, "access-control-allow-methods: get, head"), "{head}");
        assert!(body.is_empty() && !head.contains("access-control-allow-credentials"), "{head}");
        let (head, _) = asked(&front, &get("POST", "/healthz")).await;
        assert!(head.starts_with("http/1.1 405 ") && has(&head, "allow: get, head, options") && !head.contains("access-control-"), "{head}");
        for (method, path, status) in [("GET", "//healthz", 404), ("GET", "/healthz/", 404), ("OPTIONS", "/healthz/", 405)] {
            let (head, _) = asked(&front, &get(method, path)).await;
            assert!(head.starts_with(&format!("http/1.1 {status} ")) && !head.contains("access-control-"), "{method} {path} -> {head}");
        }
    }

    #[tokio::test]
    async fn only_pill_json_itself_is_readable_from_another_origin_not_a_path_like_it() {
        let dir = std::env::temp_dir().join(format!("pill-front-cors-like-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<html>").unwrap();
        for app in [Some(dir.clone()), None] {
            let front = Front { app, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
            for (method, path, status) in [("GET", "//pill.json", 404), ("GET", "/pill.json/", 404), ("OPTIONS", "//pill.json", 405), ("OPTIONS", "/pill.json/", 405)] {
                let (head, _) = asked(&front, &get(method, path)).await;
                assert!(head.starts_with(&format!("http/1.1 {status} ")), "{method} {path} -> {head}");
                assert!(!head.contains("access-control-"), "{method} {path} -> {head}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn no_other_answer_of_the_clients_address_says_anything_of_cors() {
        let dir = std::env::temp_dir().join(format!("pill-front-cors-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>").unwrap();
        std::fs::write(dir.join("assets/a.js"), "x").unwrap();
        let front = Front { app: Some(dir.clone()), version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let bare = Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let requests = [
            (&front, get("GET", "/")),
            (&front, get("GET", "/projects/p1")),
            (&front, get("GET", "/assets/a.js")),
            (&front, get("GET", "/assets/missing.js")),
            (&front, get("GET", "/pill.json.bak")),
            (&front, get("POST", "/pill.json")),
            (&front, get("OPTIONS", "/")),
            (&bare, get("GET", "/")),
        ];
        for (front, request) in requests {
            let (head, _) = asked(front, &request).await;
            assert!(!head.contains("access-control-"), "{request:?} -> {head}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn whats_new_json_is_read_from_any_origin_never_cached_and_empty_until_there_is_a_feed() {
        let dir = std::env::temp_dir().join(format!("pill-front-whats-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        let fleet = crate::fleet::Fleet::new(&dir.join("data"), "0.4.0-1a2b3c4d5e6f");
        let front = Front { app: None, version: "0.4.0-1a2b3c4d5e6f".into(), fleet: Some(fleet.clone()), ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        for path in ["/whats-new.json", "/whats-new.json?v=2"] {
            let (head, body) = asked(&front, &get("GET", path)).await;
            assert!(head.starts_with("http/1.1 200 "), "{head}");
            assert!(has(&head, "access-control-allow-origin: *"), "{head}");
            assert!(has(&head, "cache-control: no-store"), "{head}");
            assert!(has(&head, "content-type: application/json"), "{head}");
            assert!(!head.contains("access-control-allow-credentials") && !head.contains("set-cookie"), "{head}");
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(json, serde_json::json!({ "schema": 1, "channel": "stable", "current_version": "0.4.0", "releases": [] }));
        }
        let (head, body) = asked(&front, &get("HEAD", "/whats-new.json")).await;
        assert!(head.starts_with("http/1.1 200 ") && has(&head, "access-control-allow-origin: *") && body.is_empty(), "{head}");
        let (head, body) = asked(&front, "OPTIONS /whats-new.json HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\naccess-control-request-method: GET\r\n\r\n").await;
        assert!(head.starts_with("http/1.1 204 ") && has(&head, "access-control-allow-origin: *") && has(&head, "access-control-allow-methods: get, head"), "{head}");
        assert!(body.is_empty() && !head.contains("access-control-allow-credentials"), "{head}");
        let (head, _) = asked(&front, &get("POST", "/whats-new.json")).await;
        assert!(head.starts_with("http/1.1 405 ") && has(&head, "allow: get, head, options") && !head.contains("access-control-"), "{head}");
        for (method, path, status) in [("GET", "//whats-new.json", 404), ("GET", "/whats-new.json/", 404), ("OPTIONS", "/whats-new.json/", 405)] {
            let (head, _) = asked(&front, &get(method, path)).await;
            assert!(head.starts_with(&format!("http/1.1 {status} ")) && !head.contains("access-control-"), "{method} {path} -> {head}");
        }

        // The app's own feed, of the channel followed (stable with no
        // workspace), and nothing of the app's folder said.
        let app = dir.join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("index.html"), "<html>").unwrap();
        let feed = r#"{"schema":1,"channel":"stable","releases":[{"version":"0.3.0","released_at":"2026-12-01","title":"Older","summary":"Plain.","highlights":[{"id":"a","title":"A","description":"B."}]},{"version":"0.4.0","released_at":"2026-12-09","title":"Newer","summary":"Plain.","highlights":[{"id":"a","title":"A","description":"B."}]}]}"#;
        std::fs::write(app.join("whats-new-stable.json"), feed).unwrap();
        for fleet in [Some(fleet), None] {
            let front = Front { app: Some(app.clone()), version: "0.4.0".into(), fleet, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
            let (_, body) = asked(&front, &get("GET", "/whats-new.json")).await;
            // Not newest first: not a good shape, so not shown.
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(json["releases"], serde_json::json!([]), "{body}");
            assert!(!body.contains(&dir.display().to_string()), "{body}");
        }
        let good = feed.replace("0.3.0", "0.9.9").replace("0.4.0", "0.3.0").replace("0.9.9", "0.4.0");
        std::fs::write(app.join("whats-new-stable.json"), good).unwrap();
        let front = Front { app: Some(app.clone()), version: "0.4.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let (_, body) = asked(&front, &get("GET", "/whats-new.json")).await;
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        let versions: Vec<&str> = json["releases"].as_array().unwrap().iter().map(|r| r["version"].as_str().unwrap()).collect();
        assert_eq!(versions, ["0.4.0", "0.3.0"], "{body}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn files_stream_is_answered_by_its_tickets_alone_and_not_found_without_them() {
        let ticket = "f".repeat(64);
        let bare = Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        for method in ["GET", "OPTIONS"] {
            let (head, _) = asked(&bare, &get(method, &format!("/files/stream/{ticket}"))).await;
            assert!(head.starts_with("http/1.1 404 ") && has(&head, "cache-control: private, no-store") && !head.contains("access-control-"), "{method}: {head}");
        }
        let front = Front { streams: Some(crate::file_stream::FileStream::new()), ..bare };
        let (head, _) = asked(&front, &get("OPTIONS", &format!("/files/stream/{ticket}"))).await;
        assert!(head.starts_with("http/1.1 204 ") && has(&head, "access-control-allow-origin: *") && has(&head, "access-control-allow-headers: range, if-range, if-none-match, if-match"), "{head}");
        let (head, _) = asked(&front, &get("GET", &format!("/files/stream/{ticket}?x=1"))).await;
        assert!(head.starts_with("http/1.1 404 ") && has(&head, "cache-control: private, no-store"), "an unknown ticket: {head}");
        // From the local network: not found, no CORS, whatever the method.
        for (peer, method) in [("192.168.1.20", "GET"), ("192.168.1.20", "OPTIONS"), ("10.1.2.3", "HEAD")] {
            let (mut client, mut server) = tokio::io::duplex(64 * 1024);
            client.write_all(get(method, &format!("/files/stream/{ticket}")).as_bytes()).await.unwrap();
            let _ = client.shutdown().await;
            front.answer_from(&mut server, Some(peer.parse().unwrap()), None).await;
            drop(server);
            let mut all = String::new();
            client.read_to_string(&mut all).await.unwrap();
            let all = all.to_ascii_lowercase();
            assert!(all.starts_with("http/1.1 404 ") && !all.contains("access-control-"), "{peer} {method}: {all}");
        }
    }

    /// The policy's directives, by name.
    fn directives(policy: &str) -> std::collections::BTreeMap<String, Vec<String>> {
        policy
            .split(';')
            .filter_map(|d| {
                let mut words = d.split_whitespace();
                Some((words.next()?.to_owned(), words.map(str::to_owned).collect()))
            })
            .collect()
    }

    /// The `content-security-policy` lines of a head.
    fn policies(head: &str) -> Vec<String> {
        head.split("\r\n").filter_map(|l| l.strip_prefix("content-security-policy: ")).map(str::to_owned).collect()
    }

    #[tokio::test]
    async fn the_apps_pages_hold_to_a_policy_that_fetches_nothing_a_page_names_from_elsewhere() {
        let dir = std::env::temp_dir().join(format!("pill-front-csp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>").unwrap();
        std::fs::write(dir.join("other.html"), "<html>").unwrap();
        std::fs::write(dir.join("assets/a.js"), "x").unwrap();
        std::fs::write(dir.join("assets/a.css"), "x").unwrap();
        let front = Front { app: Some(dir.clone()), version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        for (method, path) in [("GET", "/"), ("GET", "/index.html"), ("GET", "/projects/p1/wiki/spec"), ("HEAD", "/threads/t1?x=1"), ("GET", "/other.html")] {
            let (head, _) = asked(&front, &get(method, path)).await;
            assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-type: text/html; charset=utf-8"), "{path}: {head}");
            let found = policies(&head);
            let [policy] = &found[..] else { panic!("one policy, whole: {path}: {head}") };
            assert_eq!(policy, &APP_CSP.to_ascii_lowercase());
            let d = directives(policy);
            let is = |name: &str, want: &[&str]| assert_eq!(d.get(name).map(Vec::as_slice), Some(&want.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>()[..]), "{name}: {policy}");
            is("default-src", &["'self'"]);
            is("img-src", &["'self'", "data:", "blob:"]);
            is("font-src", &["'self'", "data:"]);
            // This machine's own media proxy (the desktop app's loopback `206` stream, on a port of its own,
            // `files/relayStream.ts`): only IPv4 loopback, never `localhost` nor any other host.
            is("media-src", &["'self'", "data:", "blob:", "http://127.0.0.1:*"]);
            is("object-src", &["'none'"]);
            // Its own frames, and a linked Google document's (DL-4) alone:
            // Docs, Sheets and Slides, never another of Google's pages.
            // A cloud browser's live view (NI-P4): that one origin alone;
            // a Run Cloud simulator's viewer: its fleet's hosts alone; an
            // instabox.sh screen's own viewer: that one origin alone.
            is("frame-src", &["'self'", "blob:", "https://docs.google.com/document/", "https://docs.google.com/spreadsheets/", "https://docs.google.com/presentation/", "https://live.browser-use.com", "https://*.run.cloud", "https://dashboard.instabox.sh"]);
            is("base-uri", &["'none'"]);
            is("form-action", &["'self'"]);
            // Its own frames shown (PDFs in `blob:` frames), no other site's.
            is("frame-ancestors", &["'self'"]);
            // Only the app's own scripts: a script injected into the page
            // never runs, and nothing is ever evaluated from a string.
            assert_eq!(d["script-src"], ["'self'", "'wasm-unsafe-eval'"], "{policy}");
            assert!(!d.values().flatten().any(|w| w == "'unsafe-eval'"), "{policy}");
            // Nothing a page names is fetched from another address: no
            // wildcard and no scheme beside data: and blob: where it fetches,
            // but media from this machine's own loopback proxy alone.
            for name in ["default-src", "img-src", "font-src", "media-src", "frame-src", "object-src", "style-src", "script-src", "worker-src"] {
                let google = |w: &str| ["https://docs.google.com/document/", "https://docs.google.com/spreadsheets/", "https://docs.google.com/presentation/", "https://live.browser-use.com", "https://*.run.cloud", "https://dashboard.instabox.sh"].contains(&w);
                let loopback = |w: &str| w == "http://127.0.0.1:*";
                assert!(d[name].iter().all(|w| w.starts_with('\'') || w == "data:" || w == "blob:" || (name == "frame-src" && google(w)) || (name == "media-src" && loopback(w))), "{name}: {policy}");
            }
            assert!(has(&head, "x-frame-options: sameorigin") && has(&head, "x-content-type-options: nosniff"), "{head}");
        }
        // The app's scripts and styles, and every other answer, keep the one
        // `frame-ancestors` every answer says.
        for path in ["/assets/a.js", "/assets/a.css", "/healthz", "/pill.json", "/whats-new.json", "/assets/missing.js"] {
            let (head, _) = asked(&front, &get("GET", path)).await;
            assert_eq!(policies(&head), ["frame-ancestors 'self'"], "{path}: {head}");
        }
        // Where a screen's VNC is is told to nobody it is not carried to.
        for (peer, status) in [(Some("127.0.0.1"), "426"), (Some("100.100.7.7"), "426"), (Some("192.168.1.9"), "404"), (Some("203.0.113.9"), "404"), (None, "404")] {
            let (mut client, mut server) = tokio::io::duplex(64 * 1024);
            client.write_all(get("GET", "/api/integration-sessions/ise_01JD0000000000000000000001/vnc").as_bytes()).await.unwrap();
            let _ = client.shutdown().await;
            front.answer_from(&mut server, peer.map(|ip| ip.parse().unwrap()), None).await;
            drop(server);
            let mut head = String::new();
            client.read_to_string(&mut head).await.unwrap();
            assert!(head.starts_with(&format!("HTTP/1.1 {status} ")) && head.contains("upgrade: websocket") == (status == "426"), "{peer:?}: {head}");
        }
        let (head, body) = asked(&front, &get("GET", "/healthz")).await;
        assert!((head.starts_with("http/1.1 200 ") || head.starts_with("http/1.1 503 ")) && has(&head, "access-control-allow-origin: *"), "{head}");
        assert!(serde_json::from_str::<serde_json::Value>(&body).unwrap()["phase"].is_string(), "{body}");
        let (head, _) = asked(&front, &get("GET", "/pill.json")).await;
        assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-type: application/json"), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_apps_policy_lets_the_desktop_apps_ipc_through() {
        let d = directives(APP_CSP);
        assert_eq!(d["connect-src"], ["'self'", "ipc:", "http:", "https:", "ws:", "wss:"], "{APP_CSP}");
        // Only connections: nothing is loaded, framed or run from it.
        let with_ipc: Vec<&String> = d.iter().filter(|(_, sources)| sources.iter().any(|w| w.starts_with("ipc"))).map(|(name, _)| name).collect();
        assert_eq!(with_ipc, [&"connect-src".to_owned()], "{APP_CSP}");
        assert!(!SANDBOX_FRAME_CSP.contains("ipc"), "{SANDBOX_FRAME_CSP}");
    }

    #[test]
    fn the_apps_policy_runs_no_inline_script() {
        let d = directives(APP_CSP);
        assert_eq!(d["script-src"], ["'self'", "'wasm-unsafe-eval'"], "{APP_CSP}");
        // `'unsafe-inline'` is said for styles alone.
        let inline: Vec<&String> = d.iter().filter(|(_, sources)| sources.iter().any(|w| w == "'unsafe-inline'")).map(|(name, _)| name).collect();
        assert_eq!(inline, [&"style-src".to_owned()], "{APP_CSP}");
    }

    #[tokio::test]
    async fn the_sandbox_host_page_has_a_policy_of_its_own_sandboxed_and_loading_nothing() {
        let dir = std::env::temp_dir().join(format!("pill-front-sandbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sandbox")).unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>").unwrap();
        std::fs::write(dir.join("sandbox/frame.html"), "<!doctype html><script>1</script>").unwrap();
        std::fs::write(dir.join("sandbox/draw.html"), "<!doctype html><script>1</script>").unwrap();
        std::fs::write(dir.join("sandbox/other.html"), "<html>").unwrap();
        std::fs::write(dir.join("other/frame.html"), "<html>").unwrap();
        let front = Front { app: Some(dir.clone()), version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let want = SANDBOX_FRAME_CSP.to_ascii_lowercase();
        // However the path is written, decided by where the file is.
        for (method, path) in [("GET", "/sandbox/frame.html"), ("HEAD", "/sandbox/frame.html"), ("GET", "/sandbox/frame.html#0123456789abcdef01234567"), ("GET", "/sandbox/frame.html?x=1"), ("GET", "/sandbox/%66rame.html"), ("GET", "//sandbox/frame.html"), ("GET", "/sandbox/draw.html"), ("GET", "/sandbox/%64raw.html#0123456789abcdef01234567")] {
            let (head, _) = asked(&front, &get(method, path)).await;
            assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-type: text/html; charset=utf-8"), "{path}: {head}");
            // The one a file is drawn in has a process of its own; a View's frame keeps the one it had.
            assert_eq!(has(&head, "document-isolation-policy: isolate-and-credentialless"), path.contains("raw.html"), "{path}: {head}");
            // It connects nowhere, WebRTC included: said once, naming no address.
            assert_eq!(head.split("\r\n").filter(|l| l.starts_with("connection-allowlist")).collect::<Vec<_>>(), ["connection-allowlist: ()"], "{path}: {head}");
            let found = policies(&head);
            let [policy] = &found[..] else { panic!("one policy, whole, never the app's beside it: {path}: {head}") };
            assert_eq!(policy, &want, "{path}");
            let d = directives(policy);
            let is = |name: &str, want: &[&str]| assert_eq!(d.get(name).map(Vec::as_slice), Some(&want.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>()[..]), "{name}: {policy}");
            // An opaque origin wherever it is shown: no storage, cookies or reach into the app.
            // Forms only for a frame that allows them itself (a Sidebar View's); `form-action 'none'` sends none anywhere.
            is("sandbox", &["allow-scripts", "allow-forms"]);
            is("default-src", &["'none'"]);
            is("script-src", &["'unsafe-inline'"]);
            is("style-src", &["'unsafe-inline'"]);
            is("img-src", &["data:", "blob:"]);
            is("media-src", &["data:", "blob:"]);
            is("font-src", &["data:"]);
            for name in ["connect-src", "object-src", "base-uri", "form-action", "frame-src"] {
                is(name, &["'none'"]);
            }
            is("frame-ancestors", &["'self'"]);
            // Nothing from the app's own origin but its framing.
            assert!(d.iter().all(|(name, sources)| name == "frame-ancestors" || !sources.iter().any(|w| w == "'self'" || w == "'unsafe-eval'")), "{policy}");
            assert!(has(&head, "cache-control: no-store, no-cache, must-revalidate") && has(&head, "x-frame-options: sameorigin"), "{head}");
        }
        // Any other page of the app, a sandbox/ neighbour or a frame.html elsewhere included, keeps the app's.
        for path in ["/", "/sandbox/other.html", "/other/frame.html", "/sandbox/frame", "/sandbox/draw", "/sandbox"] {
            let (head, _) = asked(&front, &get("GET", path)).await;
            assert_eq!(policies(&head), [APP_CSP.to_ascii_lowercase()], "{path}: {head}");
            assert!(!head.contains("connection-allowlist") && !head.contains("document-isolation-policy"), "the app's own pages are not held to it: {path}: {head}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where a screen with no straight line to its hub has a sign-in come
    /// back: the static page, with the code in its address, under its own
    /// policy and never the app's page.
    #[tokio::test]
    async fn a_sign_ins_static_return_page_runs_its_one_script_and_is_never_stored() {
        use base64::Engine as _;
        use sha2::Digest as _;
        let page = include_str!("../../../client/app/public/oauth/callback.html");
        for tag in ["script", "style"] {
            let text = page.split_once(&format!("<{tag}>")).unwrap().1.split_once(&format!("</{tag}>")).unwrap().0;
            let hash = base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(text.as_bytes()));
            assert!(OAUTH_BOUNCE_CSP.contains(&format!("{tag}-src 'sha256-{hash}';")), "{tag} changed: pin it anew, here and in _headers: {hash}");
        }
        assert!(!OAUTH_BOUNCE_CSP.contains("unsafe"));
        let dir = std::env::temp_dir().join(format!("pill-front-bounce-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("oauth")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>").unwrap();
        std::fs::write(dir.join("oauth/callback.html"), page).unwrap();
        let front = Front { app: Some(dir.clone()), version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        for path in ["/oauth/callback", "/oauth/callback?code=c&state=s", "/oauth/callback.html?error=access_denied", "//oauth/callback?code=c&state=s"] {
            let (head, body) = asked(&front, &get("GET", path)).await;
            assert!(head.starts_with("http/1.1 200 "), "{path}: {head}");
            assert_eq!(policies(&head), [OAUTH_BOUNCE_CSP.to_ascii_lowercase()], "{path}: {head}");
            assert!(has(&head, "cache-control: no-store, no-cache, must-revalidate") && has(&head, "referrer-policy: no-referrer") && has(&head, "connection-allowlist: ()"), "{head}");
            assert!(body.contains("Sign-in failed"), "{path}");
        }
        for path in ["/oauth", "/oauth/other", "/oauth/callback/more"] {
            assert_eq!(policies(&asked(&front, &get("GET", path)).await.0), [APP_CSP.to_ascii_lowercase()], "{path}");
        }
        // The hub's own return written any way but its own, and the page's
        // with slashes to spare or in another case (which a disk that ignores
        // case would find), are never the app's page nor this one.
        let odd = [
            "//oauth/remote-mcp/callback",
            "/%6fauth/remote-mcp/callback",
            "/oauth%2fremote-mcp/callback",
            "/oauth/remote-mcp/callback/",
            "/oauth//remote-mcp/callback",
            "/oauth/callback/",
            "//oauth/callback//",
            "/oauth//callback",
            "/oauth/callback.html/",
            "/oauth//callback.html",
            "/OAuth/callback",
            "/OAuth/callback.html",
            "/OAuth/remote-mcp/callback",
            "/%4fauth/remote-mcp/callback",
        ];
        for path in odd {
            assert!(is_oauth_return_path(path) && !is_oauth_bounce_path(path) && app_file(&dir, path).is_none(), "{path}");
        }
        // Its neighbours are the app's routes, as before.
        for path in ["/oauth/remote-mcp", "/oauth/remote-mcp/callback/more", "/oauth/remote-mcp/callbacks", "/x/oauth/callback/", "/OAuth", "/OAuth/other", "/OAuth/remote-mcp", "/OAuth/callback/more"] {
            assert!(!is_oauth_return_path(path), "{path}");
            let (head, _) = asked(&front, &get("GET", path)).await;
            assert!(head.starts_with("http/1.1 200 ") && policies(&head) == [APP_CSP.to_ascii_lowercase()], "{path}: {head}");
        }
        // An app folder without the page, and a hub with no app at all: the
        // page that says it failed and takes the code off its address, never
        // the app's own page, nor an answer with no title.
        let whole = Front { app: Some(dir.join("whole")), version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        std::fs::create_dir_all(dir.join("whole/oauth")).unwrap();
        std::fs::write(dir.join("whole/index.html"), "<html>").unwrap();
        std::fs::rename(dir.join("oauth/callback.html"), dir.join("whole/oauth/callback.html")).unwrap();
        let bare = Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        let failed = pill_proto::oauth_page::Returned::Failed.page(Some(pill_proto::oauth_page::SCRUB_URL_SCRIPT));
        assert!(failed.contains("<title>Sign-in failed</title>") && !failed.contains("BroadcastChannel"));
        let sent = "code=the-code-1234&state=the-state-5678";
        let pages = ["/oauth/callback", "/oauth/callback.html", "//oauth/callback", "///oauth/callback.html", "/%6fauth/callback"];
        let missing = [&pages[..], &odd[..]].concat();
        // `whole` has the page, and answers the odd ones alike.
        for (front, paths) in [(&front, &missing[..]), (&bare, &missing[..]), (&whole, &odd[..])] {
            for path in paths {
                for method in ["GET", "HEAD"] {
                    let (head, body) = asked(front, &get(method, &format!("{path}?{sent}"))).await;
                    assert!(head.starts_with("http/1.1 404 "), "{method} {path}: {head}");
                    for line in ["content-type: text/html; charset=utf-8", "cache-control: no-store", "referrer-policy: no-referrer", "x-content-type-options: nosniff", &format!("content-length: {}", failed.len())] {
                        assert!(has(&head, line), "{method} {path}: {line}: {head}");
                    }
                    assert_eq!(policies(&head), [crate::remote_mcp_oauth::callback_csp_for(404).to_ascii_lowercase()], "{method} {path}: {head}");
                    assert_eq!(body, if method == "HEAD" { "" } else { &failed }, "{method} {path}");
                    assert!(!head.contains("the-code") && !head.contains("the-state"), "{method} {path}: {head}");
                }
            }
        }
        // Any other address with nothing behind it is answered as it was.
        for path in ["/", "/other", "/oauth", "/oauth/callback/more", "/oauth/callback%zz", "/oauth/remote-mcp", "/oauth/remote-mcp/callback/more", "/OAuth/other", "/OAuth/remote-mcp", "/OAuth/callback/more"] {
            let (head, body) = asked(&bare, &get("GET", path)).await;
            assert!(head.starts_with("http/1.1 404 ") && has(&head, "content-type: text/plain"), "{path}: {head}");
            assert_eq!(body, "This hub serves no app (PILL_HUB_APP)", "{path}");
        }
        let (head, body) = asked(&front, &get("GET", "/oauth/other.html")).await;
        assert!(head.starts_with("http/1.1 404 ") && has(&head, "content-type: text/plain") && body.is_empty(), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_apps_pages_are_never_stored_and_its_hashed_assets_are_kept_for_good() {
        let dir = std::env::temp_dir().join(format!("pill-front-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>").unwrap();
        std::fs::write(dir.join("site.webmanifest"), "{}").unwrap();
        std::fs::write(dir.join("pill-stream-sw.js"), "self.addEventListener('fetch', () => {});").unwrap();
        std::fs::write(dir.join("assets/index-AbCdEf12.js"), "x").unwrap();
        let front = Front { app: Some(dir.clone()), version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        // The page that names the build's chunks, however it is reached: never kept, so an update is seen at once.
        // The media stream's service worker (`public/pill-stream-sw.js`, not hashed) alike: a browser checks it again
        // on every load, so a fixed one replaces the old at once (as `public/_headers` says for app.pill.link).
        for path in ["/", "/index.html", "/projects/p1", "/projects/p1?x=1", "/settings", "/site.webmanifest", "/pill-stream-sw.js"] {
            for method in ["GET", "HEAD"] {
                let (head, _) = asked(&front, &get(method, path)).await;
                assert!(head.starts_with("http/1.1 200 "), "{method} {path} -> {head}");
                assert!(has(&head, "cache-control: no-store, no-cache, must-revalidate"), "{method} {path} -> {head}");
                assert!(has(&head, "pragma: no-cache"), "{method} {path} -> {head}");
                assert!(!head.contains("immutable") && !head.contains("max-age=31536000"), "{method} {path} -> {head}");
                assert_eq!(head.split("\r\n").filter(|l| l.starts_with("cache-control:")).count(), 1, "{method} {path} -> {head}");
            }
        }
        let (head, _) = asked(&front, &get("GET", "/site.webmanifest")).await;
        assert!(has(&head, "content-type: application/manifest+json"), "{head}");
        // Served as a script, from the app's own origin, as a service worker must be.
        let (head, body) = asked(&front, &get("GET", "/pill-stream-sw.js")).await;
        assert!(head.contains("content-type: text/javascript") || head.contains("content-type: application/javascript"), "{head}");
        assert!(!head.contains("default-src"), "a script gets no page policy, only the frame-ancestors every answer says: {head}");
        assert!(!body.is_empty());
        // A hashed file never changes under its name.
        for method in ["GET", "HEAD"] {
            let (head, _) = asked(&front, &get(method, "/assets/index-AbCdEf12.js")).await;
            assert!(head.starts_with("http/1.1 200 "), "{head}");
            assert!(has(&head, "cache-control: public, max-age=31536000, immutable"), "{head}");
            assert!(!head.contains("no-store") && !head.contains("pragma:"), "{head}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn with_encoding(method: &str, path: &str, encodings: &[&str]) -> String {
        let lines: String = encodings.iter().map(|e| format!("accept-encoding: {e}\r\n")).collect();
        format!("{method} {path} HTTP/1.1\r\nhost: hub\r\n{lines}\r\n")
    }

    /// What `front` answers `request`: its head (lower case) and its body's
    /// bytes, as sent.
    async fn asked_bytes(front: &Front, request: &str) -> (String, Vec<u8>) {
        let (mut client, mut server) = tokio::io::duplex(1 << 20);
        client.write_all(request.as_bytes()).await.unwrap();
        let _ = client.shutdown().await;
        front.answer(&mut server).await;
        drop(server);
        let mut all = Vec::new();
        client.read_to_end(&mut all).await.unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8(all[..end].to_vec()).unwrap().to_ascii_lowercase(), all[end + 4..].to_vec())
    }

    /// A head's one value of `name`, if it says it.
    fn value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
        head.split("\r\n").find_map(|l| l.strip_prefix(name)?.strip_prefix(": "))
    }

    fn gunzip(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(bytes), &mut out).unwrap();
        out
    }

    /// A script well over [`GZIP_LEAST`], and one that gzips well.
    fn script(n: usize) -> Vec<u8> {
        (0..n).map(|i| format!("export const value{i} = \"pill {i}\";\n")).collect::<String>().into_bytes()
    }

    fn app_front(name: &str) -> (PathBuf, Front) {
        let dir = std::env::temp_dir().join(format!("pill-front-gzip-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>").unwrap();
        let front = Front { app: Some(dir.clone()), version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None };
        (dir, front)
    }

    #[test]
    fn gzip_is_taken_only_where_accept_encoding_names_it_above_zero() {
        let takes = |lines: &[&str]| accepts_gzip(&parse_head(with_encoding("GET", "/", lines).as_bytes()).unwrap());
        for lines in [&["gzip"][..], &["br, gzip, deflate"], &["GZIP;q=0.8"], &["gzip ; Q=1"], &["x-gzip"], &["*"], &["br;q=1.0, *;q=0.1"], &["br", "gzip"], &["deflate, gzip;q=1.0, *;q=0.5"]] {
            assert!(takes(lines), "{lines:?}");
        }
        for lines in [
            &[][..],
            &[""],
            &["identity"],
            &["notgzip"],
            &["gzipx, br"],
            &["gzip;q=0"],
            &["gzip;q=0.0"],
            &["gzip;q=0.000"],
            &["gzip; q=0, *"],
            &["*;q=0"],
            &["gzip;q=nope"],
            &["gzip;q=-1"],
            &["gzip;q=2"],
            &["br", "gzip;q=0"],
        ] {
            assert!(!takes(lines), "{lines:?}");
        }
        // Another header that only looks like it says nothing.
        assert!(!accepts_gzip(&parse_head(b"GET / HTTP/1.1\r\nx-accept-encoding: gzip\r\nte: gzip\r\n\r\n").unwrap()));
        assert!(accepts_gzip(&parse_head(b"GET / HTTP/1.1\r\nAccept-Encoding: deflate\r\nACCEPT-ENCODING: gzip\r\n\r\n").unwrap()));
    }

    #[test]
    fn brotli_is_taken_only_where_accept_encoding_names_br_above_zero_and_no_lower_than_gzip() {
        let takes = |lines: &[&str]| accepts_brotli(&parse_head(with_encoding("GET", "/", lines).as_bytes()).unwrap());
        for lines in [
            &["br"][..],
            &["gzip, deflate, br, zstd"],
            &["BR;q=0.8"],
            &["br ; Q=1, gzip"],
            &["gzip;q=0.5, br;q=0.6"],
            &["gzip;q=0", "br"],
            &["br;q=0.1"],
            &["br", "gzip"],
            &["br;q=1.0, *;q=0.1"],
            &["*;q=0.5, br"],
        ] {
            assert!(takes(lines), "{lines:?}");
        }
        for lines in [
            &[][..],
            &[""],
            &["*"],
            &["gzip"],
            &["identity"],
            &["brotli"],
            &["xbr, gzip"],
            &["br;q=0"],
            &["br;q=0.000, gzip"],
            &["br;q=nope"],
            &["br;q=2"],
            &["br;q=0.5, gzip"],
            &["gzip;q=0.9", "br;q=0.8"],
            &["*;q=1, br;q=0.5"],
        ] {
            assert!(!takes(lines), "{lines:?}");
        }
        assert!(!accepts_brotli(&parse_head(b"GET / HTTP/1.1\r\nx-accept-encoding: br\r\nte: br\r\n\r\n").unwrap()));
        assert!(accepts_brotli(&parse_head(b"GET / HTTP/1.1\r\nAccept-Encoding: deflate\r\nACCEPT-ENCODING: br\r\n\r\n").unwrap()));
    }

    #[tokio::test]
    async fn a_hashed_asset_the_build_brotlid_is_sent_as_that_to_a_browser_that_asks_for_br() {
        let (dir, front) = app_front("brotli");
        let raw = script(2000);
        // Not real brotli: the hub never decodes it, it sends the build's bytes as they are.
        let br: Vec<u8> = b"\x1b brotli of app.js, as the build wrote it".to_vec();
        std::fs::write(dir.join("assets/app-AbCd.js"), &raw).unwrap();
        std::fs::write(dir.join("assets/app-AbCd.js.br"), &br).unwrap();
        for encodings in [&["br"][..], &["gzip, deflate, br, zstd"], &["deflate", "br;q=0.9", "gzip;q=0.5"]] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/app-AbCd.js", encodings)).await;
            assert!(head.starts_with("http/1.1 200 "), "{encodings:?}: {head}");
            assert!(has(&head, "content-encoding: br") && has(&head, "vary: accept-encoding"), "{encodings:?}: {head}");
            assert_eq!(head.split("\r\n").filter(|l| l.starts_with("content-encoding:")).count(), 1, "{head}");
            assert_eq!(body, br, "{encodings:?}: the build's bytes");
            assert_eq!(value(&head, "content-length"), Some(br.len().to_string().as_str()), "{head}");
            for line in ["content-type: text/javascript; charset=utf-8", "cache-control: public, max-age=31536000, immutable", "referrer-policy: no-referrer", "x-content-type-options: nosniff"] {
                assert!(has(&head, line), "{line}: {head}");
            }
        }
        // HEAD: brotli's length and headers, no body.
        let (head, body) = asked_bytes(&front, &with_encoding("HEAD", "/assets/app-AbCd.js", &["br"])).await;
        assert!(body.is_empty() && has(&head, "content-encoding: br") && value(&head, "content-length") == Some(br.len().to_string().as_str()), "{head}");
        // No brotli asked for, or gzip asked for more gladly: gzip, as before; neither: the bytes as they are.
        for encodings in [&["gzip"][..], &["br;q=0, gzip"], &["br;q=0.4, gzip;q=0.9"], &["*"]] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/app-AbCd.js", encodings)).await;
            assert!(has(&head, "content-encoding: gzip") && has(&head, "vary: accept-encoding"), "{encodings:?}: {head}");
            assert_eq!(gunzip(&body), raw, "{encodings:?}");
        }
        for encodings in [&[][..], &["identity"], &["br;q=0"]] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/app-AbCd.js", encodings)).await;
            assert!(value(&head, "content-encoding").is_none() && has(&head, "vary: accept-encoding"), "{encodings:?}: {head}");
            assert_eq!(body, raw, "{encodings:?}");
        }
        // The `.br` asked for by name is a file like any other: its bytes, no coding said.
        let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/app-AbCd.js.br", &["br"])).await;
        assert!(head.starts_with("http/1.1 200 ") && value(&head, "content-encoding").is_none() && body == br, "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn brotli_only_for_a_hashed_asset_with_a_plain_file_beside_it_and_gzip_otherwise() {
        let (dir, front) = app_front("brotli-not");
        let raw = script(2000);
        // No `.br` beside it: gzip, however gladly brotli is asked for.
        std::fs::write(dir.join("assets/plain-AbCd.js"), &raw).unwrap();
        let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/plain-AbCd.js", &["br, gzip"])).await;
        assert!(has(&head, "content-encoding: gzip") && gunzip(&body) == raw, "{head}");
        // The page is never hashed: never brotli, even with a `.br` beside it (it changes under its name).
        let page = format!("<!doctype html><html><body>{}</body></html>", "<i></i>".repeat(200));
        std::fs::write(dir.join("index.html"), &page).unwrap();
        std::fs::write(dir.join("index.html.br"), b"stale").unwrap();
        for path in ["/", "/index.html", "/projects/p1"] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", path, &["br, gzip"])).await;
            assert!(has(&head, "content-encoding: gzip") && gunzip(&body) == page.as_bytes(), "{path}: {head}");
        }
        // An empty `.br`, a folder by that name, or a link: not taken, gzip instead.
        std::fs::write(dir.join("assets/empty-AbCd.js"), &raw).unwrap();
        std::fs::write(dir.join("assets/empty-AbCd.js.br"), b"").unwrap();
        std::fs::write(dir.join("assets/dir-AbCd.js"), &raw).unwrap();
        std::fs::create_dir_all(dir.join("assets/dir-AbCd.js.br")).unwrap();
        let outside = std::env::temp_dir().join(format!("pill-front-brotli-outside-{}", std::process::id()));
        std::fs::write(&outside, b"from outside the app").unwrap();
        std::fs::write(dir.join("assets/link-AbCd.js"), &raw).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, dir.join("assets/link-AbCd.js.br")).unwrap();
        for name in ["empty-AbCd.js", "dir-AbCd.js", "link-AbCd.js"] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", &format!("/assets/{name}"), &["br"])).await;
            assert!(head.starts_with("http/1.1 200 ") && value(&head, "content-encoding").is_none(), "{name}: {head}");
            assert_eq!(body, raw, "{name}: br alone asked, no gzip: as it is");
            let (head, body) = asked_bytes(&front, &with_encoding("GET", &format!("/assets/{name}"), &["br, gzip"])).await;
            assert!(has(&head, "content-encoding: gzip") && gunzip(&body) == raw, "{name}: {head}");
        }
        // Not a type worth compressing: as it is, a `.br` beside it or not.
        let font: Vec<u8> = std::iter::repeat_n(b"aaaaaaaa".as_slice(), 512).flatten().copied().collect();
        std::fs::write(dir.join("assets/f-AbCd.woff2"), &font).unwrap();
        std::fs::write(dir.join("assets/f-AbCd.woff2.br"), b"never").unwrap();
        let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/f-AbCd.woff2", &["br"])).await;
        assert!(value(&head, "content-encoding").is_none() && value(&head, "vary").is_none() && body == font, "{head}");
        let _ = std::fs::remove_file(&outside);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_raw_font_is_font_ttf_and_gzipped_and_a_woff2_is_neither() {
        assert_eq!(kind_of(Path::new("assets/ArimoCF-Regular-AbCd.ttf")), "font/ttf");
        assert_eq!(kind_of(Path::new("assets/Carlito-Regular-AbCd.woff2")), "font/woff2");
        assert!(gzips("font/ttf") && gzips("FONT/TTF"));
        assert!(!gzips("font/woff2"));
    }

    #[test]
    fn a_licence_text_is_plain_utf8_text() {
        assert_eq!(kind_of(Path::new("licenses/OFL-Carlito.txt")), "text/plain; charset=utf-8");
        assert!(gzips(kind_of(Path::new("licenses/OFL-Carlito.txt"))));
    }

    #[tokio::test]
    async fn a_licence_text_the_build_ships_opens_inline_as_utf8_text() {
        let (dir, front) = app_front("txt");
        std::fs::create_dir_all(dir.join("licenses")).unwrap();
        // Long enough to be gzipped when asked for (over GZIP_LEAST), with a byte past ASCII.
        let text = format!("Copyright 2013 The Carlito Project Authors \u{a9}\n{}", "SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007\n".repeat(40)).into_bytes();
        std::fs::write(dir.join("licenses/OFL-Carlito.txt"), &text).unwrap();
        let path = "/licenses/OFL-Carlito.txt";
        let says_text = |head: &str| {
            for line in ["content-type: text/plain; charset=utf-8", "x-content-type-options: nosniff", "cache-control: no-store, no-cache, must-revalidate", "vary: accept-encoding"] {
                assert!(has(head, line), "{line}: {head}");
            }
            assert!(value(head, "content-disposition").is_none(), "{head}");
        };
        let (head, body) = asked_bytes(&front, &with_encoding("GET", path, &[])).await;
        assert!(head.starts_with("http/1.1 200 ") && value(&head, "content-encoding").is_none(), "{head}");
        says_text(&head);
        assert_eq!(body, text);
        let (head, body) = asked_bytes(&front, &with_encoding("GET", path, &["gzip"])).await;
        assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-encoding: gzip"), "{head}");
        says_text(&head);
        assert_eq!(gunzip(&body), text, "byte for byte");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_text_wasm_and_raw_fonts_are_gzipped() {
        for name in ["a.html", "a.js", "a.mjs", "a.css", "a.txt", "a.svg", "a.json", "a.map", "site.webmanifest", "a.wasm", "a.ttf"] {
            assert!(gzips(kind_of(Path::new(name))), "{name}");
        }
        for name in ["a.woff2", "a.png", "a.jpg", "a.jpeg", "a.webp", "a.ico", "a.glb", "a.bin", "noext"] {
            assert!(!gzips(kind_of(Path::new(name))), "{name}");
        }
    }

    #[tokio::test]
    async fn a_script_is_sent_gzipped_to_a_browser_that_takes_gzip_and_as_it_is_otherwise() {
        let (dir, front) = app_front("script");
        let raw = script(2000);
        std::fs::write(dir.join("assets/app.js"), &raw).unwrap();
        for encodings in [&["gzip"][..], &["br, gzip, deflate"], &["deflate", "gzip;q=0.5"]] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/app.js", encodings)).await;
            assert!(head.starts_with("http/1.1 200 "), "{head}");
            assert!(has(&head, "content-encoding: gzip") && has(&head, "vary: accept-encoding"), "{head}");
            assert!(body.len() < raw.len() / 2, "{} of {}", body.len(), raw.len());
            assert_eq!(value(&head, "content-length"), Some(body.len().to_string().as_str()), "{head}");
            assert_eq!(gunzip(&body), raw);
            // Every header it said before, still said.
            for line in ["content-type: text/javascript; charset=utf-8", "cache-control: public, max-age=31536000, immutable", "referrer-policy: no-referrer", "x-content-type-options: nosniff", "x-frame-options: sameorigin", "content-security-policy: frame-ancestors 'self'"] {
                assert!(has(&head, line), "{line}: {head}");
            }
        }
        // No gzip taken: the bytes as they are, still saying it varies.
        for encodings in [&[][..], &["gzip;q=0"], &["gzip;q=0.000, br"], &["identity"], &["notgzip"]] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/app.js", encodings)).await;
            assert!(head.starts_with("http/1.1 200 ") && has(&head, "vary: accept-encoding"), "{encodings:?}: {head}");
            assert!(value(&head, "content-encoding").is_none(), "{encodings:?}: {head}");
            assert_eq!(body, raw, "{encodings:?}");
            assert_eq!(value(&head, "content-length"), Some(raw.len().to_string().as_str()), "{head}");
        }
        // HEAD: the gzipped length and headers, and no body.
        let (got, gzipped) = asked_bytes(&front, &with_encoding("GET", "/assets/app.js", &["gzip"])).await;
        let (head, body) = asked_bytes(&front, &with_encoding("HEAD", "/assets/app.js", &["gzip"])).await;
        assert!(head.starts_with("http/1.1 200 ") && body.is_empty(), "{head}");
        assert!(has(&head, "content-encoding: gzip") && has(&head, "vary: accept-encoding"), "{head}");
        assert_eq!(value(&head, "content-length"), Some(gzipped.len().to_string().as_str()), "{head} / {got}");
        let (head, body) = asked_bytes(&front, &with_encoding("HEAD", "/assets/app.js", &[])).await;
        assert!(body.is_empty() && value(&head, "content-encoding").is_none() && value(&head, "content-length") == Some(raw.len().to_string().as_str()), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_apps_page_is_gzipped_too_and_keeps_its_policy_and_never_stored() {
        let (dir, front) = app_front("page");
        let page = format!("<!doctype html><html><head><title>pill.dev</title></head><body><div id=\"root\">{}</div></body></html>", "<i></i>".repeat(200));
        std::fs::write(dir.join("index.html"), &page).unwrap();
        for path in ["/", "/projects/p1"] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", path, &["gzip, deflate, br"])).await;
            assert!(has(&head, "content-encoding: gzip") && has(&head, "vary: accept-encoding"), "{head}");
            assert_eq!(value(&head, "content-security-policy"), Some(APP_CSP.to_ascii_lowercase().as_str()), "{head}");
            assert!(has(&head, "cache-control: no-store, no-cache, must-revalidate") && has(&head, "pragma: no-cache"), "{head}");
            assert_eq!(gunzip(&body), page.as_bytes());
        }
        // A page is not kept: only the hashed assets are.
        assert_eq!(front.gzipped.held(), (0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn fonts_pictures_and_tiny_files_are_sent_as_they_are() {
        let (dir, front) = app_front("binary");
        let bytes: Vec<u8> = std::iter::repeat_n(b"aaaaaaaa".as_slice(), 512).flatten().copied().collect();
        for name in ["assets/f.woff2", "assets/p.png", "icon.ico", "assets/m.glb"] {
            std::fs::write(dir.join(name), &bytes).unwrap();
            let (head, body) = asked_bytes(&front, &with_encoding("GET", &format!("/{name}"), &["gzip"])).await;
            assert!(head.starts_with("http/1.1 200 "), "{name}: {head}");
            assert!(value(&head, "content-encoding").is_none() && value(&head, "vary").is_none(), "{name}: {head}");
            assert_eq!(body, bytes, "{name}");
        }
        // Under GZIP_LEAST: as it is, but it still varies.
        std::fs::write(dir.join("assets/tiny.js"), "export {}").unwrap();
        let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/tiny.js", &["gzip"])).await;
        assert!(value(&head, "content-encoding").is_none() && has(&head, "vary: accept-encoding") && body == b"export {}", "{head}");
        // Bytes gzip cannot shrink: as they are.
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let noise: Vec<u8> = (0..4096)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 32) as u8
            })
            .collect();
        std::fs::write(dir.join("assets/noise.js"), &noise).unwrap();
        for _ in 0..2 {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/noise.js", &["gzip"])).await;
            assert!(value(&head, "content-encoding").is_none() && has(&head, "vary: accept-encoding") && body == noise, "{head}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_hashed_raw_font_is_gzipped_or_sent_as_the_builds_brotli_and_its_bytes_come_back_whole() {
        let (dir, front) = app_front("ttf");
        // A TrueType font's shape: its version tag, then tables that compress well.
        let mut font = b"\x00\x01\x00\x00\x00\x10\x01\x00".to_vec();
        font.extend((0..8000u32).flat_map(|i| [(i % 7) as u8, 0, (i % 13) as u8, 0x20]));
        // Not real brotli: the hub sends the build's bytes as they are.
        let br: Vec<u8> = b"\x1b brotli of ArimoCF-Regular.ttf, as the build wrote it".to_vec();
        std::fs::write(dir.join("assets/ArimoCF-Regular-abc.ttf"), &font).unwrap();
        std::fs::write(dir.join("assets/ArimoCF-Regular-abc.ttf.br"), &br).unwrap();
        let path = "/assets/ArimoCF-Regular-abc.ttf";
        let says_font = |head: &str| {
            for line in ["content-type: font/ttf", "vary: accept-encoding", "cache-control: public, max-age=31536000, immutable", "x-content-type-options: nosniff"] {
                assert!(has(head, line), "{line}: {head}");
            }
        };
        // gzip asked for (twice: the second from the kept copy): gzipped, the same bytes back.
        for encodings in [&["gzip"][..], &["gzip"], &["br;q=0.5, gzip"]] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", path, encodings)).await;
            assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-encoding: gzip"), "{encodings:?}: {head}");
            says_font(&head);
            assert!(body.len() < font.len() / 2, "{} of {}", body.len(), font.len());
            assert_eq!(gunzip(&body), font, "{encodings:?}: byte for byte");
        }
        // br asked for, with the build's `.ttf.br` beside it: that, as it is.
        for encodings in [&["br"][..], &["gzip, deflate, br, zstd"]] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", path, encodings)).await;
            assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-encoding: br"), "{encodings:?}: {head}");
            says_font(&head);
            assert_eq!(body, br, "{encodings:?}");
            assert_eq!(value(&head, "content-length"), Some(br.len().to_string().as_str()), "{head}");
        }
        let (head, body) = asked_bytes(&front, &with_encoding("HEAD", path, &["br"])).await;
        assert!(body.is_empty() && has(&head, "content-encoding: br") && value(&head, "content-length") == Some(br.len().to_string().as_str()), "{head}");
        // Neither taken: the font as it is, still saying it varies.
        for encodings in [&[][..], &["identity"], &["br;q=0, gzip;q=0"]] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", path, encodings)).await;
            assert!(head.starts_with("http/1.1 200 ") && value(&head, "content-encoding").is_none(), "{encodings:?}: {head}");
            says_font(&head);
            assert_eq!(body, font, "{encodings:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_hashed_asset_is_gzipped_once_and_again_only_when_it_changes_on_disk() {
        let (dir, front) = app_front("cache");
        let file = dir.join("assets/index-AbCd.js");
        let first = script(3000);
        std::fs::write(&file, &first).unwrap();
        let fetch = || async { asked_bytes(&front, &with_encoding("GET", "/assets/index-AbCd.js", &["gzip"])).await.1 };
        let sent = fetch().await;
        assert_eq!(gunzip(&sent), first);
        assert_eq!(front.gzipped.held(), (1, sent.len()));
        // Kept: other bytes of the same length and time on disk are not read
        // again (a hashed name never holds other bytes).
        let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
        let same_size: Vec<u8> = first.iter().map(|b| if *b == b'1' { b'2' } else { *b }).collect();
        assert_eq!(same_size.len(), first.len());
        std::fs::write(&file, &same_size).unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
        assert_eq!(fetch().await, sent, "the kept gzip, not gzipped again");
        // Its time changed: gzipped again.
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(modified + Duration::from_secs(5)).unwrap();
        assert_eq!(gunzip(&fetch().await), same_size);
        // Its length changed: gzipped again.
        let longer = script(3100);
        std::fs::write(&file, &longer).unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(modified + Duration::from_secs(5)).unwrap();
        let sent = fetch().await;
        assert_eq!(gunzip(&sent), longer);
        assert_eq!(front.gzipped.held(), (1, sent.len()), "one entry for the file, its old bytes let go");
        // HEAD reads the kept one.
        let (head, body) = asked_bytes(&front, &with_encoding("HEAD", "/assets/index-AbCd.js", &["gzip"])).await;
        assert!(body.is_empty() && value(&head, "content-length") == Some(sent.len().to_string().as_str()), "{head}");
        // A browser that takes no gzip is never sent the kept bytes.
        let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/index-AbCd.js", &[])).await;
        assert!(value(&head, "content-encoding").is_none() && body == longer, "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Nothing is kept once it goes unused for a while, not even the map's
    /// room; what is used meanwhile stays, and it fills again after. A
    /// machine that stalls for as long as the wait lets it go rightly: that
    /// is told by the time between two uses, and the round is run again.
    #[tokio::test]
    async fn the_gzip_cache_lets_everything_go_once_idle() {
        let idle = Duration::from_millis(400);
        let cache = GzipCache::default();
        let stamp = Stamp { len: 1, modified: SystemTime::UNIX_EPOCH };
        // Whether it is all kept past the first wait, though its task woke,
        // while in use: false where the machine stalled for the whole wait.
        let kept_in_use = async |round: usize| {
            let mut used = Instant::now();
            for i in 0..100 {
                cache.put(PathBuf::from(format!("/a/{i}")), stamp, Some(Arc::new(vec![0; 10])));
                cache.let_go_idle(idle);
            }
            let until = Instant::now() + idle * 2;
            loop {
                let (now, held) = (Instant::now(), cache.held());
                let found = cache.get(Path::new("/a/0"), stamp).is_some();
                if used.elapsed() >= idle {
                    return false;
                }
                assert!(found && held == (100, 1000), "round {round}: {held:?} kept, used {:?} ago", used.elapsed());
                if now >= until {
                    return true;
                }
                used = now;
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        for round in 0..2 {
            let mut tries = 0;
            while !kept_in_use(round).await {
                tries += 1;
                assert!(tries < 50, "round {round}: the machine stalled for {idle:?} each time");
            }
            let end = Instant::now() + Duration::from_secs(60);
            while cache.held() != (0, 0) {
                assert!(Instant::now() < end, "round {round}: {:?} still kept", cache.held());
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let kept = cache.kept.lock().unwrap();
            assert!(kept.files.capacity() == 0 && !kept.watched, "round {round}");
        }
        // The task holds no cache that is gone.
        cache.put(PathBuf::from("/a/last"), stamp, None);
        cache.let_go_idle(idle);
        let gone = Arc::downgrade(&cache.kept);
        drop(cache);
        assert!(gone.upgrade().is_none());
    }

    #[test]
    fn the_gzip_cache_keeps_at_most_its_files_and_bytes_letting_the_least_used_go() {
        let cache = GzipCache::default();
        let stamp = Stamp { len: 1, modified: SystemTime::UNIX_EPOCH };
        for i in 0..GZIP_KEPT_FILES + 5 {
            cache.put(PathBuf::from(format!("/a/{i}")), stamp, Some(Arc::new(vec![0; 10])));
            // The first stays in use, so it is never the one let go.
            assert!(cache.get(Path::new("/a/0"), stamp).is_some(), "{i}");
        }
        assert_eq!(cache.held(), (GZIP_KEPT_FILES, GZIP_KEPT_FILES * 10));
        assert!(cache.get(Path::new("/a/1"), stamp).is_none() && cache.get(Path::new("/a/0"), stamp).is_some());
        assert!(cache.get(Path::new("/a/0"), Stamp { len: 2, ..stamp }).is_none(), "another length is another file");
        // Bytes: three of 3 MiB do not fit in 8.
        let cache = GzipCache::default();
        for i in 0..3 {
            cache.put(PathBuf::from(format!("/b/{i}")), stamp, Some(Arc::new(vec![0; 3 << 20])));
        }
        assert_eq!(cache.held(), (2, 6 << 20));
        assert!(cache.get(Path::new("/b/0"), stamp).is_none());
        // One larger than all of it is never kept; one that gzip made no
        // smaller is kept as such, at no cost.
        cache.put(PathBuf::from("/b/huge"), stamp, Some(Arc::new(vec![0; GZIP_KEPT_BYTES + 1])));
        cache.put(PathBuf::from("/b/flat"), stamp, None);
        assert!(cache.get(Path::new("/b/huge"), stamp).is_none());
        assert!(matches!(cache.get(Path::new("/b/flat"), stamp), Some(None)));
        assert_eq!(cache.held(), (3, 6 << 20));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_large_body_is_gzipped_on_the_blocking_pool_and_still_whole() {
        let raw = Arc::new(script(40_000));
        assert!(raw.len() > GZIP_ON_POOL_OVER);
        let gzipped = gzip_off_thread(raw.clone(), 4).await.unwrap().unwrap();
        assert_eq!(gunzip(&gzipped), *raw);
        let small = Arc::new(script(100));
        assert_eq!(gunzip(&gzip_off_thread(small.clone(), 4).await.unwrap().unwrap()), *small);
    }

    #[tokio::test]
    async fn an_asset_is_known_by_where_it_is_on_disk_not_by_how_its_path_is_written() {
        let (dir, front) = app_front("resolved");
        let file = dir.join("assets/app.js");
        let first = script(2000);
        std::fs::write(&file, &first).unwrap();
        let served = &front;
        let fetch = move |path: &'static str| async move { asked_bytes(served, &with_encoding("GET", path, &["gzip"])).await };
        let (head, sent) = fetch("/assets/app.js").await;
        assert!(has(&head, "cache-control: public, max-age=31536000, immutable") && has(&head, "content-encoding: gzip"), "{head}");
        assert_eq!(front.gzipped.held(), (1, sent.len()));
        // Other bytes of the same length and time on disk: a request that
        // reaches the kept entry is sent the kept gzip, not gzipped again.
        let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
        let other: Vec<u8> = first.iter().map(|b| if *b == b'1' { b'2' } else { *b }).collect();
        std::fs::write(&file, &other).unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
        for path in ["//assets/app.js", "/%61ssets/app.js", "/assets%2Fapp.js", "/assets//app.js", "/assets/app.js?v=2"] {
            let (head, body) = fetch(path).await;
            assert!(head.starts_with("http/1.1 200 "), "{path}: {head}");
            assert!(has(&head, "cache-control: public, max-age=31536000, immutable") && !head.contains("pragma:"), "{path}: {head}");
            assert_eq!(body, sent, "{path}: the kept gzip");
        }
        assert_eq!(front.gzipped.held(), (1, sent.len()), "one entry, however the path was written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_route_under_assets_is_the_page_and_never_kept_as_an_asset() {
        let (dir, front) = app_front("assets-route");
        let page = format!("<!doctype html><html><body>{}</body></html>", "<i></i>".repeat(200));
        std::fs::write(dir.join("index.html"), &page).unwrap();
        for path in ["/assets/foo", "/assets/", "/assets", "//assets/foo"] {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", path, &["gzip"])).await;
            assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-encoding: gzip"), "{path}: {head}");
            assert!(has(&head, "cache-control: no-store, no-cache, must-revalidate") && !head.contains("immutable"), "{path}: {head}");
            assert_eq!(value(&head, "content-security-policy"), Some(APP_CSP.to_ascii_lowercase().as_str()), "{path}: {head}");
            assert_eq!(gunzip(&body), page.as_bytes(), "{path}");
        }
        assert_eq!(front.gzipped.held(), (0, 0), "the page is never kept as a hashed asset");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_source_map_is_gzipped_when_asked_for_but_never_kept() {
        let (dir, front) = app_front("map");
        let map = serde_json::json!({ "version": 3, "sources": (0..400).map(|i| format!("src/file{i}.ts")).collect::<Vec<_>>(), "mappings": "AAAA;".repeat(2000) }).to_string();
        std::fs::write(dir.join("assets/index-AbCd.js.map"), &map).unwrap();
        for _ in 0..2 {
            let (head, body) = asked_bytes(&front, &with_encoding("GET", "/assets/index-AbCd.js.map", &["gzip"])).await;
            assert!(has(&head, "content-type: application/json") && has(&head, "content-encoding: gzip") && has(&head, "vary: accept-encoding"), "{head}");
            assert_eq!(gunzip(&body), map.as_bytes());
        }
        assert_eq!(front.gzipped.held(), (0, 0), "no source map in the cache");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_grown_too_large_to_keep_lets_go_of_its_old_entry() {
        let cache = GzipCache::default();
        let stamp = Stamp { len: 1, modified: SystemTime::UNIX_EPOCH };
        let newer = Stamp { len: 2, ..stamp };
        cache.put(PathBuf::from("/c/app.js"), stamp, Some(Arc::new(vec![0; 1024])));
        cache.put(PathBuf::from("/c/other.js"), stamp, Some(Arc::new(vec![0; 10])));
        assert_eq!(cache.held(), (2, 1034));
        cache.put(PathBuf::from("/c/app.js"), newer, Some(Arc::new(vec![0; GZIP_KEPT_BYTES + 1])));
        assert!(cache.get(Path::new("/c/app.js"), stamp).is_none() && cache.get(Path::new("/c/app.js"), newer).is_none());
        assert_eq!(cache.held(), (1, 10), "its old bytes let go, the other file kept");
    }

    #[test]
    fn the_apps_frame_src_is_its_policys_own() {
        assert!(APP_CSP.contains(APP_FRAME_SRC), "APP_FRAME_SRC is APP_CSP's own frame-src");
        assert_eq!(APP_CSP.matches("frame-src").count(), 1, "{APP_CSP}");
        assert!(says_frame_ancestors(APP_CSP));
        assert!(!APP_CSP.contains("office"));
        // A cloud browser's live view: its exact origin, never a wildcard.
        assert!(APP_FRAME_SRC.contains(" https://live.browser-use.com "), "{APP_FRAME_SRC}");
        assert!(!APP_CSP.contains("*.browser-use.com") && !APP_CSP.contains("connect.browser-use.com"), "{APP_CSP}");
        // A Run Cloud simulator's viewer: its fleet's hosts (one label under
        // `run.cloud`), never the bare domain, never another wildcard.
        assert!(APP_FRAME_SRC.contains(" https://*.run.cloud "), "{APP_FRAME_SRC}");
        // A cloud sandbox's screen: that one origin of its provider's, no other host of it.
        assert!(APP_FRAME_SRC.ends_with(&format!(" https://{};", pill_proto::SANDBOX_VIEWER_HOST)), "{APP_FRAME_SRC}");
        assert_eq!(APP_CSP.matches("instabox").count(), 1, "{APP_CSP}");
        let words: Vec<&str> = APP_FRAME_SRC.trim_end_matches(';').split_whitespace().collect();
        assert!(!words.contains(&"https://run.cloud") && !words.contains(&"https://*"), "{APP_FRAME_SRC}");
        assert_eq!(APP_CSP.matches('*').count(), 2, "the loopback media port and Run Cloud's viewers alone: {APP_CSP}");
        // The sandbox host page frames nothing.
        assert!(SANDBOX_FRAME_CSP.contains("frame-src 'none'") && !SANDBOX_FRAME_CSP.contains("run.cloud") && !SANDBOX_FRAME_CSP.contains("instabox"), "{SANDBOX_FRAME_CSP}");
    }

    /// Every answer in `bytes`, in turn: its head (lower case) and its body,
    /// by its `content-length` (none: no body). Not for answers to `HEAD`.
    fn answers_in(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut answers = Vec::new();
        let mut rest = bytes;
        while !rest.is_empty() {
            let end = rest.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or_else(|| panic!("half an answer: {}", String::from_utf8_lossy(rest)));
            let head = String::from_utf8(rest[..end].to_vec()).unwrap().to_ascii_lowercase();
            let len: usize = value(&head, "content-length").map_or(0, |len| len.parse().unwrap());
            answers.push((head, rest[end + 4..end + 4 + len].to_vec()));
            rest = &rest[end + 4 + len..];
        }
        answers
    }

    /// Every answer `front` gives to `requests`, all sent at once on one
    /// connection the client then stops writing to.
    async fn answered_all(front: &Front, requests: &str) -> Vec<(String, Vec<u8>)> {
        let (mut client, mut server) = tokio::io::duplex(1 << 20);
        client.write_all(requests.as_bytes()).await.unwrap();
        let _ = client.shutdown().await;
        front.answer(&mut server).await;
        drop(server);
        let mut all = Vec::new();
        client.read_to_end(&mut all).await.unwrap();
        answers_in(&all)
    }

    fn bare_front() -> Front {
        Front { app: None, version: "0.0.0".into(), fleet: None, ids: HubIds::default(), streams: None, gzipped: GzipCache::default(), remote_mcp_oauth: None }
    }

    fn kept_open(head: &str) -> bool {
        has(head, "connection: keep-alive") && has(head, "keep-alive: timeout=30, max=100") && !has(head, "connection: close")
    }

    fn closed(head: &str) -> bool {
        has(head, "connection: close") && !head.contains("keep-alive")
    }

    #[test]
    fn a_head_says_its_version_and_its_connection_options_in_any_case() {
        let head = parse_head(b"GET /x HTTP/1.0\r\nConnection: Keep-Alive, TE\r\nconnection: Upgrade\r\n\r\n").unwrap();
        assert_eq!(head.version, "HTTP/1.0");
        assert!(head.connection_has("keep-alive") && head.connection_has("te") && head.connection_has("UPGRADE"));
        assert!(!head.connection_has("close") && !head.connection_has("keep"));
        assert_eq!(parse_head(b"GET /x\r\n\r\n").unwrap().version, "", "no protocol named");

        let kept = |request: &str, served: usize| wants_keep_alive(&parse_head(request.as_bytes()).unwrap(), served);
        assert!(kept("GET / HTTP/1.1\r\n\r\n", 1));
        assert!(kept("HEAD /healthz HTTP/1.1\r\n\r\n", 1) && kept("OPTIONS /pill.json HTTP/1.1\r\n\r\n", 1));
        assert!(kept("GET / HTTP/1.1\r\ncontent-length: 0\r\n\r\n", 1), "a body of nothing");
        assert!(kept("GET / http/1.1\r\n\r\n", 99) && !kept("GET / HTTP/1.1\r\n\r\n", KEEP_ALIVE_MAX), "the 100th closes");
        assert!(kept("GET / HTTP/1.0\r\nconnection: keep-alive\r\n\r\n", 1));
        for request in [
            "GET / HTTP/1.1\r\nconnection: close\r\n\r\n",
            "GET / HTTP/1.1\r\nConnection: keep-alive, Close\r\n\r\n",
            "GET / HTTP/1.1\r\nconnection: keep-alive\r\nconnection: close\r\n\r\n",
            "GET / HTTP/1.0\r\n\r\n",
            "GET /\r\n\r\n",
            "GET / HTTP/1.1\r\ncontent-length: 5\r\n\r\n",
            "GET / HTTP/1.1\r\ncontent-length: 0\r\ncontent-length: 5\r\n\r\n",
            "GET / HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n",
            "POST /pill.json HTTP/1.1\r\n\r\n",
            "PUT / HTTP/1.1\r\n\r\n",
            "GET / HTTP/1.1\r\nupgrade: websocket\r\nconnection: upgrade\r\n\r\n",
        ] {
            assert!(!kept(request, 1), "{request:?}");
        }
        let ticket = "f".repeat(64);
        assert!(!kept(&format!("GET {}{ticket} HTTP/1.1\r\n\r\n", crate::file_stream::PATH_PREFIX), 1), "a file's stream");
        assert!(!kept(&format!("GET {}{ticket} HTTP/1.1\r\n\r\n", crate::file_stream::UPLOAD_PREFIX), 1), "an upload");
    }

    #[tokio::test]
    async fn a_head_is_read_through_its_blank_line_and_not_a_byte_past_it() {
        let mut stream = BufReader::with_capacity(7, &b"GET /a HTTP/1.1\r\nhost: hub\r\n\r\nBODY"[..]);
        let head = read_head(&mut stream).await.unwrap();
        assert_eq!((head.path.as_str(), head.header("host")), ("/a", Some("hub")));
        let mut rest = String::new();
        stream.read_to_string(&mut rest).await.unwrap();
        assert_eq!(rest, "BODY", "the body is left for whoever reads it");
        let long = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(HEAD_MOST));
        assert!(read_head(&mut BufReader::new(long.as_bytes())).await.is_none(), "too long");
        assert!(read_head(&mut BufReader::new(&b"GET / HTTP/1.1\r\n"[..])).await.is_none(), "ended first");
    }

    #[tokio::test]
    async fn http_1_1_is_kept_open_unless_it_says_close_and_http_1_0_only_when_it_says_keep_alive() {
        let front = bare_front();
        let next = "GET /pill.json HTTP/1.1\r\nhost: hub\r\n\r\n";
        for (first, kept) in [
            ("GET /pill.json HTTP/1.1\r\nhost: hub\r\n\r\n", true),
            ("GET /pill.json HTTP/1.0\r\nconnection: Keep-Alive\r\n\r\n", true),
            ("GET /pill.json HTTP/1.1\r\nconnection: close\r\n\r\n", false),
            ("GET /pill.json HTTP/1.1\r\nConnection: keep-alive, CLOSE\r\n\r\n", false),
            ("GET /pill.json HTTP/1.0\r\n\r\n", false),
        ] {
            let answers = answered_all(&front, &format!("{first}{next}")).await;
            let heads: Vec<_> = answers.iter().map(|(head, _)| head.as_str()).collect();
            assert!(answers.iter().all(|(head, body)| head.starts_with("http/1.1 200 ") && body == &front.ids.pill_json()), "{first:?}: {heads:?}");
            if kept {
                assert_eq!(answers.len(), 2, "{first:?}: {heads:?}");
                assert!(heads.iter().all(|head| kept_open(head)), "{first:?}: {heads:?}");
            } else {
                assert_eq!(answers.len(), 1, "{first:?}: answered once, then closed: {heads:?}");
                assert!(closed(heads[0]), "{first:?}: {heads:?}");
            }
        }
    }

    #[tokio::test]
    async fn bytes_after_a_head_with_a_body_are_never_read_as_a_request_of_their_own() {
        let front = bare_front();
        let smuggled = "GET /healthz HTTP/1.1\r\nhost: hub\r\n\r\n";
        for (request, status) in [
            (format!("POST /pill.json HTTP/1.1\r\ncontent-length: {}\r\n\r\n{smuggled}", smuggled.len()), 405),
            (format!("GET /pill.json HTTP/1.1\r\ncontent-length: 5\r\n\r\nhello{smuggled}"), 200),
            (format!("GET /pill.json HTTP/1.1\r\ntransfer-encoding: chunked\r\n\r\n0\r\n\r\n{smuggled}"), 200),
            (format!("GET /files/stream/{} HTTP/1.1\r\n\r\n{smuggled}", "f".repeat(64)), 404),
        ] {
            let answers = answered_all(&front, &request).await;
            assert_eq!(answers.len(), 1, "{request:?}: {answers:?}");
            assert!(answers[0].0.starts_with(&format!("http/1.1 {status} ")) && closed(&answers[0].0), "{request:?}: {}", answers[0].0);
        }
        // A body of nothing leaves nothing unread: the next is answered.
        let answers = answered_all(&front, &format!("GET /pill.json HTTP/1.1\r\ncontent-length: 0\r\n\r\n{smuggled}")).await;
        assert_eq!(answers.len(), 2, "{answers:?}");
        assert!(kept_open(&answers[0].0), "{}", answers[0].0);
    }

    #[tokio::test]
    async fn a_websocket_handshake_on_a_connection_kept_open_is_refused_and_it_is_closed() {
        let front = bare_front();
        let answers = answered_all(&front, "GET /pill.json HTTP/1.1\r\n\r\nGET / HTTP/1.1\r\nupgrade: websocket\r\nconnection: Upgrade\r\n\r\nGET /pill.json HTTP/1.1\r\n\r\n").await;
        assert_eq!(answers.len(), 2, "{answers:?}");
        assert!(kept_open(&answers[0].0), "{}", answers[0].0);
        let refused = &answers[1].0;
        assert!(refused.starts_with("http/1.1 426 upgrade required") && has(refused, "upgrade: websocket"), "{refused}");
        assert!(has(refused, "connection: upgrade, close") && !refused.contains("keep-alive"), "{refused}");
    }

    #[test]
    fn what_a_kept_open_answer_says_matches_how_long_and_how_many() {
        assert_eq!(KEEP_ALIVE_SAID, format!("timeout={}, max={KEEP_ALIVE_MAX}", KEEP_ALIVE_IDLE.as_secs()));
        assert_eq!(KEEP_ALIVE_IDLE.subsec_nanos(), 0, "said in whole seconds");
    }

    #[tokio::test]
    async fn a_connection_answers_a_hundred_requests_and_the_hundredth_says_close() {
        let front = bare_front();
        let answers = answered_all(&front, &"GET /pill.json HTTP/1.1\r\n\r\n".repeat(KEEP_ALIVE_MAX + 5)).await;
        assert_eq!(answers.len(), KEEP_ALIVE_MAX);
        assert!(answers[..KEEP_ALIVE_MAX - 1].iter().all(|(head, _)| kept_open(head)));
        assert!(closed(&answers[KEEP_ALIVE_MAX - 1].0), "{}", answers[KEEP_ALIVE_MAX - 1].0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_kept_open_ends_once_idle_and_a_head_too_slow_ends_it_sooner() {
        let front = bare_front();
        let (mut client, mut server) = tokio::io::duplex(1 << 16);
        client.write_all(b"GET /pill.json HTTP/1.1\r\n\r\n").await.unwrap();
        let started = tokio::time::Instant::now();
        front.answer(&mut server).await;
        assert!(started.elapsed() >= KEEP_ALIVE_IDLE && started.elapsed() < KEEP_ALIVE_IDLE + HEAD_WITHIN, "{:?}", started.elapsed());
        drop(server);
        let mut all = Vec::new();
        client.read_to_end(&mut all).await.unwrap();
        let answers = answers_in(&all);
        assert!(answers.len() == 1 && kept_open(&answers[0].0), "{answers:?}");

        // A second head begun and never finished: given HEAD_WITHIN, not the idle wait again.
        let (mut client, mut server) = tokio::io::duplex(1 << 16);
        client.write_all(b"GET /pill.json HTTP/1.1\r\n\r\nGET /pill.json HTTP/1.1\r\nhost:").await.unwrap();
        let started = tokio::time::Instant::now();
        front.answer(&mut server).await;
        assert!(started.elapsed() >= HEAD_WITHIN && started.elapsed() < KEEP_ALIVE_IDLE, "{:?}", started.elapsed());
        drop(server);
        let mut all = Vec::new();
        client.read_to_end(&mut all).await.unwrap();
        assert_eq!(answers_in(&all).len(), 1);
    }

    /// One answer read off `stream`: its head (lower case) and its body, by
    /// its `content-length`, none when `head_only`.
    async fn answer_on<R: AsyncBufRead + Unpin>(stream: &mut R, head_only: bool) -> (String, Vec<u8>) {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            assert!(stream.read_until(b'\n', &mut head).await.unwrap() > 0, "closed inside a head: {}", String::from_utf8_lossy(&head));
        }
        let head = String::from_utf8(head).unwrap().trim_end().to_ascii_lowercase();
        let len: usize = value(&head, "content-length").unwrap().parse().unwrap();
        let mut body = vec![0; if head_only { 0 } else { len }];
        stream.read_exact(&mut body).await.unwrap();
        (head, body)
    }

    /// An app with a hashed script of over 320 KB, and the build's brotli of
    /// it beside it, as large.
    fn big_app(name: &str) -> (PathBuf, Front, Vec<u8>, Vec<u8>) {
        let (dir, front) = app_front(name);
        let raw = script(10_000);
        // Not real brotli (the hub sends the build's bytes as they are), and
        // as large as the assets the preview proxy cut short.
        let br: Vec<u8> = (0..330_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        assert!(raw.len() >= 320 * 1024 && br.len() >= 320 * 1024, "{}", raw.len());
        std::fs::write(dir.join("assets/big-AbCd.js"), &raw).unwrap();
        std::fs::write(dir.join("assets/big-AbCd.js.br"), &br).unwrap();
        (dir, front, raw, br)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn one_connection_answers_a_page_large_assets_health_and_pill_json_in_turn_and_whole() {
        let (dir, front, raw, br) = big_app("kept-open");
        let pill_json = front.ids.pill_json();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let asking = tokio::spawn(async move {
            let mut stream = BufReader::new(TcpStream::connect(at).await.unwrap());
            let mut said = Vec::new();
            for (request, head_only) in [
                ("GET / HTTP/1.1\r\nhost: hub\r\n\r\n", false),
                ("GET /assets/big-AbCd.js HTTP/1.1\r\nhost: hub\r\naccept-encoding: gzip, deflate, br\r\n\r\n", false),
                ("GET /assets/big-AbCd.js HTTP/1.1\r\nhost: hub\r\n\r\n", false),
                ("HEAD /healthz HTTP/1.1\r\nhost: hub\r\n\r\n", true),
                ("GET /pill.json HTTP/1.1\r\nhost: hub\r\n\r\n", false),
                ("GET /assets/big-AbCd.js HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n", false),
            ] {
                stream.get_mut().write_all(request.as_bytes()).await.unwrap();
                said.push(answer_on(&mut stream, head_only).await);
            }
            let mut after = Vec::new();
            stream.read_to_end(&mut after).await.unwrap();
            (said, after)
        });
        // One connection, accepted once, answers every request.
        let (served, _) = listener.accept().await.unwrap();
        front.serve(served, None).await;
        let (said, after) = asking.await.unwrap();
        assert!(after.is_empty(), "closed after the last answer, nothing more");
        let bodies: [&[u8]; 6] = [b"<html>", &br, &raw, b"", &pill_json, &raw];
        for (at, ((head, body), want)) in said.iter().zip(bodies).enumerate() {
            assert_eq!(body.as_slice(), want, "answer {at}: {head}");
            if at == 5 {
                assert!(closed(head), "answer {at}: {head}");
            } else {
                assert!(kept_open(head), "answer {at}: {head}");
            }
        }
        assert!(has(&said[1].0, "content-encoding: br") && value(&said[1].0, "content-length") == Some(br.len().to_string().as_str()), "{}", said[1].0);
        assert!(value(&said[3].0, "content-length").is_some_and(|len| len != "0"), "HEAD says the length it would send: {}", said[3].0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_large_asset_answered_with_close_reaches_the_peer_whole_even_with_bytes_left_unread() {
        let (dir, front, raw, br) = big_app("closing");
        let front = Arc::new(front);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        for (encoding, want) in [("identity", &raw), ("br", &br)] {
            let request = format!("GET /assets/big-AbCd.js HTTP/1.1\r\nhost: hub\r\naccept-encoding: {encoding}\r\nconnection: close\r\n\r\n");
            let asking = tokio::spawn(async move {
                let mut stream = TcpStream::connect(at).await.unwrap();
                // Bytes the hub never reads: closed under them, a reset could cut the answer short.
                let mut sent = request.into_bytes();
                sent.extend(std::iter::repeat_n(b'x', 16 * 1024));
                stream.write_all(&sent).await.unwrap();
                let mut all = Vec::new();
                stream.read_to_end(&mut all).await.unwrap();
                all
            });
            let (served, _) = listener.accept().await.unwrap();
            let serving = front.clone();
            tokio::spawn(async move { serving.serve(served, None).await });
            let all = asking.await.unwrap();
            let answers = answers_in(&all);
            assert_eq!(answers.len(), 1, "{encoding}");
            assert!(closed(&answers[0].0), "{encoding}: {}", answers[0].0);
            assert_eq!(&answers[0].1, want, "{encoding}: whole, not a byte short");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
