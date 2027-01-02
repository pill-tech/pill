//! Pop-out windows (Wave N3): a Deliverable, an Inbox Ask or a Thread opened
//! in a window of its own, so a member can keep it beside another across
//! monitors.
//!
//! A pop-out is the hub's own page again, at
//! `http://127.0.0.1:<port>/?popout=1#<route>`: the same origin as `main`, so
//! it shares the app's `pill.hub` and `pill.theme` (and gets the same seed,
//! `script::init_script`, with no machine id: Ruling 44's hooks stay `main`'s
//! alone), the same navigation guard (`allow_navigation`), and the system's
//! own window chrome. Labels are `pop-<n>`, counted up from 1 and never used
//! twice; at most `MAX_POPOUTS` are open, and one target (`deliverable:<id>`,
//! `ask:<id>`, `thread:<id>`) has at most one pop-out: asked again, the one
//! open comes forward and is told where to go.
//!
//! The hub's page in `main` or a pop-out may open one, bring `main` forward
//! (opening it again when it was closed), close its own pop-out (never
//! `main`), set the windows' theme and list the pop-outs, and Tauri lets
//! these through from that page alone (`capability`). `host_proof` and the
//! notification commands are not among them: their capabilities name `main`
//! alone.
//!
//! Closing a pop-out never stops the hub: when it was the last window open
//! (`main` closed earlier), `main` opens again instead of the app quitting.

use std::collections::HashSet;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::window::Color;
use tauri::{AppHandle, Emitter, Manager, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

use crate::i18n::{t, T};
use crate::notify::MAIN;
use crate::window_bounds::{self, Screen, Sizes};
use crate::workspace::Page;

/// Every pop-out's label starts so, its number after.
pub const POPOUT_PREFIX: &str = "pop-";
/// The pop-outs' labels, as a capability names them.
pub const POPOUT_GLOB: &str = "pop-*";
/// At most this many pop-outs are open at once.
pub const MAX_POPOUTS: usize = 12;
/// Told to a window that should show another route (its `hash`).
pub const NAVIGATE_EVENT: &str = "pill://window-navigate";
/// The commands the hub's page may call, as `build.rs` names them.
pub const COMMANDS: &[&str] = &["pill_window_open", "pill_window_focus_main", "pill_window_close", "pill_window_set_theme", "pill_window_list"];

/// The longest route a pop-out is opened on.
const MAX_HASH: usize = 2048;
/// The longest title a pop-out's window carries (before ` — Pill`).
const MAX_TITLE: usize = 120;
/// The smallest and largest a pop-out is opened at, in logical pixels, where
/// the monitor has room for it.
const MIN_W: f64 = 420.0;
const MAX_W: f64 = 2400.0;
const MIN_H: f64 = 520.0;
const MAX_H: f64 = 1800.0;
/// The smallest a person may make one, where there is room for that.
pub const SMALLEST: (f64, f64) = (MIN_W, MIN_H);

/// What a pop-out shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PopoutKind {
    Deliverable,
    Ask,
    Thread,
}

impl PopoutKind {
    /// The start of its target key (`deliverable:<id>`…).
    fn key_prefix(self) -> &'static str {
        match self {
            PopoutKind::Deliverable => "deliverable:",
            PopoutKind::Ask => "ask:",
            PopoutKind::Thread => "thread:",
        }
    }

    /// The size it opens at when the page names none.
    pub fn default_size(self) -> (f64, f64) {
        match self {
            PopoutKind::Deliverable => (1040.0, 780.0),
            PopoutKind::Ask => (760.0, 820.0),
            PopoutKind::Thread => (880.0, 800.0),
        }
    }

    /// Its window's title when the page names none.
    fn default_title(self) -> &'static str {
        match self {
            PopoutKind::Deliverable => t(T::Deliverable),
            PopoutKind::Ask => t(T::InboxAsk),
            PopoutKind::Thread => t(T::Thread),
        }
    }
}

/// What the page asks for (`window.__PILL_DESKTOP__.openWindow`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenRequest {
    pub kind: PopoutKind,
    pub target_key: String,
    pub hash: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub height: Option<f64>,
    /// `dark`, `light`, or none (the system's).
    #[serde(default)]
    pub theme: Option<String>,
    /// The page's ground (`#RRGGBB`), which its title bar is drawn in; none from an older page.
    #[serde(default)]
    pub ground: Option<String>,
}

/// A request checked: every value is one the window may take.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub kind: PopoutKind,
    pub target_key: String,
    pub hash: String,
    pub title: String,
    pub size: (f64, f64),
    pub theme: Option<tauri::Theme>,
    pub ground: Option<Color>,
}

/// Checks everything the page sent: a refusal names what was wrong, never the value.
pub fn check(req: OpenRequest) -> Result<Checked, String> {
    if !is_valid_target_key(&req.target_key) || !req.target_key.starts_with(req.kind.key_prefix()) || req.target_key.len() == req.kind.key_prefix().len() {
        return Err("not a target this window can show".to_owned());
    }
    let hash = validate_hash(&req.hash).ok_or_else(|| "not a route this window can show".to_owned())?;
    let theme = parse_theme(req.theme.as_deref())?;
    let ground = parse_ground(req.ground.as_deref())?;
    Ok(Checked {
        kind: req.kind,
        target_key: req.target_key,
        hash,
        title: window_title(req.title.as_deref(), req.kind),
        size: clamp_size(req.width, req.height, req.kind),
        theme,
        ground,
    })
}

/// `pop-<n>`: the prefix and 1 to 12 digits, no leading zero.
pub fn is_popout_label(label: &str) -> bool {
    let Some(n) = label.strip_prefix(POPOUT_PREFIX) else { return false };
    (1..=12).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) && !n.starts_with('0')
}

/// `main` or a pop-out: the windows that show the hub's page.
pub fn is_allowed_window(label: &str) -> bool {
    label == MAIN || is_popout_label(label)
}

/// Whether the caller is `main` or a pop-out on the hub's page: exactly
/// `http://127.0.0.1:<port>`, no user or password, the app itself there (not
/// `sandbox/` or `files/`, as `host_proof` reads them).
pub fn is_allowed_caller(label: &str, url: &Url, expected_port: u16) -> bool {
    is_allowed_window(label)
        && url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(expected_port)
        && url.username().is_empty()
        && url.password().is_none()
        && !crate::host_proof::under_not_the_app(url)
}

/// A route the app reads: `#/` and printable ASCII after it, at most
/// `MAX_HASH` long, and nothing that names a scheme (`pill://pair`,
/// `javascript:`…), climbs (`..`) or slips a `\`.
pub fn validate_hash(hash: &str) -> Option<String> {
    let ok = hash.starts_with("#/")
        && hash.len() <= MAX_HASH
        && hash.bytes().all(|b| (0x21..=0x7E).contains(&b))
        && !hash.contains("..")
        && !hash.contains('\\')
        && !hash.contains("://")
        && !hash.to_ascii_lowercase().contains("pill:");
    ok.then(|| hash.to_owned())
}

/// `^[A-Za-z0-9_.:-]{1,128}$`.
pub fn is_valid_target_key(key: &str) -> bool {
    (1..=128).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
}

/// Characters a title never carries: controls, and the ones that turn text
/// around or hide it (bidi marks and isolates, zero-width ones, the BOM, the
/// soft hyphen).
fn is_hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// `<title> — Pill`: hidden characters dropped, runs of space as one, at most
/// `MAX_TITLE` characters; none left, the kind's own name.
pub fn window_title(title: Option<&str>, kind: PopoutKind) -> String {
    let clean: String = title.unwrap_or_default().chars().filter(|c| !is_hidden(*c)).collect();
    let words = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clipped: String = words.chars().take(MAX_TITLE).collect();
    let name = clipped.trim_end();
    format!("{} — Pill", if name.is_empty() { kind.default_title() } else { name })
}

/// The size asked for, within bounds; none (or not a number), the kind's own.
pub fn clamp_size(width: Option<f64>, height: Option<f64>, kind: PopoutKind) -> (f64, f64) {
    let (dw, dh) = kind.default_size();
    let w = width.filter(|w| w.is_finite()).unwrap_or(dw).clamp(MIN_W, MAX_W);
    let h = height.filter(|h| h.is_finite()).unwrap_or(dh).clamp(MIN_H, MAX_H);
    (w, h)
}

/// `dark`, `light`, or the system's (`system` or nothing).
pub fn parse_theme(theme: Option<&str>) -> Result<Option<tauri::Theme>, String> {
    match theme {
        None | Some("system") => Ok(None),
        Some("dark") => Ok(Some(tauri::Theme::Dark)),
        Some("light") => Ok(Some(tauri::Theme::Light)),
        Some(_) => Err("not a theme".to_owned()),
    }
}

/// The page's ground, `#RRGGBB` exactly, or none said.
pub fn parse_ground(ground: Option<&str>) -> Result<Option<Color>, String> {
    let Some(said) = ground else { return Ok(None) };
    let hex = said.strip_prefix('#').filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
    let rgb = hex.and_then(|hex| u32::from_str_radix(hex, 16).ok()).ok_or_else(|| "not a color".to_owned())?;
    let [_, r, g, b] = rgb.to_be_bytes();
    Ok(Some(Color(r, g, b, 255)))
}

/// How the windows' own title bars are drawn, as the page last said: a window
/// made from now on is drawn so from its first frame, `main` opened again too.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Chrome {
    /// Dark, Light, or the system's.
    pub theme: Option<tauri::Theme>,
    /// The page's ground; none, the system's own title bar.
    pub ground: Option<Color>,
}

/// A work area in logical pixels: its left, top, width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Where the `n`th pop-out (0 the first) opens: stepped down and right from
/// the work area's corner, eight steps then round again, and always wholly
/// inside the area (at its corner when it is the larger).
pub fn cascade_position(n: usize, size: (f64, f64), area: Area) -> (f64, f64) {
    let step = 48.0 + (n % 8) as f64 * 28.0;
    let fit = |start: f64, room: f64, want: f64| {
        let most = start + (room - want).max(0.0);
        (start + step).min(most).max(start)
    };
    (fit(area.x, area.w, size.0), fit(area.y, area.h, size.1))
}

/// One pop-out open.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub label: String,
    pub kind: PopoutKind,
    pub target_key: String,
    pub hash: String,
    pub title: String,
    /// Counted, its window not made yet: kept though no window has its label.
    #[serde(skip)]
    building: bool,
}

/// What opening a target comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Its pop-out is open: brought forward and told its route again (`navigate_for`).
    Existing { label: String },
    /// A new pop-out under this label, already counted.
    New { label: String, index: usize },
    /// `MAX_POPOUTS` are open.
    Full,
}

/// The pop-outs, kept by the shell.
#[derive(Debug, Default)]
pub struct Popouts {
    next: u64,
    open: Vec<Entry>,
    /// The route `main` opens on when it is opened again.
    main_hash: Option<String>,
    /// The notification link `main` opens for when it is opened again (`?launch=`, read by the page's `launchUrl`).
    main_launch: Option<String>,
    /// A pop-out closing was the last window: `main` opens again rather than the app quitting.
    reopen_main: bool,
    /// Pop-outs asked to close and not gone yet: two closing at once never count each other as left open.
    closing: HashSet<String>,
}

impl Popouts {
    /// Plans opening `req`, counting a new pop-out at once (so two asks at
    /// once never both pass the cap); `alive` says whether a label's window
    /// is still there, and an entry whose window is gone is dropped first.
    pub fn plan(&mut self, req: &Checked, alive: impl Fn(&str) -> bool) -> Plan {
        self.open.retain(|e| e.building || alive(&e.label));
        if let Some(e) = self.open.iter_mut().find(|e| e.target_key == req.target_key) {
            e.hash = req.hash.clone();
            e.title = req.title.clone();
            return Plan::Existing { label: e.label.clone() };
        }
        if self.open.len() >= MAX_POPOUTS {
            return Plan::Full;
        }
        self.next += 1;
        let label = format!("{POPOUT_PREFIX}{}", self.next);
        let index = self.open.len();
        self.open.push(Entry { label: label.clone(), kind: req.kind, target_key: req.target_key.clone(), hash: req.hash.clone(), title: req.title.clone(), building: true });
        Plan::New { label, index }
    }

    /// A pop-out's window is made: from now on it is kept while its window is open.
    pub fn built(&mut self, label: &str) {
        if let Some(e) = self.open.iter_mut().find(|e| e.label == label) {
            e.building = false;
        }
    }

    /// Forgets a pop-out (its window closed, or never made).
    pub fn forget(&mut self, label: &str) {
        self.open.retain(|e| e.label != label);
        self.closing.remove(label);
    }

    /// `own` is closing: whether it is the last of `main` and the pop-outs
    /// (`windows`, the labels open now) once every window already closing is
    /// left out, and if so, `main` to open again.
    pub fn closing_last(&mut self, own: &str, windows: &[String]) -> bool {
        self.closing.insert(own.to_owned());
        let last = !windows.iter().any(|label| is_allowed_window(label) && !self.closing.contains(label));
        if last {
            self.reopen_main = true;
        }
        last
    }

    /// The pop-outs open, oldest first.
    pub fn list(&self) -> Vec<Entry> {
        self.open.clone()
    }
}

/// The shell's managed state, and how it opens `main` again from code that
/// is not the app's own (a notification tapped while `main` is closed).
#[derive(Default)]
pub struct PopoutState {
    popouts: Mutex<Popouts>,
    chrome: Mutex<Chrome>,
    reopen: Option<Box<dyn Fn() + Send + Sync>>,
}

impl PopoutState {
    pub fn new(app: &AppHandle) -> PopoutState {
        let handle = app.clone();
        PopoutState { popouts: Mutex::default(), chrome: Mutex::default(), reopen: Some(Box::new(move || reopen_main(&handle))) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Popouts> {
        self.popouts.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn keep_chrome(&self, chrome: Chrome) {
        *self.chrome.lock().unwrap_or_else(|e| e.into_inner()) = chrome;
    }

    /// What the page last said of the title bars; the system's own before it has.
    pub fn chrome(&self) -> Chrome {
        *self.chrome.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What the page last said of the title bars, for a window made now.
pub fn chrome<R: Runtime>(app: &AppHandle<R>) -> Chrome {
    app.try_state::<PopoutState>().map(|state| state.chrome()).unwrap_or_default()
}

/// Has a new window's title bar drawn in the window's own color (`dress`),
/// under the system's title and buttons. macOS alone asks for it as the window
/// is made: `Transparent` keeps the page below the title bar, where making the
/// default one see-through would show the page's top under it.
pub fn plain_title_bar<R: Runtime, M: Manager<R>>(builder: WebviewWindowBuilder<'_, R, M>) -> WebviewWindowBuilder<'_, R, M> {
    #[cfg(target_os = "macos")]
    let builder = builder.title_bar_style(tauri::TitleBarStyle::Transparent);
    builder
}

/// Draws `window`'s title bar in the page's ground, or as the system does with
/// none. The window's color alone, never the web view's: the page paints its own.
/// Linux leaves the title bar to the desktop's theme.
pub fn dress<R: Runtime>(window: &WebviewWindow<R>, ground: Option<Color>) {
    let webview: &tauri::Webview<R> = window.as_ref();
    let _ = webview.window().set_background_color(ground);
    #[cfg(windows)]
    caption(window, ground);
}

/// Windows 11's title bar color; Windows 10 knows no such thing and refuses it, and its title bar stays the system's.
#[cfg(windows)]
fn caption<R: Runtime>(window: &WebviewWindow<R>, ground: Option<Color>) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT};
    let Ok(hwnd) = window.hwnd() else { return };
    let color: u32 = ground.map_or(DWMWA_COLOR_DEFAULT, colorref);
    // SAFETY: the window's own handle, and a COLORREF read during the call alone, its size said.
    let _ = unsafe { DwmSetWindowAttribute(hwnd.0, DWMWA_CAPTION_COLOR as u32, std::ptr::from_ref(&color).cast(), std::mem::size_of::<u32>() as u32) };
}

/// A color as Win32 takes it (`COLORREF`): `0x00BBGGRR`.
#[cfg_attr(not(windows), allow(dead_code))]
fn colorref(Color(r, g, b, _): Color) -> u32 {
    u32::from_be_bytes([0, b, g, r])
}

/// What a window is told on `NAVIGATE_EVENT`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Navigate {
    hash: String,
    /// The window it is for: a window told another's route ignores it.
    label: String,
}

/// What a window is told when a target it shows is asked for again: always
/// its route (brought back to it if it moved on), never only when the route
/// changed. Nothing for a new pop-out, which opens on its route.
pub fn navigate_for(plan: &Plan, hash: &str) -> Option<(String, Navigate)> {
    match plan {
        Plan::Existing { label } => Some((label.clone(), Navigate { hash: hash.to_owned(), label: label.clone() })),
        Plan::New { .. } | Plan::Full => None,
    }
}

/// What `pill_window_open` answers.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub label: String,
    pub reused: bool,
}

/// The page the windows show, when the caller is one that may ask.
fn checked_caller<R: Runtime>(window: &WebviewWindow<R>, app: &AppHandle<R>) -> Result<Page, String> {
    let page = app.state::<crate::Shell>().workspace.page().ok_or_else(|| "Pill is not running".to_owned())?;
    let url = window.url().map_err(|_| "no page".to_owned())?;
    if !is_allowed_caller(window.label(), &url, page.port) {
        return Err("not allowed".to_owned());
    }
    Ok(page)
}

/// `http://127.0.0.1:<port>/?popout=1<hash>`.
pub fn popout_url(port: u16, hash: &str) -> Option<Url> {
    let url = Url::parse(&format!("{}/?popout=1{hash}", crate::script::origin(port))).ok()?;
    (url.host_str() == Some("127.0.0.1") && url.port() == Some(port) && url.path() == "/" && url.query() == Some("popout=1")).then_some(url)
}

/// The monitor `main` is on, else the first.
fn screen<R: Runtime>(app: &AppHandle<R>) -> Option<Screen> {
    app.get_webview_window(MAIN).and_then(|main| Screen::of(&main)).or_else(|| Screen::first(app))
}

/// The labels of the windows open now.
fn open_labels<R: Runtime>(app: &AppHandle<R>) -> Vec<String> {
    app.webview_windows().into_keys().collect()
}

/// Brings a window forward.
fn bring_forward<R: Runtime>(window: &WebviewWindow<R>) {
    if window.is_minimized().unwrap_or(false) {
        let _ = window.unminimize();
    }
    let _ = window.show();
    let _ = window.set_focus();
}

/// Opens a Deliverable, an Ask or a Thread in a window of its own, or brings
/// its open one forward (told the route when it changed).
#[tauri::command]
pub async fn pill_window_open(window: WebviewWindow, app: AppHandle, req: OpenRequest) -> Result<Opened, String> {
    let page = checked_caller(&window, &app)?;
    let port = page.port;
    let req = check(req)?;
    let url = popout_url(port, &req.hash).ok_or_else(|| "not a route this window can show".to_owned())?;
    // The windows open, read before the pop-outs' lock is taken: the two locks are never held together.
    let alive = open_labels(&app);
    let plan = app.state::<PopoutState>().lock().plan(&req, |label| alive.iter().any(|l| l == label));
    let (label, index) = match plan {
        Plan::Full => return Err(format!("at most {MAX_POPOUTS} windows are open at once")),
        Plan::Existing { ref label } => {
            if let Some(open) = app.get_webview_window(label) {
                let _ = open.set_title(&req.title);
                bring_forward(&open);
                // Always told: a pop-out that moved on from its target comes back to it.
                if let Some((to, navigate)) = navigate_for(&plan, &req.hash) {
                    let _ = app.emit_to(to.as_str(), NAVIGATE_EVENT, navigate);
                }
            }
            return Ok(Opened { label: label.clone(), reused: true });
        }
        Plan::New { label, index } => (label, index),
    };
    // As `main`: all of it inside the monitor's work area, its title bar too.
    let screen = screen(&app);
    let sizes = Sizes { opens_at: req.size, smallest: SMALLEST };
    let (size, smallest) = window_bounds::opening(screen, sizes);
    let at = screen.map(|screen| cascade_position(index, window_bounds::framed(size), screen.work()));
    let mut builder = crate::script::freeze_main_frame(WebviewWindowBuilder::new(&app, &label, WebviewUrl::External(url)))
        .title(&req.title)
        .inner_size(size.0, size.1)
        .min_inner_size(smallest.0, smallest.1)
        // Shown once it is fitted to its monitor.
        .visible(!window_bounds::MEASURED)
        // The system's own window chrome: its title bar, its close button.
        .decorations(true)
        .theme(req.theme)
        // As `main`: the page's own drag and drop.
        .disable_drag_drop_handler()
        // The seed and the bridge, with no machine id: Ruling 44's hooks are `main`'s alone.
        .initialization_script(crate::script::init_script(&page, None));
    if let Some((x, y)) = at {
        builder = builder.position(x, y);
    }
    let builder = crate::data_dir::attach(builder, &app);
    let builder = plain_title_bar(builder);
    let builder = crate::attach_navigation(builder, port);
    let builder = crate::permissions::attach(builder, port);
    match crate::downloads::attach(builder, port).build() {
        Ok(popout) => {
            dress(&popout, req.ground.or(chrome(&app).ground));
            app.state::<PopoutState>().lock().built(&label);
            crate::downloads::hold(&popout, Some(port));
            watch(&popout);
            if window_bounds::MEASURED {
                window_bounds::settle(&popout, sizes, screen, screen.zip(at).map(|(screen, at)| screen.physical(at)), None);
                bring_forward(&popout);
            }
            window_bounds::follow(&popout, sizes);
            Ok(Opened { label, reused: false })
        }
        Err(err) => {
            app.state::<PopoutState>().lock().forget(&label);
            eprintln!("pill-desktop: a pop-out window: {err}");
            Err("the window could not be opened".to_owned())
        }
    }
}

/// Keeps the pop-outs' list as their windows close, and marks `main` to open
/// again when the last window closing is a pop-out (never the hub stopped).
fn watch<R: Runtime>(popout: &WebviewWindow<R>) {
    let app = popout.app_handle().clone();
    let own = popout.label().to_owned();
    popout.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { .. } => {
            let windows = open_labels(&app);
            app.state::<PopoutState>().lock().closing_last(&own, &windows);
        }
        WindowEvent::Destroyed => {
            app.state::<PopoutState>().lock().forget(&own);
            // The person is at Pill while any of its windows has the focus, not only `main`.
            crate::notify::window_focus_changed(&app);
        }
        WindowEvent::Focused(_) => crate::notify::window_focus_changed(&app),
        _ => {}
    });
}

/// Brings `main` forward (opening it again when it was closed), told `hash` when given.
#[tauri::command]
pub async fn pill_window_focus_main(window: WebviewWindow, app: AppHandle, hash: Option<String>) -> Result<(), String> {
    checked_caller(&window, &app)?;
    let hash = match hash {
        Some(h) => Some(validate_hash(&h).ok_or_else(|| "not a route this window can show".to_owned())?),
        None => None,
    };
    if let Some(main) = app.get_webview_window(MAIN) {
        bring_forward(&main);
        if let Some(hash) = hash {
            let _ = app.emit_to(MAIN, NAVIGATE_EVENT, Navigate { hash, label: MAIN.to_owned() });
        }
        return Ok(());
    }
    app.state::<PopoutState>().lock().main_hash = hash;
    reopen_main(&app);
    Ok(())
}

/// Closes the calling pop-out; `main` is never closed so.
#[tauri::command]
pub fn pill_window_close(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    checked_caller(&window, &app)?;
    if !is_popout_label(window.label()) {
        return Err("only a pop-out window closes so".to_owned());
    }
    window.close().map_err(|_| "the window did not close".to_owned())
}

/// Sets `main`'s and every pop-out's own theme (`dark`, `light`, or the
/// system's) and the ground its title bar is drawn in (`#RRGGBB`; none from an
/// older page, the system's), and keeps both for a window made later.
#[tauri::command]
pub fn pill_window_set_theme(window: WebviewWindow, app: AppHandle, theme: Option<String>, ground: Option<String>) -> Result<(), String> {
    checked_caller(&window, &app)?;
    let chrome = Chrome { theme: parse_theme(theme.as_deref())?, ground: parse_ground(ground.as_deref())? };
    app.state::<PopoutState>().keep_chrome(chrome);
    for (label, open) in app.webview_windows() {
        if is_allowed_window(&label) {
            let _ = open.set_theme(chrome.theme);
            dress(&open, chrome.ground);
        }
    }
    Ok(())
}

/// The pop-outs open, oldest first.
#[tauri::command]
pub fn pill_window_list(window: WebviewWindow, app: AppHandle) -> Result<Vec<Entry>, String> {
    checked_caller(&window, &app)?;
    let alive = open_labels(&app);
    let popouts = app.state::<PopoutState>();
    let mut state = popouts.lock();
    state.open.retain(|e| e.building || alive.contains(&e.label));
    Ok(state.list())
}

/// The route `main` opens on (`#/…`), once, after a pop-out asked for it while `main` was closed; else nothing.
pub fn take_main_hash<R: Runtime>(app: &AppHandle<R>) -> String {
    let Some(state) = app.try_state::<PopoutState>() else { return String::new() };
    let mut popouts = state.lock();
    // `main` is opening: a reopen still marked from the last pop-out's close is done.
    popouts.reopen_main = false;
    let launch = popouts.main_launch.take();
    main_suffix(launch.as_deref(), popouts.main_hash.take().as_deref())
}

/// The route `main` opens on when it is next made (`workspace`).
pub fn open_main_on<R: Runtime>(app: &AppHandle<R>, hash: &str) {
    if let Some(state) = app.try_state::<PopoutState>() {
        state.lock().main_hash = validate_hash(hash);
    }
}

/// Every pop-out closed at once, and none of them opening `main` again: the
/// page they show is another Pill's from now on (`workspace`).
pub fn close_all<R: Runtime>(app: &AppHandle<R>) {
    for (label, window) in app.webview_windows() {
        if is_popout_label(&label) {
            let _ = window.destroy();
        }
    }
    if let Some(state) = app.try_state::<PopoutState>() {
        let mut popouts = state.lock();
        popouts.reopen_main = false;
        popouts.main_launch = None;
    }
}

/// What `main`'s address carries after its `/` when it opens again: the
/// tap's link as `?launch=` (each byte past the unreserved ones
/// percent-encoded) and the route.
pub fn main_suffix(launch: Option<&str>, hash: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(link) = launch {
        out.push_str("?launch=");
        for b in link.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                out.push(char::from(b));
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out.push_str(hash.unwrap_or_default());
    out
}

/// Opens `main` again for a notification tapped while it was closed, on its
/// link (already checked by `notify::check_link`).
pub fn reopen_main_for<R: Runtime>(app: &AppHandle<R>, link: Option<String>) {
    let Some(state) = app.try_state::<PopoutState>() else { return };
    state.lock().main_launch = link;
    if let Some(reopen) = &state.reopen {
        reopen();
    }
}

/// Whether a pop-out is open: with `main` closed, it is what keeps the app
/// running, and asking for Pill (the Menu Bar, another copy opened) opens
/// `main` again.
pub fn has_popouts<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.webview_windows().keys().any(|label| is_popout_label(label))
}

/// Opens `main` again on a route (`#/…`, already checked) for the Menu Bar,
/// when only pop-outs kept the app running after `main` closed.
pub fn reopen_main_at<R: Runtime>(app: &AppHandle<R>, hash: Option<&str>) {
    let Some(state) = app.try_state::<PopoutState>() else { return };
    state.lock().main_hash = hash.map(str::to_owned);
    if let Some(reopen) = &state.reopen {
        reopen();
    }
}

/// Whether any of Pill's windows (`main`, the pop-outs) has the focus;
/// `None` when none of them could say.
pub fn any_window_focused<R: Runtime>(app: &AppHandle<R>) -> Option<bool> {
    any_focused(app.webview_windows().into_iter().filter(|(label, _)| is_allowed_window(label)).map(|(_, w)| w.is_focused().ok()))
}

/// Any of these focused; `None` when none could say.
pub fn any_focused(windows: impl IntoIterator<Item = Option<bool>>) -> Option<bool> {
    windows.into_iter().flatten().fold(None, |any, focused| Some(any.unwrap_or(false) || focused))
}

/// Opens `main` again, as the app opened it, on the main thread.
pub(crate) fn reopen_main(app: &AppHandle) {
    if app.state::<crate::Shell>().workspace.page().is_none() {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || crate::show_app(&handle, None));
}

/// From the app's run loop: when the last window closing was a pop-out, the
/// app stays and `main` opens again, so closing a pop-out never stops the hub.
///
/// Whether it kept the app running (`main` opening again): then this was no
/// quit, and the Menu Bar's close-to-tray still holds.
pub fn on_run_event(app: &AppHandle, event: &tauri::RunEvent) -> bool {
    if let tauri::RunEvent::ExitRequested { code: None, api, .. } = event {
        let reopen = match app.try_state::<PopoutState>() {
            Some(state) => {
                let mut popouts = state.lock();
                std::mem::take(&mut popouts.reopen_main)
            }
            None => false,
        };
        if reopen && app.get_webview_window(MAIN).is_none() {
            api.prevent_exit();
            reopen_main(app);
            return true;
        }
    }
    false
}

/// The IPC the hub's page in `main` and the pop-outs gets for these windows,
/// and nothing else: the commands above and listening to events, for exactly
/// `http://127.0.0.1:<port>`.
pub fn capability(port: u16) -> String {
    let mut permissions: Vec<String> = COMMANDS.iter().map(|c| format!("allow-{}", c.replace('_', "-"))).collect();
    permissions.push("core:event:allow-listen".into());
    permissions.push("core:event:allow-unlisten".into());
    serde_json::json!({
        "identifier": format!("pill-windows-{port}"),
        "description": "The hub's own page in the main window and its pop-outs may open, bring forward, close and theme Pill's windows.",
        "local": false,
        "remote": { "urls": [crate::script::origin(port)] },
        "windows": [MAIN, POPOUT_GLOB],
        "permissions": permissions,
    })
    .to_string()
}

/// Gives the hub's page these windows' IPC, once per port.
pub fn allow_ipc<R: Runtime>(app: &AppHandle<R>, port: u16) -> Result<(), String> {
    static ALLOWED: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut allowed = ALLOWED.lock().unwrap_or_else(|e| e.into_inner());
    if allowed.contains(&port) {
        return Ok(());
    }
    app.add_capability(capability(port)).map_err(|e| format!("the windows capability: {e}"))?;
    allowed.push(port);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(kind: PopoutKind, key: &str, hash: &str) -> OpenRequest {
        OpenRequest { kind, target_key: key.to_owned(), hash: hash.to_owned(), title: None, width: None, height: None, theme: None, ground: None }
    }

    fn checked(key: &str, hash: &str) -> Checked {
        check(req(PopoutKind::Deliverable, key, hash)).unwrap()
    }

    #[test]
    fn labels() {
        for ok in ["pop-1", "pop-12", "pop-999999999999"] {
            assert!(is_popout_label(ok), "{ok}");
            assert!(is_allowed_window(ok), "{ok}");
        }
        for bad in ["pop-", "pop-0", "pop-01", "pop-1a", "pop-a", "Pop-1", "pop--1", "pop-1 ", "pop-1000000000000", "main", "failure", "tray", "", "pop-*", "xpop-1"] {
            assert!(!is_popout_label(bad), "{bad}");
        }
        assert!(is_allowed_window("main"));
        for bad in ["failure", "tray", "Main", "", "pop-0"] {
            assert!(!is_allowed_window(bad), "{bad}");
        }
    }

    #[test]
    fn callers_are_main_or_a_popout_on_the_hubs_page() {
        let url = |s: &str| Url::parse(s).unwrap();
        for label in ["main", "pop-1", "pop-12"] {
            for ok in ["http://127.0.0.1:7420/", "http://127.0.0.1:7420/?popout=1#/deliverable/x", "http://127.0.0.1:7420/#/t/thr_1"] {
                assert!(is_allowed_caller(label, &url(ok), 7420), "{label} {ok}");
            }
        }
        for label in ["failure", "tray", "pop-0", "pop-x", ""] {
            assert!(!is_allowed_caller(label, &url("http://127.0.0.1:7420/"), 7420), "{label}");
        }
        for bad in [
            "http://127.0.0.1:7421/",
            "http://localhost:7420/",
            "https://127.0.0.1:7420/",
            "http://user@127.0.0.1:7420/",
            "http://user:pw@127.0.0.1:7420/",
            "http://127.0.0.1:7420/sandbox/frame.html",
            "http://127.0.0.1:7420/files/foo",
            "http://127.0.0.1:7420/%C5%BFandbox/frame.html",
            "tauri://localhost/",
            "file:///index.html",
        ] {
            assert!(!is_allowed_caller("pop-1", &url(bad), 7420), "{bad}");
            assert!(!is_allowed_caller("main", &url(bad), 7420), "{bad}");
        }
    }

    #[test]
    fn routes() {
        for ok in ["#/deliverable/dlv_1", "#/p/prj_1/inbox/ask_1", "#/t/thr_1", "#/deliverable/x?rev=2&note=n", "#/"] {
            assert_eq!(validate_hash(ok).as_deref(), Some(ok), "{ok}");
        }
        let long = format!("#/{}", "a".repeat(MAX_HASH - 2));
        assert!(validate_hash(&long).is_some());
        let too_long = format!("#/{}", "a".repeat(MAX_HASH - 1));
        for bad in [
            "",
            "#",
            "/t/x",
            "#t/x",
            "t/x",
            "#/t/x y",
            "#/t/\u{e9}",
            "#/t/x\n",
            "#/t/\u{7f}",
            "#/../x",
            "#/t/..",
            "#/t\\x",
            "#/pill://pair/abc",
            "#/x/PILL:share",
            "#/x/javascript://x",
            "#/x?u=https://evil.example",
            too_long.as_str(),
        ] {
            assert_eq!(validate_hash(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn titles() {
        assert_eq!(window_title(Some("Q4 plan"), PopoutKind::Deliverable), "Q4 plan — Pill");
        assert_eq!(window_title(None, PopoutKind::Deliverable), "Deliverable — Pill");
        assert_eq!(window_title(Some(""), PopoutKind::Ask), "Inbox Ask — Pill");
        assert_eq!(window_title(Some("  \u{202E}\u{200B}\n "), PopoutKind::Thread), "Thread — Pill");
        assert_eq!(window_title(Some("a\u{202E}b\u{2066}c\u{200F}d\u{FEFF}e\u{00AD}f\u{0007}g"), PopoutKind::Thread), "abcdefg — Pill");
        assert_eq!(window_title(Some("one \t\n two   three"), PopoutKind::Thread), "one two three — Pill");
        let long = "x".repeat(500);
        assert_eq!(window_title(Some(&long), PopoutKind::Thread), format!("{} — Pill", "x".repeat(MAX_TITLE)));
        let wide = "é".repeat(500);
        assert_eq!(window_title(Some(&wide), PopoutKind::Thread).chars().count(), MAX_TITLE + " — Pill".chars().count());
    }

    #[test]
    fn target_keys() {
        let longest = format!("thread:{}", "a".repeat(121));
        for ok in ["deliverable:dlv_01", "ask:ask_1", "thread:thr_1.a-b", longest.as_str()] {
            assert!(is_valid_target_key(ok), "{ok}");
        }
        let too_long = format!("thread:{}", "a".repeat(122));
        for bad in ["", "thread:a b", "thread:é", "thread:a/b", too_long.as_str()] {
            assert!(!is_valid_target_key(bad), "{bad}");
        }
        assert!(check(req(PopoutKind::Thread, "thread:thr_1", "#/t/thr_1")).is_ok());
        // The key names the kind asked for, and something after it.
        assert!(check(req(PopoutKind::Thread, "ask:ask_1", "#/t/thr_1")).is_err());
        assert!(check(req(PopoutKind::Ask, "ask:", "#/inbox/x")).is_err());
        assert!(check(req(PopoutKind::Deliverable, "deliverable:x y", "#/deliverable/x")).is_err());
        assert!(check(req(PopoutKind::Deliverable, "deliverable:x", "javascript:alert(1)")).is_err());
        let mut themed = req(PopoutKind::Ask, "ask:a", "#/inbox/a");
        themed.theme = Some("neon".into());
        assert!(check(themed).is_err());
    }

    #[test]
    fn requests_read_as_the_page_sends_them() {
        let r: OpenRequest = serde_json::from_value(serde_json::json!({ "kind": "ask", "targetKey": "ask:a", "hash": "#/inbox/a", "title": "Approve", "width": 700, "theme": "light" })).unwrap();
        let c = check(r).unwrap();
        assert_eq!(c.kind, PopoutKind::Ask);
        assert_eq!(c.title, "Approve — Pill");
        assert_eq!(c.size, (700.0, 820.0));
        assert_eq!(c.theme, Some(tauri::Theme::Light));
        assert!(serde_json::from_value::<OpenRequest>(serde_json::json!({ "kind": "page", "targetKey": "page:a", "hash": "#/" })).is_err());
    }

    #[test]
    fn sizes_and_themes() {
        assert_eq!(clamp_size(None, None, PopoutKind::Deliverable), (1040.0, 780.0));
        assert_eq!(clamp_size(None, None, PopoutKind::Ask), (760.0, 820.0));
        assert_eq!(clamp_size(None, None, PopoutKind::Thread), (880.0, 800.0));
        assert_eq!(clamp_size(Some(10.0), Some(10.0), PopoutKind::Thread), (MIN_W, MIN_H));
        assert_eq!(clamp_size(Some(1e9), Some(1e9), PopoutKind::Thread), (MAX_W, MAX_H));
        assert_eq!(clamp_size(Some(f64::NAN), Some(f64::INFINITY), PopoutKind::Ask), (760.0, 820.0));
        assert_eq!(clamp_size(Some(-5.0), Some(900.0), PopoutKind::Ask), (MIN_W, 900.0));
        assert_eq!(parse_theme(None), Ok(None));
        assert_eq!(parse_theme(Some("system")), Ok(None));
        assert_eq!(parse_theme(Some("dark")), Ok(Some(tauri::Theme::Dark)));
        assert_eq!(parse_theme(Some("light")), Ok(Some(tauri::Theme::Light)));
        assert!(parse_theme(Some("Dark")).is_err());
    }

    #[test]
    fn a_ground_is_six_hex_digits_and_nothing_else() {
        assert_eq!(parse_ground(None), Ok(None));
        assert_eq!(parse_ground(Some("#1E1E2E")), Ok(Some(Color(0x1E, 0x1E, 0x2E, 255))));
        assert_eq!(parse_ground(Some("#eff1f5")), Ok(Some(Color(0xEF, 0xF1, 0xF5, 255))));
        for bad in ["", "#", "1E1E2E", "#1E1E2", "#1E1E2E0", "#1E1E2EFF", "#1E1E2G", "#+1E1E2", " #1E1E2E", "#1E1E2E ", "red", "rgb(1 2 3)", "#ééé"] {
            assert_eq!(parse_ground(Some(bad)), Err("not a color".to_owned()), "{bad}");
        }
        // Read from what the page sends, and refused with it.
        let open = |ground: serde_json::Value| check(serde_json::from_value(serde_json::json!({ "kind": "ask", "targetKey": "ask:a", "hash": "#/inbox/a", "ground": ground })).unwrap());
        assert_eq!(open(serde_json::json!("#1E1E2E")).unwrap().ground, Some(Color(0x1E, 0x1E, 0x2E, 255)));
        assert_eq!(open(serde_json::Value::Null).unwrap().ground, None);
        assert!(open(serde_json::json!("url(x)")).is_err());
        assert_eq!(colorref(Color(0x1E, 0x2F, 0x3D, 255)), 0x003D_2F1E);
    }

    #[test]
    fn the_last_theme_and_ground_are_kept_for_the_next_window() {
        let state = PopoutState::default();
        assert_eq!(state.chrome(), Chrome::default(), "the system's before the page has said");
        let said = Chrome { theme: Some(tauri::Theme::Dark), ground: Some(Color(0x1E, 0x1E, 0x2E, 255)) };
        state.keep_chrome(said);
        assert_eq!(state.chrome(), said);
        // The system's theme, and an older page that says no ground: neither is left over from before.
        state.keep_chrome(Chrome::default());
        assert_eq!(state.chrome(), Chrome::default());
        // Every window on the hub's page is made with that title bar and dressed as it is made.
        for (name, src) in [("main.rs", include_str!("main.rs")), ("windows.rs", include_str!("windows.rs"))] {
            let code = &src[..src.find("#[cfg(test)]\nmod tests {").unwrap()];
            assert_eq!(code.matches("plain_title_bar(builder)").count(), 1, "{name}");
            assert!(code.contains(if name == "main.rs" { "windows::dress(&window, chrome.ground)" } else { "dress(&popout, req.ground.or(chrome(&app).ground))" }), "{name}");
        }
    }

    #[test]
    fn cascades_stay_inside_the_work_area() {
        let area = Area { x: 0.0, y: 25.0, w: 1440.0, h: 875.0 };
        assert_eq!(cascade_position(0, (880.0, 800.0), area), (48.0, 25.0 + (875.0f64 - 800.0).min(48.0)));
        let (x1, _) = cascade_position(1, (880.0, 600.0), area);
        assert_eq!(x1, 76.0);
        assert_eq!(cascade_position(8, (880.0, 600.0), area), cascade_position(0, (880.0, 600.0), area), "round again after eight");
        for n in 0..40 {
            for size in [(420.0, 520.0), (1040.0, 780.0), (2400.0, 1800.0)] {
                for area in [area, Area { x: -1920.0, y: 0.0, w: 1920.0, h: 1080.0 }, Area { x: 2560.0, y: 40.0, w: 1280.0, h: 760.0 }] {
                    let (x, y) = cascade_position(n, size, area);
                    assert!(x >= area.x && y >= area.y, "{n} {size:?} {area:?}");
                    if size.0 <= area.w {
                        assert!(x + size.0 <= area.x + area.w, "{n} {size:?} {area:?}");
                    } else {
                        assert_eq!(x, area.x);
                    }
                    if size.1 <= area.h {
                        assert!(y + size.1 <= area.y + area.h, "{n} {size:?} {area:?}");
                    } else {
                        assert_eq!(y, area.y);
                    }
                }
            }
        }
    }

    #[test]
    fn one_popout_per_target_at_most_twelve_labels_never_reused() {
        let mut p = Popouts::default();
        let all = |_: &str| true;
        assert_eq!(p.plan(&checked("deliverable:a", "#/deliverable/a"), all), Plan::New { label: "pop-1".into(), index: 0 });
        assert_eq!(p.plan(&checked("deliverable:a", "#/deliverable/a"), all), Plan::Existing { label: "pop-1".into() });
        assert_eq!(p.plan(&checked("deliverable:a", "#/deliverable/a?rev=2"), all), Plan::Existing { label: "pop-1".into() });
        assert_eq!(p.list()[0].hash, "#/deliverable/a?rev=2");
        for n in 2..=MAX_POPOUTS {
            assert_eq!(p.plan(&checked(&format!("deliverable:{n}"), "#/deliverable/x"), all), Plan::New { label: format!("pop-{n}"), index: n - 1 });
        }
        assert_eq!(p.plan(&checked("deliverable:more", "#/deliverable/more"), all), Plan::Full);
        // One already open still comes forward at the cap.
        assert!(matches!(p.plan(&checked("deliverable:3", "#/deliverable/x"), all), Plan::Existing { .. }));
        p.forget("pop-3");
        assert_eq!(p.plan(&checked("deliverable:more", "#/deliverable/more"), all), Plan::New { label: format!("pop-{}", MAX_POPOUTS + 1), index: MAX_POPOUTS - 1 });
        // One still being made is kept though no window has its label yet; a
        // window gone without word is dropped before planning.
        let mut q = Popouts::default();
        q.plan(&checked("deliverable:a", "#/deliverable/a"), all);
        assert!(matches!(q.plan(&checked("deliverable:a", "#/deliverable/a"), |_| false), Plan::Existing { .. }));
        q.built("pop-1");
        assert_eq!(q.plan(&checked("deliverable:a", "#/deliverable/a"), |_| false), Plan::New { label: "pop-2".into(), index: 0 });
        assert_eq!(q.list().len(), 1);
        for e in p.list() {
            assert!(is_popout_label(&e.label), "{}", e.label);
        }
    }

    #[test]
    fn a_popout_asked_again_is_always_told_its_route() {
        let mut p = Popouts::default();
        let all = |_: &str| true;
        let first = p.plan(&checked("deliverable:a", "#/deliverable/a"), all);
        assert_eq!(navigate_for(&first, "#/deliverable/a"), None, "a new pop-out opens on its route");
        // The same route again (the pop-out may have moved on since): told anyway, for its own label.
        let again = p.plan(&checked("deliverable:a", "#/deliverable/a"), all);
        assert_eq!(again, Plan::Existing { label: "pop-1".into() });
        let (to, navigate) = navigate_for(&again, "#/deliverable/a").unwrap();
        assert_eq!(to, "pop-1");
        assert_eq!(navigate, Navigate { hash: "#/deliverable/a".into(), label: "pop-1".into() });
        assert_eq!(serde_json::to_value(&navigate).unwrap(), serde_json::json!({ "hash": "#/deliverable/a", "label": "pop-1" }));
        assert_eq!(navigate_for(&Plan::Full, "#/x"), None);
    }

    #[test]
    fn the_last_window_closing_opens_main_again_even_two_at_once() {
        let labels = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // `main` open: closing a pop-out is never the last.
        let mut p = Popouts::default();
        assert!(!p.closing_last("pop-1", &labels(&["main", "pop-1"])));
        assert!(!p.reopen_main);
        // `main` closed, two pop-outs asked to close at once, neither gone yet: the second is the last.
        let mut q = Popouts::default();
        assert!(!q.closing_last("pop-1", &labels(&["pop-1", "pop-2"])));
        assert!(q.closing_last("pop-2", &labels(&["pop-1", "pop-2"])));
        assert!(q.reopen_main);
        // Windows that are not Pill's own never hold it open.
        let mut r = Popouts::default();
        assert!(r.closing_last("pop-3", &labels(&["pop-3", "failure", "tray"])));
        // Gone, a closing pop-out is forgotten, so a pop-out of that label (never reused) is never mistaken for it.
        q.forget("pop-1");
        assert!(!q.closing.contains("pop-1"));
    }

    #[test]
    fn main_opens_again_on_the_taps_link_and_its_route() {
        assert_eq!(main_suffix(None, None), "");
        assert_eq!(main_suffix(None, Some("#/t/x")), "#/t/x");
        assert_eq!(main_suffix(Some("pill://ask/ask_1?p=a&b=c"), None), "?launch=pill%3A%2F%2Fask%2Fask_1%3Fp%3Da%26b%3Dc");
        assert_eq!(main_suffix(Some("/inbox/x#y"), Some("#/t/x")), "?launch=%2Finbox%2Fx%23y#/t/x");
        let url = Url::parse(&format!("http://127.0.0.1:7420/{}", main_suffix(Some("pill://t/thr_1"), None))).unwrap();
        assert_eq!(url.query_pairs().find(|(k, _)| k == "launch").map(|(_, v)| v.into_owned()).as_deref(), Some("pill://t/thr_1"));
        assert_eq!(url.fragment(), None);
        assert!(crate::host_proof::is_allowed_caller("main", &url, 7420), "still the hub's own page");
    }

    #[test]
    fn focus_is_anywhere_among_the_windows() {
        assert_eq!(any_focused([]), None);
        assert_eq!(any_focused([None, None]), None);
        assert_eq!(any_focused([Some(false), None]), Some(false));
        assert_eq!(any_focused([Some(false), Some(true)]), Some(true));
        assert_eq!(any_focused([None, Some(true), Some(false)]), Some(true));
    }

    #[test]
    fn popout_urls_stay_on_the_hubs_origin() {
        let url = popout_url(7420, "#/deliverable/x?rev=2").unwrap();
        assert_eq!(url.as_str(), "http://127.0.0.1:7420/?popout=1#/deliverable/x?rev=2");
        assert_eq!(crate::allow_navigation(&url, 7420), crate::NavAction::Allow);
        assert!(is_allowed_caller("pop-1", &url, 7420));
    }

    /// Tauri reads a capability's window labels as glob patterns: `*` alone here.
    fn glob(pattern: &str, label: &str) -> bool {
        match pattern.split_once('*') {
            None => pattern == label,
            Some((head, tail)) => label.len() >= head.len() + tail.len() && label.starts_with(head) && label.ends_with(tail),
        }
    }

    #[test]
    fn the_capability_names_the_hubs_origin_main_and_the_popouts_alone() {
        let text = capability(7420);
        let cap: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(cap["identifier"], "pill-windows-7420");
        assert_eq!(cap["local"], false);
        assert_eq!(cap["windows"], serde_json::json!(["main", "pop-*"]));
        assert!(cap.get("webviews").is_none());
        assert_eq!(cap["remote"]["urls"], serde_json::json!(["http://127.0.0.1:7420"]));
        let permissions: Vec<&str> = cap["permissions"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
        assert_eq!(
            permissions,
            [
                "allow-pill-window-open",
                "allow-pill-window-focus-main",
                "allow-pill-window-close",
                "allow-pill-window-set-theme",
                "allow-pill-window-list",
                "core:event:allow-listen",
                "core:event:allow-unlisten",
            ]
        );
        let parsed: tauri::utils::acl::capability::CapabilityFile = text.parse().unwrap();
        let tauri::utils::acl::capability::CapabilityFile::Capability(parsed) = parsed else { panic!("one capability") };
        assert!(!parsed.local);
        for w in &parsed.windows {
            assert!(!w.contains(['?', '[']), "{w}");
        }
        let matches = |label: &str| parsed.windows.iter().any(|w| glob(w, label));
        for ok in ["main", "pop-1", "pop-12"] {
            assert!(matches(ok), "{ok}");
        }
        for bad in ["failure", "tray", "Main", "popout", "pop"] {
            assert!(!matches(bad), "{bad}");
        }
        let remote = parsed.remote.unwrap();
        assert_eq!(remote.urls.len(), 1);
        let pattern: tauri::utils::url::UrlPattern = remote.urls[0].parse().unwrap();
        for url in ["http://127.0.0.1:7420/", "http://127.0.0.1:7420/?popout=1#/t/x"] {
            assert!(pattern.test(&url.parse().unwrap()), "{url}");
        }
        for url in ["http://127.0.0.1:7421/", "https://127.0.0.1:7420/", "http://localhost:7420/", "tauri://localhost/"] {
            assert!(!pattern.test(&url.parse().unwrap()), "{url}");
        }
        assert_ne!(capability(7421), text);
    }

    #[test]
    fn ruling_44_and_the_notifications_stay_mains_alone() {
        for cap in [crate::host_proof::capability(7420), crate::notify::capability(7420)] {
            let cap: serde_json::Value = serde_json::from_str(&cap).unwrap();
            assert_eq!(cap["windows"], serde_json::json!(["main"]), "{cap}");
        }
        // These windows' capability grants neither.
        let ours = capability(7420);
        assert!(!ours.contains("host-proof") && !ours.contains("notify"));
        // A pop-out's seed carries no machine id and no host proof hooks.
        let src = include_str!("windows.rs");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        assert!(code.contains("crate::script::init_script(&page, None)"));
        assert_eq!(code.matches("init_script(").count(), 1);
        // The media proxy is the one other capability a pop-out gets.
        let media: serde_json::Value = serde_json::from_str(&crate::media_proxy::capability(7420)).unwrap();
        assert_eq!(media["windows"], serde_json::json!(["main", POPOUT_GLOB]));
    }

    #[test]
    fn every_permission_exists_in_the_apps_acl() {
        let manifests: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/acl-manifests.json"))).unwrap();
        let cap: serde_json::Value = serde_json::from_str(&capability(7420)).unwrap();
        let permissions = cap["permissions"].as_array().unwrap();
        assert_eq!(permissions.len(), COMMANDS.len() + 2);
        for permission in permissions {
            let permission = permission.as_str().unwrap();
            let (plugin, name) = permission.rsplit_once(':').unwrap_or(("__app-acl__", permission));
            assert!(manifests[plugin]["permissions"].get(name).is_some(), "{permission} is not in the app's ACL ({plugin})");
        }
        for command in COMMANDS {
            let allowed = &manifests["__app-acl__"]["permissions"][format!("allow-{}", command.replace('_', "-"))]["commands"]["allow"];
            assert_eq!(allowed, &serde_json::json!([command]), "{command}");
        }
    }

    #[test]
    fn every_command_is_built_and_handled() {
        let build = include_str!("../build.rs");
        let main = include_str!("main.rs");
        let handler = &main[main.find("generate_handler![").unwrap()..];
        let handler = &handler[..handler.find(']').unwrap()];
        for command in COMMANDS {
            assert!(build.contains(&format!("\"{command}\"")), "build.rs does not name {command}");
            assert!(handler.contains(&format!("windows::{command}")), "main.rs does not handle {command}");
        }
        // `main` gets this IPC, and `main` alone gets the host proof's.
        assert!(main.contains("windows::allow_ipc(app, port)"));
        assert!(main.contains("app.manage(windows::PopoutState::new(app.handle()))"));
        // A reopen is no quit: the Menu Bar's close-to-tray is only switched off when the exit goes ahead.
        assert!(main.contains("let prevented = windows::on_run_event(app, &event);\n            if should_begin_shutdown_on_exit_requested(prevented) {\n                tray::quitting(app);"));
        // Another copy opened with only pop-outs up opens `main` again (`tray::show_main`).
        assert!(main.contains("let has_main = handle.get_webview_window(notify::MAIN).is_some() || windows::has_popouts(&handle);"));
        // The Menu Bar's Open Pill with `main` gone opens it again.
        let tray = include_str!("tray.rs");
        assert!(tray.contains("crate::windows::reopen_main_at(app, route.filter(|r| valid_route(r)));"));
    }
}
