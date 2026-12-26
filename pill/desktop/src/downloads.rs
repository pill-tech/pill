//! Files the hub's page saves (`<a download>`).
//!
//! A window that names no download handler has wry's own, which saves whatever
//! any address answers with, under the name it gives. Every window on the
//! hub's page (`main`, the pop-outs, the Menu Bar popover) takes this one
//! instead (`attach`; on Linux `hold`), and the failure page saves nothing
//! (`refuse_all`, `hold`). It saves two kinds of address and refuses every other:
//!
//! - the hub's own stream address (`files_native::is_hub_stream_url`);
//! - a `blob:` the hub's own page made (never `blob:null`, a sandboxed
//!   frame's, nor another origin's).
//!
//! A file goes into the person's Downloads folder under one safe name
//! (`files_native::sanitize_filename`), never over a file already there or one
//! still being saved (`report (1).html`), and is marked as one that came from
//! elsewhere once it is whole (macOS; WebView2 marks its own).
//!
//! WebKit's network process has macOS quarantine what it writes, so a download
//! is never without a mark there. Pill's own (`0081;…;Pill;`) goes over it: it
//! says which app saved the file, and stands should WebKit's not be there. A
//! window that closes takes its handler with it, and macOS may finish its
//! downloads all the same, telling nobody. So what a closed window (or Pill,
//! quitting) leaves on its way gets Pill's mark as soon as it is on disk
//! (`window_closed`, `quitting`, `finish_quitting`): WebKit writes a download
//! in its own place from the start, so the mark stays on the whole file.
//! Windows has nothing to mark, and lets go of it at once.
//!
//! Linux is given no handler through wry. Its windows share one
//! `WebKitWebContext`, where wry connects each window's handler and never takes
//! it off again, and the first one connected answers for every window: that of a
//! window since closed (which Tauri answers with a refusal), or the failure
//! page's, would refuse every download until Pill is started again. `hold` puts
//! one handler of Pill's own there instead, once, which asks which window each
//! download came from (`linux`). Linux has no such mark to give a file.
//!
//! Nothing here logs a path, an address or a name.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tauri::webview::DownloadEvent;
use tauri::{Manager, Runtime, Url, WebviewWindowBuilder};
use unicode_normalization::UnicodeNormalization;

use crate::files_native::{is_hub_stream_url, quarantine, sanitize_filename};

#[cfg(target_os = "linux")]
mod linux;

/// The most names tried (`name (1)` … ) before a download is refused.
const MAX_TRIES: u32 = 10_000;

/// Whether what a closed window leaves is watched for and marked: macOS alone (elsewhere `quarantine` marks nothing).
const WATCH_CLOSED: bool = cfg!(target_os = "macos");

/// How long a closed window's download may take to be on disk before it is let go of (macOS), and how often it is
/// looked for. Short: a file another app saves under that name meanwhile would get Pill's mark.
const LEFT_WAIT: Duration = Duration::from_secs(5);
const LEFT_EVERY: Duration = Duration::from_millis(250);

/// A download on its way.
#[derive(Debug)]
struct Download {
    /// This one alone's: a name or an address may be another's by the time a disk answers.
    id: u64,
    /// The window's label, the address and where it goes.
    window: String,
    from: String,
    to: PathBuf,
    /// When its window closed: nothing says how it ends any more.
    left: Option<Instant>,
}

/// The downloads on their way, in any window. A web view makes a file only a
/// while after it is told where, and macOS says no path when it is done.
static ACTIVE: Mutex<Vec<Download>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// Whether a thread watches for what closed windows left (one at most), set and cleared with `ACTIVE` held; and
/// whether Pill is quitting, when none is started any more.
static WATCHING: AtomicBool = AtomicBool::new(false);
static QUITTING: AtomicBool = AtomicBool::new(false);

/// Holds what a window on the hub's page may save to this module's rules (on Linux `hold` does: the module's words).
pub fn attach<'a, R: Runtime, M: Manager<R>>(builder: WebviewWindowBuilder<'a, R, M>, port: u16) -> WebviewWindowBuilder<'a, R, M> {
    if cfg!(target_os = "linux") {
        return builder;
    }
    builder.on_download(move |webview, event| match event {
        DownloadEvent::Requested { url, destination } => {
            match webview.path().download_dir().ok().and_then(|dir| begin(&ACTIVE, webview.label(), &url, port, &dir, destination)) {
                Some(path) => {
                    *destination = path;
                    true
                }
                None => {
                    eprintln!("pill-desktop: a download was refused");
                    false
                }
            }
        }
        DownloadEvent::Finished { url, path, success } => {
            let path = end(&ACTIVE, &url, path.as_deref());
            if !success {
                eprintln!("pill-desktop: a download did not finish");
            } else if let Some(path) = path {
                quarantine(&path);
            }
            true
        }
        _ => true,
    })
}

/// Lets a window that shows no page of the hub's save nothing (on Linux `hold` does: the module's words).
pub fn refuse_all<'a, R: Runtime, M: Manager<R>>(builder: WebviewWindowBuilder<'a, R, M>) -> WebviewWindowBuilder<'a, R, M> {
    if cfg!(target_os = "linux") {
        return builder;
    }
    builder.on_download(|_, _| false)
}

/// Holds a window just made to this module's rules where wry cannot (Linux): what it saves, and a `blob:` it navigates
/// to, which is saved and never shown. `port`: the hub's, for a window on its page; None for one that saves nothing.
/// Elsewhere `attach` and `refuse_all` have done it.
pub fn hold<R: Runtime>(window: &tauri::WebviewWindow<R>, port: Option<u16>) {
    #[cfg(target_os = "linux")]
    {
        // With no Downloads folder named, the home folder, as WebKitGTK does.
        let page = port.and_then(|port| window.path().download_dir().or_else(|_| window.path().home_dir()).ok().map(|dir| (port, dir)));
        let label = window.label().to_owned();
        if window.with_webview(move |view| linux::hold(&view.inner(), &label, page)).is_err() {
            eprintln!("pill-desktop: a window's downloads could not be held");
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (window, port);
}

/// A window closed (every window, `main.rs`): on macOS what it left on its way is watched for until it is on disk and
/// marked; elsewhere it is forgotten, its names free again. Runs on the main thread, so the disk is never asked here.
pub fn window_closed(label: &str) {
    let_go(&ACTIVE, Some(label), WATCH_CLOSED, Instant::now());
    if starts_watch(&ACTIVE, &WATCHING, &QUITTING) {
        let watcher = std::thread::Builder::new().name("pill-downloads".to_owned()).spawn(|| watch(&ACTIVE, &WATCHING, &QUITTING, LEFT_EVERY, quarantine));
        if watcher.is_err() {
            watch_failed(&ACTIVE, &WATCHING);
        }
    }
}

/// Pill is quitting, its windows with it: what is on disk of every download on its way is marked, and no watch
/// is started from now on (one that runs goes on until Pill has ended).
pub fn quitting() {
    QUITTING.store(true, Ordering::SeqCst);
    let_go(&ACTIVE, None, WATCH_CLOSED, Instant::now());
    settle(&ACTIVE, Instant::now(), quarantine);
}

/// The hub has stopped, the last wait before Pill ends: what came on disk meanwhile is marked too. That wait may be
/// longer than `LEFT_WAIT` (`hub::DRAIN_FOR`), so nothing is too late here. With nothing left, the disk is not asked.
pub fn finish_quitting() {
    mark_left(&ACTIVE, quarantine);
}

/// Whether the page may save what is at `url`: the hub's own stream, or a `blob:` its page made.
pub fn may_download(url: &Url, port: u16) -> bool {
    match url.scheme() {
        // `blob:<origin>/<uuid>`: the origin that made it is its path.
        "blob" => Url::parse(url.path()).is_ok_and(|inner| crate::is_hub_page(&inner, port)),
        _ => is_hub_stream_url(url.as_str(), port),
    }
}

/// Where a download goes, kept as on its way; None when it is refused. Of
/// `suggested` (the web view's own choice) only the file's name is taken. An
/// address already on its way is refused a second time: macOS tells the two
/// apart by nothing once one of them ends (`end`). A name on its way is taken
/// in any case (`Page.html`, `page.html`) and either form of an accent: macOS
/// keeps one file for both (Windows, for the case), and the first is not on
/// disk yet to say so.
fn begin(active: &Mutex<Vec<Download>>, window: &str, url: &Url, port: u16, dir: &Path, suggested: &Path) -> Option<PathBuf> {
    if !dir.is_absolute() || !may_download(url, port) {
        return None;
    }
    let name = sanitize_filename(&suggested.file_name().unwrap_or_default().to_string_lossy());
    let mut active = held(active);
    forget_late(&mut active, Instant::now());
    if active.iter().any(|d| d.left.is_none() && d.from == url.as_str()) {
        return None;
    }
    let path = free_path(dir, &name, |p| active.iter().any(|d| caseless(&d.to) == caseless(p)) || on_disk(p))?;
    active.push(Download { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), window: window.to_owned(), from: url.to_string(), to: path.clone(), left: None });
    Some(path)
}

/// Whether there is anything at `path`: a link to nothing is a name taken too.
fn on_disk(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// A path to compare whatever its case (`ß`, `ẞ` and `SS` alike: `ẞ` has to be made small first) and whether an accent
/// is part of its letter or a mark after it (NFC, NFD). Taken apart before the case is folded and again after, which can
/// put letters together. One that only looks taken costs a number, no more.
fn caseless(path: &Path) -> String {
    let apart: String = path.to_string_lossy().nfd().collect();
    apart.to_lowercase().to_uppercase().to_lowercase().nfd().collect()
}

fn held(active: &Mutex<Vec<Download>>) -> MutexGuard<'_, Vec<Download>> {
    active.lock().unwrap_or_else(|e| e.into_inner())
}

/// A window (every window for None) is gone: what it has on its way is left to be watched for, or, where nobody watches
/// (`watch_closed` false), forgotten at once: its name would stay taken after the file is saved, moved or deleted.
fn let_go(active: &Mutex<Vec<Download>>, window: Option<&str>, watch_closed: bool, now: Instant) {
    if watch_closed {
        leave(active, window, now);
    } else {
        held(active).retain(|d| window.is_some_and(|w| w != d.window));
    }
}

/// Leaves what the window (every window for None) has on its way: no window says how it ends now.
fn leave(active: &Mutex<Vec<Download>>, window: Option<&str>, now: Instant) {
    for d in held(active).iter_mut().filter(|d| d.left.is_none() && window.is_none_or(|w| w == d.window)) {
        d.left = Some(now);
    }
}

/// Forgets each download left `LEFT_WAIT` ago or more: it never came.
fn forget_late(active: &mut Vec<Download>, now: Instant) {
    active.retain(|d| d.left.is_none_or(|since| now.saturating_duration_since(since) < LEFT_WAIT));
}

/// Forgets the late ones, then marks what is on disk of the rest (`mark_left`).
fn settle(active: &Mutex<Vec<Download>>, now: Instant, mark: impl Fn(&Path)) {
    forget_late(&mut held(active), now);
    mark_left(active, mark);
}

/// Marks each download left that is on disk now and forgets it. A slow disk (a Downloads folder in a cloud or on a
/// server) holds up nobody else: it is asked, and the mark made, with `active` let go.
fn mark_left(active: &Mutex<Vec<Download>>, mark: impl Fn(&Path)) {
    let left: Vec<(u64, PathBuf)> = held(active).iter().filter(|d| d.left.is_some()).map(|d| (d.id, d.to.clone())).collect();
    let mut marked = Vec::new();
    for (id, to) in left {
        if on_disk(&to) {
            mark(&to);
            marked.push(id);
        }
    }
    if !marked.is_empty() {
        held(active).retain(|d| !marked.contains(&d.id));
    }
}

/// Whether the caller is to start the one thread that watches (`watch`): something is left, nobody watches yet, and
/// Pill is not quitting. Said once, until that thread ends.
fn starts_watch(active: &Mutex<Vec<Download>>, watching: &AtomicBool, quitting: &AtomicBool) -> bool {
    let active = held(active);
    !quitting.load(Ordering::SeqCst) && active.iter().any(|d| d.left.is_some()) && !watching.swap(true, Ordering::SeqCst)
}

/// The thread `starts_watch` asked for could not be started: the next window that closes may start one. Said with the
/// list held, as `watch` says it has ended.
fn watch_failed(active: &Mutex<Vec<Download>>, watching: &AtomicBool) {
    let _active = held(active);
    watching.store(false, Ordering::SeqCst);
}

/// Settles what is left, again and again until nothing is. It says it has ended while it still holds the list it found
/// empty: what a window leaves is seen here, or starts another thread. Once Pill is quitting nothing is too late any
/// more: it is kept for `finish_quitting`.
fn watch(active: &Mutex<Vec<Download>>, watching: &AtomicBool, quitting: &AtomicBool, every: Duration, mark: impl Fn(&Path)) {
    loop {
        if quitting.load(Ordering::SeqCst) {
            mark_left(active, &mark);
        } else {
            settle(active, Instant::now(), &mark);
        }
        {
            let active = held(active);
            if active.iter().all(|d| d.left.is_none()) {
                watching.store(false, Ordering::SeqCst);
                return;
            }
        }
        std::thread::sleep(every);
    }
}

/// Where a download that ended went: the one at `path` when the web view says
/// it (never on macOS), else the one from `url` whose window is still open.
fn end(active: &Mutex<Vec<Download>>, url: &Url, path: Option<&Path>) -> Option<PathBuf> {
    let mut active = held(active);
    let at = active.iter().position(|d| Some(d.to.as_path()) == path).or_else(|| active.iter().position(|d| d.left.is_none() && d.from == url.as_str()))?;
    Some(active.remove(at).to)
}

/// `name` in `dir`, or the first of `name (1).ext`, `name (2).ext`… not taken.
fn free_path(dir: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    std::iter::once(name.to_owned()).chain((1..MAX_TRIES).map(|n| format!("{stem} ({n}){ext}"))).map(|name| dir.join(name)).find(|path| !taken(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 7420;

    fn url(text: &str) -> Url {
        Url::parse(text).expect(text)
    }

    fn stream() -> Url {
        url(&format!("http://127.0.0.1:{PORT}/files/stream/{}", "ab".repeat(32)))
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-downloads-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_the_hubs_stream_and_its_pages_own_blobs_are_saved() {
        assert!(may_download(&stream(), PORT));
        assert!(may_download(&url("blob:http://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-123456789abc"), PORT));
        let ticket = "ab".repeat(32);
        for bad in [
            // Another page's blob, a sandboxed frame's, or one that only looks like the hub's.
            "blob:null/0f6a1c2e-1111-4a3b-9c2d-123456789abc".to_owned(),
            "blob:https://evil.example/0f6a1c2e-1111-4a3b-9c2d-123456789abc".to_owned(),
            "blob:http://127.0.0.1:7421/0f6a1c2e-1111-4a3b-9c2d-123456789abc".to_owned(),
            "blob:https://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-123456789abc".to_owned(),
            "blob:http://localhost:7420/0f6a1c2e-1111-4a3b-9c2d-123456789abc".to_owned(),
            "blob:http://user@127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-123456789abc".to_owned(),
            "blob:http://127.0.0.1:7420.evil.example/x".to_owned(),
            "blob:file:///etc/passwd".to_owned(),
            // The hub, but not a file's stream; and streams that are not the hub's.
            "http://127.0.0.1:7420/".to_owned(),
            "http://127.0.0.1:7420/pill.json".to_owned(),
            format!("http://127.0.0.1:7420/files/stream/{ticket}?x=1"),
            format!("http://127.0.0.1:7421/files/stream/{ticket}"),
            format!("http://localhost:7420/files/stream/{ticket}"),
            format!("https://evil.example/files/stream/{ticket}"),
            "https://evil.example/setup.pkg".to_owned(),
            "data:text/html,<p>x</p>".to_owned(),
            "file:///etc/passwd".to_owned(),
            "about:blank".to_owned(),
        ] {
            assert!(!may_download(&url(&bad), PORT), "{bad}");
        }
    }

    #[test]
    fn a_download_stays_in_downloads_whatever_it_is_called() {
        let dir = scratch("names");
        for (suggested, want) in [
            ("/elsewhere/report.html", "report.html"),
            ("/elsewhere/my page é.html", "my page é.html"),
            ("../../../etc/passwd", "passwd"),
            ("..\\..\\boot.ini", "boot.ini"),
            ("/elsewhere/..", "file"),
            ("/elsewhere/.zshrc", "zshrc"),
            ("a\u{0}b\n.html", "ab.html"),
            ("evil\u{202e}lmth.command", "evillmth.command"),
            ("", "file"),
            ("/", "file"),
        ] {
            let active = Mutex::new(Vec::new());
            let to = begin(&active, "main", &stream(), PORT, &dir, Path::new(suggested)).expect(suggested);
            assert_eq!(to, dir.join(want), "{suggested:?}");
            assert_eq!(to.parent(), Some(dir.as_path()), "{suggested:?}");
        }
        // Refused: another address, or no real folder to save into. Nothing is kept as on its way.
        let active = Mutex::new(Vec::new());
        assert_eq!(begin(&active, "main", &url("https://evil.example/x.html"), PORT, &dir, Path::new("x.html")), None);
        assert_eq!(begin(&active, "main", &stream(), PORT, Path::new(""), Path::new("x.html")), None);
        assert!(active.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_already_there_or_on_its_way_is_never_saved_over() {
        let dir = scratch("taken");
        let active = Mutex::new(Vec::new());
        let (one, two) = (stream(), url("blob:http://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-123456789abc"));
        std::fs::write(dir.join("page.html"), b"mine").unwrap();
        assert_eq!(begin(&active, "main", &one, PORT, &dir, Path::new("page.html")).unwrap(), dir.join("page (1).html"));
        // The first is not on disk yet: the second still goes beside it.
        assert_eq!(begin(&active, "main", &two, PORT, &dir, Path::new("page.html")).unwrap(), dir.join("page (2).html"));
        assert_eq!(end(&active, &one, None), Some(dir.join("page (1).html")));
        assert_eq!(end(&active, &one, None), None, "ended once");
        assert_eq!(end(&active, &two, None), Some(dir.join("page (2).html")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("link.txt")).unwrap();
            assert_eq!(begin(&active, "main", &one, PORT, &dir, Path::new("link.txt")).unwrap(), dir.join("link (1).txt"), "a link to nothing is taken");
        }
        // The number goes before the last ending; a name with none has it last.
        let first = |name: &str| free_path(Path::new("/d"), name, |p| p == Path::new("/d").join(name)).unwrap();
        assert_eq!(first("a.tar.gz"), Path::new("/d/a.tar (1).gz"));
        assert_eq!(first("README"), Path::new("/d/README (1)"));
        assert_eq!(free_path(Path::new("/d"), "x", |_| true), None, "an end to the tries");
        assert_eq!(std::fs::read(dir.join("page.html")).unwrap(), b"mine");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_address_on_its_way_is_not_saved_twice_at_once() {
        let dir = scratch("twice");
        let active = Mutex::new(Vec::new());
        let (one, two) = (stream(), url("blob:http://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-123456789abc"));
        let first = begin(&active, "main", &one, PORT, &dir, Path::new("page.html")).unwrap();
        assert_eq!(begin(&active, "main", &one, PORT, &dir, Path::new("page.html")), None, "the second would be told apart by nothing on macOS");
        assert_eq!(active.lock().unwrap().len(), 1);
        // So the end of one always names the file that ended, with a path (Windows) or none (macOS).
        assert_eq!(end(&active, &one, None), Some(first.clone()));
        assert_eq!(begin(&active, "main", &one, PORT, &dir, Path::new("page.html")), Some(first.clone()), "again once it has ended");
        let second = begin(&active, "main", &two, PORT, &dir, Path::new("page.html")).unwrap();
        assert_eq!(end(&active, &one, Some(&second)), Some(second), "the path is believed over the address");
        assert_eq!(end(&active, &one, Some(Path::new("/written/another/way"))), Some(first), "a path not known: by its address");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_that_differ_in_case_alone_are_one_name() {
        let dir = scratch("case");
        let active = Mutex::new(Vec::new());
        let blob = |n: u8| url(&format!("blob:http://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-12345678900{n}"));
        let to = |n: u8, name: &str| begin(&active, "main", &blob(n), PORT, &dir, Path::new(name)).unwrap();
        // None is on disk: the names on their way alone say it.
        assert_eq!(to(1, "Report.html"), dir.join("Report.html"));
        assert_eq!(to(2, "report.HTML"), dir.join("report (1).HTML"));
        assert_eq!(to(3, "REPORT.html"), dir.join("REPORT (2).html"));
        assert_eq!(to(4, "É.txt"), dir.join("É.txt"));
        assert_eq!(to(5, "é.txt"), dir.join("é (1).txt"));
        assert_eq!(to(6, "straße.txt"), dir.join("straße.txt"));
        assert_eq!(to(7, "STRASSE.txt"), dir.join("STRASSE (1).txt"));
        assert_eq!(to(9, "STRAẞE.txt"), dir.join("STRAẞE (2).txt"), "the capital ß too");
        assert_eq!(to(8, "reports.html"), dir.join("reports.html"), "another name");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_accent_in_its_letter_or_after_it_is_one_name() {
        let dir = scratch("accents");
        let active = Mutex::new(Vec::new());
        let blob = |n: u8| url(&format!("blob:http://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-12345678900{n}"));
        let to = |n: u8, name: &str| begin(&active, "main", &blob(n), PORT, &dir, Path::new(name)).unwrap();
        // The name is kept as it was written; only the comparison folds it.
        assert_eq!(to(1, "caf\u{00e9}.txt"), dir.join("caf\u{00e9}.txt"));
        assert_eq!(to(2, "cafe\u{0301}.txt"), dir.join("cafe\u{0301} (1).txt"), "NFD after NFC");
        assert_eq!(to(3, "CAF\u{00c9}.txt"), dir.join("CAF\u{00c9} (2).txt"), "in another case too");
        assert_eq!(to(4, "CAFE\u{0301}.TXT"), dir.join("CAFE\u{0301} (3).TXT"));
        assert_eq!(to(5, "cafe.txt"), dir.join("cafe.txt"), "no accent is another name");
        assert_eq!(to(6, "u\u{0308}ber.txt"), dir.join("u\u{0308}ber.txt"));
        assert_eq!(to(7, "\u{00dc}BER.txt"), dir.join("\u{00dc}BER (1).txt"), "NFC after NFD");
        let same = |a: &str, b: &str| caseless(Path::new(a)) == caseless(Path::new(b));
        assert!(same("CAF\u{00c9}.txt", "cafe\u{0301}.txt"));
        assert!(same("stra\u{00df}e\u{0301}", "STRASS\u{00c9}") && same("STRA\u{1e9e}\u{00c9}", "strasse\u{0301}"));
        // Letters one case has whole and the other only in parts; marks in another order; Hangul.
        assert!(same("\u{0390}", "\u{0399}\u{0308}\u{0301}") && same("\u{01f0}", "J\u{030c}"));
        assert!(same("a\u{0323}\u{0302}", "A\u{0302}\u{0323}") && same("\u{ac00}", "\u{1100}\u{1161}"));
        assert!(!same("caf\u{00e9}", "caf\u{00e8}"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_a_closed_window_leaves_on_its_way_is_marked_once_on_disk() {
        let dir = scratch("closed");
        let active = Mutex::new(Vec::new());
        let marked = Mutex::new(Vec::new());
        let mark = |p: &Path| marked.lock().unwrap().push(p.to_owned());
        let blob = |n: u8| url(&format!("blob:http://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-12345678900{n}"));
        let start = |window: &str, n: u8, name: &str| begin(&active, window, &blob(n), PORT, &dir, Path::new(name));
        let begun = start("popout-1", 1, "begun.html").unwrap();
        let later = start("popout-1", 2, "later.html").unwrap();
        let never = start("popout-1", 3, "never.html").unwrap();
        let open = start("main", 4, "open.html").unwrap();
        std::fs::write(&begun, b"<ht").unwrap();
        std::fs::write(&open, b"<ht").unwrap();
        let now = Instant::now();
        let waiting = || held(&active).iter().filter(|d| d.left.is_some()).count();
        settle(&active, now, mark);
        assert_eq!(waiting(), 0, "no window has closed");
        assert!(marked.lock().unwrap().is_empty());

        leave(&active, Some("popout-1"), now);
        settle(&active, now, mark);
        assert_eq!(waiting(), 2, "two are not on disk yet");
        assert_eq!(*marked.lock().unwrap(), std::slice::from_ref(&begun), "at once, though not whole; another window's is not touched");
        // Its address is free again, its name is not; and no end is taken for the one left.
        assert_eq!(end(&active, &blob(2), None), None);
        assert_eq!(start("main", 2, "later.html").unwrap(), dir.join("later (1).html"));
        assert_eq!(end(&active, &blob(2), None), Some(dir.join("later (1).html")));

        std::fs::write(&later, b"x").unwrap();
        settle(&active, now + LEFT_WAIT / 2, mark);
        assert_eq!(waiting(), 1);
        assert_eq!(*marked.lock().unwrap(), [begun.clone(), later.clone()], "each once");
        settle(&active, now + LEFT_WAIT, mark);
        assert_eq!(waiting(), 0, "one that never comes is let go of");
        assert_eq!(start("main", 3, "never.html"), Some(never));

        // Quitting: every window's, what is on disk of it.
        leave(&active, None, now);
        settle(&active, now, mark);
        assert_eq!(*marked.lock().unwrap(), [begun, later, open]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Downloads begun in `window`, each to a file of its own that is not on disk.
    fn begun(active: &Mutex<Vec<Download>>, window: &str, dir: &Path, numbers: std::ops::Range<u32>) -> Vec<PathBuf> {
        numbers
            .map(|n| {
                let from = url(&format!("blob:http://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-{n:012}"));
                begin(active, window, &from, PORT, dir, Path::new(&format!("{n}.html"))).unwrap()
            })
            .collect()
    }

    /// macOS (`watch_closed`) and everywhere else, both on any system.
    #[test]
    fn a_closed_windows_names_stay_taken_only_where_they_are_watched_for() {
        for (watch_closed, again) in [(true, "1 (1).html"), (false, "1.html")] {
            let dir = scratch(&format!("let-go-{watch_closed}"));
            let active = Mutex::new(Vec::new());
            let (watching, quitting) = (AtomicBool::new(false), AtomicBool::new(false));
            let to = begun(&active, "popout-1", &dir, 1..3);
            let open = begun(&active, "main", &dir, 3..4).remove(0);
            // Saved, the window closed and the file deleted: what is saved next under that name.
            std::fs::write(&to[0], b"x").unwrap();
            let_go(&active, Some("popout-1"), watch_closed, Instant::now());
            std::fs::remove_file(&to[0]).unwrap();
            assert_eq!(held(&active).iter().filter(|d| d.left.is_some()).count(), if watch_closed { 2 } else { 0 });
            assert_eq!(starts_watch(&active, &watching, &quitting), watch_closed);
            assert!(held(&active).iter().any(|d| d.to == open && d.left.is_none()), "another window's goes on");
            assert_eq!(begun(&active, "main", &dir, 1..2), [dir.join(again)], "{watch_closed}");

            // Quitting: every window's.
            quitting.store(true, Ordering::SeqCst);
            let_go(&active, None, watch_closed, Instant::now());
            assert!(held(&active).iter().all(|d| d.left.is_some()));
            assert_eq!(held(&active).len(), if watch_closed { 4 } else { 0 });
            std::fs::write(&open, b"x").unwrap();
            let marked = Mutex::new(Vec::new());
            settle(&active, Instant::now(), |p| marked.lock().unwrap().push(p.to_owned()));
            assert_eq!(*marked.lock().unwrap(), if watch_closed { vec![open] } else { vec![] });
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Each download left, as one left `LEFT_WAIT` ago.
    fn make_late(active: &Mutex<Vec<Download>>) {
        for d in held(active).iter_mut() {
            d.left = d.left.map(|at| at.checked_sub(LEFT_WAIT).unwrap());
        }
    }

    #[test]
    fn a_late_download_is_forgotten_by_the_next_one() {
        let dir = scratch("late");
        let active = Mutex::new(Vec::new());
        let to = begun(&active, "popout-1", &dir, 0..1);
        leave(&active, Some("popout-1"), Instant::now());
        make_late(&active);
        assert_eq!(begun(&active, "main", &dir, 0..1), to, "its name is free again");
        assert_eq!(held(&active).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The hub may take longer to stop than `LEFT_WAIT`.
    #[test]
    fn what_comes_while_the_hub_stops_is_marked_however_late() {
        let dir = scratch("drain");
        let active = Mutex::new(Vec::new());
        let (watching, quitting) = (AtomicBool::new(true), AtomicBool::new(true));
        let marked = Mutex::new(Vec::new());
        let mark = |p: &Path| marked.lock().unwrap().push(p.to_owned());
        let to = begun(&active, "main", &dir, 0..3);
        leave(&active, None, Instant::now());
        make_late(&active);
        mark_left(&active, mark);
        assert_eq!(held(&active).len(), 3, "none is on disk, none is forgotten");
        // With no watch: the last pass alone.
        std::fs::write(&to[0], b"x").unwrap();
        mark_left(&active, mark);
        assert_eq!(*marked.lock().unwrap(), to[..1]);
        // With one that runs: it forgets none meanwhile.
        std::thread::scope(|threads| {
            threads.spawn(|| watch(&active, &watching, &quitting, Duration::from_millis(1), mark));
            std::thread::sleep(Duration::from_millis(20));
            std::fs::write(&to[1], b"x").unwrap();
            std::fs::write(&to[2], b"x").unwrap();
        });
        let mut marked = marked.into_inner().unwrap();
        marked.sort();
        assert_eq!(marked, to);
        // Nothing left: nothing asked, nothing marked. One whose window is open is nobody's to mark.
        begun(&active, "main", &dir, 3..4);
        std::fs::write(dir.join("3.html"), b"x").unwrap();
        mark_left(&active, |p| panic!("{}", p.display()));
        assert_eq!(held(&active).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_watch_that_could_not_start_says_so_with_the_list_held() {
        let dir = scratch("no-thread");
        let active = Mutex::new(Vec::new());
        let (watching, quitting) = (AtomicBool::new(false), AtomicBool::new(false));
        begun(&active, "popout-1", &dir, 0..1);
        leave(&active, Some("popout-1"), Instant::now());
        assert!(starts_watch(&active, &watching, &quitting));
        std::thread::scope(|threads| {
            let list = held(&active);
            let failed = threads.spawn(|| watch_failed(&active, &watching));
            std::thread::sleep(Duration::from_millis(50));
            assert!(watching.load(Ordering::SeqCst) && !failed.is_finished(), "it waits for the list");
            drop(list);
        });
        assert!(!watching.load(Ordering::SeqCst));
        assert!(starts_watch(&active, &watching, &quitting), "the next window that closes starts one");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_disk_is_asked_and_the_mark_made_with_the_list_let_go() {
        let dir = scratch("unheld");
        let active = Mutex::new(Vec::new());
        let to = begun(&active, "popout-1", &dir, 0..1).remove(0);
        std::fs::write(&to, b"x").unwrap();
        leave(&active, Some("popout-1"), Instant::now());
        let asked = std::cell::Cell::new(0);
        settle(&active, Instant::now(), |path| {
            // Held here, this would be refused (and `lock` would never return).
            let mut list = active.try_lock().expect("the list is let go while a file is marked");
            assert_eq!(list.len(), 1, "forgotten once it is marked, not before");
            // Meanwhile its own end is told, and another download takes its name and address: that one is not forgotten.
            let old = list.remove(0);
            list.push(Download { id: old.id + 1_000_000, window: "main".to_owned(), from: old.from, to: path.to_owned(), left: old.left });
            asked.set(asked.get() + 1);
        });
        assert_eq!(asked.get(), 1);
        assert_eq!(held(&active).iter().map(|d| d.window.as_str()).collect::<Vec<_>>(), ["main"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_thread_watches_however_many_windows_close_and_none_once_quitting() {
        let dir = scratch("one-watch");
        let active = Mutex::new(Vec::new());
        let (watching, quitting) = (AtomicBool::new(false), AtomicBool::new(false));
        let close = |window: &str| {
            leave(&active, Some(window), Instant::now());
            starts_watch(&active, &watching, &quitting)
        };
        assert!(!close("popout-1"), "nothing left, nothing to watch for");
        let to = begun(&active, "popout-1", &dir, 0..1).remove(0);
        begun(&active, "popout-2", &dir, 1..2);
        assert!(close("popout-1"));
        assert!(!close("popout-1") && !close("popout-2") && !close("popout-3"), "one watches already");
        // It ends once nothing is left, and says so: the next window's starts another.
        std::fs::write(&to, b"x").unwrap();
        std::fs::write(dir.join("1.html"), b"x").unwrap();
        watch(&active, &watching, &quitting, Duration::ZERO, |_| {});
        assert!(held(&active).is_empty() && !watching.load(Ordering::SeqCst));
        begun(&active, "popout-4", &dir, 2..4);
        assert!(close("popout-4"));
        // Quitting: none is started, whatever is left and whoever watched.
        watching.store(false, Ordering::SeqCst);
        quitting.store(true, Ordering::SeqCst);
        begun(&active, "popout-5", &dir, 4..5);
        assert!(!close("popout-5") && !close("popout-4"));
        assert!(!watching.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Windows that close while the watch is ending: what each left is marked, by one watch at a time.
    #[test]
    fn nothing_left_is_missed_as_a_watch_ends() {
        let dir = scratch("handover");
        let active = Mutex::new(Vec::new());
        let (watching, quitting) = (AtomicBool::new(false), AtomicBool::new(false));
        let (now_watching, marked) = (AtomicU64::new(0), Mutex::new(Vec::new()));
        std::thread::scope(|threads| {
            let (active, watching, quitting, now_watching, marked, dir) = (&active, &watching, &quitting, &now_watching, &marked, &dir);
            for w in 0..4u32 {
                threads.spawn(move || {
                    for n in 0..50 {
                        let window = format!("popout-{w}-{n}");
                        let n = w * 1000 + n;
                        let to = begun(active, &window, dir, n..n + 1).remove(0);
                        std::fs::write(&to, b"x").unwrap();
                        leave(active, Some(&window), Instant::now());
                        if starts_watch(active, watching, quitting) {
                            threads.spawn(move || {
                                watch(active, watching, quitting, Duration::ZERO, |path| {
                                    assert_eq!(now_watching.fetch_add(1, Ordering::SeqCst), 0, "one watch at a time");
                                    marked.lock().unwrap().push(path.to_owned());
                                    now_watching.fetch_sub(1, Ordering::SeqCst);
                                });
                            });
                        }
                    }
                });
            }
        });
        assert!(held(&active).is_empty(), "nothing is left with nobody watching");
        let mut marked = marked.into_inner().unwrap();
        marked.sort();
        marked.dedup();
        assert_eq!(marked.len(), 200);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The real list and the real functions `main.rs` calls (the only test that does).
    #[test]
    fn a_window_that_closes_is_watched_for_on_macos_alone_and_quitting_settles_the_rest() {
        let dir = scratch("real");
        let to = begun(&ACTIVE, "popout-real", &dir, 0..2);
        for _ in 0..3 {
            window_closed("popout-real");
        }
        assert!(held(&ACTIVE).iter().all(|d| d.left.is_some()));
        assert_eq!(held(&ACTIVE).len(), if cfg!(target_os = "macos") { 2 } else { 0 }, "forgotten where nobody watches");
        assert_eq!(WATCHING.load(Ordering::SeqCst), cfg!(target_os = "macos"));
        std::fs::write(&to[0], b"x").unwrap();
        quitting();
        assert!(held(&ACTIVE).iter().all(|d| d.to != to[0]), "marked and forgotten");
        assert!(QUITTING.load(Ordering::SeqCst));
        assert!(!starts_watch(&ACTIVE, &AtomicBool::new(false), &QUITTING), "none is started, one still left or not");
        // The other comes while the hub stops.
        std::fs::write(&to[1], b"x").unwrap();
        finish_quitting();
        assert!(held(&ACTIVE).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_window_that_closes_is_told_of_and_quitting_too() {
        let main = include_str!("main.rs");
        assert!(main.contains("RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } => downloads::window_closed(&label),"));
        let exit = &main[main.find("RunEvent::Exit => {").unwrap()..];
        let at = |what: &str| exit.find(what).expect(what);
        assert!(at("downloads::quitting();") < at("stop_hub(&shell);"), "before the wait for the hub");
        assert!(at("stop_hub(&shell);") < at("downloads::finish_quitting();"), "and after it");
        assert!(at("downloads::finish_quitting();") < at("release_instance(&shell);"), "before another Pill may save anything");
    }

    #[test]
    fn every_window_has_a_handler_and_is_held() {
        let count = |src: &str, what: &str| src.matches(what).count();
        for (name, src, attached, refused) in [("main.rs", include_str!("main.rs"), 1, 1), ("windows.rs", include_str!("windows.rs"), 1, 0), ("tray.rs", include_str!("tray.rs"), 1, 0)] {
            assert_eq!(count(src, "downloads::attach("), attached, "{name}");
            assert_eq!(count(src, "downloads::refuse_all("), refused, "{name}");
            assert_eq!(count(src, "WebviewWindowBuilder::new("), attached + refused, "{name}: a window with no handler");
            assert_eq!((count(src, "downloads::hold(&"), count(src, ", Some(port));") >= attached, count(src, "downloads::hold(&window, None)")), (attached + refused, true, refused), "{name}: a window not held");
        }
        // The failure page is the one that saves nothing.
        assert!(include_str!("main.rs").contains("downloads::refuse_all(failure)"));
        let this = include_str!("downloads.rs");
        let code = &this[..this.find("#[cfg(test)]").unwrap()];
        // Every function that puts a handler on a window through wry leaves Linux's to `hold`, first of all.
        assert_eq!(count(code, "builder.on_download("), 2);
        assert_eq!(count(code, "WebviewWindowBuilder<'a, R, M> {\n    if cfg!(target_os = \"linux\") {\n        return builder;\n    }\n"), 2);
        // What is said holds no address, path or name.
        assert!(code.matches("eprintln!(").count() == 3 && !code.contains("{url") && !code.contains("{path") && !code.contains("{name"));
    }
}
