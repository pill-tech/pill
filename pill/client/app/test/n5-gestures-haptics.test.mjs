// Wave N5: the screen follows a swipe back 1:1 (shell/swipeBack.ts), a row swipes either way (kit/swipeRow.ts, Pin and
// Unread on its leading side, Settle or Snooze on its trailing one), and the app's micro-haptics (platform/haptics.ts):
// a tick on a picker or a tab, a detent as a gesture crosses a mark, an outcome felt as an answer or a settle lands.
//
// The pure parts and the gestures on a made-up page first (no browser); then the app on a phone under a finger.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const source = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const store = new Map();
globalThis.localStorage ??= { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };

const [SB, H] = await loadMany(["shell/swipeBack", "platform/haptics"]);
const [R] = await loadMany(["kit/swipeRow"]);
const SW = await load("shell/swipe");
const SD = await load("kit/sheetDrag");
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const S = await load("seen", {
  "solid-js": `import { createMemo, createSignal } from ${J(SOLID)};`,
  "./sync": "const send = () => ({}), status = () => null, usePicks = () => () => ({ keys: [], picked: {} }), useRows = () => () => [];",
  "./shell/grouping": "const runsNow = (t) => t.state === 'running';",
  "./ui": "const str = (v) => (v == null ? '' : String(v));",
});

// ------------------------------------------------------------------------------------------------ haptics

/** A bridge's haptics that record each call, with or without a selection tap of its own. */
function mockHaptics({ selection = true, throws = false } = {}) {
  const calls = [];
  const h = {
    impact: async (style) => {
      if (throws) throw new Error("no taptic engine");
      calls.push(["impact", style]);
    },
    notify: async (type) => calls.push(["notify", type]),
  };
  if (selection) h.selection = async () => calls.push(["selection"]);
  return { h, calls };
}

test("haptics: a tick is the bridge's selection tap, or the lightest impact on an older bridge; ticks within 24ms are one", async () => {
  let t = 1000;
  const a = mockHaptics();
  H.setHaptics({ bridge: a.h, now: () => t });
  assert.equal(H.hapticTick(), true);
  t += 10;
  assert.equal(H.hapticTick(), false, "within the cooldown");
  t += H.TICK_COOLDOWN_MS;
  assert.equal(H.hapticTick(), true);
  await sleep(0);
  assert.deepEqual(a.calls, [["selection"], ["selection"]]);
  const old = mockHaptics({ selection: false });
  H.setHaptics({ bridge: old.h, now: () => t });
  H.hapticTick();
  await sleep(0);
  assert.deepEqual(old.calls, [["impact", "light"]], "a mock bridge with no selection still taps");
  H.resetHaptics();
});

test("haptics: a detent is a light impact; an outcome is felt once however often it is said at once; nothing throws", async () => {
  let t = 0;
  const a = mockHaptics();
  const record = [];
  H.setHaptics({ bridge: a.h, now: () => t, record });
  H.hapticDetent();
  H.hapticImpact("medium");
  assert.equal(H.hapticNotify("success"), true);
  t += 20;
  assert.equal(H.hapticNotify("success"), false, "an answer sent part by part is felt once");
  assert.equal(H.hapticNotify("warning"), true, "another outcome is its own");
  t += H.NOTIFY_COOLDOWN_MS;
  assert.equal(H.hapticNotify("success"), true);
  await sleep(0);
  assert.deepEqual(a.calls, [["impact", "light"], ["impact", "medium"], ["notify", "success"], ["notify", "warning"], ["notify", "success"]]);
  assert.deepEqual(record.map((e) => e.kind), ["impact", "impact", "notify", "notify", "notify"]);
  const bad = mockHaptics({ throws: true });
  H.setHaptics({ bridge: bad.h, now: () => t });
  assert.doesNotThrow(() => H.hapticDetent(), "a rejecting bridge is let go");
  H.setHaptics({ bridge: null });
  assert.doesNotThrow(() => (H.hapticTick(), H.hapticNotify("error")), "no bridge: quiet");
  H.resetHaptics();
  // In Node there is no platform: the device's own bridge is the web's, which feels nothing, and never throws.
  assert.doesNotThrow(() => (H.hapticTick(), H.hapticDetent(), H.hapticNotify("success")));
});

test("haptics: selection is optional on the bridge, the web's does nothing, the native one falls back to a light impact", async () => {
  const types = source("platform/types.ts");
  assert.match(types, /selection\?\(\): Promise<void>;/, "optional: existing mocks (notifications, push-lifecycle) need not have it");
  assert.match(source("platform/web.ts"), /async selection\(\) \{\}/);
  const native = source("platform/native.ts");
  assert.match(native, /if \(typeof plugin\?\.hapticsSelection === "function"\) await call\("hapticsSelection"\);\s*else await call\("hapticsImpact", \{ style: "light" \}\);/);
  const [N] = await loadMany(["platform/native"]);
  const calls = [];
  const plugin = { hapticsImpact: async (a) => calls.push(["impact", a.style]) };
  const bridge = N.createNativeBridge("ios", plugin);
  await bridge.haptics.selection();
  plugin.hapticsSelection = async () => calls.push(["selection"]);
  await bridge.haptics.selection();
  assert.deepEqual(calls, [["impact", "light"], ["selection"]]);
});

// ------------------------------------------------------------------------------------------------ swipe back follows the finger

test("swipe back: the spring's time follows the finger's speed, within 140..320ms, and nothing with less motion", () => {
  assert.equal(SB.springDuration(200, 1, true), 0);
  assert.equal(SB.springDuration(200, 1, false), 200, "200px left at 1px/ms");
  assert.equal(SB.springDuration(200, 5, false), SB.SPRING_MIN_MS, "a flick: never under the floor");
  assert.equal(SB.springDuration(200, 0.1, false), SB.SPRING_MAX_MS, "a slow let go: never over the ceiling");
  assert.equal(SB.springDuration(200, 0, false), SB.SPRING_MAX_MS, "standing still");
  assert.equal(SB.springDuration(-120, -0.6, false), 200, "either way");
});

/** An element made up for the swipe back's pane and app: its dataset, style, listeners and box. */
function fakeEl(box = { left: 0, top: 0, width: 390, height: 844 }) {
  const listeners = {};
  const el = {
    dataset: {},
    attrs: {},
    style: { props: {}, setProperty: (k, v) => (el.style.props[k] = v), removeProperty: (k) => delete el.style.props[k] },
    children: [],
    className: "",
    setAttribute: (k, v) => (el.attrs[k] = v),
    append: (c) => (el.children.push(c), (c.parentElement = el)),
    remove: () => el.parentElement?.children.splice(el.parentElement.children.indexOf(el), 1),
    getBoundingClientRect: () => ({ ...box, right: box.left + box.width, bottom: box.top + box.height }),
    getClientRects: () => (box.width > 0 ? [box] : []),
    addEventListener: (t, fn) => (listeners[t] ??= []).push(fn),
    removeEventListener: (t, fn) => (listeners[t] = (listeners[t] ?? []).filter((f) => f !== fn)),
    fire: (t, e) => [...(listeners[t] ?? [])].forEach((f) => f(e)),
    listeners,
  };
  return el;
}

/** A page made up with a shell (`.app.r27` and its pane), as `trackPane` finds one. */
function shellDoc({ reduced = false, rtl = false, pane: hasPane = true } = {}) {
  const handlers = {};
  const body = fakeEl();
  const app = fakeEl();
  const pane = fakeEl({ left: 0, top: 0, width: 390, height: 844 });
  app.append(pane);
  const doc = {
    body,
    documentElement: { dir: rtl ? "rtl" : "" },
    defaultView: { innerWidth: 390, getComputedStyle: () => ({ overflowX: "visible", direction: rtl ? "rtl" : "ltr" }), matchMedia: (q) => ({ matches: reduced && /reduce/.test(q) }) },
    activeElement: null,
    querySelectorAll: (sel) => (sel === SB.PANE && hasPane ? [pane] : []),
    createElement: () => fakeEl(),
    createElementNS: () => fakeEl(),
    addEventListener: (type, fn) => (handlers[type] ??= []).push(fn),
    removeEventListener: (type, fn) => (handlers[type] = (handlers[type] ?? []).filter((f) => f !== fn)),
    fire: (type, e) => [...(handlers[type] ?? [])].forEach((f) => f(e)),
  };
  return { doc, app, pane, body };
}
const plainTarget = { closest: () => null, parentElement: null, scrollLeft: 0, scrollWidth: 0, clientWidth: 0 };
function touchEv(type, x, y, t, target = plainTarget) {
  const e = {
    type,
    target,
    timeStamp: t,
    cancelable: true,
    defaultPrevented: false,
    touches: type === "touchend" || type === "touchcancel" ? [] : [{ identifier: 1, clientX: x, clientY: y }],
    changedTouches: [{ identifier: 1, clientX: x, clientY: y }],
    preventDefault: () => (e.defaultPrevented = true),
  };
  return e;
}
function installOn(page, over = {}) {
  const said = { back: 0, haptics: 0 };
  const timers = [];
  const off = SB.installSwipeBack({ doc: page.doc, back: () => (said.back++, true), can: () => true, haptic: () => said.haptics++, after: (ms, fn) => timers.push([ms, fn]), ...over });
  return { said, timers, off };
}

test("swipe back: the pane in front follows the finger 1:1 over the dimmed screen behind it, and springs on to go back", () => {
  const page = shellDoc();
  const { said, timers } = installOn(page);
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
  page.doc.fire("touchmove", touchEv("touchmove", 185, 400, 32));
  assert.equal(page.app.dataset.swbActive, "drag", "the app says a swipe is under way");
  assert.ok("swbPane" in page.pane.dataset, "the pane in front is marked");
  assert.equal(page.pane.style.props.transform, "translate3d(175px,0,0)", "1:1 with the finger");
  const scrim = page.app.children.find((c) => c.className === "u-swb-scrim");
  const lift = page.app.children.find((c) => c.className === "u-swb-lift");
  // The room clears as the pane goes; the lift moves with it, all but whole this far in.
  assert.equal(scrim.style.props.opacity, String(Math.round((1 - 175 / 390) * 1000) / 1000));
  assert.equal(lift.style.props.transform, "translate3d(175px,0,0)");
  assert.equal(lift.style.props.opacity, String(SB.liftAt(175 / 390)));
  assert.deepEqual([0, 0.5, 1].map(SB.liftAt), [1, 0.875, 0], "whole at home, crisp halfway, none by the time it is gone");
  assert.deepEqual(page.app.style.props, {}, "nothing written on the app, which would style everything in it again");
  assert.ok(scrim && scrim.attrs["aria-hidden"] === "true", "a scrim dims what is behind");
  assert.equal(said.haptics, 1, "armed: one tap");
  page.doc.fire("touchend", touchEv("touchend", 185, 400, 48));
  assert.equal(said.back, 0, "Back waits for the spring");
  assert.equal(page.app.dataset.swbActive, "settle");
  assert.equal(page.pane.style.props.transform, "translate3d(390px,0,0)", "on to the edge");
  assert.equal(lift.style.props.opacity, "0", "its lift gone by then, so none is seen to go as the track comes off");
  assert.match(lift.style.props.transition, /^transform \d+ms [^)]*\),opacity \d+ms /, "the two together");
  const [, took, ease] = page.pane.style.props.transition.match(/^transform (\d+)ms (.*)$/);
  assert.equal(ease, SB.COMMIT_EASE);
  const ms = Number(took);
  assert.ok(ms >= SB.SPRING_MIN_MS && ms <= SB.SPRING_MAX_MS, `a spring's time: ${ms}`);
  page.pane.fire("transitionend", { target: page.pane, propertyName: "transform" });
  assert.equal(said.back, 1, "the spring's end goes back");
  assert.equal(page.app.dataset.swbActive, undefined, "and takes off all it put on the page");
  assert.equal(page.pane.dataset.swbPane, undefined);
  assert.deepEqual([page.app.style.props, page.pane.style.props], [{}, {}], "no style of its own left");
  assert.ok(!page.app.children.includes(scrim) && !page.app.children.includes(lift), "the scrim and the lift gone");
  // Its fallback timer, late: nothing more.
  timers.at(-1)[1]();
  assert.equal(said.back, 1, "once");
});

/** A phone's page made up (390x844, or `box` in a window `wide`): its list, and a dock the peek brings up unless it is there. */
function phoneDoc({ box = { left: 0, top: 0, width: 390, height: 844 }, wide = 390, docked = false, rtl = false } = {}) {
  const page = shellDoc({ rtl });
  const classed = (...names) => Object.assign(fakeEl(), { classList: { contains: (c) => names.includes(c) }, className: names.join(" ") });
  const on = new Set(["app", "r27", "phn", ...(docked ? ["dock"] : [])]);
  page.app.classList = { contains: (c) => on.has(c) };
  page.app.insertBefore = (el, at) => (page.app.children.splice(page.app.children.indexOf(at), 0, el), (el.parentElement = page.app));
  page.pane.getBoundingClientRect = () => ({ ...box, right: box.left + box.width, bottom: box.top + box.height });
  page.doc.defaultView.innerWidth = wide;
  const parts = Object.fromEntries(["sh", "rail", "col"].map((c) => [c, classed(c)]));
  for (const el of Object.values(parts)) page.app.append(el);
  const dock = classed("u-dock");
  if (docked) page.app.append(dock);
  // As the app does it: the dock drawn, and the frame saying so, in the peek's own turn.
  const onPeek = (up) => {
    if (docked) return;
    if (up) (on.add("dock"), page.app.append(dock));
  };
  return { ...page, ...parts, dock, onPeek };
}

test("swipe back on a phone: the list's own dock comes in with it and is left clean; one both screens have stands still over the sheet", () => {
  for (const docked of [false, true]) {
    const page = phoneDoc({ docked });
    const { said } = installOn(page, { peekSide: () => true, onPeek: page.onPeek });
    page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
    page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
    page.doc.fire("touchmove", touchEv("touchmove", 205, 400, 32));
    const plate = page.app.children.find((c) => c.className === "u-swb-plate");
    assert.ok(page.app.children.indexOf(plate) < page.app.children.indexOf(page.pane), "the sheet is under the pane it carries");
    assert.equal(plate.style.props.transform, "translate3d(195px,0,0)", "and goes with it");
    assert.equal(page.app.dataset.swbDock, docked ? undefined : "under", "whose the dock is, read before the peek brings it up");
    const drift = "translate3d(-46.8px,0,0)";
    assert.deepEqual([page.sh, page.rail, page.col].map((e) => e.style.props.transform), [drift, drift, drift], "24% of the window at first, closing as the pane goes");
    assert.equal(page.dock.style.props.transform, docked ? undefined : drift, "the list's dock in step with the list");
    assert.deepEqual(page.app.style.props, {}, "nothing written on the app");
    page.doc.fire("touchend", touchEv("touchend", 205, 400, 48));
    assert.equal(page.dock.style.props.transform, docked ? undefined : "translate3d(0px,0,0)", "it springs home with the list");
    page.pane.fire("transitionend", { target: page.pane, propertyName: "transform" });
    assert.equal(said.back, 1);
    // The dock and the list outlive the swipe.
    assert.deepEqual([page.pane, page.sh, page.rail, page.col, page.dock].map((e) => e.style.props), [{}, {}, {}, {}, {}], "no style of the swipe's left on any of them");
    assert.deepEqual(page.app.dataset, {}, "nor a word of it on the app");
    assert.ok(!page.app.children.some((c) => /^u-swb/.test(c.className)), "nor a layer");
  }
});

test("swipe back on a phone: the row it was opened from is lit under the pane once the list is drawn, until the swipe is off the page, whichever way it ends", () => {
  const css = globalThis.CSS;
  globalThis.CSS = { escape: (v) => v };
  try {
    for (const how of ["landed", "held", "let go short", "refused", "cancelled", "overtaken", "undone", "undone mid-spring"]) {
      const page = phoneDoc();
      const row = { dataset: {} };
      let drawn = false;
      page.app.querySelector = (q) => (drawn && q === ':scope > .col li[data-row-id="thr_1"] > .row' ? row : null);
      const lit = () => "txLeft" in row.dataset;
      const frames = [];
      if (how === "held") Object.assign(page.doc.defaultView, { location: { hash: "#/t" }, requestAnimationFrame: (fn) => frames.push(fn) });
      const { said, off } = installOn(page, {
        peekSide: () => true,
        onPeek: (on) => ((drawn = on || drawn), page.onPeek(on)),
        leftRow: () => "thr_1",
        ...(how === "refused" ? { back: () => false } : {}),
      });
      page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
      assert.equal(lit(), false, "a finger down is no swipe");
      page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
      assert.equal(lit(), true, `${how}: from the swipe's first frame, its list drawn`);
      const to = how === "let go short" ? 50 : 205;
      page.doc.fire("touchmove", touchEv("touchmove", to, 400, 300));
      assert.equal(lit(), true);
      if (how === "undone") off();
      else {
        page.doc.fire(how === "cancelled" ? "touchcancel" : "touchend", touchEv(how === "cancelled" ? "touchcancel" : "touchend", to, 400, 600));
        assert.deepEqual([page.app.dataset.swbActive, lit()], ["settle", true], `${how}: while it springs`);
        if (how === "undone mid-spring") off();
        else if (how === "overtaken") page.doc.fire("touchstart", touchEv("touchstart", 200, 400, 620));
        else page.pane.fire("transitionend", { target: page.pane, propertyName: "transform" });
        if (how === "held") {
          assert.deepEqual([page.app.dataset.swbActive, lit()], ["hold", true], "and while its Back is on its way");
          page.pane.isConnected = false;
          frames.splice(0).forEach((f) => f());
        }
      }
      assert.deepEqual([page.app.dataset.swbActive, row.dataset], [undefined, {}], `${how}: put out with the rest of it`);
      assert.equal(said.back, ["landed", "held", "overtaken"].includes(how) ? 1 : 0, how);
    }
    // Back to any other screen, a screen with no row, and a question that throws: none lit, and the swipe goes on.
    for (const [what, over, peeks] of [["no peek", { peekSide: () => false, leftRow: () => "thr_1" }, false], ["no row", { peekSide: () => true, leftRow: () => null }, true], ["a throw", { peekSide: () => true, leftRow: () => { throw new Error("x"); } }, true]]) {
      const page = phoneDoc();
      const row = { dataset: {} };
      page.app.querySelector = () => row;
      const { error } = console;
      console.error = () => {};
      try {
        installOn(page, { onPeek: page.onPeek, ...over });
        page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
        page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
      } finally {
        console.error = error;
      }
      assert.deepEqual([row.dataset, page.app.dataset.swbActive], [{}, peeks ? "drag" : undefined], what);
    }
  } finally {
    globalThis.CSS = css;
  }
});

test("swipe back on a phone on its side: past a cutout the sheet still goes the window's whole width, so none of it is left at the edge", () => {
  for (const rtl of [false, true]) {
    const page = phoneDoc({ box: { left: 59, top: 0, width: 726, height: 390 }, wide: 844, rtl });
    installOn(page, { peekSide: () => true, onPeek: page.onPeek });
    const x = (n) => (rtl ? 844 - n : n);
    page.doc.fire("touchstart", touchEv("touchstart", x(10), 200, 0));
    page.doc.fire("touchmove", touchEv("touchmove", x(30), 200, 16));
    page.doc.fire("touchmove", touchEv("touchmove", x(432), 200, 32));
    const plate = page.app.children.find((c) => c.className === "u-swb-plate");
    const lift = page.app.children.find((c) => c.className === "u-swb-lift");
    const scrim = page.app.children.find((c) => c.className === "u-swb-scrim");
    assert.equal(plate.style.props.transform, `translate3d(${rtl ? -422 : 422}px,0,0)`, "1:1 with the finger");
    assert.equal(scrim.style.props.opacity, "0.5", "halfway over the window, not over the pane");
    page.doc.fire("touchend", touchEv("touchend", x(432), 200, 48));
    for (const el of [plate, page.pane, lift]) assert.equal(el.style.props.transform, `translate3d(${rtl ? -844 : 844}px,0,0)`);
  }
});

test("swipe back: let go short, the pane springs home and nothing goes back; a spring's timer ends it should its transition never", () => {
  const page = shellDoc();
  const { said, timers } = installOn(page);
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
  page.doc.fire("touchmove", touchEv("touchmove", 60, 400, 200));
  page.doc.fire("touchend", touchEv("touchend", 60, 400, 400));
  assert.equal(page.app.dataset.swbActive, "settle");
  assert.equal(page.pane.style.props.transform, "translate3d(0px,0,0)", "home");
  assert.ok(page.pane.style.props.transition.endsWith(SB.CANCEL_EASE));
  timers.at(-1)[1]();
  assert.equal(said.back, 0);
  assert.equal(page.app.dataset.swbActive, undefined, "cleaned up by its timer");
});

test("swipe back: a new touch mid-spring finishes it first; uninstalled mid-swipe, nothing stays and nothing goes back", () => {
  const page = shellDoc();
  const { said, off } = installOn(page);
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  page.doc.fire("touchmove", touchEv("touchmove", 40, 400, 16));
  page.doc.fire("touchmove", touchEv("touchmove", 200, 400, 32));
  page.doc.fire("touchend", touchEv("touchend", 200, 400, 48));
  page.doc.fire("touchstart", touchEv("touchstart", 200, 400, 60));
  assert.equal(said.back, 1, "the spring under way went back before the next touch");
  assert.equal(page.app.dataset.swbActive, undefined);
  page.doc.fire("touchend", touchEv("touchend", 200, 400, 70));
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 100));
  page.doc.fire("touchmove", touchEv("touchmove", 60, 400, 116));
  page.doc.fire("touchmove", touchEv("touchmove", 120, 400, 132));
  assert.equal(page.app.dataset.swbActive, "drag");
  off();
  assert.equal(page.app.dataset.swbActive, undefined, "undone: the page as it was");
  assert.equal(said.back, 1);
});

test("swipe back: a Back that lands later (history.go, then hashchange) holds the pane at the edge until it has; no swipe meanwhile", () => {
  const page = shellDoc();
  const winListeners = {};
  const frames = [];
  page.doc.defaultView.location = { hash: "#/p/a/t/one" };
  page.doc.defaultView.addEventListener = (t, fn) => (winListeners[t] ??= []).push(fn);
  page.doc.defaultView.removeEventListener = (t, fn) => (winListeners[t] = (winListeners[t] ?? []).filter((f) => f !== fn));
  page.doc.defaultView.requestAnimationFrame = (fn) => frames.push(fn);
  const { said, timers } = installOn(page);
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
  page.doc.fire("touchmove", touchEv("touchmove", 200, 400, 32));
  page.doc.fire("touchend", touchEv("touchend", 200, 400, 48));
  page.pane.fire("transitionend", { target: page.pane, propertyName: "transform" });
  assert.equal(said.back, 1, "Back went out");
  assert.equal(page.app.dataset.swbActive, "hold", "the screen it leaves stays at the edge, never drawn back in place");
  assert.equal(page.pane.style.props.transform, "translate3d(390px,0,0)");
  assert.equal(page.app.children.find((c) => c.className === "u-swb-scrim").style.props.opacity, "0");
  assert.ok("swbPane" in page.pane.dataset);
  // A second swipe while it is held: nothing.
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 100));
  page.doc.fire("touchmove", touchEv("touchmove", 40, 400, 116));
  page.doc.fire("touchmove", touchEv("touchmove", 200, 400, 132));
  page.doc.fire("touchend", touchEv("touchend", 200, 400, 148));
  assert.equal(said.back, 1, "no second Back");
  assert.equal(page.app.dataset.swbActive, "hold");
  // Its frames pass with the pane still in the page: still held.
  frames.splice(0).forEach((f) => f());
  assert.equal(page.app.dataset.swbActive, "hold");
  // The Back lands: a frame on, all comes off.
  page.doc.defaultView.location.hash = "#/p/a";
  (winListeners.hashchange ?? []).forEach((f) => f());
  frames.splice(0).forEach((f) => f());
  assert.equal(page.app.dataset.swbActive, undefined, "landed: the track comes off");
  assert.equal(page.pane.dataset.swbPane, undefined);
  assert.deepEqual(winListeners.hashchange ?? [], [], "and lets the window go");
  // Its time-out after: nothing more.
  timers.forEach(([, fn]) => fn());
  assert.equal(said.back, 1);
});

test("swipe back: a popstate to a new address waits for its hashchange (WebKit paints between them); one to the same address lands it", () => {
  for (const same of [false, true]) {
    const page = shellDoc();
    const win = {};
    const frames = [];
    page.doc.defaultView.location = { hash: "#/p/a/t/one" };
    page.doc.defaultView.addEventListener = (t, fn) => (win[t] ??= []).push(fn);
    page.doc.defaultView.removeEventListener = (t, fn) => (win[t] = (win[t] ?? []).filter((f) => f !== fn));
    page.doc.defaultView.requestAnimationFrame = (fn) => frames.push(fn);
    const { said } = installOn(page);
    page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
    page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
    page.doc.fire("touchmove", touchEv("touchmove", 200, 400, 32));
    page.doc.fire("touchend", touchEv("touchend", 200, 400, 48));
    page.pane.fire("transitionend", { target: page.pane, propertyName: "transform" });
    assert.equal(page.app.dataset.swbActive, "hold");
    if (!same) page.doc.defaultView.location.hash = "#/p/a";
    (win.popstate ?? []).forEach((f) => f());
    frames.splice(0).forEach((f) => f());
    if (!same) {
      assert.equal(page.app.dataset.swbActive, "hold", "a new address: still held across the frame after popstate");
      (win.hashchange ?? []).forEach((f) => f());
      frames.splice(0).forEach((f) => f());
    }
    assert.equal(page.app.dataset.swbActive, undefined, same ? "the same address: popstate lands it" : "landed on hashchange");
    assert.deepEqual([...(win.popstate ?? []), ...(win.hashchange ?? [])], [], "both handlers let go");
    assert.equal(said.back, 1);
  }
});

test("swipe back: a held Back that never lands is let go after HOLD_MS; a pane taken out of the page lets it go at once; uninstalled, nothing stays", () => {
  for (const how of ["timeout", "removed", "uninstall"]) {
    const page = shellDoc();
    const frames = [];
    page.doc.defaultView.location = { hash: "#/x" };
    page.doc.defaultView.requestAnimationFrame = (fn) => frames.push(fn);
    const { said, timers, off } = installOn(page);
    page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
    page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
    page.doc.fire("touchmove", touchEv("touchmove", 200, 400, 32));
    page.doc.fire("touchend", touchEv("touchend", 200, 400, 48));
    page.pane.fire("transitionend", { target: page.pane, propertyName: "transform" });
    assert.equal(page.app.dataset.swbActive, "hold", how);
    if (how === "timeout") {
      const hold = timers.find(([ms]) => ms === SB.HOLD_MS);
      assert.ok(hold, "a time-out at HOLD_MS");
      hold[1]();
    } else if (how === "removed") {
      page.pane.isConnected = false;
      frames.splice(0).forEach((f) => f());
    } else off();
    assert.equal(page.app.dataset.swbActive, undefined, how);
    assert.equal(said.back, 1, how);
  }
});

test("swipe back: with less motion asked, or no pane drawn, nothing moves and Back is at once", () => {
  for (const opts of [{ reduced: true }, { pane: false }]) {
    const page = shellDoc(opts);
    const { said } = installOn(page);
    page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
    page.doc.fire("touchmove", touchEv("touchmove", 40, 400, 16));
    page.doc.fire("touchmove", touchEv("touchmove", 200, 400, 32));
    assert.equal(page.app.dataset.swbActive, undefined, J(opts));
    page.doc.fire("touchend", touchEv("touchend", 200, 400, 48));
    assert.equal(said.back, 1, `at once: ${J(opts)}`);
    assert.equal(page.body.children.find((c) => c.className === "u-swb")?.className, "u-swb", "the mark alone is drawn");
  }
});

test("swipe back: in a right-to-left page it comes in from the right edge, leftward, and the pane goes right to left", () => {
  const page = shellDoc({ rtl: true });
  const { said } = installOn(page);
  // From the left edge: nothing in a right-to-left page.
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  page.doc.fire("touchmove", touchEv("touchmove", 200, 400, 16));
  page.doc.fire("touchend", touchEv("touchend", 200, 400, 32));
  assert.equal(said.back, 0);
  page.doc.fire("touchstart", touchEv("touchstart", 380, 400, 100));
  page.doc.fire("touchmove", touchEv("touchmove", 360, 400, 116));
  page.doc.fire("touchmove", touchEv("touchmove", 200, 400, 132));
  assert.equal(page.pane.style.props.transform, "translate3d(-180px,0,0)", "the pane moves left");
  assert.ok("swbRtl" in page.app.dataset);
  const mark = page.body.children.find((c) => c.className === "u-swb");
  assert.ok("rtl" in mark.dataset, "its mark on the right");
  page.doc.fire("touchend", touchEv("touchend", 200, 400, 148));
  page.pane.fire("transitionend", { target: page.pane, propertyName: "transform" });
  assert.equal(said.back, 1);
});

test("swipe back: a strip marked data-scroll-x keeps the touch only scrolled away from its start; KEEPS_TOUCH stays as the deliverables' touch test reads it", () => {
  const doc = { querySelectorAll: () => [] };
  const view = (dir = "ltr") => ({ getComputedStyle: (el) => ({ overflowX: el.ox ?? "visible", direction: el.dir ?? dir }) });
  /** A marked strip that scrolls itself, and a touch on a line inside it (its parent the strip). */
  const marked = (scrollLeft, dir) => ({ scrollLeft, scrollWidth: 600, clientWidth: 300, ox: "auto", dir, parentElement: null, closest: () => null });
  const on = (el) => ({ closest: (sel) => (sel === "[data-scroll-x]" ? el : null), parentElement: el, scrollLeft: 0, scrollWidth: 0, clientWidth: 0 });
  // A code block, a table or a chip strip at its start: a move toward its start is nothing of the strip's (#45371).
  assert.equal(SB.mayStart(10, on(marked(0)), doc, view()), true, "at its start: the swipe's");
  assert.equal(SB.mayStart(10, on(marked(1)), doc, view()), true, "within a pixel of it");
  assert.equal(SB.mayStart(10, on(marked(40)), doc, view()), false, "scrolled away: its own scroll back");
  assert.equal(SB.mayStart(10, on(marked(-40, "rtl")), doc, view()), false, "a right-to-left strip, read in its own direction, scrolled away (counting down)");
  assert.equal(SB.mayStart(10, on(marked(0, "rtl")), doc, view()), true, "a right-to-left strip at its start");
  assert.equal(SB.mayStart(10, on(marked(-40, "ltr")), doc, view("rtl"), true), true, "a left-to-right island in a right-to-left page: its own direction, at its start");
  assert.equal(SB.mayStart(10, { ...on(marked(0)), closest: (sel) => (sel.includes("[data-no-swipe-back]") ? {} : null) }, doc, view()), false, "marked data-no-swipe-back: never");
  assert.equal(SB.mayStart(10, { ...on(null), closest: () => null, parentElement: null }, doc, view()), true);

  // Review 1 P1-2: Pierre's code and diff views draw their scroller in an open shadow root. The event's target is the
  // marked host (scrollLeft 0, never wider than its box); the composed path reaches the scroller inside.
  const host = { scrollLeft: 0, scrollWidth: 300, clientWidth: 300, parentElement: null, closest: (sel) => (sel === "[data-scroll-x]" ? host : null) };
  const code = (scrollLeft) => ({ scrollLeft, scrollWidth: 900, clientWidth: 300, ox: "auto", parentElement: null, closest: () => null });
  const line = { scrollLeft: 0, scrollWidth: 0, clientWidth: 0, parentElement: null, closest: () => null };
  const root = {}; // a ShadowRoot in the path: no element, passed over
  assert.equal(SB.mayStart(10, host, doc, view(), false, [line, code(120), root, host]), false, "the code view scrolled 120px: its scroll, never Back");
  assert.equal(SB.mayStart(10, host, doc, view(), false, [line, code(0), root, host]), true, "at its start: Back");
  assert.equal(SB.mayStart(10, host, doc, view(), false, null), false, "no composed path and no scroller among its ancestors: kept");

  // #45371 Review 2 R1: a marked strip that fits its box (a narrow table, short code lines, a few chips, a short rail)
  // has nothing to keep: with a real composed path showing nothing in it scrolls sideways, the swipe takes it.
  const fits = { scrollLeft: 0, scrollWidth: 300, clientWidth: 300, ox: "auto", localName: "div", parentElement: null, closest: (sel) => (sel === "[data-scroll-x]" ? fits : null) };
  const cell = { scrollLeft: 0, scrollWidth: 80, clientWidth: 80, localName: "td", parentElement: fits, closest: (sel) => (sel === "[data-scroll-x]" ? fits : null) };
  assert.equal(SB.mayStart(10, cell, doc, view(), false, [cell, fits]), true, "a strip that fits, its whole touch seen: Back");
  assert.equal(SB.mayStart(10, cell, doc, view(), false, null), false, "the same strip with no composed path to read: kept, as before");
  const openHost = { scrollLeft: 0, scrollWidth: 300, clientWidth: 300, localName: "diffs-container", shadowRoot: root, parentElement: null, closest: (sel) => (sel === "[data-scroll-x]" ? openHost : null) };
  const short = { scrollLeft: 0, scrollWidth: 300, clientWidth: 300, ox: "auto", parentElement: null, closest: () => null };
  assert.equal(SB.mayStart(10, openHost, doc, view(), false, [line, short, root, openHost]), true, "short code lines in an open root: nothing scrolls, Back");
  // A closed root: read outside it, the composed path stops at its host, a custom element with no shadowRoot to see.
  const sealed = { scrollLeft: 0, scrollWidth: 300, clientWidth: 300, localName: "diffs-container", shadowRoot: null, parentElement: null, closest: (sel) => (sel === "[data-scroll-x]" ? sealed : null) };
  assert.equal(SB.mayStart(10, sealed, doc, view(), false, [sealed]), false, "a closed root's host: its scroller out of sight, kept");
  assert.equal(SB.mayStart(10, sealed, doc, view(), false, [sealed, fits]), false, "a closed root inside a marked strip: kept");
  // Review 2 N4: widths first, a computed style only for what is wider than its box.
  const asked = [];
  const counting = { getComputedStyle: (el) => (asked.push(el), { overflowX: el.ox ?? "visible" }) };
  assert.equal(SB.mayStart(10, cell, doc, counting, false, [cell, fits]), true);
  assert.deepEqual(asked, [], "nothing wider than its box, no style read");
  SB.mayStart(10, host, doc, counting, false, [line, code(0), root, host]);
  assert.deepEqual(asked.map((el) => el.scrollWidth), [900], "only the code view, the one wider than its box");
  assert.match(source("shell/swipeBack.ts"), /const path = typeof e\.composedPath === "function" \? e\.composedPath\(\) : null;\s*if \(!mayStart\(fromEdge, e\.target as Element \| null, doc, view, rtl, path\)/, "the touch's composed path is what it reads");
  // A right-to-left strip scrolled (scrollLeft below 0) keeps a move toward its start.
  const rtlStrip = { closest: () => null, parentElement: null, scrollLeft: -30, scrollWidth: 600, clientWidth: 300 };
  assert.equal(SB.mayStart(10, rtlStrip, doc, { getComputedStyle: () => ({ overflowX: "auto" }) }, true), false);
  assert.match(source("shell/swipeBack.ts"), /const KEEPS_TOUCH = `\$\{FIELDS\}, \[role="slider"\], \[data-sw="open"\], \[data-no-swipe-back\]`;/);
  // The shell's wiring: IM-3's Back and lock, and where Back goes (#45371): the list peeked only when it is Back's.
  assert.match(source("shell/BridgeRuntime.tsx"), /installSwipeBack\(\{ back, can: \(\) => !lock\.state\(\)\.locked && canGoBack\(\), browserBack: browserSwipesBack\(platform\.kind, navigator\), haptic: \(\) => void platform\.haptics\.impact\("light"\), peekSide: \(\) => peeksSide\(props\.side\), label: swipeLabel, onPeek: props\.onPeek, leftRow: swipeLeftRow \}\)/);
});

test("swipe back's styles: the pane on the GPU, the phone's list peeking with a parallax under a scrim, right to left by the attribute, still under less motion", () => {
  const css = source("shell/swipe-back.css");
  // How far each part is goes on the part itself, once a frame (swipeBack.ts): no variable every element inherits.
  assert.doesNotMatch(css + source("shell/swipeBack.ts"), /--_?swb-(x|t|ms|ease|from)\b/);
  assert.match(css, /\[data-swb-pane\]\{[^}]*will-change:transform/);
  // The room a tap's Back has (transitions.css), clearing as the pane goes: never a text colour.
  assert.match(css, /\.u-swb-scrim\{[^}]*background:var\(--_tx-room,var\(--u-scrim\)\);[^}]*will-change:opacity/);
  // On a phone it rides on a sheet the size of the window. The lift a tap's Back has too, on a strip of its own at the
  // sheet's leading edge: never a shadow of the whole sheet, blurred each frame, nor one that cannot fade without it.
  assert.match(css, /\.u-swb-plate\{position:fixed;inset:0;[^}]*background:var\(--ground\);will-change:transform;pointer-events:none\}/);
  assert.doesNotMatch(css, /(?:\[data-swb-pane\]|\.u-swb-plate)\{[^}]*box-shadow/);
  assert.match(css, /\.u-swb-lift\{[^}]*left:calc\(var\(--swb-le,0px\) - 48px\);\s*width:48px;[^}]*will-change:transform,opacity;\s*contain:strict;\s*pointer-events:none;/);
  assert.match(css, /\.u-swb-lift::after\{[^}]*left:100%;[^}]*box-shadow:var\(--_tx-lift,var\(--u-shadow-pop\)\)\}/);
  assert.match(css, /\[data-swb-rtl\]>\.u-swb-lift::after\{right:100%;left:auto\}/, "the other edge, right to left");
  assert.match(css, /\.bd \.app\.r27\.phn\.phn:not\(\.side\)\[data-swb-active\]\[data-swb-peek=side\]\{padding-right:calc\(12px \+ var\(--u-safe-r,0px\)\);padding-left:calc\(12px \+ var\(--u-safe-l,0px\)\)\}/, "the peek keeps the drawer's gutter, safe areas too");
  // The list is drawn under the pane only when it is where Back goes (#45371), each part with the layout it has: the rule
  // that hides it lets it be, and nothing here guesses at a display (the column is a grid; `block` moved every row 20px).
  assert.match(source("design/app.css"), /\.app\.r27\.phn:not\(\.side,\[data-tx-peek=side\],\[data-swb-peek=side\]\)>:is\(\.sh,\.rail,\.col\)\{display:none\}/);
  assert.doesNotMatch(css, />\.(?:sh|rail|col)[^{]*\{[^}]*display:(?!none)/, "never the list drawn for a Back elsewhere");
  // Over the dock (z-index 4) where only the list has it; under it where both screens do, as a tap's Back.
  assert.match(css, /\.bd \.app\.r27\[data-swb-dock=under\]>:is\(\[data-swb-pane\],\.u-swb-plate,\.u-swb-lift\)\{z-index:5\}/);
  assert.match(css, /\.bd \.app\.r27\[data-swb-dock=under\]>\.u-swb-scrim\{z-index:4\}/);
  assert.match(css, /\[data-swb-active\]>\.u-dock\{pointer-events:none\}/, "the dock takes no touch until the swipe is over");
  assert.match(source("shell/Dock.tsx"), /<Show when=\{dockOn\(\)\}>/, "the list's dock comes in with it (dockOn.ts)");
  assert.match(source("shell/dock.css"), /\.u-dock \{\s*position: fixed;\s*z-index: 4;/);
  // The pill saying where: a capsule on the panel tone, filled when armed, the pop shadow, no outline, cut at 180px.
  assert.match(css, /\.u-swb \{[^}]*border-radius: var\(--u-r-pill, 999px\);[^}]*background: var\(--u-panel\);[^}]*box-shadow: var\(--u-shadow-pop\);/);
  assert.match(css, /\.u-swb\[data-label\] \{[^}]*width: auto;\s*max-width: 180px;/);
  assert.match(css, /\.u-swb-l \{[^}]*overflow: hidden;\s*text-overflow: ellipsis;\s*white-space: nowrap;/);
  assert.match(css, /\.u-swb\[data-armed\] \{\s*background: var\(--u-button\);/);
  assert.doesNotMatch(css.match(/\.u-swb[^-][^{]*\{[^}]*\}/g).join(""), /border:|outline:|inset 0 0 0 1px/, "no outline on the mark");
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{\s*\/\*[^*]*\*\/\s*\.u-swb:is\(\[dir=rtl\],\[dir=rtl\] \*\),\.u-swb\[data-rtl\]\{transform:translateX\(calc\(44px - min\(1, var\(--swb-p\) \* 2\) \* 56px\)\)\}/, "right to left, with less motion, the mark never grows");
  assert.match(css, /\.app\.r27\.phn:not\(\.side\)\[data-swb-active\]>:is\(\.sh,\.rail,\.col\)\{[^}]*contain:layout style;[^}]*will-change:transform/);
  assert.match(css, /:is\(\[dir=rtl\],\[dir=rtl\] \*\)/);
  assert.doesNotMatch(css, /:dir\(/);
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{[^@]*\[data-swb-pane\][^}]*transform:none/);
  assert.doesNotMatch(css, /orange|#f[0-9a-f]{2}[0-9a-f]{0,3}\b/i, "neutral tokens only");
});

test("swipe back to a screen other than the list (#45371): no peek, no pane moved, the mark says where, Back at once", () => {
  const page = shellDoc();
  const peeks = [];
  const { said } = installOn(page, { peekSide: () => false, label: () => "Inbox", onPeek: (on) => peeks.push(on) });
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
  page.doc.fire("touchmove", touchEv("touchmove", 185, 400, 32));
  assert.equal(page.app.dataset.swbActive, undefined, "the pane stays: nothing under it is where Back goes");
  assert.equal(page.app.dataset.swbPeek, undefined, "never the list peeked");
  assert.equal(page.pane.dataset.swbPane, undefined);
  assert.deepEqual(peeks, [], "the list never told it shows");
  const mark = page.body.children.find((c) => c.className === "u-swb");
  assert.ok(mark && "label" in mark.dataset, "the mark is a pill saying where");
  const words = mark.children.find((c) => c.className === "u-swb-l");
  assert.equal(words?.textContent, "Inbox");
  assert.equal(mark.attrs["aria-hidden"], "true");
  assert.ok("armed" in mark.dataset, "filled once let go would go back");
  page.doc.fire("touchend", touchEv("touchend", 185, 400, 48));
  assert.equal(said.back, 1, "Back at once on release: no spring, no hold");
  assert.equal(page.app.dataset.swbActive, undefined);
  // A label that throws, or says nothing: the round chevron alone, and the swipe still goes back.
  const quiet = shellDoc();
  const q = installOn(quiet, { peekSide: () => false, label: () => "  " });
  quiet.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  quiet.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
  quiet.doc.fire("touchmove", touchEv("touchmove", 185, 400, 32));
  const bare = quiet.body.children.find((c) => c.className === "u-swb");
  assert.ok(bare && !("label" in bare.dataset) && !bare.children.some((c) => c.className === "u-swb-l"), "no words, no pill");
  assert.deepEqual(bare.children.map((c) => [c.attrs.class, c.attrs["data-turns"], c.children[0]?.attrs.href]), [["u-ic", "", "#i-back"]], "the app's own Back, that turns right to left");
  quiet.doc.fire("touchend", touchEv("touchend", 185, 400, 48));
  assert.equal(q.said.back, 1);
  const broken = shellDoc();
  const b = installOn(broken, { peekSide: () => { throw new Error("x"); }, label: () => { throw new Error("y"); } });
  broken.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  broken.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
  broken.doc.fire("touchmove", touchEv("touchmove", 185, 400, 32));
  assert.equal(broken.app.dataset.swbPeek, undefined, "a question that throws is a no");
  broken.doc.fire("touchend", touchEv("touchend", 185, 400, 48));
  assert.equal(b.said.back, 1);
});

test("swipe back to the list it came from (#45371): peeked (told as it is drawn, so its scroll is put back), no mark over the pane", () => {
  const page = shellDoc();
  const peeks = [];
  const { said } = installOn(page, { peekSide: () => true, label: () => "Pill", onPeek: (on) => peeks.push([on, page.app.dataset.swbActive ?? null, page.app.dataset.swbPeek ?? null]) });
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
  assert.deepEqual(peeks, [[true, "drag", "side"]], "told once the list is drawn under the pane (laid out for its scroll put back), in the same turn");
  page.doc.fire("touchmove", touchEv("touchmove", 185, 400, 32));
  assert.equal(page.app.dataset.swbPeek, "side", "the list drawn under the pane");
  assert.equal(page.app.dataset.swbActive, "drag");
  assert.equal(page.pane.style.props.transform, "translate3d(175px,0,0)", "1:1 with the finger");
  assert.equal(page.body.children.find((c) => c.className === "u-swb"), undefined, "no floating mark over the sliding pane");
  page.doc.fire("touchend", touchEv("touchend", 185, 400, 48));
  page.pane.fire("transitionend", { target: page.pane, propertyName: "transform" });
  assert.equal(said.back, 1);
  assert.equal(page.app.dataset.swbPeek, undefined, "taken off with the track");
  assert.deepEqual(peeks.map(([on]) => on), [true, false], "and the list told it is put away");
  // Let go short: springs home, the peek put away, nothing goes back.
  const short = shellDoc();
  const told = [];
  const s2 = installOn(short, { peekSide: () => true, onPeek: (on) => told.push(on) });
  short.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  short.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
  short.doc.fire("touchmove", touchEv("touchmove", 50, 400, 300));
  short.doc.fire("touchend", touchEv("touchend", 50, 400, 500));
  s2.timers.at(-1)[1]();
  assert.equal(s2.said.back, 0);
  assert.deepEqual(told, [true, false]);
  assert.equal(short.app.dataset.swbPeek, undefined);
  // With less motion asked: nothing moves, so nothing is peeked; the mark and Back at once.
  const still = shellDoc({ reduced: true });
  const none = [];
  const s3 = installOn(still, { peekSide: () => true, label: () => "Pill", onPeek: (on) => none.push(on) });
  still.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  still.doc.fire("touchmove", touchEv("touchmove", 40, 400, 16));
  still.doc.fire("touchmove", touchEv("touchmove", 200, 400, 32));
  assert.deepEqual(none, []);
  assert.ok(still.body.children.find((c) => c.className === "u-swb"), "the mark alone");
  still.doc.fire("touchend", touchEv("touchend", 200, 400, 48));
  assert.equal(s3.said.back, 1);
});

test("swipe back: a flick's speed is read over the last 80ms, so a thumb-lift frame that stood still never zeroes it", () => {
  assert.equal(SB.VELOCITY_WINDOW_MS, 80);
  const page = shellDoc();
  const { said } = installOn(page, { peekSide: () => false });
  page.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  page.doc.fire("touchmove", touchEv("touchmove", 30, 400, 16));
  page.doc.fire("touchmove", touchEv("touchmove", 55, 400, 32));
  page.doc.fire("touchmove", touchEv("touchmove", 80, 400, 48));
  // The thumb lifts: one last frame with no move, then the end where it stood.
  page.doc.fire("touchmove", touchEv("touchmove", 80, 400, 64));
  page.doc.fire("touchend", touchEv("touchend", 80, 400, 72));
  assert.ok(70 < SB.armAt(390), "short of the mark: only the flick takes it back");
  assert.equal(said.back, 1, "a flick, though its last frame stood still");
  // Slow all the way: no flick, however the last frames read.
  const slow = shellDoc();
  const s = installOn(slow, { peekSide: () => false });
  slow.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  [20, 30, 40, 50, 60, 70, 80].forEach((x, i) => slow.doc.fire("touchmove", touchEv("touchmove", x, 400, 100 * (i + 1))));
  slow.doc.fire("touchend", touchEv("touchend", 80, 400, 800));
  assert.equal(s.said.back, 0, "0.1px/ms is no flick");
  // A pause, then let go: what it did 80ms and more ago is not its speed now.
  const paused = shellDoc();
  const p = installOn(paused, { peekSide: () => false });
  paused.doc.fire("touchstart", touchEv("touchstart", 10, 400, 0));
  paused.doc.fire("touchmove", touchEv("touchmove", 40, 400, 16));
  paused.doc.fire("touchmove", touchEv("touchmove", 80, 400, 32));
  paused.doc.fire("touchmove", touchEv("touchmove", 80, 400, 400));
  paused.doc.fire("touchend", touchEv("touchend", 80, 400, 600));
  assert.equal(p.said.back, 0, "held still, then let go short: it stays");
});

test("swipe back wiring (#45371): the shell peeks only for a Back to the phone's list, says where otherwise, and the list keeps its scroll", () => {
  const br = source("shell/BridgeRuntime.tsx");
  assert.match(br, /export function peeksSide\(side\?: \(\) => boolean\): boolean \{\s*if \(!phone\(\) \|\| side\?\.\(\)\) return false;\s*const to = backTarget\(\);\s*return to\?\.screen\.kind === "none" && to\.project === place\(\)\.project;\s*\}/);
  assert.match(br, /export function swipeLabel\(\): string \{\s*const to = backTarget\(\);\s*return to \? placeLabel\(to, liveNames\) : "";\s*\}/);
  const app = source("App.tsx");
  assert.match(app, /const sideShown = \(\) => !pop && \(!phone\(\) \|\| side\(\) \|\| peeking\(\)\);/, "the rail and column count as shown while peeked, so their scroll is put back");
  assert.match(app, /<BridgeRuntime side=\{side\} onPeek=\{\(on\) => \(setPeeking\(on\), flush\(\)\)\} \/>/);
  const keep = source("shell/sidebarScroll.ts");
  assert.match(keep, /new ResizeObserver\(put\)/, "told a moment before it is laid out: put back as it is, before that frame is painted");
  assert.doesNotMatch(keep, /requestAnimationFrame\(/, "never its layout read each frame under a moving pane");
  assert.match(keep, /const keep = \(\) => \{\s*if \(el && !letGo && showing\?\.visible\) memory\.save\(showing\.key, seenOf\(el\)\);\s*\};/, "never while it is being put back, nor while hidden");
  assert.match(keep, /const capture = \(\) => \{[^}]*if \(!peeking\(\)\) keep\(\);\s*\};/, "a list only peeked at is never kept as where it was left");
  assert.match(keep, /if \(stood !== null && !glimpsed && \(now !== stood \|\| peeked\)\) keep\(\);/, "nor as the peek ends, landed or let go");
  assert.equal(keep.match(/(?<!const )\bkeep\(\)/g).length, 2, "and nothing else keeps it");
});

// ------------------------------------------------------------------------------------------------ a row swiped either way

test("swipe row: the reach, the release and the marks, either way", () => {
  assert.equal(R.clampSwipe(-500, 390, true), -390);
  assert.equal(R.clampSwipe(500, 390, true), 390);
  assert.equal(R.clampSwipe(120, 390, false), 0, "no leading actions: never right");
  assert.deepEqual(R.releaseOf(-80, 120, 0, false), { to: "open-left", x: -120 });
  assert.deepEqual(R.releaseOf(-50, 120, 0, false), { to: "close", x: 0 });
  assert.deepEqual(R.releaseOf(70, 0, 120, false), { to: "open-right", x: 120 });
  assert.deepEqual(R.releaseOf(300, 0, 120, true), { to: "full-right", x: 0 });
  assert.deepEqual(R.releaseOf(-300, 120, 0, true), { to: "full-left", x: 0 });
  assert.deepEqual(R.swipeMarks(70, 0, 120, false), { shown: "right", full: false });
  assert.deepEqual(R.swipeMarks(-70, 120, 0, false), { shown: "left", full: false });
  assert.deepEqual(R.swipeMarks(30, 0, 120, false), { shown: null, full: false });
  // A long swipe right is weighed as a long swipe left, mirrored.
  assert.equal(R.isFullSwipe(-250, 0, 120, 390), true);
  // shell/swipe keeps what it always said.
  for (const name of ["fullAt", "isFullSwipe", "closeSwiped", "edgeStep", "within", "swipeable"]) assert.equal(typeof SW[name], "function", name);
  assert.equal(SW.fullAt(112, 320), 192);
});

test("swipe row: a strip that scrolls sideways keeps the move, either by its own say or by the room it has to scroll", () => {
  const view = { getComputedStyle: (el) => ({ overflowX: el.ox ?? "visible" }) };
  const row = { parentElement: null, scrollLeft: 0, scrollWidth: 300, clientWidth: 300 };
  const marked = { hasAttribute: (n) => n === "data-scroll-x", parentElement: row, scrollLeft: 0, scrollWidth: 0, clientWidth: 0 };
  assert.equal(R.inHorizontalScroller(marked, 40, view, row), true);
  const strip = { hasAttribute: () => false, ox: "auto", parentElement: row, scrollLeft: 0, scrollWidth: 800, clientWidth: 300 };
  assert.equal(R.inHorizontalScroller(strip, -40, view, row), true, "room to scroll on: the strip's");
  assert.equal(R.inHorizontalScroller(strip, 40, view, row), false, "at its start, a move right is the row's");
  assert.equal(R.inHorizontalScroller({ ...strip, scrollLeft: 500 }, -40, view, row), false, "at its end, a move left is the row's");
  assert.equal(R.inHorizontalScroller({ ...strip, scrollLeft: 120 }, 40, view, row), true);
  assert.equal(R.inHorizontalScroller({ ...strip, ox: "hidden" }, -40, view, row), false, "not one a finger scrolls");
  // Right to left: scrollLeft counts down from 0 at the strip's start (on the right).
  const rtlView = { getComputedStyle: (el) => ({ overflowX: el.ox ?? "visible", direction: "rtl" }) };
  assert.equal(R.inHorizontalScroller({ ...strip, scrollLeft: 0 }, 40, rtlView, row), true, "at its start, a move right goes on toward its end");
  assert.equal(R.inHorizontalScroller({ ...strip, scrollLeft: 0 }, -40, rtlView, row), false, "at its start, a move left is the row's");
  assert.equal(R.inHorizontalScroller({ ...strip, scrollLeft: -500 }, -40, rtlView, row), true, "at its end, a move left goes back toward its start");
  assert.equal(R.inHorizontalScroller({ ...strip, scrollLeft: -500 }, 40, rtlView, row), false, "at its end, a move right is the row's");
});

/** A row made up for `swipeRow`: its trays, its listeners, what it was set to. */
function fakeRow({ lead = true, width = 390, rtl = false, inner = 0 } = {}) {
  const listeners = {};
  const trays = { ".ra": { getBoundingClientRect: () => ({ width: 120 }) }, ".sw-lead": lead ? { getBoundingClientRect: () => ({ width: 116 }) } : null };
  const el = {
    dataset: {},
    style: { props: {}, setProperty: (k, v) => (el.style.props[k] = v), removeProperty: (k) => delete el.style.props[k] },
    offsetWidth: width,
    offsetHeight: 56,
    ownerDocument: { defaultView: { innerWidth: inner || width, getComputedStyle: () => ({ direction: rtl ? "rtl" : "ltr", overflowX: "visible" }) } },
    querySelector: (sel) => (sel.includes(".sw-lead") ? trays[".sw-lead"] : sel.includes(".ra") ? trays[".ra"] : null),
    getBoundingClientRect: () => ({ left: 0, right: width, width }),
    setPointerCapture() {},
    addEventListener: (t, fn) => (listeners[t] ??= []).push(fn),
    removeEventListener: (t, fn) => (listeners[t] = (listeners[t] ?? []).filter((f) => f !== fn)),
    contains: () => true,
  };
  const target = { closest: () => null, parentElement: null, hasAttribute: () => false, scrollLeft: 0, scrollWidth: 0, clientWidth: 0 };
  const fire = (t, e) => [...(listeners[t] ?? [])].forEach((f) => f({ pointerId: 1, pointerType: "touch", target, clientY: 300, ...e }));
  const swipe = (x0, path, over = {}) => {
    fire("pointerdown", { clientX: x0, ...over });
    for (const x of path) fire("pointermove", { clientX: x, ...over });
    fire("pointerup", { clientX: path.at(-1) ?? x0, ...over });
  };
  return { el, fire, swipe };
}

test("swipe row: right shows the leading tray (a tap as it is half shown), let go past half it stays open; a mouse never swipes", () => {
  let taps = 0;
  const { el, swipe, fire } = fakeRow();
  R.swipeRow(el, { haptic: () => taps++ });
  fire("pointerdown", { clientX: 100 });
  fire("pointermove", { clientX: 115 });
  fire("pointermove", { clientX: 180 });
  assert.equal(el.dataset.sw, "move");
  assert.equal(el.dataset.swDir, "right");
  assert.equal(el.style.props["--sx"], "80px");
  assert.equal(taps, 1, "past half the tray: one tap");
  fire("pointerup", { clientX: 180 });
  assert.equal(el.dataset.sw, "open");
  assert.equal(el.style.props["--sx"], "116px", "open by the tray's own width");
  assert.equal(R.swipedRow(), el);
  R.closeSwiped();
  const mouse = fakeRow();
  R.swipeRow(mouse.el, {});
  mouse.swipe(100, [120, 200, 260], { pointerType: "mouse" });
  assert.equal(mouse.el.dataset.sw, undefined, "a mouse has the row's actions on hover");
});

test("swipe row: an open row touched again crosses no mark, so it never taps; closing it taps once, as it crosses back", () => {
  let taps = 0;
  const { el, fire } = fakeRow();
  R.swipeRow(el, { haptic: () => taps++ });
  fire("pointerdown", { clientX: 100 });
  fire("pointermove", { clientX: 115 });
  fire("pointermove", { clientX: 200 });
  fire("pointerup", { clientX: 200 });
  assert.equal(el.dataset.sw, "open");
  taps = 0;
  // Touched again and nudged on, the way it is open: still past its half, no mark crossed.
  fire("pointerdown", { clientX: 200 });
  fire("pointermove", { clientX: 215 });
  fire("pointermove", { clientX: 225 });
  assert.equal(taps, 0, "no tap for a mark the row already stood past");
  // Swiped back shut: one tap as it crosses its half on the way home.
  fire("pointermove", { clientX: 110 });
  fire("pointerup", { clientX: 110 });
  assert.equal(taps, 1);
  assert.notEqual(el.dataset.sw, "open");
  R.closeSwiped();
});

test("swipe row: a long swipe right takes the first leading action, left the last trailing one; each crossing taps", () => {
  let taps = 0;
  let pinned = 0;
  let settled = 0;
  const { el, swipe } = fakeRow();
  R.swipeRow(el, { haptic: () => taps++, full: () => settled++, fullLead: () => pinned++ });
  swipe(60, [75, 120, 200, 330]);
  assert.equal(pinned, 1);
  assert.equal(settled, 0);
  assert.equal(taps, 2, "half shown, then the long reach");
  assert.equal(el.dataset.sw, "close", "closing back");
  const b = fakeRow();
  R.swipeRow(b.el, { full: () => settled++, fullLead: () => pinned++, haptic: () => {} });
  b.swipe(330, [315, 250, 150, 40]);
  assert.equal(settled, 1);
});

test("swipe row: no leading tray, or begun at the screen's edge (the swipe back's), a rightward move is not the row's", () => {
  const none = fakeRow({ lead: false });
  R.swipeRow(none.el, { haptic: () => {} });
  none.swipe(100, [115, 200, 260]);
  assert.equal(none.el.dataset.sw, undefined);
  const edge = fakeRow();
  R.swipeRow(edge.el, { haptic: () => {} });
  edge.swipe(12, [30, 120, 200]);
  assert.equal(edge.el.dataset.sw, undefined, "the swipe back's edge");
  // In a right-to-left page the edge is the right one, and a leftward move is toward the row's end.
  const rtl = fakeRow({ rtl: true });
  R.swipeRow(rtl.el, { haptic: () => {} });
  rtl.swipe(300, [285, 220]);
  assert.equal(rtl.el.dataset.swDir, "right", "toward its end, mirrored");
  assert.equal(rtl.el.style.props["--sx"], "116px");
  R.closeSwiped();
  const rtlEdge = fakeRow({ rtl: true });
  R.swipeRow(rtlEdge.el, { haptic: () => {} });
  rtlEdge.swipe(380, [360, 250]);
  assert.equal(rtlEdge.el.dataset.sw, undefined, "the right edge is the swipe back's there");
});

test("swipe row: a row whose thread settled under it closes, open or mid-swipe; the rest of that touch does nothing, the next is a swipe again", () => {
  const { el, fire, swipe } = fakeRow();
  let took = 0;
  let taps = 0;
  R.swipeRow(el, { haptic: () => taps++, full: () => took++, fullLead: () => took++ });
  R.closeSwipedRow(el);
  assert.equal(el.dataset.sw, undefined, "never swiped: left alone");
  swipe(100, [115, 200]);
  assert.equal(R.swipedRow(), el);
  R.closeSwipedRow(el);
  assert.deepEqual([el.dataset.sw, el.style.props["--sx"], R.swipedRow()], ["close", "0px", null], "open: slid shut, no row open");
  // Under the finger, past a long swipe's reach: shut at once, and neither moved on, opened nor taken as it is let go.
  fire("pointerdown", { clientX: 60 });
  for (const x of [75, 120, 330]) fire("pointermove", { clientX: x });
  assert.ok(el.dataset.sw === "move" && el.dataset.swFull !== undefined, "a long swipe, held");
  taps = 0;
  R.closeSwipedRow(el);
  fire("pointermove", { clientX: 340 });
  assert.deepEqual([el.dataset.sw, el.dataset.swFull, el.style.props["--sx"]], ["close", undefined, "0px"]);
  fire("pointerup", { clientX: 340 });
  assert.deepEqual([el.dataset.sw, R.swipedRow(), took, taps], ["close", null, 0, 0]);
  // Another row left open is not this one's to close.
  const other = fakeRow();
  R.swipeRow(other.el, { haptic: () => {} });
  other.swipe(100, [115, 200]);
  R.closeSwipedRow(el);
  assert.equal(R.swipedRow(), other.el);
  // The next touch swipes as ever.
  swipe(100, [115, 200]);
  assert.deepEqual([el.dataset.sw, R.swipedRow()], ["open", el]);
  R.closeSwiped();
});

test("swipe row: a finger resting on an open row as its thread settles does nothing more: moved on, swiped long, or let go as a tap", async () => {
  /** A row open on its trailing tray, touched again at its middle and not yet moved, then closed from elsewhere. */
  const resting = async (settles = true) => {
    const row = fakeRow();
    const took = [];
    R.swipeRow(row.el, { haptic: () => {}, full: () => took.push("full"), fullLead: () => took.push("lead") });
    row.swipe(330, [315, 230]);
    assert.deepEqual([row.el.dataset.sw, row.el.dataset.swDir], ["open", "left"]);
    // Past the 400ms in which that swipe takes a click of its own: what stops one below is the touch under test.
    await sleep(450);
    row.fire("pointerdown", { clientX: 200 });
    assert.equal(row.el.dataset.sw, "open", "resting: not yet a swipe");
    if (settles) R.closeSwipedRow(row.el);
    /** The click a release makes: whether the row let it through. */
    const click = () => {
      let stopped = false;
      row.fire("click", { stopPropagation: () => (stopped = true), preventDefault: () => {} });
      return !stopped;
    };
    return { ...row, took, click };
  };
  const shut = (r, what) => assert.deepEqual([r.el.dataset.sw, r.el.style.props["--sx"], R.swipedRow(), r.took], ["close", "0px", null, []], what);

  const on = await resting();
  for (const x of [185, 180]) on.fire("pointermove", { clientX: x });
  on.fire("pointerup", { clientX: 180 });
  shut(on, "moved on and let go: never open again, on another action");

  const long = await resting();
  for (const x of [185, 100, 5]) long.fire("pointermove", { clientX: x });
  long.fire("pointerup", { clientX: 5 });
  shut(long, "a long swipe: nothing taken (it would restore what has just settled)");

  const tap = await resting();
  tap.fire("pointerup", { clientX: 200 });
  shut(tap, "let go where it stood");
  assert.equal(tap.click(), false, "no tap on the row: its thread does not open");
  // The next touch is a swipe again.
  tap.swipe(330, [315, 230]);
  assert.equal(tap.el.dataset.sw, "open");
  R.closeSwiped();

  // Not settled, the same long swipe is taken: the touch above was a real one.
  const kept = await resting(false);
  for (const x of [185, 100, 5]) kept.fire("pointermove", { clientX: x });
  kept.fire("pointerup", { clientX: 5 });
  assert.deepEqual(kept.took, ["full"]);
  // Closed with no finger down: the row at rest takes the next tap as ever.
  const idle = await resting(false);
  idle.fire("pointerup", { clientX: 200 });
  R.closeSwipedRow(idle.el);
  idle.fire("pointerdown", { clientX: 200 });
  idle.fire("pointerup", { clientX: 200 });
  assert.equal(idle.click(), true, "its thread opens");
});

test("swipe row's styles: the leading tray mirrors the trailing one, a 44px target, 8px clear, right to left by the attribute", () => {
  const css = source("design/swipe-row.css");
  assert.match(css, /\.sw-lead\{display:none\}/, "never on a row a mouse hovers");
  assert.match(css, /li\[data-sw-dir=right\]>\.sw-lead\.sw-lead\{position:absolute;inset:0 auto 0 0;[^}]*padding:0 6px 0 8px;[^}]*clip-path:inset\(0 0 0 max\(0px,calc\(100% - var\(--sx,0px\)\)\)\)/);
  assert.match(css, /\.sw-lead \.ib\.ib\{[^}]*min-width:44px;[^}]*min-height:44px/);
  // Pill geometry (the anti-boxy rule): full capsules on a flat tone step, never a 9px corner or a 1px outline.
  assert.match(css, /\.sw-lead \.ib\.ib\{[^}]*border-radius:var\(--u-r-pill,999px\)/);
  assert.match(css, /\.sw-lead \.ib\.ib::before\{[^}]*border:0;border-radius:var\(--u-r-pill,999px\);background:var\(--control\)\}/);
  assert.match(source("design/settle-touch.css"), /\.ra \.ib\.ib::before\{[^}]*border:0;border-radius:var\(--u-r-pill,999px\);background:var\(--control\)\}/, "the trailing tray's the same tone");
  assert.doesNotMatch(css, /border-radius:9px|1px solid var\(--line\)/);
  assert.doesNotMatch(source("design/settle-touch.css"), /li\[data-sw\]>\.ra [^{]*\{[^}]*(border-radius:9px|1px solid var\(--line\))/, "nor the trailing tray's");
  assert.match(css, /li\[data-sw-dir=right\]>:not\(\.ra,\.sw-lead\)\{translate:var\(--sx,0px\) 0\}/);
  assert.ok((css.match(/:is\(\[dir=rtl\],\[dir=rtl\] \*\)/g) ?? []).length >= 6, "the trays mirrored right to left");
  assert.doesNotMatch(css, /:dir\(|orange|·/i);
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)/);
  const main = source("main.tsx");
  assert.ok(main.indexOf('import "./design/swipe-row.css";') > main.indexOf('import "./design/settle-touch.css";'), "after the tray it mirrors");
});

test("swipe row's call sites: the sidebar's rows, Home's, Agent Activity's, a routine's runs, and both Inboxes' ask rows; an open ask never settles its thread", () => {
  const sidebar = source("shell/Sidebar.tsx");
  assert.match(sidebar, /fullLead: \(\) => \(props\.settled \? undefined : swipeLeadFull\(lead\(\)\)\)/);
  assert.match(sidebar, /<SwipeLead thread=\{props\.id\}/);
  const app = source("App.tsx");
  assert.match(app, /<SwipeLead thread=\{key\}/);
  const agents = source("agents/AgentDiscussions.tsx");
  assert.match(agents, /class="ags-r ags-r2 swr"/);
  assert.match(agents, /<ThreadActions id=\{props\.id\}/);
  assert.match(agents, /hapticTick\(\);\s*setFilter/);
  assert.match(agents, /createEffect\(settled, \(is, was\) => \{\s*if \(swiped && was !== undefined && is !== was\) closeSwipedRow\(swiped\);\s*\}\);/, "a row that settles, or comes back, while swiped closes");
  const runs = source("runs/Runs.tsx");
  assert.match(runs, /createEffect\(settled, \(is, was\) => \{\s*if \(swiped && was !== undefined && is !== was\) closeSwipedRow\(swiped\);\s*\}\);/, "a routine's run row too");
  assert.equal(runs.match(/<For each=\{(latest|history)\(\)\} keyed=\{\(t\) => str\(t\.id\)\}>\s*\{\(t\) => <RunThread t=\{t\(\)\} \/>\}/g)?.length, 2, "Latest and History: a row is one thread's own");
  assert.equal(runs.match(/<RunThread /g)?.length, 2, "and drawn nowhere else");
  for (const p of ["asks/NeedsYou.tsx", "asks/MobileInbox.tsx"]) {
    const s = source(p);
    assert.match(s, /full: \(\) => \(settled\(\) \? restore\(thread\(\)\) : snoozeFirst\(\)\)/, `${p}: a long swipe left snoozes, never settles`);
    assert.match(s, /const p = presets\(Date\.now\(\)\)\[0\];\s*if \(p && thread\(\)\) snoozeSaid\(\[thread\(\)\], p\.until, threadName\(\)\);/);
    assert.match(s, /<SwipeLead thread=\{thread\(\)\} name=\{threadName\(\)\} pinned=\{pinnedNow\(\)\} row=\{each\(\)\} canRead=\{false\} \/>/);
    assert.match(s, /const pinnedNow = \(\): boolean \| undefined => \(each\(\) \? each\(\)\?\.pinned === true : undefined\);/, `${p}: no Pin until the thread's row has come`);
    assert.doesNotMatch(s, /settleSaid/, `${p}: no settle from an ask's row`);
  }
  assert.match(source("asks/MobileInbox.tsx"), /if \(t !== untrack\(tab\)\) hapticTick\(\);/);
});

// ------------------------------------------------------------------------------------------------ marked unread

test("marked unread: weighs as new (running-new while it runs) until read again; kept across a reload; read clears it", () => {
  const row = { id: "t1", state: "warm", last_at: 100, "last_turn.at": 90 };
  S.readThread("t1", row);
  const base = S.markOf(0, undefined, undefined);
  assert.deepEqual(base, { line: 0, ended: 0 }, "no mark of its own: no unread key");
  assert.equal(S.isMarkedUnread("t1"), false);
  S.markThreadUnread("t1", row);
  assert.equal(S.isMarkedUnread("t1"), true);
  const kept = JSON.parse(localStorage.getItem("pill.seen.threads"));
  assert.equal(kept.at.t1.unread, true, "kept at once, for a reload");
  const own = kept.at.t1;
  const mark = S.markOf(0, 1000, own);
  assert.equal(mark.unread, true, "whatever the hub's floor");
  assert.equal(S.readingOf(row, mark, false), "new");
  assert.equal(S.readingOf({ ...row, state: "running" }, mark, false), "running-new");
  assert.equal(S.readingOf(row, mark, true), "read", "on screen it is read");
  S.readThread("t1", row);
  assert.equal(S.isMarkedUnread("t1"), false, "read again: the mark is let go");
  assert.equal(S.readingOf(row, S.markOf(0, undefined, undefined), false), "new");
});

// ------------------------------------------------------------------------------------------------ sheets, settles, asks

test("a sheet's detents: past where it lets go, or on to its taller or shorter height, each crossing taps once", () => {
  assert.equal(SD.detentOf(10, 400, { taller: 0, shorter: 0 }), null);
  assert.equal(SD.detentOf(SD.DISMISS_PX + 1, 600, { taller: 0, shorter: 0 }), "dismiss");
  assert.equal(SD.detentOf(SD.DISMISS_PX + 1, 600, { taller: 0, shorter: 0 }, false), null, "one that may not go: no mark");
  assert.equal(SD.detentOf(-200, 400, { taller: 300, shorter: 0 }), "taller");
  assert.equal(SD.detentOf(-20, 400, { taller: 300, shorter: 0 }), null);
  assert.equal(SD.detentOf(150, 400, { taller: 0, shorter: 200 }), "shorter");
  const s = source("kit/sheetDrag.ts");
  assert.match(s, /const detent = o\.onDetent \?\? hapticDetent;/);
  assert.match(s, /const took = dy - from;\s*const crossed = detentOf\(bothWays \|\| took >= 0 \? took : 0,/, "weighed by the finger's travel, as its release is");
  assert.match(s, /if \(crossed !== mark\) \{\s*mark = crossed;/);
});

test("a sheet dragged past its threshold and back taps twice; its drag otherwise as it was", () => {
  const listeners = {};
  const el = {
    style: { setProperty() {}, removeProperty() {} },
    dataset: {},
    closest: () => null,
    getBoundingClientRect: () => ({ top: 400, height: 444, bottom: 844 }),
    addEventListener: (t, fn) => (listeners[t] ??= []).push(fn),
    removeEventListener() {},
  };
  let taps = 0;
  SD.sheetDrag(el, { onDismiss() {}, onDetent: () => taps++, scroller: () => null, ignore: () => false, selecting: () => false, reduced: () => true, timer: () => 0, clearTimer() {}, now: () => 0 });
  const t = (type, y) => [...(listeners[type] ?? [])].forEach((f) => f({ type, target: el, cancelable: true, preventDefault() {}, touches: type === "touchend" ? [] : [{ identifier: 1, clientX: 100, clientY: y }], changedTouches: [{ identifier: 1, clientX: 100, clientY: y }] }));
  t("touchstart", 420);
  t("touchmove", 440);
  // The drag counts from where it was taken (20px down, past the slop): past its threshold from there.
  t("touchmove", 440 + SD.DISMISS_PX + 10);
  assert.equal(taps, 1);
  t("touchmove", 440);
  assert.equal(taps, 2, "back under it: a second");
});

test("outcomes felt: Ask answers and row sends, settles, snoozes and pins; ticks on the Dock, the picker and the tabs", () => {
  const card = source("asks/answerSend.ts");
  // Felt on the tap that sends it (the hub's round trip never waited on), and again only if refused: `answered` is
  // `answerStart`'s settle, so both share the one feel.
  assert.match(card, /export function answered\([^)]*opts\?: \{ quiet\?: boolean \}\): Promise<string \| null> \{\s*\/\/[^\n]*\n\s*return answerStart\(ask, part, value, note, opts\)\.settle;\s*\}/);
  assert.match(card, /sent = answer\(ask, part, value, note \|\| undefined, carried\);\s*\} catch \(e\) \{\s*warn\(\);[\s\S]{0,200}?\/\/ Sent: felt now[^\n]*\n\s*if \(!opts\?\.quiet && !opts\?\.behind\) hapticNotify\("success"\);/);
  assert.match(card, /if \(why\) warn\(\);/, "the hub's refusal, felt as a warning; never a second success");
  assert.doesNotMatch(card, /hapticNotify\(why \? "warning" : "success"\)/, "never felt only once the hub answers");
  const row = source("asks/sendRow.ts");
  // A batch answered part by part is felt once, as a whole: each part's own answer is quiet.
  assert.equal((row.match(/await answered\([^;]*, undefined, QUIET\);/g) ?? []).length, 2);
  assert.match(row, /settle: trackAnswer\(taken, over\(felt\(settle\)\)\)/);
  assert.match(row, /send\("ask\.answer_many", \{ answers: sent, through: "web" \}\)\)\);\s*\} catch \(e\) \{[\s\S]{0,240}?\}\s*\/\/ Sent: felt now[^\n]*\n\s*\/\/ `quiet`: felt already[^\n]*\n\s*if \(!opts\?\.quiet\) hapticNotify\("success"\);/);
  assert.match(row, /if \(!s\.ok && !s\.undone\) hapticNotify\("warning"\);/);
  assert.match(row, /out = await sendRowPlan\(ask, list, yes\);\s*\} catch \(e\) \{[^}]*hapticNotify\("warning"\);\s*throw e;\s*\}\s*if \(!out\.ok\) hapticNotify\("warning"\);/, "refused or rejected: a warning");
  assert.match(row, /send\("ask\.answer_many", \{ answers: sent, through: "web" \}\)\)\)\.answer;\s*yes\(\);\s*const res = await going;/);
  assert.match(row, /await sendDraft\(ask, p\.part, \{ quiet: true, sent: yes \}\)/);
  const draft = source("asks/Draft.tsx");
  assert.match(draft, /\/\/ Sent: felt now[^\n]*\n\s*if \(!opts\?\.quiet\) hapticNotify\("success"\);\s*opts\?\.sent\?\.\(\);\s*put\(ask, id, null\);\s*const r = await yes;/);
  const view = source("asks/AskView.tsx");
  // A step of several: felt once as its first answer goes out; each part inside it quiet.
  assert.match(view, /send\("ask\.answer_many", \{ answers, through: "web" \}\)\)\)\.answer;\s*yes\(\);\s*const res = await going;/);
  assert.match(view, /for \(const a of oneByOne\) \{\s*const refusedWhy = await answered\(props\.id, a\.part, a\.value, undefined, QUIET\);\s*if \(refusedWhy\) \{\s*hapticNotify\("warning"\);/);
  assert.match(view, /await sendDraft\(props\.id, q\.part, \{ \.\.\.QUIET, sent: yes \}\)/);
  const settle = source("shell/settle.tsx");
  assert.match(settle, /export function settleSaid\(thread: string, name\?: string\): void \{\s*joinSaid\(\[settledThread\(thread, name\)\], \[took\(settle\(thread\)\)\]\);/, "ask-toast's reading of it holds");
  assert.match(settle, /\/\/ A settle that did not hold is felt as well as said\.\s*hapticNotify\("warning"\);/);
  assert.match(settle, /hapticNotify\("success"\);\s*joinSaid\(/);
  assert.match(settle, /export function pinSaidToast\(thread: string, on: boolean, name\?: string\): void/);
  assert.match(settle, /sayRefused\(run, id, fault\);/);
  assert.match(source("shell/Dock.tsx"), /const press = \(tab: DockTab\) => \{\s*\/\/[^\n]*\n\s*hapticTick\(\);/);
  const picker = source("kit/ModelPicker.tsx");
  assert.match(picker, /const emit = \(nv: PickValue\) => \{\s*\/\/[^\n]*\n\s*hapticTick\(\);/);
  assert.match(picker, /if \(id !== untrack\(view\)\) hapticTick\(\);/);
  assert.match(picker, /ev\.stopPropagation\(\);\s*hapticTick\(\);\s*touch\(\);\s*props\.favs\.toggle\(star\);/);
});

// ------------------------------------------------------------------------------------------- answers felt on the tap
//
// An approval is felt on the tap that sends it, in the same call the copy draws it answered (`predict.ts`), never once
// the hub's round trip lands (bugs/triage #51205): `success` before the hub answers, never a second one when it takes
// it, a `warning` only if it refuses, nothing for one taken back with Undo. Each command's answer is held here until
// the test settles it.

/** Every command sent (`globalThis.__sent`), its answer held until the test settles it; `__sendThrows` throws once. */
const HELD_SEND = `const send = (name, args) => { if (globalThis.__sendThrows) { globalThis.__sendThrows = false; throw new Error("connection"); } let settle; const answer = new Promise((res, rej) => (settle = { res, rej })); globalThis.__sent.push({ name, args, ...settle }); return { id: "cmd_" + globalThis.__sent.length, answer }; };`;
/** A clock that moves on a second at every read: an outcome felt twice is never hidden by the cooldown. */
const feltList = (HM) => {
  const rec = [];
  let t = 0;
  HM.setHaptics({ bridge: null, now: () => (t += 1000), record: rec });
  return rec;
};
const notices = (rec) => rec.filter((e) => e.kind === "notify").map((e) => e.type);
const tick = () => new Promise((r) => setTimeout(r, 0));
/**
 * Waits for a send past `from` (`__sent`), a bounded number of turns: a regression that stops the send fails here at
 * once, naming what never went, instead of spinning until the run's `--test-timeout` (180s, package.json) cuts it off.
 */
const untilSent = async (from, what = "a send", turns = 200) => {
  for (let i = 0; globalThis.__sent.length === from; i++) {
    if (i >= turns) assert.fail(`${what} never went (${turns} turns waited)`);
    await tick();
  }
};

/**
 * `AskCard.tsx` for its plain functions: every import stood in for (`globalThis.__stubAny`), but the haptics (real) and
 * what answering a part reads (its held words, the edit sent first, the wire).
 */
async function loadAskCard() {
  // The card, and what sends its answer (`answerSend.ts`): each import of either has its stand-in, by every name they ask it for.
  const sources = [source("asks/AskCard.tsx"), source("asks/answerSend.ts")];
  const own = {
    "../sync": { send: "(...a) => globalThis.__askSend(...a)" },
    "./ShownOnce": { withOnce: "(x) => x" },
    "./askRow": { answering: "(_ids, p) => p" },
    "./expect": { expectRev: "() => ({})" },
    "./held": {
      heldNow: "(a, p) => globalThis.__held.get(a + '/' + p) ?? {}",
      heldOf: "(a, p) => globalThis.__held.get(a + '/' + p) ?? {}",
      hold: "(a, p, v) => void globalThis.__held.set(a + '/' + p, { ...(globalThis.__held.get(a + '/' + p) ?? {}), ...v })",
      release: "(a, p) => void globalThis.__held.delete(a + '/' + p)",
      refusedAsRewritten: "(a, p, why) => void globalThis.__held.set(a + '/' + p, { why })",
    },
    "./noteWords": { NOTE_UPLOADING: '() => "Uploading…"', noteCarried: "() => ({})", noteGoing: "(h) => !!(h && h.going)", noteSaid: '(words) => words ?? ""' },
    "./askEditSend": { confirms: "(v) => !!v && (v.kind === 'yes' || v.kind === 'always')", flushEdits: "(...a) => globalThis.__flush(...a)", markGoing: "() => {}" },
    "./refusalWords": { refusalWords: "(r) => String(r || 'refused')", isRewrittenRefusal: "(r) => /rewritten/.test(String(r))" },
    "./askNotes": { askNotesFor: "() => []", askNotesText: "() => ''", clearAskNotes: "() => {}" },
    "./lead": { noteWith: "(_v, n) => n", joinWords: "(a, b) => [a, b].filter(Boolean).join(' ')" },
    "./dictatedAnswer": { signAnswer: "(_d, value, note) => ({ value, note })" },
    "./askReviewNotes": { LEFT_NOTES: '"Left notes"' },
  };
  const stubs = { "./index": "const getPlatform = () => ({ haptics: null });" };
  const asked = new Map();
  for (const text of sources) {
    const seen = new Set();
    for (const m of text.matchAll(/import\s*\{([^}]*)\}\s*from\s*"([^"]+)";/g)) {
      const spec = m[2];
      // The haptics are the real ones, and so is the send; an import named twice in one file keeps its first stand-in, the
      // second compiles as it is.
      if (spec === "../platform/haptics" || spec === "./answerSend" || seen.has(spec)) continue;
      seen.add(spec);
      const names = asked.get(spec) ?? new Set();
      asked.set(spec, names);
      for (const x of m[1].split(",").map((x) => x.trim())) if (x && !x.startsWith("type ")) names.add(x);
    }
  }
  for (const [spec, all] of asked) {
    const names = [...all].map((x) => {
      const [name, local = name] = x.split(/\s+as\s+/);
      return `${local} = ${own[spec]?.[name] ?? "globalThis.__stubAny"}`;
    });
    stubs[spec] = names.length ? `const ${names.join(", ")};` : "";
  }
  globalThis.__stubAny = () => undefined;
  globalThis.__held = new Map();
  globalThis.__sent = [];
  globalThis.__flush = async () => null;
  globalThis.__askSend = new Function("name", "args", `${HELD_SEND} return send(name, args);`);
  return loadMany(["platform/haptics", "asks/AskCard"], stubs);
}

test("an ask's answer is felt on the tap that sends it, before the hub answers; once; a warning only if refused", async () => {
  const [HM, C] = await loadAskCard();
  try {
    // Taken: success on the tap, nothing more when the hub takes it.
    let rec = feltList(HM);
    const started = C.answerStart("a1", "p", { kind: "yes" });
    assert.equal(started.sent, true);
    assert.deepEqual(globalThis.__sent.map((x) => x.name), ["ask.answer"], "sent in this same call");
    assert.deepEqual(notices(rec), ["success"], "felt before the hub answers");
    globalThis.__sent.at(-1).res({ ok: true });
    assert.equal(await started.settle, null);
    assert.deepEqual(notices(rec), ["success"], "never a second success once the hub takes it");

    // `answered` is the same feel: success at once, and a warning when the hub refuses it later.
    rec = feltList(HM);
    const why = C.answered("a2", "p", { kind: "yes" });
    assert.deepEqual(notices(rec), ["success"]);
    globalThis.__sent.at(-1).res({ ok: false, reason: "the ask is not open" });
    assert.equal(await why, "the ask is not open");
    assert.deepEqual(notices(rec), ["success", "warning"], "refused late: a warning, never success again");

    // Lost on the way (the wire failed): a warning too.
    rec = feltList(HM);
    const lost = C.answered("a2b", "p", { kind: "yes" });
    globalThis.__sent.at(-1).rej(new Error("connection"));
    assert.ok(await lost);
    assert.deepEqual(notices(rec), ["success", "warning"]);

    // Quiet (a batch felt as a whole): nothing, taken or refused.
    rec = feltList(HM);
    const quiet = C.answered("a3", "p", { kind: "yes" }, undefined, { quiet: true });
    globalThis.__sent.at(-1).res({ ok: false, reason: "the ask is not open" });
    await quiet;
    assert.deepEqual(notices(rec), [], "quiet: the batch's caller feels it");

    // A comment's file still going up: nothing sent, a warning at once, never success.
    rec = feltList(HM);
    globalThis.__held.set("a4/p", { going: true });
    const sentBefore = globalThis.__sent.length;
    const held = C.answerStart("a4", "p", { kind: "yes" });
    assert.equal(held.sent, false);
    assert.equal(globalThis.__sent.length, sentBefore, "nothing went");
    assert.deepEqual(notices(rec), ["warning"]);
    await held.settle;

    // The wire throws as it is asked: a warning, never success.
    rec = feltList(HM);
    globalThis.__sendThrows = true;
    const thrown = C.answerStart("a5", "p", { kind: "yes" });
    assert.ok(await thrown.settle);
    assert.deepEqual(notices(rec), ["warning"]);

    // An edit sent first: refused, a warning and no yes; taken, success as the yes goes out.
    rec = feltList(HM);
    globalThis.__held.set("a6/p", { edit: { text: "x" } });
    globalThis.__flush = async () => "the proposal changed";
    const refusedEdit = C.answerStart("a6", "p", { kind: "yes" });
    assert.equal(refusedEdit.sent, false);
    assert.equal(await refusedEdit.settle, "the proposal changed");
    assert.deepEqual(notices(rec), ["warning"]);
    rec = feltList(HM);
    globalThis.__flush = async () => null;
    const sentBefore2 = globalThis.__sent.length;
    const edited = C.answerStart("a6", "p", { kind: "yes" });
    await tick();
    assert.equal(globalThis.__sent.length, sentBefore2 + 1, "the yes went once its edit was taken");
    assert.deepEqual(notices(rec), ["success"], "felt as the yes goes, before the hub answers it");
    globalThis.__sent.at(-1).res({ ok: true });
    assert.equal(await edited.settle, null);
    assert.deepEqual(notices(rec), ["success"]);
  } finally {
    HM.resetHaptics();
    for (const k of ["__stubAny", "__held", "__sent", "__flush", "__askSend", "__sendThrows"]) delete globalThis[k];
  }
});

test("a row's answers and a batch sent at once: success on the tap, never twice; a warning on a late refusal; quiet on Undo", async () => {
  const copyStub = `const the = () => { if (!globalThis.__copy) throw new Error("no engine in a unit test"); return { row: (_k, id) => globalThis.__copy[id] ?? null, watchRow: () => () => undefined }; }; ${HELD_SEND}`;
  const [HM, , S] = await loadMany(["platform/haptics", "asks/held", "asks/sendRow"], {
    "./index": "const getPlatform = () => ({ haptics: null });",
    "../sync": copyStub,
    "./answerSend": "const answered = async () => null; const joinNotes = (_a, _p, value) => ({ value });",
    "./Draft": "const sendDraft = async (_a, _p, opts) => { (globalThis.__draftOpts ??= []).push(opts); opts?.sent?.(); if (globalThis.__draftThrows) throw new Error('connection'); return true; };",
    "./askEditSend": "const confirms = () => false, flushEdits = async () => { if (globalThis.__flushRejects) throw new Error('connection'); return null; };",
    "./askNotes": "const clearAskNotes = () => {};",
    "./ShownOnce": "const withOnce = (x) => x;",
    "./askRow": "const answering = (_ids, p) => p;",
    "./setupPush": "const otherAnswer = () => {};",
  });
  const approve = (id) => ({ id, required: true, updated_rev: 0, spec: { kind: "approve", action: "Ship it" } });
  globalThis.__copy = { r: { id: "r", state: "open", rev: 3, parts: [approve("a"), approve("b")] } };
  globalThis.__sent = [];
  const yes = [
    { part: "a", value: { kind: "yes" } },
    { part: "b", value: { kind: "yes" } },
  ];
  try {
    // At once, taken.
    let rec = feltList(HM);
    const now = S.answerManyNow("r", yes);
    assert.deepEqual(notices(rec), ["success"], "felt in the call that sends it");
    globalThis.__sent.at(-1).res({ ok: true, rev: 4, output: {} });
    assert.equal((await now.settle).ok, true);
    assert.deepEqual(notices(rec), ["success"], "never a second success");

    // At once, refused later.
    rec = feltList(HM);
    const refused = S.answerManyNow("r", yes);
    globalThis.__sent.at(-1).res({ ok: false, reason: "the ask is not open", rejected: {} });
    assert.equal((await refused.settle).ok, false);
    assert.deepEqual(notices(rec), ["success", "warning"]);

    // At once, taken back with Undo while it was on its way: no warning.
    rec = feltList(HM);
    const undone = S.answerManyNow("r", yes);
    S.markUndone("r");
    globalThis.__sent.at(-1).res({ ok: true, rev: 5, output: { left_asks: ["r"] } });
    assert.equal((await undone.settle).undone, true);
    assert.deepEqual(notices(rec), ["success"], "Undo is quiet");

    // At once, the wire throws: a warning, never success.
    rec = feltList(HM);
    globalThis.__sendThrows = true;
    const lost = S.answerManyNow("r", yes);
    assert.equal((await lost.settle).ok, false);
    assert.deepEqual(notices(rec), ["warning"]);

    // A row's tick that waits for the hub: success as its batch goes out, once; a warning only if refused.
    const plan = [approve("a"), approve("b")].map((p) => ({ part: p, says: ["Approve"], step: { how: "answer", value: { kind: "yes" } }, mine: null }));
    rec = feltList(HM);
    const sent = globalThis.__sent.length;
    const row = S.sendRow("r", plan);
    await untilSent(sent, "the row's batch");
    assert.deepEqual(notices(rec), ["success"], "felt before the hub answers");
    globalThis.__sent.at(-1).res({ ok: true, rev: 6, output: {} });
    assert.equal((await row).ok, true);
    assert.deepEqual(notices(rec), ["success"], "never a second success at the end");

    rec = feltList(HM);
    const sent2 = globalThis.__sent.length;
    const rowRefused = S.sendRow("r", plan);
    await untilSent(sent2, "the refused row's batch");
    globalThis.__sent.at(-1).res({ ok: false, reason: "the ask is not open", rejected: {} });
    assert.equal((await rowRefused).ok, false);
    assert.deepEqual(notices(rec), ["success", "warning"]);

    // Drafts in a row: each goes quiet, the row felt once as the first goes out.
    rec = feltList(HM);
    globalThis.__draftOpts = [];
    const drafts = [approve("a"), approve("b")].map((p) => ({ part: p, says: ["Send"], step: { how: "draft" }, mine: null }));
    assert.equal((await S.sendRow("r", drafts)).ok, true);
    assert.deepEqual(notices(rec), ["success"], "two drafts, one feel");
    assert.ok(globalThis.__draftOpts.length === 2 && globalThis.__draftOpts.every((o) => o?.quiet === true), "each draft quiet");

    // A row rejected on its way (#51394 n2): a warning, as AskCard's is, and the rejection still reaches its caller.
    // Its edit's send rejected before anything went: a warning alone.
    rec = feltList(HM);
    globalThis.__flushRejects = true;
    await assert.rejects(S.sendRow("r", plan), /connection/);
    assert.deepEqual(notices(rec), ["warning"], "an edit's rejection: never success, a warning");
    globalThis.__flushRejects = false;
    // A draft throwing after it went: success as it went, then the warning.
    rec = feltList(HM);
    globalThis.__draftThrows = true;
    await assert.rejects(S.sendRow("r", drafts), /connection/);
    assert.deepEqual(notices(rec), ["success", "warning"], "a draft's rejection: a warning after its success");
  } finally {
    HM.resetHaptics();
    for (const k of ["__copy", "__sent", "__sendThrows", "__draftOpts", "__flushRejects", "__draftThrows"]) delete globalThis[k];
  }
});

test("a draft's Send is felt as its yes goes out, before the hub answers; a warning if refused; quiet hands it to the caller", async () => {
  const [HM, D] = await loadMany(["platform/haptics", "asks/Draft"], {
    "./index": "const getPlatform = () => ({ haptics: null });",
    "solid-js": "const For = null, Show = null, createEffect = () => {}, createSignal = (v) => { let x = v; return [() => x, (f) => (x = typeof f === 'function' ? f(x) : f)]; };",
    "../md/Words": "const MdWords = null;",
    "../sync": HELD_SEND,
    "./ShownOnce": "const withOnce = (x) => x;",
    "./askRow": "const answering = (_ids, p) => p;",
    "../ui": "const Ic = null, str = (v) => (v == null ? '' : String(v));",
    "./held": "const heldNow = () => ({}), heldOf = () => ({}), hold = () => {}, refusedAsRewritten = () => {};",
    "./noteWords": 'const NOTE_UPLOADING = () => "Uploading…", noteCarried = () => ({}), noteGoing = () => false, noteSaid = (words) => words ?? "";',
    "./noteAttach": "const clearNoteCarried = () => {};",
    "./refusalWords": "const REWRITTEN = 'rewritten', isRewrittenRefusal = (r) => /rewritten/.test(String(r));",
    "./lead": "const noteWith = () => undefined;",
    "./dictatedAnswer": "const signAnswer = (_d, value, note) => ({ value, note });",
    "./expect": "const expectRev = () => ({});",
  });
  const part = (id, text = "Hello there") => ({ id, spec: { kind: "draft", text } });
  globalThis.__sent = [];
  try {
    let rec = feltList(HM);
    const ok = D.sendDraft("d", part("p1"));
    assert.deepEqual(globalThis.__sent.map((x) => x.name), ["ask.answer"], "the yes went in this same call");
    assert.deepEqual(notices(rec), ["success"], "felt before the hub answers");
    globalThis.__sent.at(-1).res({ ok: true });
    assert.equal(await ok, true);
    assert.deepEqual(notices(rec), ["success"], "never a second success");

    rec = feltList(HM);
    const no = D.sendDraft("d", part("p2"));
    globalThis.__sent.at(-1).res({ ok: false, reason: "the ask is not open" });
    assert.equal(await no, false);
    assert.deepEqual(notices(rec), ["success", "warning"]);

    // Nothing to send: a warning, nothing sent.
    rec = feltList(HM);
    const before = globalThis.__sent.length;
    assert.equal(await D.sendDraft("d", part("p3", "  ")), false);
    assert.equal(globalThis.__sent.length, before);
    assert.deepEqual(notices(rec), ["warning"]);

    // Quiet: nothing felt here, its caller told as the yes goes out.
    rec = feltList(HM);
    let told = 0;
    const quiet = D.sendDraft("d", part("p4"), { quiet: true, sent: () => told++ });
    assert.equal(told, 1, "told in the call that sends it");
    globalThis.__sent.at(-1).res({ ok: false, reason: "the ask is not open" });
    assert.equal(await quiet, false);
    assert.deepEqual(notices(rec), [], "quiet, taken or refused");
  } finally {
    HM.resetHaptics();
    delete globalThis.__sent;
  }
});

test("a part that answers by itself (pre-flight, outward draft, secret lease, Not now, Deny, a secret) is felt as it goes; a warning if refused", async () => {
  const [HM, F] = await loadMany(["platform/haptics", "asks/answerFelt"], {
    "./index": "const getPlatform = () => ({ haptics: null });",
    "../sync": HELD_SEND,
    "./askRow": "const answering = (_ids, p) => p;",
  });
  globalThis.__sent = [];
  try {
    // Taken: success in the call that sends it, nothing more once the hub takes it.
    let rec = feltList(HM);
    const ok = F.answerFelt("a", "p", { kind: "yes" }, { expect_rev: 4 });
    assert.deepEqual(globalThis.__sent.map((x) => [x.name, x.args.value.kind, x.args.expect_rev, x.args.through]), [["ask.answer", "yes", 4, "web"]], "sent in this same call");
    assert.deepEqual(notices(rec), ["success"], "felt before the hub answers");
    globalThis.__sent.at(-1).res({ ok: true });
    assert.equal((await ok).ok, true);
    assert.deepEqual(notices(rec), ["success"], "never a second success");

    // Refused by the hub: the answer as it came, and a warning.
    rec = feltList(HM);
    const refused = F.answerFelt("a", "p", { kind: "no" }, {});
    globalThis.__sent.at(-1).res({ ok: false, reason: "the ask is not open" });
    assert.equal((await refused).reason, "the ask is not open");
    assert.deepEqual(notices(rec), ["success", "warning"]);

    // Lost on the wire: rejects as the send did, with a warning.
    rec = feltList(HM);
    const lost = F.answerFelt("a", "p", { kind: "no" }, {});
    globalThis.__sent.at(-1).rej(new Error("connection"));
    await assert.rejects(lost, /connection/);
    assert.deepEqual(notices(rec), ["success", "warning"]);

    // Never went (the send threw at once): a rejection, never a throw in the call, and a warning alone.
    rec = feltList(HM);
    globalThis.__sendThrows = true;
    let never;
    assert.doesNotThrow(() => (never = F.answerFelt("a", "p", { kind: "yes" }, {})));
    await assert.rejects(never, /connection/);
    assert.deepEqual(notices(rec), ["warning"], "never success for one that never went");
  } finally {
    HM.resetHaptics();
    for (const k of ["__sent", "__sendThrows"]) delete globalThis[k];
  }

  // Every part that answers by itself sends through it (#51394 n4), never a bare `ask.answer` of its own.
  for (const f of ["PreflightApprovalPart", "ComputerUsePart", "ConnectPart", "SpendApprovalPart", "SecretPart"]) {
    const text = source(`asks/${f}.tsx`);
    assert.match(text, /import \{ answerFelt(?:, whyNot)? \} from "\.\/answerFelt";/, `${f} imports answerFelt`);
    assert.match(text, /await answerFelt\(|const going = answerFelt\([^\n]*\);[\s\S]{0,120}?await going;/, `${f} answers through answerFelt`);
    assert.doesNotMatch(text, /send\("ask\.answer"/, `${f}: no unfelt ask.answer`);
  }

  // The ask's own page: a pre-flight refusal (a note refused, the pinned files' carry refused) is felt as one (#51394 n3).
  const view = source("asks/AskView.tsx");
  assert.match(view, /const why = await notesLanded\(pages\);\s*setBusy\(false\);\s*if \(why\) \{[^}]*hapticNotify\("warning"\);\s*return void setRefused\(why\);/);
  // What changes? opened instead is no refusal: nothing is felt (waves/active #57968 Minor 2; mounted, in Chrome:
  // deliverables-un1-browser.test.mjs).
  assert.match(view, /const stoppedCarry = \([^)]*\) => \{\s*if \(end !== "prompted"\) hapticNotify\("warning"\);\s*dropPlace\(\);\s*setBusy\(false\);\s*\};/);
  assert.equal((view.match(/const end = await carried\([^\n]*\);\s*if \(end !== true\) return void stoppedCarry\(end\);/g) ?? []).length, 2, "both carries felt when refused");
  // Before a part with its own controls (`ensureActive`): refused, felt and said by that part; What changes? opened, neither
  // that part's answer nor any other goes.
  assert.match(view, /const end = await carried\([^\n]*\);\s*\/\/[^\n]*\n\s*if \(end === "prompted"\) return ANSWER_EARLIER\(\);\s*if \(!end\) return refuse\(/);
  assert.equal((view.match(/await carried\(/g) ?? []).length, 3, "no carry refused in silence");

  // An outward draft's Send whose edit is refused first (refused, rewritten under it, or lost: `save` says why) sends
  // nothing, felt as one refused (`warning`) before its answer is short-circuited, as AskCard's are (#52262 m1).
  const od = source("asks/OutwardDraftPart.tsx");
  assert.match(od, /import \{ hapticNotify \} from "\.\.\/platform\/haptics";/);
  assert.match(od, /const s = await save\(e\);\s*(?:\/\/[^\n]*\n\s*)*if \(s\.why\) hapticNotify\("warning"\);\s*const going = s\.why \? null : answerOnce\(/, "an edit refused before Send: a warning");
  // Every way `save` refuses says why, so each is felt: the hub's refusal, a rewrite under it, a throw, a step refused.
  const saveFn = od.slice(od.indexOf("const save = async"), od.indexOf("const onSave = async"));
  assert.match(saveFn, /if \(step\.kind === "refuse"\) return \{ why: step\.why, rev: \{\} \};/);
  assert.match(saveFn, /return \{ why: REWRITTEN\(\), rev: \{\} \};/);
  assert.match(saveFn, /return \{ why: plainWords\(reason, "Edits not saved"\) \|\| "Edits not saved", rev: \{\} \};/);
  assert.match(saveFn, /\} catch \{\s*return \{ why: "Edits not saved", rev: \{\} \};/);
  assert.equal((saveFn.match(/why: ""/g) ?? []).length, 3, "only its three saved/skip paths say no why");
});

test("native haptics: iOS keeps its generators made and prepared and plays at once on the main thread; both shells tick a selection", () => {
  const swift = readFileSync(resolve(here, "../../../mobile/ios/PillNativePlugin/PillNativePlugin.swift"), "utf8");
  assert.match(swift, /CAPPluginMethod\(name: "hapticsSelection", returnType: CAPPluginReturnPromise\)/);
  for (const g of ["lightImpactGenerator = UIImpactFeedbackGenerator(style: .light)", "mediumImpactGenerator = UIImpactFeedbackGenerator(style: .medium)", "heavyImpactGenerator = UIImpactFeedbackGenerator(style: .heavy)", "notificationGenerator = UINotificationFeedbackGenerator()", "selectionGenerator = UISelectionFeedbackGenerator()"]) {
    assert.ok(swift.includes(`private lazy var ${g}`), `kept: ${g}`);
  }
  const haptics = swift.slice(swift.indexOf("// MARK: - Haptics"), swift.indexOf("// MARK: - Sharing"));
  assert.doesNotMatch(haptics, /FeedbackGenerator\(/, "never one made cold per tap");
  assert.doesNotMatch(haptics, /DispatchQueue\.main\.async/, "never a hop when already on the main thread");
  assert.equal((haptics.match(/onMain \{ \[weak self\] in/g) ?? []).length, 3);
  assert.match(haptics, /self\.notificationGenerator\.notificationOccurred\(type\)\s*self\.notificationGenerator\.prepare\(\)/, "prepared again after it fires");
  assert.match(haptics, /@objc func hapticsSelection\(_ call: CAPPluginCall\) \{[\s\S]*?selectionGenerator\.selectionChanged\(\)/);
  assert.match(swift, /private func onMain\(_ work: @escaping \(\) -> Void\) \{\s*if Thread\.isMainThread \{ work\(\) \} else \{ DispatchQueue\.main\.async\(execute: work\) \}/);
  assert.match(swift, /PillLinks\.shared\.plugin = self\s*\/\/[^\n]*\n\s*warmHaptics\(\)/, "warmed on load");
  assert.match(swift, /@objc private func didBecomeActive\(_ note: Notification\) \{[^}]*\/\/[^\n]*\n\s*warmHaptics\(\)\s*\}/, "and on return to the front");

  const kt = asEnglish(readFileSync(resolve(here, "../../../mobile/android/app/src/main/java/dev/pill/app/PillNativePlugin.kt"), "utf8"));
  assert.match(kt, /@PluginMethod\s*fun hapticsSelection\(call: PluginCall\) \{\s*onMain \{\s*haptic\(HapticFeedbackConstants\.CLOCK_TICK\)/);
  assert.match(kt, /private fun onMain\(work: \(\) -> Unit\) \{\s*if \(Looper\.myLooper\(\) == Looper\.getMainLooper\(\)\) work\(\) else bridge\.executeOnMainThread \{ work\(\) \}/);
  const ktHaptics = kt.slice(kt.indexOf("fun hapticsImpact("), kt.indexOf("private fun haptic(constant: Int)"));
  assert.doesNotMatch(ktHaptics, /bridge\.executeOnMainThread \{\n/, "never queued at the Looper's tail from the main thread");
  // Capacitor calls a plugin off the main thread: the Vibrator's haptics (thread-safe, API 29+) play right there, with
  // no hop to main; only the view haptics go through `onMain` (#51394 n1).
  const ktImpact = kt.slice(kt.indexOf("fun hapticsImpact("), kt.indexOf("fun hapticsNotify("));
  assert.match(ktImpact, /if \(Build\.VERSION\.SDK_INT >= 29\) \{[\s\S]*?vibrate\([\s\S]*?\)\s*return call\.resolve\(JSObject\(\)\)\s*\}\s*onMain \{/, "impacts vibrate off-main before any onMain");
  const ktNotify = kt.slice(kt.indexOf("fun hapticsNotify("), kt.indexOf("fun hapticsSelection("));
  assert.match(ktNotify, /if \(Build\.VERSION\.SDK_INT >= 29 && type == "warning"\) \{\s*vibrate\(VibrationEffect\.EFFECT_DOUBLE_CLICK\)\s*return call\.resolve\(JSObject\(\)\)\s*\}\s*onMain \{/, "a warning vibrates off-main");
  assert.doesNotMatch(ktNotify.slice(ktNotify.indexOf("onMain {")), /vibrate\(/, "no Vibrator haptic hops to main");

  const readme = readFileSync(resolve(here, "../../../mobile/README.md"), "utf8");
  assert.match(readme, /\| `hapticsSelection` \| `\{\}` \| `\{\}`/);
  assert.doesNotMatch(readme, /plays at once when called on the main thread/, "never claims a fast path calls from the web rarely take");
  assert.match(readme, /Capacitor calls plugin methods off the main thread/);
  // The web side already asks for it where the shell has it.
  assert.match(source("platform/native.ts"), /if \(typeof plugin\?\.hapticsSelection === "function"\) await call\("hapticsSelection"\);/);
});

// ------------------------------------------------------------------------------------------------ in a browser

const HUB = resolve(here, "../../../target/release/pill-hub");
const browserReady = existsSync(HUB) && !!process.env.CHROME;

test("on a phone under a finger: a row swiped right shows Pin and Unread; Unread weighs it new; a long swipe pins with Undo; a swipe back follows the finger", { skip: !browserReady && "no release pill-hub or CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
  const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
  const app = await openApp({ quiet: true, width: 390, height: 844, signal: t.signal });
  const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
  // Brought clear of the dock first: a row drawn under the dock (fixed over the column's foot) is never the finger's, which
  // would land on the dock. Scrolled again until it holds: for a second after its project is opened the column puts its
  // scroll back (`sidebarScroll.ts` RESTORE_FOR_MS) unless a hand is on it, which a scroll set here is not, and the list may
  // still settle its order. Its box is given back only once what is under its middle is the row itself.
  const clear = async (el) => {
    const until = Date.now() + 5000;
    for (;;) {
      await app.run(`(() => { const e = ${el}; const s = e && e.closest('.col'); if (!s) return; const r = e.getBoundingClientRect(), d = document.querySelector('.u-dock')?.getBoundingClientRect(); const foot = d ? d.top - 8 : innerHeight; if (r.bottom > foot) s.scrollTop += r.bottom - foot + 8; })()`);
      await sleep(120);
      const b = await app.run(`(() => { const e = ${el}; if (!e) return { under: "no row" }; const r = e.getBoundingClientRect(), d = document.querySelector('.u-dock')?.getBoundingClientRect(); const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { x: r.left, y: r.top, w: r.width, h: r.height, on: e.contains(hit) && r.bottom <= (d ? d.top : innerHeight), under: hit && (hit.getAttribute("class") || hit.tagName) }; })()`);
      if (b.on) return b;
      assert.ok(Date.now() < until, `the row is under the finger, clear of the dock: ${J(b)}`);
    }
  };
  const drag = async (el, x0, dx, { steps = 10, lift = true } = {}) => {
    const b = await clear(el);
    const y = b.y + b.h / 2;
    const x = x0 ?? b.x + b.w / 2;
    await touch("touchStart", x, y);
    for (let i = 1; i <= steps; i++) {
      await touch("touchMove", x + (dx * i) / steps, y);
      await sleep(16);
    }
    if (lift) await touch("touchEnd");
  };
  // The demo at rest (`quiet`: every seeded first turn told, none after): no thread working for two seconds running. While
  // one works, each line it says makes its row unread again (Read pressed, the tray offers Read still), and a turn that
  // starts or ends moves its row between the list and Working, out from under the finger.
  const atRest = async () => {
    let working = [];
    let still = 0;
    for (const end = Date.now() + 90_000; Date.now() < end; await sleep(250)) {
      working = rows(app.hub, "thread").filter((t) => t.state === "running" || (!!t.turn && t.state !== "queued"));
      still = working.length ? 0 : still + 1;
      if (still >= 8) return;
    }
    throw new Error(`the demo did not come to rest: ${J(working.map((t) => ({ title: t.title, state: t.state, turn: !!t.turn })))}`);
  };
  try {
    await atRest();
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    // Nothing read yet, whenever the first turns ended: a row told is unread, so Read is always there to press below.
    await app.run(`localStorage.setItem('pill.seen.threads', JSON.stringify({ base: 0, at: {} })), true`);
    // Loaded again under the finger: the swipe back is put in as the shell starts, for a coarse pointer.
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
    await app.until(`typeof __pill !== 'undefined' && matchMedia('(pointer: coarse)').matches && !!document.querySelector('.col, .main')`, 30_000);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const LIST = ".col section[aria-label=Discussions]";
    // The first row's thread, not running: a running one's new words weigh it new again by themselves the moment it is
    // read, so its tray never offers Unread. It alone is waited for (others of the demo's run for as long as it does),
    // and one queued behind them says nothing meanwhile.
    const rests = async (id) => {
      for (const end = Date.now() + 90_000, seen = []; ; await sleep(200)) {
        const t = rows(app.hub, "thread").find((x) => x.id === id);
        seen.push(!!t && t.state !== "running");
        if (seen.slice(-5).filter(Boolean).length === 5) return true;
        if (Date.now() > end) return false;
      }
    };
    const names = await app.until(`(() => { const l = [...document.querySelectorAll(${J(`${LIST} li.trw .row .one`)})].map((e) => e.textContent); return l.length >= 3 && l; })()`, 20_000);
    // The first row told and unread (never one still queued behind its model, with nothing said in it).
    const title = await app.until(`document.querySelector(${J(`${LIST} li.trw[data-reading=new] .row .one`)})?.textContent`, 10_000);
    const rowOf = `[...document.querySelectorAll(${J(`${LIST} li.trw`)})].find((l) => l.querySelector('.row .one')?.textContent === ${J(title)})`;
    const tid = rows(app.hub, "thread").find((t) => t.project === project && t.title === title)?.id;
    assert.ok(tid, "the row's thread");
    assert.ok(await rests(tid), "the row's thread came to rest");

    // At rest the leading tray is never drawn, and a mouse-less screen reader still finds the trailing actions.
    assert.equal(await app.run(`getComputedStyle(${rowOf}.querySelector('.sw-lead')).display`), "none");

    // Swiped right part of the way, and let go open: Pin and Unread, each a finger's size, 8px clear of the start.
    await drag(rowOf, null, 110);
    await app.until(`${rowOf}?.dataset.sw === 'open' && ${rowOf}?.dataset.swDir === 'right'`, 5000);
    await sleep(350);
    const lead = await app.run(`(() => { const li = ${rowOf}; const r = li.getBoundingClientRect(); return [...li.querySelectorAll('.sw-lead button')].filter((b) => b.checkVisibility()).map((b) => { const x = b.getBoundingClientRect(); return { label: b.getAttribute('aria-label').split(' ')[0], w: Math.round(x.width), h: Math.round(x.height), left: Math.round(x.left - r.left) }; }); })()`);
    assert.deepEqual(lead.map((b) => b.label), ["Pin", "Mark"], J(lead));
    assert.ok(lead.every((b) => b.w >= 44 && b.h >= 44), `44px targets: ${J(lead)}`);
    assert.ok(lead[0].left >= 8, `8px clear of the row's start: ${J(lead)}`);
    // Each drawn as a full capsule with no outline, its label clear of the round ends.
    const shape = await app.run(`[...${rowOf}.querySelectorAll('.sw-lead button')].filter((b) => b.checkVisibility()).map((b) => { const cs = getComputedStyle(b, '::before'); const r = b.getBoundingClientRect(); const l = b.querySelector('.ral'); const lr = l && l.checkVisibility() ? l.getBoundingClientRect() : null; return { h: parseFloat(cs.height), radius: parseFloat(cs.borderTopLeftRadius), border: parseFloat(cs.borderTopWidth), inset: lr ? Math.round(Math.min(lr.left - r.left, r.right - lr.right)) : null }; })`);
    assert.ok(shape.every((p) => p.radius >= p.h / 2 && p.border === 0 && (p.inset === null || p.inset >= 10)), `capsules, no outline: ${J(shape)}`);
    const trail = await app.run(`getComputedStyle(${rowOf}.querySelector(':scope > .ra')).visibility`);
    assert.equal(trail, "hidden", "the trailing tray stays out of sight");

    // A thread with something new offers Read: read, the row weighs as read, and the tray then offers Unread.
    assert.ok(await app.run(`!!${rowOf}.querySelector('.sw-lead .swl-read')`), "an unread row offers Read");
    await app.run(`${rowOf}.querySelector('.sw-lead .swl-read').click()`);
    await app.until(`${rowOf}?.dataset.reading === 'read' && !${rowOf}?.dataset.sw`, 5000);
    await drag(rowOf, null, 110);
    await app.until(`${rowOf}?.dataset.sw === 'open' && !!${rowOf}.querySelector('.sw-lead .swl-unread')`, 5000);
    // Unread: the row weighs as new, and stays so across a reload until the thread is opened.
    await app.run(`${rowOf}.querySelector('.sw-lead .swl-unread').click()`);
    await app.until(`${rowOf}?.dataset.reading === 'new'`, 5000);
    await app.until(`!${rowOf}?.dataset.sw`, 5000);
    assert.equal(await app.run(`JSON.parse(localStorage.getItem('pill.seen.threads')).at[${J(tid)}]?.unread`), true);

    // A long swipe right pins it, said with Undo; Undo unpins.
    const wasPinned = rows(app.hub, "thread").find((t) => t.id === tid)?.pinned === true;
    await drag(rowOf, null, 300, { steps: 14 });
    const pinToast = `document.querySelector('.u-toast-item:not([data-leaving])[data-toast=${J(`pin:${tid}`)}]')`;
    await app.until(`!!${pinToast}`, 5000);
    const deadline = Date.now() + 8000;
    while (rows(app.hub, "thread").find((t) => t.id === tid)?.pinned === wasPinned) {
      if (Date.now() > deadline) throw new Error("not pinned in time");
      await sleep(150);
    }
    await app.run(`[...${pinToast}.querySelectorAll('.u-toast-a')].find((b) => /Undo/.test(b.textContent)).click()`);
    const back = Date.now() + 8000;
    while (rows(app.hub, "thread").find((t) => t.id === tid)?.pinned !== wasPinned) {
      if (Date.now() > back) throw new Error("not unpinned in time");
      await sleep(150);
    }

    // A thread opened from the list scrolled down, then a swipe in from the left edge held halfway: the pane follows the
    // finger over the list, put back where it was scrolled (#45371), with no mark over the pane.
    cmd(app.hub, "thread.rename", { thread: tid, title });
    // Scrolled for real (Review 1 P2-3): set past the column's put-back window (`sidebarScroll.ts` RESTORE_FOR_MS) and read
    // back once it holds, so the peek below proves its scroll is put back, never a list that was at its top anyway.
    let scrolled = 0;
    for (let i = 0; i < 12 && scrolled < 40; i++) {
      await sleep(250);
      await app.run(`(() => { const c = document.querySelector('.app.r27 > .col'); c.scrollTop = Math.min(160, c.scrollHeight - c.clientHeight); })()`);
      await sleep(250);
      scrolled = await app.run(`Math.round(document.querySelector('.app.r27 > .col').scrollTop)`);
    }
    assert.ok(scrolled >= 40, `the list scrolled down before the thread is opened: ${scrolled}`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
    await sleep(500);
    await touch("touchStart", 6, 420);
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", 6 + 17 * i, 420);
      await sleep(16);
    }
    await sleep(60);
    const mid = await app.run(`(() => { const a = document.querySelector('.app.r27'); const p = a.querySelector(':scope > [data-swb-pane]'); const c = a.querySelector(':scope > .col'); return { head: a.querySelectorAll(':scope > .sh [aria-label^=Back]').length, active: a.dataset.swbActive ?? null, peek: a.dataset.swbPeek ?? null, x: p && new DOMMatrix(getComputedStyle(p).transform).m41, own: a.getAttribute('style'), transform: p && getComputedStyle(p).transform, col: c && getComputedStyle(c).display, top: c && c.scrollTop, mark: !!document.querySelector('.u-swb:not([data-out])'), z: p && getComputedStyle(p).zIndex, scrim: !!a.querySelector(':scope > .u-swb-scrim') }; })()`);
    assert.equal(mid.active, "drag", J(mid));
    assert.equal(mid.peek, "side", `Back goes to the list: it peeks (${J(mid)})`);
    assert.ok(Math.abs(mid.top - scrolled) <= 1, `the list peeks where it was scrolled, not at its top: ${J({ scrolled, mid })}`);
    assert.equal(mid.mark, false, "no floating mark over the sliding pane");
    assert.equal(mid.head, 0, `the peeked list's head has no Back (#53300): ${J(mid)}`);
    assert.equal(mid.z, "5", "over the dock");
    assert.equal(mid.x, 170, "1:1 with the finger");
    assert.ok(!/--swb/.test(mid.own ?? ""), `nothing of the drag's on the app itself: ${J(mid)}`);
    assert.ok(mid.transform && mid.transform !== "none", `on the GPU: ${J(mid)}`);
    assert.equal(mid.col, "grid", "the list it came from peeks under it, laid out as it stands");
    assert.ok(mid.scrim, "dimmed");
    await touch("touchEnd");
    await app.until(`!document.querySelector('.app.r27[data-swb-active]') && !document.querySelector('[data-swb-pane]')`, 3000);
    await app.until(`!location.hash.includes(${J(`/t/${tid}`)})`, 3000);
    // Opened (and gone back from): read, and the unread mark let go.
    assert.notEqual(await app.run(`JSON.parse(localStorage.getItem('pill.seen.threads')).at[${J(tid)}]?.unread ?? false`), true);
    // The phone's list, a root: no Back left of the lockup (#53300), and nothing behind it, though Home was open before (#62368).
    assert.deepEqual(await app.run(`({ back: document.querySelectorAll('.app.r27 > .sh [aria-label^=Back]').length, behind: __pillRoute.canGoBackHistory() })`), { back: 0, behind: false });

    // Thread A, then thread B: a swipe back never shows the list under it (Back goes to thread A, not the list): the
    // pane stays, the edge's pill says "‹ <thread A>", and let go, thread A at once.
    const other = names.find((n) => n !== title);
    const tid2 = rows(app.hub, "thread").find((t) => t.project === project && t.title === other)?.id;
    assert.ok(tid2, "a second thread");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
    await app.until(`location.hash.includes(${J(`/t/${tid}`)}) && !!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid2)} } })`);
    await app.until(`location.hash.includes(${J(`/t/${tid2}`)}) && !!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
    await sleep(400);
    await touch("touchStart", 6, 420);
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", 6 + 17 * i, 420);
      await sleep(16);
    }
    await sleep(60);
    const away = await app.run(`(() => { const a = document.querySelector('.app.r27'); const c = a.querySelector(':scope > .col'); const m = document.querySelector('.u-swb:not([data-out])'); return { active: a.dataset.swbActive ?? null, peek: a.dataset.swbPeek ?? null, col: c && getComputedStyle(c).display, sh: getComputedStyle(a.querySelector(':scope > .sh')).display, label: m?.querySelector('.u-swb-l')?.textContent ?? null, labelled: !!m && 'label' in m.dataset, w: m && Math.round(m.getBoundingClientRect().width) }; })()`);
    assert.equal(away.active, null, `the pane stays: ${J(away)}`);
    assert.equal(away.peek, null);
    assert.equal(away.col, "none", "never the list drawn under it");
    assert.equal(away.sh, "none");
    assert.ok(away.labelled && away.label === title, `the pill says where Back goes: ${J(away)}`);
    assert.ok(away.w <= 180, `cut at 180px: ${J(away)}`);
    await touch("touchEnd");
    await app.until(`location.hash.includes(${J(`/t/${tid}`)}) && !location.hash.includes(${J(`/t/${tid2}`)})`, 1000);
    assert.equal(await app.run(`document.querySelector('.app.r27').dataset.swbActive ?? null`), null, "nothing held: Back at once");

    // Reload on thread B: the stack is kept for the tab (sessionStorage, #45371), so Back from it is still thread A, the
    // screen before it, never its project's list (where a reload's stack of one would climb to).
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid2)} } })`);
    await app.until(`location.hash.includes(${J(`/t/${tid2}`)}) && !!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
    await app.run(`location.reload()`);
    await app.until(`typeof __pill !== 'undefined' && location.hash.includes(${J(`/t/${tid2}`)}) && !!document.querySelector('.app.r27.phn:not(.side) > .th')`, 30_000);
    await sleep(600);
    await touch("touchStart", 6, 420);
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", 6 + 17 * i, 420);
      await sleep(16);
    }
    await sleep(60);
    const reloaded = await app.run(`(() => { const a = document.querySelector('.app.r27'); const m = document.querySelector('.u-swb:not([data-out])'); return { peek: a.dataset.swbPeek ?? null, label: m?.querySelector('.u-swb-l')?.textContent ?? null }; })()`);
    assert.equal(reloaded.peek, null, `after a reload, Back is still thread A, not the list: ${J(reloaded)}`);
    assert.equal(reloaded.label, title, `and says so: ${J(reloaded)}`);
    await touch("touchEnd");
    await app.until(`location.hash.includes(${J(`/t/${tid}`)}) && !location.hash.includes(${J(`/t/${tid2}`)})`, 3000);
  } finally {
    await app.close();
  }
});
