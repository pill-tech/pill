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
//! window that closes takes its handler with it (WebKit holds wry's download
//! delegate weakly, and it goes with the web view), and macOS may finish its
//! downloads all the same, telling nobody. WebKit writes a download in its own
//! place from the start, and puts its own mark (`0081;…;;`, no app) on the file
//! again as it ends, over any there. So what a closed window (or Pill,
//! quitting) leaves on its way gets Pill's mark as soon as it is on disk, and
//! that one file is watched until it is still, and marked again whenever the
//! mark is no longer Pill's (`window_closed`, `quitting`, `finish_quitting`).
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
use std::time::{Duration, Instant, SystemTime};

use tauri::webview::DownloadEvent;
use tauri::{Manager, Runtime, Url, WebviewWindowBuilder};
use unicode_normalization::UnicodeNormalization;

use crate::files_native::{is_hub_stream_url, marked_by_pill, quarantine, sanitize_filename};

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

/// Once on disk it is watched until nothing about it has changed for `STILL_FOR` (one that waits on a slow machine
/// stands still too), or for `ENDED_FOR` once WebKit has put its own mark over Pill's, as it does when a download
/// ends. Never longer than `WATCH_MOST`: something else may write to the file for good.
const STILL_FOR: Duration = Duration::from_secs(60);
const ENDED_FOR: Duration = Duration::from_secs(5);
const WATCH_MOST: Duration = Duration::from_secs(6 * 60 * 60);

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
    /// Its file as last looked at since then; None until it is on disk.
    seen: Option<Seen>,
}

/// The file of a download left, as it was when last looked at.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    /// Which file it is (`identity`): another put in its place is not the download.
    file: (u64, u64),
    size: u64,
    modified: Option<SystemTime>,
    /// When it was first seen, and when anything about it last changed.
    first: Instant,
    changed: Instant,
    /// Whether it had Pill's mark, and whether another has gone over that one since the file last changed.
    ours: bool,
    ended: bool,
}

impl Seen {
    /// Whether it needs no more watching.
    fn is_done(&self, now: Instant) -> bool {
        let still = if self.ended { ENDED_FOR } else { STILL_FOR };
        now.saturating_duration_since(self.changed) >= still || now.saturating_duration_since(self.first) >= WATCH_MOST
    }
}

/// What is where a download left goes.
enum Look {
    /// Nothing yet.
    NotYet,
    /// Its file, which has Pill's mark now.
    There(Seen),
    /// Its file no longer, or something that is not a file: not the download, and never marked.
    NotIt,
}

/// The mark a file has: the system's (`Quarantine`), or a test's.
trait Marks {
    /// Whether it is Pill's; None with none, or none that can be read.
    fn by_pill(&self, file: &Path) -> Option<bool>;
    /// Puts Pill's on it.
    fn mark(&self, file: &Path);
}

struct Quarantine;

impl Marks for Quarantine {
    fn by_pill(&self, file: &Path) -> Option<bool> {
        marked_by_pill(file)
    }

    fn mark(&self, file: &Path) {
        quarantine(file);
    }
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
/// Elsewhere `attach` and `refuse_all` have done it. A frame inside the hub's page loads in place on both
/// (`crate::loads_in_frame`), where wry takes it for the window.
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
    #[cfg(target_os = "macos")]
    if port.is_some() && window.with_webview(|view| crate::frames::hold(view.inner())).is_err() {
        eprintln!("pill-desktop: a window's frames could not be held");
    }
    #[cfg(windows)]
    let _ = (window, port);
}

/// A window closed (every window, `main.rs`): on macOS what it left on its way is watched until it is whole and has
/// Pill's mark; elsewhere it is forgotten, its names free again. Runs on the main thread, so the disk is never asked here.
pub fn window_closed(label: &str) {
    let_go(&ACTIVE, Some(label), WATCH_CLOSED, Instant::now());
    if starts_watch(&ACTIVE, &WATCHING, &QUITTING) {
        let watcher = std::thread::Builder::new().name("pill-downloads".to_owned()).spawn(|| watch(&ACTIVE, &WATCHING, &QUITTING, LEFT_EVERY, Instant::now, &Quarantine));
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
    settle(&ACTIVE, &QUITTING, Instant::now(), &Quarantine);
}

/// The hub has stopped, the last wait before Pill ends: what came on disk or ended meanwhile is marked too. That wait
/// may be longer than `LEFT_WAIT` (`hub::DRAIN_FOR`), so nothing is too late here. With nothing left, the disk is not
/// asked.
pub fn finish_quitting() {
    look_at_left(&ACTIVE, Instant::now(), &Quarantine, |_| false);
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
    active.push(Download { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), window: window.to_owned(), from: url.to_string(), to: path.clone(), left: None, seen: None });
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

/// Forgets each download left `LEFT_WAIT` ago or more and still not on disk: it never came.
fn forget_late(active: &mut Vec<Download>, now: Instant) {
    active.retain(|d| d.seen.is_some() || d.left.is_none_or(|since| now.saturating_duration_since(since) < LEFT_WAIT));
}

/// Forgets the late ones, then looks at the rest and forgets those that need no more watching. Once Pill is quitting
/// nothing is too late or done any more: it is kept for `finish_quitting`. Whether it is, is asked with the list held:
/// `quitting` says so before it takes the list.
fn settle(active: &Mutex<Vec<Download>>, quitting: &AtomicBool, now: Instant, marks: &impl Marks) {
    {
        let mut active = held(active);
        if !quitting.load(Ordering::SeqCst) {
            forget_late(&mut active, now);
        }
    }
    look_at_left(active, now, marks, |seen| quitting.load(Ordering::SeqCst) || !seen.is_done(now));
}

/// Looks at the file of each download left (`look`), and forgets each that is not its own any more or that `keep`,
/// asked with the list held, does not keep. A slow disk (a Downloads folder in a cloud or on a server) holds up nobody
/// else: it is asked, and the mark made, with `active` let go.
fn look_at_left(active: &Mutex<Vec<Download>>, now: Instant, marks: &impl Marks, keep: impl Fn(&Seen) -> bool) {
    let left: Vec<(u64, PathBuf, Option<Seen>)> = held(active).iter().filter(|d| d.left.is_some()).map(|d| (d.id, d.to.clone(), d.seen)).collect();
    let looks: Vec<(u64, Look)> = left.into_iter().map(|(id, to, before)| (id, look(&to, before, now, marks))).collect();
    held(active).retain_mut(|d| match looks.iter().find(|(id, _)| *id == d.id) {
        None | Some((_, Look::NotYet)) => true,
        Some((_, Look::NotIt)) => false,
        Some((_, Look::There(seen))) => {
            d.seen = Some(*seen);
            keep(seen)
        }
    });
}

/// Looks at what is at `to`, where a download left goes, and sees to it that its file has Pill's mark. `before`: that
/// file when last looked at. The first file seen there is taken for the download's; a link never is, nor followed.
fn look(to: &Path, before: Option<Seen>, now: Instant, marks: &impl Marks) -> Look {
    let meta = match std::fs::symlink_metadata(to) {
        Ok(meta) => meta,
        Err(e) => {
            return match before {
                None => Look::NotYet,
                Some(_) if e.kind() == std::io::ErrorKind::NotFound => Look::NotIt,
                // A disk that does not answer just now: as it was.
                Some(seen) => Look::There(seen),
            };
        }
    };
    let (file, size, modified) = (identity(&meta), meta.len(), meta.modified().ok());
    if !meta.file_type().is_file() || before.is_some_and(|seen| seen.file != file) {
        return Look::NotIt;
    }
    let mut seen = match before {
        Some(seen) if (seen.size, seen.modified) == (size, modified) => seen,
        Some(seen) => Seen { size, modified, changed: now, ended: false, ..seen },
        None => Seen { file, size, modified, first: now, changed: now, ours: false, ended: false },
    };
    let mark = marks.by_pill(to);
    if seen.ours && mark == Some(false) {
        (seen.changed, seen.ended) = (now, true);
    }
    seen.ours = mark == Some(true);
    if !seen.ours {
        marks.mark(to);
    }
    Look::There(seen)
}

/// Which file it is, whatever it is called: its disk and its number there.
#[cfg(unix)]
fn identity(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

/// Nothing is watched here (`WATCH_CLOSED`).
#[cfg(not(unix))]
fn identity(_meta: &std::fs::Metadata) -> (u64, u64) {
    (0, 0)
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
/// empty: what a window leaves is seen here, or starts another thread. `clock` says what time it is.
fn watch(active: &Mutex<Vec<Download>>, watching: &AtomicBool, quitting: &AtomicBool, every: Duration, clock: impl Fn() -> Instant, marks: &impl Marks) {
    loop {
        settle(active, quitting, clock(), marks);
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
    use crate::files_native::{names_pill, quarantine_value};
    use std::collections::HashMap;

    const PORT: u16 = 7420;

    /// Marks kept beside the disk, so that a system with none is tested too: what each file has, and each time Pill's
    /// was put on one.
    #[derive(Default)]
    struct Shelf {
        on: Mutex<HashMap<PathBuf, Vec<u8>>>,
        made: Mutex<Vec<PathBuf>>,
    }

    impl Marks for Shelf {
        fn by_pill(&self, file: &Path) -> Option<bool> {
            self.on.lock().unwrap().get(file).map(|value| names_pill(value))
        }

        fn mark(&self, file: &Path) {
            self.on.lock().unwrap().insert(file.to_owned(), quarantine_value(1).into_bytes());
            self.made.lock().unwrap().push(file.to_owned());
        }
    }

    impl Shelf {
        /// Another's mark over what the file has: WebKit's as a download ends (`0081;…;;`).
        fn put(&self, file: &Path, value: &str) {
            self.on.lock().unwrap().insert(file.to_owned(), value.as_bytes().to_vec());
        }

        fn made(&self) -> Vec<PathBuf> {
            self.made.lock().unwrap().clone()
        }
    }

    const WEBKITS: &str = "0081;6b2fe6fe;;";

    /// Marks that are read and made as a test says.
    struct With<R, M>(R, M);

    impl<R: Fn(&Path) -> Option<bool>, M: Fn(&Path)> Marks for With<R, M> {
        fn by_pill(&self, file: &Path) -> Option<bool> {
            self.0(file)
        }

        fn mark(&self, file: &Path) {
            self.1(file);
        }
    }

    /// Pill is not quitting.
    static RUNNING: AtomicBool = AtomicBool::new(false);

    fn grow(file: &Path) {
        use std::io::Write;
        std::fs::OpenOptions::new().create(true).append(true).open(file).unwrap().write_all(b"more").unwrap();
    }

    /// One download on its way in a window that has closed at `now`.
    fn left_one(dir: &Path, now: Instant) -> (Mutex<Vec<Download>>, PathBuf) {
        let active = Mutex::new(Vec::new());
        let to = begun(&active, "popout-1", dir, 0..1).remove(0);
        leave(&active, Some("popout-1"), now);
        (active, to)
    }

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
        let shelf = Shelf::default();
        let blob = |n: u8| url(&format!("blob:http://127.0.0.1:7420/0f6a1c2e-1111-4a3b-9c2d-12345678900{n}"));
        let start = |window: &str, n: u8, name: &str| begin(&active, window, &blob(n), PORT, &dir, Path::new(name));
        let begun = start("popout-1", 1, "begun.html").unwrap();
        let later = start("popout-1", 2, "later.html").unwrap();
        let never = start("popout-1", 3, "never.html").unwrap();
        let open = start("main", 4, "open.html").unwrap();
        std::fs::write(&begun, b"<ht").unwrap();
        std::fs::write(&open, b"<ht").unwrap();
        let now = Instant::now();
        // Those left, and of them those on disk.
        let waiting = || {
            let active = held(&active);
            (active.iter().filter(|d| d.left.is_some()).count(), active.iter().filter(|d| d.seen.is_some()).count())
        };
        settle(&active, &RUNNING, now, &shelf);
        assert_eq!(waiting(), (0, 0), "no window has closed");
        assert!(shelf.made().is_empty());

        leave(&active, Some("popout-1"), now);
        settle(&active, &RUNNING, now, &shelf);
        assert_eq!(waiting(), (3, 1), "two are not on disk yet");
        assert_eq!(shelf.made(), std::slice::from_ref(&begun), "at once, though not whole; another window's is not touched");
        // Its address is free again, its name is not; and no end is taken for the one left.
        assert_eq!(end(&active, &blob(2), None), None);
        assert_eq!(start("main", 2, "later.html").unwrap(), dir.join("later (1).html"));
        assert_eq!(end(&active, &blob(2), None), Some(dir.join("later (1).html")));

        std::fs::write(&later, b"x").unwrap();
        let seen = now + LEFT_WAIT / 2;
        settle(&active, &RUNNING, seen, &shelf);
        assert_eq!(waiting(), (3, 2));
        assert_eq!(shelf.made(), [begun.clone(), later.clone()], "each once");
        settle(&active, &RUNNING, now + LEFT_WAIT, &shelf);
        assert_eq!(waiting(), (2, 2), "one that never comes is let go of, one on disk is not");
        assert_eq!(start("main", 3, "never.html"), Some(never));
        settle(&active, &RUNNING, now + STILL_FOR, &shelf);
        assert_eq!(waiting(), (1, 1), "each in its own time");
        settle(&active, &RUNNING, seen + STILL_FOR, &shelf);
        assert_eq!(waiting(), (0, 0));

        // Quitting: every window's, what is on disk of it.
        leave(&active, None, now);
        settle(&active, &AtomicBool::new(true), now, &shelf);
        assert_eq!(shelf.made(), [begun, later, open]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A large download (real-app QA: 200 MB, closed at a third): on disk as its window closes, written for longer than
    /// `LEFT_WAIT`, and marked by WebKit as it ends. The clock is what writes it, a second a look.
    #[test]
    fn a_download_that_ends_long_after_its_window_closed_has_pills_mark() {
        let dir = scratch("overwritten");
        let base = Instant::now();
        let (active, to) = left_one(&dir, base);
        let shelf = Shelf::default();
        grow(&to);
        shelf.put(&to, WEBKITS);
        const ENDS: u64 = 90;
        assert!(ENDS > STILL_FOR.as_secs() && STILL_FOR > LEFT_WAIT);
        let (watching, looks) = (AtomicBool::new(true), AtomicU64::new(0));
        let clock = || {
            let second = looks.fetch_add(1, Ordering::SeqCst);
            assert!(second <= ENDS + STILL_FOR.as_secs(), "it goes on for good");
            if second > 0 && second <= ENDS {
                assert_eq!(shelf.by_pill(&to), Some(true), "marked while it is written ({second})");
                assert!(on_disk(&to) && held(&active).len() == 1, "watched while it is written ({second})");
                grow(&to);
            }
            if second == ENDS {
                shelf.put(&to, WEBKITS);
            }
            base + Duration::from_secs(second)
        };
        watch(&active, &watching, &RUNNING, Duration::ZERO, clock, &shelf);
        assert_eq!(shelf.by_pill(&to), Some(true), "Pill's is the last");
        assert_eq!(shelf.made(), [to.clone(), to.clone()], "as it was first seen and as it ended, and never between");
        assert!(held(&active).is_empty() && !watching.load(Ordering::SeqCst));
        assert_eq!(looks.load(Ordering::SeqCst), ENDS + ENDED_FOR.as_secs() + 1, "let go of soon after its end");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_download_whole_before_its_window_closed_is_marked_once_and_let_go_of() {
        let dir = scratch("whole");
        let now = Instant::now();
        let (active, to) = left_one(&dir, now);
        let shelf = Shelf::default();
        std::fs::write(&to, b"whole").unwrap();
        shelf.put(&to, WEBKITS);
        for second in 0..STILL_FOR.as_secs() {
            settle(&active, &RUNNING, now + Duration::from_secs(second), &shelf);
            assert_eq!(held(&active).len(), 1, "{second}");
        }
        settle(&active, &RUNNING, now + STILL_FOR, &shelf);
        assert!(held(&active).is_empty());
        assert_eq!(shelf.made(), [to]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One that stands still for less than `STILL_FOR`, or whose time alone changes, is still being written; WebKit's
    /// mark on one written again after it was not its end; and what never stands still is let go of at last.
    #[test]
    fn a_download_is_watched_for_as_long_as_it_changes_and_no_longer_than_that() {
        let dir = scratch("still");
        let base = Instant::now();
        let (active, to) = left_one(&dir, base);
        let shelf = Shelf::default();
        let second = Duration::from_secs(1);
        let kept = |now: Instant| {
            settle(&active, &RUNNING, now, &shelf);
            held(&active).len() == 1
        };
        grow(&to);
        assert!(kept(base));
        let mut now = base + STILL_FOR - second;
        assert!(kept(now));
        grow(&to);
        assert!(kept(now), "it goes on");
        now += STILL_FOR - second;
        assert!(kept(now));
        std::fs::OpenOptions::new().write(true).open(&to).unwrap().set_modified(SystemTime::now() + Duration::from_secs(100)).unwrap();
        assert!(kept(now), "written over in place");
        now += STILL_FOR - second;
        assert!(kept(now));
        shelf.put(&to, WEBKITS);
        assert!(kept(now), "its end");
        grow(&to);
        assert!(kept(now + second), "or not");
        assert!(kept(now + second + ENDED_FOR));
        assert!(!kept(now + second + STILL_FOR));
        assert_eq!(shelf.by_pill(&to), Some(true));

        std::fs::remove_file(&to).unwrap();
        let (active, to) = left_one(&dir, base);
        let mut now = base;
        while now < base + WATCH_MOST {
            grow(&to);
            settle(&active, &RUNNING, now, &shelf);
            assert_eq!(held(&active).len(), 1);
            now += STILL_FOR;
        }
        grow(&to);
        settle(&active, &RUNNING, now, &shelf);
        assert!(held(&active).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What the person did with the file meanwhile: macOS changes the mark's flags as it is opened, which is no other
    /// mark; one taken off is put on again. And a disk that keeps no marks is not watched for good.
    #[test]
    fn only_a_mark_that_is_not_pills_is_marked_over() {
        let dir = scratch("marks");
        let now = Instant::now();
        let (active, to) = left_one(&dir, now);
        let shelf = Shelf::default();
        grow(&to);
        settle(&active, &RUNNING, now, &shelf);
        let opened = "01c1;00000001;Pill;0F6A1C2E-1111-4A3B-9C2D-123456789ABC";
        shelf.put(&to, opened);
        settle(&active, &RUNNING, now, &shelf);
        assert_eq!(shelf.on.lock().unwrap()[&to], opened.as_bytes());
        assert_eq!(shelf.made().len(), 1);
        shelf.on.lock().unwrap().clear();
        settle(&active, &RUNNING, now, &shelf);
        assert_eq!(shelf.by_pill(&to), Some(true));

        // Nothing is read, or another's is read and Pill's does not stay.
        for read in [None, Some(false)] {
            let _ = std::fs::remove_file(&to);
            let (active, to) = left_one(&dir, now);
            grow(&to);
            let none_kept = With(|_: &Path| read, |_: &Path| {});
            settle(&active, &RUNNING, now, &none_kept);
            settle(&active, &RUNNING, now + STILL_FOR / 2, &none_kept);
            assert_eq!(held(&active).len(), 1, "{read:?}");
            settle(&active, &RUNNING, now + STILL_FOR, &none_kept);
            assert!(held(&active).is_empty(), "{read:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[cfg(unix)]
    fn a_file_deleted_or_replaced_while_watched_is_let_go_of_and_another_never_marked() {
        let dir = scratch("replaced");
        let now = Instant::now();
        for replaced in [false, true] {
            let (active, to) = left_one(&dir, now);
            let shelf = Shelf::default();
            grow(&to);
            settle(&active, &RUNNING, now, &shelf);
            assert_eq!(shelf.made(), std::slice::from_ref(&to));
            if replaced {
                // Made while the first is there, so that it cannot be given its number.
                let other = dir.join("mine.html");
                std::fs::write(&other, b"more").unwrap();
                std::fs::rename(&other, &to).unwrap();
            } else {
                std::fs::remove_file(&to).unwrap();
            }
            shelf.on.lock().unwrap().clear();
            settle(&active, &RUNNING, now, &shelf);
            assert!(held(&active).is_empty(), "at once ({replaced})");
            assert_eq!((shelf.by_pill(&to), shelf.made().len()), (None, 1), "the person's own is not marked ({replaced})");
            // Its name is taken no longer than the file is there.
            let _ = std::fs::remove_file(&to);
            assert_eq!(begun(&active, "main", &dir, 0..1), [to]);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[cfg(unix)]
    fn a_link_or_a_folder_where_a_download_goes_is_not_the_download() {
        let dir = scratch("links");
        let now = Instant::now();
        let theirs = dir.join("theirs.txt");
        std::fs::write(&theirs, b"x").unwrap();
        let marks = With(|p: &Path| panic!("{}", p.display()), |p: &Path| panic!("{}", p.display()));
        for (n, target) in [Some(theirs.clone()), Some(dir.join("nowhere")), None].into_iter().enumerate() {
            let (active, to) = left_one(&dir, now);
            match &target {
                Some(target) => std::os::unix::fs::symlink(target, &to).unwrap(),
                None => std::fs::create_dir(&to).unwrap(),
            }
            settle(&active, &RUNNING, now, &marks);
            assert!(held(&active).is_empty(), "{n}");
            let _ = std::fs::remove_file(&to);
        }
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&theirs, b"x").unwrap();
        // One put in the place of the file watched.
        let (active, to) = left_one(&dir, now);
        grow(&to);
        settle(&active, &RUNNING, now, &Shelf::default());
        std::fs::remove_file(&to).unwrap();
        std::os::unix::fs::symlink(&theirs, &to).unwrap();
        settle(&active, &RUNNING, now, &marks);
        assert!(held(&active).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn once_quitting_nothing_late_is_forgotten_however_the_two_meet() {
        let dir = scratch("quitting-held");
        let now = Instant::now();
        let (active, _) = left_one(&dir, now);
        let late = now + LEFT_WAIT;
        settle(&active, &AtomicBool::new(true), late, &Shelf::default());
        assert_eq!(held(&active).len(), 1);
        // Pill quits while a watch waits for the list: whether it does is asked once the list is had, not before.
        let quitting = AtomicBool::new(false);
        std::thread::scope(|threads| {
            let list = held(&active);
            let settles = threads.spawn(|| settle(&active, &quitting, late, &Shelf::default()));
            std::thread::sleep(Duration::from_millis(50));
            assert!(!settles.is_finished(), "it waits for the list");
            quitting.store(true, Ordering::SeqCst);
            drop(list);
        });
        assert_eq!(held(&active).len(), 1, "kept for the last look");
        settle(&active, &RUNNING, late, &Shelf::default());
        assert!(held(&active).is_empty(), "forgotten where Pill goes on");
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
            let shelf = Shelf::default();
            settle(&active, &quitting, Instant::now(), &shelf);
            assert_eq!(shelf.made(), if watch_closed { vec![open] } else { vec![] });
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
        let shelf = Shelf::default();
        let finish = |marks: &Shelf| look_at_left(&active, Instant::now(), marks, |_| false);
        let to = begun(&active, "main", &dir, 0..3);
        leave(&active, None, Instant::now());
        make_late(&active);
        finish(&shelf);
        assert_eq!(held(&active).len(), 3, "none is on disk, none is forgotten");
        // With no watch: the last pass alone.
        std::fs::write(&to[0], b"x").unwrap();
        finish(&shelf);
        assert_eq!(shelf.made(), to[..1]);
        assert_eq!(held(&active).len(), 2);
        // On disk as Pill began to quit, and ended by WebKit since: marked again, however long it stood still.
        std::fs::write(&to[1], b"x").unwrap();
        settle(&active, &quitting, Instant::now(), &shelf);
        settle(&active, &quitting, Instant::now() + STILL_FOR, &shelf);
        assert_eq!(held(&active).len(), 2, "kept until the last look");
        shelf.put(&to[1], WEBKITS);
        // With a watch that runs: it forgets none meanwhile, and ends with the last look.
        std::thread::scope(|threads| {
            threads.spawn(|| watch(&active, &watching, &quitting, Duration::from_millis(1), Instant::now, &shelf));
            std::thread::sleep(Duration::from_millis(20));
            std::fs::write(&to[2], b"x").unwrap();
            std::thread::sleep(Duration::from_millis(20));
            assert_eq!(held(&active).len(), 2);
            finish(&shelf);
        });
        assert!(held(&active).is_empty());
        assert!(to.iter().all(|to| shelf.by_pill(to) == Some(true)));
        // Nothing left: nothing asked, nothing marked. One whose window is open is nobody's to mark.
        begun(&active, "main", &dir, 3..4);
        std::fs::write(dir.join("3.html"), b"x").unwrap();
        look_at_left(&active, Instant::now(), &With(|p: &Path| panic!("{}", p.display()), |p: &Path| panic!("{}", p.display())), |_| false);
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
        let read = |_: &Path| {
            assert_eq!(active.try_lock().expect("the list is let go while a mark is read").len(), 1);
            None
        };
        let mark = |path: &Path| {
            // Held here, this would be refused (and `lock` would never return).
            let mut list = active.try_lock().expect("the list is let go while a file is marked");
            assert_eq!(list.len(), 1, "not forgotten before it is marked");
            // Meanwhile its own end is told, and another download takes its name and address: that one is not forgotten.
            let old = list.remove(0);
            list.push(Download { id: old.id + 1_000_000, window: "main".to_owned(), from: old.from, to: path.to_owned(), left: old.left, seen: None });
            asked.set(asked.get() + 1);
        };
        look_at_left(&active, Instant::now(), &With(read, mark), |_| false);
        assert_eq!(asked.get(), 1);
        assert_eq!(held(&active).iter().map(|d| (d.window.as_str(), d.seen)).collect::<Vec<_>>(), [("main", None)], "nor taken for the first");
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
        let (base, looks) = (Instant::now(), AtomicU64::new(0));
        watch(&active, &watching, &quitting, Duration::ZERO, || base + Duration::from_secs(looks.fetch_add(1, Ordering::SeqCst)), &Shelf::default());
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
                                // Gone once marked: let go of at the next look.
                                let mark = |path: &Path| {
                                    assert_eq!(now_watching.fetch_add(1, Ordering::SeqCst), 0, "one watch at a time");
                                    marked.lock().unwrap().push(path.to_owned());
                                    std::fs::remove_file(path).unwrap();
                                    now_watching.fetch_sub(1, Ordering::SeqCst);
                                };
                                watch(active, watching, quitting, Duration::ZERO, Instant::now, &With(|_: &Path| None, mark));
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
        assert!(held(&ACTIVE).iter().all(|d| d.to != to[0] || d.seen.is_some()), "looked at, and kept for the last look");
        assert!(QUITTING.load(Ordering::SeqCst));
        assert!(!starts_watch(&ACTIVE, &AtomicBool::new(false), &QUITTING), "none is started, one still left or not");
        // The other comes while the hub stops.
        std::fs::write(&to[1], b"x").unwrap();
        finish_quitting();
        assert!(held(&ACTIVE).is_empty());
        let mark = if cfg!(target_os = "macos") { Some(true) } else { None };
        assert_eq!((marked_by_pill(&to[0]), marked_by_pill(&to[1])), (mark, mark));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_window_that_closes_is_told_of_and_quitting_too() {
        let main = include_str!("main.rs");
        let closed = &main[main.find("RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } => {").unwrap()..];
        assert!(closed[..closed.find("\n        }").unwrap()].contains("downloads::window_closed(&label);"));
        let exit = &main[main.find("RunEvent::Exit => {").unwrap()..];
        let at = |what: &str| exit.find(what).expect(what);
        assert!(at("downloads::quitting();") < at("stop_hub(&shell);"), "before the wait for the hub");
        assert!(at("stop_hub(&shell);") < at("downloads::finish_quitting();"), "and after it");
        assert!(at("downloads::finish_quitting();") < at("hand_over(&shell);"), "before another Pill may save anything");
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
        assert!(code.matches("eprintln!(").count() == 4 && !code.contains("{url") && !code.contains("{path") && !code.contains("{name"));
    }
}
