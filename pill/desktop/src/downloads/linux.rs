//! Linux: what Pill's windows save and where a `blob:` goes, held on WebKitGTK itself.
//!
//! Every window shares one `WebKitWebContext`, and a download is heard there, not on a window: so the context is given
//! one handler, once, for its life, and each download is judged by the window it came from (`Page`). One from a window
//! never made known here (the page saying Pill could not start) or since closed is refused.
//!
//! WebKitGTK asks whether a page may navigate before an `<a download>` saves, and wry's handler can only say yes (and
//! a `blob:` page of the hub's origin is drawn in the window) or no (and the download is gone). A window's question is
//! taken over here, by the same rules (`crate::follow`), with the third answer WebKitGTK has: a `blob:` the hub's page
//! made becomes a download, under the name the link gave it, and is never a page.
//!
//! It asks the same of a frame inside the page, and says which it is only from 2.56 on (`is_window`). Told, the window
//! goes by `crate::follow` and a frame loads in place what it may (`crate::loads_in_frame`). Not told:
//!
//! - What a frame may load and no press asked for is let go on, and a load of the window's own is ended before anything
//!   of it is shown: its answer is refused, which is told of as failed for the window alone, and it opens outside then.
//!   That site is asked once. Nothing of the app's sends the window off the hub: its links go another way (`outside`).
//! - An empty page has no answer to refuse, so a window sent to `about:blank` is put back on its page.
//! - A link pressed in a frame, which may as well be the window's, opens outside at once, but for one within a page a
//!   frame is on (`#part`).
//!
//! Told or not, nothing a frame may ask opens outside with no press.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{c_void, CStr};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

use gtk::glib;
use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use tauri::Url;
use webkit2gtk::{
    DownloadExt, LoadEvent, NavigationAction, NavigationPolicyDecision, NavigationPolicyDecisionExt, NavigationType, NetworkError, PolicyDecisionExt, PolicyDecisionType, ResponsePolicyDecision, ResponsePolicyDecisionExt, SettingsExt,
    URIRequestExt, WebContext, WebContextExt, WebView, WebViewExt,
};

use super::{begin, end, ACTIVE};
use crate::NavAction;

/// A window on the hub's page: its web view, its label, the hub's port and the person's Downloads folder.
struct Page {
    view: glib::WeakRef<WebView>,
    window: String,
    port: u16,
    dir: PathBuf,
}

thread_local! {
    /// The main thread's alone, as GTK is.
    static PAGES: RefCell<Vec<Page>> = const { RefCell::new(Vec::new()) };
    /// The contexts that have the handler.
    static HELD: RefCell<Vec<glib::WeakRef<WebContext>>> = const { RefCell::new(Vec::new()) };
}

/// Holds a new window to the rules: `page` is the hub's port and the Downloads folder of one on the hub's page, None of
/// one that saves nothing. On the main thread.
pub fn hold(view: &WebView, window: &str, page: Option<(u16, PathBuf)>) {
    hold_opening(view, window, page, crate::loads_in_frame, crate::open_outside);
}

/// [`hold`], with what a frame may load said by `loads` and what goes outside handed to `open`.
fn hold_opening(view: &WebView, window: &str, page: Option<(u16, PathBuf)>, loads: impl Fn(&Url, u16) -> bool + Copy + 'static, open: impl Fn(&str) + Copy + 'static) {
    if let Some(context) = view.context() {
        hold_context(&context);
    }
    if let Some((port, dir)) = page {
        PAGES.with_borrow_mut(|pages| {
            pages.retain(|p| p.view.upgrade().is_some());
            pages.push(Page { view: view.downgrade(), window: window.to_owned(), port, dir });
        });
        // A page may ask for a window only as the person presses: more would be every framed site's to use too. Pill's own
        // links need it not (`outside`). Off as WebKitGTK has it, and said here so that it stays so whatever wry sets.
        if let Some(settings) = WebViewExt::settings(view) {
            settings.set_javascript_can_open_windows_automatically(false);
        }
        take_navigation(view, port, loads, open);
    }
}

/// The window a download came from, when it is one on the hub's page and still open.
fn page_of(download: &webkit2gtk::Download) -> Option<(String, u16, PathBuf)> {
    let from = download.web_view()?;
    PAGES.with_borrow(|pages| pages.iter().find(|p| p.view.upgrade().as_ref() == Some(&from)).map(|p| (p.window.clone(), p.port, p.dir.clone())))
}

fn hold_context(context: &WebContext) {
    let new = HELD.with_borrow_mut(|held| {
        held.retain(|c| c.upgrade().is_some());
        let new = !held.iter().any(|c| c.upgrade().as_ref() == Some(context));
        if new {
            held.push(context.downgrade());
        }
        new
    });
    if !new {
        return;
    }
    context.connect_download_started(|_, download| {
        // Asked once the answer's head is in, before a byte is on disk. `true`: decided here, whatever was decided.
        download.connect_decide_destination(|download, suggested| {
            let to = || {
                let url = Url::parse(&download.request()?.uri()?).ok()?;
                let (window, port, dir) = page_of(download)?;
                let to = begin(&ACTIVE, &window, &url, port, &dir, std::path::Path::new(suggested))?;
                Some((url, to))
            };
            let Some((url, to)) = to() else {
                eprintln!("pill-desktop: a download was refused");
                download.cancel();
                return true;
            };
            download.connect_failed(|_, _| eprintln!("pill-desktop: a download did not finish"));
            // Told of a failure too, after it.
            let whole = to.clone();
            download.connect_finished(move |_| {
                end(&ACTIVE, &url, Some(&whole));
            });
            // An address, percent-encoded, as this WebKitGTK API takes one: a `#` or `%` in a name stays in it.
            download.set_destination(&crate::files_native::file_uri(&to));
            true
        });
    });
}

/// The most pages of frames remembered (`Seen::framed`).
const MOST_FRAMED: usize = 32;

/// What a window's navigations have come to, as far as the next one needs it.
#[derive(Default)]
struct Seen {
    /// The addresses frames were answered from, with no `#part`, the newest last.
    framed: VecDeque<String>,
    /// The address last said no to: opened outside then, or let go nowhere. WebKit may tell of that load as failed.
    refused: Option<String>,
    /// Where the app was as a frame, or the window, went to an empty page.
    home: Option<String>,
}

impl Seen {
    fn frame_at(&mut self, uri: &str) {
        let page = without_part(uri);
        if self.framed.iter().any(|at| at == page) {
            return;
        }
        if self.framed.len() == MOST_FRAMED {
            self.framed.pop_front();
        }
        self.framed.push_back(page.to_owned());
    }

    /// Whether `uri` is a part of a page a frame is on, or was.
    fn part_of_a_frame(&self, uri: &str) -> bool {
        uri.contains('#') && self.framed.iter().any(|at| at == without_part(uri))
    }
}

fn without_part(uri: &str) -> &str {
    uri.split_once('#').map_or(uri, |(page, _)| page)
}

/// A navigation WebKit asks about.
#[derive(Debug, Clone, Copy)]
struct Asked<'a> {
    url: &'a Url,
    /// Whether it is the window's own; None where WebKit does not say.
    window: Option<bool>,
    /// The person pressed something for it, just before.
    pressed: bool,
    /// It is a link's, pressed or clicked by a script.
    link: bool,
    /// It leads to a part of a page a frame is on.
    part: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// Let go on. Should it be the window's own after all, its answer is refused.
    Load,
    /// Held to the window's rules (`crate::follow`), which may open it outside.
    Follow,
    Nowhere,
}

fn judge(asked: Asked, port: u16, loads: impl Fn(&Url, u16) -> bool) -> Verdict {
    if asked.window == Some(true) {
        return Verdict::Follow;
    }
    let may_be_the_windows = asked.window.is_none() && asked.link && asked.pressed && !asked.part && !crate::is_hub_page(asked.url, port);
    if loads(asked.url, port) && !may_be_the_windows {
        return Verdict::Load;
    }
    if !asked.pressed && crate::allow_navigation(asked.url, port) == NavAction::OpenOutside {
        return Verdict::Nowhere;
    }
    Verdict::Follow
}

/// Whether a navigation is the window's own, where this WebKitGTK says (2.56 on). Looked up by name, as Pill is built
/// for older ones and runs on them; None there.
fn is_window(action: &NavigationAction) -> Option<bool> {
    type Frame = unsafe extern "C" fn(*const c_void) -> *const c_void;
    type IsMain = unsafe extern "C" fn(*const c_void) -> glib::ffi::gboolean;
    static ASKS: OnceLock<Option<(Frame, IsMain)>> = OnceLock::new();
    let (frame, is_main) = (*ASKS.get_or_init(|| {
        let find = |name: &CStr| {
            // SAFETY: a name looked up among the libraries already loaded.
            let at = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
            (!at.is_null()).then_some(at)
        };
        let (frame, is_main) = (find(c"webkit_navigation_action_get_target_frame_info")?, find(c"webkit_frame_info_is_main_frame")?);
        // SAFETY: WebKitGTK's functions of those names, of these types: each takes the one pointer.
        Some(unsafe { (std::mem::transmute::<*mut c_void, Frame>(frame), std::mem::transmute::<*mut c_void, IsMain>(is_main)) })
    }))?;
    let action: *const webkit2gtk::ffi::WebKitNavigationAction = action.to_glib_none().0;
    // SAFETY: a live action; the frame it answers with is its own, or null for none.
    unsafe {
        let frame = frame(action.cast());
        (!frame.is_null()).then(|| is_main(frame) != glib::ffi::GFALSE)
    }
}

/// Answers the window's navigations in place of wry's handler, which is there already and would answer first.
fn take_navigation(view: &WebView, port: u16, loads: impl Fn(&Url, u16) -> bool + Copy + 'static, open: impl Fn(&str) + Copy + 'static) {
    // SAFETY: a signal's id read by its name on the web view's own class, and the handlers of that one signal on that
    // one live object blocked, on the main thread.
    unsafe {
        let signal = glib::gobject_ffi::g_signal_lookup(c"decide-policy".as_ptr(), glib::translate::IntoGlib::into_glib(view.type_()));
        glib::gobject_ffi::g_signal_handlers_block_matched(
            view.as_ptr().cast(),
            glib::gobject_ffi::G_SIGNAL_MATCH_ID,
            signal,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
    let seen = Rc::<RefCell<Seen>>::default();
    let seen_at_policy = seen.clone();
    view.connect_decide_policy(move |view, decision, kind| {
        let seen = &seen_at_policy;
        if let Some(response) = decision.downcast_ref::<ResponsePolicyDecision>() {
            let uri = response.request().and_then(|request| request.uri());
            if !response.is_main_frame_main_resource() {
                if let Some(uri) = uri {
                    seen.borrow_mut().frame_at(&uri);
                }
                return false;
            }
            let off = !uri.is_some_and(|uri| on_hub(&uri, port));
            if off {
                decision.ignore();
            }
            return off;
        }
        let Some(action) = decision.downcast_ref::<NavigationPolicyDecision>().and_then(|d| d.navigation_action()) else { return false };
        let pressed = action.is_user_gesture();
        if kind == PolicyDecisionType::NewWindowAction {
            // A link for a window of its own. WebKit asks only for one pressed, as pages may open no window without
            // (`hold_opening`); were they let, it would ask for one a script clicked too, and this says no. The rest is
            // `crate::answer_new_window`'s to say, asked next.
            if !pressed {
                decision.ignore();
            }
            return !pressed;
        }
        let Some(uri) = action.request().and_then(|request| request.uri()) else { return false };
        let Ok(url) = Url::parse(&uri) else {
            decision.ignore();
            return true;
        };
        let link = action.navigation_type() == NavigationType::LinkClicked;
        let verdict = judge(Asked { url: &url, window: is_window(&action), pressed, link, part: seen.borrow().part_of_a_frame(&uri) }, port, loads);
        let went = match verdict {
            Verdict::Load => NavAction::Allow,
            Verdict::Follow => crate::follow(&url, port, open),
            Verdict::Nowhere => NavAction::Block,
        };
        {
            let mut seen = seen.borrow_mut();
            match went {
                NavAction::Allow | NavAction::Download => {
                    seen.refused.take_if(|refused| refused.as_str() == uri.as_str());
                }
                NavAction::OpenOutside | NavAction::Block => seen.refused = Some(uri.to_string()),
            }
            if url.scheme() == "about" {
                seen.home = view.uri().map(String::from).filter(|at| is_app(at, port));
            }
        }
        match went {
            NavAction::Allow => decision.use_(),
            NavAction::Download => decision.download(),
            NavAction::OpenOutside | NavAction::Block => decision.ignore(),
        }
        true
    });
    // The window's own loads alone: one off the hub, refused above or never answered. No error page is put in its place.
    // One the question before was answered no to has opened already, or is to go nowhere (a hub's link that led off the
    // hub, say); one another load took the place of, or a stop ended, was not to be opened.
    let seen_at_failure = seen.clone();
    view.connect_load_failed(move |_, _, uri, error| {
        let off = !on_hub(uri, port);
        let refused = seen_at_failure.borrow_mut().refused.take_if(|refused| refused.as_str() == uri).is_some();
        if off && !refused && !error.matches(NetworkError::Cancelled) {
            if let Ok(url) = Url::parse(uri) {
                crate::follow(&url, port, open);
            }
        }
        off
    });
    // The window alone again. What has an answer never gets here off the hub; an empty page has none, and there is no
    // way back from one: the app is put back where it was, once WebKit is done with this.
    view.connect_load_changed(move |view, event| {
        if event != LoadEvent::Committed || view.uri().is_some_and(|uri| on_hub(&uri, port)) {
            return;
        }
        eprintln!("pill-desktop: a window left its page, and was put back");
        let home = seen.borrow_mut().home.take().unwrap_or_else(|| format!("{}/", crate::script::origin(port)));
        let view = view.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(view) = view.upgrade() {
                view.load_uri(&home);
            }
        });
    });
}

/// Whether an address is the app's own page: the hub's origin, and no file or sandbox page of it.
fn is_app(uri: &str, port: u16) -> bool {
    Url::parse(uri).is_ok_and(|url| crate::is_hub_page(&url, port) && !crate::host_proof::under_not_the_app(&url))
}

fn on_hub(uri: &str, port: u16) -> bool {
    Url::parse(uri).is_ok_and(|url| crate::is_hub_page(&url, port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    /// A stand-in hub: its page at `/`, a file's stream, and anything else as an attachment (which must not be saved).
    fn serve() -> u16 {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                        head.push(byte[0]);
                    }
                    let head = String::from_utf8_lossy(&head).into_owned();
                    let path = head.split(' ').nth(1).unwrap_or("/").to_owned();
                    let (headers, body) = match path.as_str() {
                        "/" => ("Content-Type: text/html\r\n".to_owned(), "<!doctype html><title>app</title><body>app"),
                        p if p.starts_with("/files/stream/") => ("Content-Type: text/plain\r\nContent-Disposition: attachment; filename=\"from hub.txt\"\r\n".to_owned(), "streamed"),
                        _ => ("Content-Type: text/plain\r\nContent-Disposition: attachment; filename=\"secret.txt\"\r\n".to_owned(), "secret"),
                    };
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                });
            }
        });
        port
    }

    /// Runs GTK until `done`, ten seconds at most; whether it came.
    fn until(done: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while !done() {
            if start.elapsed() > Duration::from_secs(10) {
                return false;
            }
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    fn settle() {
        let start = Instant::now();
        until(|| start.elapsed() > Duration::from_millis(700));
    }

    fn run(view: &WebView, js: &str) {
        view.evaluate_javascript(js, None, None, None::<&gtk::gio::Cancellable>, |_| {});
    }

    fn files(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// A window as wry leaves it: its own navigation handler first, which says no.
    fn window(context: &WebContext) -> (gtk::Window, WebView, Rc<Cell<u32>>) {
        let view = WebView::builder().web_context(context).build();
        let asked = Rc::new(Cell::new(0));
        let count = asked.clone();
        view.connect_decide_policy(move |_, decision, kind| {
            if kind != PolicyDecisionType::NavigationAction {
                return false;
            }
            count.set(count.get() + 1);
            decision.ignore();
            true
        });
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.add(&view);
        window.show_all();
        (window, view, asked)
    }

    fn load(view: &WebView, port: u16) {
        view.load_uri(&format!("http://127.0.0.1:{port}/"));
        assert!(until(|| view.title().is_some_and(|t| t == "app") && !view.is_loading()), "the page loads");
    }

    const CLICK: &str = "var click = (href, name) => { const a = document.createElement('a'); a.href = href; if (name !== null) a.download = name; document.body.append(a); a.click(); a.remove(); };";

    /// The real WebKitGTK. Needs a display (`xvfb-run`): with none there is nothing to test and it says so. One test:
    /// GTK is one thread's alone.
    #[test]
    fn the_real_web_view_is_held() {
        if gtk::init().is_err() {
            eprintln!("skipped: no display");
            return;
        }
        a_blob_is_saved_and_never_a_page_and_nothing_else_is_saved();
        a_frame_loads_in_place_and_a_link_opens_outside_once();
        a_frame_opens_nothing_and_reaches_nothing_here_without_a_press();
        a_window_sent_to_an_empty_page_is_put_back();
        crate::offstage::platform::real::a_file_is_drawn_apart_and_stopped_when_its_time_is_up();
        crate::offstage::platform::real::the_apps_own_script_draws_and_the_most_there_may_be_holds_nothing_up();
    }

    /// What WebKit says of a navigation, and what comes of it. The real one below is told of no frame before 2.56.
    #[test]
    fn a_frames_navigation_is_told_from_the_windows() {
        const PORT: u16 = 7420;
        let said = |uri: &str, window: Option<bool>, pressed: bool, link: bool, part: bool| judge(Asked { url: &Url::parse(uri).unwrap(), window, pressed, link, part }, PORT, crate::loads_in_frame);
        for bits in 0..8 {
            let (pressed, link, part) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            // The window, known to be: its own rules, whatever was pressed. No request leaves, and no empty page comes.
            for uri in ["https://example.com/", "http://example.com/", "about:blank", "about:srcdoc", "mailto:someone@example.com", "http://127.0.0.1:7420/"] {
                assert_eq!(said(uri, Some(true), pressed, link, part), Verdict::Follow, "{uri}");
            }
            // A frame, known to be: a page in place, pressed or not.
            for uri in ["https://example.com/", "about:blank", "http://127.0.0.1:7420/sandbox/frame.html"] {
                assert_eq!(said(uri, Some(false), pressed, link, part), Verdict::Load, "{uri}");
            }
            // A frame, or it may be one: nothing opens outside with no press, and nothing else here is reached.
            for (uri, window) in ["mailto:someone@example.com", "http://example.com/", "http://127.0.0.1:7421/"].iter().flat_map(|uri| [(uri, None), (uri, Some(false))]) {
                assert_eq!(said(uri, window, pressed, link, part), if pressed { Verdict::Follow } else { Verdict::Nowhere }, "{uri}");
            }
            // It may be the window's: a link pressed opens outside at once, unless it leads within a frame's page.
            assert_eq!(said("https://example.com/a#b", None, pressed, link, part), if pressed && link && !part { Verdict::Follow } else { Verdict::Load });
            assert_eq!(said("http://127.0.0.1:7420/#/inbox", None, pressed, link, part), Verdict::Load);
        }
    }

    #[test]
    fn a_part_of_a_frames_page_is_known() {
        let mut seen = Seen::default();
        seen.frame_at("https://example.com/doc?a=1#top");
        assert!(seen.part_of_a_frame("https://example.com/doc?a=1#part") && seen.part_of_a_frame("https://example.com/doc?a=1#"));
        for uri in ["https://example.com/doc?a=1", "https://example.com/doc#part", "https://example.com/other#part"] {
            assert!(!seen.part_of_a_frame(uri), "{uri}");
        }
        for n in 0..100 {
            seen.frame_at(&format!("https://example.com/{n}"));
            seen.frame_at(&format!("https://example.com/{n}#again"));
        }
        assert!(seen.framed.len() == MOST_FRAMED && seen.part_of_a_frame("https://example.com/99#x") && !seen.part_of_a_frame("https://example.com/doc?a=1#part"));
    }

    thread_local! {
        /// What went outside.
        static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// A site answering every address with `body` (`/away?<address>` with the way there), and the addresses it was asked for.
    fn site(headers: String, body: String) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = std::sync::Arc::<std::sync::Mutex<Vec<String>>>::default();
        let hits = asked.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (headers, body, hits) = (headers.clone(), body.clone(), hits.clone());
                std::thread::spawn(move || {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                        head.push(byte[0]);
                    }
                    let path = String::from_utf8_lossy(&head).split(' ').nth(1).unwrap_or("").to_owned();
                    hits.lock().unwrap().push(path.clone());
                    if let Some(to) = path.strip_prefix("/away?") {
                        let _ = write!(stream, "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        return;
                    }
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                });
            }
        });
        (port, asked)
    }

    /// A page of the hub's in a window held as Pill's are, what goes outside in `OPENED`. `loads`: what a frame may load.
    fn held_page(context: &WebContext, port: u16, loads: impl Fn(&Url, u16) -> bool + Copy + 'static) -> (gtk::Window, WebView, Rc<Cell<u32>>) {
        let (shown, view, asked) = window(context);
        // wry's answer to an ask for a window.
        let record = |url: &str| OPENED.with_borrow_mut(|opened| opened.push(url.to_owned()));
        view.connect_create(move |_, action| {
            let url = Url::parse(&action.request()?.uri()?).ok()?;
            let _: tauri::webview::NewWindowResponse<tauri::Wry> = crate::answer_new_window(&url, port, record);
            None
        });
        // As if wry had let pages open windows by themselves: holding the window takes it back.
        let settings = WebViewExt::settings(&view).unwrap();
        settings.set_javascript_can_open_windows_automatically(true);
        hold_opening(&view, "webkit-frames", Some((port, std::env::temp_dir())), loads, record);
        assert!(!settings.is_javascript_can_open_windows_automatically());
        load(&view, port);
        (shown, view, asked)
    }

    /// The sites here have no certificate: these are let load as `https` ones are.
    fn loads_here(url: &Url, port: u16) -> bool {
        crate::loads_in_frame(url, port) || (url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))
    }

    fn opened() -> Vec<String> {
        OPENED.with_borrow_mut(std::mem::take)
    }

    /// A port nothing listens on.
    fn closed() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
    }

    /// The hub's page: its title says what a frame last told it.
    const APP: &str = "<!doctype html><title>app</title><body><script>onmessage = (e) => { document.title = e.data; };</script>";

    /// `run` acts as the person's press does (WebKitGTK's `evaluate_javascript`), so what no press asked for is run by
    /// a timer that outlasts it.
    fn unpressed(js: &str) -> String {
        format!("setTimeout(() => {{ {js} }}, 2500)")
    }

    fn wait(ms: u64) {
        let start = Instant::now();
        until(|| start.elapsed() > Duration::from_millis(ms));
    }

    fn a_frame_loads_in_place_and_a_link_opens_outside_once() {
        let framed = "<iframe id=a src='about:blank'></iframe><iframe id=b srcdoc='<p>made</p>'></iframe><script>onload = () => parent.postMessage(location.pathname + ' ' + b.contentDocument.body.textContent, '*'); onmessage = () => { location.href = '/next'; };</script>";
        let (other, other_asked) = site(String::new(), framed.to_owned());
        let (kept_out, kept_out_asked) = site(String::new(), String::new());
        let (port, _) = site(format!("Content-Security-Policy: frame-src http://127.0.0.1:{other}\r\n"), APP.to_owned());
        let (shown, view, asked) = held_page(&WebContext::new_ephemeral(), port, loads_here);
        let page = view.uri();
        let title = |want: &str| until(|| view.title().is_some_and(|t| t == want));

        // A frame, the ones in it, and where it goes next: all in place.
        run(&view, &format!("var f = document.createElement('iframe'); f.src = 'http://127.0.0.1:{other}/live'; document.body.append(f)"));
        assert!(title("/live made"), "{:?}", view.title());
        run(&view, "f.contentWindow.postMessage('', '*')");
        assert!(title("/next made"), "{:?}", view.title());
        // A site the page's policy does not name is never asked for.
        run(&view, &format!("var g = document.createElement('iframe'); g.src = 'http://127.0.0.1:{kept_out}/'; document.body.append(g)"));
        settle();
        assert!(kept_out_asked.lock().unwrap().is_empty());
        assert_eq!((opened(), view.uri()), (vec![], page.clone()));

        // The window itself goes nowhere: what a script sends it to, or a click, opens outside, once.
        run(&view, "document.title = 'app'");
        assert!(title("app"));
        let closed = closed();
        for (js, to) in [
            (format!("location.href = 'http://127.0.0.1:{other}/scripted'"), format!("http://127.0.0.1:{other}/scripted")),
            (format!("location.href = 'https://127.0.0.1:{closed}/'"), format!("https://127.0.0.1:{closed}/")),
            (format!("{CLICK} click('http://127.0.0.1:{other}/clicked', null)"), format!("http://127.0.0.1:{other}/clicked")),
            // One the frame is on, but for the part.
            (format!("{CLICK} click('http://127.0.0.1:{other}/next', null)"), format!("http://127.0.0.1:{other}/next")),
            (format!("var a = document.createElement('a'); a.href = 'http://127.0.0.1:{other}/blank'; a.target = '_blank'; a.rel = 'noopener noreferrer'; document.body.append(a); a.click()"), format!("http://127.0.0.1:{other}/blank")),
            (format!("window.open('http://127.0.0.1:{other}/opened', '_blank', 'noopener,noreferrer')"), format!("http://127.0.0.1:{other}/opened")),
            // The hub's own links that lead off it, pressed and not; and the same again.
            (format!("{CLICK} click('/away?http://127.0.0.1:{other}/led', null)"), format!("http://127.0.0.1:{other}/led")),
            (format!("{CLICK} click('/away?http://127.0.0.1:{other}/led', null)"), format!("http://127.0.0.1:{other}/led")),
            (unpressed(&format!("location.href = '/away?http://127.0.0.1:{other}/sent'")), format!("http://127.0.0.1:{other}/sent")),
            (format!("{CLICK} click('/away?mailto:someone@example.com', null)"), "mailto:someone@example.com".to_owned()),
        ] {
            run(&view, &js);
            assert!(until(|| OPENED.with_borrow(|opened| !opened.is_empty())), "{js}");
            settle();
            assert_eq!(opened(), [to], "{js}");
            assert_eq!((view.uri(), view.title().as_deref()), (page.clone(), Some("app")), "{js}");
        }
        let hits = other_asked.lock().unwrap().clone();
        eprintln!("asked of the other site: {hits:?}");
        assert!(!hits.iter().any(|path| matches!(path.as_str(), "/clicked" | "/blank" | "/opened" | "/led")), "{hits:?}");
        run(&view, "location.href = 'ssh://example.com/'");
        settle();
        assert_eq!((opened(), view.uri(), view.title().as_deref()), (vec![], page, Some("app")), "and the rest nowhere");
        assert_eq!(asked.get(), 0, "the handler before is not asked");
        // SAFETY: a window of this test's, on its thread, used no more.
        unsafe { shown.destroy() };
    }

    /// What a framed site may do by itself, by each way there is, and what comes of it.
    fn a_frame_opens_nothing_and_reaches_nothing_here_without_a_press() {
        // Does what it is told, and says so; says too where it is, each time it loads and each time its part changes.
        let framed = "<a id=a>a</a><script>const say = (what) => parent.postMessage(what, '*'); onload = () => say('at ' + location.pathname); onhashchange = () => say('part ' + location.hash); onmessage = (e) => { (0, eval)(e.data); say('did'); };</script>";
        let (other, _) = site(String::new(), framed.to_owned());
        let (here, here_asked) = site(String::new(), String::new());
        // The hub's own policy names no `mailto:`, and WebKit holds a frame to that before it asks. A frame within the
        // framed site is held to that site's alone, so here nothing stands before what is tested.
        let (port, _) = site(format!("Content-Security-Policy: frame-src http://127.0.0.1:{other} http://127.0.0.1:{here} mailto:\r\n"), APP.to_owned());
        let title = |view: &WebView, want: &str| until(|| view.title().is_some_and(|t| t == want));

        let (shown, view, _) = held_page(&WebContext::new_ephemeral(), port, loads_here);
        let page = view.uri();
        run(&view, &format!("var f = document.createElement('iframe'); f.sandbox = 'allow-scripts allow-same-origin allow-forms allow-popups'; f.src = 'http://127.0.0.1:{other}/live'; document.body.append(f)"));
        assert!(title(&view, "at /live"), "{:?}", view.title());
        // One after another, each naming an address of its own: what opened says which did.
        let tries = [
            "location.href = 'mailto:a@example.com'",
            "a.href = 'mailto:b@example.com'; a.target = ''; a.click()",
            "a.href = 'https://example.com/c'; a.target = '_blank'; a.click()",
            "a.href = 'mailto:d@example.com'; a.target = '_blank'; a.click()",
            "for (let n = 0; n < 20; n++) window.open('https://example.com/e' + n, '_blank', 'noopener')",
            "window.open('mailto:f@example.com')",
            "const g = document.createElement('iframe'); g.src = 'mailto:g@example.com'; document.body.append(g)",
        ];
        // Told by a timer: a message sent under a press passes the press on to the frame.
        let told = format!("{}.forEach((js, n) => setTimeout(() => {{ (0, eval)(js); say('tried ' + (n + 1)); }}, n * 300))", serde_json::json!(tries));
        run(&view, &unpressed(&format!("f.contentWindow.postMessage({}, '*')", serde_json::json!(told))));
        assert!(title(&view, &format!("tried {}", tries.len())), "{:?}", view.title());
        settle();
        assert_eq!((opened(), view.uri()), (vec![], page.clone()));
        // Within its own page it goes where it likes.
        run(&view, "f.contentWindow.postMessage(\"a.href = '#there'; a.target = ''; a.click()\", '*')");
        assert!(title(&view, "part #there"), "{:?}", view.title());
        settle();
        assert_eq!((opened(), view.uri()), (vec![], page.clone()));
        // SAFETY: a window of this test's, on its thread, used no more.
        unsafe { shown.destroy() };

        // By Pill's own rule, a frame reaches no plain `http` but the hub's, whatever the page's policy names.
        let (shown, view, _) = held_page(&WebContext::new_ephemeral(), port, crate::loads_in_frame);
        run(&view, &unpressed(&format!("var f = document.createElement('iframe'); f.src = 'http://127.0.0.1:{here}/'; document.body.append(f); document.title = 'framed'")));
        assert!(title(&view, "framed"));
        settle();
        assert_eq!((opened(), here_asked.lock().unwrap().clone()), (vec![], vec![]));
        // SAFETY: as above.
        unsafe { shown.destroy() };
    }

    fn a_window_sent_to_an_empty_page_is_put_back() {
        let (port, asked) = site(String::new(), APP.to_owned());
        let (shown, view, _) = held_page(&WebContext::new_ephemeral(), port, crate::loads_in_frame);
        let page = format!("http://127.0.0.1:{port}/#/t/a");
        run(&view, "location.hash = '#/t/a'");
        assert!(until(|| view.uri().is_some_and(|uri| uri == page)), "{:?}", view.uri());
        for js in ["location.href = 'about:blank'".to_owned(), unpressed("location.href = 'about:blank'"), format!("{CLICK} click('about:blank', null)"), "location.replace('about:blank#x')".to_owned(), "location.href = 'about:srcdoc'".to_owned()] {
            let before = asked.lock().unwrap().len();
            run(&view, "document.title = 'before'");
            assert!(until(|| view.title().is_some_and(|t| t == "before")));
            run(&view, &js);
            // Loaded anew, where it was; or never left, where WebKit itself let it go nowhere.
            wait(if js.starts_with("setTimeout") { 3500 } else { 1000 });
            let after = asked.lock().unwrap().len();
            eprintln!("{js}: the page was asked for {} times more", after - before);
            assert!(until(|| !view.is_loading() && view.uri().is_some_and(|uri| uri == page)), "{js}: {:?}", view.uri());
            assert!(after - before <= 1 && view.title().is_some_and(|t| t == if after > before { "app" } else { "before" }), "{js}: {:?}, {}", view.title(), after - before);
        }
        // A frame's empty page is its own: the window stays.
        let before = asked.lock().unwrap().len();
        run(&view, "document.title = 'before'; var f = document.createElement('iframe'); f.src = 'about:blank'; document.body.append(f); f.onload = () => { document.title = 'framed'; }; f.contentWindow.location.href = 'about:blank'");
        assert!(until(|| view.title().is_some_and(|t| t == "framed")), "{:?}", view.title());
        settle();
        assert_eq!((opened(), asked.lock().unwrap().len(), view.uri().as_deref()), (vec![], before, Some(page.as_str())));
        // SAFETY: a window of this test's, on its thread, used no more.
        unsafe { shown.destroy() };
    }

    fn a_blob_is_saved_and_never_a_page_and_nothing_else_is_saved() {
        let dir = std::env::temp_dir().join(format!("pill-downloads-webkit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let port = serve();
        let context = WebContext::new_ephemeral();
        let (shown, view, asked) = window(&context);
        hold(&view, "webkit-main", Some((port, dir.clone())));
        load(&view, port);
        assert_eq!(asked.get(), 0, "the handler before is not asked");
        let page = view.uri();

        // Bytes the page holds, saved by a link: under the link's name, one with what an address escapes.
        run(&view, &format!("{CLICK} click(URL.createObjectURL(new Blob(['<b>one</b>'], {{type: 'text/html'}})), 'my réport #1 100%.html')"));
        let saved = dir.join("my réport #1 100%.html");
        assert!(until(|| std::fs::read(&saved).is_ok_and(|b| b == b"<b>one</b>")), "{:?}", files(&dir));
        assert!(until(|| super::super::held(&ACTIVE).iter().all(|d| d.window != "webkit-main")), "told of its end");

        // The hub's own stream.
        run(&view, &format!("{CLICK} click('/files/stream/{}', '')", "ab".repeat(16)));
        assert!(until(|| files(&dir).iter().any(|n| n.starts_with("from hub") && std::fs::read(dir.join(n)).is_ok_and(|b| b == b"streamed"))), "{:?}", files(&dir));

        // The window sent to a `blob:` page of the hub's origin: it never leaves its page, nor does its script run.
        let before = files(&dir).len();
        run(&view, "window.name = 'before'; location.href = URL.createObjectURL(new Blob(['<title>blob</title><script>window.name = \"ran\"</script>'], {type: 'text/html'}))");
        settle();
        assert_eq!((view.uri(), view.title().as_deref()), (page.clone(), Some("app")), "still the app");
        assert!(files(&dir).len() <= before + 1, "at most saved: {:?}", files(&dir));

        // An address of the hub's that is no file's, and one refused for its window: nothing is on disk.
        let before = files(&dir);
        run(&view, &format!("{CLICK} click('/pill.json', 'pill.json')"));
        settle();
        assert_eq!(files(&dir), before, "not the hub's stream");
        let (other, stranger, _) = window(&context);
        hold(&stranger, "webkit-failure", None);
        stranger.download_uri(&format!("http://127.0.0.1:{port}/files/stream/{}", "cd".repeat(16)));
        settle();
        assert_eq!(files(&dir), before, "a window that saves nothing");
        assert_eq!(view.uri(), page);
        assert!(super::super::held(&ACTIVE).iter().all(|d| !d.window.starts_with("webkit-")));

        // SAFETY: two windows of this test's, on its thread, used no more.
        unsafe {
            shown.destroy();
            other.destroy();
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
