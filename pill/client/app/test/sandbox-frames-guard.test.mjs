// An html-view's frame (viz/view.ts) and the wiki's diagram frame (wiki/diagramFrame.ts): their own document, vouched for
// (shell/frameGuard.ts), as a Sidebar View's is (sidebar-pages/frame.ts). `document.open()` wipes a frame's document and
// every listener on it and its window (its leave guard with them), so a page could wipe itself and navigate before its
// own load and have its new document taken for the frame's second load. Each frame's bridge now runs a guard that vouches
// for the second load over the frame's port (its own window's trusted `load` heard, its document never reset) and says
// `reset` at once as a `MutationObserver` on the document, its getters taken before the page ran, sees the wipe. The app
// counts the second load only once it is vouched for (`watchLoads`), and an html-view says its token once, in its
// `hello`, then speaks only over its port (`linkView`). Run on the TypeScript as the tests compile it and on Vite's
// minified production build, so serializing the guard by `toString` survives the bundler. (What a real browser does with
// a real wipe is proved in sandbox-frames-browser.test.mjs.)

import { test } from "node:test";
import assert from "node:assert/strict";
import vm from "node:vm";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";
import { Doc, Target, FakeEvent, fakeClock, flush } from "./sidebar-pages-dom.mjs";
import { FakeChannel, FakePort } from "./sidebar-pages-port.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const TOKEN = "7c".repeat(12);
const DTOKEN = "3e".repeat(16);
const NONCE = "9a".repeat(16);

/** A `MutationObserver` stand-in, with the record and list getters a page might later replace. */
function observerKit() {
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
  return { made, MutationObserver, MutationRecord, NodeList };
}

/**
 * A `MessageEvent` stand-in: its `data` and `target` are getters on its prototype, as the browser's are, so a page can
 * put its own `data` in place and be handed the event (and through `target`, the port it came over).
 */
class MessageEvent {
  #data;
  #target;
  constructor(data, target) {
    this.#data = data;
    this.#target = target;
  }
  get data() {
    return this.#data;
  }
  get target() {
    return this.#target;
  }
}

/** A frame's world: its window (the global), its document with the bridge as its current script, its parent. */
function frameWorld({ observer = false } = {}) {
  const doc = new Doc();
  const script = doc.createElement("script");
  doc.documentElement.append(script);
  doc.currentScript = script;
  const windowPosts = [];
  const parent = { postMessage: (m, o, transfer) => windowPosts.push({ m: structuredClone(m), o, transfer }) };
  const events = new Target();
  const kit = observer ? observerKit() : null;
  const g = {
    document: doc,
    parent,
    CSS: { escape: (s) => s },
    MessageChannel: FakeChannel,
    MessagePort: FakePort,
    MessageEvent,
    addEventListener: (t, f, o) => events.addEventListener(t, f, o),
    removeEventListener: (t, f) => events.removeEventListener(t, f),
    dispatchEvent: (e) => events.dispatchEvent(e),
    setTimeout,
    clearTimeout,
    structuredClone,
    ...(kit ? { MutationObserver: kit.MutationObserver, MutationRecord: kit.MutationRecord, NodeList: kit.NodeList } : {}),
  };
  const ctx = vm.createContext(g);
  vm.runInContext("window = globalThis;", ctx);
  const fire = (type, init) => events.dispatchEvent(new FakeEvent(type, init));
  return { ctx, doc, script, windowPosts, events, fire, kit };
}

/** A later task: after any the bridge queued with its own `setTimeout` (0 ms) before it. */
const nextTask = () => new Promise((r) => setTimeout(r, 5));

/** The inline scripts of a page, in order. */
const scriptsOf = (page) => Array.from(page.matchAll(/<script\b[^>]*>([\s\S]*?)<\/script>/gi), (m) => m[1]);

async function suite(label, M) {
  // ------------------------------------------------------------ the guard itself

  const guarded = ({ observer = false } = {}) => {
    const w = frameWorld({ observer });
    const said = [];
    w.ctx.__say = (word) => said.push(word);
    const vouch = vm.runInContext(`(${M.guardSource()})((w) => __say(w))`, w.ctx);
    return { ...w, said, vouch };
  };

  test(`${label}: the guard vouches only once its own window's trusted load is heard; asked before it, or after a synthetic one, reset`, () => {
    const early = guarded();
    early.fire("load", { isTrusted: false });
    early.vouch();
    assert.deepEqual(early.said, ["reset"], "a load of the page's own (never trusted) vouches for nothing");
    early.fire("load", { isTrusted: true });
    early.vouch();
    assert.deepEqual(early.said, ["reset"], "reset once, and never vouched for after it");
    const v = guarded();
    vm.runInContext('addEventListener("load", (e) => e.stopImmediatePropagation(), true);', v.ctx);
    v.fire("load", { isTrusted: true });
    v.vouch();
    v.vouch();
    assert.deepEqual(v.said, ["loaded", "loaded"], "the guard's listener comes before any of the page's; asked again, it answers again");
  });

  test(`${label}: the guard tells a wipe of its document at once, with getters taken before the page ran; additions are no wipe`, () => {
    const w = guarded({ observer: true });
    assert.equal(w.kit.made.length, 1, "one watch");
    assert.equal(w.kit.made[0].target, w.doc, "on the document itself");
    assert.deepEqual({ ...w.kit.made[0].opts }, { childList: true });
    w.kit.made[0].cb([new w.kit.MutationRecord([])]);
    assert.deepEqual(w.said, [], "a node added at the document's own level is not a wipe");
    vm.runInContext('Object.defineProperty(MutationRecord.prototype, "removedNodes", { get() { return { length: 0 }; } }); Object.defineProperty(NodeList.prototype, "length", { get() { return 0; } });', w.ctx);
    w.kit.made[0].cb([new w.kit.MutationRecord([]), new w.kit.MutationRecord([w.doc.documentElement])]);
    assert.deepEqual(w.said, ["reset"], "told at once, before a navigation it queued can load");
    w.kit.made[0].cb([new w.kit.MutationRecord([w.doc.documentElement])]);
    w.fire("load", { isTrusted: true });
    w.vouch();
    assert.deepEqual(w.said, ["reset"], "told once; and never vouched for after it, asked or not");
  });

  test(`${label}: the guard's source names nothing outside itself and cannot end or comment out a <script>`, () => {
    const src = M.guardSource();
    assert.ok(!/<\/script|<!--|<script/i.test(src));
    // Runs where nothing of the module is in scope: only the frame's own globals.
    const w = frameWorld();
    assert.doesNotThrow(() => vm.runInContext(`(${src})(() => {})`, w.ctx));
  });

  // ------------------------------------------------------------ an html-view's bridge

  const view = ({ observer = false, before, after } = {}) => {
    const w = frameWorld({ observer });
    if (before) before(w);
    const page = M.viewPage({ id: "v", html: "<p>hi</p>", height: 200 }, { n: 1 }, TOKEN, true);
    const [bridge] = scriptsOf(page);
    vm.runInContext(bridge, w.ctx);
    // The agent's own script, run after the bridge, as in the page.
    if (after) vm.runInContext(after, w.ctx);
    const pill = vm.runInContext("window.pill", w.ctx);
    const hello = w.windowPosts[0];
    const appPort = hello?.transfer?.[0];
    const framePort = appPort?.other;
    const posted = [];
    if (framePort) framePort.sent = { push: (d) => posted.push(d) };
    // What the app says over the port, as the browser hands it: a `MessageEvent` whose target is the frame's end.
    const fromApp = (data) => framePort.onmessage(new MessageEvent(structuredClone(data), framePort));
    return { ...w, page, pill, hello, appPort, framePort, posted, fromApp };
  };

  test(`${label}: an html-view's bridge takes its script out, says its token once in a hello with a port, then speaks only over the port`, () => {
    // A page that would read the token off a prototype setter or Object.assign, were the bridge to use them.
    const w = view({ before: (x) => vm.runInContext('window.__seen = []; Object.defineProperty(Object.prototype, "pill", { configurable: true, set(v) { __seen.push(v); } }); const OA = Object.assign; Object.assign = (...a) => (__seen.push(JSON.stringify(a)), OA(...a));', x.ctx) });
    assert.equal(w.script.parentElement, null, "the token is in its text: the script is taken out");
    assert.equal(w.windowPosts.length, 1);
    assert.deepEqual(w.hello.m, { pill: TOKEN, t: "hello" });
    assert.equal(w.hello.o, "*");
    assert.equal(w.hello.transfer.length, 1);
    assert.ok(w.appPort instanceof FakePort, "the app is handed one end of a channel");
    w.pill.save({ a: 1 });
    w.pill.send("chose", 2);
    w.pill.resize(300);
    w.fire("pagehide", {});
    assert.deepEqual(w.posted, [{ t: "save", state: { a: 1 } }, { t: "send", event: "chose", data: 2 }, { t: "resize", height: 300 }, { t: "leave" }]);
    assert.equal(w.windowPosts.length, 1, "nothing more on the app's window, ever");
    assert.ok(!JSON.stringify(w.posted).includes(TOKEN), "the token never goes over the port");
    assert.deepEqual(JSON.parse(vm.runInContext("JSON.stringify(__seen)", w.ctx)), [], "nothing the page put in place saw the token");
    assert.equal(w.page.split(TOKEN).length - 1, 1, "the token is written once");
    assert.equal(w.events.count("message"), 0, "the window's messages are never heard: pick comes over the port");
  });

  test(`${label}: an html-view's bridge picks only when the app asks over the port, and vouches for its document there`, async () => {
    const w = view({ observer: true });
    w.fromApp({ t: "pick", on: true });
    await nextTask();
    assert.equal(w.doc.documentElement.style.cursor, "crosshair");
    w.fromApp({ t: "pick", on: false });
    await nextTask();
    assert.equal(w.doc.documentElement.style.cursor, "");
    w.fromApp({ t: "vouch" });
    assert.deepEqual(w.posted, [{ t: "reset" }], "asked before its own load: not its own finished document");
    const v = view({ observer: true });
    v.fire("load", { isTrusted: true });
    v.fromApp({ t: "vouch" });
    assert.deepEqual(v.posted, [{ t: "loaded" }]);
    // The wipe, as `document.open()` makes it: `<html>` taken away.
    v.kit.made[0].cb([new v.kit.MutationRecord([v.doc.documentElement])]);
    assert.deepEqual(v.posted, [{ t: "loaded" }, { t: "reset" }], "the wipe told at once, unasked");
    await flush();
  });

  test(`${label}: an html-view's bridge hears the app with MessageEvent's own data getter: a page's in its place never sees the event or the port`, async () => {
    // The agent's script, after the bridge: a \`data\` getter of its own that keeps every event (and its port) it is handed.
    const TRAP = 'window.__trapped = []; { const real = Object.getOwnPropertyDescriptor(MessageEvent.prototype, "data").get; Object.defineProperty(MessageEvent.prototype, "data", { configurable: true, get() { __trapped.push(this.target); return Reflect.apply(real, this, []); } }); }';
    const w = view({ observer: true, after: TRAP });
    // The trap is in place and works for anyone who reads \`data\` the ordinary way.
    assert.deepEqual(new w.ctx.MessageEvent({ x: 1 }, null).data, { x: 1 });
    vm.runInContext("__trapped.length = 0", w.ctx);
    w.fromApp({ t: "pick", on: true });
    await nextTask();
    assert.equal(w.doc.documentElement.style.cursor, "crosshair", "pick heard");
    w.fire("load", { isTrusted: true });
    w.fromApp({ t: "vouch" });
    assert.deepEqual(w.posted, [{ t: "loaded" }], "vouch heard and answered");
    assert.equal(vm.runInContext("__trapped.length", w.ctx), 0, "the page's getter never ran: no event, no port");
    // A wipe after it is still told at once.
    w.kit.made[0].cb([new w.kit.MutationRecord([w.doc.documentElement])]);
    assert.deepEqual(w.posted, [{ t: "loaded" }, { t: "reset" }]);
    await flush();
  });

  test(`${label}: an html-view's bridge does Pick's DOM work in a later task, never inside the app's message, with the setTimeout it took at boot`, async () => {
    // While the port's handler runs (and its microtasks after it) the browser's \`window.event\` is the app's message, its
    // target the port: the page's own getters and observers must not run then. Its script, after the bridge, puts its
    // own setTimeout in place too.
    const w = view({ after: "window.__timers = 0; setTimeout = () => { __timers++; }; window.setTimeout = setTimeout;" });
    const root = w.doc.documentElement;
    const real = root.style;
    let during = false;
    const touched = [];
    Object.defineProperty(root, "style", { configurable: true, get: () => (touched.push(during), real) });
    const say = (m) => {
      during = true;
      w.fromApp(m);
      during = false;
    };
    say({ t: "pick", on: true });
    await Promise.resolve();
    assert.deepEqual(touched, [], "nothing of the page's touched inside the app's message or its microtasks");
    await nextTask();
    assert.ok(touched.length > 0 && touched.every((d) => d === false), "touched only in a later task");
    assert.equal(real.cursor, "crosshair", "Pick on, all the same");
    touched.length = 0;
    say({ t: "pick", on: false });
    assert.deepEqual(touched, []);
    await nextTask();
    assert.ok(touched.length > 0 && touched.every((d) => d === false));
    assert.equal(real.cursor, "", "Pick off");
    say({ t: "pick", on: "yes" });
    await nextTask();
    assert.equal(real.cursor, "", "only `on: true` turns it on");
    assert.equal(vm.runInContext("__timers", w.ctx), 0, "the page's setTimeout was never used");
  });

  // ------------------------------------------------------------ the diagram frame's bridge

  const MERMAID = 'window.mermaid = { initialize() {}, render: async (id) => ({ svg: "<svg/>" }) };';
  const diagram = ({ observer = false } = {}) => {
    const w = frameWorld({ observer });
    const page = M.framePage(MERMAID, DTOKEN, NONCE);
    for (const s of scriptsOf(page)) vm.runInContext(s, w.ctx);
    const ready = w.windowPosts[0];
    const appPort = ready?.transfer?.[0];
    const framePort = appPort?.other;
    const posted = [];
    if (framePort) framePort.sent = { push: (d) => posted.push(d) };
    const fromApp = (data) => framePort.onmessage({ data: structuredClone(data) });
    return { ...w, ready, posted, fromApp };
  };

  test(`${label}: the diagram frame's guard vouches over its port, with its token, and tells a wipe at once`, () => {
    const w = diagram({ observer: true });
    assert.deepEqual(w.ready.m, { token: DTOKEN, t: "ready", ok: true });
    w.fromApp({ t: "vouch" });
    w.fromApp({ token: "nope", t: "vouch" });
    assert.deepEqual(w.posted, [], "only its own token's vouch is heard");
    w.fromApp({ token: DTOKEN, t: "vouch" });
    assert.deepEqual(w.posted, [{ token: DTOKEN, t: "reset" }], "asked before its own load");
    const v = diagram({ observer: true });
    v.fire("load", { isTrusted: true });
    v.fromApp({ token: DTOKEN, t: "vouch" });
    assert.deepEqual(v.posted, [{ token: DTOKEN, t: "loaded" }]);
    v.kit.made[0].cb([new v.kit.MutationRecord([v.doc.documentElement])]);
    assert.deepEqual(v.posted, [{ token: DTOKEN, t: "loaded" }, { token: DTOKEN, t: "reset" }]);
    assert.deepEqual(M.readReply({ token: DTOKEN, t: "loaded" }, DTOKEN), { t: "loaded" });
    assert.deepEqual(M.readReply({ token: DTOKEN, t: "reset" }, DTOKEN), { t: "reset" });
    assert.equal(M.readReply({ token: "x", t: "reset" }, DTOKEN), null);
  });
}

// ------------------------------------------------------------ the app's side (pure, run once)

const compiled = await loadMany(["shell/frameGuard", "viz/view", "wiki/diagramFrame"]);
const [G, V, F] = compiled;

test("watchLoads: the second load counts once vouched for; a third, a reset or no answer in time ends the frame, once", () => {
  const run = ({ open = true, ms } = {}) => {
    const clock = fakeClock();
    const asked = [];
    const ends = [];
    let port = open;
    const w = G.watchLoads({ ask: () => (port ? (asked.push(clock.now()), true) : false), end: (d) => ends.push(d), clock, ...(ms ? { ms } : {}) });
    return { w, clock, asked, ends, openPort: () => ((port = true), w.opened()) };
  };
  const a = run();
  a.w.load();
  assert.equal(a.asked.length, 0, "nothing to vouch for at the host page's load");
  a.w.heard("loaded");
  a.w.load();
  assert.equal(a.asked.length, 1, "asked at the second");
  a.clock.advance(G.LOADED_MS - 1);
  assert.deepEqual(a.ends, [], "alive a tick short of the wait");
  a.w.heard("loaded");
  a.clock.advance(G.LOADED_MS * 2);
  assert.deepEqual(a.ends, [], "vouched for: never ended by the wait (a loaded before the ask was not taken for it)");
  a.w.load();
  assert.deepEqual(a.ends, [G.LOAD_ENDS.another]);
  a.w.load();
  a.w.heard("reset");
  assert.deepEqual(a.ends, [G.LOAD_ENDS.another], "ended once");

  const b = run({ ms: 500 });
  b.w.load();
  b.w.load();
  b.clock.advance(500);
  assert.deepEqual(b.ends, [G.LOAD_ENDS.unvouched], "no answer in its own wait");

  const c = run({ open: false });
  c.w.load();
  c.w.load();
  assert.equal(c.asked.length, 0, "no port yet");
  c.openPort();
  assert.equal(c.asked.length, 1, "asked as the port opens");
  c.w.opened();
  assert.equal(c.asked.length, 1, "asked once");
  c.w.heard("reset");
  assert.deepEqual(c.ends, [G.LOAD_ENDS.reset], "reset ends it, asked or not");
  assert.equal(c.clock.pending, 0, "its wait cleared");

  const d = run();
  d.w.heard("reset");
  assert.deepEqual(d.ends, [G.LOAD_ENDS.reset], "a wipe before the second load ends it too");
  const e = run();
  e.w.load();
  e.w.load();
  e.w.stop();
  e.clock.advance(G.LOADED_MS);
  e.w.load();
  e.w.heard("reset");
  assert.deepEqual(e.ends, [], "stopped: hears no more");
});

test("linkView: one hello from its own frame with its token and a port; then only the port; its loads vouched for there", async () => {
  const mk = (opts = {}) => {
    const clock = fakeClock();
    const ear = new Target();
    const frame = new Target();
    frame.contentWindow = { id: "frame" };
    const said = [];
    const ends = [];
    const link = V.linkView({ frame, token: TOKEN, ear, onMessage: (m) => said.push(m), onEnd: (d) => ends.push(d), clock, ...opts });
    const ch = new FakeChannel();
    const got = [];
    ch.port1.onmessage = (e) => got.push(e.data);
    const hello = (data = { pill: TOKEN, t: "hello" }, source = frame.contentWindow, ports = [ch.port2]) => ear.dispatchEvent(new FakeEvent("message", { source, data, ports }));
    const load = () => frame.dispatchEvent(new FakeEvent("load"));
    const say = (m) => ch.port1.postMessage(m);
    return { clock, ear, frame, said, ends, link, ch, got, hello, load, say };
  };
  const a = mk();
  a.link.pick(true);
  a.load();
  a.hello({ pill: "wrong", t: "hello" });
  a.hello(undefined, { id: "another window" });
  a.hello(undefined, undefined, []);
  assert.equal(a.ear.count("message"), 1, "still waiting for its hello");
  a.hello();
  assert.equal(a.ear.count("message"), 0, "one hello, then the window is never heard again");
  await flush();
  assert.deepEqual(a.got, [{ t: "pick", on: true }], "a Pick asked before the port opened, sent as it opens");
  a.load();
  await flush();
  assert.deepEqual(a.got.at(-1), { t: "vouch" }, "asked to vouch at the second load");
  a.say({ t: "loaded" });
  a.say({ t: "save", state: { a: 1 } });
  a.say({ t: "send", event: "chose", data: 2 });
  a.say({ t: "bogus" });
  await flush();
  a.clock.advance(G.LOADED_MS * 2);
  assert.deepEqual(a.ends, [], "vouched for");
  assert.deepEqual(a.said, [{ t: "save", state: { a: 1 } }, { t: "send", event: "chose", data: 2 }]);
  a.link.pick(false);
  await flush();
  assert.deepEqual(a.got.at(-1), { t: "pick", on: false });
  a.say({ t: "leave" });
  await flush();
  assert.deepEqual(a.ends, [V.LEFT]);
  assert.equal(a.ch.port2.closed, true, "its port closed");
  assert.equal(a.frame.count("load"), 0, "its loads no longer heard");

  // The wipe: told at once by the bridge, whether or not the second load came.
  const b = mk();
  b.load();
  b.hello();
  b.say({ t: "save", state: 1 });
  b.say({ t: "reset" });
  b.say({ t: "save", state: 2 });
  await flush();
  assert.deepEqual(b.ends, [G.LOAD_ENDS.reset]);
  assert.deepEqual(b.said, [{ t: "save", state: 1 }], "nothing heard after it");

  // A second load nothing vouches for (its document wiped and navigated away before its own load): ended at the wait.
  const c = mk({ loadedMs: 1000 });
  c.load();
  c.hello();
  c.load();
  await flush();
  c.clock.advance(999);
  assert.deepEqual(c.ends, []);
  c.clock.advance(1);
  assert.deepEqual(c.ends, [G.LOAD_ENDS.unvouched]);

  // A third load, at once; a `loaded` before it was asked for is not taken for the vouch.
  const d = mk({ loadedMs: 1000 });
  d.hello();
  d.say({ t: "loaded" });
  await flush();
  d.load();
  d.load();
  d.clock.advance(1000);
  assert.deepEqual(d.ends, [G.LOAD_ENDS.unvouched], "an unasked loaded vouches for nothing");
  const e = mk();
  e.load();
  e.load();
  e.load();
  assert.deepEqual(e.ends, [G.LOAD_ENDS.another]);

  // Stopped by the app (a new frame, the view gone): its port closed, nothing more heard or ended.
  const f = mk();
  f.hello();
  f.link.stop();
  f.load();
  f.load();
  f.say({ t: "save", state: 3 });
  await flush();
  f.clock.advance(G.LOADED_MS);
  assert.deepEqual([f.ends, f.said], [[], []]);
  assert.equal(f.ch.port2.closed, true);
});

// A clock moved a second at a time, as a real one runs: a wait counted in seconds sees each.
const seconds = (clock, n) => {
  for (let i = 0; i < n; i++) clock.advance(1000);
};

test("watchUnload, put away and back with no pageshow: its excuse ends a second after the return, never while hidden", () => {
  const mk = () => {
    const clock = fakeClock();
    const ear = new Target();
    const doc = (ear.document = Object.assign(new Target(), { visibilityState: "visible" }));
    const w = G.watchUnload({ ear, clock, end: () => {}, ask: () => false });
    const say = (type, target = ear) => ear.dispatchEvent(Object.assign(new FakeEvent(type), { target }));
    const show = (v) => ((doc.visibilityState = v), doc.dispatchEvent(new FakeEvent("visibilitychange")));
    return { clock, ear, doc, w, say, show };
  };
  const returns = { visible: (s) => s.show("visible"), focus: (s) => ((s.doc.visibilityState = "visible"), s.say("focus")) };
  for (const [how, back] of Object.entries(returns)) {
    for (const heard of [true, false]) {
      const s = mk();
      s.say("pagehide");
      s.show("hidden");
      s.say("focus");
      s.say("focus", new Target());
      assert.equal(s.clock.pending, 0, "hiding, or a focus while hidden, is no return");
      s.clock.advance(60_000);
      back(s);
      s.clock.advance(0);
      s.clock.advance(G.UNLOAD_SETTLE_MS - 1);
      // Said again: no second more.
      s.say("focus");
      s.show("visible");
      if (heard) assert.equal(s.w.excuses(), true, `${how}: the one said as it was put away, heard only now`);
      else {
        s.clock.advance(1);
        assert.equal(s.w.excuses(), false, `${how}: settled, a navigation is its own`);
      }
      s.w.stop();
      assert.deepEqual([s.ear.count("focus"), s.doc.count("visibilitychange"), s.clock.pending], [0, 0, 0]);
    }
  }
  // An element's focus is not the window's.
  const el = mk();
  el.say("pagehide");
  el.say("focus", new Target());
  assert.equal(el.clock.pending, 0);
});

test("watchUnload, watched: asked every 5 s with no leave excused; ended only after 20 s of silence while the app is seen", () => {
  assert.equal(G.SILENT_WAIT_S * 1000, G.LOADED_MS, "a page that runs may be busy as long as one that starts");
  const mk = ({ shown = "visible" } = {}) => {
    const clock = fakeClock();
    const ear = new Target();
    const doc = Object.assign(new Target(), { visibilityState: shown });
    ear.document = doc;
    const s = { clock, ear, doc, asks: 0, ends: [], vouched: true, answers: true };
    s.w = G.watchUnload({ ear, clock, end: (d) => s.ends.push(d), ask: () => s.vouched && (s.asks++, s.answers && s.w.heard(), true) });
    s.show = (v) => ((doc.visibilityState = v), doc.dispatchEvent(new FakeEvent("visibilitychange")));
    s.say = (type) => ear.dispatchEvent(new FakeEvent(type));
    return s;
  };

  // Never watched: never asked.
  const none = mk();
  seconds(none.clock, 60);
  assert.deepEqual([none.asks, none.clock.pending], [0, 0]);

  // Answering: asked after a second, then every 5 s, for as long as it lives.
  const a = mk();
  a.w.watch();
  seconds(a.clock, 596);
  assert.deepEqual([a.asks, a.ends], [120, []]);
  // Busy for 19 s, asked again each second meanwhile; then it answers, and is asked every 5 s as before.
  a.answers = false;
  seconds(a.clock, 5 + 19);
  assert.deepEqual(a.ends, [], "a page busy with its own work is not ended");
  a.answers = true;
  a.w.heard();
  const before = a.asks;
  seconds(a.clock, 50);
  assert.deepEqual([a.asks - before, a.ends], [10, []]);
  // Silent for good: ended 20 s after the ask it never answered, once, nothing left to run.
  a.answers = false;
  seconds(a.clock, 5 + 19);
  assert.deepEqual(a.ends, []);
  seconds(a.clock, 1);
  assert.deepEqual([a.ends, a.clock.pending], [[G.SILENT], 0]);
  a.w.watch();
  a.w.heard();
  seconds(a.clock, 60);
  assert.deepEqual([a.ends, a.clock.pending], [[G.SILENT], 0], "ended once; watched no more");

  // Its second load never vouched for (a page that went before its own load may never have one): the same wait.
  const u = mk();
  u.vouched = false;
  u.w.watch();
  seconds(u.clock, 15);
  u.w.watch();
  seconds(u.clock, 19);
  assert.deepEqual(u.ends, [], "its load gives it the whole wait again");
  seconds(u.clock, 1);
  assert.deepEqual([u.ends, u.asks], [[G.SILENT], 0], "ended with nothing it could have been asked");

  // The tab hidden, or the app put away: nothing asked or waited for, however long; seen again, asked at once, its wait going
  // on from where it was with 5 s of it left at least.
  const putAway = (s) => (s.show("hidden"), s.say("pagehide"));
  for (const [away, back] of [
    [(s) => s.show("hidden"), (s) => s.show("visible")],
    [(s) => s.say("pagehide"), (s) => s.say("pageshow")],
    // A return said with no `pageshow` (iOS Safari, a home-screen app).
    [putAway, (s) => s.show("visible")],
    [putAway, (s) => ((s.doc.visibilityState = "visible"), s.say("focus"))],
  ]) {
    const h = mk();
    h.answers = false;
    h.w.watch();
    seconds(h.clock, 15);
    away(h);
    const asks = h.asks;
    seconds(h.clock, 3600);
    assert.deepEqual([h.asks - asks, h.ends], [0, []]);
    back(h);
    assert.equal(h.asks - asks, 1);
    // 14 s of its silence gone (the first of the 15 only asks): 6 left.
    seconds(h.clock, 5);
    assert.deepEqual(h.ends, []);
    seconds(h.clock, 1);
    assert.deepEqual([h.ends, h.clock.pending], [[G.SILENT], 0]);

    // Away every so often, however often: a page that hangs is ended after 20 s of being seen, and 5 more at most.
    for (const every of [1, 2, 4, 5, 7, 18, 19]) for (const vouched of [true, false]) {
      const o = mk();
      o.answers = false;
      o.vouched = vouched;
      o.w.watch();
      let seen = 0;
      while (!o.ends.length && seen < 200) {
        seconds(o.clock, 1);
        if (++seen % every || o.ends.length) continue;
        away(o);
        seconds(o.clock, 30);
        back(o);
      }
      assert.deepEqual(o.ends, [G.SILENT]);
      assert.ok(seen >= 20 && seen <= 25, `away every ${every} s: ended after ${seen} s of being seen`);
    }

    // One that only needs a moment each time it is seen again is never ended: each answer ends the silence.
    const m = mk();
    m.w.watch();
    for (let i = 0; i < 50; i++) {
      m.answers = false;
      seconds(m.clock, 19);
      away(m);
      seconds(m.clock, 600);
      back(m);
      seconds(m.clock, 4);
      m.answers = true;
      m.w.heard();
    }
    assert.deepEqual(m.ends, []);
    // Its answer come while the app is away counts, and one it was not asked for does not.
    m.answers = false;
    seconds(m.clock, 5 + 19);
    away(m);
    m.w.heard();
    m.w.heard();
    back(m);
    seconds(m.clock, 19);
    assert.deepEqual(m.ends, []);
    seconds(m.clock, 1);
    assert.deepEqual(m.ends, [G.SILENT]);

    // After an excused `leave`, the same of its shorter wait: 5 s, and 5 more at most.
    const e = mk();
    e.answers = false;
    e.w.watch();
    e.say("beforeunload");
    assert.equal(e.w.excuses(), true);
    let seen = 0;
    while (!e.ends.length && seen < 200) {
      seconds(e.clock, 1);
      if (++seen % 4 || e.ends.length) continue;
      away(e);
      seconds(e.clock, 30);
      back(e);
    }
    assert.deepEqual([e.ends, seen], [[G.SILENT], 9]);
  }
  // Its own load while the app is away gives it the whole wait again, as one while it is seen does.
  const w = mk();
  w.vouched = false;
  w.w.watch();
  seconds(w.clock, 19);
  w.show("hidden");
  w.w.watch();
  w.show("visible");
  seconds(w.clock, 19);
  assert.deepEqual(w.ends, []);
  seconds(w.clock, 1);
  assert.deepEqual(w.ends, [G.SILENT]);
  // Watched while hidden from the start: asked once seen.
  const l = mk({ shown: "hidden" });
  l.w.watch();
  seconds(l.clock, 60);
  assert.deepEqual([l.asks, l.clock.pending], [0, 0]);
  l.show("visible");
  assert.equal(l.asks, 1);

  // A machine asleep for an hour spends one second of the wait.
  const z = mk();
  z.answers = false;
  z.w.watch();
  seconds(z.clock, 1);
  z.clock.advance(3600_000);
  seconds(z.clock, 18);
  assert.deepEqual(z.ends, []);
  seconds(z.clock, 1);
  assert.deepEqual(z.ends, [G.SILENT]);

  // A `leave` excused meanwhile: the shorter wait, from then, and the same word: nothing was said since.
  const d = mk();
  d.answers = false;
  d.w.watch();
  seconds(d.clock, 10);
  d.say("beforeunload");
  assert.equal(d.w.excuses(), true);
  seconds(d.clock, 4);
  assert.deepEqual(d.ends, []);
  seconds(d.clock, 1);
  assert.deepEqual(d.ends, [G.SILENT]);

  const s = mk();
  s.w.watch();
  s.w.stop();
  s.w.watch();
  seconds(s.clock, 60);
  assert.deepEqual([s.asks, s.ends, s.clock.pending], [0, [], 0], "stopped: asked no more");
});

test("linkView: watched from its first load; a view that goes silent is ended, before its hello, before its own load or after it", async () => {
  const mk = (answers) => {
    const clock = fakeClock();
    const ear = new Target();
    const frame = Object.assign(new Target(), { contentWindow: { id: "frame" } });
    const s = { clock, frame, asks: 0, ends: [], answers };
    const ch = new FakeChannel();
    // As the bridge answers, heard at once.
    ch.port2.postMessage = (m) => m.t === "vouch" && (s.asks++, s.answers && ch.port2.onmessage({ data: { t: "loaded" } }));
    s.link = V.linkView({ frame, token: TOKEN, ear, clock, onMessage() {}, onEnd: (d) => s.ends.push(d) });
    s.hello = () => ear.dispatchEvent(new FakeEvent("message", { source: frame.contentWindow, data: { pill: TOKEN, t: "hello" }, ports: [ch.port2] }));
    s.load = () => frame.dispatchEvent(new FakeEvent("load"));
    return s;
  };
  // Hung in its first task, its hello never heard: nothing to ask, and ended all the same.
  const mute = mk(true);
  seconds(mute.clock, 60);
  assert.deepEqual(mute.ends, [], "not loaded at all: its caller's to time out");
  mute.load();
  seconds(mute.clock, 19);
  assert.deepEqual(mute.ends, []);
  seconds(mute.clock, 1);
  assert.deepEqual([mute.asks, mute.ends], [0, [G.SILENT]]);
  const early = mk(true);
  early.load();
  seconds(early.clock, 19);
  assert.deepEqual([early.asks, early.ends], [0, []]);
  early.hello();
  early.load();
  seconds(early.clock, 120);
  assert.deepEqual(early.ends, []);
  assert.ok(early.asks >= 20, `asked all along: ${early.asks}`);
  early.answers = false;
  seconds(early.clock, 5 + 20);
  assert.deepEqual(early.ends, [G.SILENT]);
  // Gone before its own load: no second load ever comes.
  const gone = mk(false);
  gone.load();
  gone.hello();
  seconds(gone.clock, 19);
  assert.deepEqual(gone.ends, []);
  seconds(gone.clock, 1);
  assert.deepEqual([gone.ends, gone.asks], [[G.SILENT], 0]);
  // Its second load unanswered is still told as that.
  const un = mk(false);
  un.load();
  un.hello();
  seconds(un.clock, 10);
  un.load();
  seconds(un.clock, 20);
  assert.deepEqual(un.ends, [G.LOAD_ENDS.unvouched]);
  // Let go of by the app: asked no more.
  const off = mk(true);
  off.load();
  off.hello();
  off.load();
  off.link.stop();
  const asks = off.asks;
  seconds(off.clock, 60);
  assert.deepEqual([off.asks - asks, off.ends, off.clock.pending], [0, [], 0]);
});

await suite("compiled", { guardSource: G.guardSource, viewPage: V.viewPage, framePage: F.framePage, readReply: F.readReply });

// The same, from the bundle the app ships: Vite's production build, minified.
const dir = mkdtempSync(join(tmpdir(), "pill-guard-min-"));
const entry = join(dir, "entry.ts");
const src = (p) => JSON.stringify(resolve(HERE, "../src", p));
writeFileSync(entry, `export { guardSource } from ${src("shell/frameGuard.ts")};\nexport { viewPage } from ${src("viz/view.ts")};\nexport { framePage, readReply } from ${src("wiki/diagramFrame.ts")};\n`);
const { build } = await import("vite");
const out = await build({
  configFile: false,
  logLevel: "silent",
  root: resolve(HERE, ".."),
  build: { write: false, minify: true, target: "es2022", lib: { entry, formats: ["es"], fileName: "guard" } },
});
const chunk = (Array.isArray(out) ? out[0] : out).output.find((o) => o.type === "chunk");
const file = join(dir, "guard.mjs");
writeFileSync(file, chunk.code);
const min = await import(pathToFileURL(file).href);
assert.equal(typeof min.guardSource, "function");
await suite("minified build", min);

test("an end for no answer alone is told from one of a page that left, was wiped or loaded another document", () => {
  assert.deepEqual([G.SILENT, G.LOAD_ENDS.unvouched].map(G.endedSilent), [true, true]);
  const { unvouched, ...rest } = G.LOAD_ENDS;
  assert.ok(Object.keys(rest).length >= 2);
  for (const why of [G.LEFT, ...Object.values(rest), ""]) assert.equal(G.endedSilent(why), false, why);
});
