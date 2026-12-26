// A phone's Back is bounded by its roots (waves/active #62368): Home, a project's list, the Inbox and what More opens
// have nothing behind them, whatever was opened before; a screen pushed from one goes back the way it came (a list to its
// detail, or a jump across the app) and stops at that root. A desktop and an iPad keep the whole session's stack. The
// real `route.ts` over a browser history stood in for, whose steps land at once or, as a browser's do, later.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");

const writes = [];
let listeners = {};
let stack = [{ state: null, url: "#/" }];
let at = 0;
let narrow = true;
/** Steps asked and not landed, while `slow`. */
let slow = false;
let asked = [];
globalThis.location = { hash: "#/" };
const tell = (type) => (listeners[type] ?? []).forEach((f) => f());
const moveTo = (i) => {
  // Past either end a browser stays where it is.
  if (i < 0 || i >= stack.length) return;
  at = i;
  globalThis.location.hash = stack[at].url;
  tell("popstate");
  tell("hashchange");
};
globalThis.history = {
  get state() {
    return stack[at].state;
  },
  get length() {
    return stack.length;
  },
  pushState: (s, _t, url) => {
    writes.push(["push", url]);
    stack.splice(at + 1, Infinity, { state: s, url });
    at = stack.length - 1;
    globalThis.location.hash = url;
  },
  replaceState: (s, _t, url) => {
    writes.push(["replace", url]);
    stack[at] = { state: s, url };
    globalThis.location.hash = url;
  },
  go: (n) => {
    writes.push(["go", n]);
    if (slow) asked.push(n);
    else moveTo(at + n);
  },
};
/** The next step asked lands. */
const land = () => {
  moveTo(at + asked.shift());
  flush();
};
globalThis.window = {
  matchMedia: (q) => ({
    get matches() {
      return q.includes("max-width") && narrow;
    },
    addEventListener() {},
  }),
  addEventListener: (type, f) => (listeners[type] ??= []).push(f),
};
globalThis.performance ??= { now: () => 0 };
const { flush } = await import(import.meta.resolve("solid-js"));

const STUBS = {
  "./sync": "const the = () => ({ view() {} }), warm = () => {};",
  "../sync": "const the = () => ({ row: () => null, list: () => undefined });",
};
/** The router loaded afresh at `hash`, on a phone unless `wide` (in a pop-out: `popout`), with no history of its own. */
async function opened(hash, { wide = false, popout = false } = {}) {
  listeners = {};
  narrow = !wide;
  slow = false;
  asked = [];
  stack = [{ state: null, url: hash }];
  at = 0;
  globalThis.location.hash = hash;
  // Read by the first call, and kept: made here, while the address says so.
  globalThis.location.search = popout ? "?popout=1" : "";
  const [R, D, T] = await loadMany(["route", "shell/dock", "terminal/offered"], STUBS);
  R.canGoBack();
  writes.length = 0;
  return { R, D, T };
}
/** The window made a phone's or a desktop's, as one narrowed beside another app. */
const resized = (phone) => {
  narrow = phone;
  tell("resize");
  flush();
};
const P = (project, screen) => ({ project, screen });
const go = (R, ...places) => {
  for (const p of places) {
    R.go(p);
    flush();
  }
};
const back = (R) => {
  const went = R.back();
  flush();
  return went;
};
const urls = () => stack.slice(0, at + 1).map((e) => e.url);

const HOME = P(null, { kind: "none" });
const LIST = P("prj_1", { kind: "none" });
const INBOX = P(null, { kind: "needs" });
const TA = P("prj_1", { kind: "thread", id: "thr_a" });
const TB = P("prj_2", { kind: "thread", id: "thr_b" });

/** The eleven roots of the spec, Files with a machine picked beside Files itself. */
const ROOTS = {
  "Home": HOME,
  "a project's list": LIST,
  "the Inbox": INBOX,
  "a project's Inbox": P("prj_1", { kind: "needs" }),
  "Home's Overview": P(null, { kind: "overview" }),
  "the Assistant": P(null, { kind: "assistant", tab: "approved" }),
  "Home's Routines": P(null, { kind: "runs" }),
  "Files": P(null, { kind: "files" }),
  "Files on a machine": P(null, { kind: "files", node: "nod_1" }),
  "Usage": P(null, { kind: "usage" }),
  "Home's Views": P(null, { kind: "views" }),
  "Settings": P(null, { kind: "settings-page" }),
};
/** Each pushed screen, and the root (or the screen) one Back from it opened cold goes up to. */
const PUSHED = {
  "a project's Overview": [P("prj_1", { kind: "overview" }), LIST],
  "a project's Routines": [P("prj_1", { kind: "runs" }), LIST],
  "a project's Wiki": [P("prj_1", { kind: "wiki" }), LIST],
  "a wiki folder": [P("prj_1", { kind: "wiki", folder: "ops" }), P("prj_1", { kind: "wiki" })],
  "a contact's Wiki": [P(null, { kind: "wiki", contact: "ctc_1" }), P(null, { kind: "assistant", tab: "approved", sel: "ctc_1" })],
  "Roles": [P("prj_1", { kind: "roles" }), LIST],
  "the Board": [P("prj_1", { kind: "board" }), LIST],
  "the Queue": [P("prj_1", { kind: "queue" }), LIST],
  "Agent Activity": [P("prj_1", { kind: "agent-discussions" }), LIST],
  "Deliverables": [P("prj_1", { kind: "deliverables" }), LIST],
  "a project's Views": [P("prj_1", { kind: "views" }), LIST],
  "an outcome": [P("prj_1", { kind: "outcome", id: "out_1" }), LIST],
  "a discussion": [TA, LIST],
  "a project's settings": [P(null, { kind: "settings-page", area: "projects", path: ["prj_1"] }), ROOTS.Settings],
  "a Home thread": [P(null, { kind: "thread", id: "thr_h" }), HOME],
  "the In-app chat": [P(null, { kind: "in-app" }), HOME],
  "a new thread": [P(null, { kind: "new" }), HOME],
  "a View": [P(null, { kind: "view", slug: "sales" }), ROOTS["Home's Views"]],
  "an ask": [P(null, { kind: "needs", ask: "ask_1" }), INBOX],
  "a project's ask": [P("prj_1", { kind: "needs", ask: "ask_1" }), ROOTS["a project's Inbox"]],
  "a notice": [P(null, { kind: "needs", notice: "ntc_1" }), INBOX],
  "a contact": [P(null, { kind: "assistant", tab: "approved", sel: "ctc_1" }), ROOTS["the Assistant"]],
  "a routine": [P(null, { kind: "runs", id: "rtn_1" }), ROOTS["Home's Routines"]],
  "a folder": [P(null, { kind: "files", node: "nod_1", path: "src" }), ROOTS["Files on a machine"]],
  "a file expanded": [P(null, { kind: "files", node: "nod_1", path: "src/a.ts", view: "expanded" }), P(null, { kind: "files", node: "nod_1", path: "src/a.ts" })],
  "a Settings area": [P(null, { kind: "settings-page", area: "models" }), ROOTS.Settings],
};

test("isRoot: the eleven roots, and every pushed screen none", async () => {
  const { isRoot } = await load("shell/dock");
  for (const [name, p] of Object.entries(ROOTS)) assert.equal(isRoot(p), true, name);
  for (const [name, [p]] of Object.entries(PUSHED)) assert.equal(isRoot(p), false, name);
});

test("no root of a phone has a Back, whatever was opened before it, nor anything behind it in the browser", async () => {
  for (const [name, root] of Object.entries(ROOTS)) {
    const { R } = await opened("#/p/prj_2/t/thr_0");
    go(R, TA, P(null, { kind: "needs", ask: "ask_1" }), TB);
    assert.equal(R.canGoBack(), true, `${name}: from a thread there is a Back`);
    go(R, root);
    assert.equal(location.hash, R.hashOf(root), name);
    assert.deepEqual(urls(), [R.hashOf(root)], `${name}: the browser has nothing behind it`);
    assert.equal(R.canGoBack(), false, `${name}: no swipe back`);
    assert.equal(R.canGoBackHistory(), false, name);
    assert.equal(R.canGoForwardHistory(), false, name);
    assert.deepEqual([R.backTarget(), R.previousPlace()], [null, null], name);
    writes.length = 0;
    assert.equal(R.back(), false, `${name}: Android's Back is the device's`);
    assert.equal(R.goBack(HOME), false, `${name}: a fallback is no way off it either`);
    flush();
    assert.deepEqual([writes, location.hash], [[], R.hashOf(root)], `${name}: nothing moved`);
  }
});

test("switching between roots writes over the one entry: the history never grows", async () => {
  const { R } = await opened("#/");
  for (let i = 0; i < 3; i++) go(R, ...Object.values(ROOTS));
  assert.equal(stack.length, 1);
  assert.ok(writes.every(([how]) => how === "replace"), JSON.stringify(writes));
  assert.equal(R.canGoBack(), false);
});

test("a pushed screen opened cold climbs, written over in place, and stops at its root", async () => {
  const { isRoot } = await load("shell/dock");
  for (const [name, [p, up]] of Object.entries(PUSHED)) {
    const { R } = await opened("#/");
    const cold = await opened(R.hashOf(p));
    assert.deepEqual(cold.R.backTarget(), up, name);
    assert.equal(back(cold.R), true, name);
    assert.equal(location.hash, cold.R.hashOf(up), name);
    let climbs = 1;
    while (back(cold.R)) assert.ok(++climbs < 8, `${name}: Back never stops`);
    assert.ok(isRoot(cold.R.place()), `${name}: stops at ${location.hash}`);
    assert.equal(stack.length, 1, `${name}: never a second entry`);
  }
});

test("down a hierarchy and back up it: each step the screen it was opened from, then the root", async () => {
  const { R } = await opened("#/");
  const out = P("prj_1", { kind: "outcome", id: "out_1" });
  const task = P("prj_1", { kind: "outcome", id: "out_1", item: "itm_1" });
  go(R, INBOX, LIST, out, task);
  assert.deepEqual(urls(), [LIST, out, task].map(R.hashOf), "from the project's list down");
  for (const want of [out, LIST]) {
    assert.equal(back(R), true);
    assert.deepEqual(R.place(), want);
  }
  assert.equal(back(R), false);
});

test("a jump returns where it was made from, then stops at that root", async () => {
  const { R } = await opened("#/");
  const ask = P(null, { kind: "needs", ask: "ask_1" });
  go(R, INBOX, ask, TA);
  assert.equal(back(R), true);
  assert.deepEqual(R.place(), ask, "Inbox, an ask, its thread: Back to the ask");
  assert.equal(back(R), true);
  assert.deepEqual(R.place(), INBOX);
  assert.equal(back(R), false, "and stop");
  // Search at Home, a thread in another project.
  go(R, HOME);
  R.go(TB, { via: "jump" });
  flush();
  assert.deepEqual(R.backTarget(), HOME);
  assert.equal(back(R), true);
  assert.deepEqual(R.place(), HOME);
  assert.equal(back(R), false);
  // A link in a thread to another project's.
  go(R, LIST, TA, TB);
  assert.equal(back(R), true);
  assert.deepEqual(R.place(), TA);
  assert.equal(back(R), true);
  assert.deepEqual(R.place(), LIST);
  assert.equal(back(R), false);
});

test("the stack goes back to its first entry: the root is up at once, said and left once, and written over it as the step lands", async () => {
  const { R } = await opened("#/");
  go(R, LIST, TA, TB);
  const said = [];
  const left = [];
  R.onNavTransition((dir, from, to) => said.push([dir, R.hashOf(from), R.hashOf(to)]));
  R.onLeave((to) => left.push(R.hashOf(to)));
  slow = true;
  go(R, INBOX);
  assert.deepEqual(R.place(), INBOX, "up before the history has moved");
  assert.deepEqual([asked, location.hash], [[-2], R.hashOf(TB)]);
  assert.deepEqual([R.stepInFlight(), R.stepAhead()], [true, -2]);
  assert.deepEqual(R.shownEntry(), { previous: null, jump: false }, "nothing behind it from its first frame");
  assert.deepEqual([R.canGoBack(), R.backTarget(), R.back(), R.goBack(HOME)], [false, null, false, false]);
  land();
  assert.deepEqual([R.stepInFlight(), location.hash, urls()], [false, "#/inbox", ["#/inbox"]]);
  assert.deepEqual([said.length, left], [1, ["#/inbox"]]);
  assert.deepEqual(asked, [], "one step");
  // What was ahead of it in the browser goes with the next screen opened.
  slow = false;
  go(R, TA);
  assert.deepEqual(stack.map((e) => e.url), ["#/inbox", R.hashOf(TA)]);
  assert.equal(back(R), true);
  assert.deepEqual([R.place(), back(R)], [INBOX, false]);
});

test("which way it goes: up to a list above the screen left is a pop; the dock's switch to another root is none", async () => {
  // Read from the router's own call: `matchMedia` here asks for no less motion.
  const cases = [
    [[LIST, P("prj_1", { kind: "outcome", id: "out_1" })], LIST, "pop"],
    [[LIST, P("prj_1", { kind: "outcome", id: "out_1" }), P("prj_1", { kind: "outcome", id: "out_1", item: "itm_1" })], LIST, "pop"],
    [[LIST, TA], INBOX, "none"],
    [[LIST], INBOX, "none"],
    [[LIST], P("prj_1", { kind: "wiki" }), "push"],
  ];
  for (const [before, to, want] of cases) {
    const { R } = await opened("#/");
    go(R, ...before);
    go(R, to);
    assert.equal(R.navTransition(), want, `${R.hashOf(before.at(-1))} to ${R.hashOf(to)}`);
  }
});

test("a leave guard is asked before a root is opened: no keeps the screen and its stack, a later yes goes then", async () => {
  const { R } = await opened("#/");
  go(R, LIST, TA, TB);
  const kept = urls();
  writes.length = 0;
  let off = R.beforeLeave(() => false);
  go(R, INBOX);
  assert.deepEqual([R.place(), urls(), writes], [TB, kept, []], "held");
  off();
  let yes;
  off = R.beforeLeave(() => new Promise((r) => (yes = r)));
  go(R, INBOX);
  assert.deepEqual([R.place(), writes], [TB, []], "not before it is answered");
  yes(true);
  await new Promise((r) => setImmediate(r));
  flush();
  off();
  assert.deepEqual([R.place(), urls()], [INBOX, ["#/inbox"]]);
});

test("a screen picked while a root's step is on its way opens from that root once it lands", async () => {
  for (const [name, next, want] of [
    ["a thread", TB, [INBOX, TB]],
    ["another root", P(null, { kind: "usage" }), [P(null, { kind: "usage" })]],
    ["the very address the step lands on", LIST, [LIST]],
    ["the same root again", INBOX, [INBOX]],
  ]) {
    const { R } = await opened("#/");
    go(R, LIST, TA);
    slow = true;
    go(R, INBOX);
    go(R, next);
    assert.deepEqual(R.place(), INBOX, `${name}: waits`);
    assert.deepEqual(asked, [-1], `${name}: no second step`);
    land();
    assert.deepEqual([R.place(), urls()], [want.at(-1), want.map(R.hashOf)], name);
    assert.equal(R.stepInFlight(), false, name);
  }
});

test("a root that says its address better as it mounts keeps it as its step lands", async () => {
  const { R } = await opened("#/");
  go(R, LIST, TA);
  slow = true;
  go(R, P(null, { kind: "files" }));
  const on = P(null, { kind: "files", node: "nod_1" });
  R.replacePlace(on);
  flush();
  land();
  assert.deepEqual([R.place(), urls()], [on, [R.hashOf(on)]]);
  assert.equal(R.canGoBack(), false);
});

test("a pushed screen whose address becomes a root's has nothing behind it", async () => {
  const { R } = await opened("#/");
  go(R, LIST, TA, P(null, { kind: "files", node: "gone", path: "src" }));
  R.replacePlace(P(null, { kind: "files", node: "nod_1" }));
  flush();
  assert.deepEqual(urls(), [R.hashOf(R.place())]);
});

test("the browser's own Back landing first never puts its screen up over the root asked for", async () => {
  const { R } = await opened("#/");
  go(R, LIST, TA, TB);
  slow = true;
  go(R, INBOX);
  // A finger's Back in a Safari tab, a moment before: the step is then taken from the entry it went to.
  moveTo(at - 1);
  flush();
  assert.deepEqual([R.place(), R.stepInFlight(), R.canGoBack()], [INBOX, true, false]);
  asked = [-1];
  land();
  assert.deepEqual([R.place(), R.stepInFlight(), urls()], [INBOX, false, ["#/inbox"]]);
});

test("a step the browser drops: the root is a stack of its own where the history stands; landing late, it keeps the screen shown", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { R } = await opened("#/");
  go(R, LIST, TA, TB);
  slow = true;
  go(R, INBOX);
  t.mock.timers.tick(1500);
  flush();
  assert.deepEqual([R.stepInFlight(), R.place(), location.hash], [false, INBOX, "#/inbox"]);
  assert.deepEqual([R.canGoBackHistory(), R.canGoBack(), R.previousPlace()], [false, false, null]);
  land();
  assert.deepEqual([R.place(), location.hash, urls()], [INBOX, "#/inbox", ["#/inbox"]], "never the list it was on its way through");
  slow = false;
  go(R, TA);
  assert.equal(back(R), true);
  assert.deepEqual([R.place(), back(R)], [INBOX, false]);
});

test("a root pressed after a Back the browser dropped: the screen that Back put up is the one left, once, and nothing stays behind the root", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { R } = await opened("#/");
  const left = [];
  const said = [];
  R.onLeave((to) => left.push(R.hashOf(to)));
  R.onNavTransition((_dir, from, to) => said.push(`${R.hashOf(from)} > ${R.hashOf(to)}`));
  /** A Back whose screen is up, the browser still on the entry it was to leave. */
  const dropped = () => {
    slow = true;
    assert.equal(back(R), true);
    asked.length = 0;
    t.mock.timers.tick(1500);
    flush();
    assert.equal(R.stepInFlight(), false);
    left.length = said.length = 0;
  };
  go(R, LIST, TA, TB);
  dropped();
  assert.deepEqual([R.place(), location.hash], [TA, R.hashOf(TB)]);
  const was = R.stackStarted();
  go(R, INBOX);
  land();
  assert.deepEqual([left, said], [["#/inbox"], [`${R.hashOf(TA)} > #/inbox`]], "left from the screen shown, not from the address");
  assert.deepEqual([R.place(), location.hash, urls(), R.canGoBack(), R.stackStarted()], [INBOX, "#/inbox", ["#/inbox"], false, was + 1]);
  assert.equal(R.pressedSinceStep(), true, "pressed since the Back that was dropped");

  slow = false;
  go(R, LIST, TA);
  dropped();
  assert.deepEqual([R.place(), location.hash], [LIST, R.hashOf(TA)], "back on the root, the address behind it");
  const again = R.stackStarted();
  go(R, LIST);
  land();
  assert.deepEqual([left, said, R.stackStarted()], [[], [], again], "the root shown, pressed: nothing is left, its list stays where it is");
  assert.equal(R.pressedSinceStep(), false, "and its screen is still the one Back put up");
  assert.deepEqual([R.place(), location.hash, urls(), R.canGoBack()], [LIST, R.hashOf(LIST), [R.hashOf(LIST)], false]);
  slow = false;
  go(R, TB);
  assert.deepEqual(said, [`${R.hashOf(LIST)} > ${R.hashOf(TB)}`]);
  assert.deepEqual([back(R), R.place(), back(R)], [true, LIST, false]);
});

test("a stack deeper than the browser keeps (50 entries): the root is a stack of its own at once, no tap waits for a step it drops", async () => {
  const { R } = await opened("#/", { wide: true });
  for (let i = 0; i < 60; i++) go(R, P("prj_1", { kind: "thread", id: `thr_${i}` }));
  // The oldest let go, as Chromium does.
  stack.splice(0, stack.length - 50);
  at = 49;
  resized(true);
  slow = true;
  go(R, INBOX);
  assert.deepEqual([asked, R.stepInFlight(), R.place(), location.hash], [[], false, INBOX, "#/inbox"], "no step asked");
  assert.deepEqual([R.canGoBack(), R.canGoBackHistory()], [false, false]);
  go(R, TA);
  assert.deepEqual(R.place(), TA, "the next tap opens at once");
  assert.deepEqual(R.backTarget(), INBOX);
  // One the browser still holds the first entry of steps back to it as ever.
  const kept = await opened("#/", { wide: true });
  for (let i = 0; i < 49; i++) go(kept.R, P("prj_1", { kind: "thread", id: `thr_${i}` }));
  resized(true);
  go(kept.R, INBOX);
  assert.deepEqual(urls(), ["#/inbox"]);
});

test("the browser's Forward left ahead of a root, then its Back and Forward again: each said the way it went", async () => {
  const { R } = await opened("#/");
  go(R, TA);
  assert.equal(back(R), true);
  go(R, INBOX);
  const said = [];
  R.onNavTransition((dir, from, to) => said.push([dir, R.hashOf(from), R.hashOf(to)]));
  const walked = (by) => {
    history.go(by);
    flush();
    return said.splice(0);
  };
  const [inbox, thread] = [INBOX, TA].map(R.hashOf);
  assert.deepEqual(walked(1), [["push", inbox, thread]]);
  assert.deepEqual(walked(-1), [["pop", thread, inbox]], "a Back, so one the browser drew is never slid again");
  assert.deepEqual(walked(1), [["push", inbox, thread]]);
  assert.deepEqual(walked(-1), [["pop", thread, inbox]]);
  // An answer that comes later says the same.
  walked(1);
  let yes;
  const off = R.beforeLeave(() => new Promise((r) => (yes = r)));
  history.go(-1);
  yes(true);
  await new Promise((r) => setImmediate(r));
  flush();
  off();
  assert.deepEqual(said, [["pop", thread, inbox]]);
  assert.deepEqual([R.place(), R.canGoBack()], [INBOX, false]);
});

test("which way the browser went is known after a reload too: the entries of a stack let go keep where they stood", async () => {
  const kept = new Map();
  globalThis.sessionStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)) };
  try {
    const first = await opened("#/");
    go(first.R, TA);
    assert.equal(back(first.R), true);
    go(first.R, INBOX);
    // The Forward left ahead of the root, and Back from it: each entry stamped again as the browser came to it.
    history.go(1);
    flush();
    history.go(-1);
    flush();
    assert.equal(location.hash, "#/inbox");
    const reloaded = async () => {
      listeners = {};
      const [R] = await loadMany(["route"], STUBS);
      const said = [];
      R.onNavTransition((dir) => said.push(dir));
      return {
        R,
        walked: (by) => {
          history.go(by);
          flush();
          return said.splice(0);
        },
      };
    };
    const a = await reloaded();
    assert.deepEqual([a.R.place(), a.R.canGoBack()], [INBOX, false]);
    assert.deepEqual(a.walked(1), ["push"], "Forward, to the thread");
    assert.deepEqual(a.walked(-1), ["pop"], "Back, to the Inbox");
    // Kept by a build from before it was (no `stood`), or spoilt: the stack is still taken back.
    for (const stood of [undefined, "x", [["a", 1], 3]]) {
      kept.set("pill.nav.stack.v1", JSON.stringify({ ...JSON.parse(kept.get("pill.nav.stack.v1")), stood }));
      assert.deepEqual((await reloaded()).R.place(), INBOX);
    }
  } finally {
    delete globalThis.sessionStorage;
  }
});

test("what a screen asks of the stack while a Back is on its way waits for it to land, before the moves pressed meanwhile", async () => {
  const { R } = await opened("#/p/prj_1");
  const FILE = P(null, { kind: "files", node: "nod_gone", path: "src/a.ts" });
  const gone = (p) => p.screen.kind === "files" && p.screen.node === "nod_gone";
  let ran = 0;
  R.afterStep(() => ran++);
  assert.equal(ran, 1, "none on its way: at once");
  go(R, TA, FILE, TB);
  slow = true;
  assert.equal(back(R), true);
  assert.deepEqual([R.place(), R.stepInFlight()], [FILE, true]);
  const seen = [];
  R.afterStep(() => {
    seen.push(R.beforeFlow(gone));
    R.closeTo(R.beforeFlow(gone), gone);
  });
  go(R, INBOX);
  assert.deepEqual(seen, [], "not yet");
  land();
  assert.deepEqual(seen, [TA], "the screen the file was opened from");
  assert.deepEqual([R.place(), asked], [TA, [-1]], "its way back asked, the Inbox still to come");
  land();
  assert.deepEqual(R.place(), INBOX);
  land();
  assert.deepEqual([urls(), R.stepInFlight(), R.canGoBack()], [["#/inbox"], false, false]);
});

test("what waits for a Back to land and throws stops neither the rest nor the moves, and is not run again", async (t) => {
  const { R } = await opened("#/p/prj_1");
  const said = t.mock.method(console, "error", () => {});
  go(R, TA, TB);
  slow = true;
  assert.equal(back(R), true);
  const ran = [];
  R.afterStep(() => {
    ran.push("first");
    throw new Error("no");
  });
  R.afterStep(() => ran.push("second"));
  go(R, INBOX);
  assert.deepEqual(ran, []);
  land();
  assert.deepEqual([ran, said.mock.callCount()], [["first", "second"], 1]);
  assert.deepEqual(R.place(), INBOX, "the move pressed meanwhile is made");
  while (asked.length) land();
  slow = false;
  go(R, TA);
  back(R);
  assert.deepEqual([ran, R.stepInFlight()], [["first", "second"], false], "once each");
});

test("a pop-out as narrow as a phone has no dock: a root there keeps the screen behind it, and a Back to it", async () => {
  for (const [name, root] of Object.entries(ROOTS)) {
    const { R } = await opened("#/p/prj_1/t/thr_a", { popout: true });
    go(R, root);
    assert.deepEqual(urls(), [TA, root].map(R.hashOf), `${name}: an entry of its own`);
    assert.deepEqual([R.canGoBack(), R.backTarget(), R.previousPlace()], [true, TA, TA], name);
    assert.equal(back(R), true, name);
    assert.deepEqual([R.place(), R.canGoForwardHistory()], [TA, true], `${name}: back on the thread`);
  }
  // A close onto a root steps back over its flow, as in a wide window; a place said better is written where it stands.
  const { R } = await opened("#/p/prj_1/t/thr_a", { popout: true });
  go(R, R.settingsAt("models"), R.settingsAt("models", "claude-code"));
  R.closeTo(R.settingsAt(), (p) => p.screen.kind === "settings-page");
  flush();
  assert.deepEqual([R.place(), R.previousPlace()], [ROOTS.Settings, TA]);
  go(R, ROOTS.Files);
  R.replacePlace(ROOTS["Files on a machine"]);
  flush();
  assert.deepEqual([R.place(), R.previousPlace()], [ROOTS["Files on a machine"], ROOTS.Settings]);
  // Nothing behind it: none to go back to.
  const cold = await opened("#/inbox", { popout: true });
  assert.deepEqual([cold.R.canGoBack(), cold.R.backTarget(), back(cold.R)], [false, null, false]);
  // The same window not a pop-out: the root is all there is.
  const plain = await opened("#/p/prj_1/t/thr_a");
  go(plain.R, INBOX);
  assert.deepEqual([urls(), plain.R.canGoBack()], [["#/inbox"], false]);
});

test("a root opened by a press is no step back (Usage keeps its choices for a real one alone)", async () => {
  const { R } = await opened("#/");
  go(R, LIST, TA);
  const before = R.lastTraversalAt();
  slow = true;
  go(R, P(null, { kind: "usage" }));
  land();
  assert.deepEqual([location.hash, R.lastTraversalAt()], [R.hashOf(R.place()), before]);
  slow = false;
  go(R, TA);
  const now = Date.now();
  assert.equal(back(R), true);
  assert.ok(R.lastTraversalAt() >= now, "a Back is");
});

test("a root pressed starts the stack again, and says so (a list's kept place is the old stack's); Back to it, itself pressed, or its address said better do not; nor does a desktop", async () => {
  const { R } = await opened("#/");
  const ASK = P(null, { kind: "needs", ask: "ask_1" });
  const n = () => R.stackStarted();
  go(R, INBOX);
  const was = n();
  go(R, ASK);
  back(R);
  assert.deepEqual([location.hash, n()], [R.hashOf(INBOX), was], "Back to it");
  go(R, INBOX);
  assert.equal(n(), was, "the same screen still");
  go(R, ASK);
  R.go(INBOX, { replace: true });
  flush();
  assert.deepEqual([location.hash, n()], [R.hashOf(INBOX), was], "closed back onto it");
  go(R, ASK, INBOX);
  assert.deepEqual([location.hash, n()], [R.hashOf(INBOX), was + 1], "pressed from the ask");
  go(R, HOME, INBOX);
  assert.equal(n(), was + 3, "each root pressed");
  // Files says which machine it shows, another root's address: written over the entry, no root opened.
  const FILES = P(null, { kind: "files" });
  const MACHINE = P(null, { kind: "files", node: "nod_1" });
  go(R, FILES);
  assert.equal(n(), was + 4);
  writes.length = 0;
  R.replacePlace(MACHINE);
  flush();
  assert.deepEqual([writes, R.place(), n(), R.pressedSinceStep()], [[["replace", R.hashOf(MACHINE)]], MACHINE, was + 4, true], "its address said better");
  const wide = (await opened("#/", { wide: true })).R;
  go(wide, INBOX, ASK, INBOX);
  assert.equal(wide.stackStarted(), 0);
});

test("closed onto the entry behind it was opened from: a step back, said so before its screen is up and long before the browser lands it (no Navigation API)", async () => {
  for (const wide of [false, true]) {
    const { R } = await opened("#/", { wide });
    const OUT = P("prj_1", { kind: "outcome", id: "out_1" });
    const TASK = P("prj_1", { ...OUT.screen, item: "itm_1" });
    go(R, LIST, OUT, TASK);
    assert.deepEqual([R.lastTraversalAt(), R.pressedSinceStep()], [0, true]);
    slow = true;
    const now = Date.now();
    let seen;
    // Told right before the screen is set.
    R.onNavTransition(() => (seen = [R.lastTraversalAt() >= now, R.pressedSinceStep()]));
    R.go(OUT, { replace: true });
    flush();
    assert.deepEqual([seen, R.place(), asked, R.stepInFlight()], [[true, false], OUT, [-1], true]);
    land();
    assert.deepEqual([location.hash, R.stepInFlight()], [R.hashOf(OUT), false]);
    slow = false;
    // Written over an entry with something else behind it, it is no step.
    go(R, TA, TASK);
    const last = R.lastTraversalAt();
    R.go(OUT, { replace: true });
    flush();
    assert.deepEqual([R.lastTraversalAt(), R.pressedSinceStep()], [last, true]);
  }
});

test("closing a flow onto a root leaves nothing of it, nor of what came before", async () => {
  const { R } = await opened("#/");
  const models = R.settingsAt("models");
  const claude = R.settingsAt("models", "claude-code");
  const owns = (p) => p.screen.kind === "settings-page";
  // Opened by a link from a thread: Settings' own list is none of the entries behind.
  go(R, LIST, TA, models, claude);
  R.closeTo(R.settingsAt(), owns);
  flush();
  assert.deepEqual([urls(), R.canGoBack()], [["#/settings"], false]);
  // An outcome closed onto the list it was opened from: one step back, a pop.
  const out = P("prj_1", { kind: "outcome", id: "out_1" });
  go(R, LIST, out, P("prj_1", { ...out.screen, item: "itm_1" }));
  writes.length = 0;
  R.closeTo(LIST, (p) => p.screen.kind === "outcome");
  flush();
  assert.deepEqual([writes, R.place(), R.navTransition(), R.canGoBack()], [[["go", -2]], LIST, "pop", false]);
});

test("a desktop's stack in a window made a phone's: a root has no Back; the next root opened clears what is behind", async () => {
  const { R } = await opened("#/", { wide: true });
  go(R, TA, INBOX);
  assert.deepEqual(R.backTarget(), TA);
  resized(true);
  assert.deepEqual([R.phone(), R.canGoBack(), R.backTarget(), R.back(), R.goBack(HOME)], [true, false, null, false, false]);
  resized(false);
  assert.deepEqual([R.canGoBack(), R.backTarget()], [true, TA], "wide again: its Back as it was");
  resized(true);
  go(R, INBOX);
  assert.deepEqual(urls(), ["#/inbox"], "the dock's Inbox pressed on the Inbox");
});

test("a desktop and an iPad: every move is an entry of its own, roots too, and Back takes each in turn", async () => {
  const { R } = await opened("#/", { wide: true });
  const walk = [LIST, TA, INBOX, P(null, { kind: "usage" }), P("prj_1", { kind: "wiki" }), ROOTS.Settings, HOME];
  go(R, ...walk);
  assert.deepEqual(writes, walk.map((p) => ["push", R.hashOf(p)]));
  for (const want of [...walk].reverse().slice(1)) {
    assert.deepEqual(R.backTarget(), want);
    assert.equal(back(R), true);
    assert.deepEqual(R.place(), want);
  }
  assert.equal(R.canGoForwardHistory(), true);
  assert.equal(R.goForward(), true);
  flush();
  assert.deepEqual(R.place(), TA);
  // A close onto a list from a flow opened elsewhere keeps what came before the flow.
  go(R, R.settingsAt("models"), R.settingsAt("models", "claude-code"));
  R.closeTo(R.settingsAt(), (p) => p.screen.kind === "settings-page");
  flush();
  assert.deepEqual([R.place(), R.previousPlace()], [ROOTS.Settings, TA]);
});

test("the roots draw no Back on a phone, and the sidebar's stays a desktop's and an iPad's", () => {
  const sidebar = source("shell/Sidebar.tsx");
  assert.equal(sidebar.match(/<SidebarBack /g).length, 1);
  assert.match(sidebar, /<Show when=\{!phone\(\) && canGoBackHistory\(\)\}>\s*<SidebarBack focusTo=\{focusTo\} \/>/);
  // But for a pop-out as narrow as a phone, with no dock under them (`rootBack`): every root draws that one, and only it.
  const wide = source("shell/wideBack.ts");
  assert.match(wide, /const wentOn = \(\): boolean => isPopoutWindow\(\) && behind\(\);/);
  assert.match(wide, /export function rootBack\(\): \(\(\) => void\) \| undefined \{\s*return phone\(\) && wentOn\(\) \? goBackNow : undefined;/);
  assert.match(source("asks/MobileInbox.tsx"), /<Page title="Inbox" root=\{!!rootBack\(\)\} back=\{rootBack\(\)\} backLabel=\{rootBackTo\(\)\} titleEnd=/);
  assert.match(source("settings/Settings.tsx"), /<Page title="Settings" layout="reading" class="us-page us-root" root=\{!!rootBack\(\)\} back=\{rootBack\(\)\} backLabel=\{rootBackTo\(\)\}>/);
  assert.match(source("usage/Usage.tsx"), /title="Usage"\s+layout="wide"\s+class="uu"\s+root=\{!!rootBack\(\)\}\s+back=\{rootBack\(\)\}/);
  assert.match(source("runs/RoutineList.tsx"), /root=\{props\.project == null && !!rootBack\(\)\}\s+back=\{props\.project != null && phone\(\) \? \(\) => void goBack\(props\.home\) : rootBack\(\)\}/);
  assert.match(source("glance/HomeOverview.tsx"), /<Show when=\{rootBack\(\)\}>\s*<button type="button" class="ib"/);
  assert.match(source("files/Files.tsx"), /<Show when=\{rootBack\(\)\}>\s*<button type="button" class="u-ib u-bar-back"/);
  assert.match(source("assistant/Assistant.tsx"), /<Show when=\{ctx\.detail\(\) \? detailBack\(\) : rootBack\(\)\}>/);
  const views = source("views/ViewsIndex.tsx");
  assert.match(views, /root=\{!props\.project && !!rootBack\(\)\}\s+back=\{phone\(\) && !props\.project \? rootBack\(\) : \(\) => back\(\)\}/, "Home's Views none, a project's its own");
  assert.match(views, /deskBack=\{listBack\(\)\}/);
});

test("a root with a Back keeps a root's title at the start; a pop-out says its project's name once (#71974)", () => {
  // Said to the bar by what draws it, never guessed from a Back being there: a pushed screen's title stays centred.
  assert.match(source("kit/Page.tsx"), /<header class="u-bar" data-under=\{under\(\) \? "1" : undefined\} data-root=\{props\.root \? "1" : undefined\}>/);
  assert.match(source("files/Files.tsx"), /<header class="u-bar" data-root=\{rootBack\(\) \? "1" : undefined\}>/);
  const kit = source("design/unified.css");
  assert.match(kit, /\.u-bar\[data-root="1"\]:has\(> \.u-bar-back\) > \.u-bar-who \{\s*justify-items: start;\s*margin-inline-start: 4px;\s*text-align: start;/);
  assert.match(kit, /\.u-bar\[data-root="1"\]:has\(> \.u-bar-back\) \.u-bar-t \{\s*font: var\(--u-t-title\);/);
  // The window's bar names the project a thread or an ask is in, not on the project's own page.
  assert.match(source("shell/PopoutBar.tsx"), /if \(screen\.kind === "overview" \|\| screen\.kind === "none" \|\| screen\.kind === "onboarding"\) return null;/);
  // That page's bar there is Home's overview's: its line only with something under it.
  assert.match(source("project/Project.tsx"), /<header class=\{\{ pgh: true, wrh: true, "ho-bar": pop \}\} data-under=\{pop && scrolled\(\) \? "1" : undefined\}>/);
});

test("the Terminal, whose keys take the dock's place, keeps its Back and what is behind it: never a screen with no way out", async () => {
  const TERM = P(null, { kind: "terminal" });
  const SHELL = P(null, { kind: "terminal", node: "nod_1", session: "tty_1" });
  const { R, D, T } = await opened("#/");
  T.terminalOfferedBy(() => true);
  assert.deepEqual([D.isRoot(TERM), D.docked(TERM), D.docked(SHELL)], [true, false, false]);
  for (const root of Object.values(ROOTS)) assert.equal(D.docked(root), true, R.hashOf(root));
  // From More over Usage: a session named in place as it opens, then its Back.
  const USAGE = P(null, { kind: "usage" });
  go(R, USAGE, TERM);
  R.replacePlace(SHELL);
  flush();
  assert.deepEqual(urls(), [USAGE, SHELL].map(R.hashOf));
  assert.deepEqual([R.canGoBack(), R.backTarget()], [true, USAGE]);
  assert.equal(R.goBack(HOME), true, "its bar's Back");
  flush();
  assert.deepEqual([R.place(), R.canGoBack()], [USAGE, false], "and stop at the root it was opened from");
  // Opened cold, the one Back (Android's, an edge swipe) goes to Home, as its bar's does, and Home stops.
  const alone = await opened(R.hashOf(SHELL));
  alone.T.terminalOfferedBy(() => true);
  assert.deepEqual([alone.R.canGoBack(), alone.R.backTarget()], [true, HOME]);
  assert.equal(back(alone.R), true, "never out of the app");
  assert.deepEqual([alone.R.place(), urls()], [HOME, ["#/"]], "written over the Terminal's own entry");
  assert.deepEqual([alone.R.canGoBack(), alone.R.backTarget(), back(alone.R)], [false, null, false]);
  // Opened cold, its bar's Back goes to Home.
  const cold = await opened(R.hashOf(SHELL));
  cold.T.terminalOfferedBy(() => true);
  assert.equal(cold.R.goBack(HOME), true);
  flush();
  assert.deepEqual([cold.R.place(), cold.R.canGoBack()], [HOME, false]);
  // Where the hub offers none, Home is drawn at its address, with the dock: a root as Home is.
  const none = await opened("#/");
  go(none.R, TA, TERM);
  assert.deepEqual([none.D.docked(TERM), none.R.canGoBack(), urls()], [true, false, [none.R.hashOf(TERM)]]);
});

test("a pop with no pane to slide away (the phone's list) plays nothing", () => {
  assert.match(source("shell/spatialTransition.ts"), /const leaving = visibleKids\(app, PANE_SEL\)\[0\] \?\? null;[^\n]*\n[^\n]*\n\s*if \(dir === "pop" && !leaving\) return cancelPhoneTransition\(\);/);
});
