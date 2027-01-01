//! The script the window runs before each page: on the hub's own origin
//! only, it tells the app which hub to talk to, hands it this computer's
//! device token in memory (`window.__pillTakeDeviceToken`), and gives the
//! app `window.__PILL_DESKTOP__` for native notifications (see `notify`)
//! and, when the hub's node is known, `window.__pillHere` and
//! `window.__pillHostProof` (see `host_proof`). Anywhere else, a frame of
//! the hub's own page included, it does nothing.
//!
//! While Pill here is connected to another device, or choosing one
//! (`workspace`), the page is the app's own: the script tells it which
//! device that is, and never that this machine is the hub's.
//!
//! The token is kept in the system's key store alone (`device_token`). The
//! page's own storage is a file any program of the same user can read, so
//! the token is never put there, and one an earlier Pill put there is taken
//! out before the page runs. Handed over anew with each page, the page has
//! the one there is now, whatever it was signed in with before (a device
//! the owner has since reset).

use crate::i18n::{DesktopLocale, T};
use crate::workspace::{Mode, Page};
use tauri::{Manager, Runtime, WebviewWindowBuilder};

/// Whether the shell has a web view that is never shown for the page to have files drawn in (`offstage`). WebView2 gives the
/// app's own frame a process to itself, so Windows needs none.
const OFFSTAGE: bool = cfg!(any(target_os = "macos", target_os = "linux"));

/// The hub's origin as the page sees it.
pub fn origin(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// What the app keeps under `pill.hub`: the hub's address, never a token.
pub fn hub_entry(port: u16) -> String {
    serde_json::json!({ "url": format!("ws://127.0.0.1:{port}/") }).to_string()
}

/// Forgets what the page keeps of its hub. For the version before, put back
/// (`main.rs`, `put_back`): it reads its token from there, and writes it
/// there only when nothing is.
pub const FORGET_HUB: &str = r#"try { window.localStorage.removeItem("pill.hub"); } catch (e) {}"#;

/// Freezes `Object.prototype` in a window's own page, and in no frame inside it. A `top` that cannot be read freezes
/// nothing.
const FREEZE_MAIN_FRAME: &str = r#"(function () {
  try { if (window.top !== window) return; Object.freeze(Object.prototype); } catch (e) {}
})();
"#;

/// Has a new window's page run with `Object.prototype` frozen, on Windows. Put on every window as it is made, before
/// any other script of ours.
///
/// Elsewhere Tauri does it (`freezePrototype`, tauri.conf.json), with a script for the main frame only. WebView2 knows
/// no such script: wry adds each with `AddScriptToExecuteOnDocumentCreated`, which runs it in every frame, whatever was
/// asked. Tauri's own does not look where it runs, so it froze the sites framed in the page too, and a site that
/// assigns `toString` on a prototype of its own, as Google Docs does, came out blank. So tauri.windows.conf.json turns
/// Tauri's off, and this one looks first.
pub fn freeze_main_frame<'a, R: Runtime, M: Manager<R>>(builder: WebviewWindowBuilder<'a, R, M>) -> WebviewWindowBuilder<'a, R, M> {
    if cfg!(windows) {
        builder.initialization_script(FREEZE_MAIN_FRAME)
    } else {
        builder
    }
}

/// `page`: where it is, its device token (None while it has none, and the
/// app opens at its sign-in page) and the mode it is in. `here_machine`: the
/// id of this machine's node, when the hub has written one
/// (`host_proof::read_local_node_id`). Without one, or with one that is not
/// a node id, neither `__pillHere` nor `__pillHostProof` is offered.
pub fn init_script(page: &Page, here_machine: Option<&str>) -> String {
    init_script_in(page, here_machine, false)
}

/// As `init_script`, for the main window alone: with `appimage`, the bridge has `appimage` too, the applications
/// menu's (`appimage.rs`). It is offered only while Pill runs from its own AppImage, and is not there at all otherwise.
/// This page alone tells the shell which language it is in (`LANG`), as it alone may (`i18n::set_app_locale`).
pub fn init_script_main(page: &Page, here_machine: Option<&str>, appimage: bool) -> String {
    script(page, here_machine, false, appimage, true)
}

/// As `init_script`, for the main window (`tray` false) or the Menu Bar popover's (`tray` true): the bridge's
/// `companion.isTray` says which, so the app draws the popover in its own window alone (`main.tsx`).
pub fn init_script_in(page: &Page, here_machine: Option<&str>, tray: bool) -> String {
    script(page, here_machine, tray, false, false)
}

fn script(page: &Page, here_machine: Option<&str>, tray: bool, appimage: bool, main: bool) -> String {
    // Every value goes in as a JSON literal: nothing in one can end a string
    // or the script.
    let literal = |text: &str| serde_json::to_string(text).unwrap_or_default();
    let maybe = |text: Option<&str>| text.map_or_else(|| "null".to_owned(), literal);
    let origin = literal(&origin(page.port));
    let entry = match page.facts.mode {
        Mode::Local => Some(hub_entry(page.port)),
        Mode::Connected => page.facts.entry.as_ref().and_then(|entry| serde_json::to_string(entry).ok()),
        Mode::Choosing => None,
    };
    let hub = filled(HUB, &[("__PILL_HUB_ENTRY__", &maybe(entry.as_deref())), ("__PILL_DEVICE_TOKEN__", &maybe(page.token.as_ref().map(|token| token.as_str()))), ("__PILL_THEME__", &maybe(page.theme.as_deref()))]);
    let facts = serde_json::to_string(&page.facts).unwrap_or_else(|_| "null".into());
    let bridge = filled(BRIDGE, &[("__PILL_IS_TRAY__", if tray { "true" } else { "false" }), ("__PILL_WORKSPACE__", &facts), ("__PILL_IN_APPIMAGE__", if appimage { "true" } else { "false" }), ("__PILL_OFFSTAGE__", if !tray && OFFSTAGE { "true" } else { "false" })]);
    // Only the hub here has this machine's node (Ruling 44).
    let here_machine = here_machine.filter(|_| page.facts.mode == Mode::Local);
    let here = here_machine.filter(|id| crate::host_proof::is_valid_node_id(id)).map(|id| filled(HERE, &[("__PILL_HERE_ID__", &literal(id))])).unwrap_or_default();
    format!("(function () {{\n  if (window.location.origin !== {origin}) return;\n  try {{ if (window.top !== window) return; }} catch (e) {{ return; }}\n{hub}{here}{bridge}{}{OUTSIDE}}})();\n", if main { LANG } else { "" })
}

/// The words of the page saying Pill could not start (`ui/again.js` puts them
/// in), run before it: none in English, which the page is written in.
pub fn failure_words(locale: DesktopLocale) -> Option<String> {
    if locale == DesktopLocale::En {
        return None;
    }
    let words = serde_json::json!({ "lang": locale.lang(), "title": T::CouldNotStart.of(locale), "again": T::TryAgain.of(locale) });
    Some(format!("Object.defineProperty(window, \"__pillFailureWords\", {{ value: Object.freeze({words}) }});"))
}

/// `text` with each placeholder of `with` written as its value, in one pass:
/// a value is never looked in for the next one. The other device's address
/// is that device's to say, and one with a placeholder's name in it would
/// otherwise break the script, and the way back with it, at every launch.
fn filled(text: &str, with: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((at, (name, value))) = with.iter().filter_map(|pair| rest.find(pair.0).map(|at| (at, pair))).min_by_key(|(at, _)| *at) {
        out.push_str(&rest[..at]);
        out.push_str(value);
        rest = &rest[at + name.len()..];
    }
    out.push_str(rest);
    out
}

/// The page's `pill.hub`, and its token. The entry is made when there is
/// none (or one that does not read), and loses the token an earlier Pill
/// wrote in it; what else the app keeps there stays. The token is handed
/// over once, to the first who asks: the app, as it starts (`openHub`,
/// `link.ts`). Null: this computer has none now. No entry is made while Pill
/// is choosing a device. The theme is the page's before it, at another
/// address (`workspace`), for one with none of its own.
const HUB: &str = r#"  try {
    var themeWas = __PILL_THEME__;
    if (themeWas !== null && window.localStorage.getItem("pill.theme") === null) window.localStorage.setItem("pill.theme", themeWas);
  } catch (e) {}
  try {
    var hubEntry = __PILL_HUB_ENTRY__;
    var hubRaw = window.localStorage.getItem("pill.hub"), hubKept = null;
    try { hubKept = JSON.parse(hubRaw); } catch (e) {}
    if (!hubKept || typeof hubKept !== "object" || Array.isArray(hubKept)) {
      if (hubEntry !== null) window.localStorage.setItem("pill.hub", hubEntry);
    }
    else if ("token" in hubKept) {
      delete hubKept.token;
      window.localStorage.setItem("pill.hub", JSON.stringify(hubKept));
    }
  } catch (e) {}
  var hubToken = __PILL_DEVICE_TOKEN__;
  try {
    Object.defineProperty(window, "__pillTakeDeviceToken", { value: function () { var token = hubToken; hubToken = null; return token; }, writable: false, configurable: false, enumerable: false });
  } catch (e) {}
"#;

/// `window.__pillHere()` and `window.__pillHostProof()` (Ruling 44), read by
/// the app's `hereMachine()` and `hostProof()`: which machine this is, and
/// a promise of the node's host proof, over Tauri's IPC (`host_proof`).
/// The proof itself is never in the script: the shell reads it afresh on
/// each call and gives it to this window on the hub's origin alone. The
/// promise resolves to the proof or `undefined` and never rejects, at the
/// latest after `hostWait` ms (a shell that never answers leaves no step
/// waiting). Tauri's `invoke` and the timers are taken now, before the
/// page's own scripts run (Tauri's run first); `invoke` is looked up again
/// only when it was not there yet.
const HERE: &str = r#"  var hereId = __PILL_HERE_ID__;
  var hostWait = 5000;
  var hostInvoke = null;
  try {
    var hostTauri = window.__TAURI_INTERNALS__;
    if (hostTauri && typeof hostTauri.invoke === "function") {
      var hostCall = hostTauri.invoke;
      hostInvoke = function (cmd, args) { return hostCall.call(hostTauri, cmd, args); };
    }
  } catch (e) {}
  var hostSetTimeout = null, hostClearTimeout = null;
  try {
    if (typeof window.setTimeout === "function") hostSetTimeout = window.setTimeout;
    if (typeof window.clearTimeout === "function") hostClearTimeout = window.clearTimeout;
  } catch (e) {}
  var hostProof = function () {
    try {
      var ask = hostInvoke;
      if (!ask) {
        var t = window.__TAURI_INTERNALS__;
        if (!t || typeof t.invoke !== "function") return Promise.resolve(undefined);
        ask = function (cmd, args) { return t.invoke(cmd, args); };
      }
      var asked = Promise.resolve(ask("host_proof", {})).then(function (p) {
        return typeof p === "string" && /^[0-9A-Fa-f]{64}$/.test(p) ? p : undefined;
      }, function () { return undefined; });
      if (!hostSetTimeout) return asked;
      return new Promise(function (resolve) {
        var timer = null;
        try { timer = hostSetTimeout.call(window, function () { resolve(undefined); }, hostWait); } catch (e) {}
        asked.then(function (p) {
          if (timer !== null && hostClearTimeout) {
            try { hostClearTimeout.call(window, timer); } catch (e) {}
          }
          resolve(p);
        });
      });
    } catch (e) {
      return Promise.resolve(undefined);
    }
  };
  try {
    Object.defineProperty(window, "__pillHere", { value: function () { return hereId; }, writable: false, configurable: false, enumerable: false });
    Object.defineProperty(window, "__pillHostProof", { value: hostProof, writable: false, configurable: false, enumerable: false });
  } catch (e) {}
"#;

/// `window.__PILL_DESKTOP__`: a frozen object of the notification commands,
/// the Finder interop commands (`files_native`: `revealPath`, `openDefault`,
/// `stageDragFile` with its own fields alone, `startNativeDrag` with at most
/// 16 paths), the two events, and `companion` (frozen too) for the Menu Bar
/// and the global shortcut (`tray`): what the shell lets each window call is
/// decided there, by window and origin, over Tauri's own IPC (looked up when called, since
/// Tauri's scripts may run after this one). It holds no token and no hub
/// address; Tauri lets these calls through from the hub's page alone.
///
/// Beside its own methods it offers the part of the web app's
/// `PillDesktopApi` it can (`notify`, `onDeepLink`, `launchUrl`), which never
/// reject. `notifyShow` passes on only the fields this shell knows
/// (`V1_FIELDS`), so a newer app's extra fields do not break an older shell;
/// `openWindow` likewise (`WINDOW_FIELDS`, see `windows`), and
/// `oauthCaptureStart` (`CAPTURE_FIELDS`, see `oauth_capture`): the page
/// subscribes with `onOauthCapture` before it starts one.
/// Version 2 takes the `subtle` sound and a reply field (`quick_reply`, with
/// the paired `hub_id`), holds each reply typed on a notification until the
/// page has handed it to the hub (`notifyQuickReplies(hubId)`, read not
/// taken; `notifyQuickRepliesDone(ids)`), and wakes the page as one is typed
/// (`onNotificationReply`); the app sends neither to a version 1 shell.
/// `workspace` (frozen too) says whose Pill this window shows and changes it
/// (`workspace`): its facts are constants, since the window is made again at
/// each change. The commands are the main window's alone; a pop-out's or the
/// popover's are refused by the shell.
/// `updater` (frozen too) says how the app's own update stands and takes it
/// (`update`): the main window's alone, as `workspace` is.
/// `setAppLocale` says which language the page is in (`i18n`): `en`, `zh-CN`,
/// `zh-TW`, or `auto` for the system's. The main window's alone.
/// `appimage` (frozen too) adds Pill's AppImage to a Linux desktop's menu
/// (`appimage`): there only where `init_script_main` was told so.
const BRIDGE: &str = r##"  var tauri = function () {
    var t = window.__TAURI_INTERNALS__;
    if (!t || typeof t.invoke !== "function") throw new Error("Pill desktop IPC is not available");
    return t;
  };
  var noop = function () {};
  var call = function (cmd, args) {
    try {
      return tauri().invoke(cmd, args || {});
    } catch (e) {
      return Promise.reject(e);
    }
  };
  // This window's own label: an event the shell tells one window (`emit_to`) reaches only that window's
  // listeners, never another's (a listener for Any hears every window's).
  var ownLabel = function () {
    try {
      var m = window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.metadata;
      var l = m && m.currentWebview && m.currentWebview.label;
      return typeof l === "string" && l ? l : null;
    } catch (e) {
      return null;
    }
  };
  var listen = function (event, cb) {
    if (typeof cb !== "function") throw new TypeError("a callback is needed");
    var gone = false;
    var t, id;
    try {
      t = tauri();
      var handler = t.transformCallback(function (e) {
        if (gone) return;
        try { cb(e && e.payload); } catch (err) {}
      });
      var label = ownLabel();
      id = Promise.resolve(t.invoke("plugin:event|listen", { event: event, target: label ? { kind: "WebviewWindow", label: label } : { kind: "Any" }, handler: handler }));
    } catch (e) {
      return noop;
    }
    id.catch(noop);
    return function () {
      if (gone) return Promise.resolve();
      gone = true;
      return id.then(function (eventId) {
        try { window.__TAURI_EVENT_PLUGIN_INTERNALS__.unregisterListener(event, eventId); } catch (err) {}
        return t.invoke("plugin:event|unlisten", { event: event, eventId: eventId });
      }).catch(noop);
    };
  };
  var V1_FIELDS = ["id", "title", "body", "deep_link", "collapse_id", "sound", "badge", "quick_reply"];
  var V1_ALIASES = { deepLink: "deep_link", collapseId: "collapse_id", quickReply: "quick_reply" };
  var v1 = function (req) {
    var out = {};
    if (!req || typeof req !== "object") return out;
    for (var i = 0; i < V1_FIELDS.length; i++) {
      if (req[V1_FIELDS[i]] !== undefined) out[V1_FIELDS[i]] = req[V1_FIELDS[i]];
    }
    for (var alias in V1_ALIASES) {
      if (out[V1_ALIASES[alias]] === undefined && req[alias] !== undefined) out[V1_ALIASES[alias]] = req[alias];
    }
    return out;
  };
  var SAFE_ID = /^[A-Za-z0-9_.:-]{1,128}$/;
  var STAGE_FIELDS = ["filename", "stream_url", "bytes_b64"];
  var staged = function (req) {
    var out = {};
    if (!req || typeof req !== "object") return out;
    for (var i = 0; i < STAGE_FIELDS.length; i++) {
      if (typeof req[STAGE_FIELDS[i]] === "string") out[STAGE_FIELDS[i]] = req[STAGE_FIELDS[i]];
    }
    return out;
  };
  var dragged = function (paths) {
    var out = [];
    if (!Array.isArray(paths)) return out;
    for (var i = 0; i < paths.length && i < 16; i++) out.push(String(paths[i]));
    return out;
  };
  var WINDOW_FIELDS = ["kind", "targetKey", "hash", "title", "width", "height", "theme", "ground"];
  // The page's own ground, for the title bar over it: `#RRGGBB` or nothing.
  var windowGround = function (g) { return typeof g === "string" && /^#[0-9A-Fa-f]{6}$/.test(g) ? g : null; };
  var windowReq = function (req) {
    var out = {};
    if (!req || typeof req !== "object") return out;
    for (var i = 0; i < WINDOW_FIELDS.length; i++) {
      if (req[WINDOW_FIELDS[i]] !== undefined && req[WINDOW_FIELDS[i]] !== null) out[WINDOW_FIELDS[i]] = req[WINDOW_FIELDS[i]];
    }
    if (windowGround(out.ground) === null) delete out.ground;
    return out;
  };
  var CAPTURE_FIELDS = ["host", "port", "path", "state", "ttl_ms"];
  var captureReq = function (req) {
    var out = {};
    if (!req || typeof req !== "object") return out;
    for (var i = 0; i < CAPTURE_FIELDS.length; i++) {
      if (req[CAPTURE_FIELDS[i]] !== undefined && req[CAPTURE_FIELDS[i]] !== null) out[CAPTURE_FIELDS[i]] = req[CAPTURE_FIELDS[i]];
    }
    return out;
  };
  var windowTheme = function (t) { return t === "dark" || t === "light" ? t : null; };
  var shown = 0;
  var count = function (n) { return Math.max(0, Math.min(4294967295, Math.floor(Number(n) || 0))); };
  var companion = Object.freeze({
    version: 1,
    isTray: __PILL_IS_TRAY__,
    getState: function () { return call("pill_companion_get_state"); },
    setTray: function (on) { return call("pill_companion_set_tray", { enabled: on === true }); },
    setCloseToTray: function (on) { return call("pill_companion_set_close_to_tray", { enabled: on === true }); },
    setHotkey: function (req) {
      var r = req && typeof req === "object" ? req : {};
      var args = { enabled: r.enabled === true };
      if (typeof r.accelerator === "string") args.accelerator = r.accelerator.slice(0, 64);
      else if (r.accelerator === null) args.accelerator = "";
      if (r.action === "quick_capture" || r.action === "summon") args.action = r.action;
      return call("pill_companion_set_hotkey", args);
    },
    setRecording: function (on) { return call("pill_hotkey_set_recording", { active: on === true }); },
    openSystemSettings: function (pane) { return call("pill_hotkey_open_permissions", { pane: pane === "keyboard" ? "keyboard" : "accessibility" }); },
    setStatus: function (s) { return call("pill_tray_set_status", { running: count(s && s.running), waiting: count(s && s.waiting) }); },
    openMain: function (route) { return call("pill_tray_open_main", { route: typeof route === "string" ? route.slice(0, 256) : null }); },
    hide: function () { return call("pill_tray_hide"); },
    quit: function () { return call("pill_app_quit"); },
    onState: function (cb) { return listen("pill://companion-state", cb); },
    onFocusComposer: function (cb) { return listen("pill://companion-focus-composer", function () { cb(); }); },
    onNavigate: function (cb) {
      return listen("pill://companion-navigate", function (p) {
        if (p && typeof p.route === "string" && /^#\//.test(p.route)) cb(p.route);
      });
    }
  });
  var facts = __PILL_WORKSPACE__ || {};
  var ENTRY_FIELDS = ["url", "mode", "relayUrl", "hubId", "hubKey", "device"];
  var entryOf = function (e) {
    var out = {};
    if (!e || typeof e !== "object") return out;
    for (var i = 0; i < ENTRY_FIELDS.length; i++) {
      if (typeof e[ENTRY_FIELDS[i]] === "string") out[ENTRY_FIELDS[i]] = e[ENTRY_FIELDS[i]];
    }
    return out;
  };
  var workspace = Object.freeze({
    version: 1,
    mode: facts.mode,
    computer: facts.computer,
    local: facts.local,
    name: facts.name || null,
    entry: facts.entry ? Object.freeze(entryOf(facts.entry)) : null,
    fault: facts.fault || null,
    connect: function (r) {
      var q = r && typeof r === "object" ? r : {};
      var req = { entry: entryOf(q.entry), token: String(q.token), local: q.local === "unused" ? "unused" : "used" };
      if (typeof q.name === "string") req.name = q.name.slice(0, 200);
      if (typeof q.theme === "string") req.theme = q.theme;
      return call("pill_workspace_connect", { req: req });
    },
    disconnect: function () { return call("pill_workspace_disconnect"); },
    useThisComputer: function () { return call("pill_workspace_use_this_computer"); },
    retry: function () { return call("pill_workspace_retry"); },
    rename: function (name) { return call("pill_workspace_rename", { name: String(name).slice(0, 200) }); }
  });
  // The app's own update (`update`): the page names a channel alone, never an address.
  var channelOf = function (c) { return typeof c === "string" && c ? c.slice(0, 32) : null; };
  var updater = Object.freeze({
    version: 1,
    getState: function () { return call("pill_updater_get_state"); },
    checkNow: function (req) { return call("pill_updater_check", { channel: channelOf(req && req.channel) }); },
    download: function (req) { return call("pill_updater_download", { autoRestart: !!req && req.autoRestart === true }); },
    cancel: function () { return call("pill_updater_cancel"); },
    restartToUpdate: function () { return call("pill_updater_restart"); },
    cancelRestart: function () { return call("pill_updater_cancel_restart"); },
    setChannel: function (channel) { return call("pill_updater_set_channel", { channel: String(channel).slice(0, 32) }); },
    onState: function (cb) { return listen("pill://updater-state", cb); }
  });
  // Pill's AppImage in the applications menu (`appimage`): the page names no path.
  var appimage = Object.freeze({
    version: 1,
    getState: function () { return call("pill_appimage_get_state"); },
    add: function () { return call("pill_appimage_add"); },
    restart: function () { return call("pill_appimage_restart"); },
    remove: function () { return call("pill_appimage_remove"); },
    undoRemove: function () { return call("pill_appimage_undo_remove"); },
    dismiss: function (mode) { return call("pill_appimage_dismiss", { mode: mode === "never" ? "never" : "later" }); },
    ackNotice: function () { return call("pill_appimage_ack_notice"); },
    onState: function (cb) { return listen("pill:appimage-state", cb); }
  });
  // A file drawn in a web view that is never shown (`offstage`): text goes in, and a picture comes back.
  var millis = function (req) { return Math.max(0, Math.min(60000, Math.floor(Number(req.timeoutMs) || 0))) || null; };
  var offstage = Object.freeze({
    version: 1,
    open: function (req) { req = req || {}; return call("pill_offstage_open", { req: { sessionId: typeof req.sessionId === "string" ? req.sessionId : null, code: String(req.code), as: String(req.as), text: String(req.text), side: Number(req.side), timeoutMs: millis(req) } }); },
    paint: function (req) { req = req || {}; return call("pill_offstage_paint", { req: { sessionId: String(req.sessionId), across: Number(req.across), down: Number(req.down), x: Number(req.x), y: Number(req.y), w: Number(req.w), h: Number(req.h), timeoutMs: millis(req) } }); },
    close: function (req) { return call("pill_offstage_close", { req: { sessionId: req && typeof req.sessionId === "string" ? req.sessionId : null, kill: !!req && req.kill === true } }); }
  });
  var methods = {
    version: 2,
    notifyPermission: function () { return call("pill_notify_permission"); },
    notifyRequestPermission: function () { return call("pill_notify_request_permission"); },
    notifyShow: function (req) { return call("pill_notify_show", { payload: v1(req) }); },
    notifyDismiss: function (collapseId) { return call("pill_notify_dismiss", { collapseId: String(collapseId) }); },
    setBadge: function (count) { return call("pill_notify_set_badge", { count: Math.max(0, Math.min(4294967295, Math.floor(Number(count) || 0))) }); },
    isFocused: function () { return call("pill_window_is_focused"); },
    onNotificationTap: function (cb) { return listen("pill://notification-tap", cb); },
    onFocusChange: function (cb) { return listen("pill://window-focus", cb); },
    onNotificationReply: function (cb) { return listen("pill://notification-reply", cb); },
    notifyQuickReplies: function (hubId) { return call("pill_notify_quick_replies", { hubId: String(hubId) }); },
    notifyQuickRepliesDone: function (ids) { return call("pill_notify_quick_replies_done", { ids: Array.isArray(ids) ? ids.slice(0, 50).map(String) : [] }); },
    notify: function (n) {
      try {
        if (!n || typeof n !== "object" || typeof n.title !== "string") return Promise.resolve(false);
        var tag = typeof n.tag === "string" && SAFE_ID.test(n.tag) ? n.tag : null;
        shown += 1;
        var req = { id: tag || "local-" + Date.now().toString(36) + "-" + shown, title: n.title, body: typeof n.body === "string" ? n.body : "" };
        if (typeof n.deepLink === "string" && n.deepLink) req.deep_link = n.deepLink;
        if (tag) req.collapse_id = tag;
        return call("pill_notify_show", { payload: req }).then(function () { return true; }, function () { return false; });
      } catch (e) {
        return Promise.resolve(false);
      }
    },
    onDeepLink: function (cb) {
      if (typeof cb !== "function") return noop;
      return listen("pill://notification-tap", function (p) {
        if (p && typeof p.deep_link === "string" && p.deep_link.length > 0) cb(p.deep_link);
      });
    },
    launchUrl: function () {
      // `main` opened again for a notification tapped while it was closed (`windows::main_suffix`): its link, once.
      try {
        var q = new URLSearchParams(window.location.search);
        var link = q.get("launch");
        if (!link) return null;
        q.delete("launch");
        var rest = q.toString();
        window.history.replaceState(window.history.state, "", window.location.pathname + (rest ? "?" + rest : "") + window.location.hash);
        return link;
      } catch (e) {
        return null;
      }
    },
    revealPath: function (path) { return call("pill_files_reveal", { path: String(path) }); },
    openDefault: function (path) { return call("pill_files_open_default", { path: String(path) }); },
    stageDragFile: function (req) { return call("pill_files_stage_drag", { request: staged(req) }); },
    startNativeDrag: function (paths) { return call("pill_files_start_drag", { paths: dragged(paths) }); },
    openWindow: function (req) { return call("pill_window_open", { req: windowReq(req) }); },
    focusMainWindow: function (hash) { return call("pill_window_focus_main", { hash: typeof hash === "string" && hash ? hash : null }); },
    closeWindow: function () { return call("pill_window_close"); },
    setWindowTheme: function (theme, ground) { return call("pill_window_set_theme", { theme: windowTheme(theme), ground: windowGround(ground) }); },
    listWindows: function () { return call("pill_window_list"); },
    onWindowNavigate: function (cb) {
      if (typeof cb !== "function") return noop;
      var own = ownLabel();
      return listen("pill://window-navigate", function (p) {
        if (!p || typeof p.hash !== "string" || p.hash.indexOf("#/") !== 0) return;
        // Told to another window: never this one's.
        if (p.label && own && p.label !== own) return;
        cb(p.hash);
      });
    },
    oauthCaptureStart: function (req) { return call("oauth_capture_start", { req: captureReq(req) }); },
    oauthCaptureCancel: function (id) { return call("oauth_capture_cancel", { id: String(id) }); },
    onOauthCapture: function (cb) {
      if (typeof cb !== "function") return noop;
      return listen("pill:oauth-capture", function (p) {
        if (p && typeof p.id === "string" && typeof p.kind === "string") cb(p);
      });
    },
    setAppLocale: function (locale) { return call("set_app_locale", { locale: typeof locale === "string" ? locale.slice(0, 16) : null }); },
    companion: companion,
    workspace: workspace,
    updater: updater
  };
  if (__PILL_IN_APPIMAGE__) methods.appimage = appimage;
  if (__PILL_OFFSTAGE__) methods.offstage = offstage;
  var api = Object.freeze(methods);
  try {
    Object.defineProperty(window, "__PILL_DESKTOP__", { value: api, writable: false, configurable: false, enumerable: false });
  } catch (e) {}
"##;

/// Tells the shell which language the page is in, and each it comes to: its
/// `<html lang>`, by script, as the app sets it (`htmlLangFor`). First once the
/// page is read, by when its boot guard has put the language kept from last
/// time over the English the page is written in: a page in Chinese never says
/// English first. One at a time, so the last one said is the last one taken.
/// A language the shell has no words for is not said.
const LANG: &str = r#"  var LANGS = { en: "en", "zh-Hans": "zh-CN", "zh-Hant": "zh-TW" };
  var langSaid = null, langGoing = false;
  var sayLang = function () {
    var lang = window.document.documentElement.getAttribute("lang");
    if (langGoing || lang === langSaid || !Object.prototype.hasOwnProperty.call(LANGS, lang)) return;
    langGoing = true;
    langSaid = lang;
    var done = function () { langGoing = false; sayLang(); };
    api.setAppLocale(LANGS[lang]).then(done, done);
  };
  var watchLang = function () {
    try {
      new window.MutationObserver(sayLang).observe(window.document.documentElement, { attributes: true, attributeFilter: ["lang"] });
      sayLang();
    } catch (e) {}
  };
  if (window.document) {
    if (window.document.readyState === "loading") window.document.addEventListener("DOMContentLoaded", watchLang, { once: true });
    else watchLang();
  }
"#;

/// The page's own links that open outside, `window.open` and a press on a link, sent by the shell's command
/// (`outside`) rather than the web view: `http`, `https` and `mailto`, off the hub's origin. After `BRIDGE`, whose
/// `call` it uses. What names a frame, what is saved (`download`) and what a handler of the page's has taken stay the
/// web view's, and so does an address the shell refused, or could not be asked about: it holds each to the same rules,
/// a press among them. `window.open` gives null, as the shell opens no window for the page.
const OUTSIDE: &str = r#"  try {
    var viewOpen = window.open;
    var outward = function (address) {
      try {
        var u = new URL(String(address), window.location.href);
        if (u.protocol !== "http:" && u.protocol !== "https:" && u.protocol !== "mailto:") return null;
        return u.origin === window.location.origin ? null : u.href;
      } catch (e) {
        return null;
      }
    };
    var sendOut = function (to) {
      call("pill_open_outside", { url: to }).then(noop, function () {
        try { viewOpen.call(window, to, "_blank", "noopener,noreferrer"); } catch (e) {}
      });
    };
    if (typeof viewOpen === "function") {
      window.open = function (address, target) {
        var to = address && (!target || /^_blank$/i.test(target)) ? outward(address) : null;
        if (to === null) return viewOpen.apply(window, arguments);
        sendOut(to);
        return null;
      };
      // On the window, heard after the page's own handlers on what was pressed and on the document.
      window.addEventListener("click", function (e) {
        if (e.defaultPrevented || e.button !== 0) return;
        var path = typeof e.composedPath === "function" ? e.composedPath() : [];
        for (var i = 0; i < path.length; i++) {
          var a = path[i];
          if (!a || a.localName !== "a" || typeof a.href !== "string" || !a.href) continue;
          // A link in text being written: the press puts the caret there, and is the web view's.
          if (a.isContentEditable) return;
          var to = a.hasAttribute("download") || !/^(_blank|_self|_top|_parent)?$/i.test(a.target || "") ? null : outward(a.href);
          if (to !== null) {
            e.preventDefault();
            sendOut(to);
          }
          return;
        }
      });
    }
  } catch (e) {}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{Facts, Local};
    use zeroize::Zeroizing;

    fn page(port: u16, token: Option<&str>, facts: Facts) -> Page {
        Page { port, token: token.map(|token| Zeroizing::new(token.to_owned())), here: None, facts, theme: None }
    }
    /// The hub's own page here, as most of these tests have it.
    fn local() -> Facts {
        Facts { mode: Mode::Local, computer: "Maya's Mac".into(), local: Local::Used, name: None, entry: None, fault: None }
    }
    fn connected() -> Facts {
        let entry = serde_json::json!({ "url": "https://pill.link/pair/hub_1", "mode": "relay", "relayUrl": "https://pill.link", "hubId": "hub_1", "hubKey": "Ab9", "device": "dev_1" });
        Facts { mode: Mode::Connected, name: Some("Studio \"Mac\"</script>".into()), entry: serde_json::from_value(entry).unwrap(), ..local() }
    }
    fn init_script(port: u16, token: Option<&str>, here: Option<&str>) -> String {
        super::init_script(&page(port, token, local()), here)
    }
    fn init_script_in(port: u16, token: Option<&str>, here: Option<&str>, tray: bool) -> String {
        super::init_script_in(&page(port, token, local()), here, tray)
    }

    #[test]
    fn every_window_freezes_its_main_frame() {
        let count = |src: &str, what: &str| src.matches(what).count();
        for (name, src, windows) in [("main.rs", include_str!("main.rs"), 2), ("windows.rs", include_str!("windows.rs"), 1), ("tray.rs", include_str!("tray.rs"), 1)] {
            assert_eq!(count(src, "WebviewWindowBuilder::new("), windows, "{name}");
            // Around the new window itself: no script of ours can come before it.
            assert_eq!(count(src, "script::freeze_main_frame(WebviewWindowBuilder::new("), windows, "{name}: a window that is not frozen");
        }
    }

    /// What it does in a page and in a frame: client/app/test/freeze-prototype.test.mjs.
    #[test]
    fn the_freeze_looks_which_frame_it_is_in_first() {
        let at = |what: &str| FREEZE_MAIN_FRAME.find(what).unwrap_or_else(|| panic!("no {what}"));
        assert!(at("try {") < at("if (window.top !== window) return;"));
        assert!(at("if (window.top !== window) return;") < at("Object.freeze(Object.prototype);"));
        assert!(at("Object.freeze(Object.prototype);") < at("} catch (e) {}"));
        assert_eq!(FREEZE_MAIN_FRAME.matches("Object.freeze").count(), 1);
    }

    #[test]
    fn a_page_with_no_hub_here_is_told_its_mode_and_never_that_it_is_the_hubs() {
        let s = super::init_script(&page(7640, Some("abc123"), connected()), Some(ID));
        assert!(!s.contains("__pillHere") && !s.contains("host_proof"), "this machine is not the hub's");
        assert!(s.contains(r#"window.location.origin !== "http://127.0.0.1:7640""#));
        assert!(!s.contains("ws://127.0.0.1"), "never its own address as a hub's");
        assert_eq!(s.matches("abc123").count(), 1, "the token is handed over once and in no fact");
        let choosing = super::init_script(&page(7640, None, Facts { mode: Mode::Choosing, ..local() }), Some(ID));
        assert!(choosing.contains("var hubEntry = null;") && choosing.contains("var hubToken = null;") && !choosing.contains("__pillHere"));
        for script in [&s, &choosing] {
            assert!(!script.contains("__PILL_WORKSPACE__") && !script.contains("__PILL_THEME__") && !script.contains("__PILL_HUB_ENTRY__"));
        }
        for command in crate::workspace::COMMANDS {
            assert_eq!(BRIDGE.matches(&format!("call(\"{command}\"")).count(), 1, "{command}");
        }
    }

    /// The other device's own words for where it is and what it is called, with every placeholder's name in them.
    const HOSTILE_URL: &str = "wss://a.example/__PILL_DEVICE_TOKEN__/__PILL_THEME__/__PILL_HUB_ENTRY__/__PILL_WORKSPACE__";
    const HOSTILE_NAME: &str = "__PILL_WORKSPACE__ __PILL_IS_TRAY__ __PILL_DEVICE_TOKEN__";
    fn hostile() -> Page {
        let entry = serde_json::json!({ "url": HOSTILE_URL, "device": "dev_1" });
        let facts = Facts { name: Some(HOSTILE_NAME.into()), entry: serde_json::from_value(entry).unwrap(), ..connected() };
        Page { theme: Some("light".into()), ..page(7420, Some("abc123"), facts) }
    }

    #[test]
    fn a_placeholders_name_in_a_value_stays_as_it_is() {
        assert_eq!(filled("a A b B A", &[("A", "B"), ("B", "A")]), "a B b A B");
        assert_eq!(filled("none", &[("A", "B")]), "none");
        let s = super::init_script(&hostile(), None);
        let entry = serde_json::to_string(&hostile().facts.entry).unwrap();
        assert!(s.contains(&format!("var hubEntry = {};\n", serde_json::to_string(&entry).unwrap())), "{s}");
        assert!(s.contains("var hubToken = \"abc123\";") && s.contains("var themeWas = \"light\";"));
        assert_eq!(s.matches("abc123").count(), 1, "the token is in no address");
    }

    #[test]
    fn it_names_the_origin_the_hub_and_the_token() {
        let s = init_script(7420, Some("abc123"), None);
        assert!(s.contains(r#"window.location.origin !== "http://127.0.0.1:7420""#), "{s}");
        let entry: serde_json::Value = serde_json::from_str(&hub_entry(7420)).unwrap();
        assert_eq!(entry, serde_json::json!({ "url": "ws://127.0.0.1:7420/" }), "no token is kept");
        assert!(s.contains(&serde_json::to_string(&hub_entry(7420)).unwrap()));
        assert!(s.contains("var hubToken = \"abc123\";") && s.matches("abc123").count() == 1, "{s}");
        assert!(init_script(7420, None, None).contains("var hubToken = null;"));
    }

    #[test]
    fn the_desktop_bridge_is_on_the_hubs_origin_alone() {
        let s = init_script(7420, Some("abc123"), None);
        let guard = s.find("window.location.origin !== \"http://127.0.0.1:7420\") return;").unwrap();
        let bridge = s.find("__PILL_DESKTOP__").unwrap();
        assert!(guard < bridge, "the bridge comes after the origin check");
        // Inside the one function, so the early return covers it.
        assert!(s.starts_with("(function () {\n  if (window.location.origin !== "));
        assert!(s.trim_end().ends_with("})();"));
        assert_eq!(s.matches("})();").count(), 1);
        // The bridge's own methods, and the web app's `PillDesktopApi` ones.
        let methods = [
            "notifyPermission",
            "notifyRequestPermission",
            "notifyShow",
            "notifyDismiss",
            "setBadge",
            "isFocused",
            "onNotificationTap",
            "onFocusChange",
            "onNotificationReply",
            "notifyQuickReplies",
            "notifyQuickRepliesDone",
            "notify",
            "onDeepLink",
            "launchUrl",
            "revealPath",
            "openDefault",
            "stageDragFile",
            "startNativeDrag",
            "openWindow",
            "focusMainWindow",
            "closeWindow",
            "setWindowTheme",
            "listWindows",
            "onWindowNavigate",
            "oauthCaptureStart",
            "oauthCaptureCancel",
            "onOauthCapture",
            "setAppLocale",
        ];
        for method in methods {
            assert_eq!(s.matches(&format!("    {method}: function (")).count(), 1, "{method}");
        }
        let api = &BRIDGE[BRIDGE.find("var methods = {").unwrap()..];
        assert_eq!(api.matches(": function (").count(), methods.len(), "no other method is offered");
        // `launchUrl`: the link `main` was opened again for (`?launch=`), once; else nothing.
        assert!(s.contains("var link = q.get(\"launch\");") && s.contains("if (!link) return null;"));
        // Listeners name this window: an event told one window never reaches another's.
        assert!(s.contains("target: label ? { kind: \"WebviewWindow\", label: label } : { kind: \"Any\" }"));
        // The windows' own commands (`windows`), and where a pop-out is told to go.
        for command in crate::windows::COMMANDS {
            assert!(s.contains(&format!("call(\"{command}\"")), "{command}");
        }
        assert!(s.contains(&format!("listen(\"{}\", function (p)", crate::windows::NAVIGATE_EVENT)));
        assert!(s.contains(r#"var WINDOW_FIELDS = ["kind", "targetKey", "hash", "title", "width", "height", "theme", "ground"];"#));
        // The sign-in catcher's commands and its event.
        for command in crate::oauth_capture::COMMANDS {
            assert_eq!(BRIDGE.matches(&format!("call(\"{command}\"")).count(), 1, "{command}");
        }
        assert!(s.contains(&format!("listen(\"{}\", function (p)", crate::oauth_capture::EVENT)));
        // The Finder interop commands, each called by its own method alone, with only what the shell reads.
        for command in crate::files_native::COMMANDS {
            assert_eq!(BRIDGE.matches(&format!("call(\"{command}\"")).count(), 1, "{command}");
        }
        assert!(BRIDGE.contains(r#"var STAGE_FIELDS = ["filename", "stream_url", "bytes_b64"];"#));
        assert!(BRIDGE.contains("call(\"pill_files_stage_drag\", { request: staged(req) })"));
        assert!(BRIDGE.contains("for (var i = 0; i < paths.length && i < 16; i++) out.push(String(paths[i]));"));
        // The language the page is in.
        for command in crate::i18n::COMMANDS {
            assert_eq!(BRIDGE.matches(&format!("call(\"{command}\"")).count(), 1, "{command}");
        }
        // `notify` resolves true or false and never rejects; `onDeepLink` hands on a link alone.
        assert!(s.contains(".then(function () { return true; }, function () { return false; })"));
        assert!(s.contains("if (p && typeof p.deep_link === \"string\" && p.deep_link.length > 0) cb(p.deep_link);"));
        assert!(s.contains("var SAFE_ID = /^[A-Za-z0-9_.:-]{1,128}$/;"));
        // A listener stops at unlisten, and a refused listen is never left unhandled.
        assert!(s.contains("if (gone) return;") && s.contains("gone = true;") && s.contains("id.catch(noop);"));
        for command in crate::notify::COMMANDS.iter().chain(crate::tray::MAIN_COMMANDS.iter()).chain(crate::tray::SHARED_COMMANDS.iter()) {
            assert!(s.contains(&format!("call(\"{command}\"")), "{command}");
        }
        assert!(api.contains("companion: companion") && api.contains("workspace: workspace") && api.contains("updater: updater"), "the companion's, the workspace's and the updater's methods hang off the bridge");
        for event in [crate::notify::TAP_EVENT, crate::notify::FOCUS_EVENT, crate::notify::REPLY_EVENT] {
            assert!(s.contains(&format!("listen(\"{event}\", cb)")), "{event}");
        }
        assert!(s.contains("Object.freeze({"));
        assert!(s.contains("writable: false, configurable: false"));
        // The bridge itself names no token and no hub.
        assert!(!BRIDGE.contains("pill.hub") && !BRIDGE.contains("localStorage") && !BRIDGE.contains("abc123") && !BRIDGE.contains("ws://"));
        // The only IPC it reaches is its own commands and listening to events.
        let invoked: Vec<&str> = BRIDGE.match_indices("invoke(\"").map(|(i, _)| &BRIDGE[i + 8..i + 8 + BRIDGE[i + 8..].find('"').unwrap()]).collect();
        assert_eq!(invoked, ["plugin:event|listen", "plugin:event|unlisten"]);
    }

    #[test]
    fn the_companion_offers_its_methods_and_events_alone() {
        let start = BRIDGE.find("var companion = Object.freeze({").unwrap();
        let end = BRIDGE[start..].find("\n  });\n").unwrap() + start;
        let companion = &BRIDGE[start..end];
        let methods = ["getState", "setTray", "setCloseToTray", "setHotkey", "setRecording", "openSystemSettings", "setStatus", "openMain", "hide", "quit", "onState", "onFocusComposer", "onNavigate"];
        for m in methods {
            assert_eq!(companion.matches(&format!("    {m}: function (")).count(), 1, "{m}");
        }
        assert_eq!(companion.matches(": function (").count(), methods.len(), "no other method is offered");
        for event in [crate::tray::STATE_EVENT, crate::tray::FOCUS_COMPOSER_EVENT, crate::tray::NAVIGATE_EVENT] {
            assert!(companion.contains(&format!("listen(\"{event}\"")), "{event}");
        }
        // The popover's window alone says it is the popover.
        assert!(init_script_in(7420, Some("abc123"), None, true).contains("    isTray: true,"));
        assert!(init_script(7420, Some("abc123"), Some("nod_01M9WRB5Z3M5EAWVSR3GH9H04N")).contains("    isTray: false,"));
        assert!(!init_script(7420, Some("abc123"), None).contains("__PILL_IS_TRAY__"));
        // Never the host proof, a token or the hub's address.
        assert!(!companion.contains("host_proof") && !companion.contains("pill.hub") && !companion.contains("ws://"));
    }

    #[test]
    fn the_updater_offers_its_methods_and_its_event_alone() {
        let start = BRIDGE.find("var updater = Object.freeze({").unwrap();
        let end = BRIDGE[start..].find("\n  });\n").unwrap() + start;
        let updater = &BRIDGE[start..end];
        assert!(updater.contains("    version: 1,"));
        let methods = ["getState", "checkNow", "download", "cancel", "restartToUpdate", "cancelRestart", "setChannel", "onState"];
        for m in methods {
            assert_eq!(updater.matches(&format!("    {m}: function (")).count(), 1, "{m}");
        }
        assert_eq!(updater.matches(": function (").count(), methods.len(), "no other method is offered");
        for command in crate::update::COMMANDS {
            assert_eq!(BRIDGE.matches(&format!("call(\"{command}\"")).count(), 1, "{command}");
        }
        assert_eq!(updater.matches("call(\"").count(), crate::update::COMMANDS.len());
        assert!(updater.contains(&format!("listen(\"{}\", cb)", crate::update::STATE_EVENT)));
        // A channel's name is all the page gives: no address, no version, no file.
        assert!(!updater.contains("url") && !updater.contains("http"));
    }

    #[test]
    fn the_applications_menu_offers_its_methods_and_its_event_alone() {
        let start = BRIDGE.find("var appimage = Object.freeze({").unwrap();
        let end = BRIDGE[start..].find("\n  });\n").unwrap() + start;
        let appimage = &BRIDGE[start..end];
        assert!(appimage.contains("    version: 1,"));
        let methods = ["getState", "add", "restart", "remove", "undoRemove", "dismiss", "ackNotice", "onState"];
        for m in methods {
            assert_eq!(appimage.matches(&format!("    {m}: function (")).count(), 1, "{m}");
        }
        assert_eq!(appimage.matches(": function (").count(), methods.len(), "no other method is offered");
        #[cfg(target_os = "linux")]
        {
            for command in crate::appimage::COMMANDS {
                assert_eq!(BRIDGE.matches(&format!("call(\"{command}\"")).count(), 1, "{command}");
            }
            assert_eq!(appimage.matches("call(\"").count(), crate::appimage::COMMANDS.len());
            assert!(appimage.contains(&format!("listen(\"{}\", cb)", crate::appimage::STATE_EVENT)));
        }
        // The page gives no path: what is copied, and where to, is the shell's to say.
        assert!(!appimage.contains("path") && !appimage.contains("url"));
        // There where the main window was told so, and nowhere else.
        let page = page(7420, Some("abc123"), local());
        assert!(super::init_script_main(&page, None, true).contains("if (true) methods.appimage = appimage;"));
        for without in [super::init_script_main(&page, None, false), super::init_script(&page, None), super::init_script_in(&page, None, true)] {
            assert!(without.contains("if (false) methods.appimage = appimage;"));
        }
    }

    #[test]
    fn the_hidden_view_is_offered_where_there_is_one_and_never_to_the_popover() {
        let start = BRIDGE.find("var offstage = Object.freeze({").unwrap();
        let end = BRIDGE[start..].find("\n  });\n").unwrap() + start;
        let offstage = &BRIDGE[start..end];
        for m in ["open", "paint", "close"] {
            assert_eq!(offstage.matches(&format!("    {m}: function (")).count(), 1, "{m}");
        }
        assert_eq!(offstage.matches(": function (").count(), crate::offstage::COMMANDS.len(), "no other method is offered");
        for command in crate::offstage::COMMANDS {
            assert_eq!(BRIDGE.matches(&format!("call(\"{command}\"")).count(), 1, "{command}");
        }
        let page = page(7420, Some("abc123"), local());
        let here = format!("if ({OFFSTAGE}) methods.offstage = offstage;");
        for with in [super::init_script_main(&page, None, false), super::init_script(&page, None)] {
            assert!(with.contains(&here));
        }
        assert!(super::init_script_in(&page, None, true).contains("if (false) methods.offstage = offstage;"));
    }

    #[test]
    fn notify_show_passes_on_only_what_this_shell_reads() {
        let line = BRIDGE.lines().find(|l| l.contains("var V1_FIELDS = ")).unwrap();
        let fields: Vec<String> = serde_json::from_str(line.trim().trim_start_matches("var V1_FIELDS = ").trim_end_matches(';')).unwrap();
        assert_eq!(fields, ["id", "title", "body", "deep_link", "collapse_id", "sound", "badge", "quick_reply"]);
        assert!(BRIDGE.contains(r#"var V1_ALIASES = { deepLink: "deep_link", collapseId: "collapse_id", quickReply: "quick_reply" };"#));
        assert!(BRIDGE.contains("    version: 2,"));
        assert!(BRIDGE.contains("call(\"pill_notify_show\", { payload: v1(req) })"));
        // Every one of them is a field the shell takes, all at once.
        let sample = |field: &str| match field {
            "sound" => serde_json::json!("subtle"),
            "quick_reply" => serde_json::json!({ "channel": "In-app", "hub_id": "hub_a", "reply_label": "Reply", "placeholder": "Message Robin" }),
            "badge" => serde_json::json!(2),
            "deep_link" => serde_json::json!("pill://ask/1"),
            _ => serde_json::json!("a"),
        };
        let all: serde_json::Map<String, serde_json::Value> = fields.iter().map(|f| (f.clone(), sample(f))).collect();
        let req: crate::notify::DesktopNotifyRequest = serde_json::from_value(serde_json::Value::Object(all)).unwrap();
        assert!(crate::notify::check(req).is_ok());
    }

    #[test]
    fn the_main_windows_page_alone_says_its_language_and_each_one_is_the_shells() {
        let page = page(7420, None, local());
        for (at, appimage) in [("main", false), ("main, from the AppImage", true)] {
            let s = super::init_script_main(&page, None, appimage);
            assert_eq!(s.matches(LANG).count(), 1, "{at}");
            assert!(s.find("var api = Object.freeze(methods);").unwrap() < s.find(LANG).unwrap() && s.trim_end().ends_with("})();"), "{at}: after the bridge it calls, in the one function");
        }
        for (at, s) in [("a pop-out", super::init_script(&page, None)), ("the popover", super::init_script_in(&page, None, true))] {
            assert!(!s.contains("MutationObserver"), "{at}");
        }
        for locale in DesktopLocale::ALL {
            let (lang, tag) = (locale.lang(), locale.tag());
            assert!(LANG.contains(&format!("\"{lang}\": \"{tag}\"")) || LANG.contains(&format!("{lang}: \"{tag}\"")), "{lang}");
            assert_eq!(crate::i18n::Choice::parse(Some(tag)), Some(crate::i18n::Choice::Of(locale)));
        }
    }

    #[test]
    fn the_failure_page_is_given_words_only_in_chinese() {
        assert_eq!(failure_words(DesktopLocale::En), None);
        for (locale, lang, title, again) in [(DesktopLocale::ZhCn, "zh-Hans", "Pill 未能启动", "重试"), (DesktopLocale::ZhTw, "zh-Hant", "Pill 未能啟動", "再試一次")] {
            let script = failure_words(locale).unwrap();
            let json = &script[script.find("Object.freeze(").unwrap() + "Object.freeze(".len()..script.find(") });").unwrap()];
            assert_eq!(serde_json::from_str::<serde_json::Value>(json).unwrap(), serde_json::json!({ "lang": lang, "title": title, "again": again }));
        }
        // The page puts in each of them, and is in English itself.
        let (page, puts) = (include_str!("../ui/index.html"), include_str!("../ui/again.js"));
        assert!(page.contains(T::CouldNotStart.of(DesktopLocale::En)) && page.contains(T::TryAgain.of(DesktopLocale::En)));
        for name in ["window.__pillFailureWords", "words.lang", "words.title", "words.again"] {
            assert!(puts.contains(name), "{name}");
        }
    }

    #[test]
    fn a_token_cannot_break_out_of_the_script() {
        let token = "\"); alert(1); (\"\\";
        let s = init_script(7421, Some(token), None);
        // One JSON string literal, which reads back as the token.
        let start = s.find("var hubToken = ").unwrap() + "var hubToken = ".len();
        let end = s[start..].find(";\n").unwrap() + start;
        assert_eq!(serde_json::from_str::<String>(&s[start..end]).unwrap(), token);
        // Nor is it in what is kept.
        for line in s.lines().filter(|line| line.contains("setItem(")) {
            assert!(!line.contains("alert(1)") && !line.contains("hubToken"), "{line}");
        }
    }
    const ID: &str = "nod_01M9WRB5Z3M5EAWVSR3GH9H04N";

    #[test]
    fn the_hooks_come_after_both_guards_and_only_with_a_node_id() {
        let s = init_script(7420, Some("abc123"), Some(ID));
        let origin = s.find("  if (window.location.origin !== \"http://127.0.0.1:7420\") return;\n").unwrap();
        let top = s.find("  try { if (window.top !== window) return; } catch (e) { return; }\n").unwrap();
        let seed = s.find("window.localStorage.getItem").unwrap();
        let here = s.find("__pillHere").unwrap();
        let proof = s.find("__pillHostProof").unwrap();
        let bridge = s.find("__PILL_DESKTOP__").unwrap();
        assert!(origin < top && top < seed && seed < here && here < proof && proof < bridge, "{s}");
        assert!(s.starts_with("(function () {\n  if (window.location.origin !== "));
        assert_eq!(s.matches("})();").count(), 1, "one function, so both early returns cover everything");
        assert!(s.contains(&format!("  var hereId = \"{ID}\";\n")));
        for name in ["__pillHere", "__pillHostProof"] {
            assert_eq!(s.matches(&format!("Object.defineProperty(window, \"{name}\", {{ value: ")).count(), 1, "{name}");
        }
        assert_eq!(HERE.matches("writable: false, configurable: false, enumerable: false });").count(), 2);
        // The one command it asks for, and the proof checked again.
        assert_eq!(HERE.matches("ask(\"").count(), 1);
        assert!(HERE.contains(&format!("ask(\"{}\", {{}})", crate::host_proof::COMMAND)));
        assert!(!HERE.contains("invoke(\""));
        assert!(HERE.contains("/^[0-9A-Fa-f]{64}$/.test(p) ? p : undefined"));
        assert!(HERE.contains("}, function () { return undefined; });"));
        // At most five seconds, the timer let go once the shell answers.
        assert!(HERE.contains("  var hostWait = 5000;\n"));
        assert!(HERE.contains("hostSetTimeout.call(window, function () { resolve(undefined); }, hostWait)"));
        assert!(HERE.contains("hostClearTimeout.call(window, timer)"));
        // Everything else is as it is without an id.
        let none = init_script(7420, Some("abc123"), None);
        assert!(!none.contains("__pillHere") && !none.contains("__pillHostProof") && !none.contains("host_proof") && !none.contains("hereId"));
        assert_eq!(s.replace(&HERE.replace("__PILL_HERE_ID__", &format!("\"{ID}\"")), ""), none);
        assert!(none.contains("  try { if (window.top !== window) return; } catch (e) { return; }\n"));
    }

    #[test]
    fn an_id_that_is_not_a_node_id_offers_no_hooks() {
        let none = init_script(7420, Some("abc123"), None);
        for bad in [
            "",
            "nod_",
            "\"; alert(1); \"",
            "nod_01M9WRB5Z3M5EAWVSR3GH9H04N\"); alert(1); (\"",
            "nod_01M9WRB5Z3M5EAWVSR3GH9H04N</script>",
            "nod_01m9wrb5z3m5eawvsr3gh9h04n",
            "thr_01M9WRB5Z3M5EAWVSR3GH9H04N",
            "nod_01M9WRB5Z3M5EAWVSR3GH9H04N\n",
        ] {
            assert_eq!(init_script(7420, Some("abc123"), Some(bad)), none, "{bad:?}");
        }
    }

    #[test]
    fn no_proof_is_ever_in_the_script() {
        let s = init_script(7420, Some("abc123"), Some(ID));
        let mut run = 0;
        for b in s.bytes() {
            run = if b.is_ascii_hexdigit() { run + 1 } else { 0 };
            assert!(run < 64, "a proof-like value in the script");
        }
        assert!(!HERE.contains("host-proof") && !HERE.contains("pill.hub") && !HERE.contains("localStorage") && !HERE.contains("console."));
    }

    /// The script run in a stand-in for the page (Node, when there is one;
    /// `PILL_DESKTOP_REQUIRE_NODE=1` makes its absence a failure).
    #[test]
    fn the_script_behaves_so_in_a_page() {
        let found = std::process::Command::new("node").arg("--version").output();
        if !found.as_ref().is_ok_and(|o| o.status.success()) {
            assert!(std::env::var_os("PILL_DESKTOP_REQUIRE_NODE").is_none(), "node is needed for this test");
            eprintln!("skipped: no node");
            return;
        }
        let dir = std::env::temp_dir().join(format!("pill-desktop-script-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let scripts = serde_json::json!({
            "id": ID,
            "some": init_script(7420, Some("abc123"), Some(ID)),
            "none": init_script(7420, Some("abc123"), None),
            "appimage": super::init_script_main(&page(7420, Some("abc123"), local()), None, true),
            "main": super::init_script_main(&page(7420, Some("abc123"), local()), None, false),
            "popover": init_script_in(7420, Some("abc123"), None, true),
            "offstage": OFFSTAGE,
            "signedOut": init_script(7420, None, Some(ID)),
            "entry": hub_entry(7420),
            "connected": super::init_script(&Page { theme: Some("light".into()), ..page(7420, Some("abc123"), connected()) }, Some(ID)),
            "hostile": super::init_script(&hostile(), None),
            "hostileUrl": HOSTILE_URL,
            "hostileName": HOSTILE_NAME,
            "choosing": super::init_script(&page(7420, None, Facts { mode: Mode::Choosing, local: Local::Unused, ..local() }), None),
        });
        std::fs::write(dir.join("scripts.json"), scripts.to_string()).unwrap();
        std::fs::write(dir.join("page.js"), PAGE).unwrap();
        let out = std::process::Command::new("node").arg(dir.join("page.js")).arg(dir.join("scripts.json")).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let said = String::from_utf8_lossy(&out.stdout);
        println!("{said}{}", String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && said.contains("all passed"), "{said}");
    }

    const PAGE: &str = r##""use strict";
const fs = require("fs");
const s = JSON.parse(fs.readFileSync(process.argv[2], "utf8"));
const ORIGIN = "http://127.0.0.1:7420";
const PROOF = "ab".repeat(32);
let passed = 0, failed = 0;
const check = (ok, what) => { if (ok) { passed++; } else { failed++; console.log("FAIL " + what); } };

function page(o) {
  o = o || {};
  const store = new Map();
  const w = { calls: [], store: store };
  Object.defineProperty(w, "top", { get() { if (o.topThrows) throw new Error("cross-origin"); return o.framed ? {} : w; } });
  w.location = { origin: o.origin || ORIGIN };
  w.localStorage = { getItem: (k) => (store.has(k) ? store.get(k) : null), setItem: (k, v) => store.set(k, String(v)) };
  if (o.tauri !== false) w.__TAURI_INTERNALS__ = tauri(w, o.answer);
  if (o.timers) {
    Object.assign(w, o.timers);
  } else if (o.timers !== null) {
    w.setTimeout = setTimeout;
    w.clearTimeout = clearTimeout;
  }
  return w;
}
// Timers the test fires itself, so no case waits five seconds.
function fakeTimers() {
  const t = { pending: [], cleared: [], next: 1 };
  t.setTimeout = (fn, ms) => { const id = t.next++; t.pending.push({ id: id, fn: fn, ms: ms }); return id; };
  t.clearTimeout = (id) => { t.cleared.push(id); };
  return t;
}
const tick = () => new Promise((r) => setImmediate(r));
function tauri(w, answer) {
  const t = {};
  t.invoke = function (cmd, args) {
    w.calls.push({ cmd: cmd, args: args, self: this === t });
    return (answer || (() => Promise.resolve(PROOF)))(cmd, args);
  };
  return t;
}
const run = (src, w) => { new Function("window", src)(w); return w; };
const hooks = ["__pillHere", "__pillHostProof"];
const none = (w, what) => {
  for (const h of hooks) check(!(h in w), what + ": no " + h);
  check(!("__PILL_DESKTOP__" in w), what + ": no bridge");
  check(!("__pillTakeDeviceToken" in w), what + ": no token");
  check(w.store.size === 0, what + ": nothing kept");
};
const resolvesTo = async (w, want, what) => {
  let p;
  try { p = w.__pillHostProof(); } catch (e) { check(false, what + ": threw " + e); return; }
  check(p instanceof Promise, what + ": a promise");
  try { check((await p) === want, what + ": resolves to " + want); } catch (e) { check(false, what + ": rejected " + e); }
};

(async () => {
  // The hub's own page, at the top.
  let w = run(s.some, page());
  check(w.store.get("pill.hub") === s.entry, "seeded");
  const take = Object.getOwnPropertyDescriptor(w, "__pillTakeDeviceToken");
  check(take && !take.enumerable && !take.writable && !take.configurable, "the token's descriptor");
  check(w.__pillTakeDeviceToken() === "abc123" && w.__pillTakeDeviceToken() === null, "the token, once");
  // Another page of the same window is handed it again; none is ever kept.
  const kept = (was) => { const p = page(); p.store.set("pill.hub", was); return p; };
  for (const [what, was, want] of [
    ["an earlier Pill's", JSON.stringify({ url: "ws://127.0.0.1:7420/", token: "dead99", v: 2, routes: [1] }), JSON.stringify({ url: "ws://127.0.0.1:7420/", v: 2, routes: [1] })],
    ["one with none", '{"url":"ws://127.0.0.1:7420/", "v":2}', '{"url":"ws://127.0.0.1:7420/", "v":2}'],
    ["one cut short", '{"url":"ws://127.0.0.1:7420/","token":"dead9', s.entry],
    ["no object", '["dead99"]', s.entry],
  ]) {
    w = run(s.some, kept(was));
    check(w.store.get("pill.hub") === want, what + ": " + w.store.get("pill.hub"));
    check(w.__pillTakeDeviceToken() === "abc123", what + ": the token there is now");
    // With no token here now, the dead one goes all the same.
    w = run(s.signedOut, kept(was));
    check(w.store.get("pill.hub") === want && w.__pillTakeDeviceToken() === null, what + ": none now");
  }
  w = run(s.some, page());
  check(typeof w.__PILL_DESKTOP__ === "object", "bridge");
  check(typeof w.__pillHere === "function" && w.__pillHere() === s.id, "here");
  for (const h of hooks) {
    const d = Object.getOwnPropertyDescriptor(w, h);
    check(d && typeof d.value === "function" && !d.enumerable && !d.writable && !d.configurable, h + " descriptor");
    check(!Object.keys(w).includes(h), h + " not enumerable");
    const before = w[h];
    check(Reflect.set(w, h, () => "x") === false && w[h] === before, h + " not writable");
    check(Reflect.deleteProperty(w, h) === false && w[h] === before, h + " not deletable");
    check(Reflect.defineProperty(w, h, { value: () => "x" }) === false && w[h] === before, h + " not redefinable");
  }
  await resolvesTo(w, PROOF, "proof");
  check(w.calls.length === 1 && w.calls[0].cmd === "host_proof" && JSON.stringify(w.calls[0].args) === "{}" && w.calls[0].self, "asked host_proof on Tauri's own object");
  await resolvesTo(w, PROOF, "again");
  check(w.calls.length === 2, "asked afresh each time");
  // Tauri's invoke as it was when the script ran, not one a page put in later.
  const was = w.calls.length;
  let swapped = 0;
  w.__TAURI_INTERNALS__.invoke = () => { swapped++; return Promise.resolve("cd".repeat(32)); };
  await resolvesTo(w, PROOF, "after a swap");
  check(swapped === 0 && w.calls.length === was + 1, "the swapped invoke is never called");
  // What the shell answers when it does not give the proof, or a bad one.
  const answers = [
    ["null", () => Promise.resolve(null)],
    ["empty", () => Promise.resolve("")],
    ["63 digits", () => Promise.resolve(PROOF.slice(1))],
    ["65 digits", () => Promise.resolve(PROOF + "a")],
    ["not hex", () => Promise.resolve("zz".repeat(32))],
    ["an object", () => Promise.resolve({ proof: PROOF })],
    ["rejected", () => Promise.reject(new Error("not allowed"))],
    ["thrown", () => { throw new Error("no ipc"); }],
    ["not a promise", () => PROOF],
  ];
  for (const [what, answer] of answers) {
    const want = what === "not a promise" ? PROOF : undefined;
    await resolvesTo(run(s.some, page({ answer: answer })), want, what);
  }
  // A shell that never answers: undefined once the five seconds are up.
  let timers = fakeTimers();
  w = run(s.some, page({ answer: () => new Promise(() => {}), timers: timers }));
  let waiting = w.__pillHostProof();
  let settled = false;
  waiting.then(() => { settled = true; });
  await tick();
  check(!settled, "never answered: still waiting before the timeout");
  check(timers.pending.length === 1 && timers.pending[0].ms === 5000, "one 5000 ms timer");
  timers.pending[0].fn();
  check((await waiting) === undefined, "never answered: undefined at the timeout");
  // An answer lets the timer go, and it never fires.
  for (const [what, answer, want] of [
    ["resolved", () => Promise.resolve(PROOF), PROOF],
    ["rejected", () => Promise.reject(new Error("no")), undefined],
    ["bad", () => Promise.resolve("zz"), undefined],
  ]) {
    timers = fakeTimers();
    w = run(s.some, page({ answer: answer, timers: timers }));
    check((await w.__pillHostProof()) === want, what + ": answered");
    check(timers.pending.length === 1 && timers.cleared.length === 1 && timers.cleared[0] === timers.pending[0].id, what + ": its timer cleared");
  }
  // A late timeout after the answer changes nothing.
  timers = fakeTimers();
  w = run(s.some, page({ timers: timers }));
  const early = await w.__pillHostProof();
  timers.pending[0].fn();
  check(early === PROOF, "an answer before the timeout stands");
  // Timers a page puts in later are never used; none at all, or one that throws, still answers.
  timers = fakeTimers();
  w = run(s.some, page({ timers: timers }));
  let swappedTimer = 0;
  w.setTimeout = () => { swappedTimer++; return 0; };
  w.clearTimeout = () => { swappedTimer++; };
  await resolvesTo(w, PROOF, "timers swapped after load");
  check(swappedTimer === 0 && timers.pending.length === 1 && timers.cleared.length === 1, "the timers taken at load are used");
  await resolvesTo(run(s.some, page({ timers: null })), PROOF, "no timers");
  await resolvesTo(run(s.some, page({ timers: { setTimeout: () => { throw new Error("x"); }, clearTimeout: () => { throw new Error("y"); } } })), PROOF, "timers that throw");
  await resolvesTo(run(s.some, page({ timers: { setTimeout: () => 7, clearTimeout: () => { throw new Error("y"); } } })), PROOF, "a clear that throws");
  // The Finder interop methods: each its own command, with only the fields the shell reads.
  w = run(s.none, page());
  const d = w.__PILL_DESKTOP__;
  check(Object.isFrozen(d), "the bridge is frozen");
  await d.revealPath("/Users/me/a.pdf");
  await d.openDefault({ toString: () => "/Users/me/b.pdf" });
  await d.stageDragFile({ filename: "a.pdf", stream_url: "http://127.0.0.1:7420/files/stream/ab", bytes_b64: 7, extra: "x", __proto__: { evil: 1 } });
  await d.stageDragFile(null);
  await d.startNativeDrag(Array.from({ length: 20 }, (_, i) => "/p/" + i));
  await d.startNativeDrag("/not/an/array");
  const fc = w.calls.map((c) => [c.cmd, JSON.stringify(c.args)]);
  check(JSON.stringify(fc[0]) === JSON.stringify(["pill_files_reveal", '{"path":"/Users/me/a.pdf"}']), "revealPath: " + JSON.stringify(fc[0]));
  check(JSON.stringify(fc[1]) === JSON.stringify(["pill_files_open_default", '{"path":"/Users/me/b.pdf"}']), "openDefault: a string, always");
  check(JSON.stringify(fc[2]) === JSON.stringify(["pill_files_stage_drag", '{"request":{"filename":"a.pdf","stream_url":"http://127.0.0.1:7420/files/stream/ab"}}']), "stageDragFile: its own string fields alone: " + JSON.stringify(fc[2]));
  check(JSON.stringify(fc[3]) === JSON.stringify(["pill_files_stage_drag", '{"request":{}}']), "stageDragFile(null): nothing");
  const many = w.calls[4] && w.calls[4].args.paths;
  check(w.calls[4] && w.calls[4].cmd === "pill_files_start_drag" && Array.isArray(many) && many.length === 16 && many.every((p) => typeof p === "string"), "startNativeDrag: at most 16 paths");
  check(w.calls[5] && JSON.stringify(w.calls[5].args) === '{"paths":[]}', "startNativeDrag: no array, no paths");
  // No Tauri: nothing, and never a throw; Tauri there only later: found then.
  w = run(s.some, page({ tauri: false }));
  check(w.__pillHere() === s.id, "here without tauri");
  await resolvesTo(w, undefined, "no tauri");
  w.__TAURI_INTERNALS__ = tauri(w);
  await resolvesTo(w, PROOF, "tauri later");
  // A frame, a frame of another origin, another origin: nothing at all.
  none(run(s.some, page({ framed: true })), "framed");
  none(run(s.some, page({ topThrows: true })), "cross-origin top");
  for (const origin of ["http://127.0.0.1:7421", "http://localhost:7420", "https://127.0.0.1:7420", "null", "tauri://localhost"]) {
    none(run(s.some, page({ origin: origin })), origin);
    none(run(s.none, page({ origin: origin })), origin + " (no id)");
  }
  none(run(s.none, page({ framed: true })), "framed (no id)");
  // Without an id: the seed and the bridge, no hooks.
  w = run(s.none, page());
  check(w.store.get("pill.hub") === s.entry && typeof w.__PILL_DESKTOP__ === "object", "no id: seeded, bridge");
  for (const h of hooks) check(!(h in w), "no id: no " + h);
  check(w.calls.length === 0, "no id: no IPC");
  // The companion (the Menu Bar and the shortcut): frozen, and only what the shell reads is sent.
  w = run(s.none, page({ answer: () => Promise.resolve("ok") }));
  const c = w.__PILL_DESKTOP__.companion;
  check(Object.isFrozen(c) && c.version === 1, "companion frozen");
  check(Reflect.set(c, "quit", () => 1) === false, "companion not writable");
  c.setHotkey({ enabled: true, accelerator: "Alt+Space", action: "summon", extra: 1 });
  c.setHotkey({ enabled: "yes", accelerator: null, action: "rm -rf" });
  c.setStatus({ running: -3, waiting: 2.7 });
  c.openMain({ evil: 1 });
  c.openSystemSettings("x; open /");
  c.setTray(1);
  const sent = w.calls.map((x) => x.cmd + " " + JSON.stringify(x.args));
  check(sent[0] === 'pill_companion_set_hotkey {"enabled":true,"accelerator":"Alt+Space","action":"summon"}', "setHotkey: " + sent[0]);
  check(sent[1] === 'pill_companion_set_hotkey {"enabled":false,"accelerator":""}', "setHotkey cleared: " + sent[1]);
  check(sent[2] === 'pill_tray_set_status {"running":0,"waiting":2}', "setStatus: " + sent[2]);
  check(sent[3] === 'pill_tray_open_main {"route":null}', "openMain: " + sent[3]);
  check(sent[4] === 'pill_hotkey_open_permissions {"pane":"accessibility"}', "openSystemSettings: " + sent[4]);
  check(sent[5] === 'pill_companion_set_tray {"enabled":false}', "setTray takes true alone: " + sent[5]);
  // The windows' methods: only the fields the shell reads, a theme it knows, a route or none.
  w = run(s.none, page({ answer: () => Promise.resolve({ label: "pop-1", reused: false }) }));
  const dw = w.__PILL_DESKTOP__;
  const last = () => w.calls[w.calls.length - 1];
  await dw.openWindow({ kind: "thread", targetKey: "thread:t", hash: "#/t/t", title: "T", extra: 1, theme: null });
  check(last().cmd === "pill_window_open" && JSON.stringify(last().args) === JSON.stringify({ req: { kind: "thread", targetKey: "thread:t", hash: "#/t/t", title: "T" } }), "openWindow passes on the fields it knows");
  await dw.openWindow(null);
  check(JSON.stringify(last().args) === JSON.stringify({ req: {} }), "openWindow of nothing");
  await dw.setWindowTheme("neon");
  check(last().cmd === "pill_window_set_theme" && last().args.theme === null, "an unknown theme is the system's");
  await dw.setWindowTheme("light");
  check(last().args.theme === "light" && last().args.ground === null, "light, and no ground from an older page");
  await dw.setWindowTheme("dark", "#1E1E2E");
  check(JSON.stringify(last().args) === JSON.stringify({ theme: "dark", ground: "#1E1E2E" }), "the page's ground");
  for (const bad of ["#1E1E2", "1E1E2E", "#1E1E2E ", "#1E1E2EFF", "#GGGGGG", "red", "", 0x1e1e2e, {}, ["#1E1E2E"], null]) {
    await dw.setWindowTheme("dark", bad);
    check(last().args.theme === "dark" && last().args.ground === null, "no ground: " + JSON.stringify(bad));
    await dw.openWindow({ kind: "ask", ground: bad });
    check(JSON.stringify(last().args) === JSON.stringify({ req: { kind: "ask" } }), "a window opened with no ground: " + JSON.stringify(bad));
  }
  await dw.openWindow({ kind: "ask", ground: "#eff1f5" });
  check(JSON.stringify(last().args) === JSON.stringify({ req: { kind: "ask", ground: "#eff1f5" } }), "a window opened on the page's ground");
  await dw.focusMainWindow("");
  check(last().cmd === "pill_window_focus_main" && last().args.hash === null, "focusMainWindow with no route");
  await dw.focusMainWindow("#/t/x");
  check(last().args.hash === "#/t/x", "focusMainWindow with a route");
  await dw.closeWindow();
  check(last().cmd === "pill_window_close", "closeWindow");
  await dw.listWindows();
  check(last().cmd === "pill_window_list", "listWindows");
  check(typeof dw.onWindowNavigate(null) === "function", "onWindowNavigate without a callback");
  // A window's listeners name it (never Any), and a route told to another window is never taken.
  w = run(s.none, page());
  const handlers = [];
  w.__TAURI_INTERNALS__.transformCallback = (fn) => (handlers.push(fn), handlers.length);
  w.__TAURI_INTERNALS__.metadata = { currentWebview: { label: "pop-3" } };
  const went = [];
  w.__PILL_DESKTOP__.onWindowNavigate((h) => went.push(h));
  const heard = w.calls[w.calls.length - 1];
  check(heard.cmd === "plugin:event|listen" && heard.args.event === "pill://window-navigate", "listens for where to go");
  check(JSON.stringify(heard.args.target) === JSON.stringify({ kind: "WebviewWindow", label: "pop-3" }), "for this window alone, never Any: " + JSON.stringify(heard.args.target));
  handlers[0]({ payload: { hash: "#/t/other", label: "pop-9" } });
  handlers[0]({ payload: { hash: "#/t/mine", label: "pop-3" } });
  handlers[0]({ payload: { hash: "#/t/unlabelled" } });
  handlers[0]({ payload: { hash: "pill://pair/x", label: "pop-3" } });
  check(JSON.stringify(went) === JSON.stringify(["#/t/mine", "#/t/unlabelled"]), "another window's route is ignored: " + JSON.stringify(went));
  w.__PILL_DESKTOP__.onFocusChange(() => {});
  check(JSON.stringify(w.calls[w.calls.length - 1].args.target) === JSON.stringify({ kind: "WebviewWindow", label: "pop-3" }), "every listener names its window");
  // Without Tauri's metadata (an older Tauri): Any, as before.
  w = run(s.none, page());
  w.__TAURI_INTERNALS__.transformCallback = () => 1;
  w.__PILL_DESKTOP__.onWindowNavigate(() => {});
  check(JSON.stringify(w.calls[w.calls.length - 1].args.target) === JSON.stringify({ kind: "Any" }), "no label known: Any");
  // The sign-in catcher: its own fields alone, and only what names a capture is heard.
  w = run(s.none, page({ answer: () => Promise.resolve({ id: "c1", status: "listening", port: 1455 }) }));
  const oc = w.__PILL_DESKTOP__;
  const began = await oc.oauthCaptureStart({ host: "localhost", port: 1455, path: "/auth/callback", state: "s", ttl_ms: null, extra: 1 });
  check(began.id === "c1" && w.calls[0].cmd === "oauth_capture_start" && JSON.stringify(w.calls[0].args) === JSON.stringify({ req: { host: "localhost", port: 1455, path: "/auth/callback", state: "s" } }), "oauthCaptureStart: " + JSON.stringify(w.calls[0]));
  await oc.oauthCaptureStart(null);
  check(JSON.stringify(w.calls[1].args) === JSON.stringify({ req: {} }), "oauthCaptureStart of nothing");
  await oc.oauthCaptureCancel("c1");
  check(w.calls[2].cmd === "oauth_capture_cancel" && JSON.stringify(w.calls[2].args) === JSON.stringify({ id: "c1" }), "oauthCaptureCancel");
  check(typeof oc.onOauthCapture(null) === "function" && w.calls.length === 3, "onOauthCapture without a callback");
  let onCapture = null;
  const ended = [];
  w.__TAURI_INTERNALS__.transformCallback = (fn) => { onCapture = fn; return 1; };
  const stop = oc.onOauthCapture((e) => ended.push(e));
  check(w.calls[3].cmd === "plugin:event|listen" && w.calls[3].args.event === "pill:oauth-capture", "listens for a capture's end");
  onCapture({ payload: null });
  onCapture({ payload: { kind: "caught" } });
  onCapture({ payload: { id: "c1", kind: "caught", query: "code=1&state=s" } });
  check(JSON.stringify(ended) === JSON.stringify([{ id: "c1", kind: "caught", query: "code=1&state=s" }]), "a capture's end: " + JSON.stringify(ended));
  stop();
  onCapture({ payload: { id: "c1", kind: "timeout" } });
  check(ended.length === 1, "nothing after its undo");
  // Whose Pill this is, and changing it: constants, frozen, and only what the shell reads is sent.
  w = run(s.none, page({ answer: () => Promise.resolve({ ok: true }) }));
  check(w.__PILL_DESKTOP__.workspace.mode === "local" && w.__PILL_DESKTOP__.workspace.entry === null, "here");
  w = run(s.connected, page({ answer: () => Promise.resolve({ ok: true }) }));
  let ws = w.__PILL_DESKTOP__.workspace;
  check(Object.isFrozen(ws) && Object.isFrozen(ws.entry) && ws.version === 1 && ws.mode === "connected" && ws.computer === "Maya's Mac" && ws.local === "used" && ws.fault === null, "connected: " + JSON.stringify(ws));
  check(ws.name === 'Studio "Mac"</script>', "a name is a string alone");
  check(ws.entry.device === "dev_1" && !JSON.stringify(ws).includes("abc123"), "the entry, and no token");
  check(JSON.parse(w.store.get("pill.hub")).hubId === "hub_1" && !w.store.get("pill.hub").includes("abc123"), "seeded with the other device's address");
  check(w.store.get("pill.theme") === "light", "the theme, where there is none");
  for (const h of hooks) check(!(h in w), "connected: no " + h);
  const themed = page();
  themed.store.set("pill.theme", "dark");
  check(run(s.connected, themed).store.get("pill.theme") === "dark", "a theme of its own stays");
  await ws.connect({ entry: { url: "wss://a.example/", device: "dev_2", token: "leak", keys: {} }, token: "t0", name: "Studio", local: "unused", theme: "dark", extra: 1 });
  check(w.calls[0].cmd === "pill_workspace_connect" && JSON.stringify(w.calls[0].args) === JSON.stringify({ req: { entry: { url: "wss://a.example/", device: "dev_2" }, token: "t0", local: "unused", name: "Studio", theme: "dark" } }), "connect: " + JSON.stringify(w.calls[0]));
  await ws.disconnect();
  await ws.useThisComputer();
  await ws.retry();
  await ws.rename("Studio");
  check(JSON.stringify(w.calls.slice(1).map((c) => c.cmd)) === JSON.stringify(["pill_workspace_disconnect", "pill_workspace_use_this_computer", "pill_workspace_retry", "pill_workspace_rename"]), "each its own command");
  // The app's own update: each its own command, a channel's name all it is given.
  w = run(s.some, page());
  const up = w.__PILL_DESKTOP__.updater;
  check(Object.isFrozen(up) && up.version === 1, "the updater is frozen");
  await up.getState();
  await up.checkNow({ channel: "redpill", url: "https://evil.example/" });
  await up.checkNow();
  await up.download();
  await up.download({ autoRestart: true, url: "https://evil.example/" });
  await up.download({ autoRestart: "yes" });
  await up.cancel();
  await up.restartToUpdate();
  await up.cancelRestart();
  await up.setChannel("stable");
  check(JSON.stringify(w.calls.map((c) => [c.cmd, c.args])) === JSON.stringify([
    ["pill_updater_get_state", {}], ["pill_updater_check", { channel: "redpill" }], ["pill_updater_check", { channel: null }], ["pill_updater_download", { autoRestart: false }],
    ["pill_updater_download", { autoRestart: true }], ["pill_updater_download", { autoRestart: false }], ["pill_updater_cancel", {}], ["pill_updater_restart", {}],
    ["pill_updater_cancel_restart", {}], ["pill_updater_set_channel", { channel: "stable" }],
  ]), "the updater's commands: " + JSON.stringify(w.calls));
  // The applications menu: there in the AppImage's main window alone, each its own command, no path given.
  for (const other of [s.some, s.none, s.popover, s.connected]) check(!("appimage" in run(other, page()).__PILL_DESKTOP__), "no applications menu elsewhere");
  w = run(s.appimage, page());
  const menu = w.__PILL_DESKTOP__.appimage;
  check(Object.isFrozen(w.__PILL_DESKTOP__) && Object.isFrozen(menu) && menu.version === 1, "the applications menu is frozen");
  await menu.getState();
  await menu.add("/etc/passwd");
  await menu.restart();
  await menu.remove();
  await menu.undoRemove();
  await menu.dismiss("never");
  await menu.dismiss("anything");
  await menu.ackNotice();
  check(JSON.stringify(w.calls.map((c) => [c.cmd, c.args])) === JSON.stringify([
    ["pill_appimage_get_state", {}], ["pill_appimage_add", {}], ["pill_appimage_restart", {}], ["pill_appimage_remove", {}], ["pill_appimage_undo_remove", {}],
    ["pill_appimage_dismiss", { mode: "never" }], ["pill_appimage_dismiss", { mode: "later" }], ["pill_appimage_ack_notice", {}],
  ]), "the applications menu's commands: " + JSON.stringify(w.calls));
  // The hidden view: what each of its commands takes and no more, in Pill's own windows on macOS and Linux.
  check(!("offstage" in run(s.popover, page()).__PILL_DESKTOP__), "no hidden view for the popover");
  w = run(s.main, page());
  check(("offstage" in w.__PILL_DESKTOP__) === s.offstage, "a hidden view where there is one");
  if (s.offstage) {
    const stage = w.__PILL_DESKTOP__.offstage;
    check(Object.isFrozen(stage) && stage.version === 1, "the hidden view is frozen");
    const box = { across: 20, down: 10, x: -1.5, y: 0, w: 20, h: 10 };
    await stage.open({ code: "1", as: "site", text: "<p>", side: 760, timeoutMs: 4000, url: "https://evil.example/" });
    await stage.paint({ sessionId: "s", ...box, timeoutMs: 4000, path: "/etc/passwd" });
    await stage.close({ sessionId: "s", kill: true });
    await stage.close({ kill: "yes" });
    await stage.close();
    await stage.open({ sessionId: "s", code: "1", as: "site", text: "", side: 0, timeoutMs: 1 });
    check(JSON.stringify(w.calls.filter((c) => c.cmd.startsWith("pill_offstage")).map((c) => [c.cmd, c.args.req])) === JSON.stringify([
      ["pill_offstage_open", { sessionId: null, code: "1", as: "site", text: "<p>", side: 760, timeoutMs: 4000 }], ["pill_offstage_paint", { sessionId: "s", ...box, timeoutMs: 4000 }],
      ["pill_offstage_close", { sessionId: "s", kill: true }], ["pill_offstage_close", { sessionId: null, kill: false }], ["pill_offstage_close", { sessionId: null, kill: false }],
      ["pill_offstage_open", { sessionId: "s", code: "1", as: "site", text: "", side: 0, timeoutMs: 1 }],
    ]), "the hidden view's commands: " + JSON.stringify(w.calls));
    // Given nothing, it is the shell that refuses: nothing is thrown on the way.
    for (const given of [undefined, null]) await Promise.all([stage.open(given), stage.paint(given)]);
  }
  // The language: said once the page is read and at each change, one at a time, by the main window's page alone.
  const doc = (lang, readyState) => {
    const o = { lang: lang, readyState: readyState || "complete", ready: null, watch: null, opts: null };
    o.documentElement = { getAttribute: (k) => (k === "lang" ? o.lang : null) };
    o.addEventListener = (e, fn) => { if (e === "DOMContentLoaded") o.ready = fn; };
    o.to = (next) => { o.lang = next; if (o.watch) o.watch(); };
    return o;
  };
  const speaking = (src, d, answer) => {
    const p = page({ answer: answer || (() => Promise.resolve("en")) });
    p.document = d;
    p.MutationObserver = function (fn) { this.observe = (el, opts) => { check(el === d.documentElement, "watches the page itself"); d.watch = fn; d.opts = opts; }; };
    return run(src, p);
  };
  const saidLang = (w) => JSON.stringify(w.calls.filter((c) => c.cmd === "set_app_locale").map((c) => c.args.locale));
  // Read as it loads: the boot guard's language is the first said, never the English it is written in.
  let dl = doc("en", "loading");
  w = speaking(s.main, dl);
  check(w.calls.length === 0 && dl.watch === null, "nothing before the page is read");
  dl.lang = "zh-Hans";
  dl.ready();
  check(saidLang(w) === '["zh-CN"]', "as it is once read: " + saidLang(w));
  check(JSON.stringify(dl.opts) === JSON.stringify({ attributes: true, attributeFilter: ["lang"] }), "its language alone is watched");
  await tick();
  dl.to("zh-Hant");
  await tick();
  dl.to("zh-Hant");
  await tick();
  dl.to("en");
  await tick();
  check(saidLang(w) === '["zh-CN","zh-TW","en"]', "each change, once: " + saidLang(w));
  for (const no of ["fr", "zh-CN", "", null, "constructor", "__proto__"]) { dl.to(no); await tick(); }
  check(w.calls.length === 3, "no other language is said: " + saidLang(w));
  // One not answered yet: the changes meanwhile wait, and only the last is said.
  dl = doc("zh-Hans");
  let answered = null;
  w = speaking(s.main, dl, () => new Promise((r) => { answered = r; }));
  dl.to("en");
  dl.to("zh-Hant");
  check(saidLang(w) === '["zh-CN"]', "one at a time: " + saidLang(w));
  answered("zh-CN");
  await tick();
  check(saidLang(w) === '["zh-CN","zh-TW"]', "then where it is now: " + saidLang(w));
  // Refused, or no Tauri at all: not said over and over, and the next change is said.
  dl = doc("zh-Hans");
  w = speaking(s.main, dl, () => Promise.reject(new Error("not allowed")));
  await tick();
  await tick();
  check(saidLang(w) === '["zh-CN"]', "refused: once");
  dl.to("en");
  await tick();
  check(saidLang(w) === '["zh-CN","en"]', "the next is said after a refusal");
  for (const other of [s.some, s.none, s.popover]) {
    dl = doc("zh-Hans");
    check(speaking(other, dl).calls.length === 0 && dl.watch === null, "no other window says its language");
  }
  dl = doc("zh-Hans", "loading");
  const framedLang = page({ framed: true });
  framedLang.document = dl;
  run(s.main, framedLang);
  check(dl.ready === null, "nor a frame");
  // Placeholders in what the other device says of itself: the script runs, and the way back is there.
  w = run(s.hostile, page());
  ws = w.__PILL_DESKTOP__.workspace;
  check(ws.mode === "connected" && ws.entry.url === s.hostileUrl && ws.name === s.hostileName && typeof ws.disconnect === "function", "a placeholder's name in a value: " + JSON.stringify(ws));
  check(w.__pillTakeDeviceToken() === "abc123" && JSON.parse(w.store.get("pill.hub")).url === s.hostileUrl, "and the token and the address as they are");
  w = run(s.choosing, page());
  ws = w.__PILL_DESKTOP__.workspace;
  check(ws.mode === "choosing" && ws.local === "unused" && ws.entry === null && w.__pillTakeDeviceToken() === null, "choosing");
  check(!w.store.has("pill.hub"), "choosing: no hub is named");
  // launchUrl: the `?launch=` link once, taken off the address; none, nothing.
  w = run(s.none, page());
  check(w.__PILL_DESKTOP__.launchUrl() === null, "no launch link");
  w = run(s.none, page());
  const replaced = [];
  w.location.search = "?launch=pill%3A%2F%2Ft%2Fthr_1";
  w.location.pathname = "/";
  w.location.hash = "";
  w.history = { state: null, replaceState: (st, t, u) => replaced.push(u) };
  check(w.__PILL_DESKTOP__.launchUrl() === "pill://t/thr_1", "the tapped link");
  check(JSON.stringify(replaced) === JSON.stringify(["/"]), "taken off the address: " + JSON.stringify(replaced));
  check(Object.isFrozen(dw), "the bridge is frozen");
  // What opens outside goes by the shell's command, with no press to show for it, and the rest stays the web view's.
  {
    const opener = (o) => {
      const p = page(o);
      p.location.href = ORIGIN + "/#/t/a";
      p.opened = [];
      p.heard = [];
      p.open = function () { p.opened.push([...arguments]); return "a window"; };
      p.addEventListener = (type, fn) => { if (type === "click") p.heard.push(fn); };
      return run(s.none, p);
    };
    const sent = (p) => JSON.stringify(p.calls.map((c) => [c.cmd, c.args]));
    const out = (...urls) => JSON.stringify(urls.map((url) => ["pill_open_outside", { url: url }]));
    w = opener();
    for (const url of ["https://accounts.example.com/auth?a=1#b", "http://example.com/", "mailto:someone@example.com"]) check(w.open(url, "_blank", "noopener,noreferrer") === null, "no window is given: " + url);
    check(w.open(new URL("https://example.com/x")) === null, "an address as an object");
    check(w.open("https://example.com/y", "_BLANK") === null, "a new window however it is written");
    check(sent(w) === out("https://accounts.example.com/auth?a=1#b", "http://example.com/", "mailto:someone@example.com", "https://example.com/x", "https://example.com/y") && w.opened.length === 0, "window.open goes outside: " + sent(w));
    w = opener();
    const stay = [[ORIGIN + "/?popout=1#/t/a", "_blank"], ["/files/x"], ["#/inbox"], [], [""], ["about:blank"], ["javascript:1"], ["ssh://example.com"], ["blob:" + ORIGIN + "/a"], ["https://example.com/", "aframe"], ["https://example.com/", "a_blank"], ["https://"]];
    for (const args of stay) check(w.open(...args) === "a window", "the web view's: " + args);
    check(w.calls.length === 0 && JSON.stringify(w.opened) === JSON.stringify(stay), "each as it was asked for: " + JSON.stringify(w.opened));
    // Refused by the shell, or no shell to ask: the web view is asked, once.
    for (const o of [{ answer: () => Promise.reject(new Error("not allowed")) }, { tauri: false }]) {
      w = opener(o);
      check(w.open("https://example.com/") === null, "still no window");
      await tick();
      check(JSON.stringify(w.opened) === JSON.stringify([["https://example.com/", "_blank", "noopener,noreferrer"]]), "asked of the web view: " + JSON.stringify(w.opened));
    }
    // A press on a link: the page's own handlers first, then this.
    const link = (href, more) => Object.assign({ localName: "a", href: href, target: "", hasAttribute(n) { return n === "download" && this.download !== undefined; } }, more);
    const press = (p, a, more) => {
      const e = Object.assign({ button: 0, defaultPrevented: false, composedPath: () => [{ localName: "span" }, a, {}, p], preventDefault() { this.defaultPrevented = true; } }, more);
      for (const fn of p.heard) fn(e);
      return e.defaultPrevented;
    };
    w = opener();
    check(w.heard.length === 1, "one listener");
    check(press(w, link("https://example.com/a", { target: "_blank" })) && press(w, link("mailto:someone@example.com")) && press(w, link("https://example.com/b#c", { target: "_top", isContentEditable: false })), "links off the hub are taken");
    check(sent(w) === out("https://example.com/a", "mailto:someone@example.com", "https://example.com/b#c"), "and go outside: " + sent(w));
    w = opener();
    for (const [what, a, more] of [
      ["the app's own", link(ORIGIN + "/#/inbox")],
      ["a file saved", link("https://example.com/a", { download: "" })],
      ["one for a frame", link("https://example.com/a", { target: "aframe" })],
      ["a drawing's link", link({ baseVal: "https://example.com/a" })],
      ["no address", link("")],
      ["one in text being written", link("https://example.com/a", { isContentEditable: true })],
      ["a script", link("javascript:1")],
      ["another button", link("https://example.com/a"), { button: 1 }],
      ["no link", { localName: "button" }],
    ]) check(press(w, a, more) === false, what + " is left alone");
    press(w, link("https://example.com/a"), { defaultPrevented: true });
    check(w.calls.length === 0 && w.opened.length === 0, "none is sent: " + sent(w));
    for (const o of [{ framed: true }, { origin: "https://evil.example" }]) {
      w = opener(o);
      check(w.heard.length === 0 && w.open("https://example.com/") === "a window" && w.calls.length === 0, "never in a frame, nor elsewhere");
    }
  }
  console.log(failed === 0 ? "all passed (" + passed + " checks)" : failed + " failed, " + passed + " passed");
  process.exitCode = failed === 0 ? 0 : 1;
})().catch((e) => { console.log("FAIL " + (e && e.stack)); process.exitCode = 1; });
"##;
}
