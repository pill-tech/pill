// The boot loader's guard (`public/boot-guard.js`, itm_01MACRDDR8JYGK0AKM3ZZND03Z): before `main.tsx` runs, a module of
// the app's own origin that throws as it is evaluated (the 41e008b8 OTA's `TypeError: Ohe is not a function`), or the
// app's script or a chunk that would not load, never leaves "Connecting…" up for good: the page loads again once, then
// says "Pill couldn't start" with a Reload, as `bootFailed` does (the same key, the same markup). What is not the app's
// is no reason (Review 1 P2-1): a script of another origin (an extension's, a refused injection, "Script error."), a
// picture, a font, a stylesheet, or a rejection. Once `main.tsx` takes over the guard is off. Run with a page of the
// test's own, at https://app.pill.link and at the iOS app's capacitor://localhost; `index.html` loads it, never inline
// (script-src 'self'), before the app's module.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const here = dirname(fileURLToPath(import.meta.url));
const GUARD = readFileSync(resolve(here, "../public/boot-guard.js"), "utf8");
const INDEX = readFileSync(resolve(here, "../index.html"), "utf8");
const MAIN = readFileSync(resolve(here, "../src/main.tsx"), "utf8");

/** An element as far as the guard draws one. */
function element(tag) {
  const listeners = {};
  return {
    tagName: tag.toUpperCase(),
    className: "",
    textContent: "",
    attrs: {},
    children: [],
    setAttribute(k, v) {
      this.attrs[k] = v;
    },
    append(...kids) {
      this.children.push(...kids);
    },
    replaceChildren(...kids) {
      this.children = kids;
    },
    addEventListener(type, fn) {
      listeners[type] = fn;
    },
    click() {
      listeners.click?.();
    },
  };
}

/** A page with the static boot loader up, and the guard run in it. */
function page({ lastReload = null, storage = true, parsed = true, at = "https://app.pill.link/threads/1" } = {}) {
  const listeners = [];
  const store = new Map(lastReload === null ? [] : [["pill.boot-reload", String(lastReload)]]);
  const root = element("div");
  root.children = [Object.assign(element("div"), { className: "boot" })];
  const p = { reloads: 0, errors: [], root, store, parsed };
  const ready = [];
  const window = {
    addEventListener: (type, fn, capture) => listeners.push({ type, fn, capture: !!capture }),
    removeEventListener: (type, fn, capture) => {
      const at = listeners.findIndex((l) => l.type === type && l.fn === fn && l.capture === !!capture);
      if (at >= 0) listeners.splice(at, 1);
    },
  };
  const ctx = {
    window,
    document: { getElementById: (id) => (id === "root" && p.parsed ? root : null), createElement: element, addEventListener: (type, fn) => type === "DOMContentLoaded" && ready.push(fn) },
    location: { href: at, protocol: new URL(at).protocol, host: new URL(at).host, reload: () => p.reloads++ },
    sessionStorage: storage
      ? { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)) }
      : {
          getItem() {
            throw new Error("denied");
          },
        },
    console: { error: (...a) => p.errors.push(a) },
    Date,
    URL,
    Number,
    String,
    Error,
  };
  vm.runInNewContext(GUARD, ctx);
  p.window = window;
  p.fire = (type, event) => {
    for (const l of listeners.filter((l) => l.type === type)) l.fn(event);
  };
  /** The rest of the page is read: its body, and the app's root in it. */
  p.read = () => {
    p.parsed = true;
    for (const fn of ready.splice(0)) fn();
  };
  p.listening = () => listeners.length;
  p.failedShown = () => {
    const boot = root.children[0];
    return boot?.className === "boot now failed" && boot.attrs.role === "alert" && boot.children[0]?.textContent === "Pill couldn't start" && boot.children[1]?.textContent === "Reload";
  };
  return p;
}

const ORIGIN = "https://app.pill.link";
/** The OTA's failure: a chunk of this origin that throws as it is evaluated. */
const thrown = { message: "Uncaught TypeError: Ohe is not a function", filename: `${ORIGIN}/assets/VoiceButton-BaDuwX8H.js`, error: new TypeError("Ohe is not a function") };

test("a module that throws as it is evaluated: the page loads again, once", () => {
  const p = page();
  assert.equal(p.listening(), 1, "errors only: no rejection listener");
  p.fire("error", { target: p.window, ...thrown });
  assert.equal(p.reloads, 1);
  assert.ok(Date.now() - Number(p.store.get("pill.boot-reload")) < 5_000, "the reload is kept as bootFailed keeps it");
  assert.equal(p.errors.length, 1);
  assert.equal(p.listening(), 0, "said once");
});

test("failing again within a minute: Pill couldn't start, with a Reload, never Connecting… for good", () => {
  const p = page({ lastReload: Date.now() - 5_000 });
  p.fire("error", { target: p.window, ...thrown });
  assert.equal(p.reloads, 0);
  assert.ok(p.failedShown());
  p.root.children[0].children[1].click();
  assert.equal(p.reloads, 1, "Reload loads the page again");
});

test("a page with no session storage says so at once, with no reload in a loop", () => {
  const p = page({ storage: false });
  p.fire("error", { target: p.window, ...thrown });
  assert.equal(p.reloads, 0);
  assert.ok(p.failedShown());
});

test("failing before the body is read (the guard runs in the head): said once it is, unless the app started after all", () => {
  const preload = { target: { tagName: "LINK", rel: "modulepreload", href: "/assets/VoiceButton-abc.js" } };
  for (const at of [{ lastReload: Date.now() - 5_000 }, { storage: false }]) {
    const p = page({ parsed: false, ...at });
    p.fire("error", preload);
    assert.equal(p.reloads, 0);
    assert.equal(p.failedShown(), false, "no root to say it in yet");
    p.read();
    assert.ok(p.failedShown(), "not Connecting… for good");
    p.root.children[0].children[1].click();
    assert.equal(p.reloads, 1, "Reload loads the page again");
  }
  const first = page({ parsed: false });
  first.fire("error", preload);
  assert.equal(first.reloads, 1, "a first failure loads the page again at once");
  const started = page({ parsed: false, lastReload: Date.now() - 5_000 });
  started.fire("error", preload);
  started.window.__pillBootGuard.off();
  started.read();
  assert.equal(started.failedShown(), false, "main.tsx ran: the page is its own");
});

test("the app's script or a module preload that would not load counts; a picture, a font or a stylesheet does not", () => {
  for (const target of [
    { tagName: "IMG", src: "/favicon-32x32.png" },
    { tagName: "LINK", rel: "preload", href: "/fonts/InstrumentSans-latin.woff2" },
    { tagName: "LINK", rel: "stylesheet", href: "/assets/x.css" },
  ]) {
    const p = page();
    p.fire("error", { target });
    assert.equal(p.reloads, 0, `${target.tagName} ${target.rel ?? ""}`);
    assert.equal(p.listening(), 1);
  }
  for (const target of [
    { tagName: "SCRIPT", src: `${ORIGIN}/assets/index-abc.js` },
    { tagName: "LINK", rel: "modulepreload", href: "/assets/VoiceButton-abc.js" },
  ]) {
    const p = page();
    p.fire("error", { target });
    assert.equal(p.reloads, 1, target.tagName);
  }
});

test("what is not the app's is no reason: another origin's error or script, Script error., a rejection", () => {
  const others = [
    ["an error thrown by another origin's script", "error", { target: null, message: "Uncaught TypeError: x", filename: "chrome-extension://abc/content.js", error: new TypeError("x") }],
    ["an error thrown by a page script of another origin", "error", { target: null, message: "Uncaught Error: y", filename: "https://cdn.example.com/lib.js", error: new Error("y") }],
    ["a cross-origin Script error. with no error", "error", { target: null, message: "Script error.", filename: "", error: null }],
    ["another origin's <script> that would not load", "error", { target: { tagName: "SCRIPT", src: "https://evil.example.com/x.js" } }],
    ["another origin's module preload that would not load", "error", { target: { tagName: "LINK", rel: "modulepreload", href: "https://cdn.example.com/m.js" } }],
    ["a <script> with no address", "error", { target: { tagName: "SCRIPT", src: "" } }],
    ["a rejection with nothing to catch it", "unhandledrejection", { reason: new Error("import failed") }],
  ];
  for (const [what, type, event] of others) {
    const p = page();
    p.fire(type, { ...event, target: event.target === null ? p.window : event.target });
    assert.equal(p.reloads, 0, what);
    assert.equal(p.errors.length, 0, what);
    assert.equal(p.listening(), 1, `${what}: still watching`);
  }
});

test("the app's own: an error with no file named but its error kept (WebKit) still counts", () => {
  const p = page();
  p.fire("error", { target: p.window, message: "TypeError: Ohe is not a function", filename: "", error: new TypeError("Ohe is not a function") });
  assert.equal(p.reloads, 1);
});

test("the iOS app's own origin (capacitor://localhost) is the app's: its chunk and its error count, another's does not", () => {
  const at = "capacitor://localhost/";
  const own = [
    { target: null, message: "Uncaught TypeError: Ohe is not a function", filename: "capacitor://localhost/assets/VoiceButton-BaDuwX8H.js", error: new TypeError("Ohe is not a function") },
    { target: { tagName: "SCRIPT", src: "capacitor://localhost/assets/index-abc.js" } },
    { target: { tagName: "LINK", rel: "modulepreload", href: "/assets/VoiceButton-abc.js" } },
  ];
  for (const event of own) {
    const p = page({ at });
    p.fire("error", { ...event, target: event.target ?? p.window });
    assert.equal(p.reloads, 1, JSON.stringify(event.target ?? event.filename));
  }
  const p = page({ at });
  p.fire("error", { target: p.window, message: "Uncaught Error", filename: "https://localhost/x.js", error: new Error("x") });
  assert.equal(p.reloads, 0, "the Android app's origin is not the iOS app's");
});

test("once main.tsx takes over, the guard is off: its failures are bootFailed's", () => {
  const p = page();
  p.window.__pillBootGuard.off();
  assert.equal(p.listening(), 0);
  p.fire("error", { target: p.window, ...thrown });
  p.fire("unhandledrejection", { reason: new Error("later") });
  assert.equal(p.reloads, 0);
  assert.equal(p.root.children[0].className, "boot");
});

test("index.html loads the guard from its own origin before the app's module, never inline", () => {
  const guard = INDEX.indexOf('<script src="/boot-guard.js"></script>');
  const app = INDEX.indexOf('<script type="module" src="/src/main.tsx"></script>');
  assert.ok(guard > 0 && app > guard, "the guard runs first");
  assert.ok(guard > INDEX.indexOf('name="theme-color"') && guard < INDEX.indexOf("<style") && guard < INDEX.indexOf("</head>"), "in the head: from the body, a frame was painted before the member's look was on it");
  assert.doesNotMatch(INDEX, /<script\b(?![^>]*(?<![\w-])src\s*=)[^>]*>/i, "no inline script (script-src 'self')");
});

test("main.tsx turns the guard off once it runs, before main", () => {
  const off = MAIN.indexOf("__pillBootGuard?.off()");
  const start = MAIN.lastIndexOf("void main().catch(bootFailed);");
  assert.ok(off > 0 && start > off);
});

/** The look the guard gives the root from what is kept, before the app runs. */
function look(kept) {
  const attrs = {};
  const root = { setAttribute: (k, v) => void (attrs[k] = v), style: { setProperty: (k, v) => void (attrs[k] = v) } };
  const store = new Map(Object.entries(kept));
  const window = { addEventListener() {}, removeEventListener() {}, matchMedia: () => ({ matches: false }) };
  const document = { documentElement: root, head: { append() {} }, createElement: element, querySelector: () => null, getElementById: () => null, addEventListener() {} };
  vm.runInNewContext(GUARD, { window, document, location: { search: "", href: ORIGIN }, localStorage: { getItem: (k) => store.get(k) ?? null }, URLSearchParams, URL, console });
  return attrs;
}

test("the look kept is drawn before the app, but never on a hub known not to offer the choices", () => {
  const boot = JSON.stringify({ v: 1, attrs: { "data-u-theme": "nord" }, vars: { "--u-scale": "1.25" } });
  assert.deepEqual(look({ "pill.appearance.boot": boot }), { "data-mode": "ink", "data-u-theme": "nord", "--u-scale": "1.25" });
  assert.deepEqual(look({ "pill.appearance.boot": boot, "pill.appearance.off": "1", "pill.theme": "light" }), { "data-mode": "paper" });
});
