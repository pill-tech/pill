// Where a list opened from and gone back to is, by the real router and the real keeper of its place together (`route.ts`,
// `shell/listScroll.ts`), over a browser's history made up: with its entries named (the Navigation API) and without, its
// steps landing at once or, as a browser's do, after the screen they go to is up. Every screen here is one list. The
// keeper alone, on lists that change under it: `list-scroll.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";

// Node resolves solid-js to its server build, which runs no effects: these tests need the browser's.
const require = createRequire(import.meta.url);
const solidUrl = pathToFileURL(join(dirname(require.resolve("solid-js/package.json")), "dist/solid.js")).href;
const { createRoot, flush } = await import(solidUrl);

// ------------------------------------------------------------- a browser made up

let listeners = {};
let named = true;
let narrow = true;
/** The history: an entry keeps its name (`key`) however often it is written over, as a browser's does. */
let stack = [];
let at = 0;
let keys = 0;
/** Steps asked and not landed. */
let asked = [];
globalThis.location = { hash: "#/" };
const tell = (type) => (listeners[type] ?? []).forEach((f) => f({ type }));
const land = () => {
  const to = at + asked.shift();
  if (to < 0 || to >= stack.length) return;
  at = to;
  globalThis.location.hash = stack[at].url;
  tell("popstate");
  tell("hashchange");
  flush();
};
globalThis.history = {
  get state() {
    return stack[at].state;
  },
  get length() {
    return stack.length;
  },
  pushState: (state, _t, url) => {
    stack.splice(at + 1, Infinity, { state, url, key: `k${keys++}` });
    at = stack.length - 1;
    globalThis.location.hash = url;
  },
  replaceState: (state, _t, url) => {
    stack[at] = { ...stack[at], state, url };
    globalThis.location.hash = url;
  },
  go: (n) => void asked.push(n),
};
Object.defineProperty(globalThis, "navigation", {
  configurable: true,
  get: () => (named ? { currentEntry: { key: stack[at].key, index: at }, entries: () => stack.map(({ key }, index) => ({ key, index })) } : undefined),
});
globalThis.window = {
  matchMedia: (q) => ({ matches: q.includes("max-width") && narrow, addEventListener() {} }),
  addEventListener: (type, f) => (listeners[type] ??= []).push(f),
  removeEventListener() {},
};
globalThis.document = { activeElement: null, addEventListener() {}, documentElement: { dataset: {} } };
globalThis.getComputedStyle = () => ({ overflowY: "auto" });
globalThis.requestAnimationFrame = () => 1;
globalThis.cancelAnimationFrame = () => {};
globalThis.ResizeObserver = class {
  observe() {}
  disconnect() {}
};

/** A list 500 tall holding 3000 of rows. */
function listEl() {
  const on = {};
  let top = 0;
  return {
    isConnected: true,
    clientWidth: 390,
    clientHeight: 500,
    scrollWidth: 390,
    scrollHeight: 3000,
    scrollLeft: 0,
    children: [],
    style: { getPropertyValue: () => "", setProperty() {}, removeProperty() {} },
    get scrollTop() {
      return top;
    },
    set scrollTop(v) {
      top = Math.max(0, Math.min(v, 2500));
      (on.scroll ?? []).forEach((f) => f({ type: "scroll" }));
    },
    addEventListener: (t, f) => (on[t] ??= []).push(f),
    removeEventListener: (t, f) => (on[t] = (on[t] ?? []).filter((x) => x !== f)),
    contains: () => false,
    querySelector: () => null,
  };
}

/** The app opened at the Inbox, on a phone unless `wide`: the screen shown drawn anew as the place changes, before a step lands. */
async function opened({ names, wide = false }) {
  listeners = {};
  named = names;
  narrow = !wide;
  asked = [];
  stack = [{ state: null, url: "#/inbox", key: `k${keys++}` }];
  at = 0;
  globalThis.location.hash = "#/inbox";
  const [R, L] = await loadMany(["route", "shell/listScroll"], {
    "./sync": "const the = () => ({ view() {} }), warm = () => {};",
    "../sync": "const the = () => ({ row: () => null, list: () => undefined }), lineDown = () => false;",
    "./swipePeek": "const peeking = () => false;",
    "./window": "const scrollerOf = () => null;",
    "solid-js": `import * as solid from "${solidUrl}"; const { createSignal, createEffect, createMemo, onCleanup, untrack } = solid;`,
  });
  let up = null;
  const draw = async () => {
    flush();
    const shown = R.hashOf(R.place());
    if (up?.shown !== shown) {
      const was = up;
      const el = listEl();
      const dispose = createRoot((d) => {
        L.keepListScroll(shown)(el);
        return d;
      });
      if (was) was.el.isConnected = false;
      was?.dispose();
      up = { shown, el, dispose };
      flush();
    }
    await new Promise((r) => setTimeout(r));
  };
  await draw();
  return {
    R,
    /** A move made, its screen drawn, then the step it asked landed: where the list was as it was drawn. */
    async move(fn) {
      fn();
      await draw();
      const drawnAt = up.el.scrollTop;
      while (asked.length) land();
      await draw();
      assert.equal(up.el.scrollTop, drawnAt, "nothing moves it as the step lands");
      return [up.shown, drawnAt];
    },
    /** The browser's own Back or Forward: its screen is up only once it lands. */
    async browser(by) {
      history.go(by);
      while (asked.length) land();
      await draw();
      return [up.shown, up.el.scrollTop];
    },
    /** The app's own Back, its screen up, whose step the browser drops: the address is still the one left (`lapsed`). */
    async dropped(t) {
      t.mock.timers.enable({ apis: ["setTimeout"] });
      R.back();
      const drawn = draw();
      // The screen is in the page, its list read, before the step is taken as dropped.
      await new Promise((r) => setImmediate(r));
      asked.length = 0;
      t.mock.timers.tick(1500);
      await drawn;
      t.mock.timers.reset();
      await draw();
      return [up.shown, up.el.scrollTop];
    },
    scroll(top) {
      up.el.scrollTop = top;
    },
    close: () => up.dispose(),
  };
}

const P = (project, screen) => ({ project, screen });
const INBOX = P(null, { kind: "needs" });
const PROJECT_INBOX = P("prj_1", { kind: "needs" });
const HOME = P(null, { kind: "none" });
const ASK = P(null, { kind: "needs", ask: "ask_1" });
const PROJECT_ASK = P("prj_1", { kind: "needs", ask: "ask_2" });
const OUT = P("prj_1", { kind: "outcome", id: "out_1" });
const TASK = P("prj_1", { kind: "outcome", id: "out_1", item: "itm_1" });

for (const names of [true, false]) {
  const how = names ? "entries named" : "by the clock";

  for (const wide of [false, true]) {
    test(`a task closed onto its outcome finds the list where it was, before the browser has stepped (${wide ? "desktop" : "phone"}, ${how})`, async () => {
      const app = await opened({ names, wide });
      const { R } = app;
      await app.move(() => R.go(OUT));
      app.scroll(900);
      await app.move(() => R.go(TASK));
      assert.deepEqual(await app.move(() => R.go(OUT, { replace: true })), [R.hashOf(OUT), 900]);
      app.close();
    });

    test(`a Back the browser drops, then the list it left pressed: at its top, and the one behind it where it was (${wide ? "desktop" : "phone"}, ${how})`, async (t) => {
      const app = await opened({ names, wide });
      const { R } = app;
      app.scroll(1200);
      await app.move(() => R.go(OUT));
      app.scroll(900);
      assert.deepEqual(await app.dropped(t), [R.hashOf(INBOX), 1200], "Back's screen is up");
      assert.deepEqual([location.hash, R.stepInFlight()], [R.hashOf(OUT), false], "the browser never left");
      // Pressed, not gone back to: no entry is added, the one the browser stands on is written over.
      assert.deepEqual(await app.move(() => R.go(OUT)), [R.hashOf(OUT), 0], "pressed");
      assert.equal(history.length, 2);
      assert.deepEqual(await app.move(() => R.back()), [R.hashOf(INBOX), 1200], "Back");
      app.close();
    });

    test(`Home's Inbox, a project's picked in its place, then Home's again: at its top each time; the project's, back from its ask, where it was (${wide ? "desktop" : "phone"}, ${how})`, async () => {
      const app = await opened({ names, wide });
      const { R } = app;
      const pick = (p) => () => R.go(p, { replace: true });
      // Come back to just now, so the clock alone would take every list drawn next for one stepped back to.
      await app.move(() => R.go(ASK));
      await app.move(() => R.back());
      app.scroll(1200);
      assert.deepEqual(await app.move(pick(PROJECT_INBOX)), [R.hashOf(PROJECT_INBOX), 0]);
      app.scroll(600);
      await app.move(() => R.go(PROJECT_ASK));
      assert.deepEqual(await app.move(() => R.back()), [R.hashOf(PROJECT_INBOX), 600], "Back from its ask");
      assert.deepEqual(await app.move(pick(INBOX)), [R.hashOf(INBOX), 0], "picked, not gone back to");
      app.close();
    });
  }

  test(`a phone's root pressed is at its top; the screens the browser still holds ahead of it, and the root itself by Back, are where they were (${how})`, async () => {
    const app = await opened({ names });
    const { R } = app;
    app.scroll(1200);
    await app.move(() => R.go(ASK));
    assert.deepEqual(await app.move(() => R.back()), [R.hashOf(INBOX), 1200], "Back");
    await app.move(() => R.go(OUT));
    app.scroll(900);
    await app.move(() => R.go(TASK));
    // The dock's Inbox from two screens deep: written over the stack's first entry, the one the Inbox was left on.
    assert.deepEqual(await app.move(() => R.go(INBOX)), [R.hashOf(INBOX), 0], "pressed");
    app.scroll(300);
    assert.deepEqual(await app.browser(1), [R.hashOf(OUT), 900], "the browser's Forward, past the root");
    assert.deepEqual(await app.browser(-1), [R.hashOf(INBOX), 300], "and its Back");
    // Another root over that entry, then the Inbox over it again.
    await app.browser(1);
    assert.deepEqual(await app.move(() => R.go(HOME)), [R.hashOf(HOME), 0]);
    assert.deepEqual(await app.move(() => R.go(INBOX)), [R.hashOf(INBOX), 0]);
    app.close();
  });
}
