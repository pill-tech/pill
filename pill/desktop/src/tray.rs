//! The Menu Bar (system tray) companion and the global shortcut's runtime,
//! both off until the person turns them on (Settings → General → This
//! device). What it keeps, `<app data>/desktop-companion.json`:
//!
//! `{ version: 1, tray_enabled: false, close_to_tray: true,
//!    hotkey_enabled: false, hotkey_accelerator: null,
//!    hotkey_action: "quick_capture" }`
//!
//! and, once the page has said which language it is in (`i18n`), `locale`;
//! written whole (a temporary file renamed over it, `0600` on Unix); a file
//! missing, unreadable or not JSON reads as those defaults.
//!
//! With the Menu Bar on: a tray icon (`pill-tray`, a template image on
//! macOS) whose left click opens the popover (`#/tray`, 380×520, on the
//! hub's own origin, with the same navigation guard and start script as
//! the main window but never `__pillHere` / `__pillHostProof`: Ruling 44
//! stays the main window's alone), whose right click is a menu (Open Pill,
//! Quick Capture, Settings…, Quit Pill; over them, while an update is
//! ready, a restart into it), and, with `close_to_tray`, closing
//! the main window hides it while the hub keeps running (the Dock or Open
//! Pill brings it back). With the Menu Bar off, closing the window quits as
//! it always did.
//!
//! IPC, granted at run time for the hub's exact origin (`capabilities`) and
//! checked again in each command (`allowed_caller`): the settings and the
//! pulse the main window alone may change; the popover may only read the
//! state, open the main window, hide itself or quit.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

use crate::hotkey::{self, Action, Platform, Problem, RegisterError};
use crate::i18n::{self, Choice, DesktopLocale, T};
use crate::workspace::Page;
use crate::notify::MAIN;

/// The popover's window.
pub const TRAY: &str = "tray";
/// The tray icon's id.
pub const TRAY_ID: &str = "pill-tray";
/// To the popover: put the focus in the Quick-Capture composer.
pub const FOCUS_COMPOSER_EVENT: &str = "pill://companion-focus-composer";
/// To the main window: go to this address (`{ route: "#/inbox/…" }`).
pub const NAVIGATE_EVENT: &str = "pill://companion-navigate";
/// To both: the companion's state changed (`State`).
pub const STATE_EVENT: &str = "pill://companion-state";

/// What only the main window may call: the settings and the pulse.
pub const MAIN_COMMANDS: [&str; 6] = ["pill_companion_set_tray", "pill_companion_set_close_to_tray", "pill_companion_set_hotkey", "pill_hotkey_set_recording", "pill_hotkey_open_permissions", "pill_tray_set_status"];
/// What the main window and the popover may call.
pub const SHARED_COMMANDS: [&str; 4] = ["pill_companion_get_state", "pill_tray_open_main", "pill_tray_hide", "pill_app_quit"];

const FILE: &str = "desktop-companion.json";
/// Present only while the tray is built at launch (`init`): one left behind means that build took the app down.
const BUILDING: &str = "desktop-companion.tray-building";
/// A recording Settings started and never ended (a reload, a crash) gives the shortcut back after this long.
const RECORDING_MOST: Duration = Duration::from_secs(30);
/// The hidden popover's window goes after this long unused, and with it its copy of the app.
const POPOVER_IDLE: Duration = Duration::from_secs(60);
/// The most bytes the file is read from: anything bigger is not ours.
const MOST_BYTES: u64 = 64 * 1024;
const POPOVER_W: f64 = 380.0;
const POPOVER_H: f64 = 520.0;
/// The popover stays up this long after it is shown before a lost focus hides it (the click that opened it).
const SHOW_GRACE: Duration = Duration::from_millis(150);
/// A click on the icon this soon after the popover hid on losing the focus to it closes, never reopens.
const TOGGLE_GRACE: Duration = Duration::from_millis(300);

// ------------------------------------------------------------------------------------------------ preferences

/// What the person chose, kept on this device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub version: u32,
    pub tray_enabled: bool,
    pub close_to_tray: bool,
    pub hotkey_enabled: bool,
    pub hotkey_accelerator: Option<String>,
    pub hotkey_action: Action,
    /// The language the page last said it is in (`Choice::name`): none until it has said one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { version: 1, tray_enabled: false, close_to_tray: true, hotkey_enabled: false, hotkey_accelerator: None, hotkey_action: Action::QuickCapture, locale: None }
    }
}

impl Prefs {
    /// The file, or the defaults when it is missing, too big or not ours.
    pub fn load(path: &Path) -> Prefs {
        let read = || -> Option<Prefs> {
            let meta = std::fs::metadata(path).ok()?;
            if !meta.is_file() || meta.len() > MOST_BYTES {
                return None;
            }
            let text = std::fs::read_to_string(path).ok()?;
            match serde_json::from_str::<Prefs>(&text) {
                Ok(p) => Some(p),
                Err(err) => {
                    eprintln!("pill-desktop: {FILE} is not readable ({err}); the Menu Bar and the shortcut stay off");
                    None
                }
            }
        };
        let mut p = read().unwrap_or_default();
        p.version = 1;
        p.hotkey_accelerator = p.hotkey_accelerator.filter(|a| !a.trim().is_empty() && a.len() <= hotkey::MOST);
        p.locale = p.locale.filter(|name| Choice::parse(Some(name)).is_some());
        p
    }

    /// The language to open in: the one kept, or `unsaid` until the page has been in one (`i18n::unsaid`).
    fn opens_in(&self, unsaid: DesktopLocale) -> DesktopLocale {
        self.locale.as_deref().and_then(|name| Choice::parse(Some(name))).map_or(unsaid, Choice::locale)
    }

    /// Written whole: a fresh temporary file beside it (never one left there, nor a link put in its place), then
    /// renamed over it and the folder synced, so a crash leaves the old file or the new one.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let body = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        // Windows: owner-only from its first moment, put in place in one
        // step (`pill-platform`'s access list and `ReplaceFileW`, with its
        // wait while another handle reads it).
        #[cfg(windows)]
        {
            crate::win_os::write_private_atomic(path, &body)
        }
        #[cfg(not(windows))]
        {
            Self::save_elsewhere(path, &body)
        }
    }

    #[cfg(not(windows))]
    fn save_elsewhere(path: &Path, body: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        let tmp = path.with_extension("json.tmp");
        // A file or link left at the temporary name goes first (a link itself, never what it points at).
        match std::fs::remove_file(&tmp) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        {
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
            }
            let mut f = opts.open(&tmp)?;
            f.write_all(body)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, path)?;
        // The rename has happened, so the new file is what is there: syncing the folder is best-effort, and its
        // failing never says "not saved" for a file that was (the choices in memory and on disk stay the same).
        #[cfg(unix)]
        if let Some(dir) = path.parent() {
            if let Ok(d) = std::fs::File::open(dir) {
                let _ = d.sync_all();
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------------ state

/// Where the global shortcut stands, as Settings says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HotkeyStatus {
    /// Turned off.
    Off,
    /// Held by the system for Pill.
    Active,
    /// Let go while Settings records a new one.
    Paused,
    /// Not a shortcut that can be used.
    Invalid { problem: Problem },
    /// The system keeps it (`owner`), or another app holds it (no owner).
    Conflict { owner: Option<T> },
    /// This system has no global shortcuts here (`wayland`, `windows`, `no_display`, `no_x11`).
    Unsupported { reason: String },
    /// Anything else.
    Error { reason: String },
}

/// What the page reads: the choices and what is in effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct State {
    pub platform: &'static str,
    pub hotkey_supported: bool,
    pub tray_enabled: bool,
    pub close_to_tray: bool,
    pub hotkey_enabled: bool,
    pub hotkey_accelerator: Option<String>,
    pub hotkey_action: Action,
    pub tray_active: bool,
    /// Why the Menu Bar is on but not shown: `no_tray_host` (Linux with no StatusNotifier host), `failed`.
    pub tray_reason: Option<&'static str>,
    pub hotkey: HotkeyStatus,
    pub recording: bool,
}

pub struct Companion {
    file: PathBuf,
    prefs: Mutex<Prefs>,
    registration: Mutex<Option<hotkey::Registration>>,
    status: Mutex<HotkeyStatus>,
    recording: AtomicBool,
    tray_active: AtomicBool,
    tray_reason: Mutex<Option<&'static str>>,
    quitting: AtomicBool,
    pulse: Mutex<(u32, u32)>,
    /// The version a restart would put in now, which the menu offers.
    update: Mutex<Option<String>>,
    shown_at: Mutex<Option<Instant>>,
    hidden_at: Mutex<Option<Instant>>,
    /// The page the windows show now.
    page: Mutex<Option<Page>>,
    /// The capabilities added, by port and which of the two (`capabilities`), so a retry adds only what is missing.
    allowed: Mutex<Vec<(u16, usize)>>,
    /// Bumped each time recording starts or ends: a 30s expiry ends only the recording it was set for.
    recording_turn: AtomicU64,
    /// Bumped each time the popover is shown or hidden: an idle teardown takes only the hide it was set for.
    popover_turn: AtomicU64,
    /// Beside the file while the tray is being built at launch: found at the next launch, the build aborted the app.
    building: PathBuf,
    /// Bumped each time the shortcut is asked for again (Linux, off the main thread): a registration that finishes after
    /// a newer one was asked for is let go, never put in place of it.
    #[cfg(target_os = "linux")]
    hotkey_turn: AtomicU64,
    /// One registration at a time (Linux): the old grab is let go before the next is asked for, never both at once.
    #[cfg(target_os = "linux")]
    hotkey_lane: Mutex<()>,
    /// A watch for a tray host appearing is running (Linux): one at most.
    #[cfg(target_os = "linux")]
    tray_watch: AtomicBool,
    /// Told when the Menu Bar is turned off (Linux): the watch ends at once, and its bus connection with it.
    #[cfg(target_os = "linux")]
    tray_watch_stop: tokio::sync::Notify,
    /// Settings' ask for a tray host is running in the background (Linux): one at most.
    #[cfg(target_os = "linux")]
    tray_probe: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Companion {
    fn new(data: &Path) -> Companion {
        let file = data.join(FILE);
        let prefs = Prefs::load(&file);
        Companion {
            file,
            prefs: Mutex::new(prefs),
            registration: Mutex::new(None),
            status: Mutex::new(HotkeyStatus::Off),
            recording: AtomicBool::new(false),
            tray_active: AtomicBool::new(false),
            tray_reason: Mutex::new(None),
            quitting: AtomicBool::new(false),
            pulse: Mutex::new((0, 0)),
            update: Mutex::new(None),
            shown_at: Mutex::new(None),
            hidden_at: Mutex::new(None),
            page: Mutex::new(None),
            allowed: Mutex::new(Vec::new()),
            recording_turn: AtomicU64::new(0),
            popover_turn: AtomicU64::new(0),
            building: data.join(BUILDING),
            #[cfg(target_os = "linux")]
            hotkey_turn: AtomicU64::new(0),
            #[cfg(target_os = "linux")]
            hotkey_lane: Mutex::new(()),
            #[cfg(target_os = "linux")]
            tray_watch: AtomicBool::new(false),
            #[cfg(target_os = "linux")]
            tray_watch_stop: tokio::sync::Notify::new(),
            #[cfg(target_os = "linux")]
            tray_probe: AtomicBool::new(false),
        }
    }

    fn state(&self) -> State {
        let p = lock(&self.prefs).clone();
        State {
            platform: Platform::current().name(),
            hotkey_supported: hotkey::support().is_ok(),
            tray_enabled: p.tray_enabled,
            close_to_tray: p.close_to_tray,
            hotkey_enabled: p.hotkey_enabled,
            hotkey_accelerator: p.hotkey_accelerator,
            hotkey_action: p.hotkey_action,
            tray_active: self.tray_active.load(Ordering::SeqCst),
            tray_reason: *lock(&self.tray_reason),
            hotkey: lock(&self.status).clone(),
            recording: self.recording.load(Ordering::SeqCst),
        }
    }

    /// The tray build took the app down last time: the Menu Bar off, on disk if it can be written and for this run
    /// even when it cannot (the build is never tried again now), and why said. Whether the file says so now.
    fn turn_off_after_crash(&self) -> bool {
        let saved = match self.change(|p| p.tray_enabled = false) {
            Ok(()) => true,
            Err(err) => {
                eprintln!("pill-desktop: turning the Menu Bar off: {err}");
                false
            }
        };
        lock(&self.prefs).tray_enabled = false;
        *lock(&self.tray_reason) = Some("failed");
        saved
    }

    /// At launch: a marker left by a build that took the app down turns the Menu Bar off. The marker goes only once
    /// the file says the Menu Bar is off; unsaved, it stays, so the next launch keeps the build off too.
    fn recover_from_crashed_build(&self) {
        if !self.building.exists() {
            return;
        }
        eprintln!("pill-desktop: the Menu Bar icon took Pill down as it opened last time; the Menu Bar is off");
        if self.turn_off_after_crash() {
            let _ = std::fs::remove_file(&self.building);
        }
    }

    fn change(&self, f: impl FnOnce(&mut Prefs)) -> Result<(), String> {
        let mut p = lock(&self.prefs);
        let mut next = p.clone();
        f(&mut next);
        next.save(&self.file).map_err(|e| format!("not saved: {e}"))?;
        *p = next;
        Ok(())
    }

    /// Keeps `choice` for the next launch, then `set`s it for this one, which happens even when it cannot be kept. One
    /// at a time, so what is kept and what is shown are the same choice. None, with nothing kept or set, for English
    /// while nothing is kept and the shell is in it (`shown`) already: every page is in it before its hub offers
    /// another, so it says nothing new. A shell opened in the system's language (`i18n::unsaid`) does follow it.
    fn keep_locale<A>(&self, choice: Choice, shown: impl FnOnce() -> DesktopLocale, set: impl FnOnce() -> A) -> Option<A> {
        let mut p = lock(&self.prefs);
        if p.locale.is_none() && choice == Choice::Of(DesktopLocale::En) && shown() == DesktopLocale::En {
            return None;
        }
        // The page says it at each start: nothing is written for the one kept already.
        if p.locale.as_deref() != Some(choice.name()) {
            let next = Prefs { locale: Some(choice.name().to_owned()), ..p.clone() };
            match next.save(&self.file) {
                Ok(()) => *p = next,
                Err(err) => eprintln!("pill-desktop: the language is not kept: {err}"),
            }
        }
        Some(set())
    }
}

/// The shell is in `taken` from here on, as `choice` asked: the language it was in. None: it stays in that one
/// (`keep_locale`).
pub fn take_locale<R: Runtime>(app: &AppHandle<R>, choice: Choice, taken: DesktopLocale) -> Option<DesktopLocale> {
    app.state::<Companion>().keep_locale(choice, i18n::current, || i18n::set_current(taken))
}

/// On the main thread, as the app is set up: reads the file, and puts the
/// tray up and the shortcut in only when they were turned on. The tray is
/// built once the system says it has a tray host (Linux), off this thread;
/// a build that took the app down last time (its marker still there) turns
/// the Menu Bar off instead, so Pill always opens.
pub fn init<R: Runtime>(app: &AppHandle<R>, data: &Path) {
    app.manage(Companion::new(data));
    let c = app.state::<Companion>();
    c.recover_from_crashed_build();
    let locale = lock(&c.prefs).opens_in(i18n::unsaid());
    if i18n::set_current(locale) != locale {
        i18n::redraw(app);
    }
    if lock(&c.prefs).tray_enabled {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            let host = tray_host().await;
            let h = handle.clone();
            let _ = handle.run_on_main_thread(move || {
                // Turned off while the system was asked: nothing to build.
                if !lock(&h.state::<Companion>().prefs).tray_enabled {
                    return;
                }
                let got = try_tray_marked(&h, host);
                #[cfg(target_os = "linux")]
                if got == Err("no_tray_host") {
                    watch_tray_host(&h);
                }
                #[cfg(not(target_os = "linux"))]
                let _ = got;
                broadcast(&h);
            });
        });
    }
    apply_hotkey_then_broadcast(app);
}

/// The StatusNotifier watcher's bus name (Linux): a host shows icons through it.
#[cfg(target_os = "linux")]
const SNI_WATCHER: &str = "org.kde.StatusNotifierWatcher";
#[cfg(target_os = "linux")]
const DBUS: &str = "org.freedesktop.DBus";

/// Whether the desktop shows tray icons at all: on Linux, a StatusNotifier
/// host on the session bus or, failing that, an X11 system tray (an owner
/// of `_NET_SYSTEM_TRAY_S<screen>`: i3bar, polybar, tint2, trayer); GNOME
/// without its AppIndicator extension has neither, and an icon made there
/// is never seen. Elsewhere always.
#[cfg(target_os = "linux")]
async fn tray_host() -> bool {
    let sni = async {
        match zbus::Connection::session().await {
            Ok(conn) => sni_owned(&conn).await,
            Err(_) => false,
        }
    };
    if matches!(tokio::time::timeout(Duration::from_secs(2), sni).await, Ok(true)) {
        return true;
    }
    // Under Wayland no X11 tray is shown (and asking would start Xwayland for nothing).
    if crate::hotkey::is_wayland() || std::env::var_os("DISPLAY").is_none_or(|v| v.is_empty()) {
        return false;
    }
    // Off the async threads (opening a display can hang on a remote one), and never waited on for more than 2s.
    matches!(tokio::time::timeout(Duration::from_secs(2), tauri::async_runtime::spawn_blocking(x11::system_tray_owned)).await, Ok(Ok(true)))
}

/// Whether the StatusNotifier watcher has an owner on this bus, asked within 2s.
#[cfg(target_os = "linux")]
async fn sni_owned(conn: &zbus::Connection) -> bool {
    let ask = async {
        let reply = conn.call_method(Some(DBUS), "/org/freedesktop/DBus", Some(DBUS), "NameHasOwner", &(SNI_WATCHER,)).await.ok()?;
        reply.body().deserialize::<bool>().ok()
    };
    matches!(tokio::time::timeout(Duration::from_secs(2), ask).await, Ok(Some(true)))
}

/// The X11 system tray (the freedesktop System Tray spec), asked over a display connection of its own. libX11 is
/// opened at run time, so a Wayland-only machine still starts.
#[cfg(target_os = "linux")]
mod x11 {
    use std::ffi::{c_char, c_int, c_ulong, c_void, CString};

    type Display = c_void;

    struct Xlib {
        open: unsafe extern "C" fn(*const c_char) -> *mut Display,
        close: unsafe extern "C" fn(*mut Display) -> c_int,
        screen: unsafe extern "C" fn(*mut Display) -> c_int,
        intern: unsafe extern "C" fn(*mut Display, *const c_char, c_int) -> c_ulong,
        owner: unsafe extern "C" fn(*mut Display, c_ulong) -> c_ulong,
    }

    fn lib() -> Option<&'static Xlib> {
        static LIB: std::sync::OnceLock<Option<Xlib>> = std::sync::OnceLock::new();
        LIB.get_or_init(|| {
            // SAFETY: dlopen of the system's libX11, kept open for the app's life; each symbol is cast to the
            // signature Xlib.h gives it.
            unsafe {
                let handle = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                if handle.is_null() {
                    return None;
                }
                let sym = |name: &std::ffi::CStr| {
                    let p = libc::dlsym(handle, name.as_ptr());
                    (!p.is_null()).then_some(p)
                };
                Some(Xlib {
                    open: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const c_char) -> *mut Display>(sym(c"XOpenDisplay")?),
                    close: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Display) -> c_int>(sym(c"XCloseDisplay")?),
                    screen: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Display) -> c_int>(sym(c"XDefaultScreen")?),
                    intern: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Display, *const c_char, c_int) -> c_ulong>(sym(c"XInternAtom")?),
                    owner: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Display, c_ulong) -> c_ulong>(sym(c"XGetSelectionOwner")?),
                })
            }
        })
        .as_ref()
    }

    /// The selection a system tray owns on a screen.
    pub fn selection(screen: i32) -> String {
        format!("_NET_SYSTEM_TRAY_S{screen}")
    }

    /// Whether something owns the default screen's system-tray selection. Blocking: call it off the async threads.
    pub fn system_tray_owned() -> bool {
        let Some(x) = lib() else { return false };
        // SAFETY: every call is on a display opened here and closed before return; the atom's name lives through it.
        // `only_if_exists` never makes an atom, and asking a selection's owner raises no X error.
        unsafe {
            let display = (x.open)(std::ptr::null());
            if display.is_null() {
                return false;
            }
            let owned = match CString::new(selection((x.screen)(display))) {
                Ok(name) => {
                    let atom = (x.intern)(display, name.as_ptr(), 1);
                    atom != 0 && (x.owner)(display, atom) != 0
                }
                Err(_) => false,
            };
            (x.close)(display);
            owned
        }
    }
}

#[cfg(not(target_os = "linux"))]
async fn tray_host() -> bool {
    true
}

/// The page is there: the popover may be made for it, and both windows get the companion's IPC.
pub fn page_ready<R: Runtime>(app: &AppHandle<R>, page: &Page) {
    let c = app.state::<Companion>();
    let port = page.port;
    *lock(&c.page) = Some(page.clone());
    let mut allowed = lock(&c.allowed);
    for (i, cap) in capabilities(port).into_iter().enumerate() {
        if allowed.contains(&(port, i)) {
            continue;
        }
        match app.add_capability(cap) {
            Ok(()) => allowed.push((port, i)),
            // The app still runs; Settings shows no Menu Bar rows. A later call adds only what is missing.
            Err(err) => eprintln!("pill-desktop: the companion capability: {err}"),
        }
    }
}

/// The page before is going, and what the Menu Bar said of it with it (`workspace`): its counts, its popover, and a
/// shortcut left recording. On the main thread.
pub fn page_gone<R: Runtime>(app: &AppHandle<R>) {
    stop_recording(app);
    destroy_popover(app);
    let c = app.state::<Companion>();
    *lock(&c.page) = None;
    *lock(&c.pulse) = (0, 0);
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tooltip(i18n::current(), 0, 0)));
        #[cfg(target_os = "macos")]
        let _ = tray.set_title(badge(0));
    }
}

/// The two capabilities for the hub's exact origin: the settings for the main window alone, the rest for both.
pub fn capabilities(port: u16) -> [String; 2] {
    let allow = |c: &&str| format!("allow-{}", c.replace('_', "-"));
    let main: Vec<String> = MAIN_COMMANDS.iter().map(allow).collect();
    let mut shared: Vec<String> = SHARED_COMMANDS.iter().map(allow).collect();
    shared.push("core:event:allow-listen".into());
    shared.push("core:event:allow-unlisten".into());
    [
        serde_json::json!({
            "identifier": format!("companion-main-{port}"),
            "description": "The hub's own page in the main window may turn the Menu Bar and the global shortcut on and off and tell the tray its counts.",
            "local": false,
            "remote": { "urls": [crate::script::origin(port)] },
            "windows": [MAIN],
            "permissions": main,
        })
        .to_string(),
        serde_json::json!({
            "identifier": format!("companion-shared-{port}"),
            "description": "The hub's own page in the main window or the Menu Bar popover may read the companion's state, open the main window, hide the popover or quit.",
            "local": false,
            "remote": { "urls": [crate::script::origin(port)] },
            "windows": [MAIN, TRAY],
            "permissions": shared,
        })
        .to_string(),
    ]
}

/// Whether a call comes from the hub's own page (as the host proof checks it) in the main window, or in the
/// popover when `tray_too`.
pub fn allowed_caller(label: &str, url: &Url, port: u16, tray_too: bool) -> bool {
    (label == MAIN || (tray_too && label == TRAY)) && crate::host_proof::is_allowed_caller(MAIN, url, port)
}

fn check<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, tray_too: bool) -> Result<(), String> {
    let port = lock(&app.state::<Companion>().page).as_ref().map(|page| page.port).ok_or_else(|| "Pill is not running".to_owned())?;
    let url = window.url().map_err(|_| "no page".to_owned())?;
    if allowed_caller(window.label(), &url, port, tray_too) {
        Ok(())
    } else {
        Err("not allowed".into())
    }
}

/// Runs `f` on the main thread (the tray, windows and Carbon live there) and waits for it without blocking it.
pub(crate) async fn on_main<R: Runtime, T: Send + 'static>(app: &AppHandle<R>, f: impl FnOnce(&AppHandle<R>) -> T + Send + 'static) -> Result<T, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(f(&handle));
    })
    .map_err(|e| e.to_string())?;
    rx.await.map_err(|_| "Pill is closing".to_owned())
}

/// Tells both windows the state changed: once (each window's listener hears every target).
fn broadcast<R: Runtime>(app: &AppHandle<R>) -> State {
    let state = app.state::<Companion>().state();
    let _ = app.emit(STATE_EVENT, state.clone());
    state
}

// ------------------------------------------------------------------------------------------------ the tray

/// The tray's tooltip: `Pill`, or `Pill — 2 running, 1 waiting` (the counts that are not zero).
pub fn tooltip(locale: DesktopLocale, running: u32, waiting: u32) -> String {
    let mut parts = Vec::new();
    if running > 0 {
        parts.push(i18n::count(T::Running, locale, running));
    }
    if waiting > 0 {
        parts.push(i18n::count(T::Waiting, locale, waiting));
    }
    if parts.is_empty() {
        "Pill".into()
    } else {
        format!("{}{}", T::TooltipLead.of(locale), parts.join(T::TooltipJoin.of(locale)))
    }
}

/// The badge beside the icon on macOS: the waiting count, capped, or none.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn badge(waiting: u32) -> Option<String> {
    match waiting {
        0 => None,
        1..=99 => Some(waiting.to_string()),
        _ => Some("99+".into()),
    }
}

/// The Pill mark, drawn: a capsule on the diagonal, its two halves apart. A
/// template (black on clear, macOS tints it) or, elsewhere, Paper filled with
/// an Ink edge so it reads on a light or a dark panel.
pub fn icon_rgba(size: u32, template: bool) -> Vec<u8> {
    let s = size as f64;
    let c = s / 2.0;
    let half = s * 0.23;
    let r = s * 0.17;
    let (dx, dy) = (std::f64::consts::FRAC_1_SQRT_2, -std::f64::consts::FRAC_1_SQRT_2);
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f64 + 0.5 - c, y as f64 + 0.5 - c);
            let along = px * dx + py * dy;
            let t = along.clamp(-half, half);
            let (qx, qy) = (px - t * dx, py - t * dy);
            let d = (qx * qx + qy * qy).sqrt();
            let mut a = (r + 0.5 - d).clamp(0.0, 1.0);
            // The seam between the two halves.
            let seam = (along.abs() - s * 0.02).clamp(0.0, 1.0);
            if template {
                a *= seam;
            }
            if a <= 0.0 {
                continue;
            }
            let i = ((y * size + x) * 4) as usize;
            let (rgb, alpha) = if template {
                ([0u8, 0, 0], a)
            } else if d < r - s * 0.06 && seam >= 1.0 {
                ([0xF4, 0xF4, 0xF1], a)
            } else {
                ([0x12, 0x13, 0x11], a)
            };
            out[i..i + 3].copy_from_slice(&rgb);
            out[i + 3] = (alpha * 255.0).round() as u8;
        }
    }
    out
}

const ICON_SIZE: u32 = 44;
const MENU_OPEN: &str = "pill-tray-open";
const MENU_CAPTURE: &str = "pill-tray-capture";
const MENU_SETTINGS: &str = "pill-tray-settings";
const MENU_QUIT: &str = "pill-tray-quit";
const MENU_UPDATE: &str = "pill-tray-update";

/// The menu's items in order, by id and what they say in `locale`; `None` is a
/// separator. `update`: the version a restart would put in now, if any.
fn menu_items(locale: DesktopLocale, update: Option<&str>) -> Vec<Option<(&'static str, String)>> {
    let item = |id, key: T| Some((id, key.of(locale).to_owned()));
    let mut items = Vec::new();
    if let Some(version) = update {
        let restart = T::RestartToUpdate.of(locale);
        let said = if locale == DesktopLocale::En { format!("{restart} ({version})") } else { format!("{restart}（{version}）") };
        items.extend([Some((MENU_UPDATE, said)), None]);
    }
    items.extend([item(MENU_OPEN, T::OpenPill), item(MENU_CAPTURE, T::QuickCapture), item(MENU_SETTINGS, T::Settings), None, item(MENU_QUIT, T::QuitPill)]);
    items
}

fn tray_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let update = lock(&app.state::<Companion>().update).clone();
    let menu = Menu::new(app)?;
    for item in menu_items(i18n::current(), update.as_deref()) {
        match item {
            Some((id, said)) => menu.append(&MenuItem::with_id(app, id, said, true, None::<&str>)?)?,
            None => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    Ok(menu)
}

/// The version a restart would put in now, or none: the menu offers it, drawn
/// again only where that changed. Never asks the updater anything: it is told
/// here with the updater's lock held.
pub fn offer_update<R: Runtime>(app: &AppHandle<R>, version: Option<&str>) {
    let Some(c) = app.try_state::<Companion>() else { return };
    {
        let mut update = lock(&c.update);
        if update.as_deref() == version {
            return;
        }
        *update = version.map(str::to_owned);
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || redraw(&handle));
}

/// The menu's restart into the update that is ready. Refused (it moved since
/// the menu was drawn), Updates opens, which says how it stands.
fn restart_to_update<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    std::thread::spawn(move || match crate::update::restart_desktop(&app) {
        Ok(_) => crate::update::leave(&app),
        Err(_) => {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || show_main(&handle, Some("#/settings/updates")));
        }
    });
}

/// The menu and the tooltip of a tray that is up, in the language the shell is in now (`i18n`), and the state said to
/// the windows again (who has the shortcut is said in it). On the main thread.
pub fn redraw<R: Runtime>(app: &AppHandle<R>) {
    broadcast(app);
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    if let Err(err) = tray_menu(app).and_then(|menu| tray.set_menu(Some(menu))) {
        eprintln!("pill-desktop: the Menu Bar's menu: {err}");
    }
    let (running, waiting) = *lock(&app.state::<Companion>().pulse);
    let _ = tray.set_tooltip(Some(tooltip(i18n::current(), running, waiting)));
}

fn build_tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let menu = tray_menu(app)?;
    let (running, waiting) = *lock(&app.state::<Companion>().pulse);
    let template = cfg!(target_os = "macos");
    // The menu's clicks are heard once, by the app (`on_menu_event`): a handler given here would be added again each
    // time the Menu Bar is turned on.
    let image = tauri::image::Image::new_owned(icon_rgba(ICON_SIZE, template), ICON_SIZE, ICON_SIZE);
    // A template on macOS (the menu bar tints it for Dark and Light), the drawn mark elsewhere.
    let builder = if template { TrayIconBuilder::with_id(TRAY_ID).icon_templated(image) } else { TrayIconBuilder::with_id(TRAY_ID).icon(image) };
    let tray = builder
        .tooltip(tooltip(i18n::current(), running, waiting))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } = event {
                toggle_popover(tray.app_handle(), Some(rect));
            }
        })
        .build(app)?;
    #[cfg(target_os = "macos")]
    let _ = tray.set_title(badge(waiting));
    #[cfg(not(target_os = "macos"))]
    let _ = tray;
    Ok(())
}

/// The menu's items (every menu event of the app comes here; others are not ours).
pub fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    match event.id().as_ref() {
        MENU_OPEN => show_main(app, None),
        MENU_CAPTURE => show_popover(app, None, true),
        MENU_SETTINGS => show_main(app, Some("#/settings/general")),
        MENU_UPDATE => restart_to_update(app),
        MENU_QUIT => quit(app),
        _ => {}
    }
}

/// Puts the tray up (on the main thread): only with a tray host to show it (`host`), and a build that fails or
/// panics (libappindicator panics when its library is missing) is caught and said, never taken down with the app.
/// `Err` is why it is not up: `no_tray_host` or `failed`.
fn try_tray<R: Runtime>(app: &AppHandle<R>, host: bool) -> Result<(), &'static str> {
    let c = app.state::<Companion>();
    let got = if app.tray_by_id(TRAY_ID).is_some() {
        Ok(())
    } else if !host {
        Err("no_tray_host")
    } else {
        run_tray_build(|| build_tray(app))
    };
    c.tray_active.store(app.tray_by_id(TRAY_ID).is_some(), Ordering::SeqCst);
    *lock(&c.tray_reason) = got.err();
    got
}

/// Runs a tray build: an error or a panic is said and comes back as `failed`, never taken down with the app.
fn run_tray_build<F, E>(build: F) -> Result<(), &'static str>
where
    F: FnOnce() -> Result<(), E>,
    E: std::fmt::Display,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => {
            eprintln!("pill-desktop: the Menu Bar icon: {err}");
            Err("failed")
        }
        Err(_) => {
            eprintln!("pill-desktop: the Menu Bar icon could not be made (the system's tray library is missing or broken)");
            Err("failed")
        }
    }
}

/// `try_tray` with the marker beside the file while a build runs (on the main thread): a build that takes the app
/// down (an abort no panic catches) is found at the next launch, and the Menu Bar is turned off then.
fn try_tray_marked<R: Runtime>(app: &AppHandle<R>, host: bool) -> Result<(), &'static str> {
    let c = app.state::<Companion>();
    let building = host && app.tray_by_id(TRAY_ID).is_none();
    if building {
        let _ = std::fs::write(&c.building, b"");
    }
    let got = try_tray(app, host);
    if building {
        let _ = std::fs::remove_file(&c.building);
    }
    got
}

/// A tray host has appeared (Linux): the icon put up, if the Menu Bar is still on and not up already. On the main thread.
#[cfg(target_os = "linux")]
fn bring_tray_up<R: Runtime>(app: &AppHandle<R>) {
    let c = app.state::<Companion>();
    if !lock(&c.prefs).tray_enabled || c.tray_active.load(Ordering::SeqCst) {
        return;
    }
    let _ = try_tray_marked(app, true);
}

/// Clears a flag when dropped: a background task's single-flight guard, cleared however it ends (a panic too).
#[cfg(target_os = "linux")]
struct ClearOnDrop<'a>(&'a AtomicBool);

#[cfg(target_os = "linux")]
impl Drop for ClearOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// The Menu Bar is on with no tray host (Linux): watches the session bus for a StatusNotifier watcher appearing, and
/// puts the icon up when one does. One watch at most; it ends once the icon is up, the Menu Bar is off, or the bus
/// goes, and the next time no host is found starts it again.
#[cfg(target_os = "linux")]
fn watch_tray_host<R: Runtime>(app: &AppHandle<R>) {
    if app.state::<Companion>().tray_watch.swap(true, Ordering::SeqCst) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        hear_tray_host(&handle).await;
        handle.state::<Companion>().tray_watch.store(false, Ordering::SeqCst);
    });
}

#[cfg(target_os = "linux")]
async fn hear_tray_host<R: Runtime>(app: &AppHandle<R>) {
    use futures_util::future::{select, Either};
    use futures_util::StreamExt;
    use zbus::message::Type as MessageType;
    use zbus::{MatchRule, MessageStream};
    let c = app.state::<Companion>();
    // Listening for the Menu Bar turned off before anything else, so a stop sent while subscribing is never missed.
    let mut stop = std::pin::pin!(c.tray_watch_stop.notified());
    stop.as_mut().enable();
    let subscribe = async {
        let conn = zbus::Connection::session().await?;
        let rule = MatchRule::builder().msg_type(MessageType::Signal).sender(DBUS).interface(DBUS).member("NameOwnerChanged").arg(0, SNI_WATCHER).build()?;
        let owners = MessageStream::for_match_rule(rule, &conn, None).await?;
        Ok::<_, zbus::Error>((conn, owners))
    };
    let Ok(Ok((conn, owners))) = tokio::time::timeout(Duration::from_secs(2), subscribe).await else { return };
    // Subscribed: a host that appeared between the last ask and the subscription is seen now, not at the next change.
    if sni_owned(&conn).await && host_appeared(app).await {
        return;
    }
    let mut owners = std::pin::pin!(owners);
    loop {
        if !lock(&c.prefs).tray_enabled || c.tray_active.load(Ordering::SeqCst) {
            return;
        }
        let message = match select(stop.as_mut(), owners.next()).await {
            Either::Left(_) => return,
            Either::Right((message, _)) => message,
        };
        let Some(message) = message else { return };
        let Ok(message) = message else { continue };
        // (name, old owner, new owner): a host appearing has a new owner.
        let Ok((_, _, new)) = message.body().deserialize::<(String, String, String)>() else { continue };
        if !new.is_empty() && host_appeared(app).await {
            return;
        }
    }
}

/// A tray host is there (Linux): the icon put up if the Menu Bar is still on and not up, and both windows told.
/// Whether the watch is done (the icon is up, or the app is closing).
#[cfg(target_os = "linux")]
async fn host_appeared<R: Runtime>(app: &AppHandle<R>) -> bool {
    if on_main(app, bring_tray_up).await.is_err() {
        return true;
    }
    broadcast(app);
    app.state::<Companion>().tray_active.load(Ordering::SeqCst)
}

/// Takes the tray down (on the main thread), and the popover's window with it unless the shortcut opens it.
fn drop_tray<R: Runtime>(app: &AppHandle<R>) {
    let c = app.state::<Companion>();
    drop(app.remove_tray_by_id(TRAY_ID));
    c.tray_active.store(false, Ordering::SeqCst);
    *lock(&c.tray_reason) = None;
    // A watch for a tray host has nothing left to do.
    #[cfg(target_os = "linux")]
    c.tray_watch_stop.notify_waiters();
    let p = lock(&c.prefs).clone();
    let capture = p.hotkey_enabled && p.hotkey_action == Action::QuickCapture && *lock(&c.status) == HotkeyStatus::Active;
    if !capture {
        destroy_popover(app);
    } else {
        hide_popover(app);
    }
}

// ------------------------------------------------------------------------------------------------ the windows

/// The main window to the front, and the page told where to go (an address of the app's alone).
pub fn show_main<R: Runtime>(app: &AppHandle<R>, route: Option<&str>) {
    hide_popover(app);
    #[cfg(target_os = "macos")]
    let _ = app.show();
    let Some(window) = app.get_webview_window(MAIN) else {
        // `main` closed while pop-outs kept the app running (`windows`): it opens again, on the route.
        crate::windows::reopen_main_at(app, route.filter(|r| valid_route(r)));
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    if let Some(route) = route.filter(|r| valid_route(r)) {
        let _ = app.emit_to(MAIN, NAVIGATE_EVENT, serde_json::json!({ "route": route }));
    }
}

/// An address the popover may send the main window to: the app's own `#/…`, short, plain characters.
pub fn valid_route(route: &str) -> bool {
    route.len() <= 256 && route.starts_with("#/") && !route.contains("//") && route[1..].chars().all(|c| c.is_ascii_alphanumeric() || "-_/.:%?=&".contains(c))
}

/// Whether closing the main window hides it instead: the Menu Bar on and up, close-to-tray on, and not quitting.
pub fn hides_on_close(tray_enabled: bool, close_to_tray: bool, tray_active: bool, quitting: bool) -> bool {
    tray_enabled && close_to_tray && tray_active && !quitting
}

/// The main window's close: hidden to the tray when `hides_on_close`, else it closes as before and the popover
/// goes with it (so the app ends when its last window does).
pub fn watch_main_close<R: Runtime>(window: &WebviewWindow<R>) {
    let app = window.app_handle().clone();
    let main = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            stop_recording(&app);
            let c = app.state::<Companion>();
            let p = lock(&c.prefs).clone();
            if hides_on_close(p.tray_enabled, p.close_to_tray, c.tray_active.load(Ordering::SeqCst), c.quitting.load(Ordering::SeqCst)) {
                api.prevent_close();
                let _ = main.hide();
            } else {
                destroy_popover(&app);
            }
        }
        // Settings recording keys loses the window: the shortcut comes back at once.
        WindowEvent::Focused(false) => stop_recording(&app),
        _ => {}
    });
}

/// Ends a recording Settings left running (the window hid, closed or lost the focus, or it ran too long): the
/// shortcut is asked for again and both windows told. On the main thread.
fn stop_recording<R: Runtime>(app: &AppHandle<R>) {
    let c = app.state::<Companion>();
    if c.recording.swap(false, Ordering::SeqCst) {
        c.recording_turn.fetch_add(1, Ordering::SeqCst);
        apply_hotkey_then_broadcast(app);
    }
}

/// The app is quitting: closing a window no longer hides it.
pub fn quitting<R: Runtime>(app: &AppHandle<R>) {
    if let Some(c) = app.try_state::<Companion>() {
        c.quitting.store(true, Ordering::SeqCst);
    }
}

fn quit<R: Runtime>(app: &AppHandle<R>) {
    quitting(app);
    app.exit(0);
}

/// The popover's window, made the first time it is wanted (there must be an app to show in it: `Page::has_app`).
fn popover<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    if let Some(w) = app.get_webview_window(TRAY) {
        return Some(w);
    }
    let page = lock(&app.state::<Companion>().page).clone().filter(Page::has_app)?;
    let port = page.port;
    let url = Url::parse(&format!("{}/#/tray", crate::script::origin(port))).ok()?;
    let builder = crate::script::freeze_main_frame(WebviewWindowBuilder::new(app, TRAY, WebviewUrl::External(url)))
        .title("Pill")
        .inner_size(POPOVER_W, POPOVER_H)
        .resizable(false)
        .decorations(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .focused(true)
        .disable_drag_drop_handler()
        // No node id: the popover never gets `__pillHere` or `__pillHostProof`.
        .initialization_script(crate::script::init_script_in(&page, None, true));
    let builder = crate::data_dir::attach(builder, app);
    let builder = crate::attach_navigation(builder, port);
    let builder = crate::permissions::attach(builder, port);
    match crate::downloads::attach(builder, port).build() {
        Ok(w) => {
            crate::downloads::hold(&w, Some(port));
            let handle = app.clone();
            w.on_window_event(move |event| {
                if let WindowEvent::Focused(false) = event {
                    let c = handle.state::<Companion>();
                    let fresh = lock(&c.shown_at).is_some_and(|t| t.elapsed() < SHOW_GRACE);
                    if !fresh {
                        hide_popover(&handle);
                    }
                }
            });
            Some(w)
        }
        Err(err) => {
            eprintln!("pill-desktop: the Menu Bar popover: {err}");
            None
        }
    }
}

/// A rectangle in physical pixels: x, y, width, height.
pub type PxRect = (f64, f64, f64, f64);

/// Where the popover goes: under the icon (or above it, for a panel at the foot), centred on it; with no icon, near
/// the top of the screen, centred. Always inside the work area, `margin` from its edges where there is room.
pub fn popover_position(anchor: Option<PxRect>, work: PxRect, size: (f64, f64), margin: f64) -> (f64, f64) {
    let (wx, wy, ww, wh) = work;
    let (w, h) = size;
    let (x, y) = match anchor {
        Some((ax, ay, aw, ah)) => {
            let x = ax + aw / 2.0 - w / 2.0;
            let below = ay + ah + margin / 2.0;
            let y = if below + h <= wy + wh || ay < wy + wh / 2.0 { below } else { ay - h - margin / 2.0 };
            (x, y)
        }
        None => (wx + (ww - w) / 2.0, wy + (wh * 0.12).max(margin)),
    };
    let clamp = |v: f64, lo: f64, span: f64, len: f64| if span <= len + 2.0 * margin { lo + ((span - len) / 2.0).max(0.0) } else { v.clamp(lo + margin, lo + span - len - margin) };
    (clamp(x, wx, ww, w).round(), clamp(y, wy, wh, h).round())
}

/// Shows the popover at the icon (or near the top of the screen the pointer is on), focused; with `composer` its
/// Quick-Capture field takes the focus. Before the hub is up there is no popover: the main window comes instead.
pub fn show_popover<R: Runtime>(app: &AppHandle<R>, anchor: Option<tauri::Rect>, composer: bool) {
    let Some(w) = popover(app) else {
        return show_main(app, None);
    };
    let pointer = app.cursor_position().ok();
    // The icon's rectangle in physical pixels at a scale: a physical one is the same at any, a logical one is the
    // monitor's it is on (found from it at the primary's scale first).
    let rect_at = |scale: f64| {
        anchor.as_ref().map(|r| {
            let p: PhysicalPosition<f64> = r.position.to_physical(scale);
            let s: tauri::PhysicalSize<f64> = r.size.to_physical(scale);
            (p.x, p.y, s.width, s.height)
        })
    };
    let first = app.primary_monitor().ok().flatten().map_or(1.0, |m| m.scale_factor());
    let (fx, fy) = rect_at(first).map(|(x, y, w, h)| (x + w / 2.0, y + h / 2.0)).or(pointer.map(|p| (p.x, p.y))).unwrap_or((0.0, 0.0));
    let monitor = app.monitor_from_point(fx, fy).ok().flatten().or_else(|| app.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let scale = m.scale_factor();
        let anchor_px = rect_at(scale);
        let wa = m.work_area();
        let work = (f64::from(wa.position.x), f64::from(wa.position.y), f64::from(wa.size.width), f64::from(wa.size.height));
        let (x, y) = popover_position(anchor_px, work, (POPOVER_W * scale, POPOVER_H * scale), 8.0 * scale);
        let _ = w.set_position(PhysicalPosition::new(x as i32, y as i32));
    }
    let c = app.state::<Companion>();
    *lock(&c.shown_at) = Some(Instant::now());
    // Shown again: an idle teardown set for the last hide is off.
    c.popover_turn.fetch_add(1, Ordering::SeqCst);
    #[cfg(target_os = "macos")]
    let _ = app.show();
    let _ = w.show();
    let _ = w.set_focus();
    if composer {
        let _ = app.emit_to(TRAY, FOCUS_COMPOSER_EVENT, ());
    }
}

/// Hides the popover, and lets its window (and the app's copy running in it) go once it has stayed hidden
/// `POPOVER_IDLE`: shown again before then, it stays.
fn hide_popover<R: Runtime>(app: &AppHandle<R>) {
    let Some(w) = app.get_webview_window(TRAY) else { return };
    let c = app.state::<Companion>();
    if w.is_visible().unwrap_or(false) {
        *lock(&c.hidden_at) = Some(Instant::now());
    }
    let _ = w.hide();
    let turn = c.popover_turn.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(POPOVER_IDLE).await;
        let h = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            let c = h.state::<Companion>();
            let hidden = h.get_webview_window(TRAY).is_some_and(|w| !w.is_visible().unwrap_or(true));
            if c.popover_turn.load(Ordering::SeqCst) == turn && hidden {
                destroy_popover(&h);
            }
        });
    });
}

/// The popover's window gone (made again the next time it is wanted).
fn destroy_popover<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(TRAY) {
        let _ = w.destroy();
    }
}

/// A click on the icon: the popover opens, or closes when it is up (or just went down as this click took its focus).
fn toggle_popover<R: Runtime>(app: &AppHandle<R>, anchor: Option<tauri::Rect>) {
    let visible = app.get_webview_window(TRAY).is_some_and(|w| w.is_visible().unwrap_or(false));
    let just_hidden = lock(&app.state::<Companion>().hidden_at).is_some_and(|t| t.elapsed() < TOGGLE_GRACE);
    if visible {
        hide_popover(app);
    } else if !just_hidden {
        show_popover(app, anchor, false);
    }
}

// ------------------------------------------------------------------------------------------------ the shortcut

/// What the shortcut's state is for these choices, before the system is asked.
pub fn planned_status(p: &Prefs, recording: bool, platform: Platform) -> Result<hotkey::Accelerator, HotkeyStatus> {
    if !p.hotkey_enabled {
        return Err(HotkeyStatus::Off);
    }
    if recording {
        return Err(HotkeyStatus::Paused);
    }
    let text = p.hotkey_accelerator.as_deref().unwrap_or("");
    match hotkey::validate_accelerator(text, platform) {
        Ok(acc) => Ok(acc),
        Err(Problem::Reserved { owner }) => Err(HotkeyStatus::Conflict { owner: Some(owner) }),
        Err(problem) => Err(HotkeyStatus::Invalid { problem }),
    }
}

/// Asks the system for the shortcut the choices say (the old one already let go): what it holds, and where the
/// shortcut stands. On macOS on the main thread (Carbon's hot keys live there); on Linux off it (an X11 grab waits up to
/// 3s for the display).
fn register_planned<R: Runtime>(app: &AppHandle<R>) -> (Option<hotkey::Registration>, HotkeyStatus) {
    let c = app.state::<Companion>();
    let prefs = lock(&c.prefs).clone();
    match planned_status(&prefs, c.recording.load(Ordering::SeqCst), Platform::current()) {
        Err(status) => (None, status),
        Ok(acc) => {
            let handle = app.clone();
            let action = prefs.hotkey_action;
            let fire: hotkey::Fire = Arc::new(move || {
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || pressed(&h, action));
            });
            match hotkey::register(&acc, fire) {
                Ok(reg) => (Some(reg), HotkeyStatus::Active),
                Err(RegisterError::Conflict) => (None, HotkeyStatus::Conflict { owner: None }),
                Err(RegisterError::Unsupported(why)) => (None, HotkeyStatus::Unsupported { reason: why.into() }),
                Err(RegisterError::Failed(why)) => {
                    eprintln!("pill-desktop: the global shortcut: {why}");
                    (None, HotkeyStatus::Error { reason: why })
                }
            }
        }
    }
}

/// Lets the old shortcut go and asks for the one the choices say. On the main thread (Carbon's hot keys live there).
#[cfg(not(target_os = "linux"))]
fn apply_hotkey<R: Runtime>(app: &AppHandle<R>) {
    let c = app.state::<Companion>();
    // The old registration goes now (a type with no Drop of its own on some
    // systems: let go all the same).
    let _ = lock(&c.registration).take();
    let (registration, status) = register_planned(app);
    *lock(&c.registration) = registration;
    *lock(&c.status) = status;
}

/// Lets the old shortcut go and asks for the one the choices say, off the GTK main thread (Linux: letting an X11 grab
/// go joins its thread, and a new one waits up to 3s for the display). One at a time; one asked for after it wins.
#[cfg(target_os = "linux")]
fn apply_hotkey_off_main<R: Runtime>(app: &AppHandle<R>) -> tauri::async_runtime::JoinHandle<()> {
    let turn = app.state::<Companion>().hotkey_turn.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let c = handle.state::<Companion>();
        swap_in_turn(&c.hotkey_lane, &c.hotkey_turn, turn, &c.registration, &c.status, || register_planned(&handle));
    })
}

/// One turn of a lane-held swap: one at a time (`lane`), and only while `turn` is still the newest (`turns`). A turn
/// that finds a newer one asked for does nothing at all, so it never lets go of what the newer one put in; the newest
/// lets go of what is held, then makes its own (`make`) and puts it in with its status, unless a newer turn was asked
/// for meanwhile, when what it made is let go here and nothing is said. Whether it put its own in.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn swap_in_turn<T, S>(lane: &Mutex<()>, turns: &AtomicU64, turn: u64, held: &Mutex<Option<T>>, status: &Mutex<S>, make: impl FnOnce() -> (Option<T>, S)) -> bool {
    let _lane = lock(lane);
    if turns.load(Ordering::SeqCst) != turn {
        return false;
    }
    drop(lock(held).take());
    let (made, said) = make();
    if turns.load(Ordering::SeqCst) != turn {
        drop(made);
        return false;
    }
    *lock(held) = made;
    *lock(status) = said;
    true
}

/// The shortcut asked for again, waited for (from a command, off the main thread).
async fn apply_hotkey_wait<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        apply_hotkey_off_main(app).await.map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "linux"))]
    {
        on_main(app, apply_hotkey).await
    }
}

/// The shortcut asked for again from the main thread, never blocking it on Linux, and both windows told once it stands.
fn apply_hotkey_then_broadcast<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(target_os = "linux")]
    {
        let job = apply_hotkey_off_main(app);
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = job.await;
            broadcast(&handle);
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        apply_hotkey(app);
        broadcast(app);
    }
}

/// The shortcut was pressed.
fn pressed<R: Runtime>(app: &AppHandle<R>, action: Action) {
    match action {
        Action::Summon => show_main(app, None),
        Action::QuickCapture => show_popover(app, None, true),
    }
}

// ------------------------------------------------------------------------------------------------ commands

#[tauri::command]
pub async fn pill_companion_get_state<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>) -> Result<State, String> {
    check(&app, &window, true)?;
    // On but with no tray host when last asked (Linux): asked again in the background (Settings never waits on it), the
    // icon put up and both windows told if one has come since, else the watch for one started again.
    #[cfg(target_os = "linux")]
    {
        let c = app.state::<Companion>();
        let waiting = lock(&c.prefs).tray_enabled && !c.tray_active.load(Ordering::SeqCst) && *lock(&c.tray_reason) == Some("no_tray_host");
        if waiting && !c.tray_probe.swap(true, Ordering::SeqCst) {
            let h = app.clone();
            tauri::async_runtime::spawn(async move {
                let c = h.state::<Companion>();
                let _done = ClearOnDrop(&c.tray_probe);
                if tray_host().await {
                    let _ = host_appeared(&h).await;
                } else {
                    watch_tray_host(&h);
                }
            });
        }
    }
    Ok(app.state::<Companion>().state())
}

#[tauri::command]
pub async fn pill_companion_set_tray<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>, enabled: bool) -> Result<State, String> {
    check(&app, &window, false)?;
    if !enabled {
        app.state::<Companion>().change(|p| p.tray_enabled = false)?;
        on_main(&app, drop_tray).await?;
        return Ok(broadcast(&app));
    }
    // Built first, saved only once it is up (or once it is known no tray host shows icons here, which nothing can
    // take down): a build that fails or panics leaves the Menu Bar off, on disk too, and says so.
    let host = tray_host().await;
    let built = on_main(&app, move |app| try_tray(app, host)).await?;
    match built {
        Ok(()) | Err("no_tray_host") => {
            if let Err(err) = app.state::<Companion>().change(|p| p.tray_enabled = true) {
                on_main(&app, drop_tray).await?;
                return Err(err);
            }
            // No host yet (Linux): the icon comes up as soon as one appears.
            #[cfg(target_os = "linux")]
            if built == Err("no_tray_host") {
                watch_tray_host(&app);
            }
            Ok(broadcast(&app))
        }
        Err(_) => {
            broadcast(&app);
            Err("Menu bar not shown: this desktop's tray library is missing".into())
        }
    }
}

#[tauri::command]
pub async fn pill_companion_set_close_to_tray<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>, enabled: bool) -> Result<State, String> {
    check(&app, &window, false)?;
    app.state::<Companion>().change(|p| p.close_to_tray = enabled)?;
    Ok(broadcast(&app))
}

/// The shortcut on or off, its keys and what it does. Keys the system keeps or that are no shortcut are refused
/// (`{ code, … }` as JSON), and nothing is saved.
#[tauri::command]
pub async fn pill_companion_set_hotkey<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>, enabled: bool, accelerator: Option<String>, action: Option<Action>) -> Result<State, String> {
    check(&app, &window, false)?;
    let accelerator = match accelerator.as_deref().map(str::trim) {
        None => None,
        Some("") => Some(None),
        Some(text) => {
            let acc = hotkey::validate_accelerator(text, Platform::current()).map_err(|p| serde_json::to_string(&p).unwrap_or_default())?;
            Some(Some(acc.canonical()))
        }
    };
    app.state::<Companion>().change(|p| {
        p.hotkey_enabled = enabled;
        if let Some(a) = accelerator {
            p.hotkey_accelerator = a;
        }
        if let Some(a) = action {
            p.hotkey_action = a;
        }
    })?;
    apply_hotkey_wait(&app).await?;
    Ok(broadcast(&app))
}

/// While Settings records new keys the shortcut is let go, so the keys reach the page.
#[tauri::command]
pub async fn pill_hotkey_set_recording<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>, active: bool) -> Result<State, String> {
    check(&app, &window, false)?;
    let c = app.state::<Companion>();
    c.recording.store(active, Ordering::SeqCst);
    let turn = c.recording_turn.fetch_add(1, Ordering::SeqCst) + 1;
    apply_hotkey_wait(&app).await?;
    if active {
        // Never left paused for good: a recording nothing ended gives the shortcut back.
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(RECORDING_MOST).await;
            let h = handle.clone();
            let _ = handle.run_on_main_thread(move || {
                if h.state::<Companion>().recording_turn.load(Ordering::SeqCst) == turn {
                    stop_recording(&h);
                }
            });
        });
    }
    Ok(broadcast(&app))
}

/// Whether a macOS version (`27.3.1`) gives Accessibility the 27.3 way: the
/// node's rule (`cua/os_permissions/mac_rules.rs` `MacVersion::overrides`).
/// By number, so 27.10 is after 27.3; one that cannot be read is an older one.
fn overrides(version: Option<&str>) -> bool {
    let mut parts = version.unwrap_or_default().trim().split('.').map(|part| part.parse::<u32>().ok());
    let Some(Some(major)) = parts.next() else { return false };
    let minor = match parts.next() {
        Some(Some(minor)) => minor,
        None => 0,
        Some(None) => return false,
    };
    (major, minor) >= (27, 3)
}

/// This Mac's version (`kern.osproductversion`); none on another system.
pub fn macos_version() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let mut text = [0u8; 32];
        let mut len = text.len();
        // SAFETY: a NUL-ended name, and a buffer with its own length, which the call never writes past.
        let read = unsafe { libc::sysctlbyname(c"kern.osproductversion".as_ptr(), text.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) };
        if read != 0 {
            return None;
        }
        Some(std::ffi::CStr::from_bytes_until_nul(&text).ok()?.to_str().ok()?.to_owned())
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Where the system's own settings for shortcuts and permissions open (macOS only): `keyboard` or `accessibility`.
/// Accessibility's page has another address from macOS 27.3 (`macos`: this Mac's version), as the node's own table
/// has it (`mac_rules::settings_url`).
pub fn settings_url(pane: Option<&str>, macos: Option<&str>) -> Option<&'static str> {
    match pane.unwrap_or("accessibility") {
        "accessibility" if overrides(macos) => Some("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility"),
        "accessibility" => Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"),
        "keyboard" => Some("x-apple.systempreferences:com.apple.preference.keyboard?Shortcuts"),
        _ => None,
    }
}

#[tauri::command]
pub async fn pill_hotkey_open_permissions<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>, pane: Option<String>) -> Result<bool, String> {
    check(&app, &window, false)?;
    let url = settings_url(pane.as_deref(), macos_version().as_deref()).ok_or_else(|| "no such pane".to_owned())?;
    if cfg!(target_os = "macos") {
        let Ok(mut child) = std::process::Command::new("/usr/bin/open").arg(url).spawn() else { return Ok(false) };
        // Waited for off the main thread, so it never stays behind as a zombie.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
pub async fn pill_tray_set_status<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>, running: u32, waiting: u32) -> Result<(), String> {
    check(&app, &window, false)?;
    {
        let c = app.state::<Companion>();
        let mut pulse = lock(&c.pulse);
        if *pulse == (running, waiting) {
            return Ok(());
        }
        *pulse = (running, waiting);
    }
    on_main(&app, move |app| {
        if let Some(tray) = app.tray_by_id(TRAY_ID) {
            let _ = tray.set_tooltip(Some(tooltip(i18n::current(), running, waiting)));
            #[cfg(target_os = "macos")]
            let _ = tray.set_title(badge(waiting));
        }
    })
    .await
}

#[tauri::command]
pub async fn pill_tray_open_main<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>, route: Option<String>) -> Result<(), String> {
    check(&app, &window, true)?;
    if route.as_deref().is_some_and(|r| !valid_route(r)) {
        return Err("not an address of the app".into());
    }
    on_main(&app, move |app| show_main(app, route.as_deref())).await
}

#[tauri::command]
pub async fn pill_tray_hide<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>) -> Result<(), String> {
    check(&app, &window, true)?;
    on_main(&app, hide_popover).await
}

#[tauri::command]
pub async fn pill_app_quit<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>) -> Result<(), String> {
    check(&app, &window, true)?;
    on_main(&app, quit).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pill-companion-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn both_are_off_by_default() {
        let p = Prefs::default();
        assert!(!p.tray_enabled, "the Menu Bar is off until turned on");
        assert!(!p.hotkey_enabled, "the shortcut is off until turned on");
        assert!(p.close_to_tray);
        assert_eq!(p.hotkey_accelerator, None);
        assert_eq!(p.hotkey_action, Action::QuickCapture);
        assert_eq!(
            serde_json::to_value(&p).unwrap(),
            serde_json::json!({ "version": 1, "tray_enabled": false, "close_to_tray": true, "hotkey_enabled": false, "hotkey_accelerator": null, "hotkey_action": "quick_capture" })
        );
    }

    #[test]
    fn a_missing_corrupt_or_huge_file_reads_as_the_defaults() {
        let d = dir("fallback");
        let f = d.join(FILE);
        assert_eq!(Prefs::load(&f), Prefs::default(), "missing");
        std::fs::write(&f, "{ not json").unwrap();
        assert_eq!(Prefs::load(&f), Prefs::default(), "corrupt");
        std::fs::write(&f, "[1, 2]").unwrap();
        assert_eq!(Prefs::load(&f), Prefs::default(), "not an object");
        std::fs::write(&f, format!("{{\"tray_enabled\": true, \"pad\": \"{}\"}}", "x".repeat(70 * 1024))).unwrap();
        assert_eq!(Prefs::load(&f), Prefs::default(), "too big");
        std::fs::create_dir_all(d.join("dir.json")).unwrap();
        assert_eq!(Prefs::load(&d.join("dir.json")), Prefs::default(), "a folder");
        // A partial file keeps what it says and defaults the rest; an empty key is no key.
        std::fs::write(&f, r#"{"tray_enabled": true, "hotkey_accelerator": "  ", "extra": 1}"#).unwrap();
        let p = Prefs::load(&f);
        assert!(p.tray_enabled && !p.hotkey_enabled && p.close_to_tray && p.hotkey_accelerator.is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn saved_whole_and_read_back_private() {
        let d = dir("save");
        let f = d.join(FILE);
        let p = Prefs { tray_enabled: true, close_to_tray: false, hotkey_enabled: true, hotkey_accelerator: Some("Alt+Space".into()), hotkey_action: Action::Summon, ..Prefs::default() };
        p.save(&f).unwrap();
        assert_eq!(Prefs::load(&f), p);
        assert!(!d.join("desktop-companion.json.tmp").exists(), "the temporary file is renamed over it");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        }
        Prefs::default().save(&f).unwrap();
        assert_eq!(Prefs::load(&f), Prefs::default(), "written over");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_language_is_the_one_unsaid_until_the_page_is_in_chinese_and_is_kept_from_then_on() {
        let d = dir("locale");
        let f = d.join(FILE);
        // A file from before there was one, and one that is no language of ours: English, whatever the system is in.
        for (text, kept) in [("{\"tray_enabled\": true}", None), ("{\"tray_enabled\": true, \"locale\": \"fr\"}", None), ("{\"tray_enabled\": true, \"locale\": \"zh-TW\"}", Some("zh-TW"))] {
            std::fs::write(&f, text).unwrap();
            let p = Prefs::load(&f);
            assert!(p.tray_enabled, "{text}: the rest is kept");
            assert_eq!(p.locale.as_deref(), kept, "{text}");
            for unsaid in DesktopLocale::ALL {
                assert_eq!(p.opens_in(unsaid), if kept.is_some() { DesktopLocale::ZhTw } else { unsaid }, "{text}");
            }
        }
        std::fs::remove_file(&f).unwrap();
        let c = Companion::new(&d);
        let (en, cn) = (|| DesktopLocale::En, || DesktopLocale::ZhCn);
        // English over a shell in it, as every page is before its hub offers another: no file is made, and nothing is set.
        assert_eq!(c.keep_locale(Choice::Of(DesktopLocale::En), en, || panic!("set")), None::<()>);
        assert!(!f.exists());
        c.keep_locale(Choice::Of(DesktopLocale::ZhCn), en, || assert!(f.is_file(), "kept before it is shown")).unwrap();
        assert_eq!((Prefs::load(&f).opens_in(DesktopLocale::En), Prefs::load(&f).locale.as_deref()), (DesktopLocale::ZhCn, Some("zh-CN")));
        // Said again, as at each start: not written again.
        std::fs::remove_file(&f).unwrap();
        c.keep_locale(Choice::Of(DesktopLocale::ZhCn), cn, || ());
        assert!(!f.exists());
        c.keep_locale(Choice::System, cn, || ());
        assert_eq!(Prefs::load(&f).locale.as_deref(), Some("auto"));
        // What cannot be kept is still shown.
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(c.keep_locale(Choice::Of(DesktopLocale::ZhTw), cn, || true), Some(true));
    }

    #[test]
    fn the_shell_follows_the_page_from_one_language_to_the_next() {
        use DesktopLocale::{En, ZhCn, ZhTw};
        let d = dir("locale-live");
        let c = Companion::new(&d);
        // The language as `i18n` holds it: the tests share that one, so this has its own.
        let current = std::cell::Cell::new(En);
        // What the page says, and what the Menu Bar's tooltip and its first item say once it has.
        for (page, now, tip, item) in [
            (En, En, "Pill — 2 running", "Open Pill"),
            (ZhCn, ZhCn, "Pill：2 个工作中", "打开 Pill"),
            (ZhTw, ZhTw, "Pill：2 個工作中", "開啟 Pill"),
            (ZhTw, ZhTw, "Pill：2 個工作中", "開啟 Pill"),
            // Back in English, or signed out: Chinese is not left behind, now or at the next launch.
            (En, En, "Pill — 2 running", "Open Pill"),
        ] {
            let was = current.get();
            let took = c.keep_locale(Choice::Of(page), || current.get(), || current.replace(page));
            assert_eq!(took, (page != En || was != En).then_some(was), "{page:?}");
            assert_eq!((current.get(), tooltip(current.get(), 2, 0).as_str(), T::OpenPill.of(current.get())), (now, tip, item));
            assert_eq!(Prefs::load(&d.join(FILE)).opens_in(En), now, "the next launch");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A restart into an update is offered over everything else, with its
    /// version, only while one would go in (`control::Snapshot::restarts_to`).
    #[test]
    fn the_menu_offers_a_restart_only_while_an_update_is_ready() {
        use crate::control::Snapshot;
        use crate::update::{InstallMode, Phase, UpdaterState};
        use DesktopLocale::{En, ZhCn, ZhTw};
        let ids = |update: Option<&str>| menu_items(En, update).into_iter().map(|item| item.map(|(id, _)| id)).collect::<Vec<_>>();
        let rest = [Some(MENU_OPEN), Some(MENU_CAPTURE), Some(MENU_SETTINGS), None, Some(MENU_QUIT)];
        assert_eq!(ids(None), rest);
        assert_eq!(ids(Some("1.0.3")), [&[Some(MENU_UPDATE), None][..], &rest[..]].concat());
        for (locale, said) in [(En, "Restart to update (1.0.3)"), (ZhCn, "重启以更新（1.0.3）"), (ZhTw, "重新啟動以更新（1.0.3）")] {
            assert_eq!(menu_items(locale, Some("1.0.3"))[0], Some((MENU_UPDATE, said.to_owned())));
        }
        let offered = |phase, unproven, held| {
            let state = UpdaterState { current_version: "1.0.2".into(), channel: "stable".into(), channel_pinned: false, install_mode: InstallMode::SelfUpdate, phase, version: Some("1.0.3".into()), published_at: None, notes: None, bytes_done: None, bytes_total: None, checked_at: None, error_code: None, restart_at: None, restart_auto: false };
            ids(Snapshot::of(&state, unproven, held, 0).restarts_to()).contains(&Some(MENU_UPDATE))
        };
        assert!(offered(Phase::Ready, false, false));
        assert!(!offered(Phase::Ready, true, false), "on probation");
        assert!(!offered(Phase::Ready, false, true), "being moved");
        for phase in [Phase::Idle, Phase::Available, Phase::Downloading, Phase::Restarting, Phase::Error] {
            assert!(!offered(phase, false, false), "{phase:?}");
        }
    }

    #[test]
    fn a_shell_opened_in_the_systems_chinese_follows_an_english_page() {
        use DesktopLocale::{En, ZhCn, ZhTw};
        for system in [ZhCn, ZhTw] {
            let d = dir("locale-unsaid");
            let f = d.join(FILE);
            let c = Companion::new(&d);
            // `PILL_I18N_CHINESE=1` with nothing kept: the page is in English, chosen on another device or all its hub offers.
            let current = std::cell::Cell::new(lock(&c.prefs).opens_in(system));
            assert_eq!(current.get(), system);
            assert_eq!(c.keep_locale(Choice::Of(En), || current.get(), || current.replace(En)), Some(system), "it was in Chinese: drawn again");
            assert_eq!(current.get(), En);
            assert_eq!((Prefs::load(&f).locale.as_deref(), Prefs::load(&f).opens_in(system)), (Some("en"), En), "and at the next launch");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_file_left_at_the_temporary_name_is_never_written_through() {
        let d = dir("tmp-link");
        let f = d.join(FILE);
        let elsewhere = d.join("elsewhere.txt");
        std::fs::write(&elsewhere, "keep").unwrap();
        std::os::unix::fs::symlink(&elsewhere, d.join("desktop-companion.json.tmp")).unwrap();
        let p = Prefs { tray_enabled: true, ..Prefs::default() };
        p.save(&f).unwrap();
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "keep", "the link's target is untouched");
        assert_eq!(Prefs::load(&f), p);
        assert!(std::fs::symlink_metadata(d.join("desktop-companion.json.tmp")).is_err(), "nothing left at the temporary name");
        // A stale plain file there is replaced, not appended to.
        std::fs::write(d.join("desktop-companion.json.tmp"), "junk junk junk junk junk junk junk junk").unwrap();
        Prefs::default().save(&f).unwrap();
        assert_eq!(Prefs::load(&f), Prefs::default());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_menu_bar_not_shown_says_why() {
        let d = dir("reason");
        let c = Companion::new(&d);
        assert_eq!(serde_json::to_value(c.state()).unwrap()["tray_reason"], serde_json::Value::Null);
        *lock(&c.tray_reason) = Some("no_tray_host");
        let st = serde_json::to_value(c.state()).unwrap();
        assert_eq!(st["tray_reason"], "no_tray_host");
        assert_eq!(st["tray_active"], false);
        assert_eq!(st["tray_enabled"], false, "off by default, reason or not");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_shortcut_is_asked_for_only_when_on_valid_and_not_recording() {
        let mac = Platform::MacOs;
        let on = |a: Option<&str>| Prefs { hotkey_enabled: true, hotkey_accelerator: a.map(Into::into), ..Prefs::default() };
        assert_eq!(planned_status(&Prefs::default(), false, mac).unwrap_err(), HotkeyStatus::Off);
        assert_eq!(planned_status(&Prefs { hotkey_accelerator: Some("Alt+Space".into()), ..Prefs::default() }, false, mac).unwrap_err(), HotkeyStatus::Off, "a key kept but off");
        assert_eq!(planned_status(&on(Some("Alt+Space")), true, mac).unwrap_err(), HotkeyStatus::Paused);
        assert_eq!(planned_status(&on(None), false, mac).unwrap_err(), HotkeyStatus::Invalid { problem: Problem::Empty });
        assert_eq!(planned_status(&on(Some("K")), false, mac).unwrap_err(), HotkeyStatus::Invalid { problem: Problem::NeedsModifier });
        assert_eq!(planned_status(&on(Some("Cmd+Space")), false, mac).unwrap_err(), HotkeyStatus::Conflict { owner: Some(T::Spotlight) });
        assert_eq!(planned_status(&on(Some("alt+space")), false, mac).unwrap().canonical(), "Alt+Space");
        assert_eq!(serde_json::to_value(HotkeyStatus::Conflict { owner: Some(T::Spotlight) }).unwrap(), serde_json::json!({ "state": "conflict", "owner": "Spotlight" }));
        assert_eq!(serde_json::to_value(HotkeyStatus::Invalid { problem: Problem::Empty }).unwrap(), serde_json::json!({ "state": "invalid", "problem": { "code": "empty" } }));
        assert_eq!(serde_json::to_value(HotkeyStatus::Active).unwrap(), serde_json::json!({ "state": "active" }));
    }

    #[test]
    fn closing_hides_only_with_the_menu_bar_on_and_up() {
        assert!(hides_on_close(true, true, true, false));
        assert!(!hides_on_close(false, true, true, false), "Menu Bar off: closes as before");
        assert!(!hides_on_close(true, false, true, false), "close to menu bar off");
        assert!(!hides_on_close(true, true, false, false), "the icon never came up: nothing to come back from");
        assert!(!hides_on_close(true, true, true, true), "quitting");
    }

    #[test]
    fn the_settings_are_the_main_windows_and_the_rest_both() {
        let port = 47821;
        let url = |s: &str| Url::parse(s).unwrap();
        let hub = url("http://127.0.0.1:47821/#/tray");
        assert!(allowed_caller(MAIN, &hub, port, false));
        assert!(allowed_caller(MAIN, &hub, port, true));
        assert!(allowed_caller(TRAY, &hub, port, true));
        assert!(!allowed_caller(TRAY, &hub, port, false), "the popover never changes a setting");
        assert!(!allowed_caller("failure", &hub, port, true));
        for bad in ["http://127.0.0.1:47822/", "http://localhost:47821/", "https://127.0.0.1:47821/", "http://u@127.0.0.1:47821/", "http://127.0.0.1:47821/sandbox/x", "http://127.0.0.1:47821/files/x"] {
            assert!(!allowed_caller(MAIN, &url(bad), port, true), "{bad}");
            assert!(!allowed_caller(TRAY, &url(bad), port, true), "{bad}");
        }
        let [main, shared] = capabilities(port);
        let main: serde_json::Value = serde_json::from_str(&main).unwrap();
        let shared: serde_json::Value = serde_json::from_str(&shared).unwrap();
        assert_eq!(main["windows"], serde_json::json!([MAIN]));
        assert_eq!(shared["windows"], serde_json::json!([MAIN, TRAY]));
        for cap in [&main, &shared] {
            assert_eq!(cap["remote"]["urls"], serde_json::json!(["http://127.0.0.1:47821"]));
            assert_eq!(cap["local"], false);
        }
        let perms = |c: &serde_json::Value| c["permissions"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(perms(&main), MAIN_COMMANDS.map(|c| format!("allow-{}", c.replace('_', "-"))).to_vec());
        let s = perms(&shared);
        for c in SHARED_COMMANDS {
            assert!(s.contains(&format!("allow-{}", c.replace('_', "-"))), "{c}");
        }
        for c in MAIN_COMMANDS {
            assert!(!s.iter().any(|p| p.contains(&c.replace('_', "-"))), "{c} is the main window's alone");
        }
        assert!(!s.iter().chain(perms(&main).iter()).any(|p| p.contains("host-proof")), "the host proof is never the popover's");
    }

    #[test]
    fn every_command_is_named_for_the_build() {
        let build = include_str!("../build.rs");
        for c in MAIN_COMMANDS.iter().chain(SHARED_COMMANDS.iter()) {
            assert!(build.contains(&format!("\"{c}\"")), "{c}");
        }
    }

    #[test]
    fn the_tooltip_and_badge_are_counts() {
        use DesktopLocale::{En, ZhCn, ZhTw};
        for locale in DesktopLocale::ALL {
            assert_eq!(tooltip(locale, 0, 0), "Pill");
        }
        assert_eq!(tooltip(En, 2, 1), "Pill — 2 running, 1 waiting");
        assert_eq!(tooltip(En, 3, 0), "Pill — 3 running");
        assert_eq!(tooltip(En, 0, 4), "Pill — 4 waiting");
        assert_eq!(tooltip(ZhCn, 2, 1), "Pill：2 个工作中，1 个等待中");
        assert_eq!(tooltip(ZhTw, 2, 1), "Pill：2 個工作中，1 個等待中");
        assert_eq!(tooltip(ZhTw, 0, 4), "Pill：4 個等待中");
        assert_eq!(badge(0), None);
        assert_eq!(badge(7).as_deref(), Some("7"));
        assert_eq!(badge(120).as_deref(), Some("99+"));
    }

    #[test]
    fn only_the_apps_own_addresses_are_followed() {
        for ok in ["#/", "#/inbox", "#/inbox/ask_01M9", "#/p/prj_1/t/thr_2", "#/settings/general"] {
            assert!(valid_route(ok), "{ok}");
        }
        for bad in ["", "/inbox", "https://evil.example/", "#//evil.example", "#/x\"onload", "#/<script>", "#/a#b", "javascript:alert(1)", &format!("#/{}", "a".repeat(300))] {
            assert!(!valid_route(bad), "{bad}");
        }
    }

    #[test]
    fn the_popover_sits_at_the_icon_inside_the_screen() {
        let work = (0.0, 24.0, 1440.0, 876.0);
        // Under an icon in the menu bar, centred on it.
        assert_eq!(popover_position(Some((1000.0, 0.0, 24.0, 24.0)), work, (380.0, 520.0), 8.0), (822.0, 32.0), "8px under the menu bar");
        // An icon at the right edge: kept inside, its margin clear.
        assert_eq!(popover_position(Some((1420.0, 0.0, 20.0, 24.0)), work, (380.0, 520.0), 8.0), (1052.0, 32.0));
        // A panel at the foot: above the icon.
        let (_, y) = popover_position(Some((700.0, 870.0, 24.0, 30.0)), (0.0, 0.0, 1440.0, 870.0), (380.0, 520.0), 8.0);
        assert_eq!(y, 342.0);
        // No icon: centred, near the top.
        assert_eq!(popover_position(None, work, (380.0, 520.0), 8.0), (530.0, 129.0));
        // A screen smaller than the popover: centred, never off its top-left.
        assert_eq!(popover_position(None, (0.0, 0.0, 300.0, 400.0), (380.0, 520.0), 8.0), (0.0, 0.0));
    }

    #[test]
    fn the_icon_is_a_mark_on_a_clear_ground() {
        for template in [true, false] {
            let px = icon_rgba(ICON_SIZE, template);
            assert_eq!(px.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
            let alpha = |x: u32, y: u32| px[((y * ICON_SIZE + x) * 4 + 3) as usize];
            assert_eq!(alpha(0, 0), 0, "corners clear");
            assert_eq!(alpha(ICON_SIZE - 1, ICON_SIZE - 1), 0);
            assert_eq!(alpha(ICON_SIZE / 4 + 2, ICON_SIZE - ICON_SIZE / 4 - 3), 255, "the lower half drawn");
            if template {
                assert!(px.chunks(4).all(|p| p[..3] == [0, 0, 0]), "a template is black alone");
                assert!(alpha(ICON_SIZE / 2, ICON_SIZE / 2) < 255, "the seam");
            }
        }
    }

    #[test]
    fn a_crashed_build_turns_the_menu_bar_off_even_when_the_file_cannot_say_so() {
        let d = dir("crash-off");
        let c = Companion::new(&d);
        lock(&c.prefs).tray_enabled = true;
        std::fs::write(&c.building, b"").unwrap();
        // The file's place is a folder with something in it: nothing can be renamed over it.
        std::fs::create_dir_all(d.join(FILE)).unwrap();
        std::fs::write(d.join(FILE).join("keep"), "x").unwrap();
        assert!(c.change(|p| p.close_to_tray = false).is_err(), "not saved");
        c.recover_from_crashed_build();
        let st = c.state();
        assert!(!st.tray_enabled, "off for this run");
        assert_eq!(st.tray_reason, Some("failed"));
        assert!(c.building.exists(), "unsaved: the marker stays, so the next launch keeps the build off too");
        assert!(!c.turn_off_after_crash(), "says the file could not be written");
        // Written when it can be: the file says off, and the marker goes.
        let d2 = dir("crash-off-saved");
        let c2 = Companion::new(&d2);
        lock(&c2.prefs).tray_enabled = true;
        std::fs::write(&c2.building, b"").unwrap();
        c2.recover_from_crashed_build();
        assert!(!Prefs::load(&d2.join(FILE)).tray_enabled);
        assert!(!c2.building.exists(), "saved: the marker goes");
        assert!(!c2.state().tray_enabled);
        // No marker: nothing happens.
        let d3 = dir("crash-none");
        let c3 = Companion::new(&d3);
        lock(&c3.prefs).tray_enabled = true;
        c3.recover_from_crashed_build();
        assert!(c3.state().tray_enabled && c3.state().tray_reason.is_none());
        for x in [&d, &d2, &d3] {
            let _ = std::fs::remove_dir_all(x);
        }
    }

    #[test]
    fn a_stale_hotkey_turn_never_lets_go_of_a_newer_ones_registration() {
        use std::sync::atomic::AtomicUsize;
        struct Reg(&'static str, Arc<AtomicUsize>);
        impl Drop for Reg {
            fn drop(&mut self) {
                self.1.fetch_add(1, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicUsize::new(0));
        let lane = Mutex::new(());
        let turns = AtomicU64::new(0);
        let held: Mutex<Option<Reg>> = Mutex::new(None);
        let status = Mutex::new("off");
        // Two asked for; turn 2's worker takes the lane first.
        let t1 = turns.fetch_add(1, Ordering::SeqCst) + 1;
        let t2 = turns.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(swap_in_turn(&lane, &turns, t2, &held, &status, || (Some(Reg("t2", dropped.clone())), "active")));
        // Turn 1 runs after: it lets nothing go, asks the system for nothing and says nothing.
        assert!(!swap_in_turn(&lane, &turns, t1, &held, &status, || unreachable!("a stale turn never asks the system")));
        assert_eq!(lock(&held).as_ref().map(|r| r.0), Some("t2"), "turn 2's registration is still held");
        assert_eq!(*lock(&status), "active");
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "nothing let go");
        // The next turn lets turn 2's go before it puts its own in.
        let t3 = turns.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(swap_in_turn(&lane, &turns, t3, &held, &status, || (Some(Reg("t3", dropped.clone())), "active")));
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert_eq!(lock(&held).as_ref().map(|r| r.0), Some("t3"));
        // Superseded while the system answered: what it made is let go, nothing is put in or said.
        let t4 = turns.fetch_add(1, Ordering::SeqCst) + 1;
        let made = swap_in_turn(&lane, &turns, t4, &held, &status, || {
            turns.fetch_add(1, Ordering::SeqCst);
            (Some(Reg("t4", dropped.clone())), "conflict")
        });
        assert!(!made);
        assert_eq!(dropped.load(Ordering::SeqCst), 3, "t3's let go as t4 began, and t4's own as it was superseded");
        assert!(lock(&held).is_none());
        assert_eq!(*lock(&status), "active", "a superseded turn says nothing");
    }

    #[test]
    fn a_tray_build_that_fails_or_panics_is_said_never_taken_down_with_the_app() {
        assert_eq!(run_tray_build(|| Ok::<(), String>(())), Ok(()));
        assert_eq!(run_tray_build(|| Err::<(), _>("no StatusNotifier")), Err("failed"));
        assert_eq!(
            run_tray_build(|| -> Result<(), String> { panic!("libayatana-appindicator3.so.1: cannot open shared object file") }),
            Err("failed"),
            "a panicking build (the tray library missing) is caught"
        );
        // The closure runs once, and what it returns is what is said.
        let mut ran = 0;
        let _ = run_tray_build(|| {
            ran += 1;
            Ok::<(), String>(())
        });
        assert_eq!(ran, 1);
    }

    #[test]
    fn saving_writes_whole_and_reads_back_with_best_effort_dir_sync() {
        // Written whole and read back; the folder's sync after the rename is best-effort, never a "not saved".
        let d = dir("dir-sync");
        let f = d.join(FILE);
        let p = Prefs { tray_enabled: true, ..Prefs::default() };
        assert!(p.save(&f).is_ok());
        assert_eq!(Prefs::load(&f), p);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_x11_tray_is_the_screens_own_selection() {
        assert_eq!(x11::selection(0), "_NET_SYSTEM_TRAY_S0");
        assert_eq!(x11::selection(2), "_NET_SYSTEM_TRAY_S2");
    }

    #[test]
    fn system_settings_panes_are_fixed() {
        for old in [None, Some("11.7.10"), Some("26.4"), Some("27.2.1"), Some("nonsense"), Some("27.x")] {
            assert_eq!(settings_url(None, old), Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"), "{old:?}");
        }
        for new in ["27.3", "27.3.1", "27.10", "28", "28.0"] {
            assert_eq!(settings_url(Some("accessibility"), Some(new)), Some("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility"), "{new}");
        }
        for macos in [None, Some("27.3")] {
            assert!(settings_url(Some("keyboard"), macos).unwrap().contains("keyboard"));
            assert_eq!(settings_url(Some("x; rm -rf /"), macos), None);
        }
    }
}
