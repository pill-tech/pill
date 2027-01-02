// Mobile M7A: the app back in front wakes the device's copy at once (`platform/bridgeRuntime.ts` `wake`, before
// anything else goes out on the line), the app's one Back (`route.ts` `back`, `parentOf`) and the swipe in from the
// left edge and Android's system Back that take it (`shell/swipeBack.ts`), and the native shells' wiring held to it.
// Pure: no page, no hub, no device.
//
//   node --test test/mobile-bg-sync-swipe.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const MOBILE = resolve(SRC, "../../../mobile");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const native = (path) => readFileSync(resolve(MOBILE, path), "utf8");

// What `route.ts` reads of the page when it loads: an address, a phone-wide window, and a browser's history as a stack
// of entries that `go(n)` moves through and tells of as a hash change (every write logged in `entries`).
const entries = [];
const listeners = {};
let stack = [{ state: null, url: "#/" }];
let at = 0;
globalThis.location = { hash: "#/" };
const moveTo = (i) => {
  at = i;
  globalThis.location.hash = stack[at].url;
  for (const f of listeners.popstate ?? []) f();
  for (const f of listeners.hashchange ?? []) f();
};
globalThis.history = {
  get state() {
    return stack[at].state;
  },
  get length() {
    return stack.length;
  },
  pushState: (s, _t, url) => {
    entries.push(["push", url]);
    stack.splice(at + 1, Infinity, { state: s, url });
    at = stack.length - 1;
    globalThis.location.hash = url;
  },
  replaceState: (s, _t, url) => {
    entries.push(["replace", url]);
    stack[at] = { state: s, url };
    globalThis.location.hash = url;
  },
  go: (n) => (entries.push(["go", n]), moveTo(at + n)),
  back: () => (entries.push(["go", -1]), moveTo(at - 1)),
};
globalThis.window = { matchMedia: () => ({ matches: true, addEventListener() {} }), addEventListener: (type, f) => (listeners[type] ??= []).push(f) };
globalThis.performance ??= { now: () => 0 };
// Node has no KeyboardEvent: Escape is told with one where the page has it.
globalThis.KeyboardEvent ??= class KeyboardEvent extends Event {
  constructor(type, init = {}) {
    super(type, init);
    this.key = init.key;
  }
};

const ROUTE_STUBS = { "./sync": "const the = () => ({ view() {} }), warm = () => {};" };
const { flush } = await import(import.meta.resolve("solid-js"));

/** `route.ts` loaded afresh on a phone, opened at `hash` with no history of its own. */
async function routeAt(hash) {
  for (const k of Object.keys(listeners)) delete listeners[k];
  stack = [{ state: null, url: hash }];
  at = 0;
  entries.length = 0;
  globalThis.location.hash = hash;
  const R = await load("route", ROUTE_STUBS);
  entries.length = 0;
  return R;
}

const [SB, RT] = await loadMany(["shell/swipeBack", "platform/bridgeRuntime"]);

// ------------------------------------------------------------------ the app's one Back

test("parentOf: the screen above, for a Back with no screen this one was opened from", async () => {
  const R = await routeAt("#/");
  const P = (project, screen) => ({ project, screen });
  assert.deepEqual(R.parentOf(R.settingsAt("notifications")), R.settingsAt(), "a Settings area: the list of areas");
  assert.deepEqual(R.parentOf(R.settingsAt("integrations", "int_1", "setup")), R.settingsAt("integrations", "int_1"), "deeper: one part up");
  assert.deepEqual(R.parentOf(R.settingsAt("integrations", "int_1")), R.settingsAt("integrations"));
  assert.equal(R.parentOf(R.settingsAt()), null, "the list itself: nothing above");
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "needs", ask: "ask_1" })), P("prj_1", { kind: "needs" }), "an ask: its Inbox");
  assert.deepEqual(R.parentOf(P(null, { kind: "needs", notice: "ntc_1" })), P(null, { kind: "needs" }), "a notice: the Inbox");
  assert.equal(R.parentOf(P(null, { kind: "needs" })), null, "Home's Inbox: a root");
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "needs" })), P("prj_1", { kind: "none" }), "a project's Inbox: the project");
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "thread", id: "thr_1", run: "run_1" })), P("prj_1", { kind: "thread", id: "thr_1" }));
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "thread", id: "thr_1", lineage: true })), P("prj_1", { kind: "thread", id: "thr_1" }));
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "thread", id: "thr_1", run: "run_1", lineage: true })), P("prj_1", { kind: "thread", id: "thr_1", run: "run_1" }), "a run's lineage: the run first");
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "thread", id: "thr_1" })), P("prj_1", { kind: "none" }), "a thread: its project's list");
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "outcome", id: "out_1", item: "itm_1" })), P("prj_1", { kind: "outcome", id: "out_1" }));
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "runs", id: "run_1" })), P("prj_1", { kind: "runs" }));
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "board", channel: "waves/active", post: "19228" })), P("prj_1", { kind: "board", channel: "waves/active" }));
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "board", channel: "waves/active" })), P("prj_1", { kind: "board" }));
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "deliverable", id: "dlv_1", view: "compare", compare: "2" })), P("prj_1", { kind: "deliverable", id: "dlv_1" }), "Compare: the Deliverable");
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "deliverable", id: "dlv_1" })), P("prj_1", { kind: "none" }), "a Deliverable: its project");
  assert.deepEqual(R.parentOf(P(null, { kind: "files", node: "nod_1", path: "/a/b.md", view: "expanded" })), P(null, { kind: "files", node: "nod_1", path: "/a/b.md" }), "Expanded: the file");
});

test("back: a Settings page opened by its address goes up to the list (#/settings/notifications -> #/settings)", async () => {
  const R = await routeAt("#/settings/notifications");
  assert.equal(R.canGoBack(), true);
  assert.equal(R.back(), true);
  assert.deepEqual(entries, [["replace", R.hashOf(R.settingsAt())]], "written over the screen's own entry (Review 1 P1-2)");
});

test("back: up through parents written over the screen's entry, so a second Back never steps down again (#/settings/notifications -> #/settings -> nothing)", async () => {
  const R = await routeAt("#/settings/notifications");
  assert.equal(R.back(), true);
  flush();
  assert.deepEqual(entries, [["replace", R.hashOf(R.settingsAt())]], "written over, never a new entry");
  assert.equal(location.hash, R.hashOf(R.settingsAt()));
  assert.equal(R.canGoBack(), false, "the list of areas: nowhere further");
  assert.equal(R.back(), false, "Android's own Back from here");
  assert.equal(entries.length, 1);
  // A run's lineage: the run, then the thread, then the project's list.
  const T = await routeAt("#/p/prj_1/t/thr_1/in/run_1/lineage");
  assert.equal(T.back(), true);
  flush();
  assert.equal(location.hash, "#/p/prj_1/t/thr_1/in/run_1");
  assert.equal(T.back(), true);
  flush();
  assert.equal(location.hash, "#/p/prj_1/t/thr_1");
  assert.equal(T.back(), true);
  flush();
  assert.equal(location.hash, "#/p/prj_1/");
  assert.equal(T.canGoBack(), false, "the project's list: a root");
  assert.ok(entries.every(([k]) => k === "replace"), `${JSON.stringify(entries)}`);
});

test("back: with the phone's drawer on screen, never through the history behind it", async () => {
  const R = await routeAt("#/p/prj_1/t/thr_1");
  R.go({ project: "prj_1", screen: { kind: "needs", ask: "ask_2" } });
  flush();
  R.setDrawer(true);
  flush();
  entries.length = 0;
  assert.equal(R.canGoBack(), false);
  assert.equal(R.back(), false, "Android puts the app in the back");
  assert.deepEqual(entries, [], "no step through the hidden history");
});

test("back: an ask opened from a notification goes to its Inbox; one opened in the app steps back to where it was", async () => {
  const R = await routeAt("#/p/prj_1/inbox/ask_1");
  assert.equal(R.back(), true);
  assert.deepEqual(entries, [["replace", "#/p/prj_1/inbox"]]);
  flush();
  // Opened from a thread in the app: Back steps back to the thread's own entry, as the browser's Back does.
  R.go({ project: "prj_1", screen: { kind: "thread", id: "thr_1" } });
  R.go({ project: "prj_1", screen: { kind: "needs", ask: "ask_2" } });
  flush();
  entries.length = 0;
  assert.equal(R.back(), true);
  assert.deepEqual(entries, [["go", -1]], "one step back, never a new entry");
  assert.equal(location.hash, "#/p/prj_1/t/thr_1");
});

test("back: on a phone, a thread with no screen it was opened from goes up to its project's list, written over; the list and Home go nowhere", async () => {
  const R = await routeAt("#/p/prj_1/t/thr_1");
  assert.equal(R.canGoBack(), true);
  assert.equal(R.back(), true);
  flush();
  assert.equal(R.drawer(), false, "never the drawer over a ghost address");
  assert.deepEqual(entries, [["replace", "#/p/prj_1/"]], "the project's own address, over the thread's entry");
  assert.equal(location.hash, "#/p/prj_1/");
  assert.equal(R.canGoBack(), false, "the project's list on screen: Back is the device's");
  assert.equal(R.back(), false);
  const H = await routeAt("#/");
  assert.equal(H.canGoBack(), false, "Home: nowhere to go back to");
  assert.equal(H.back(), false);
});

// ------------------------------------------------------------------ the swipe, read

test("swipe back: where it begins, how it is read, and how far it goes", () => {
  assert.equal(SB.EDGE_PX, 40, "a thumb's width in from the edge (#45371)");
  assert.equal(SB.armAt(390), 390 * 0.26);
  assert.equal(SB.armAt(150), 64, "64px at least");
  assert.equal(SB.armAt(1024), 120, "120px at most");
  assert.equal(SB.readMove(3, -4), "wait", "within the slop: not read yet");
  assert.equal(SB.readMove(20, 6), "swipe");
  assert.equal(SB.readMove(12, 12), "scroll", "as much down as across: the page's");
  assert.equal(SB.readMove(11, 10), "swipe", "a thumb's arc, a little more across than down (1.1)");
  assert.equal(SB.readMove(6, 30), "scroll");
  assert.equal(SB.readMove(-20, 0), "scroll", "leftward is never Back");
  assert.equal(SB.goesBack(130, 0, 390), true, "past the mark");
  assert.equal(SB.goesBack(100, 0.1, 390), false, "short and slow");
  assert.equal(SB.goesBack(45, 0.6, 390), true, "flicked");
  assert.equal(SB.goesBack(30, 2, 390), false, "a flick too short");
  assert.equal(SB.goesBack(34, 0.36, 390), true, "a short quick flick: 32px at 0.35px/ms");
  assert.equal(SB.goesBack(102, 0, 390), true, "past a quarter of a phone's width");
});

const iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1";
const ipadDesktop = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Safari/605.1.15";
const android = "Mozilla/5.0 (Linux; Android 16; Nothing Phone) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0 Mobile Safari/537.36";
test("swipe back: the apps and a touch screen's browser, never an iOS Safari tab (its own swipe goes back already)", () => {
  assert.equal(SB.swipeBackWanted("ios", { userAgent: iphone }, true), true);
  assert.equal(SB.swipeBackWanted("android", { userAgent: android }, true), true);
  assert.equal(SB.swipeBackWanted("desktop", { userAgent: ipadDesktop }, false), false);
  assert.equal(SB.swipeBackWanted("web", { userAgent: iphone, standalone: false }, true), false, "a Safari tab");
  assert.equal(SB.swipeBackWanted("web", { userAgent: ipadDesktop, maxTouchPoints: 5 }, true), false, "an iPad's Safari, which says it is a Mac");
  assert.equal(SB.swipeBackWanted("web", { userAgent: iphone, standalone: true }, true), true, "a home-screen app");
  assert.equal(SB.swipeBackWanted("web", { userAgent: android }, true), true);
  assert.equal(SB.swipeBackWanted("web", { userAgent: android }, false), false, "no touch screen");
});

// ------------------------------------------------------------------ the swipe, on a page made up

const rects = (on) => () => (on ? [{}] : []);
/** A document made up for `installSwipeBack`: its listeners, what it draws, its overlays. */
function fakeDoc() {
  const handlers = {};
  const body = { children: [], append: (el) => body.children.push(el) };
  const doc = {
    body,
    defaultView: { innerWidth: 390, getComputedStyle: () => ({ overflowX: "visible" }) },
    activeElement: null,
    overlays: [],
    querySelectorAll: () => doc.overlays,
    createElement: () => {
      const el = {
        className: "",
        dataset: {},
        attrs: {},
        style: { props: {}, setProperty: (k, v) => (el.style.props[k] = v) },
        setAttribute: (k, v) => (el.attrs[k] = v),
        append: () => {},
        remove: () => body.children.splice(body.children.indexOf(el), 1),
      };
      return el;
    },
    createElementNS: () => doc.createElement(),
    addEventListener: (type, fn, opts) => (handlers[type] ??= []).push({ fn, opts }),
    removeEventListener: (type, fn) => (handlers[type] = (handlers[type] ?? []).filter((h) => h.fn !== fn)),
    handlers,
    fire: (type, e) => [...(handlers[type] ?? [])].forEach((h) => h.fn(e)),
  };
  return doc;
}
const plain = { closest: () => null, parentElement: null, scrollLeft: 0, scrollWidth: 0, clientWidth: 0 };
function touch(type, x, y, t, { id = 1, fingers = 1, target = plain } = {}) {
  const e = {
    type,
    target,
    timeStamp: t,
    cancelable: true,
    defaultPrevented: false,
    touches: Array.from({ length: type === "touchend" || type === "touchcancel" ? fingers - 1 : fingers }, (_, k) => ({ identifier: id + k, clientX: x, clientY: y })),
    changedTouches: [{ identifier: id, clientX: x, clientY: y }],
    preventDefault: () => (e.defaultPrevented = true),
  };
  return e;
}
/** A swipe from (x, 400) through each x in `path`, one 16ms frame apart, then let go. */
function swipe(doc, x, path, opts) {
  const moves = [];
  doc.fire("touchstart", touch("touchstart", x, 400, 0, opts));
  path.forEach((px, i) => {
    const e = touch("touchmove", px, 400 + (opts?.dy ?? 0) * (i + 1), 16 * (i + 1), opts);
    doc.fire("touchmove", e);
    moves.push(e);
  });
  doc.fire("touchend", touch("touchend", path.at(-1) ?? x, 400, 16 * (path.length + 1), opts));
  return moves;
}
function installed(over = {}) {
  const doc = fakeDoc();
  const said = { back: 0, haptics: 0 };
  const off = SB.installSwipeBack({ doc, back: () => (said.back++, true), can: () => true, haptic: () => said.haptics++, ...over });
  return { doc, said, off };
}

test("swipe back: in from the edge past the mark goes back once, the page held still under it, the mark drawn and a tap as it arms", () => {
  const { doc, said, off } = installed();
  const moves = swipe(doc, 10, [20, 40, 70, 100, 130, 150, 160]);
  assert.equal(said.back, 1);
  assert.equal(said.haptics, 1, "one tap as it crossed the mark");
  assert.ok(moves.slice(1).every((e) => e.defaultPrevented), "the page does not scroll under the swipe");
  assert.equal(doc.handlers.click?.length, 1, "the release's click is swallowed");
  doc.fire("click", { stopPropagation() {}, preventDefault() {} });
  assert.equal(doc.handlers.click.length, 0, "once: the next click is the page's again");
  swipe(doc, 10, [60, 120, 180]);
  assert.equal(said.back, 2);
  const passive = doc.handlers.touchmove[0].opts;
  assert.equal(passive.passive, false, "its move listener may hold the page");
  off();
  assert.deepEqual(Object.values(doc.handlers).flat(), [], "undone, it listens to nothing");
});

test("swipe back: the mark comes in with the finger and fills once let go would go back", () => {
  const { doc } = installed();
  doc.fire("touchstart", touch("touchstart", 8, 300, 0));
  doc.fire("touchmove", touch("touchmove", 40, 300, 16));
  const mark = doc.body.children[0];
  assert.equal(mark.className, "u-swb");
  assert.equal(mark.attrs["aria-hidden"], "true");
  assert.equal(mark.style.props["--swb-y"], "300px");
  assert.ok(Number(mark.style.props["--swb-p"]) > 0 && !("armed" in mark.dataset));
  doc.fire("touchmove", touch("touchmove", 180, 300, 32));
  assert.equal(mark.style.props["--swb-p"], "1");
  assert.ok("armed" in mark.dataset);
  // Back under the mark: not armed, and a second tap says so.
  doc.fire("touchmove", touch("touchmove", 60, 300, 48));
  assert.ok(!("armed" in mark.dataset));
  doc.fire("touchcancel", touch("touchcancel", 60, 300, 64));
  assert.ok("out" in mark.dataset, "taken away as the touch ends");
});

test("swipe back: a short slow swipe stays; a quick flick goes back", () => {
  const short = installed();
  swipe(short.doc, 10, [20, 30, 40, 50, 55, 58, 60]);
  assert.equal(short.said.back, 0);
  const flick = installed();
  swipe(flick.doc, 10, [25, 45, 70]);
  assert.equal(flick.said.back, 1);
});

test("swipe back: begun away from the edge, mostly down, or with two fingers, it is the page's", () => {
  const far = installed();
  const moves = swipe(far.doc, 48, [60, 100, 160, 200]);
  assert.equal(far.said.back, 0);
  assert.ok(moves.every((e) => !e.defaultPrevented), "the page scrolls as ever");
  const down = installed();
  swipe(down.doc, 10, [14, 18, 22, 26], { dy: 20 });
  assert.equal(down.said.back, 0);
  const two = installed();
  swipe(two.doc, 10, [60, 120, 180], { fingers: 2 });
  assert.equal(two.said.back, 0);
});

test("swipe back: never over a sheet, a dialog or a menu, from a field or an open row, nor where Back goes nowhere", () => {
  const sheet = installed();
  sheet.doc.overlays = [{ getClientRects: rects(true) }];
  swipe(sheet.doc, 10, [60, 120, 180]);
  assert.equal(sheet.said.back, 0, "a modal sheet takes its own Back");
  const hidden = installed();
  hidden.doc.overlays = [{ getClientRects: rects(false) }];
  swipe(hidden.doc, 10, [60, 120, 180]);
  assert.equal(hidden.said.back, 1, "one not drawn is no overlay");
  const field = installed();
  swipe(field.doc, 10, [60, 120, 180], { target: { ...plain, closest: () => ({}) } });
  assert.equal(field.said.back, 0);
  const nowhere = installed({ can: () => false });
  swipe(nowhere.doc, 10, [60, 120, 180]);
  assert.equal(nowhere.said.back, 0);
  assert.equal(nowhere.doc.body.children.length, 0, "no mark drawn");
});

test("swipe back: where Back goes nowhere (a phone's root) the swipe is held from the browser's own Back, and does nothing", () => {
  const root = installed({ can: () => false });
  const moves = swipe(root.doc, 10, [14, 40, 100, 180]);
  assert.deepEqual(moves.map((e) => e.defaultPrevented), [false, true, true, true], "held from the move that reads as a swipe");
  assert.deepEqual(root.said, { back: 0, haptics: 0 });
  assert.equal(root.doc.body.children.length, 0, "no mark drawn");
  assert.equal(root.doc.handlers.click?.length ?? 0, 0, "no click taken");
  // What was never the swipe back's stays the page's: a scroll, a move from further in, a sheet over the root.
  const down = installed({ can: () => false });
  assert.ok(swipe(down.doc, 10, [14, 18, 22, 26], { dy: 20 }).every((e) => !e.defaultPrevented), "a scroll");
  const far = installed({ can: () => false });
  assert.ok(swipe(far.doc, 48, [60, 120, 200]).every((e) => !e.defaultPrevented), "away from the edge");
  const sheet = installed({ can: () => false });
  sheet.doc.overlays = [{ getClientRects: rects(true) }];
  assert.ok(swipe(sheet.doc, 10, [60, 120, 200]).every((e) => !e.defaultPrevented), "a sheet's own");
  // Read as each finger comes down: a screen pushed since goes back as ever.
  let can = false;
  const pushed = installed({ can: () => can });
  swipe(pushed.doc, 10, [60, 120, 180]);
  assert.equal(pushed.said.back, 0);
  can = true;
  swipe(pushed.doc, 10, [60, 120, 180]);
  assert.equal(pushed.said.back, 1);
});

test("swipe back: in a right-to-left page the swipe held where Back goes nowhere comes in from the right edge, leftward", () => {
  const rtl = (over) => {
    const page = installed(over);
    page.doc.documentElement = { dir: "rtl" };
    return page;
  };
  const root = rtl({ can: () => false });
  const moves = swipe(root.doc, 380, [376, 350, 290, 210]);
  assert.deepEqual(moves.map((e) => e.defaultPrevented), [false, true, true, true], "held from the move that reads as a swipe");
  assert.deepEqual(root.said, { back: 0, haptics: 0 });
  assert.equal(root.doc.body.children.length, 0, "no mark drawn");
  assert.equal(root.doc.handlers.click?.length ?? 0, 0, "no click taken");
  const none = (page, x, path, opts) => assert.ok(swipe(page.doc, x, path, opts).every((e) => !e.defaultPrevented));
  none(rtl({ can: () => false }), 380, [385, 388, 390]);
  none(rtl({ can: () => false }), 380, [376, 372, 368, 364], { dy: 20 });
  none(rtl({ can: () => false }), 10, [60, 120, 180]);
  // The same swipe is Back where there is one; left to right, the right edge is no edge of its.
  const goes = rtl();
  swipe(goes.doc, 380, [330, 270, 210]);
  assert.equal(goes.said.back, 1);
  none(installed({ can: () => false }), 380, [330, 270, 210]);
});

test("a browser with a Back of its own: a web page's off iOS, never an app's web view", () => {
  assert.equal(SB.browserSwipesBack("web", { userAgent: android }), true);
  assert.equal(SB.browserSwipesBack("web", { userAgent: iphone }), false);
  assert.equal(SB.browserSwipesBack("web", { userAgent: ipadDesktop, maxTouchPoints: 5 }), false);
  for (const kind of ["ios", "android", "desktop"]) assert.equal(SB.browserSwipesBack(kind, { userAgent: android }), false, kind);
});

/** An element a touch lands in: `is` the selectors' words it answers to, `box` its scroll. */
const inPage = (is = "", { left = 0, wide = 300, box = 300, overflowX = "visible", ...rest } = {}) => ({
  closest: () => null,
  matches: (sel) => !!is && sel.split(", ").includes(is),
  parentElement: null,
  scrollLeft: left,
  scrollWidth: wide,
  clientWidth: box,
  overflowX,
  ...rest,
});
/** A phone's root in a browser with a Back of its own. */
function browserRoot({ can = false, rtl = false } = {}) {
  const page = installed({ can: () => can, browserBack: true });
  page.doc.defaultView.getComputedStyle = (el) => ({ overflowX: el.overflowX ?? "visible" });
  if (rtl) page.doc.documentElement = { dir: "rtl" };
  return page;
}
const heldFrom = (page, x, path, opts) => swipe(page.doc, x, path, opts).map((e) => e.defaultPrevented);

test("swipe back: where Back goes nowhere, a browser's own Back is held anywhere on the screen, over a sheet and a field too, and nothing else happens", () => {
  const far = browserRoot();
  assert.deepEqual(heldFrom(far, 150, [154, 180, 260, 350]), [false, true, true, true], "past the edge");
  const sheet = browserRoot();
  sheet.doc.overlays = [{ getClientRects: rects(true) }];
  assert.deepEqual(heldFrom(sheet, 10, [60, 120, 200]), [true, true, true], "a sheet over the root, from the edge");
  assert.deepEqual(heldFrom(sheet, 150, [200, 260, 340]), [true, true, true], "and from further in");
  const field = browserRoot();
  assert.deepEqual(heldFrom(field, 10, [60, 120, 200], { target: inPage("input", { closest: () => ({}), type: "text", value: "words", contains: () => false }) }), [true, true, true], "a field not typed in");
  for (const page of [far, sheet, field]) {
    assert.deepEqual(page.said, { back: 0, haptics: 0 });
    assert.equal(page.doc.body.children.length, 0, "no mark drawn");
    assert.equal(page.doc.handlers.click?.length ?? 0, 0, "no click taken");
  }
  const rtl = browserRoot({ rtl: true });
  assert.deepEqual(heldFrom(rtl, 200, [150, 90, 40]), [true, true, true], "right to left: leftward");
  assert.deepEqual(heldFrom(rtl, 10, [60, 120, 200]), [true, true, true], "and rightward, a left-to-right browser's Back");
});

test("swipe back: held from the browser only where Back goes nowhere, and never what the finger moves", () => {
  const free = (page, x, path, opts, why) => assert.ok(heldFrom(page, x, path, opts).every((held) => !held), why);
  free(browserRoot({ can: true }), 150, [200, 260, 340], {}, "Back goes somewhere: the browser's is left to it");
  free(browserRoot(), 300, [250, 180, 100], {}, "leftward");
  free(browserRoot(), 150, [154, 158, 162, 166], { dy: 20 }, "a scroll");
  free(browserRoot(), 150, [200, 260, 340], { fingers: 2 }, "two fingers");
  const strip = (left) => ({ target: inPage("", { left, wide: 900, overflowX: "auto" }) });
  free(browserRoot(), 150, [200, 260, 340], strip(60), "a strip with more to scroll that way");
  assert.deepEqual(heldFrom(browserRoot(), 150, [200, 260, 340], strip(0)), [true, true, true], "one at its start");
  const words = (left, on = false) => {
    const el = inPage("input", { left, wide: 900, overflowX: "clip", type: "text", value: "words", contains: (x) => x === el });
    const page = browserRoot();
    if (on) page.doc.activeElement = el;
    return [page, el];
  };
  for (const left of [0, 60]) {
    const [page, target] = words(left, true);
    free(page, 150, [200, 260, 340], { target }, "the caret of a field typed in");
    const [idle, field] = words(left);
    assert.deepEqual(heldFrom(idle, 150, [200, 260, 340], { target: field }), [true, true, true], "a field not typed in: no finger scrolls its words");
  }
  for (const is of ['input[type="range"]', '[role="slider"]', "video"]) free(browserRoot(), 150, [200, 260, 340], { target: inPage(is) }, is);
  // A held press that picked words picks more of them; words picked before a quick swipe, or a rest that picked none, do not count.
  for (const [ms, isCollapsed, held] of [[SB.HELD_PRESS_MS + 1, false, false], [SB.HELD_PRESS_MS + 1, true, true], [16, false, true]]) {
    const press = browserRoot();
    press.doc.getSelection = () => ({ isCollapsed });
    press.doc.fire("touchstart", touch("touchstart", 150, 400, 0));
    const e = touch("touchmove", 200, 400, ms);
    press.doc.fire("touchmove", e);
    assert.equal(e.defaultPrevented, held, `${ms}ms, ${isCollapsed ? "nothing" : "words"} picked`);
  }
  // A drag aslant scrolls the page, more across than down as it is.
  const slant = browserRoot();
  slant.doc.fire("touchstart", touch("touchstart", 150, 400, 0));
  for (let i = 1; i <= 5; i++) {
    const e = touch("touchmove", 150 + 20 * i, 400 + 15 * i, 16 * i);
    slant.doc.fire("touchmove", e);
    assert.equal(e.defaultPrevented, false, "a scroll aslant");
  }
  // Begun askew, then down: let go of, so the page scrolls, and not taken again by the same finger.
  const askew = browserRoot();
  askew.doc.fire("touchstart", touch("touchstart", 150, 400, 0));
  const at = [[170, 410], [180, 440], [260, 450]].map(([x, y], i) => {
    const e = touch("touchmove", x, y, 16 * (i + 1));
    askew.doc.fire("touchmove", e);
    return e.defaultPrevented;
  });
  assert.deepEqual(at, [true, false, false]);
});

test("swipe back: with the focus in it, only a field of words with a caret is left to the browser; a box, a button or a select is held", () => {
  const EDITABLE = '[contenteditable]:not([contenteditable="false"])';
  const held = (is, props, focused = true) => {
    const el = inPage(is, { contains: (x) => x === el, ...props });
    const page = browserRoot();
    if (focused) page.doc.activeElement = el;
    return heldFrom(page, 150, [200, 260, 340], { target: el });
  };
  const all = [true, true, true];
  const none = [false, false, false];
  for (const type of ["text", "search", "email", "url", "tel", "number", "password"]) {
    assert.deepEqual(held("input", { type, value: "12" }), none, `${type}: its caret`);
    assert.deepEqual(held("input", { type, value: "" }), all, `${type} with nothing in it: no caret to move`);
    assert.deepEqual(held("input", { type, value: "12" }, false), all, `${type} not typed in`);
  }
  for (const type of ["checkbox", "radio", "button", "submit", "reset", "image", "color", "file", "date", "time"]) {
    assert.deepEqual(held("input", { type, value: "on" }), all, `${type}: a value and no caret`);
  }
  assert.deepEqual(held("select", { type: "select-one", value: "a" }), all, "a select");
  assert.deepEqual(held("textarea", { type: "textarea", value: "words" }), none, "a textarea");
  assert.deepEqual(held("textarea", { type: "textarea", value: "" }), all, "an empty one");
  for (const is of [EDITABLE, '[role="textbox"]']) {
    assert.deepEqual(held(is, { textContent: "words" }), none, is);
    assert.deepEqual(held(is, { textContent: "" }), all, `${is}, empty`);
  }
});

test("swipe back: a page zoomed in pans under the finger while it has more that way, and is held at its edge", () => {
  /** A 390px page zoomed to `scale`, its left `offsetLeft` out of view. */
  const zoomed = (scale, offsetLeft, rtl = false) => {
    const page = browserRoot({ rtl });
    page.doc.documentElement = { ...page.doc.documentElement, clientWidth: 390 };
    page.doc.defaultView.visualViewport = { scale, offsetLeft, width: 390 / scale };
    return page;
  };
  const right = (page) => heldFrom(page, 150, [200, 260, 340]);
  const left = (page) => heldFrom(page, 300, [250, 180, 100]);
  const all = [true, true, true];
  const none = [false, false, false];
  assert.deepEqual(right(zoomed(2, 100)), none, "more to the left: the finger pans to it");
  assert.deepEqual(right(zoomed(2, 195)), none, "from its right edge too");
  assert.deepEqual(right(zoomed(2, 0)), all, "at its left edge: nothing to pan to, so the browser's Back is held");
  assert.deepEqual(right(zoomed(2, 0.6)), all, "a rounded pixel is no room");
  assert.deepEqual(right(zoomed(1, 0)), all, "not zoomed");
  // Right to left, leftward is held too: it pans until the page's right edge.
  assert.deepEqual(left(zoomed(2, 100, true)), none, "leftward, more to the right");
  assert.deepEqual(left(zoomed(2, 195, true)), all, "leftward at its right edge");
  assert.deepEqual(right(zoomed(2, 195, true)), none, "and rightward from there");
});

test("swipe back: a strip scrolled sideways keeps a rightward move as its own scroll back", () => {
  const doc = fakeDoc();
  const strip = { closest: () => null, parentElement: null, scrollLeft: 30, scrollWidth: 600, clientWidth: 300 };
  const view = { getComputedStyle: () => ({ overflowX: "auto" }) };
  assert.equal(SB.mayStart(10, strip, doc, view), false);
  assert.equal(SB.mayStart(10, { ...strip, scrollLeft: 0 }, doc, view), true, "at its start: the swipe's");
  assert.equal(SB.mayStart(10, strip, doc, { getComputedStyle: () => ({ overflowX: "hidden" }) }), true, "not one a finger scrolls");
  assert.equal(SB.mayStart(41, null, doc, view), false, "past the edge");
  assert.equal(SB.mayStart(39, null, doc, view), true, "within EDGE_PX (40)");
  assert.equal(SB.mayStart(10, { ...strip, scrollLeft: 1 }, doc, view), true, "within a pixel of its start (a rounded scroll)");
});

/** An overlay made up for `systemBack`: on screen until `close()`, holding `inside`, closing on Escape when told to. */
function overlay({ closes = false, inside = [] } = {}) {
  const o = {
    shown: true,
    keys: [],
    isConnected: true,
    getClientRects: () => (o.shown ? [{}] : []),
    contains: (el) => el === o || inside.includes(el),
    dispatchEvent: (e) => (o.keys.push(e.key), closes && e.key === "Escape" && (o.shown = false), true),
  };
  return o;
}

test("Android's system Back: a part of a screen with a step back of its own takes it first, while it is on screen and nothing stands over it", () => {
  const doc = fakeDoc();
  const part = { isConnected: true, getClientRects: () => [{}], closest: () => null };
  let own = 0;
  let steps = 1;
  let backs = 0;
  const off = SB.holdSystemBack(() => part, () => (steps-- > 0 ? (own++, true) : false));
  const back = () => SB.systemBack(doc, () => (backs++, true));
  back();
  assert.deepEqual([own, backs], [1, 0], "its own step");
  back();
  assert.deepEqual([own, backs], [1, 1], "none left: the app's");
  steps = 9;
  const over = overlay({ closes: true });
  doc.overlays = [over];
  back();
  assert.deepEqual([own, backs, over.keys], [1, 1, ["Escape"]], "a sheet over it closes first");
  doc.overlays = [overlay({ inside: [part] })];
  back();
  assert.deepEqual([own, backs], [2, 1], "in the sheet itself, it is the part's");
  doc.overlays = [];
  part.getClientRects = () => [];
  back();
  assert.deepEqual([own, backs], [2, 2], "off screen it holds nothing");
  part.getClientRects = () => [{}];
  off();
  back();
  assert.deepEqual([own, backs], [2, 3]);
});

test("Android's system Back: a sheet on screen is closed as Escape closes it; else the app's one Back; the page's way in undone", () => {
  const doc = fakeDoc();
  const sheet = overlay({ closes: true });
  doc.overlays = [sheet];
  let backs = 0;
  assert.equal(SB.systemBack(doc, () => (backs++, true)), true);
  assert.deepEqual(sheet.keys, ["Escape"], "told at the sheet itself");
  assert.equal(backs, 0);
  doc.overlays = [];
  assert.equal(SB.systemBack(doc, () => (backs++, false)), false, "nowhere to go back to: Android's own");
  assert.equal(backs, 1);
  const win = {};
  const off = SB.installSystemBack(win, () => true);
  assert.equal(typeof win[SB.NATIVE_BACK], "function");
  assert.equal(win.pillNativeBack(), true);
  off();
  assert.equal(win.pillNativeBack, undefined);
  const offThrows = SB.installSystemBack(win, () => {
    throw new Error("not drawn yet");
  });
  assert.equal(win.pillNativeBack(), false, "a Back that fails leaves it to Android");
  offThrows();
});

test("Android's system Back: a field typed in a sheet is let go first; a sheet Escape leaves open is gone past by the next Back", () => {
  const doc = fakeDoc();
  const field = { blurred: 0, matches: (sel) => sel.includes("textarea"), blur: () => (field.blurred++, (doc.activeElement = null)) };
  const sheet = overlay({ inside: [field] });
  doc.overlays = [sheet];
  doc.activeElement = field;
  let backs = 0;
  const later = [];
  const after = (ms, fn) => later.push([ms, fn]);
  assert.equal(SB.systemBack(doc, () => (backs++, true), after), true, "the first Back is the sheet's");
  assert.equal(field.blurred, 1, "the note field let go, so the sheet's Escape is not a keystroke in it");
  assert.deepEqual(sheet.keys, ["Escape"], "told at the sheet: focus left the field");
  assert.equal(backs, 0);
  assert.equal(later[0][0], SB.CLOSE_CHECK_MS);
  later[0][1]();
  assert.equal(SB.systemBack(doc, () => (backs++, true), after), true, "the next Back is never swallowed");
  assert.equal(backs, 1, "it goes past the sheet that would not close, to the app's one Back");
  assert.deepEqual(sheet.keys, ["Escape"], "no second Escape into it");
  // One that closed by the check: the next Back is a fresh one again.
  const closing = overlay();
  doc.overlays = [closing];
  later.length = 0;
  assert.equal(SB.systemBack(doc, () => (backs++, true), after), true);
  closing.shown = false;
  later[0][1]();
  closing.shown = true;
  assert.equal(SB.systemBack(doc, () => (backs++, true), after), true);
  assert.equal(backs, 1, "a sheet that closed and opened again takes its Back as before");
  assert.deepEqual(closing.keys, ["Escape", "Escape"]);
});

test("Android's system Back: a view's full screen over a Reading sheet is closed first, though the sheet comes after it in the page", () => {
  const doc = fakeDoc();
  // The full screen goes through a portal; the sheet it was opened from may sit later in the page, made inert under it.
  const full = overlay({ closes: true });
  const sheet = overlay({ closes: true });
  sheet.inert = true;
  sheet.closest = (sel) => (sel === "[inert]" && sheet.inert ? sheet : null);
  doc.overlays = [full, sheet];
  let backs = 0;
  const later = [];
  const after = (ms, fn) => later.push([ms, fn]);
  assert.equal(SB.overlayOpen(doc), full, "the inert sheet is never the top one");
  assert.equal(SB.systemBack(doc, () => (backs++, true), after), true);
  assert.deepEqual(full.keys, ["Escape"], "Escape told at the full screen");
  assert.deepEqual(sheet.keys, [], "never at the sheet under it");
  // Full screen gone, the sheet is live again: the next Back closes it, never gone past as one Escape left open.
  sheet.inert = false;
  later.forEach(([, fn]) => fn());
  assert.equal(SB.systemBack(doc, () => (backs++, true), after), true);
  assert.deepEqual(sheet.keys, ["Escape"], "the next Back closes the sheet");
  assert.equal(backs, 0, "nothing went past to the app's one Back");
});

test("swipe back: a swipe whose finger was lost with no end heard never blocks the next one", () => {
  const { doc, said } = installed();
  doc.fire("touchstart", touch("touchstart", 10, 400, 0, { id: 7 }));
  doc.fire("touchmove", touch("touchmove", 60, 400, 16, { id: 7 }));
  assert.equal(doc.body.children.length, 1, "the mark is up");
  // Its target left the page: no touchend reaches the document. The next touch begins afresh.
  swipe(doc, 10, [60, 120, 180], { id: 8 });
  assert.equal(said.back, 1, "the next swipe goes back");
  assert.ok("out" in doc.body.children[0].dataset, "the lost swipe's mark taken away");
});

test("swipe back: Android's web view numbers each first finger 0 again; a lost swipe with id 0 never blocks the next id 0", () => {
  const { doc, said } = installed();
  doc.fire("touchstart", touch("touchstart", 10, 400, 0, { id: 0 }));
  doc.fire("touchmove", touch("touchmove", 60, 400, 16, { id: 0 }));
  assert.equal(doc.body.children.length, 1, "the mark is up");
  // No touchend heard; the next finger down is id 0 again, so it is in `touches` and the old check alone keeps the swipe.
  swipe(doc, 10, [60, 120, 180], { id: 0 });
  assert.equal(said.back, 1, "the next swipe goes back");
  assert.ok("out" in doc.body.children[0].dataset, "the lost swipe's mark taken away");
  // Let go elsewhere on the screen with id 0 again: a fresh touch, never the end of the earlier one.
  doc.fire("touchstart", touch("touchstart", 10, 400, 0, { id: 0 }));
  doc.fire("touchmove", touch("touchmove", 60, 400, 16, { id: 0 }));
  doc.fire("touchstart", touch("touchstart", 200, 400, 32, { id: 0 }));
  doc.fire("touchend", touch("touchend", 200, 400, 48, { id: 0 }));
  assert.equal(said.back, 1, "a touch away from the edge reusing id 0 is no swipe back");
});

test("Android's system Back: with a menu over a sheet, the menu is closed first and the sheet by the next Back", () => {
  const doc = fakeDoc();
  const sheet = overlay({ closes: true });
  const menu = overlay();
  doc.overlays = [sheet, menu];
  let backs = 0;
  const later = [];
  const after = (ms, fn) => later.push([ms, fn]);
  assert.equal(SB.overlayOpen(doc), menu, "the top one on screen");
  assert.equal(SB.systemBack(doc, () => (backs++, true), after), true);
  assert.deepEqual(menu.keys, ["Escape"], "Escape told at the menu on top");
  assert.deepEqual(sheet.keys, [], "never at the sheet under it");
  // The menu closes on the page's next turn: by the check it is gone, so nothing is marked as unclosed.
  menu.shown = false;
  later.forEach(([, fn]) => fn());
  later.length = 0;
  assert.equal(SB.systemBack(doc, () => (backs++, true), after), true);
  assert.deepEqual(sheet.keys, ["Escape"], "the next Back closes the sheet, never gone past");
  assert.equal(backs, 0);
  // A Confirm whose Escape closes the sheet beneath it instead (one fewer on screen): it is not taken as unclosed.
  const base = overlay();
  const confirm = overlay();
  doc.overlays = [base, confirm];
  later.length = 0;
  SB.systemBack(doc, () => (backs++, true), after);
  assert.deepEqual(confirm.keys, ["Escape"]);
  base.shown = false;
  later.forEach(([, fn]) => fn());
  assert.equal(later.length, 1, "no unclosed mark, so no expiry asked for");
  SB.systemBack(doc, () => (backs++, true), after);
  assert.deepEqual(confirm.keys, ["Escape", "Escape"], "the next Back still tells the Confirm");
  assert.equal(backs, 0);
});

test("Android's system Back: an overlay Escape left open is gone past only for a while; shown again later it takes Escape again", () => {
  const doc = fakeDoc();
  const sheet = overlay();
  doc.overlays = [sheet];
  let backs = 0;
  const later = [];
  const after = (ms, fn) => later.push([ms, fn]);
  SB.systemBack(doc, () => (backs++, true), after);
  assert.deepEqual(sheet.keys, ["Escape"]);
  later.shift()[1]();
  assert.equal(later.length, 1, "an expiry asked for");
  assert.equal(later[0][0], SB.UNCLOSED_TTL_MS);
  assert.ok(SB.UNCLOSED_TTL_MS > SB.CLOSE_CHECK_MS && SB.UNCLOSED_TTL_MS <= 10_000, "a few seconds");
  // Hidden by CSS (still in the page), then shown again after the TTL: its first Escape is never lost.
  later.shift()[1]();
  SB.systemBack(doc, () => (backs++, true), after);
  assert.deepEqual(sheet.keys, ["Escape", "Escape"], "Escape again once the mark expired");
  assert.equal(backs, 0);
  // An older expiry never clears a newer mark on the same overlay.
  later.length = 0;
  SB.systemBack(doc, () => (backs++, true), after);
  later.shift()[1]();
  const oldExpiry = later.shift()[1];
  backs = 0;
  // (After a Back went past it, the mark is cleared; mark it afresh.)
  doc.overlays = [];
  SB.systemBack(doc, () => (backs++, true), after);
  doc.overlays = [sheet];
  later.length = 0;
  SB.systemBack(doc, () => (backs++, true), after);
  later.shift()[1]();
  oldExpiry();
  assert.equal(SB.systemBack(doc, () => (backs++, true), after), true);
  assert.equal(backs, 2, "the fresh mark still held: the Back went past the sheet");
});

test("swipe back: a slider, a textbox or an editable of any kind keeps the touch", () => {
  const doc = fakeDoc();
  const view = { getComputedStyle: () => ({ overflowX: "visible" }) };
  const seen = [];
  const at = { ...plain, closest: (sel) => (seen.push(sel), null) };
  assert.equal(SB.mayStart(10, at, doc, view), true);
  for (const part of ['[contenteditable]:not([contenteditable="false"])', '[role="textbox"]', '[role="slider"]', '[data-sw="open"]']) assert.ok(seen[0].includes(part), part);
});



// ------------------------------------------------------------------ the runtime's wake

function runtimeOver(kind = "ios", over = {}) {
  const log = [];
  const wakes = [];
  const resume = new Set();
  const background = new Set();
  const docEvents = new Map();
  const winEvents = new Map();
  const doc = { visibilityState: "visible", hasFocus: () => true, addEventListener: (t, fn) => docEvents.set(t, fn), removeEventListener: (t) => docEvents.delete(t) };
  const platform = {
    kind,
    connectOnly: true,
    push: {
      permission: async () => "denied",
      register: async () => null,
      unregister: async () => true,
      takeQuickAnswers: async () => (log.push("drain"), []),
      notifyLocal: async () => true,
      onTokenChange: () => () => {},
    },
    share: { pending: async () => null },
    links: { launch: async () => null, onOpen: () => () => {} },
    onResume: (fn) => (resume.add(fn), () => resume.delete(fn)),
    onBackground: (fn) => (background.add(fn), () => background.delete(fn)),
  };
  const { push, ...deps } = over;
  Object.assign(platform.push, push);
  const rt = RT.startBridgeRuntime({
    platform,
    line: { sendFocus: (f) => log.push(`focus:${f}`), registerPush() {}, unregisterPush() {}, onNotify: () => () => {}, onNotifyDismiss: () => () => {} },
    askRow: async () => null,
    answer: async () => true,
    open() {},
    openShare() {},
    pair() {},
    ids: () => null,
    pushWanted: () => null,
    onCaughtUp: () => () => {},
    wake: (info) => (log.push("wake"), wakes.push(info)),
    backgrounded: () => log.push("away"),
    clock: { now: () => 0, after: () => () => {}, every: () => () => {} },
    doc,
    win: { addEventListener: (t, fn) => winEvents.set(t, fn), removeEventListener: (t) => winEvents.delete(t) },
    ...deps,
  });
  return { log, wakes, rt, doc, docEvents, winEvents, background: () => [...background].forEach((fn) => fn()), resume: (info) => [...resume].forEach((fn) => fn(info)) };
}
const settle = async () => {
  for (let i = 0; i < 6; i++) await new Promise((r) => setTimeout(r, 0));
};

test("the app back in front wakes the device's copy first, before focus and lock-screen answers go out on the line", async () => {
  const { log, rt, doc, docEvents, resume } = runtimeOver();
  await settle();
  assert.ok(!log.includes("wake"), "never woken just by starting");
  doc.visibilityState = "hidden";
  docEvents.get("visibilitychange")();
  log.length = 0;
  doc.visibilityState = "visible";
  resume();
  await settle();
  assert.equal(log[0], "wake", "the line first");
  assert.ok(log.indexOf("focus:true") > 0 && log.indexOf("drain") > 0, `then the rest: ${log}`);
  rt.stop();
});

test("back from under Notification Center while in use: the line is asked, what was answered or typed there goes, and nothing else is said again", async () => {
  for (const kind of ["ios", "android"]) {
    const looked = [];
    const replies = [{ clientMsgId: "m1", hubId: "h", channel: "In-app", text: "On my way", at: 1 }];
    const handed = [];
    const { log, wakes, rt, resume } = runtimeOver(kind, {
      ids: () => ({ hub: "h", device: "d" }),
      pushWanted: () => true,
      reply: async (r) => (handed.push(r.clientMsgId), { ok: true }),
      push: {
        permission: async () => (looked.push("permission"), "granted"),
        register: async () => (looked.push("register"), { provider: "apns", token: "tok", environment: "production", pushPub: "P".repeat(43), pushKeyId: "0123456789abcdef" }),
        quickReplies: async () => replies.splice(0),
        quickRepliesDone: async () => {},
      },
    });
    await settle();
    assert.deepEqual(looked, ["permission", "register"], `${kind}: registered as it starts`);
    log.length = 0;
    looked.length = 0;
    handed.length = 0;
    replies.push({ clientMsgId: "m2", hubId: "h", channel: "In-app", text: "Yes", at: 2 });
    resume({ fromBackground: false });
    await settle();
    assert.deepEqual(wakes, [{ fromBackground: false }], `${kind}: how it came back reaches the line`);
    assert.equal(log[0], "wake");
    assert.ok(log.includes("drain"), `${kind}: a quick answer given there is taken`);
    assert.deepEqual(handed, ["m2"], `${kind}: a quick reply typed there is handed over`);
    assert.deepEqual(log.filter((l) => l !== "wake" && l !== "drain"), [], `${kind}: no focus said again`);
    assert.deepEqual(looked, [], `${kind}: no registration looked at again`);
    // A real return does all of it.
    log.length = 0;
    resume({ fromBackground: true });
    await settle();
    assert.deepEqual(wakes.at(-1), { fromBackground: true });
    assert.deepEqual(looked, ["permission", "register"], `${kind}: a real return registers anew`);
    rt.stop();
  }
});

test("back from under the shade that took the focus away: in use again, as on any return", async () => {
  const { log, rt, doc, winEvents, resume } = runtimeOver("android");
  await settle();
  doc.hasFocus = () => false;
  winEvents.get("blur")();
  assert.equal(rt.focused(), false);
  log.length = 0;
  resume({ fromBackground: false });
  await settle();
  assert.equal(rt.focused(), true);
  assert.ok(log.includes("focus:true") && log.includes("drain"), `${log}`);
  rt.stop();
});

test("put away as the app says it, its page still visible or still hidden: the copy is told, the screen in use no more, and the next resume is a return", async () => {
  for (const kind of ["ios", "android"]) {
    for (const page of ["visible", "hidden"]) {
      const { log, rt, doc, docEvents, winEvents, background, resume } = runtimeOver(kind);
      await settle();
      if (page === "hidden") {
        doc.visibilityState = "hidden";
        docEvents.get("visibilitychange")();
        resume({ fromBackground: true });
        await settle();
      }
      log.length = 0;
      background();
      assert.equal(log[0], "away", `${kind}, ${page}`);
      assert.equal(rt.focused(), false, `${kind}, ${page}`);
      // Nothing the web view says of its focus on the way out puts it back in use.
      winEvents.get("blur")();
      rt.refreshFocus();
      assert.equal(rt.focused(), false, `${kind}, ${page}`);
      doc.visibilityState = "visible";
      log.length = 0;
      // Even one said as a glance: it was put away.
      resume({ fromBackground: false });
      await settle();
      assert.equal(rt.focused(), true, `${kind}, ${page}`);
      assert.ok(log.includes("focus:true"), `${kind}, ${page}: ${log}`);
      rt.stop();
      log.length = 0;
      background();
      assert.deepEqual(log, [], "let go with the runtime");
    }
  }
});

test("a home-screen app put away and back with `focus` alone is in use again", async () => {
  const { rt, doc, docEvents, winEvents, background } = runtimeOver("web");
  await settle();
  doc.visibilityState = "hidden";
  docEvents.get("visibilitychange")();
  background();
  assert.equal(rt.focused(), false);
  winEvents.get("focus")();
  assert.equal(rt.focused(), false, "not while the page says hidden");
  doc.visibilityState = "visible";
  winEvents.get("focus")();
  assert.equal(rt.focused(), true);
  rt.stop();
});

test("a wake that fails (the copy not started yet) never stops the resume's own work", async () => {
  const { log, rt, resume } = runtimeOver("android", { wake: () => {
    throw new Error("not started");
  } });
  await settle();
  log.length = 0;
  resume();
  await settle();
  assert.ok(log.includes("drain"));
  rt.stop();
});

// ------------------------------------------------------------------ wiring

test("wiring: the runtime wakes the sync client on resume; Back is mounted from the shell, never from behind the lock", () => {
  const shell = source("shell/BridgeRuntime.tsx");
  assert.match(shell, /wake: \(info\) => p\.resumed\(info\),/);
  assert.match(shell, /backgrounded: \(\) => p\.backgrounded\(\),/);
  // One signal for every screen, from before the first is drawn.
  assert.match(source("main.tsx"), /\nconst stopForeground = startForeground\(started\);\n/);
  assert.match(shell, /const offLock = followAppLock\(lock, \{ doc: document, win: window, platform \}\);/, "the App lock hears every return, a glance too, and every word of being put away");
  assert.match(shell, /installSwipeBack\(\{ back, can: \(\) => !lock\.state\(\)\.locked && canGoBack\(\), browserBack: browserSwipesBack\(platform\.kind, navigator\), haptic: \(\) => void platform\.haptics\.impact\("light"\), peekSide: \(\) => peeksSide\(props\.side\), label: swipeLabel, onPeek: props\.onPeek, leftRow: swipeLeftRow \}\)/);
  assert.match(shell, /installSystemBack\(window, \(\) => !lock\.state\(\)\.locked && systemBack\(document, back\)\)/);
  assert.match(shell, /offSwipe\(\);\n\s+offSystemBack\(\);/, "both undone with the app");
  assert.match(shell, /import "\.\/swipe-back\.css";/);
  assert.match(source("shell/swipe-back.css"), /\.u-swb\[data-armed\]/);
  // Line edges as they come, never held back by the resume's quiet (Review 1 P1-1).
  assert.match(shell, /onCaughtUp: \(fn\) => p\.onCaughtUp\(fn\),/);
  const sync = source("sync.ts");
  // Wave S3b: the line count also feeds the pages' epoch, and a new line reads again the lists a screen shows.
  assert.match(sync, /pill\.onLineOpen\(\(\) => \{\s*lines\+\+;\s*openedAt = Date\.now\(\);\s*setLink\(\(n\) => n \+ 1\);\s*paging\.relink\(\);\s*\}\);/);
  assert.doesNotMatch(sync, /pill\.onStatus\(\(s\) => \{[^}]*setLink/, "link is never bumped from the quiet status");
});

test("wiring: iOS keeps the web view's own back gesture off (one way back), runs a bounded grace in the back and a refresh task", () => {
  const vc = native("ios/App/App/MainViewController.swift");
  assert.match(vc, /webView\?\.allowsBackForwardNavigationGestures = false/);
  const app = native("ios/App/App/AppDelegate.swift");
  assert.match(app, /static let graceTask = "dev\.pill\.app\.sync-grace"/);
  assert.match(app, /beginBackgroundTask\(withName: BackgroundSync\.graceTask\)/);
  assert.match(app, /endBackgroundTask\(/);
  assert.match(app, /BGTaskScheduler\.shared\.register\(forTaskWithIdentifier: BackgroundSync\.refreshTask/);
  assert.match(app, /BGAppRefreshTaskRequest\(identifier: BackgroundSync\.refreshTask\)/);
  assert.match(app, /guard PillLinks\.shared\.plugin != nil else \{\s*task\.setTaskCompleted\(success: false\)\s*return\s*\}\s*scheduleRefresh\(\)/, "a page-less wake asks for no next one");
  assert.doesNotMatch(app, /AVAudioSession|CLLocationManager|playsInSilentMode/, "no audio or location to stay awake");
  const plist = native("ios/App/App/Info.plist");
  assert.match(plist, /<key>UIBackgroundModes<\/key>\s*<array>\s*<string>fetch<\/string>\s*<string>remote-notification<\/string>\s*<\/array>/);
  assert.match(plist, /<key>BGTaskSchedulerPermittedIdentifiers<\/key>\s*<array>\s*<string>dev\.pill\.app\.sync<\/string>\s*<\/array>/);
  assert.match(plist, /<key>UIStatusBarStyle<\/key>\s*<string>UIStatusBarStyleLightContent<\/string>/);
  const plugin = native("ios/PillNativePlugin/PillNativePlugin.swift");
  assert.match(plugin, /triggerWindowJSEvent\(eventName: "pillsyncwake"\)/);
  assert.match(plugin, /triggerWindowJSEvent\(eventName: "pillbackgroundexpiring"\)/);
  // How it came back: put away since (`didEnterBackground`), or only inactive under Notification Center.
  assert.match(plugin, /selector: #selector\(enteredBackground\(_:\)\), name: UIApplication\.didEnterBackgroundNotification/);
  assert.match(plugin, /didEnterBackground = true(?:\s*\/\/[^\n]*)*\s*notifyListeners\("background", data: \[:\]\)/, "and said at once as it is put away");
  assert.match(plugin, /notifyListeners\("resume", data: \["fromBackground": didEnterBackground\]\)\s*didEnterBackground = false/);
});

test("wiring: iOS gives the page a bounded while on the paired hub's push, and answers iOS exactly once", () => {
  const app = native("ios/App/App/AppDelegate.swift");
  const start = app.indexOf("didReceiveRemoteNotification userInfo");
  assert.notEqual(start, -1, "the push handler is there");
  const end = app.indexOf("\n    }\n", start); // its own closing brace, at a method's indent
  assert.ok(end > start, "and its end is found");
  const push = app.slice(start, end);
  assert.match(push, /guard dismiss != nil \|\| PushInbox\.isFromPairedHub\(userInfo, store: AppGroupKeychain\.shared\) else \{\s*completionHandler\(\.noData\)\s*return\s*\}/, "another hub's push, or none paired: nothing is woken");
  assert.equal((push.match(/completionHandler\(/g) ?? []).length, 2, "answered by the guard, or by the one guarded finish");
  assert.match(push, /let catchesUp = PillLinks\.shared\.plugin != nil && application\.applicationState != \.active/, "in front, the page is awake already: neither woken nor waited for");
  assert.match(push, /if catchesUp \{ NotificationCenter\.default\.post\(name: BackgroundSync\.wake, object: nil\) \}/);
  assert.match(push, /guard !finished else \{ return \}\s*finished = true\s*latest\?\.cancel\(\)\s*latest = nil\s*completionHandler\(catchesUp \|\| dismiss != nil \? \.newData : \.noData\)/, "nothing done: no data");
  assert.match(push, /let end = DispatchWorkItem\(block: finish\)\s*latest = end\s*DispatchQueue\.main\.asyncAfter\(deadline: \.now\(\) \+ BackgroundSync\.pushFor, execute: end\)/, "whatever happens, by then");
  const most = Number(app.match(/static let pushFor: TimeInterval = (\d+)/)?.[1]);
  assert.ok(most > 0 && most <= 10, `well inside iOS's 30 s: ${most}`);
});

test("wiring: Android takes its system Back into the page, keeps the web view's timers, and refreshes on a periodic worker", () => {
  // All in the plugin and the worker: MainActivity.kt stays as it was (the safe-area wave's).
  const plugin = native("android/app/src/main/java/dev/pill/app/PillNativePlugin.kt");
  assert.match(plugin, /activity\.onBackPressedDispatcher\.addCallback\(activity, systemBack\)/);
  assert.match(plugin, /window\.pillNativeBack/);
  assert.match(plugin, /activity\.moveTaskToBack\(true\)/);
  assert.match(plugin, /override fun handleOnPause\(\) \{\s*super\.handleOnPause\(\)\s*getBridge\(\)\?\.webView\?\.resumeTimers\(\)/);
  assert.match(plugin, /BackgroundSync\.schedule\(context\)/);
  assert.match(plugin, /override fun handleOnStop\(\) \{\s*super\.handleOnStop\(\)\s*didStop = true\s*inFront = false\s*notifyListeners\("background", JSObject\(\)\)\s*offstageLeft\(\)\s*\}/, "put away: said at once");
  assert.match(plugin, /val fromBackground = didStop\s*didStop = false\s*notifyListeners\("resume", JSObject\(\)\.put\("fromBackground", fromBackground\)\)/, "stopped since: put away; only paused: the shade over it");
  assert.doesNotMatch(native("android/app/src/main/java/dev/pill/app/MainActivity.kt"), /pillNativeBack|BackgroundSync/);
  const worker = native("android/app/src/main/java/dev/pill/app/SyncWorker.kt");
  assert.match(worker, /ExistingPeriodicWorkPolicy\.KEEP/);
  assert.match(worker, /NetworkType\.CONNECTED/);
  assert.match(plugin, /triggerWindowJSEvent\("pillsyncwake"\)/);
  const manifest = native("android/app/src/main/AndroidManifest.xml");
  assert.match(manifest, /android:enableOnBackInvokedCallback="true"/);
  assert.match(manifest, /android:name="android\.permission\.FOREGROUND_SERVICE"\s+tools:node="remove"/, "WorkManager's foreground permission not merged in");
  assert.match(worker, /BackgroundSync\.cancel\(applicationContext\)/, "no page: no more idle wakes until the app opens");
  const ios = native("ios/App/App/AppDelegate.swift");
  assert.match(ios, /guard PillLinks\.shared\.plugin != nil else \{\s*task\.setTaskCompleted\(success: false\)/);
  assert.match(ios, /task\.expirationHandler = nil/);
});
