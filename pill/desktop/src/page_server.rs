//! The app's own page while no hub runs here (`workspace`: connected to
//! another device, or choosing again): the bundled web app (`app/` in the
//! app's resources) served on loopback, on a port of its own.
//!
//! Its own port, never the hub's here: a browser keeps a page's storage by
//! its address, and signing out of another device clears what is kept at the
//! address it was signed in at. The drafts of the Pill on this computer are
//! at the hub's.
//!
//! It answers as the hub answers for the app (`crates/hub/src/front.rs`),
//! and no more: `GET` and `HEAD`, the bundled files and `index.html` for the
//! app's routes, with the same policies. It is no hub, so what a hub says of
//! itself (`/pill.json`, `/healthz`, `/whats-new.json`) is not found, never
//! a page. It refuses a path outside `app/`, and any `Host` but its own
//! address: another site's name pointed at loopback reads nothing.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The app's pages' policy: the hub's own `APP_CSP`, word for word (a test
/// holds the two together).
const APP_CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; media-src 'self' data: blob: http://127.0.0.1:*; connect-src 'self' ipc: http: https: ws: wss:; worker-src 'self' blob:; frame-src 'self' blob: https://docs.google.com/document/ https://docs.google.com/spreadsheets/ https://docs.google.com/presentation/ https://live.browser-use.com https://*.run.cloud https://dashboard.instabox.sh; manifest-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'self'";
/// The sandbox host page's (`/sandbox/frame.html`), the hub's own too.
const SANDBOX_FRAME_CSP: &str = "sandbox allow-scripts allow-forms; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'self'";
const SANDBOX_FRAME: [&str; 2] = ["sandbox", "frame.html"];
/// Its twin the Library draws a file in, in a process of its own, as the hub
/// has it (`SANDBOX_DRAW_ISOLATION`).
const SANDBOX_DRAW: [&str; 2] = ["sandbox", "draw.html"];
/// What a hub says of itself: there is none here.
const A_HUBS: [&str; 3] = ["pill.json", "healthz", "whats-new.json"];

/// The longest request head read, how long one may take to come, and how
/// many are answered at once.
const HEAD_MOST: usize = 16 * 1024;
const HEAD_FOR: Duration = Duration::from_secs(10);
const AT_ONCE: usize = 64;

/// The server, for as long as it is kept: its port is free once dropped.
#[derive(Debug)]
pub struct PageServer {
    port: u16,
    over: Arc<AtomicBool>,
}

impl PageServer {
    /// Serves `app` on `port` of loopback alone.
    pub fn start(app: &Path, port: u16) -> Result<PageServer, String> {
        let root = app.canonicalize().map_err(|e| format!("the app's pages: {e}"))?;
        if !root.join("index.html").is_file() {
            return Err("the app's pages are missing".into());
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| format!("the page's address: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let over = Arc::new(AtomicBool::new(false));
        let ended = over.clone();
        let busy = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new()
            .name("pill-page".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if ended.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(stream) = stream else {
                        // Out of descriptors, say: not asked again in a spin.
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    };
                    if busy.fetch_add(1, Ordering::SeqCst) >= AT_ONCE {
                        busy.fetch_sub(1, Ordering::SeqCst);
                        continue;
                    }
                    let (root, done) = (root.clone(), Answering(busy.clone()));
                    // One that cannot be started drops `done` and the connection.
                    let _ = std::thread::Builder::new().spawn(move || {
                        let _done = done;
                        answer(stream, &root, port);
                    });
                }
            })
            .map_err(|e| format!("the page's address: {e}"))?;
        Ok(PageServer { port, over })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for PageServer {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        // Its thread waits on the next connection: this is it.
        let _ = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)), Duration::from_secs(1));
    }
}

struct Answering(Arc<AtomicUsize>);

impl Drop for Answering {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One request read and answered, and the connection closed after it.
fn answer(mut stream: TcpStream, root: &Path, port: u16) {
    let Some(head) = read_head(&mut stream) else { return };
    let (head_only, reply) = reply(&head, root, port);
    let _ = stream.set_write_timeout(Some(HEAD_FOR));
    let _ = stream.write_all(reply.head().as_bytes());
    if !head_only {
        let _ = stream.write_all(&reply.body);
    }
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

/// A request's head, up to its empty line: None for one too long, too slow
/// or cut short.
fn read_head(stream: &mut TcpStream) -> Option<String> {
    let until = Instant::now() + HEAD_FOR;
    let mut head = Vec::new();
    let mut buf = [0u8; 2048];
    loop {
        stream.set_read_timeout(Some(until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())?)).ok()?;
        let n = stream.read(&mut buf).ok().filter(|n| *n > 0)?;
        head.extend_from_slice(&buf[..n]);
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            head.truncate(end);
            return String::from_utf8(head).ok();
        }
        if head.len() > HEAD_MOST {
            return None;
        }
    }
}

struct Reply {
    status: u16,
    kind: &'static str,
    headers: Vec<(&'static str, &'static str)>,
    body: Vec<u8>,
}

impl Reply {
    fn plain(status: u16, headers: Vec<(&'static str, &'static str)>) -> Reply {
        Reply { status, kind: "text/plain", headers, body: Vec::new() }
    }

    /// As the hub writes one: never framed by another site, never sniffed.
    fn head(&self) -> String {
        let reason = match self.status {
            200 => "OK",
            400 => "Bad Request",
            404 => "Not Found",
            405 => "Method Not Allowed",
            421 => "Misdirected Request",
            _ => "",
        };
        let mut head = format!("HTTP/1.1 {} {reason}\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\nx-content-type-options: nosniff\r\nx-frame-options: SAMEORIGIN\r\n", self.status, self.kind, self.body.len());
        if !self.headers.iter().any(|(name, _)| *name == "content-security-policy") {
            head.push_str("content-security-policy: frame-ancestors 'self'\r\n");
        }
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        head
    }
}

/// What a request's head is answered with, and whether by its head alone.
fn reply(head: &str, root: &Path, port: u16) -> (bool, Reply) {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(path), Some(version), None) = (first.next(), first.next(), first.next(), first.next()) else {
        return (false, Reply::plain(400, vec![]));
    };
    let head_only = method == "HEAD";
    if !version.starts_with("HTTP/1.") || !path.starts_with('/') {
        return (head_only, Reply::plain(400, vec![]));
    }
    let hosts: Vec<&str> = lines.filter_map(|line| line.split_once(':')).filter(|(name, _)| name.eq_ignore_ascii_case("host")).map(|(_, value)| value.trim()).collect();
    if hosts != [format!("127.0.0.1:{port}")] {
        return (head_only, Reply::plain(421, vec![]));
    }
    if method != "GET" && !head_only {
        return (false, Reply::plain(405, vec![("allow", "GET, HEAD")]));
    }
    let Some(found) = find(root, path) else { return (head_only, Reply::plain(404, vec![])) };
    let Ok(body) = std::fs::read(&found.file) else { return (head_only, Reply::plain(404, vec![])) };
    let kind = kind_of(&found.file);
    let mut headers = vec![("referrer-policy", "no-referrer")];
    if found.hashed {
        headers.push(("cache-control", "public, max-age=31536000, immutable"));
    } else {
        headers.extend([("cache-control", "no-store, no-cache, must-revalidate"), ("pragma", "no-cache")]);
    }
    if kind.starts_with("text/html") {
        headers.push(("content-security-policy", if found.sandbox_frame { SANDBOX_FRAME_CSP } else { APP_CSP }));
        if found.sandbox_frame {
            headers.push(("connection-allowlist", "()"));
        }
        if found.isolated {
            headers.push(("document-isolation-policy", "isolate-and-credentialless"));
        }
    }
    (head_only, Reply { status: 200, kind, headers, body })
}

struct Found {
    file: PathBuf,
    /// One of the build's content-hashed files, under `assets/`.
    hashed: bool,
    /// The sandbox host page, or its twin: that one alone is `isolated`.
    sandbox_frame: bool,
    isolated: bool,
}

/// The app's file for a path, as the hub finds it: `index.html` for a route
/// (no extension), None for one that is not there, leaves the folder, or is
/// a hub's to answer. `root` is canonical.
fn find(root: &Path, path: &str) -> Option<Found> {
    let decoded = percent_decode(path.split(['?', '#']).next()?)?;
    if decoded.contains(['\\', '\0', ':']) || decoded.split('/').any(|part| part.starts_with('.') && part != ".well-known") {
        return None;
    }
    let relative = decoded.split('/').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("/");
    if A_HUBS.iter().any(|name| relative.eq_ignore_ascii_case(name)) {
        return None;
    }
    let asked = root.join(&relative);
    let route = !asked.is_file() && Path::new(&relative).extension().is_none();
    // A link out of the folder is not followed out of it.
    let file = if route { root.join("index.html") } else { asked }.canonicalize().ok()?;
    let inside = file.strip_prefix(root).ok()?.to_path_buf();
    if !file.is_file() {
        return None;
    }
    // In any case: macOS and Windows find a file by a name in another one, and may give it back so.
    let parts: Vec<_> = inside.components().map(|part| part.as_os_str()).collect();
    let is = |at: usize, name: &str| parts.get(at).is_some_and(|part| part.eq_ignore_ascii_case(name));
    let page = |page: [&str; 2]| !route && parts.len() == page.len() && page.iter().enumerate().all(|(at, name)| is(at, name));
    let isolated = page(SANDBOX_DRAW);
    Some(Found { hashed: !route && is(0, "assets"), sandbox_frame: isolated || page(SANDBOX_FRAME), isolated, file })
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let digit = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
            out.push((digit(i + 1)? * 16 + digit(i + 2)?) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// As the hub says it (`front.rs`, `kind_of`), whatever case it is written in.
fn kind_of(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A stand-in for the bundled app, with a secret beside it.
    pub(crate) fn app(dir: &Path) -> PathBuf {
        let app = dir.join("app");
        for (path, text) in [("index.html", "<app>"), ("assets/x-1a2b.js", "js"), ("sandbox/frame.html", "<frame>"), ("sandbox/draw.html", "<draw>"), ("site.webmanifest", "{}"), (".hidden", "no"), ("pill.json", "no"), ("healthz", "no")] {
            let path = app.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        std::fs::write(dir.join("secret.txt"), "secret").unwrap();
        app
    }

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-page-server-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir.canonicalize().unwrap())
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sent(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut said = String::new();
        let _ = stream.read_to_string(&mut said);
        said
    }
    fn get(port: u16, path: &str) -> String {
        sent(port, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"))
    }
    fn body(said: &str) -> &str {
        said.split_once("\r\n\r\n").map_or("", |(_, body)| body)
    }

    #[test]
    fn it_serves_the_app_its_routes_and_nothing_else() {
        let dir = Scratch::new("serves");
        let server = PageServer::start(&app(&dir.0), 0).unwrap();
        let port = server.port();
        for route in ["/", "/index.html", "/?x=1", "/pair/abc", "/t/thr_1?popout=1"] {
            let said = get(port, route);
            assert!(said.starts_with("HTTP/1.1 200 ") && body(&said) == "<app>", "{route}: {said}");
            assert!(said.contains(&format!("content-security-policy: {APP_CSP}\r\n")) && said.contains("no-store") && said.contains("x-content-type-options: nosniff"), "{route}: {said}");
        }
        let asset = get(port, "/assets/x-1a2b.js");
        assert!(body(&asset) == "js" && asset.contains("immutable") && asset.contains("text/javascript"), "{asset}");
        let frame = get(port, "/sandbox/frame.html");
        assert!(frame.contains(&format!("content-security-policy: {SANDBOX_FRAME_CSP}\r\n")) && frame.contains("connection-allowlist: ()") && !frame.contains(APP_CSP) && !frame.contains("document-isolation-policy"), "{frame}");
        let draw = get(port, "/sandbox/draw.html");
        assert!(body(&draw) == "<draw>" && draw.contains(&format!("content-security-policy: {SANDBOX_FRAME_CSP}\r\n")) && draw.contains("document-isolation-policy: isolate-and-credentialless\r\n"), "{draw}");
        assert!(get(port, "/site.webmanifest").contains("application/manifest+json"));
        // Another folder's index is the app's, with no asset's year of keeping.
        assert!(get(port, "/assets/foo").contains("no-store"));
        // A hub's own words: not found, never a page, however they are written.
        for path in ["/pill.json", "/healthz", "/whats-new.json", "//pill.json", "/%70ill.json", "/healthz?x", "/HEALTHZ", "/healthz/"] {
            assert!(get(port, path).starts_with("HTTP/1.1 404 "), "{path}");
        }
        for path in ["/missing.js", "/../secret.txt", "/%2e%2e/secret.txt", "/assets/../../secret.txt", "/..%2fsecret.txt", "/..%5csecret.txt", "/.hidden", "/%00", "/%zz", "/C:/secret.txt"] {
            let said = get(port, path);
            assert!(said.starts_with("HTTP/1.1 404 ") && !said.contains("secret"), "{path}: {said}");
        }
    }

    /// As macOS and Windows find them: under names in another case.
    #[test]
    fn a_name_in_another_case_has_the_same_policy() {
        let dir = Scratch::new("case");
        let app = dir.0.join("app");
        for (path, text) in [("index.html", "<app>"), ("Assets/X-1A2B.JS", "js"), ("Sandbox/FRAME.HTML", "<frame>"), ("sandboxed/frame.html", "<other>")] {
            let path = app.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let server = PageServer::start(&app, 0).unwrap();
        let frame = get(server.port(), "/Sandbox/FRAME.HTML");
        assert!(body(&frame) == "<frame>" && frame.contains(&format!("content-security-policy: {SANDBOX_FRAME_CSP}\r\n")) && frame.contains("connection-allowlist: ()") && frame.contains("content-type: text/html"), "{frame}");
        let asset = get(server.port(), "/Assets/X-1A2B.JS");
        assert!(asset.contains("immutable") && asset.contains("text/javascript"), "{asset}");
        let other = get(server.port(), "/sandboxed/frame.html");
        assert!(other.contains(&format!("content-security-policy: {APP_CSP}\r\n")), "{other}");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_app_is_not_followed() {
        let dir = Scratch::new("link");
        let app = app(&dir.0);
        std::os::unix::fs::symlink(dir.0.join("secret.txt"), app.join("out.txt")).unwrap();
        let server = PageServer::start(&app, 0).unwrap();
        assert!(get(server.port(), "/out.txt").starts_with("HTTP/1.1 404 "));
    }

    #[test]
    fn only_reads_and_only_at_its_own_address() {
        let dir = Scratch::new("host");
        let server = PageServer::start(&app(&dir.0), 0).unwrap();
        let port = server.port();
        let head = sent(port, &format!("HEAD / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
        assert!(head.starts_with("HTTP/1.1 200 ") && head.contains("content-length: 5\r\n") && body(&head).is_empty(), "{head}");
        for method in ["POST", "PUT", "DELETE", "OPTIONS", "get"] {
            let said = sent(port, &format!("{method} / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
            assert!(said.starts_with("HTTP/1.1 405 ") && said.contains("allow: GET, HEAD"), "{method}: {said}");
        }
        for host in [format!("localhost:{port}"), "127.0.0.1".into(), "127.0.0.1:1".into(), format!("evil.example:{port}"), format!("[::1]:{port}"), String::new()] {
            let said = sent(port, &format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n"));
            assert!(said.starts_with("HTTP/1.1 421 ") && !said.contains("<app>"), "{host}: {said}");
        }
        // None, or two.
        assert!(sent(port, "GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 421 "));
        assert!(sent(port, &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nHost: evil.example\r\n\r\n")).starts_with("HTTP/1.1 421 "));
        for bad in ["GET http://evil.example/ HTTP/1.1", "GET /", "nonsense"] {
            assert!(sent(port, &format!("{bad}\r\nHost: 127.0.0.1:{port}\r\n\r\n")).starts_with("HTTP/1.1 400 "), "{bad}");
        }
    }

    #[test]
    fn it_listens_on_loopback_and_its_port_is_free_once_dropped() {
        let dir = Scratch::new("drop");
        let app = app(&dir.0);
        let server = PageServer::start(&app, 0).unwrap();
        let port = server.port();
        assert!(PageServer::start(&app, port).is_err(), "taken");
        drop(server);
        let until = Instant::now() + Duration::from_secs(5);
        while !crate::port::is_free(port) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(crate::port::is_free(port));
        // No app to serve: said, and nothing listens.
        assert!(PageServer::start(&dir.0.join("none"), 0).is_err());
        std::fs::create_dir_all(dir.0.join("empty")).unwrap();
        assert!(PageServer::start(&dir.0.join("empty"), 0).is_err());
    }

    /// The policies are the hub's own: read from its source, so neither
    /// changes alone.
    #[test]
    fn the_policies_and_types_are_the_hubs() {
        let hub = include_str!("../../crates/hub/src/front.rs");
        for (name, ours) in [("APP_CSP", APP_CSP), ("SANDBOX_FRAME_CSP", SANDBOX_FRAME_CSP)] {
            assert!(hub.contains(&format!("pub const {name}: &str = \"{ours}\";")), "{name} is not the hub's");
        }
        let arms = |src: &str| {
            let from = src.find("fn kind_of(").unwrap();
            let end = from + src[from..].find("_ => ").unwrap();
            src[from..end].lines().filter(|line| line.contains("=> \"")).map(|line| line.trim().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(arms(include_str!("page_server.rs")), arms(hub));
    }
}
