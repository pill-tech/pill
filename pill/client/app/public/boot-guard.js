// The page's look before anything is painted (wiki design/appearance-and-theming): the mode this device keeps, and the
// Appearance choices as the app last drew them (`pill.appearance.boot`, written by src/appearance/apply.ts), so a
// reload or a window popped out opens in the member's own palette, size and typeface, never in Pill Default first. Here,
// not in the app, as this script stands in the head and holds the parser: there is no body to paint until it has run. The app draws the same again as it
// starts. What is kept is read as untrusted: a name or a value of any other shape is left out, a snapshot that does not
// read is no snapshot, and nothing here can keep the app from starting.
(function () {
  try {
    var root = document.documentElement;
    if (!root || typeof root.setAttribute !== "function") return;
    // As src/theme.ts and src/themeChoice.ts resolve it.
    var asked = new URLSearchParams(location.search).get("mode");
    var kept = localStorage.getItem("pill.theme");
    var light = kept === "light" || (kept === "system" && window.matchMedia("(prefers-color-scheme: light)").matches);
    var mode = asked === "paper" || asked === "ink" ? asked : light ? "paper" : "ink";
    root.setAttribute("data-mode", mode);

    // None on a hub known not to offer the choices (src/appearance/store.ts `OFF_KEY`): the page is at its defaults there,
    // whatever another window's write left behind.
    var text = localStorage.getItem("pill.appearance.off") === null ? localStorage.getItem("pill.appearance.boot") : null;
    var boot = text ? JSON.parse(text) : null;
    var ground = mode === "paper" ? "#f4f4f1" : "#121311";
    if (boot && boot.v === 1) {
      var each = function (o, f) {
        if (o && typeof o === "object") for (var k in o) if (Object.prototype.hasOwnProperty.call(o, k) && typeof o[k] === "string") f(k, o[k]);
      };
      each(boot.attrs, function (k, v) {
        if (/^data-u-(look|theme|accent|font|font-read|font-code|sized|density|width|motion)$/.test(k) && /^[a-z0-9_-]{0,32}$/.test(v)) root.setAttribute(k, v);
      });
      each(boot.vars, function (k, v) {
        if (/^--u-(read-|mono-)?scale$/.test(k) && /^[01](\.\d{1,2})?$/.test(v)) root.style.setProperty(k, v);
      });
      if (boot.look) {
        // The same sheet as src/appearance/sheet.ts writes: its selectors, and the values it may hold.
        var at = 'html[data-u-look][data-u-look]';
        var where = {
          dark: at + ':not([data-mode="paper"]),' + at + ' .pd[data-mode="ink"]',
          light: at + '[data-mode="paper"],' + at + ' .pd[data-mode="paper"]',
        };
        var css = "";
        ["dark", "light"].forEach(function (shade) {
          var said = [];
          each(boot.look[shade], function (k, v) {
            if (/^--(u-[a-z0-9-]+|u\d|a\d{1,2})$/.test(k) && (/^#[0-9a-f]{6}$/i.test(v) || /^rgb\(\d{1,3} \d{1,3} \d{1,3} \/ [\d.]{1,5}\)$/.test(v) || /^\d{1,3}%$/.test(v))) said.push(k + ":" + v);
          });
          css += where[shade] + "{" + said.join(";") + "}";
        });
        var sheet = document.createElement("style");
        sheet.id = "pill-appearance";
        sheet.textContent = css;
        document.head.append(sheet);
        var own = (boot.look[mode === "paper" ? "light" : "dark"] || {})["--u-ground"];
        if (/^#[0-9a-f]{6}$/i.test(own)) ground = own;
      }
      // The interface's typeface asked for now, not once a word is styled in it: a reload then never swaps faces.
      var files = { inter: "Inter-latin", atkinson: "AtkinsonHyperlegibleNext-latin" };
      var face = (boot.attrs || {})["data-u-font"];
      if (typeof face === "string" && Object.prototype.hasOwnProperty.call(files, face)) {
        var link = document.createElement("link");
        link.rel = "preload";
        link.as = "font";
        link.type = "font/woff2";
        link.crossOrigin = "anonymous";
        link.href = "/fonts/" + files[face] + ".woff2";
        document.head.append(link);
      }
    }
    var meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.setAttribute("content", ground);
  } catch (e) {
    /* no storage, or a page of another kind: the app draws its own as it starts */
  }
})();

// The boot loader's guard (itm_01MACRDDR8JYGK0AKM3ZZND03Z): a classic script `index.html` runs before the app's module,
// never inline (the page's Content-Security-Policy allows `script-src 'self'` alone). Until `main.tsx` has run (its
// module and every module it imports evaluated, which then calls `__pillBootGuard.off()`), a failure of the app's own
// that would leave the static "Connecting…" up for good (a module of this origin that throws as it is evaluated, or the
// app's script or a chunk of this origin that would not load) does what `main.tsx`'s `bootFailed` does: the page loads
// again, once, from what is kept; a second failure within a minute says "Pill couldn't start", with a Reload. The same
// markup and key (`pill.boot-reload`) as `bootFailed`, so the two never loop each other.
//
// Only the app's own failures count. A script of another origin (a browser extension's, one injected and refused by
// the policy, a cross-origin "Script error."), a picture, a font or a stylesheet is no reason. Nor is a rejection with
// nothing to catch it: the app's module graph runs in one task (no top-level await), so one it makes is reported only
// after `main.tsx` has turned this guard off; before, a rejection is never the app's boot failing.
(function () {
  var KEY = "pill.boot-reload";
  var on = true;
  var running = false;

  function off() {
    if (!on) return;
    on = false;
    window.removeEventListener("error", onError, true);
  }

  /**
   * Whether `url` is this page's own origin. By scheme and host, not `URL.origin`: a custom scheme (the iOS app's
   * `capacitor://localhost`) has an opaque origin ("null") by the URL standard, while its scheme and host still match.
   */
  function ours(url) {
    if (!url) return false;
    try {
      var u = new URL(String(url), location.href);
      return u.protocol === location.protocol && u.host === location.host;
    } catch (e) {
      return false;
    }
  }

  function failed(why) {
    if (!on) return;
    off();
    try {
      console.error("Pill could not start", why);
    } catch (e) {
      /* no console */
    }
    try {
      var last = Number(sessionStorage.getItem(KEY) || 0);
      if (Date.now() - last >= 60000) {
        sessionStorage.setItem(KEY, String(Date.now()));
        location.reload();
        return;
      }
    } catch (e) {
      /* no session storage: said below, with no reload in a loop */
    }
    if (document.getElementById("root")) say();
    // This script runs in the head, so a failure may come before the page's body is read: said once it is. By then the
    // app may have started after all (a preload that failed, fetched again): the page is its own then.
    else
      document.addEventListener("DOMContentLoaded", function () {
        if (!running) say();
      });
  }

  function say() {
    var root = document.getElementById("root");
    if (!root) return;
    var boot = document.createElement("div");
    boot.className = "boot now failed";
    boot.setAttribute("role", "alert");
    var words = document.createElement("b");
    words.textContent = "Pill couldn't start";
    var again = document.createElement("button");
    again.type = "button";
    again.textContent = "Reload";
    again.addEventListener("click", function () {
      location.reload();
    });
    boot.append(words, again);
    root.replaceChildren(boot);
  }

  // A script that would not load (its element's `error`, seen as it is captured), or an error thrown (the window's own).
  function onError(event) {
    if (!event) return;
    var target = event.target;
    if (target && target !== window && target.tagName) {
      var tag = String(target.tagName).toUpperCase();
      var preload = tag === "LINK" && /(^|\s)modulepreload(\s|$)/i.test(String(target.rel || ""));
      if (tag !== "SCRIPT" && !preload) return;
      var src = tag === "SCRIPT" ? target.src : target.href;
      if (!ours(src)) return;
      failed(new Error("the app's script would not load: " + src));
      return;
    }
    // Thrown by a script of another origin: its file names it, or the browser hides it as "Script error." with no error.
    // A file left empty with an error kept (WebKit may leave it empty) is the app's.
    if (event.filename && !ours(event.filename)) return;
    if (!event.error && event.message === "Script error.") return;
    failed(event.error || new Error(event.message || "the app would not run"));
  }

  window.addEventListener("error", onError, true);
  window.__pillBootGuard = {
    off: function () {
      running = true;
      off();
    },
  };
})();
