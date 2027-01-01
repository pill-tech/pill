//! Linux: the hidden view as a WebKitGTK web view of its own, in no window.
//!
//! Each has a `WebKitWebContext` to itself: one that keeps nothing (`new_ephemeral`), with a network process and a web
//! process that are not the app's. So ending its web process ends this view's page and nothing else, and every view starts
//! from nothing. What a page might use and a drawing does not is off, and what it could ask of the person is answered no.
//!
//! It loads the one page it is given and goes nowhere after. Nothing that page names is fetched either, by its own policy;
//! should a load start all the same, the view is ended, and that load meets a proxy that is not there.

use std::cell::{Cell, RefCell};
use std::thread::LocalKey;

use gtk::glib;
use gtk::prelude::*;
use javascriptcore::ValueExt;
use webkit2gtk::{
    CacheModel, HardwareAccelerationPolicy, NavigationPolicyDecision, NavigationPolicyDecisionExt, NetworkProxyMode, NetworkProxySettings, PermissionRequestExt, PolicyDecisionExt, PolicyDecisionType, ResponsePolicyDecision,
    ResponsePolicyDecisionExt, Settings, SettingsExt, URIRequestExt, UserContentManager, UserContentManagerExt, WebContext, WebContextExt, WebView, WebViewExt, WebViewExtManual, WebsiteDataManagerExt,
};

use super::{lost, told, Desk, Fault, View, HANDLER};

/// Where nothing listens: what a load would be sent by.
const NOWHERE: &str = "http://127.0.0.1:1";

thread_local! {
    /// The main thread's alone, as GTK is.
    static DESK: RefCell<Desk<Hidden>> = const { RefCell::new(Desk::new()) };
}

#[derive(Clone)]
pub struct Hidden {
    view: WebView,
    content: UserContentManager,
}

impl View for Hidden {
    fn raise(id: u64, page: &str) -> Result<Self, Fault> {
        let context = WebContext::new_ephemeral();
        // What WebKitGTK does by now whatever it is told, and older ones only when told.
        #[allow(deprecated)]
        context.set_process_model(webkit2gtk::ProcessModel::MultipleSecondaryProcesses);
        context.set_cache_model(CacheModel::DocumentViewer);
        if let Some(data) = context.website_data_manager() {
            data.set_network_proxy_settings(NetworkProxyMode::Custom, Some(&mut NetworkProxySettings::new(Some(NOWHERE), &[])));
        }
        let content = UserContentManager::new();
        content.connect_script_message_received(Some(HANDLER), move |_, message| {
            if let Some(said) = message.js_value().filter(ValueExt::is_string) {
                told::<Self>(id, &said.to_str());
            }
        });
        if !content.register_script_message_handler(HANDLER) {
            return Err(Fault::Unavailable);
        }
        let view = WebView::new_with_context_and_user_content_manager(&context, &content);
        view.set_settings(&bare_settings());
        keep_in(&view, id);
        view.load_html(page, None);
        Ok(Self { view, content })
    }

    fn run(&self, js: &str) {
        self.view.evaluate_javascript(js, None, None, None::<&gtk::gio::Cancellable>, |_| {});
    }

    fn end(self) {
        self.content.unregister_script_message_handler(HANDLER);
        // At once, whatever it is doing: a page that never ends hears nothing it is told.
        self.view.terminate_web_process();
        // The view itself a turn later: this may be its own word of its process having gone, and it is not taken apart
        // from under that (WebKitGTK crashes, and the app with it).
        let view = self.view;
        // SAFETY: a widget of this module's own, in no window, on the main thread; nobody uses it after.
        glib::idle_add_local_once(move || unsafe { view.destroy() });
    }

    fn desk() -> &'static LocalKey<RefCell<Desk<Self>>> {
        &DESK
    }
}

/// Script, and pictures it is handed: nothing else of a browser's.
fn bare_settings() -> Settings {
    let settings = Settings::new();
    settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    settings.set_allow_file_access_from_file_urls(false);
    settings.set_allow_universal_access_from_file_urls(false);
    settings.set_allow_top_navigation_to_data_urls(false);
    settings.set_allow_modal_dialogs(false);
    settings.set_javascript_can_open_windows_automatically(false);
    settings.set_javascript_can_access_clipboard(false);
    settings.set_enable_back_forward_navigation_gestures(false);
    settings.set_enable_developer_extras(false);
    settings.set_enable_dns_prefetching(false);
    settings.set_enable_encrypted_media(false);
    settings.set_enable_fullscreen(false);
    settings.set_enable_html5_database(false);
    settings.set_enable_html5_local_storage(false);
    settings.set_enable_media(false);
    settings.set_enable_media_stream(false);
    settings.set_enable_mediasource(false);
    settings.set_enable_page_cache(false);
    settings.set_enable_webaudio(false);
    settings.set_enable_webgl(false);
    settings.set_enable_webrtc(false);
    settings.set_enable_write_console_messages_to_stdout(false);
    settings
}

/// Whether an address is the empty page, which is where the view's own page is.
fn is_empty_page(uri: Option<&str>) -> bool {
    uri.is_none_or(|uri| uri.is_empty() || uri == "about:blank")
}

/// Holds view `id` to the one page it is given, and ends it for a load of anything that is not in that page.
fn keep_in(view: &WebView, id: u64) {
    let gone_to_its_page = Cell::new(false);
    view.connect_decide_policy(move |_, decision, kind| {
        let may = match kind {
            PolicyDecisionType::NavigationAction => {
                let uri = decision.downcast_ref::<NavigationPolicyDecision>().and_then(|d| d.navigation_action()).and_then(|action| action.request()).and_then(|request| request.uri());
                is_empty_page(uri.as_deref()) && !gone_to_its_page.replace(true)
            }
            PolicyDecisionType::Response => {
                let uri = decision.downcast_ref::<ResponsePolicyDecision>().and_then(|d| d.request()).and_then(|request| request.uri());
                is_empty_page(uri.as_deref())
            }
            _ => false,
        };
        if may {
            decision.use_();
        } else {
            decision.ignore();
        }
        true
    });
    view.connect_create(|_, _| None);
    view.connect_script_dialog(|_, _| true);
    view.connect_context_menu(|_, _, _, _| true);
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    view.connect_resource_load_started(move |_, _, request| {
        if request.uri().is_some_and(|uri| !uri.starts_with("data:") && !is_empty_page(Some(&uri))) {
            // Not from within its own word of it: the view is ended here.
            glib::idle_add_local_once(move || lost::<Hidden>(id, Fault::Died));
        }
    });
    view.connect_web_process_terminated(move |_, _| lost::<Hidden>(id, Fault::Died));
}

/// The real WebKitGTK, in the one test that has GTK's thread (`downloads::linux`).
#[cfg(test)]
pub mod real {
    use std::collections::BTreeSet;
    use std::io::Read;
    use std::time::{Duration, Instant};

    use super::super::*;
    use super::*;

    /// The main thread, whose loop the test runs itself.
    #[derive(Clone)]
    struct Loop;
    impl Main for Loop {
        fn run(&self, f: impl FnOnce() + Send + 'static) -> bool {
            glib::idle_add_once(f);
            true
        }
    }

    /// `f`'s answer, had off this thread while this one goes round its loop, and the longest it was kept from that.
    fn had<T: Send + 'static>(f: impl AsyncFnOnce() -> T + Send + 'static) -> (T, Duration) {
        let asker = std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f()));
        let (start, mut last, mut held) = (Instant::now(), Instant::now(), Duration::ZERO);
        while !asker.is_finished() {
            assert!(start.elapsed() < Duration::from_secs(60), "no answer");
            turn();
            held = held.max(last.elapsed());
            last = Instant::now();
        }
        (asker.join().unwrap(), held)
    }

    fn turn() {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    fn until(done: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while !done() {
            if start.elapsed() > Duration::from_secs(10) {
                return false;
            }
            turn();
        }
        true
    }

    /// The web processes there are, this test's children and theirs: a process that has ended and is not yet buried is none.
    fn processes() -> BTreeSet<u32> {
        let stat = |pid: u32| -> Option<(String, char)> {
            let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let (head, tail) = (text.find('(')?, text.rfind(')')?);
            Some((text[head + 1..tail].to_owned(), text[tail + 1..].trim_start().chars().next()?))
        };
        let pids = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok());
        pids.filter(|pid| stat(*pid).is_some_and(|(name, state)| name.starts_with("WebKitWebProc") && state != 'Z' && state != 'X')).collect()
    }

    /// Does what the app's script does with a drawing, and what it is told besides: `never`, `go <address>`, `fetch <address>`.
    const SCRIPT: &str = r#"
      const say = (said) => offstageNative.say(JSON.stringify({ type: "pill-offstage-native", token: offstageToken, ...said }));
      let text = "";
      offstageNative.hear(async (asked) => {
        const { n } = asked;
        try {
          if (asked.t === "open") {
            text = asked.text;
            const [what, to] = text.split(" ");
            if (what === "never") for (;;);
            if (what === "go") location.href = to;
            if (what === "fetch") {
              await fetch(to, { mode: "no-cors" }).catch(() => 0);
              navigator.sendBeacon?.(to);
              try { new WebSocket(to.replace("http", "ws")); } catch {}
              for (const [tag, at] of [["img", "src"], ["iframe", "src"], ["script", "src"], ["link", "href"], ["object", "data"]]) {
                const el = document.createElement(tag);
                el.rel = "stylesheet";
                el[at] = to;
                document.body.append(el);
              }
              const form = document.createElement("form");
              form.action = to;
              document.body.append(form);
              form.submit();
              window.open(to);
              await new Promise((ok) => setTimeout(ok, 500));
            }
            const has = { token: typeof window.offstageToken, native: typeof window.offstageNative, tauri: typeof window.__TAURI_INTERNALS__, pill: typeof window.__PILL_DESKTOP__, origin: self.origin, at: location.href, scripts: document.scripts.length };
            try { localStorage.a = 1; has.keeps = true; } catch { has.keeps = false; }
            // What anybody else in the page could say: not heard, or this open would fail.
            for (const token of ["", "another", undefined]) window.webkit.messageHandlers.pillOffstage.postMessage(JSON.stringify({ type: "pill-offstage-native", token, n, t: "failed" }));
            say({ n, t: "opened", drawn: true, title: "A title", blurb: JSON.stringify(has) });
          } else {
            const img = new Image();
            await new Promise((ok, no) => { img.onload = ok; img.onerror = () => no(new Error("no drawing")); img.src = "data:image/svg+xml," + encodeURIComponent(text); });
            const c = document.createElement("canvas");
            [c.width, c.height] = [asked.across, asked.down];
            c.getContext("2d", { willReadFrequently: true }).drawImage(img, asked.x, asked.y, asked.w, asked.h);
            say({ n, t: "painted", png: c.toDataURL("image/png").split(",")[1] });
          }
        } catch (e) {
          say({ n, t: "failed" });
        }
      });
      say({ n: 0, t: "ready" });
    "#;

    const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100" width="200" height="100"><rect width="200" height="100" fill="#38c"/><foreignObject width="200" height="100"><p xmlns="http://www.w3.org/1999/xhtml">Some words</p></foreignObject></svg>"##;

    /// Two of the files that once held a browser up for minutes (`deliverables-library-offstage.test.mjs`), and noise on noise.
    fn bombs() -> [(&'static str, String); 3] {
        let page = |inside: String| {
            format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 500" width="760" height="500"><foreignObject width="760" height="500"><div xmlns="http://www.w3.org/1999/xhtml">{inside}</div></foreignObject></svg>"##)
        };
        [
            ("dots round tall boxes", page(format!("<style>b,i{{display:block}}b{{border:1px dotted #000;border-radius:9px}}i{{height:900000px}}</style>{}", "<b><i></i></b>".repeat(2_600)))),
            ("a long quote, many times", page(format!("<style>q{{quotes:\"{}\" \"x\"}}q::before{{content:{}}}</style>{}", "W".repeat(244), "open-quote ".repeat(22), "<q></q>".repeat(5_900)))),
            (
                "noise on noise",
                format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 500" width="760" height="500"><filter id="f"><feTurbulence baseFrequency=".9" numOctaves="200"/></filter>{}</svg>"##, r##"<rect width="760" height="500" filter="url(#f)"/>"##.repeat(300)),
            ),
        ]
    }

    fn opening(text: &str, ms: u64) -> Open {
        Open { code: SCRIPT.to_owned(), kind: "drawing".to_owned(), text: text.to_owned(), side: 760.0, timeout_ms: Some(ms), session_id: None }
    }
    fn painting(id: &str, ms: u64) -> Paint {
        Paint { session_id: id.to_owned(), across: 200, down: 100, x: 0.0, y: 0.0, w: 200.0, h: 100.0, timeout_ms: Some(ms) }
    }

    /// Opens and paints the plain drawing for the main window: what it said of its page, and that the picture is of that size.
    fn draws() -> serde_json::Value {
        let ((opened, png), held) = had(async || {
            let opened = open::<Hidden>(&Loop, MAIN, opening(DRAWING, 10_000)).await.unwrap();
            let png = paint::<Hidden>(&Loop, MAIN, painting(&opened.session_id, 5_000)).await;
            (opened, png)
        });
        let png = png.expect("the drawing is painted");
        assert!(png.len() > 100 && opened.drawn && opened.title == "A title", "{opened:?}");
        assert!(held < Duration::from_millis(1_000), "the app was held up {held:?}");
        serde_json::from_str(&opened.blurb).unwrap()
    }

    pub fn a_file_is_drawn_apart_and_stopped_when_its_time_is_up() {
        let before = processes();
        let new = || processes().difference(&before).copied().collect::<BTreeSet<_>>();

        // The page has nothing of the shell's, no origin and nothing kept.
        let has = draws();
        assert_eq!(has, serde_json::json!({ "token": "undefined", "native": "undefined", "tauri": "undefined", "pill": "undefined", "origin": "null", "at": "about:blank", "scripts": 0, "keeps": false }));
        let first = new();
        assert!(!first.is_empty(), "a process of its own: {before:?}");
        // The next file is drawn in the same one.
        draws();
        assert_eq!(new(), first);

        // A script that never ends, and files that take for ever: stopped in their time, the app going on meanwhile, the
        // process gone, and the next file drawn.
        let stopped = |name: &str, text: String| {
            let ((got, took), held) = had(async move || {
                let from = Instant::now();
                let got = match open::<Hidden>(&Loop, MAIN, opening(&text, 2_000)).await {
                    Ok(opened) => paint::<Hidden>(&Loop, MAIN, painting(&opened.session_id, 2_000)).await,
                    Err(fault) => Err(fault),
                };
                (got.map(|png| png.len()), from.elapsed())
            });
            eprintln!("offstage: {name}: {got:?} in {took:?}, the app held up {held:?}");
            assert!(held < Duration::from_millis(1_000), "{name}: the app was held up {held:?}");
            assert!(took < Duration::from_secs(5), "{name}: {took:?}");
            if got == Err(Fault::Timeout) {
                assert!(until(|| new().is_empty()), "{name}: its process is still there: {:?}", new());
            }
            draws();
            got
        };
        assert_eq!(stopped("a script that never ends", "never".to_owned()), Err(Fault::Timeout));
        let bombs = bombs().map(|(name, text)| stopped(name, text));
        assert!(bombs.contains(&Err(Fault::Timeout)), "none of these files is slow any more: {bombs:?}");

        // Stopped by whoever asked, midway: no answer is waited for.
        let ((got, took), _) = had(async || {
            let from = Instant::now();
            tokio::spawn(async {
                tokio::time::sleep(Duration::from_millis(600)).await;
                close::<Hidden>(&Loop, MAIN, Close { session_id: None, kill: true }).await;
            });
            (open::<Hidden>(&Loop, MAIN, opening("never", 10_000)).await.map(|_| ()), from.elapsed())
        });
        assert_eq!(got, Err(Fault::Gone));
        assert!(took < Duration::from_secs(2), "{took:?}");
        assert!(until(|| new().is_empty()), "{:?}", new());

        // Nothing leaves it, by any way a page has.
        let (port, hits) = listener();
        for what in ["fetch", "go"] {
            let text = format!("{what} http://127.0.0.1:{port}/{what}");
            let (got, _) = had(async move || open::<Hidden>(&Loop, MAIN, opening(&text, 3_000)).await.map(|o| o.title));
            eprintln!("offstage: {what}: {got:?}");
            let from = Instant::now();
            until(|| from.elapsed() > Duration::from_millis(500));
            assert_eq!(hits.lock().unwrap().len(), 0, "{what}: {:?}", hits.lock().unwrap());
        }
        draws();

        // Its process gone by itself, the next has another.
        let mine = new();
        for pid in &mine {
            // SAFETY: a signal to a process this test started.
            unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
        }
        assert!(until(|| DESK.with_borrow(|desk| desk.session.is_none())), "a dead view is let go");
        draws();
        assert!(new().is_disjoint(&mine));
        window_closed(MAIN);
        assert!(until(|| new().is_empty()), "its window closed: {:?}", new());
    }

    /// A port that takes whatever comes, and what came.
    fn listener() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = std::sync::Arc::<std::sync::Mutex<Vec<String>>>::default();
        let seen = hits.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut head = [0u8; 512];
                let n = stream.read(&mut head).unwrap_or(0);
                seen.lock().unwrap().push(String::from_utf8_lossy(&head[..n]).into_owned());
            }
        });
        (port, hits)
    }
}
