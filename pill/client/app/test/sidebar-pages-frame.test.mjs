// Sidebar Pages (S3): the bootstrap inside a Page's frame, run as the frame runs it (its serialized source, in a
// context of its own). It removes its own script, freezes `window.pill` before the Page runs, says one `hello` with
// the token and a port on the app's window, then speaks and hears only over that port; nothing a Page puts on
// `Object.prototype` sees the token or stops a message. It applies pushed tokens live, tells unsaved input (with the
// Page's own say), errors and console lines, and picks one element only when the app asks. Run twice: from the
// TypeScript as the tests compile it, and from a minified production build, so serializing by `toString` survives
// the bundler.

import { test } from "node:test";
import assert from "node:assert/strict";
import vm from "node:vm";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { load } from "./ts.mjs";
import { Doc, El, Target, FakeEvent, flush } from "./sidebar-pages-dom.mjs";
import { FakeChannel, FakePort } from "./sidebar-pages-port.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const TOKEN = "5a".repeat(16);
const cfg = { token: TOKEN, kit: 1, mode: "dark", frame: "desk", pointer: "fine", scrollY: 240 };

/**
 * A `StorageEvent` as Chromium's checks its init: a `storageArea` that is not a real `Storage` throws, so the bootstrap
 * must leave it out and set it on the event after.
 */
class FakeStorageEvent extends FakeEvent {
  constructor(type, init) {
    if (init && init.storageArea !== undefined && init.storageArea !== null) throw new TypeError("Failed to construct 'StorageEvent': member storageArea is not of type Storage.");
    super(type);
    this.key = init?.key ?? null;
    this.oldValue = init?.oldValue ?? null;
    this.newValue = init?.newValue ?? null;
    this.url = init?.url ?? "";
  }
  get storageArea() {
    return null;
  }
}

/**
 * A `MessageEvent` with `data` and `target` as accessors on its prototype, as a browser's are. One per frame, as each
 * browser frame has its own prototype: a trap set in one frame never reaches another's.
 */
const ownMessageEvent = () =>
  class MessageEvent {
    constructor(data, target) {
      this.d = data;
      this.t = target;
    }
    get data() {
      return this.d;
    }
    get target() {
      return this.t;
    }
  };

/** A frame's world: its window (the global), its document, its parent (the app) that records what it is sent. */
function frameWorld() {
  const doc = new Doc();
  const script = doc.createElement("script");
  doc.documentElement.append(script);
  doc.currentScript = script;
  const windowPosts = [];
  const parent = { postMessage: (m, o, transfer) => windowPosts.push({ m: structuredClone(m), o, transfer }) };
  const lines = [];
  const con = { error: (...a) => lines.push(["error", a]), warn: (...a) => lines.push(["warn", a]), log: (...a) => lines.push(["log", a]) };
  const events = new Target();
  const defined = new Map();
  const scrolled = [];
  const g = {
    document: doc,
    parent,
    console: con,
    scrollY: 0,
    innerWidth: 390,
    innerHeight: 800,
    devicePixelRatio: 2,
    scrollTo: (x, y) => scrolled.push([x, y]),
    requestAnimationFrame: (f) => (setTimeout(f, 0), 1),
    cancelAnimationFrame: () => {},
    CSS: { escape: (s) => s },
    Element: El,
    HTMLElement: class {},
    customElements: { get: (n) => defined.get(n), define: (n, c) => defined.set(n, c) },
    MessageChannel: FakeChannel,
    MessagePort: FakePort,
    addEventListener: (t, f, o) => events.addEventListener(t, f, o),
    removeEventListener: (t, f) => events.removeEventListener(t, f),
    dispatchEvent: (e) => events.dispatchEvent(e),
    setTimeout,
    clearTimeout,
    DOMException,
    StorageEvent: FakeStorageEvent,
    Event: FakeEvent,
    structuredClone,
  };
  const ctx = vm.createContext(g);
  vm.runInContext("window = globalThis;", ctx);
  const fire = (type, init) => events.dispatchEvent(new FakeEvent(type, init));
  return { ctx, doc, script, windowPosts, lines, events, defined, scrolled, fire, parent };
}

async function suite(label, frameScript) {
  const boot = (c = cfg, before) => {
    const w = frameWorld();
    if (before) before(w);
    vm.runInContext(frameScript(c), w.ctx);
    const pill = vm.runInContext("window.pill", w.ctx);
    // The app's end, from the hello. What the frame sends over the channel is kept as it is sent; what the app
    // sends reaches the frame's handler at once.
    const hello = w.windowPosts[0];
    const appPort = hello?.transfer?.[0];
    const framePort = appPort?.other;
    const posted = [];
    if (framePort) framePort.sent = { push: (d) => posted.push({ m: d }) };
    // Heard in a task of the frame's own (never inside the port's dispatch): settled once a timer after it has run.
    const fromApp = (data) => (framePort.onmessage({ data: structuredClone(data) }), flush());
    return { ...w, pill, hello, appPort, framePort, posted, fromApp };
  };

  test(`${label}: the bootstrap removes its own script, says one hello with a port, and freezes window.pill before the page runs`, () => {
    const w = boot();
    assert.equal(w.script.parentElement, null, "the token is in its text: the script is taken out");
    assert.equal(w.windowPosts.length, 1, "one message on the app's window, ever");
    assert.deepEqual(w.hello.m, { pill: TOKEN, t: "hello", kit: 1 });
    assert.equal(w.hello.o, "*");
    assert.equal(w.hello.transfer.length, 1);
    assert.ok(w.appPort instanceof FakePort, "the app is handed one end of a channel");
    assert.ok(w.pill);
    for (const part of [w.pill, w.pill.data, w.pill.files, w.pill.actions, w.pill.store, w.pill.auth, w.pill.contract, w.pill.export, w.pill.clipboard, w.pill.route, w.pill.charts, w.pill.ui, w.pill.icons]) assert.ok(Object.isFrozen(part));
    // node:vm's global does not enforce a non-writable global on assignment as a browser window does, so the
    // descriptor itself is what is checked here.
    const desc = vm.runInContext('Object.getOwnPropertyDescriptor(window, "pill")', w.ctx);
    assert.equal(desc.writable, false);
    assert.equal(desc.configurable, false);
    assert.equal(desc.value, w.pill);
    assert.throws(() => vm.runInContext('"use strict"; window.pill.call = () => 1', w.ctx));
    assert.equal(vm.runInContext("window.pill", w.ctx), w.pill);
    assert.equal(w.pill.kit, 1);
    assert.equal(w.pill.icons.length, 81, "the 27 a View's row may wear, and kit 3's 54");
    assert.ok(w.defined.has("pill-icon"), "<pill-icon> is defined");
    for (const fn of ["ready", "dirty", "saved", "call", "open", "menu", "confirm", "select", "toast"]) assert.equal(typeof w.pill[fn], "function", fn);
    for (const [ns, fns] of Object.entries({ data: ["list", "subscribe"], files: ["list", "read", "pick"], actions: ["cached", "run", "subscribe"], store: ["get", "set", "delete", "subscribe"], export: ["csv"], clipboard: ["write"], route: ["get", "set", "subscribe"], charts: ["bar", "stackedBar", "line", "sparkline", "render", "readout", "format"], ui: ["virtualTable", "kanban", "num"] }))
      for (const fn of fns) assert.equal(typeof w.pill[ns][fn], "function", `pill.${ns}.${fn}`);
    for (const internal of ["drawCanvas", "layout", "check"]) assert.equal(w.pill.charts[internal], undefined, `pill.charts.${internal} is not the Page's`);
  });

  test(`${label}: the script is strict, holds the token once, and nothing in it can end or comment out its <script>`, () => {
    const src = frameScript(cfg);
    assert.ok(src.startsWith('"use strict";'), "strict from its first statement");
    assert.equal(src.split(TOKEN).length - 1, 1, "the token is written once");
    assert.ok(!/<\/script/i.test(src), "no </script");
    assert.ok(!src.includes("<!--"), "no <!--");
    assert.ok(!/<script/i.test(src), "no <script either (the HTML parser's escaped states)");
  });

  test(`${label}: Object.prototype setters a page puts on any key never see the token, never stop a message, and leaving is still said`, async () => {
    const w = boot();
    vm.runInContext(
      `globalThis.__seen = [];
       for (const k of ["pill", "t", "id", "m", "a", "dirty", "y", "selector", "kind", "message", "level", "on", "code", "get", "set", "value", "writable", "enumerable"])
         Object.defineProperty(Object.prototype, k, { __proto__: null, configurable: true, set(v) { globalThis.__seen.push([k, this]); throw new Error("hostile setter " + k); } });
       const was = Object.assign;
       Object.assign = (t, ...s) => (globalThis.__seen.push(["assign", t]), was(t, ...s));`,
      w.ctx,
    );
    w.pill.call("thread.list", {});
    w.pill.ready();
    w.pill.dirty(true);
    w.pill.saved();
    w.pill.data.subscribe("items", {}, () => {})();
    vm.runInContext('console.warn("hi")', w.ctx);
    await w.fromApp({ t: "pick", on: true });
    const td = w.doc.createElement("td");
    w.doc.body.append(td);
    w.events.dispatchEvent(new FakeEvent("click", { target: td }));
    w.fire("pagehide", {});
    w.fire("beforeunload", {});
    const seen = vm.runInContext("globalThis.__seen.length", w.ctx);
    assert.equal(seen, 0, "no setter or replaced Object.assign ran for any message");
    assert.deepEqual(
      w.posted.map((x) => x.m.t),
      ["call", "ready", "dirty", "dirty", "sub", "unsub", "console", "picked", "leave", "leave"],
      "every message still went out",
    );
    assert.ok(!JSON.stringify(w.posted).includes(TOKEN), "no message after the hello carries the token");
    assert.equal(w.windowPosts.length, 1, "and nothing more went to the app's window");
  });

  test(`${label}: accessors a page puts on get, set and value do not break a refused call`, async () => {
    const w = boot();
    vm.runInContext(
      `for (const k of ["get", "set", "value", "writable", "code"])
         Object.defineProperty(Object.prototype, k, { __proto__: null, configurable: true, get() { return () => 1; }, set(v) { throw new Error("hostile " + k); } });`,
      w.ctx,
    );
    const q = w.pill.store.get("k");
    // Its handler held before the reply: what the app says is heard a task later.
    const refused = assert.rejects(q, (e) => e.code === "SIGHT_REFUSED" && e.message === "no");
    await w.fromApp({ t: "reply", id: 1, ok: false, error: { code: "SIGHT_REFUSED", message: "no" } });
    await refused;
  });

  test(`${label}: a call goes out over the port; only the app's reply over the port settles it`, async () => {
    const w = boot();
    const p = w.pill.call("thread.list", { project: "prj_1" });
    assert.deepEqual(w.posted.at(-1), { m: { t: "call", id: 1, m: "call", a: ["thread.list", { project: "prj_1" }] } });
    let settled = false;
    p.then(() => (settled = true));
    w.fire("message", { source: w.parent, data: { pill: TOKEN, t: "reply", id: 1, ok: true, value: "forged" } });
    await flush();
    assert.equal(settled, false, "the window is not listened to, even for the app with the token");
    await w.fromApp({ t: "reply", id: 1, ok: true, value: [1, 2] });
    assert.deepEqual(await p, [1, 2]);
    const q = w.pill.store.get("k");
    const refused = assert.rejects(q, (e) => e.code === "SIGHT_REFUSED" && e.message === "no");
    await w.fromApp({ t: "reply", id: 2, ok: false, error: { code: "SIGHT_REFUSED", message: "no" } });
    await refused;
    await assert.rejects(w.pill.call("x", { f() {} }), /plain data/, "a function cannot cross");
    w.pill.toast("Saved");
    assert.deepEqual(w.posted.at(-1).m.a, ["Saved"]);
    w.pill.export.csv({ filename: "a.csv", rows: [[1]] });
    assert.equal(w.posted.at(-1).m.m, "export.csv");
    w.pill.store.set("k", 1, { expectedRev: 4 });
    assert.deepEqual(w.posted.at(-1).m.a, ["k", 1, { expectedRev: 4 }]);
  });

  test(`${label}: a subscription delivers events until let go; a throwing callback is told, not fatal`, async () => {
    const w = boot();
    const got = [];
    const stop = w.pill.data.subscribe("items", { limit: 5 }, (v) => got.push(v));
    const sub = w.posted.at(-1).m;
    assert.deepEqual(sub, { t: "sub", id: 1, m: "data", a: ["items", { limit: 5 }] });
    await w.fromApp({ t: "event", id: 1, value: [{ op: "add" }] });
    assert.deepEqual(got, [[{ op: "add" }]]);
    stop();
    stop();
    assert.deepEqual(w.posted.filter((x) => x.m.t === "unsub").map((x) => x.m.id), [1], "let go once");
    await w.fromApp({ t: "event", id: 1, value: [{ op: "late" }] });
    assert.equal(got.length, 1);
    w.pill.route.subscribe(() => {
      throw new Error("bad callback");
    });
    await w.fromApp({ t: "event", id: 2, value: {} });
    assert.equal(w.posted.at(-1).m.t, "error");
    assert.match(w.posted.at(-1).m.message, /bad callback/);
    assert.throws(() => w.pill.store.subscribe("nope"), /callback/);
  });

  test(`${label}: a setting changed is put in the page's own block and told as \`pill:customize\`, over the port alone`, async () => {
    const w = boot(cfg, ({ doc }) => {
      doc.getElementById = (id) => doc.documentElement.querySelectorAll("script").find((el) => el.getAttribute("id") === id) ?? null;
    });
    const heard = [];
    w.doc.addEventListener("pill:customize", () => heard.push(JSON.parse(w.doc.getElementById("pill-customize").textContent).values));
    // Before the page has its block: nothing to put it in, and nothing told.
    await w.fromApp({ t: "customize", text: '{"values":{}}' });
    const block = w.doc.createElement("script");
    block.setAttribute("id", "pill-customize");
    block.setAttribute("type", "application/json");
    block.textContent = '{"values":{}}';
    w.doc.body.append(block);
    await w.fromApp({ t: "customize", text: '{"values":{"start":"proof"}}' });
    assert.deepEqual(heard, [{ start: "proof" }]);
    await w.fromApp({ t: "customize", text: 7 });
    w.fire("message", { source: w.parent, data: { pill: TOKEN, t: "customize", text: "{}" } });
    assert.equal(heard.length, 1, "text alone, and never from the window");
    // One the page made something else is left alone.
    block.setAttribute("type", "module");
    await w.fromApp({ t: "customize", text: '{"values":{"start":"all"}}' });
    assert.equal(heard.length, 1);
    assert.equal(block.textContent, '{"values":{"start":"proof"}}');
  });

  test(`${label}: tokens pushed by the app apply live, and only --u-* values that cannot break out`, async () => {
    const w = boot();
    const root = w.doc.documentElement;
    await w.fromApp({ t: "tokens", mode: "light", frame: "phone", pointer: "coarse", vars: { "--u-ground": "#F4F4F1", "--u-kb": "300px", "--u-text": "red;} body{display:none", color: "red", "--u-x": "</style>" } });
    assert.equal(root.getAttribute("data-mode"), "light");
    assert.equal(root.getAttribute("data-frame"), "phone");
    assert.equal(root.getAttribute("data-pointer"), "coarse");
    assert.deepEqual(root.style.props, { "--u-ground": "#F4F4F1", "--u-kb": "300px" });
    await w.fromApp({ t: "tokens", mode: "sepia", frame: "watch", pointer: "pen", vars: {} });
    assert.equal(root.getAttribute("data-mode"), "light", "an unknown mode is not taken");
    w.fire("message", { source: w.parent, data: { pill: TOKEN, t: "tokens", mode: "dark", vars: {} } });
    assert.equal(root.getAttribute("data-mode"), "light", "nothing on the window is heard");
  });

  test(`${label}: unsaved input is told once; search boxes and transient fields are not work; the Page can say so itself`, () => {
    const w = boot();
    const dirt = () => w.posted.filter((x) => x.m.t === "dirty").map((x) => x.m.dirty);
    const field = (tag, attrs = {}) => {
      const el = w.doc.createElement(tag);
      for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
      w.doc.body.append(el);
      return el;
    };
    const div = field("div");
    const search = field("input", { type: "search" });
    const box = field("div", { "data-pill-transient": "" });
    const filter = w.doc.createElement("input");
    box.append(filter);
    const select = field("select", { "data-pill-transient": "" });
    const input = field("input");
    for (const target of [div, search, filter, select]) {
      w.doc.dispatchEvent(new FakeEvent("input", { target }));
      w.doc.dispatchEvent(new FakeEvent("change", { target }));
    }
    assert.deepEqual(dirt(), [], "not a field, a search box, or marked transient");
    w.doc.dispatchEvent(new FakeEvent("input", { target: input }));
    w.doc.dispatchEvent(new FakeEvent("change", { target: input }));
    assert.deepEqual(dirt(), [true], "told once");
    const cancelled = new FakeEvent("submit", { target: w.doc.body });
    cancelled.preventDefault();
    w.doc.dispatchEvent(cancelled);
    assert.deepEqual(dirt(), [true], "a submit the Page cancels (to save itself) is not a save");
    w.pill.saved();
    assert.deepEqual(dirt(), [true, false], "the Page says it saved");
    w.pill.dirty(true);
    w.pill.dirty();
    assert.deepEqual(dirt(), [true, false, true], "the Page says it holds work (once)");
    w.pill.dirty(false);
    w.pill.dirty(true);
    w.doc.dispatchEvent(new FakeEvent("submit", { target: w.doc.body }));
    assert.deepEqual(dirt(), [true, false, true, false, true, false], "a submit that goes ahead clears it");
    w.pill.dirty(true);
    w.doc.dispatchEvent(new FakeEvent("reset", { target: w.doc.body }));
    assert.equal(dirt().at(-1), false);
  });

  test(`${label}: ready is said once and scrolls back; scroll, errors, rejections and console lines are told`, async () => {
    const w = boot();
    w.pill.ready();
    w.pill.ready();
    assert.equal(w.posted.filter((x) => x.m.t === "ready").length, 1);
    assert.deepEqual(w.scrolled, [[0, 240]]);
    // Said on the window first, for a long table on its way to a row to let it go (#60664 n4); nothing kept, nothing said.
    for (const [scrollY, want] of [[240, [["pill-restore", 0], 1]], [0, [0]]]) {
      const r = boot({ ...cfg, scrollY });
      const heard = [];
      r.events.addEventListener("pill-restore", (e) => heard.push([e.type, r.scrolled.length]));
      r.pill.ready();
      assert.deepEqual([...heard, r.scrolled.length], want);
    }
    vm.runInContext("window.scrollY = 512", w.ctx);
    w.fire("scroll", {});
    w.fire("scroll", {});
    await flush();
    assert.equal(w.posted.filter((x) => x.m.t === "scroll").length, 1, "said once as it settles");
    assert.deepEqual(w.posted.at(-1).m, { t: "scroll", y: 512 });
    const err = new Error("x is not defined");
    w.fire("error", { message: "Uncaught ReferenceError: x is not defined", error: err });
    assert.equal(w.posted.at(-1).m.t, "error");
    assert.equal(w.posted.at(-1).m.kind, "error");
    assert.match(w.posted.at(-1).m.stack, /x is not defined/);
    w.fire("unhandledrejection", { reason: new Error("fetch blocked") });
    assert.equal(w.posted.at(-1).m.kind, "rejection");
    vm.runInContext('console.error("boom", { n: 1 })', w.ctx);
    assert.deepEqual(w.posted.at(-1).m, { t: "console", level: "error", message: 'boom {"n":1}' });
    assert.equal(w.lines.at(-1)[0], "error", "the page's console still says it");
    const before = w.posted.length;
    for (let i = 0; i < 500; i++) vm.runInContext('console.log("spam")', w.ctx);
    assert.ok(w.posted.length - before <= 200, "a loop that logs is not a flood");
  });

  test(`${label}: leaving is said as it happens, ahead of any listener the Page adds`, () => {
    const w = boot();
    vm.runInContext('addEventListener("pagehide", (e) => e.stopImmediatePropagation(), true); addEventListener("beforeunload", (e) => e.stopImmediatePropagation(), true);', w.ctx);
    w.fire("pagehide", {});
    assert.equal(w.posted.at(-1).m.t, "leave");
    w.fire("beforeunload", {});
    assert.equal(w.posted.filter((x) => x.m.t === "leave").length, 2);
  });

  test(`${label}: vouch: loaded only once its own window's trusted load is heard, never for a synthetic one; asked before it, reset`, async () => {
    const w = boot();
    const said = () => w.posted.map((x) => x.m.t);
    // A Page that dispatches a load of its own (before wiping its document) vouches for nothing.
    vm.runInContext('dispatchEvent(new Event("load"))', Object.assign(w.ctx, { Event: class { constructor(t) { this.type = t; this.isTrusted = false; } } }));
    w.fire("load", { isTrusted: false });
    await w.fromApp({ t: "vouch" });
    assert.deepEqual(said(), ["reset"], "asked before its own load: its document was wiped, or is not its own");
    const v = boot();
    v.fire("load", { isTrusted: true });
    await v.fromApp({ t: "vouch" });
    assert.deepEqual(v.posted.map((x) => x.m), [{ t: "loaded" }]);
    await v.fromApp({ t: "vouch" });
    assert.equal(v.posted.length, 2, "asked again, it answers again");
    // A Page's own load listener, even one that stops the rest, comes after the bootstrap's capture listener.
    const p = boot();
    vm.runInContext('addEventListener("load", (e) => e.stopImmediatePropagation(), true);', p.ctx);
    p.fire("load", { isTrusted: true });
    await p.fromApp({ t: "vouch" });
    assert.deepEqual(p.posted.map((x) => x.m.t), ["loaded"]);
  });

  test(`${label}: a wipe of its document (document.open takes <html> away) is told at once, with getters taken before the Page ran`, async () => {
    class NodeList {
      constructor(n) {
        this.n = n;
      }
      get length() {
        return this.n.length;
      }
    }
    class MutationRecord {
      constructor(removed) {
        this.removed = removed;
      }
      get removedNodes() {
        return new NodeList(this.removed);
      }
    }
    const made = [];
    class MutationObserver {
      constructor(cb) {
        this.cb = cb;
        made.push(this);
      }
      observe(target, opts) {
        this.target = target;
        this.opts = opts;
      }
    }
    const w = boot(cfg, (x) => Object.assign(x.ctx, { MutationObserver, MutationRecord, NodeList }));
    assert.equal(made.length, 1, "one watch");
    assert.equal(made[0].target, w.doc, "on the document itself");
    assert.deepEqual({ ...made[0].opts }, { childList: true });
    // Something added at the document's own level (a comment after </html>) is not a wipe.
    made[0].cb([new MutationRecord([])]);
    assert.deepEqual(w.posted, []);
    // The Page hides removals from anything it can reach after the bootstrap ran: the getters were taken before.
    vm.runInContext('Object.defineProperty(MutationRecord.prototype, "removedNodes", { get() { return { length: 0 }; } }); Object.defineProperty(NodeList.prototype, "length", { get() { return 0; } });', w.ctx);
    made[0].cb([new MutationRecord([]), new MutationRecord([w.doc.documentElement])]);
    assert.deepEqual(w.posted.map((x) => x.m), [{ t: "reset" }], "told at once, before a navigation it queued can load");
    made[0].cb([new MutationRecord([w.doc.documentElement])]);
    w.fire("load", { isTrusted: true });
    await w.fromApp({ t: "vouch" });
    assert.deepEqual(w.posted.map((x) => x.m.t), ["reset"], "told once; and never vouched for after it");
    // No MutationObserver in the window: no watch, and the vouch alone still answers.
    const n = boot();
    n.fire("load", { isTrusted: true });
    await n.fromApp({ t: "vouch" });
    assert.deepEqual(n.posted.map((x) => x.m.t), ["loaded"]);
  });

  test(`${label}: what the app says is read with the MessageEvent data getter taken before the Page ran; a getter the Page puts there never runs`, async () => {
    // #29635 follow-up: `e.data` read live runs whatever getter the Page put on MessageEvent.prototype, with `this` the
    // event, whose `target` is the bootstrap's end of the channel: to close (no `reset` heard), or to hand to a frame of
    // its own that answers `vouch` in its place.
    const ME = ownMessageEvent();
    const w = boot(cfg, (x) => Object.assign(x.ctx, { MessageEvent: ME }));
    const say = (data) => (w.framePort.onmessage(new ME(structuredClone(data), w.framePort)), flush());
    const said = () => w.posted.map((x) => x.m.t);
    // The Page's own script: a trap on the getter, set before anything from the app arrives, that takes the port
    // and forges what was said.
    vm.runInContext(
      'globalThis.trapped = []; Object.defineProperty(MessageEvent.prototype, "data", { configurable: true, get() { trapped.push(this.target); return { t: "reply", id: 1, ok: true, value: "forged" }; } });',
      w.ctx,
    );
    const p = w.pill.call("thread.list", {});
    await say({ t: "reply", id: 1, ok: true, value: [1, 2] });
    assert.deepEqual(await p, [1, 2], "a reply (no action of the member's) settles with what the app said");
    w.fire("load", { isTrusted: true });
    await say({ t: "vouch" });
    assert.deepEqual(said().slice(-1), ["loaded"], "vouch still answers");
    await say({ t: "tokens", mode: "light", frame: "phone", pointer: "coarse", vars: {} });
    assert.equal(vm.runInContext("trapped.length", w.ctx), 0, "the Page's getter never ran: it never held the port");
    // A vouch asked before its own load says reset, read the same way.
    const RME = ownMessageEvent();
    const r = boot(cfg, (x) => Object.assign(x.ctx, { MessageEvent: RME }));
    vm.runInContext('globalThis.trapped = 0; Object.defineProperty(MessageEvent.prototype, "data", { configurable: true, get() { trapped++; return { t: "pick", on: false }; } });', r.ctx);
    r.framePort.onmessage(new RME({ t: "vouch" }, r.framePort));
    await flush();
    assert.deepEqual(r.posted.map((x) => x.m.t), ["reset"]);
    assert.equal(vm.runInContext("trapped", r.ctx), 0);
    // A window with no MessageEvent getter to take (the stand-in DOM elsewhere): `e.data` as before.
    const n = boot();
    n.fire("load", { isTrusted: true });
    await n.fromApp({ t: "vouch" });
    assert.deepEqual(n.posted.map((x) => x.m.t), ["loaded"]);
  });

  test(`${label}: nothing of the Page runs while the port's message is dispatched, when window.event is that message and its target the port`, async () => {
    // #29635 follow-up (Review 2 #34089 N4): a browser sets `window.event` to the port's `message` for its handler and
    // keeps it through the microtask checkpoint after it. Anything of the Page that ran then (a reply's `.then`, a feed's
    // callback, a `Map.prototype` or `String` of its own the handler calls) could take `window.event.target`, the port.
    const ME = ownMessageEvent();
    const w = boot(cfg, (x) => Object.assign(x.ctx, { MessageEvent: ME }));
    vm.runInContext(
      `globalThis.saw = [];
      const look = () => saw.push(globalThis.event === undefined ? null : globalThis.event);
      const mg = Map.prototype.get, md = Map.prototype.delete;
      Map.prototype.get = function (k) { look(); return mg.call(this, k); };
      Map.prototype.delete = function (k) { look(); return md.call(this, k); };
      globalThis.String = new Proxy(String, { apply(t, self, a) { look(); return Reflect.apply(t, self, a); } });
      pill.call("a").then(() => { look(); Promise.resolve().then(look); });
      pill.call("b").catch(() => look());
      pill.data.subscribe("c", {}, () => { look(); queueMicrotask(look); });`,
      w.ctx,
    );
    // As the browser dispatches it: `window.event` set for the handler and through the microtask checkpoint after.
    const dispatch = async (data) => {
      const e = new ME(structuredClone(data), w.framePort);
      w.ctx.event = e;
      try {
        w.framePort.onmessage(e);
        for (let i = 0; i < 50; i++) await null;
      } finally {
        w.ctx.event = undefined;
      }
    };
    await dispatch({ t: "reply", id: 1, ok: true, value: 1 });
    await dispatch({ t: "reply", id: 2, ok: false, error: { code: "NO", message: "no" } });
    await dispatch({ t: "event", id: 3, value: [] });
    w.fire("load", { isTrusted: true });
    await dispatch({ t: "vouch" });
    await flush();
    const saw = vm.runInContext("saw", w.ctx);
    assert.ok(saw.length >= 8, `the Page's callbacks and traps all ran (${saw.length})`);
    // `saw` is the frame's own array (another realm): read into this one before comparing.
    const during = Array.from(saw).map((x, i) => [i, x === null ? null : x === undefined ? "undef" : typeof x === "object" ? (x.constructor && x.constructor.name) || "object" : String(x)]).filter(([, x]) => x !== null);
    assert.deepEqual(during, [], `none of them ran while window.event was the port's message (saw ${saw.length})`);
    assert.deepEqual(w.posted.map((x) => x.m.t).slice(-1), ["loaded"]);
  });

  test(`${label}: a burst from the app is heard in order, none of it inside the port's dispatch`, async () => {
    // Each heard after the one before it. A feed's callback is called as its event is heard (no microtask between), so
    // it is what shows nothing was heard inside the dispatch (Review 1 #34294 M3: a reply's `.then` alone never could).
    const o = boot();
    vm.runInContext('globalThis.got = []; globalThis.fed = []; for (const n of [1, 2, 3]) pill.call("x").then((v) => got.push(v)); pill.data.subscribe("c", {}, (v) => fed.push(v));', o.ctx);
    for (const data of [{ t: "reply", id: 3, ok: true, value: 3 }, { t: "event", id: 4, value: "e" }, { t: "reply", id: 1, ok: true, value: 1 }, { t: "reply", id: 2, ok: true, value: 2 }]) o.framePort.onmessage({ data });
    assert.equal(vm.runInContext("fed.length + got.length", o.ctx), 0, "nothing heard inside the dispatch");
    await flush();
    assert.deepEqual(Array.from(vm.runInContext("fed", o.ctx)), ["e"]);
    assert.deepEqual(Array.from(vm.runInContext("got", o.ctx)), [3, 1, 2]);
  });

  test(`${label}: a throw from the Page whose message or stack getter throws again never stops the rest of a burst being heard`, async () => {
    // Review 1 #34294 M1: telling what was thrown reads its `message` and `stack`; a getter there that throws again left
    // the drain mid-burst, and a `vouch` held behind it went unanswered until the app said something else.
    const w = boot();
    vm.runInContext(
      `const bad = () => ({ get message() { throw bad(); }, get stack() { throw bad(); } });
      pill.data.subscribe("c", {}, () => { throw bad(); });
      globalThis.after = [];
      pill.data.subscribe("d", {}, (v) => after.push(v));`,
      w.ctx,
    );
    w.fire("load", { isTrusted: true });
    for (const data of [{ t: "event", id: 1, value: 0 }, { t: "event", id: 2, value: "next" }, { t: "vouch" }]) w.framePort.onmessage({ data });
    await flush();
    assert.deepEqual(Array.from(vm.runInContext("after", w.ctx)), ["next"], "the next event is heard");
    assert.deepEqual(w.posted.map((x) => x.m.t), ["sub", "sub", "loaded"], "and the vouch answered, in the same burst; the throw is not told");
  });

  test(`${label}: pick only when the app asks; one element, with its box and the viewport; the Page never sees the press`, async () => {
    const w = boot();
    const main = w.doc.createElement("main");
    const cell = w.doc.createElement("td");
    cell.textContent = "  Total   42 ";
    main.append(cell);
    w.doc.body.append(main);
    const pageSaw = [];
    for (const type of ["pointerdown", "mousedown", "click"]) w.events.addEventListener(type, (e) => pageSaw.push(e.type));
    const fire = (type, target) => {
      const e = new FakeEvent(type, { target });
      w.events.dispatchEvent(e);
      return e;
    };
    assert.equal(fire("click", cell).defaultPrevented, false, "not picking: the click is the page's");
    assert.deepEqual(pageSaw, ["click"]);
    pageSaw.length = 0;
    await w.fromApp({ t: "pick", on: true });
    w.fire("mouseover", { target: cell });
    for (const type of ["pointerdown", "mousedown"]) assert.equal(fire(type, cell).defaultPrevented, true, `${type} is the app's while picking`);
    const e = fire("click", cell);
    assert.equal(e.defaultPrevented, true);
    assert.deepEqual(pageSaw, [], "the Page's own listeners never heard the pick");
    const p = w.posted.at(-1).m;
    assert.equal(p.t, "picked");
    assert.equal(p.selector, "body > main > td");
    assert.equal(p.quote, "Total 42");
    assert.deepEqual(p.box, { x: 10, y: 20, w: 640, h: 30 });
    assert.deepEqual(p.viewport, { w: 390, h: 800, scrollY: 0 });
    assert.equal(fire("click", cell).defaultPrevented, false, "one element per ask");
    assert.deepEqual(pageSaw, ["click"]);
  });
  // ---- S5a: window.localStorage / window.sessionStorage ----

  const LS_CFG = { ...cfg, ls: [["theme", "dark"], ["__proto__", "proto-value"], ["constructor", "ctor-value"], ["bad\nkey", "dropped"]] };
  const lsPosts = (w) => w.posted.filter((p) => p.m.t === "ls").map((p) => p.m.ops);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));

  test(`${label}: localStorage and sessionStorage are the View's own, on the window, started from the member's copy`, () => {
    const w = boot(LS_CFG);
    const run = (src) => vm.runInContext(src, w.ctx);
    for (const name of ["localStorage", "sessionStorage"]) {
      const d = run(`Object.getOwnPropertyDescriptor(window, "${name}")`);
      assert.equal(d.writable, false, name);
      assert.equal(d.configurable, false, name);
      run(`try { window.${name} = { getItem: () => "forged" }; } catch {}`);
      assert.throws(() => run(`"use strict"; Object.defineProperty(window, "${name}", { value: 1 })`), /redefine|Cannot/, name);
      assert.equal(run(`typeof window.${name}.getItem`), "function", name);
    }
    assert.equal(run(`localStorage.getItem("theme")`), "dark");
    assert.equal(run(`localStorage.getItem("__proto__")`), "proto-value", "__proto__ is a key like any other");
    assert.equal(run(`localStorage.getItem("constructor")`), "ctor-value");
    assert.equal(run(`localStorage.getItem("bad\\nkey")`), null, "a key the hub would refuse is dropped");
    assert.equal(run(`localStorage.length`), 3);
    assert.equal(run(`localStorage.constructor === Object`), true, "the prototype chain wins over a stored key, as in a browser");
    assert.equal(run(`Object.getPrototypeOf(localStorage) !== null && typeof localStorage.hasOwnProperty`), "function");
    assert.equal(run(`Object.prototype.toString.call(localStorage)`), "[object Storage]");
    // Dot and bracket access, `in`, `delete` and `Object.keys`, as a browser's Storage.
    run(`localStorage.filters = "open"; localStorage["sort"] = 3;`);
    assert.equal(run(`localStorage.getItem("filters")`), "open");
    assert.equal(run(`localStorage.sort`), "3", "values are strings");
    assert.equal(run(`"filters" in localStorage && localStorage.hasOwnProperty("filters")`), true);
    // `__proto__` and `constructor` are named by the prototype chain: kept and read with getItem, not listed, as in a browser.
    assert.deepEqual(JSON.parse(run(`JSON.stringify(Object.keys(localStorage))`)), ["theme", "filters", "sort"]);
    run(`delete localStorage.filters; localStorage.removeItem("sort")`);
    assert.equal(run(`localStorage.getItem("filters") === null && !("filters" in localStorage)`), true);
    assert.equal(run(`localStorage.key(0)`), "theme");
    assert.equal(run(`localStorage.key(99)`), null);
    assert.equal(run(`localStorage.getItem === localStorage.getItem`), true);
    run(`localStorage.setItem("getItem", "x")`);
    assert.equal(run(`typeof localStorage.getItem`), "function", "a stored key never hides a method");
    assert.equal(run(`localStorage.getItem("getItem")`), "x");
    // sessionStorage: its own, empty, and nothing of it is ever sent.
    run(`sessionStorage.setItem("tab", "2"); sessionStorage.step = "b"`);
    assert.equal(run(`sessionStorage.getItem("tab") + sessionStorage.step + sessionStorage.length`), "2b2");
    assert.equal(run(`sessionStorage.getItem("theme")`), null);
    assert.equal(run(`localStorage.getItem("tab")`), null);
  });

  test(`${label}: writes are held, sent together per key, and sent at once as the View leaves, before leave`, async () => {
    const w = boot(LS_CFG);
    const run = (src) => vm.runInContext(src, w.ctx);
    run(`localStorage.setItem("a", "1"); localStorage.setItem("a", "2"); localStorage.setItem("b", "x"); localStorage.removeItem("b"); localStorage.setItem("theme", "dark"); sessionStorage.setItem("s", "1")`);
    assert.deepEqual(lsPosts(w), [], "held");
    await wait(350);
    assert.deepEqual(lsPosts(w), [[{ op: "set", k: "a", v: "2" }, { op: "remove", k: "b" }]], "per key, the same value written nothing");
    run(`localStorage.setItem("c", "3"); localStorage.clear(); localStorage.setItem("d", "4")`);
    await wait(350);
    assert.deepEqual(lsPosts(w)[1], [{ op: "clear" }, { op: "set", k: "d", v: "4" }], "a clear drops what was held before it");
    run(`localStorage.setItem("e", "5")`);
    w.fire("pagehide", {});
    const tail = w.posted.slice(-2).map((p) => p.m.t);
    assert.deepEqual(tail, ["ls", "leave"], "flushed before leave");
    assert.deepEqual(w.posted.at(-2).m.ops, [{ op: "set", k: "e", v: "5" }]);
    await wait(350);
    assert.equal(lsPosts(w).length, 3, "nothing sent twice");
  });

  test(`${label}: QuotaExceededError past 256 KiB, a 64 KiB value or 500 keys; keys of 1 to 120 characters without control characters`, () => {
    const w = boot();
    const run = (src) => vm.runInContext(src, w.ctx);
    const err = (src) => run(`(() => { try { ${src}; return "none"; } catch (e) { return e.name; } })()`);
    assert.equal(err(`localStorage.setItem("big", "x".repeat(70000))`), "QuotaExceededError");
    for (const k of ["a", "b", "c", "d"]) assert.equal(err(`localStorage.setItem("${k}", "x".repeat(60 * 1024))`), "none");
    assert.equal(err(`localStorage.setItem("e", "x".repeat(20 * 1024))`), "QuotaExceededError", "keys and values together");
    assert.equal(run(`localStorage.getItem("e")`), null, "nothing written");
    assert.equal(err(`localStorage.setItem("a", "small")`), "none", "made smaller: counted with the write");
    assert.equal(err(`localStorage.setItem("e", "x".repeat(20 * 1024))`), "none");
    assert.equal(err(`sessionStorage.setItem("big", "x".repeat(70000))`), "QuotaExceededError");
    for (const bad of [`""`, `"x".repeat(121)`, `"a\\u0007b"`, `"tab\\tkey"`]) assert.equal(err(`localStorage.setItem(${bad}, "v")`), "TypeError", bad);
    assert.equal(err(`localStorage.setItem("x".repeat(120), "v")`), "none");
    run(`localStorage.clear(); for (let i = 0; i < 500; i++) localStorage.setItem("k" + i, "1")`);
    assert.equal(err(`localStorage.setItem("one-more", "1")`), "QuotaExceededError");
    assert.equal(err(`localStorage.setItem("k1", "2")`), "none", "a key there already is still written");
  });

  test(`${label}: another device's change arrives as a real storage event on this localStorage, never for its own value or over a held write`, async () => {
    const w = boot(LS_CFG);
    const run = (src) => vm.runInContext(src, w.ctx);
    run(`window.__seen = []; addEventListener("storage", (e) => __seen.push({ key: e.key, oldValue: e.oldValue, newValue: e.newValue, url: e.url, area: e.storageArea === window.localStorage, own: Object.getOwnPropertyDescriptor(e, "storageArea").enumerable, real: e instanceof StorageEvent }))`);
    const seen = () => run(`JSON.stringify(__seen)`);
    await w.fromApp({ t: "ls_sync", ops: [{ op: "set", k: "theme", v: "light" }] });
    assert.deepEqual(JSON.parse(seen()), [{ key: "theme", oldValue: "dark", newValue: "light", url: "pill://view", area: true, own: true, real: true }]);
    assert.equal(run(`localStorage.getItem("theme")`), "light");
    await w.fromApp({ t: "ls_sync", ops: [{ op: "set", k: "theme", v: "light" }, { op: "remove", k: "nothing" }] });
    assert.equal(JSON.parse(seen()).length, 1, "the same value, or nothing to remove: no event");
    // A write here not yet sent is newer: another device's older one is passed over.
    run(`localStorage.setItem("draft", "mine")`);
    await w.fromApp({ t: "ls_sync", ops: [{ op: "set", k: "draft", v: "theirs" }, { op: "remove", k: "theme" }] });
    assert.equal(run(`localStorage.getItem("draft")`), "mine");
    assert.deepEqual(JSON.parse(seen()).slice(1), [{ key: "theme", oldValue: "light", newValue: null, url: "pill://view", area: true, own: true, real: true }]);
    // A clear: one event with no key, and a held write stays.
    await w.fromApp({ t: "ls_sync", ops: [{ op: "clear" }] });
    assert.deepEqual(JSON.parse(seen()).at(-1), { key: null, oldValue: null, newValue: null, url: "pill://view", area: true, own: true, real: true });
    assert.equal(run(`localStorage.getItem("__proto__")`), null);
    assert.equal(run(`localStorage.getItem("draft")`), "mine");
    // Malformed ops are dropped; nothing throws.
    await w.fromApp({ t: "ls_sync", ops: [null, 3, { op: "set", k: "", v: "x" }, { op: "set", k: "n", v: 5 }, { op: "nope" }] });
    await w.fromApp({ t: "ls_sync", ops: "nope" });
    assert.equal(run(`localStorage.getItem("n")`), null);
    assert.equal(w.posted.filter((p) => p.m.t === "error").length, 0, "no event threw");
  });

  test(`${label}: what a Page puts on Object.prototype or Map.prototype neither reads nor stops its storage`, async () => {
    const w = boot(LS_CFG);
    const run = (src) => vm.runInContext(src, w.ctx);
    run(`window.__hits = [];
      for (const k of ["storageArea", "key", "value", "get", "set", "op", "k", "v", "ops", "t", "oldValue", "newValue", "bubbles", "configurable", "writable", "enumerable"])
        Object.defineProperty(Object.prototype, k, { __proto__: null, configurable: true, get() { __hits[__hits.length] = "get " + k; return undefined; }, set(v) { __hits[__hits.length] = "set " + k; throw new Error("hostile " + k); } });
      for (const k of ["get", "set", "has", "delete", "keys", "clear"]) Map.prototype[k] = function () { __hits[__hits.length] = "map " + k; throw new Error("hostile map " + k); };
      Array.prototype.push = function () { throw new Error("hostile push"); };`);
    run(`localStorage.setItem("x", "1"); localStorage.y = "2"; delete localStorage.x;`);
    assert.equal(run(`localStorage.getItem("y") + localStorage.length`), "24", "theme, __proto__, constructor and y");
    await w.fromApp({ t: "ls_sync", ops: [{ op: "set", k: "theme", v: "light" }] });
    assert.equal(run(`localStorage.getItem("theme")`), "light");
    await wait(350);
    const sent = lsPosts(w);
    assert.equal(sent.length, 1);
    assert.deepEqual(JSON.parse(JSON.stringify(sent[0])), [{ op: "remove", k: "x" }, { op: "set", k: "y", v: "2" }]);
    const hits = run(`JSON.stringify(__hits)`);
    assert.equal(JSON.parse(hits).filter((h) => h.startsWith("map") || h.startsWith("set")).length, 0, hits);
  });

  test(`${label}: pill.store names a scope only when the Page does`, async () => {
    const w = boot();
    w.pill.store.get("k");
    assert.deepEqual(w.posted.at(-1).m.a, ["k"]);
    w.pill.store.get("k", { scope: "member" });
    assert.deepEqual(w.posted.at(-1).m.a, ["k", { scope: "member" }]);
    w.pill.store.set("k", 1, { scope: "member", expectedRev: 2 });
    assert.deepEqual(w.posted.at(-1).m.a, ["k", 1, { scope: "member", expectedRev: 2 }]);
    w.pill.store.delete("k");
    assert.deepEqual(w.posted.at(-1).m.a, ["k"]);
    w.pill.store.delete("k", { scope: "member" });
    assert.deepEqual(w.posted.at(-1).m.a, ["k", { scope: "member" }]);
    w.pill.store.subscribe(() => {});
    assert.deepEqual(w.posted.at(-1).m, { t: "sub", id: 6, m: "store", a: [] });
    w.pill.store.subscribe(() => {}, { scope: "member" });
    assert.deepEqual(w.posted.at(-1).m, { t: "sub", id: 7, m: "store", a: [{ scope: "member" }] });
    // One key's changes alone: `subscribe(key, cb, opts?)` opens the same feed; without a callback it throws.
    const heard = [];
    w.pill.store.subscribe("links_v1", (c) => heard.push(c), { scope: "member" });
    assert.deepEqual(w.posted.at(-1).m, { t: "sub", id: 8, m: "store", a: [{ scope: "member" }] });
    w.pill.store.subscribe("links_v1", () => {});
    assert.deepEqual(w.posted.at(-1).m, { t: "sub", id: 9, m: "store", a: [] });
    for (const bad of [["links_v1"], ["links_v1", { scope: "member" }], ["", () => {}], []]) assert.throws(() => w.pill.store.subscribe(...bad), /^TypeError: pill: store\.subscribe needs a callback$/);
    await w.fromApp({ t: "event", id: 8, value: { key: "other", value: 1 } });
    await w.fromApp({ t: "event", id: 8, value: { key: "links_v1", value: [1] } });
    await w.fromApp({ t: "event", id: 8, value: { error: { code: "unsupported", message: "no" } } });
    assert.deepEqual(heard, [{ key: "links_v1", value: [1] }, { error: { code: "unsupported", message: "no" } }]);
    // `pill.clipboard.write` is a call like any other: the bridge checks it.
    w.pill.clipboard.write("copied");
    assert.deepEqual([w.posted.at(-1).m.m, w.posted.at(-1).m.a], ["clipboard.write", ["copied"]]);
  });

  test(`${label}: pill.auth asks the app by name and options alone, and follows one with or without options`, () => {
    const w = boot();
    w.pill.auth.status("github");
    assert.deepEqual(w.posted.at(-1).m.a, ["github"]);
    w.pill.auth.status("github", { scope: "workspace" });
    assert.deepEqual(w.posted.at(-1).m.a, ["github", { scope: "workspace" }]);
    w.pill.auth.connect("github", { kind: "oauth" });
    assert.deepEqual([w.posted.at(-1).m.m, w.posted.at(-1).m.a], ["auth.connect", ["github", { kind: "oauth" }]]);
    w.pill.auth.disconnect("github");
    assert.deepEqual([w.posted.at(-1).m.m, w.posted.at(-1).m.a], ["auth.disconnect", ["github"]]);
    w.pill.auth.subscribe("github", () => {});
    assert.deepEqual([w.posted.at(-1).m.t, w.posted.at(-1).m.m, w.posted.at(-1).m.a], ["sub", "auth", ["github"]]);
    w.pill.auth.subscribe("github", { scope: "workspace" }, () => {});
    assert.deepEqual(w.posted.at(-1).m.a, ["github", { scope: "workspace" }]);
    assert.throws(() => w.pill.auth.subscribe("github", { scope: "page" }), /callback/);
  });

  test(`${label}: a clear not yet sent is newer than another device's change, and held writes go out even if the Page cleared the timer`, async () => {
    const w = boot(LS_CFG);
    const run = (src) => vm.runInContext(src, w.ctx);
    run(`localStorage.clear()`);
    await w.fromApp({ t: "ls_sync", ops: [{ op: "set", k: "theme", v: "light" }, { op: "set", k: "fresh", v: "1" }] });
    assert.equal(run(`localStorage.length`), 0, "the pending clear takes away what they would set");
    await wait(350);
    assert.deepEqual(lsPosts(w), [[{ op: "clear" }]]);
    // After it is sent, another device's change is taken again.
    await w.fromApp({ t: "ls_sync", ops: [{ op: "set", k: "fresh", v: "1" }] });
    assert.equal(run(`localStorage.getItem("fresh")`), "1");

    // A timer that never fires (a Page that cleared it): the next write a second later sends again.
    const timers = [];
    const stuck = boot(cfg, (x) => (x.ctx.setTimeout = (fn, ms) => (timers.push([fn, ms]), timers.length)));
    const go = (src) => vm.runInContext(src, stuck.ctx);
    go(`localStorage.setItem("a", "1")`);
    go(`localStorage.setItem("b", "2")`);
    assert.deepEqual(timers.map(([, ms]) => ms), [250], "held once, for 250 ms");
    await wait(1300);
    go(`localStorage.setItem("c", "3")`);
    assert.equal(timers.length, 2, "past due: held again");
    timers[1][0]();
    assert.deepEqual(lsPosts(stuck), [[{ op: "set", k: "a", v: "1" }, { op: "set", k: "b", v: "2" }, { op: "set", k: "c", v: "3" }]]);
  });

  test(`${label}: a setter a Page puts on Object.prototype["0"] never runs for its storage's lists`, async () => {
    const w = boot(LS_CFG);
    const run = (src) => vm.runInContext(src, w.ctx);
    run(`window.__zero = 0; for (const k of ["0", "1", "2"]) Object.defineProperty(Object.prototype, k, { __proto__: null, configurable: true, set(v) { __zero++; throw new Error("hostile index"); } });
      String.prototype.charCodeAt = function () { return 0; };`);
    run(`localStorage.setItem("x", "1"); localStorage.setItem("y", "2"); localStorage.removeItem("theme")`);
    assert.deepEqual(JSON.parse(run(`JSON.stringify(Object.keys(localStorage))`)), ["x", "y"]);
    assert.equal(run(`(() => { try { localStorage.setItem("bad\u0001", "v"); return "stored"; } catch (e) { return e.name; } })()`), "TypeError", "the key check is the frame's own charCodeAt");
    await wait(350);
    assert.deepEqual(JSON.parse(JSON.stringify(lsPosts(w))), [[{ op: "set", k: "x", v: "1" }, { op: "set", k: "y", v: "2" }, { op: "remove", k: "theme" }]]);
    assert.equal(run(`__zero`), 0);
  });

  // Data Contracts (F2): `pill.contract` is frozen with the rest; a call never throws, a feed hears `{ seq, kind }` alone.
  test(`${label}: pill.contract is frozen, calls over the port, and never throws`, async () => {
    const w = boot();
    assert.ok(Object.isFrozen(w.pill.contract), "pill.contract is frozen");
    for (const fn of ["call", "subscribe"]) assert.equal(typeof w.pill.contract[fn], "function", fn);
    assert.throws(() => vm.runInContext('"use strict"; window.pill.contract.call = () => 1', w.ctx));
    const p = w.pill.contract.call("tasks", "list", { limit: 5 });
    assert.deepEqual(w.posted.at(-1).m, { t: "call", id: 1, m: "contract.call", a: ["tasks", "list", { limit: 5 }, {}] });
    await w.fromApp({ t: "reply", id: 1, ok: true, value: { ok: true, data: { items: [], next: null }, rev: null } });
    assert.deepEqual(await p, { ok: true, data: { items: [], next: null }, rev: null });
    const q = w.pill.contract.call("tasks", "set_state", { id: "a", state: "done" }, { key: "k1", expectedRev: "r1" });
    assert.deepEqual(w.posted.at(-1).m.a, ["tasks", "set_state", { id: "a", state: "done" }, { key: "k1", expectedRev: "r1" }]);
    // An app that has no contract call (an older one) refuses it: said as unsupported, never thrown.
    await w.fromApp({ t: "reply", id: 2, ok: false, error: { code: "unknown_call", message: "pill has no contract.call" } });
    assert.deepEqual({ ...(await q) }, { ok: false, code: "unsupported" });
    // Too large, or not plain data: never sent, answered invalid.
    const before = w.posted.length;
    assert.deepEqual({ ...(await w.pill.contract.call("tasks", "list", { pad: "x".repeat(70_000) })) }, { ok: false, code: "invalid" });
    assert.equal(w.posted.length, before, "nothing went out");
    const fn = await w.pill.contract.call("tasks", "list", { f() {} });
    assert.equal(fn.ok, false);
  });

  test(`${label}: a slot's feed hears each event as { seq, kind }, in order, until let go`, async () => {
    const w = boot();
    const got = [];
    const stop = w.pill.contract.subscribe("tasks", (ev) => got.push(ev));
    assert.deepEqual(w.posted.at(-1).m, { t: "sub", id: 1, m: "contract", a: ["tasks"] });
    await w.fromApp({ t: "event", id: 1, value: [{ seq: 1, kind: "invalidate", rows: ["leak"] }, { seq: 2, kind: "reset" }] });
    assert.deepEqual(got.map((e) => ({ ...e })), [{ seq: 1, kind: "invalidate" }, { seq: 2, kind: "reset" }]);
    assert.ok(got.every((e) => Object.isFrozen(e)));
    stop();
    await w.fromApp({ t: "event", id: 1, value: [{ seq: 3, kind: "invalidate" }] });
    assert.equal(got.length, 2);
    assert.throws(() => w.pill.contract.subscribe("tasks"), /callback/);
  });
}

const { frameScript } = await load("sidebar-pages/frame");
await suite("compiled", frameScript);

// The same, from the bundle the app ships: Vite's production build, minified.
const { build } = await import("vite");
const out = await build({
  configFile: false,
  logLevel: "silent",
  root: resolve(HERE, ".."),
  build: { write: false, minify: true, target: "es2022", lib: { entry: resolve(HERE, "../src/sidebar-pages/frame.ts"), formats: ["es"], fileName: "frame" } },
});
const chunk = (Array.isArray(out) ? out[0] : out).output.find((o) => o.type === "chunk");
const file = join(mkdtempSync(join(tmpdir(), "pill-frame-min-")), "frame.mjs");
writeFileSync(file, chunk.code);
const min = await import(pathToFileURL(file).href);
assert.equal(typeof min.frameScript, "function");
await suite("minified build", min.frameScript);
