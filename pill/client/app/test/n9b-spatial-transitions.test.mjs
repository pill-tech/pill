// Wave N9b (waves/active #41670), spatial transitions: the pure parts of `shell/spatialTransition.ts` (which way a move
// goes, a swipe's one Back, a file's origin and its clip, a list's reflow plan) and the engine on a made-up page, then
// the call sites' order read from the source (the guard's measure before the reflow, the height record before it, the
// swipe's mark before its Back). No browser: `n9b-spatial-transitions-browser.test.mjs` plays them in the app.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const source = (p) => readFileSync(resolve(SRC, p), "utf8");

// A page just enough for the engine: no reduced motion, a 844px window, tokens unread.
globalThis.window ??= { innerHeight: 844, innerWidth: 390, matchMedia: () => ({ matches: false }) };
globalThis.document ??= { documentElement: {} };
let transformOf = new Map();
globalThis.getComputedStyle = (el) => ({ getPropertyValue: () => "", transform: transformOf.get(el) ?? "none", direction: "ltr", overflowY: el?.overflowY ?? "visible" });

const T = await load("shell/spatialTransition");
const { startPressTint, PRESS_WAIT_MS, PRESS_KEEP_MS } = await load("shell/pressTint");

const base = { phone: true, reduced: false, from: "#/p/a", to: "#/p/a/t/1", fromRoot: true, toRoot: false, toIsAncestor: false };

test("direction: a list to its detail pushes, a detail up to its list pops; nothing off a phone, with less motion, or for the same screen", () => {
  assert.equal(T.classifyNav(base), "push");
  assert.equal(T.classifyNav({ ...base, from: base.to, to: base.from, fromRoot: false, toRoot: true, toIsAncestor: true }), "pop");
  assert.equal(T.classifyNav({ ...base, phone: false }), "none", "a desktop or a tablet never slides");
  assert.equal(T.classifyNav({ ...base, reduced: true }), "none", "less motion");
  assert.equal(T.classifyNav({ ...base, to: base.from }), "none", "the same address");
});

test("direction: the dock's peers (root to root) never slide, even as a step or a Back", () => {
  const peers = { ...base, to: "#/needs", toRoot: true };
  assert.equal(T.classifyNav(peers), "none");
  assert.equal(T.classifyNav({ ...peers, step: -1 }), "none");
  assert.equal(T.classifyNav({ ...peers, back: true }), "none");
});

test("direction (P1-1): by ancestry, never depth: a deep screen's thread comes forward; a dock tab from a detail is a switch; up to the project's list goes back", () => {
  // A project notice (two deep) -> Open thread (one deep): not above it, so forward.
  assert.equal(T.classifyNav({ ...base, from: "#/p/a/needs/n/ntc_1", to: "#/p/a/t/thr_1", fromRoot: false, toRoot: false, toIsAncestor: false }), "push", "notice -> thread");
  // A task (outcome, item) -> its thread.
  assert.equal(T.classifyNav({ ...base, from: "#/p/a/o/out_1/i/itm_1", to: "#/p/a/t/thr_1", fromRoot: false, toRoot: false, toIsAncestor: false }), "push", "task -> thread");
  // An outcome -> the dock's Inbox (a root, not above it): a tab switch.
  assert.equal(T.classifyNav({ ...base, from: "#/p/a/o/out_1", to: "#/p/a/needs", fromRoot: false, toRoot: true, toIsAncestor: false }), "none", "outcome -> dock Inbox");
  // A project's outcome -> the dock's Home (the project's list, above it): back.
  assert.equal(T.classifyNav({ ...base, from: "#/p/a/o/out_1", to: "#/p/a", fromRoot: false, toRoot: true, toIsAncestor: true }), "pop", "outcome -> dock Home");
});

test("direction: a step back or the app's Back pops and a step forward pushes; a replace pops only up to an ancestor, else is in place", () => {
  const deeper = { ...base, from: "#/p/a/o/x", to: "#/p/a/o/x/i/y", fromRoot: false };
  assert.equal(T.classifyNav({ ...deeper, step: -1 }), "pop");
  assert.equal(T.classifyNav({ ...deeper, step: 2 }), "push");
  assert.equal(T.classifyNav({ ...deeper, back: true }), "pop");
  assert.equal(T.classifyNav({ ...deeper, replace: true }), "none", "a screen that becomes another in place");
  assert.equal(T.classifyNav({ ...deeper, replace: true, toIsAncestor: true }), "pop", "written over with the screen above");
  assert.equal(T.classifyNav(deeper), "push", "a link across");
});

test("swipe back: a committed swipe's Back is not played again: consumed once, within 2000ms, taken back when Back went nowhere", () => {
  T.markSwipeBackCommitted(1000);
  assert.equal(T.consumeSwipeBackCommit(1500), true);
  assert.equal(T.consumeSwipeBackCommit(1500), false, "once");
  T.markSwipeBackCommitted(1000);
  assert.equal(T.consumeSwipeBackCommit(1000 + T.SWIPE_COMMIT_TTL_MS + 1), false, "stale past 2000ms");
  T.markSwipeBackCommitted(1000);
  T.clearSwipeBackCommit();
  assert.equal(T.consumeSwipeBackCommit(1001), false, "cleared");
  assert.equal(T.SWIPE_COMMIT_TTL_MS, 2000);
});

test("origins: kept 500ms for the next host, taken once; a card's say stands over the overlay's focused opener; a gallery step drops it", () => {
  const card = { top: 100, left: 20, width: 300, height: 120 };
  T.captureOrigin(card, { at: 0 });
  assert.equal(T.hasOrigin(100), true);
  assert.deepEqual(T.takeOrigin(100), card);
  assert.equal(T.takeOrigin(100), null, "once");
  T.captureOrigin(card, { at: 0 });
  assert.equal(T.takeOrigin(T.ORIGIN_TTL_MS + 1), null, "stale");
  T.captureOrigin(card, { at: 0 });
  T.captureOrigin({ top: 1, left: 1, width: 10, height: 10 }, { keep: true, at: 10 });
  assert.deepEqual(T.takeOrigin(20), card, "a card's origin is kept over the opener read after it");
  T.captureOrigin(card, { at: 0 });
  T.dropOrigin();
  assert.equal(T.takeOrigin(1), null);
  T.captureOrigin({ top: 0, left: 0, width: 0, height: 10 }, { at: 0 });
  assert.equal(T.takeOrigin(1), null, "an empty box is no origin");
  assert.equal(T.ORIGIN_TTL_MS, 500);
});

test("a file's expansion: the clip opens from its origin, a nudge of 24px at most, opacity in; never a scale", () => {
  const from = { top: 400, left: 16, width: 358, height: 160 };
  const to = { top: 0, left: 0, width: 390, height: 844 };
  const inset = T.insetBetween(from, to);
  assert.deepEqual(inset, { top: 400, right: 16, bottom: 284, left: 16 });
  const big = T.insetBetween({ top: -50, left: -50, width: 2000, height: 2000 }, to);
  assert.deepEqual(big, { top: 0, right: 0, bottom: 0, left: 0 }, "an origin outside the box clips nothing");
  const edge = T.insetBetween({ top: 800, left: 10, width: 60, height: 30 }, to);
  assert.deepEqual(edge, { top: 800, right: 320, bottom: 14, left: 10 }, "an opener near the bottom edge is reached, not stopped at the middle");
  const outside = T.insetBetween({ top: 900, left: 0, width: 4, height: 4 }, to);
  assert.ok(outside.top + outside.bottom <= to.height && outside.left + outside.right <= to.width, `facing sides never cross: ${JSON.stringify(outside)}`);
  const n = T.nudgeToward(from, to);
  assert.ok(Math.abs(n.dx) <= T.EXPAND_NUDGE_PX && Math.abs(n.dy) <= T.EXPAND_NUDGE_PX, JSON.stringify(n));
  // M8: half the way between the centres, held to 24px (never 12 by a clamp taken before the half).
  assert.equal(T.nudgeToward({ top: 0, left: 0, width: 10, height: 10 }, { top: 200, left: 0, width: 10, height: 10 }).dy, -24);
  assert.equal(T.nudgeToward({ top: 0, left: 0, width: 10, height: 10 }, { top: 20, left: 0, width: 10, height: 10 }).dy, -10);
  const frames = T.expandFrames(from, to);
  assert.equal(frames.length, 3);
  assert.match(frames[0].clipPath, /^inset\(.+ round 12px\)$/);
  assert.equal(frames.at(-1).clipPath, "inset(0px 0px 0px 0px)");
  assert.match(frames[0].transform, /^translate3d\(/);
  assert.equal(frames.at(-1).transform, "translate3d(0px, 0px, 0)");
  // V2: nearly opaque from the start and whole by 30%: no second layer of words shows through.
  assert.deepEqual(frames.map((f) => [f.offset, f.opacity]), [[0, 0.92], [0.3, 1], [1, 1]]);
  const close = T.collapseFrames(to, from);
  // V3: still mostly there half way, so it is seen to shrink onto its opener.
  assert.deepEqual(close.map((f) => [f.offset, f.opacity]), [[0, 0.95], [0.55, 0.55], [1, 0]]);
  assert.match(close.at(-1).clipPath, /^inset\(400px 16px 284px 16px round 12px\)$/);
  assert.match(T.collapseFrames(to, null).at(-1).clipPath, /^inset\(/, "with nothing to shrink onto, it closes toward its middle");
  for (const f of [...frames, ...close]) assert.doesNotMatch(JSON.stringify(f), /scale/, "no scale: 44px targets and measured heights stay exact");
  assert.equal(T.differs(from, { ...from, top: from.top + 1 }), false);
  assert.equal(T.differs(from, to), true);
});

test("reflow plan: a row gone moves the rows under it up from where they were seen; a first draw, a page appended or a reorder moves nothing", () => {
  const before = new Map([["a", 0], ["b", 60], ["c", 120], ["d", 180]]);
  const after = new Map([["a", 0], ["c", 60], ["d", 120]]);
  const plan = T.reflowPlan(before, after, ["a", "b", "c", "d"], ["a", "c", "d"]);
  assert.equal(plan.trigger, true);
  assert.deepEqual(plan.moves, [["c", 60], ["d", 60]]);
  assert.deepEqual(T.reflowPlan(new Map(), after, [], ["a", "c", "d"]).trigger, false, "the first draw");
  const paged = T.reflowPlan(before, new Map([...before, ["e", 240]]), ["a", "b", "c", "d"], ["a", "b", "c", "d", "e"]);
  assert.equal(paged.trigger, false, "a page more at the end");
  const reordered = T.reflowPlan(before, new Map([["b", 0], ["a", 60], ["c", 120], ["d", 180]]), ["a", "b", "c", "d"], ["b", "a", "c", "d"]);
  assert.equal(reordered.trigger, false, "a reorder alone");
});

test("reflow plan: a row put back with Undo opens its gap (rows under it move down) and fades in; swiped rows and rows off screen are left alone; 24 at most", () => {
  const before = new Map([["a", 0], ["c", 60], ["d", 120]]);
  const after = new Map([["a", 0], ["b", 60], ["c", 120], ["d", 180]]);
  const plan = T.reflowPlan(before, after, ["a", "c", "d"], ["a", "b", "c", "d"], { skip: (k) => k === "d" });
  assert.deepEqual(plan.moves, [["c", -60]]);
  assert.deepEqual(plan.enters, ["b"]);
  const fresh = T.reflowPlan(before, after, ["a", "c", "d"], ["a", "b", "c", "d"], { returning: () => false });
  assert.equal(fresh.trigger, false, "a row never seen before (a new ask) moves nothing");
  const many = new Map(Array.from({ length: 40 }, (_, i) => [`k${i}`, i * 50]));
  const gone = new Map(Array.from({ length: 39 }, (_, i) => [`k${i + 1}`, i * 50]));
  const keys = [...many.keys()];
  const capped = T.reflowPlan(many, gone, keys, keys.slice(1));
  assert.equal(capped.moves.length, T.REFLOW_MAX_ROWS);
  assert.equal(T.REFLOW_MAX_ROWS, 24);
  const seen = T.reflowPlan(many, gone, keys, keys.slice(1), { visible: (k) => Number(k.slice(1)) < 5 });
  assert.deepEqual(seen.moves.map(([k]) => k), ["k1", "k2", "k3", "k4"]);
});

test("helpers: a matrix's vertical offset, a token's time", () => {
  assert.equal(T.translateYOf("none"), 0);
  assert.equal(T.translateYOf("matrix(1, 0, 0, 1, 0, 37.5)"), 37.5);
  assert.equal(T.translateYOf("matrix3d(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, -12, 0, 1)"), -12);
  assert.equal(T.msOf("220ms", 1), 220);
  assert.equal(T.msOf("0.3s", 1), 300);
  assert.equal(T.msOf("", 220), 220);
  assert.equal(T.msOf("1ms", 220), 1, "the token's own less-motion value is kept");
});

// ------------------------------------------------------------------------------------------------ the engine on a page

/** A row on a made-up page: its top as laid out, and the animations played on it. */
function fakeRow(top, h = 56) {
  const el = {
    top,
    isConnected: true,
    dataset: {},
    played: [],
    querySelector: () => null,
    getBoundingClientRect: () => ({ top: el.top, bottom: el.top + h, height: h, width: 300, left: 0 }),
    animate(frames, opts) {
      const a = { frames, opts, playState: "running", onfinish: null, oncancel: null, cancel() { a.playState = "idle"; a.oncancel?.(); }, finish() { a.playState = "finished"; a.onfinish?.(); } };
      el.played.push(a);
      return a;
    },
  };
  return el;
}

test("reflow engine: a row cleared moves the rows under it (fill none, 220ms); a second clear mid-move starts from where they were seen", () => {
  const box = { isConnected: true, getBoundingClientRect: () => ({ top: 0, width: 390, height: 600 }) };
  const rf = T.createReflow(() => box);
  const rows = { a: fakeRow(0), b: fakeRow(60), c: fakeRow(120), d: fakeRow(180) };
  const list = (ks) => ks.map((key) => ({ key, el: rows[key] }));
  rf.sample();
  rf.commit(list(["a", "b", "c", "d"]));
  assert.ok(Object.values(rows).every((r) => r.played.length === 0), "the first draw moves nothing");
  // b cleared: c and d close the gap.
  rows.c.top = 60;
  rows.d.top = 120;
  rf.sample();
  rf.commit(list(["a", "c", "d"]));
  const c1 = rows.c.played.at(-1);
  assert.deepEqual(c1.frames, [{ transform: "translate3d(0, 60px, 0)" }, { transform: "translate3d(0, 0, 0)" }]);
  assert.equal(c1.opts.fill, "none", "nothing kept once it ends");
  assert.equal(c1.opts.duration, 220);
  // Half way, c cleared too: d is seen 30px down of where it stood (60 + 30 = 150 from the top of its old place at 120).
  transformOf = new Map([[rows.d, "matrix(1, 0, 0, 1, 0, 30)"]]);
  rows.d.top = 60;
  rf.sample();
  assert.equal(rows.d.played.at(-1).playState, "idle", "the move under way is stopped before the measure");
  rf.commit(list(["a", "d"]));
  transformOf = new Map();
  assert.deepEqual(rows.d.played.at(-1).frames[0], { transform: "translate3d(0, 90px, 0)" }, "from where it was seen, never a jump");
  // Words changed mid-move (no row gone): it settles from where it was stopped.
  transformOf = new Map([[rows.d, "matrix(1, 0, 0, 1, 0, 20)"]]);
  rf.sample();
  rf.commit(list(["a", "d"]));
  transformOf = new Map();
  assert.deepEqual(rows.d.played.at(-1).frames[0], { transform: "translate3d(0, 20px, 0)" });
});

/** A `fakeRow` whose animations have an effect, as a page's do: seen `y` off its place only while one is on it. */
function liveRow(top, h = 56) {
  const el = fakeRow(top, h);
  const animate = el.animate;
  el.animate = (frames, opts) => Object.assign(animate(frames, opts), { effect: { target: el } });
  el.on = () => el.played.filter((a) => a.playState === "running" && a.effect.target === el);
  el.at = (y) => ((el.y = y), transformOf.set(el, `matrix(1, 0, 0, 1, 0, ${y})`));
  el.getBoundingClientRect = () => {
    const t = el.top + (el.on().length ? (el.y ?? 0) : 0);
    return { top: t, bottom: t + h, height: h, width: 300, left: 0 };
  };
  return el;
}

test("reflow engine: a measure mid-move that finds nothing new reads true layout and lets every move go on, never played again (the double slide)", (t) => {
  t.after(() => (transformOf = new Map()));
  const box = { isConnected: true, getBoundingClientRect: () => ({ top: 0, width: 390, height: 600 }) };
  const rf = T.createReflow(() => box);
  const rows = { a: liveRow(0), b: liveRow(60), c: liveRow(120), d: liveRow(180) };
  const list = (ks) => ks.map((key) => ({ key, el: rows[key] }));
  rf.commit(list(["a", "b", "c", "d"]));
  rows.c.top = 60;
  rows.d.top = 120;
  rf.sample();
  rf.commit(list(["a", "c", "d"]));
  // The list, a row shorter, tells its ResizeObserver: measured again a frame later, the moves still on their first
  // frame (60px, as they were caught), then part way.
  for (const y of [60, 60, 41.5, 12, 0.4]) {
    for (const r of [rows.c, rows.d]) r.at(y);
    assert.equal(rows.c.getBoundingClientRect().top, 60 + y, "seen on its way");
    rf.sample();
    assert.deepEqual([rows.c, rows.d].map((r) => r.getBoundingClientRect().top), [60, 120], `at ${y}: the measure reads where rows are laid out`);
    rf.commit(list(["a", "c", "d"]));
    for (const k of ["c", "d"]) {
      assert.equal(rows[k].played.length, 1, `at ${y}: ${k} played once`);
      assert.equal(rows[k].on().length, 1, `at ${y}: ${k}'s move on it again, its own clock kept`);
    }
  }
  rows.c.played[0].finish();
  rows.d.played[0].finish();
  rf.sample();
  rf.commit(list(["a", "c", "d"]));
  assert.deepEqual([rows.c.played.length, rows.d.played.length], [1, 1]);
});

test("reflow engine: a move the browser has yet to start is started as it is put back, so a measure on every frame never holds it on its first; one started keeps its clock", (t) => {
  const had = Object.getOwnPropertyDescriptor(globalThis.document, "timeline");
  t.after(() => {
    transformOf = new Map();
    if (had) Object.defineProperty(globalThis.document, "timeline", had);
    else delete globalThis.document.timeline;
  });
  const timeline = { currentTime: 1000 };
  Object.defineProperty(globalThis.document, "timeline", { value: timeline, configurable: true });
  const box = { isConnected: true, getBoundingClientRect: () => ({ top: 0, width: 390, height: 600 }) };
  const rf = T.createReflow(() => box);
  const rows = { a: liveRow(0), b: liveRow(60), c: liveRow(120) };
  const list = (ks) => ks.map((key) => ({ key, el: rows[key] }));
  rf.commit(list(["a", "b", "c"]));
  rows.c.top = 60;
  rf.commit(list(["a", "c"]));
  const a = rows.c.played[0];
  // As a busy page has it a frame on: still waiting for its start.
  Object.assign(a, { startTime: null, currentTime: 0 });
  rows.c.at(60);
  for (const now of [1016, 1033, 1050]) {
    timeline.currentTime = now;
    rf.sample();
    rf.commit(list(["a", "c"]));
    assert.equal(a.startTime, 1016, "started by the first measure, and left alone by the next");
  }
  assert.equal(rows.c.played.length, 1);
});

test("reflow engine: a real change mid-move: rows it moves go on from where they are seen, rows it does not keep their move; a row under a finger, a resize or a measure cut short leaves none", (t) => {
  t.after(() => (transformOf = new Map()));
  const box = { isConnected: true, w: 390, getBoundingClientRect: () => ({ top: 0, width: box.w, height: 600 }) };
  const rf = T.createReflow(() => box);
  const rows = { a: liveRow(0), b: liveRow(60), c: liveRow(120), d: liveRow(180), e: liveRow(240) };
  const list = (ks) => ks.map((key) => ({ key, el: rows[key] }));
  const place = (tops) => Object.entries(tops).forEach(([k, y]) => (rows[k].top = y));
  const measure = (ks) => (rf.sample(), rf.commit(list(ks)));
  measure(["a", "b", "c", "d", "e"]);
  // b cleared, then d while c, d and e are 30px from their places: c keeps its move, e is taken on from where it is.
  place({ c: 60, d: 120, e: 180 });
  measure(["a", "c", "d", "e"]);
  for (const k of ["c", "d", "e"]) rows[k].at(30);
  place({ e: 120 });
  measure(["a", "c", "e"]);
  assert.equal(rows.c.played.length, 1, "above the second gap: its move goes on");
  assert.equal(rows.c.on().length, 1);
  assert.deepEqual(rows.e.played.at(-1).frames[0], { transform: "translate3d(0, 90px, 0)" }, "from where it was seen");
  assert.equal(rows.e.played[0].playState, "idle", "its first move ended");
  assert.equal(rows.e.on().length, 1, "one move on it");
  // d back (Undo) mid-move: e goes back down from where it is seen, d fades in, c is left to its move.
  rows.c.at(10);
  rows.e.at(50);
  place({ d: 120, e: 180 });
  measure(["a", "c", "d", "e"]);
  assert.equal(rows.c.played.length, 1);
  assert.deepEqual(rows.e.played.at(-1).frames[0], { transform: "translate3d(0, -10px, 0)" });
  assert.deepEqual(rows.d.played.at(-1).frames, [{ opacity: 0 }, { opacity: 1 }]);
  // c's words wrap (no row gone): the rows under it settle from where they are seen.
  rows.e.at(-5);
  place({ d: 140, e: 200 });
  measure(["a", "c", "d", "e"]);
  assert.deepEqual(rows.e.played.at(-1).frames[0], { transform: "translate3d(0, -25px, 0)" });
  // Taken by a finger mid-move: its move ends and none begins.
  const n = rows.e.played.length;
  rows.e.dataset.sw = "drag";
  measure(["a", "c", "d", "e"]);
  assert.deepEqual([rows.e.on().length, rows.e.played.length], [0, n]);
  delete rows.e.dataset.sw;
  // Another width: every move ends where its row is laid out.
  assert.equal(rows.c.on().length, 1);
  box.w = 600;
  measure(["a", "c", "d", "e"]);
  assert.ok(Object.values(rows).every((r) => r.played.every((a) => a.playState !== "running")), "nothing left moving");
  // A measure that stops before its commit (the list hidden): the next puts nothing back late.
  place({ d: 60, e: 120 });
  measure(["a", "d", "e"]);
  assert.equal(rows.e.on().length, 1);
  rf.sample();
  measure(["a", "d", "e"]);
  assert.deepEqual([rows.d, rows.e].map((r) => r.played.at(-1).playState), ["idle", "idle"]);
});

test("reflow engine: a swiped row (data-sw drag or open) is never moved; a width change is no move; dispose stops all", () => {
  const box = { isConnected: true, w: 390, getBoundingClientRect: () => ({ top: 0, width: box.w, height: 600 }) };
  const rf = T.createReflow(() => box);
  const rows = { a: fakeRow(0), b: fakeRow(60), c: fakeRow(120) };
  const list = (ks) => ks.map((key) => ({ key, el: rows[key] }));
  rf.commit(list(["a", "b", "c"]));
  rows.c.dataset.sw = "open";
  rows.c.top = 60;
  rf.commit(list(["a", "c"]));
  assert.equal(rows.c.played.length, 0, "the open row stays under the finger");
  delete rows.c.dataset.sw;
  box.w = 600;
  rows.c.top = 0;
  rf.commit(list(["c"]));
  assert.equal(rows.c.played.length, 0, "a resize");
});

// ------------------------------------------------------------------------------------------------ the call sites

test("route: each move is said synchronously, before its screen is set, and the move never waits for it", () => {
  const r = source("route.ts");
  assert.match(r, /import \{ classifyNav, clearSwipeBackCommit, consumeSwipeBackCommit, reducedMotion, type NavDir \} from "\.\/shell\/spatialTransition";/);
  assert.match(r, /navigated\(parse\(shown\), next, \{ \.\.\.\(onto \|\| goingUp \? \{ back: true \} : \{ replace: !!opts\?\.replace \}\), at: on \}\);\s*\}\s*show\(next\);/, "go(): said, then set; the app's own Back going up is a back (M4)");
  assert.match(r, /toIsAncestor: isAncestor\(to, from, beneath\.get\(at\) \?\? null\)/, "P1-1: by ancestry, the screen left read as it was opened");
  for (const at of ["goUp(up);\n  return true;", "return goUpNow(target, cursor - dest);", "return goUpNow(target, Math.max(k, 1));", "() => goUp(up)"]) assert.ok(r.includes(at), `M4: ${at}`);
  assert.match(r, /window\.addEventListener\("popstate", \(e\?: Event\) => applyLocation\(true, e\)\);/, "P2-1: the popstate tells its own event");
  assert.match(r, /if \(pop\) \{\s*(?:\/\/[^\n]*\n\s*)*if \(!stepping\?\.reset\) traversedAt = Date\.now\(\);\s*uaTransition = Boolean\(/, "P2-1: the popstate's own transition read (after the step's stamp, #45371)");
  assert.match(r, /function landed\(\): void \{[^}]*norm\(location\.hash\) === shown\) \{\s*lapsedOn = null;\s*clearSwipeBackCommit\(\);\s*uaTransition = false;/, "M5: a step that changes no address leaves no mark armed");
  assert.match(r, /function putUp\(next: Place, step: number, at = cursor\): void \{[\s\S]*?navigated\(parse\(shown\), next, \{ step, at \}\);\s*show\(next\);\s*\}/, "a step, the browser's or the app's: said, then set");
  assert.match(r, /putUp\(next, was \+ step - on, on\);\s*uaTransition = false;\s*landed\(\);/, "the browser's lands with its screen");
  assert.match(r, /traversedAt = Date\.now\(\);\s*putUp\(parse\(to\), cursor \+ by - on, on\);\s*\}[\s\S]*?history\.go\(by\);/, "RC3: the app's own puts its screen up before the history is asked to step");
  assert.match(r, /navigated\(place\(\), next, \{ back: true, at: on \}\);\s*show\(next\);/, "closeTo over a flow pops");
  assert.match(r, /if \(\(swiped \|\| drawn\) && dir === "pop"\) dir = "none";/, "a swipe's Back, or the browser's own, is not played twice");
  assert.match(r, /isRoot\(from\), toRoot: isRoot\(to\)/, "the dock's peers");
  assert.doesNotMatch(r, /setTimeout\([^)]*navigated/, "never delayed");
});

test("swipe back: marked committed right before its Back (cleared if it went nowhere); a new swipe ends a slide under way", () => {
  const s = source("shell/swipeBack.ts");
  assert.match(s, /markSwipeBackCommitted\(\);\s*const went = opts\.back\(\);\s*if \(!went\) clearSwipeBackCommit\(\);/);
  assert.match(s, /cancelSpatialTransitions\(\);\s*id = t\.identifier;\s*mode = "maybe";/, "M3: a slide and a growing file both end as a finger takes the screen");
});

test("App and main: the phone's observer on the frame; the transitions' styles before no-focus-outline", () => {
  const app = source("App.tsx");
  // Told of every move: what comes up where nothing slides (Wave N9d-2), then the phone's slide.
  assert.match(app, /onSettled\(\(\) =>\s*onNavTransition\(\(dir, from, to, carried\) => \{\s*arriving\.move\(dir, from, to, carried\);\s*playPhoneTransition\(dir, frame, \{\s*under: from\.project === to\.project,\s*onPeek: \(on\) => setPeeking\(on, "push"\),\s*still: frameStill,\s*\/\/[^\n]*\s*left: [^\n]+,\s*\}\);\s*\}\),\s*\);/);
  assert.match(app, /onSettled\(\(\) => startPressTint\(\)\);/);
  assert.match(app, /data-screen=\{hashOf\(\{ project: shownProject\(\), screen: shown\(\) \}\)\}/, "RC2: the frame says which screen it draws");
  const m = source("main.tsx");
  assert.ok(m.indexOf('import "./design/transitions.css";') > 0 && m.indexOf('import "./design/transitions.css";') < m.indexOf('import "./design/no-focus-outline.css";'));
});

test("the row a Back lights, tapped or swiped, is the thread's or the outcome's it left; never this list's Other for another project's, as each has that one id (Review 1 Minor 1, #79685)", () => {
  const OTHER_OUTCOME = /export const OTHER_OUTCOME = "([^"]+)";/.exec(source("route.ts"))?.[1];
  assert.ok(OTHER_OUTCOME);
  assert.match(source("route.ts"), /export function isOtherOutcome\([^)]*\): boolean \{\s*return id === OTHER_OUTCOME;\s*\}/);
  const isOtherOutcome = (id) => id === OTHER_OUTCOME;
  // The app's own function, as written: this page has no app to ask.
  const bridge = source("shell/BridgeRuntime.tsx");
  const said = /export (function leftRowOf\(from: Place, to: Place\): string \| null \{[\s\S]*?\n\})/.exec(bridge)?.[1];
  assert.ok(said, "BridgeRuntime.tsx says whose row it is");
  const left = new Function("isOtherOutcome", `${ts.transpileModule(said, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText}; return leftRowOf;`)(isOtherOutcome);
  const at = (project, kind, id) => ({ project, screen: { kind, ...(id ? { id } : {}) } });
  const list = (project) => at(project, "none");
  const to = (from, project) => left(from, list(project));
  assert.equal(to(at("prj_a", "outcome", OTHER_OUTCOME), "prj_a"), OTHER_OUTCOME, "its own project's Other");
  assert.equal(to(at("prj_a", "outcome", OTHER_OUTCOME), "prj_b"), null, "another project's Other");
  assert.equal(to(at("prj_a", "outcome", OTHER_OUTCOME), null), null, "nor on Home");
  for (const project of ["prj_a", "prj_b"]) {
    assert.equal(to(at("prj_a", "outcome", "out_1"), project), "out_1", "an outcome's id is its own");
    assert.equal(to(at("prj_a", "thread", "thr_1"), project), "thr_1");
    assert.equal(to(at("prj_a", "wiki"), project), null, "no row of its own");
  }
  // One answer for both: the tapped Back's slide, and the swipe's list under the finger.
  assert.match(source("App.tsx"), /\n\s*left: leftRowOf\(from, to\),\n/);
  assert.match(bridge, /export function swipeLeftRow\(\): string \| null \{\s*const to = backTarget\(\);\s*return to \? leftRowOf\(place\(\), to\) : null;\s*\}/);
  assert.match(bridge, /installSwipeBack\(\{[^\n]*leftRow: swipeLeftRow \}\)/);
});

/** The list's rows as `lightLeftRow` asks for them: one row, `id`'s, and every selector asked. */
function litRow(id) {
  const row = { dataset: {} };
  const asked = [];
  return { row, asked, querySelector: (q) => (asked.push(q), q === `:scope > .col li[data-row-id="${id}"] > .row` ? row : null) };
}

test("lightLeftRow: lights the one row of the list with that id and puts it out again; nothing for no id or no row", () => {
  const css = globalThis.CSS;
  globalThis.CSS = { escape: (v) => v.replace(/"/g, '\\"') };
  try {
    const app = litRow("thr_1");
    const out = T.lightLeftRow(app, "thr_1");
    assert.deepEqual(app.row.dataset, { txLeft: "" });
    out();
    assert.deepEqual(app.row.dataset, {});
    out();
    assert.deepEqual(app.row.dataset, {}, "twice is once");
    app.asked.length = 0;
    for (const none of [null, undefined, ""]) T.lightLeftRow(app, none)();
    assert.deepEqual(app.asked, [], "no id: the page is not even asked");
    T.lightLeftRow(app, "thr_2")();
    T.lightLeftRow(app, 'a"]b')();
    assert.deepEqual(app.asked.at(-1), ':scope > .col li[data-row-id="a\\"]b"] > .row', "an id is never read as a selector");
    assert.deepEqual(app.row.dataset, {});
  } finally {
    globalThis.CSS = css;
  }
});

test("a tapped Back to the list lights its row until the list has landed, or the move is cut short; never over a screen that is no list", async () => {
  const css = globalThis.CSS;
  globalThis.CSS = { escape: (v) => v };
  try {
    for (const how of ["landed", "cut short", "no list"]) {
      const f = phoneFrame();
      try {
        const { row, querySelector } = litRow("thr_1");
        f.app.querySelector = querySelector;
        f.app.parentElement = f.node("bd", { kids: [] });
        f.app.screens = [f.node("th")];
        T.playPhoneTransition("pop", f.app, { left: "thr_1" });
        assert.deepEqual(row.dataset, {}, "not before the list is drawn");
        queueMicrotask(() => f.draw("#/list", how === "no list" ? [f.node("main")] : [], how !== "no list"));
        await turn();
        assert.deepEqual(row.dataset, how === "no list" ? {} : { txLeft: "" }, how);
        if (how === "cut short") T.cancelPhoneTransition();
        else f.end();
        assert.deepEqual(row.dataset, {}, `${how}: put out`);
      } finally {
        f.done();
      }
    }
  } finally {
    globalThis.CSS = css;
  }
});

/** The pages of Settings whose name is given the keyboard, each by the step that does: an area's, and a project's. */
const NAMED = { "an area's page": ["settings/Settings.tsx", "SettingsAt", "pagePath"], "a project's settings": ["settings/ProjectParts.tsx", "ProjectPage", "pid"] };

/**
 * The step of a page of Settings that gives its name the keyboard (`NAMED`), as written, with the asking they share
 * (`settings/nameFocus.ts`), on a made-up page: `w.seen` says whether the name can take it now, `at()` what holds it, and
 * `frame(ms)` plays one frame.
 */
function nameFocus(which, { inert = false } = {}) {
  const [file, component, key] = NAMED[which];
  const all = ts.createSourceFile(file, source(file), ts.ScriptTarget.ES2022, true, ts.ScriptKind.TSX);
  const src = all.statements.find((n) => ts.isFunctionDeclaration(n) && n.name?.text === component);
  assert.ok(src, component);
  let apply = null;
  let onFrame = null;
  const look = (n) => {
    if (ts.isCallExpression(n) && n.expression.getText() === "createEffect" && n.arguments[0]?.getText() === key) apply = n.arguments[1].getText();
    if (ts.isVariableDeclaration(n) && n.name.getText() === "onFrame") onFrame = n.initializer.getText();
    ts.forEachChild(n, look);
  };
  look(src);
  assert.ok(apply && onFrame, `${component} gives its page's name the keyboard as its address changes`);
  const js = (code) => ts.transpileModule(`(${code})`, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText.replace(/^\s*"use strict";/, "").trim().replace(/;$/, "");
  const el = (name, more = {}) => ({ name, isConnected: true, closest: () => null, contains: () => false, ...more });
  const body = el("body");
  const bar = el("bar");
  const page = el("page", { querySelector: (q) => (q === ".u-bar" ? bar : null) });
  const w = { t: 1000, seen: true, inert, overlay: false, active: body, asks: 0, frames: new Map(), last: 0 };
  const heading = el("heading", {
    closest: (q) => (q === ".us-page" || q === ".u-page" ? page : q === "[inert]" && w.inert ? page : null),
    focus: () => (w.asks++, w.seen && !w.inert && (w.active = heading)),
  });
  const inside = new Set([heading, bar]);
  page.contains = (e) => inside.has(e);
  const inPage = (name) => {
    const e = el(name);
    inside.add(e);
    return e;
  };
  bar.contains = (e) => e === heading;
  const doc = { body, get activeElement() { return w.active; }, querySelector: () => (w.overlay ? el("overlay") : null) };
  const shared = ts.transpileModule(source("settings/nameFocus.ts"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText.replace(/^export /gm, "");
  const made = new Function(
    "document", "performance", "requestAnimationFrame", "cancelAnimationFrame", "openers", "openerOn", "pressedSinceStep", "wasPicked", "heading",
    `${shared}
     let shownPath = null, asking = 0; const title = heading, pid = () => shownPath, queueMicrotask = (fn) => fn();
     const onFrame = ${js(onFrame)}; const apply = ${js(apply)};
     return { open: (at) => { ${key === "pid" ? "shownPath = at;" : ""} apply(at); }, leave: () => cancelAnimationFrame(asking), elsewhere: () => { shownPath = "other"; } };`,
  )(doc, { now: () => w.t }, (fn) => (w.frames.set(++w.last, fn), w.last), (id) => void w.frames.delete(id), new Map(), () => null, () => true, () => false, heading);
  const frame = (ms = 16) => {
    w.t += ms;
    const now = [...w.frames.values()];
    w.frames.clear();
    for (const fn of now) fn();
  };
  return { ...made, w, el, inPage, body, heading, frame, at: () => w.active.name, waiting: () => w.frames.size };
}

for (const which of Object.keys(NAMED)) test(`Settings, ${which}: one not to be seen yet as it is drawn (its code came in part way through a phone's slide) has its name given the keyboard as soon as it is (#80428 Minor 1)`, () => {
  // Seen at once: asked for once, and no frame after it.
  const plain = nameFocus(which);
  plain.open("channels");
  plain.frame();
  assert.deepEqual([plain.at(), plain.w.asks, plain.waiting()], ["heading", 1, 0]);

  const late = nameFocus(which);
  late.w.seen = false;
  late.open("channels");
  for (let i = 0; i < 3; i++) late.frame();
  assert.equal(late.at(), "body", "nobody has it while the page is not seen");
  late.w.seen = true;
  late.frame();
  assert.deepEqual([late.at(), late.waiting()], ["heading", 0], "then the name has it, and no more is asked");

  // From a control outside the page (a phone's own Back) that keeps it meanwhile: the name's all the same.
  const from = nameFocus(which);
  from.w.active = from.el("head's Back");
  from.w.seen = false;
  from.open("channels");
  from.frame();
  from.frame();
  from.w.seen = true;
  from.frame();
  assert.equal(from.at(), "heading");
});

for (const which of Object.keys(NAMED)) test(`Settings, ${which}: the name asks for the keyboard no longer than a moment, and never takes it from where the member moved it, from an overlay, or for a page left (#80428 Minor 1)`, () => {
  const held = (over) => {
    const f = nameFocus(which, over);
    f.w.seen = false;
    f.open("channels");
    f.frame();
    f.frame();
    assert.equal(f.waiting(), 1, "still asking");
    return f;
  };
  const ends = (f, at, why) => {
    const { asks } = f.w;
    f.w.seen = true;
    f.frame();
    assert.deepEqual([f.at(), f.w.asks, f.waiting()], [at, asks, 0], why);
  };
  const moved = held();
  moved.w.active = moved.el("a field");
  ends(moved, "a field", "moved elsewhere: theirs");
  const over = held();
  over.w.overlay = true;
  ends(over, "body", "an overlay opened");
  const other = held();
  other.elsewhere();
  ends(other, "body", "another page shown");
  const gone = held();
  gone.heading.isConnected = false;
  ends(gone, "body", "the name off the page");
  const left = held();
  left.leave();
  assert.equal(left.waiting(), 0, "the page left: no frame waits");
  // Never for ever: a second and a half, or fifteen under an inert frame.
  for (const [inert, least, most] of [[false, 1400, 1600], [true, 14_900, 15_100]]) {
    const f = held({ inert });
    const t0 = f.w.t;
    while (f.waiting() && f.w.t - t0 < 30_000) f.frame();
    assert.ok(f.w.t - t0 >= least && f.w.t - t0 <= most, `${inert ? "inert" : "unseen"}: ${f.w.t - t0}ms`);
  }
  const back = held({ inert: true });
  for (let i = 0; i < 200; i++) back.frame();
  Object.assign(back.w, { inert: false, seen: true });
  back.frame();
  assert.equal(back.at(), "heading", "3s under the first sync's screen, then the name has it");
});

test("Settings, a project's settings: an overlay open already as the page is drawn keeps the keyboard; once it closes the name takes it, wherever the overlay gave it back to (#81543 Minor 1)", () => {
  const under = () => {
    const f = nameFocus("a project's settings");
    f.w.active = f.el("the overlay's field");
    f.w.overlay = true;
    f.open("prj_one");
    for (let i = 0; i < 3; i++) f.frame();
    assert.deepEqual([f.at(), f.w.asks, f.waiting()], ["the overlay's field", 0, 1], "never asked for while it is open");
    return f;
  };
  // Closed, it gives the keyboard back to what opened it (a menu's button), or to nothing.
  for (const back of ["the menu's button", null]) {
    const f = under();
    f.w.overlay = false;
    f.w.active = back ? f.el(back) : f.body;
    f.frame();
    assert.deepEqual([f.at(), f.w.asks, f.waiting()], ["heading", 1, 0], `given back to ${back ?? "nothing"}`);
  }
  // Closed while the name cannot take it yet: a control the member moves to meanwhile is theirs.
  const moved = under();
  moved.w.overlay = false;
  moved.w.seen = false;
  moved.w.active = moved.el("the menu's button");
  moved.frame();
  assert.equal(moved.waiting(), 1);
  moved.w.active = moved.el("a field");
  moved.w.seen = true;
  moved.frame();
  assert.deepEqual([moved.at(), moved.waiting()], ["a field", 0]);
  // A field of the page itself, drawn under the overlay, which the member closed by pressing there: theirs at once.
  const pressed = under();
  pressed.w.overlay = false;
  pressed.w.active = pressed.inPage("the page's own field");
  pressed.frame();
  assert.deepEqual([pressed.at(), pressed.w.asks, pressed.waiting()], ["the page's own field", 0, 0]);
  // Another opened after it closed ends the asking, as ever.
  const again = under();
  again.w.overlay = false;
  again.w.seen = false;
  again.frame();
  again.w.overlay = true;
  again.frame();
  assert.equal(again.waiting(), 0);
  // Left open however long, it keeps the keyboard, and the name's moment starts as it closes: long enough for a page not
  // seen yet, and no longer than any other's.
  const long = (seen) => {
    const f = under();
    for (let t = 0; t < 20_000; t += 16) f.frame();
    assert.deepEqual([f.at(), f.w.asks, f.waiting()], ["the overlay's field", 0, 1], "20s open: still waited for");
    Object.assign(f.w, { overlay: false, active: f.el("the menu's button"), seen });
    f.frame();
    return f;
  };
  assert.deepEqual([long(true).at()], ["heading"], "closed after 20s: the name has it");
  const late = long(false);
  for (let t = 0; t < 1200; t += 16) late.frame();
  assert.equal(late.waiting(), 1);
  late.w.seen = true;
  late.frame();
  assert.equal(late.at(), "heading");
  const never = long(false);
  const t0 = never.w.t;
  while (never.waiting() && never.w.t - t0 < 30_000) never.frame();
  assert.ok(never.w.t - t0 >= 1400 && never.w.t - t0 <= 1600, `closed, and never to be seen: ${never.w.t - t0}ms`);
  // One closed over an inert page has the longer while from then.
  const inert = long(false);
  inert.w.inert = true;
  for (let t = 0; t < 10_000; t += 16) inert.frame();
  assert.equal(inert.waiting(), 1);
  Object.assign(inert.w, { inert: false, seen: true });
  inert.frame();
  assert.equal(inert.at(), "heading");
});

test("Settings: each page calls off the frame it waits for as it is taken away, and asks once a project, never at each of its row's updates", () => {
  assert.match(source("settings/ProjectParts.tsx"), /const pid = createMemo\(id\);[\s\S]{0,400}onCleanup\(\(\) => asking && cancelAnimationFrame\(asking\)\);\s*createEffect\(pid, /);
  assert.match(source("settings/Settings.tsx"), /onCleanup\(\(\) => \{\s*if \(asking\) cancelAnimationFrame\(asking\);/);
});

test("Inbox: the guard's measure reads true layout first (moves stopped), calls moved(), then the reflow commits in the same frame", () => {
  const n = source("asks/NeedsYou.tsx");
  const i = n.indexOf("const measure = () => {");
  const body = n.slice(i, n.indexOf("const matters", i));
  const sample = body.indexOf("reflow.sample()");
  const read = body.indexOf("getBoundingClientRect().top - base");
  const moved = body.indexOf("moved)(shifted)");
  const commit = body.indexOf("reflow.commit(");
  assert.ok(sample > 0 && sample < read && read < moved && moved < commit, JSON.stringify({ sample, read, moved, commit }));
  assert.match(n, /reflow\.dispose\(\);/);
  for (const src of [n, source("asks/MobileInbox.tsx")]) assert.match(src, /data-reflow=""/);
  assert.equal((source("asks/MobileInbox.tsx").match(/<ul class="mbi-l" data-reflow="">/g) ?? []).length, 3, "Asks, Notices and Requests");
});

test("Windowed: record() measures true layout before the reflow; a whole list moves only when its keys changed, or to hold its focused row", () => {
  const w = source("shell/window.tsx");
  const i = w.indexOf("const measure = () => {");
  const body = w.slice(i, w.indexOf("const soon = ", i));
  assert.ok(body.indexOf("reflow.sample();") < body.indexOf("record()"), "moves stopped before record");
  assert.ok(body.lastIndexOf("reflowNow();") > body.indexOf("record()"), "the reflow after record");
  const wholeList = body.slice(body.indexOf("if (!list || whole()) {"), body.indexOf("reflow.sample();", body.indexOf("reflowNow();")));
  assert.match(wholeList, /if \(!list \|\| \(!focus && keysReflowed === props\.keys\)\) return;\s*reflow\.sample\(\);/, "no row focused: the same keys move nothing");
  assert.match(wholeList, /const focus = list\?\.getBoundingClientRect\(\)\.height \? focusedRow\(\) : null;\s*if \(!focus \|\| anchor\?\.key !== keyOf\(focus\)\) anchor = null;/, "only the focused row is held, and only while it is laid out");
  assert.match(wholeList, /reflow\.sample\(\);\s*if \(focus\) \{\s*if \(stale\) resolve\(\);\s*hold\(\);\s*pick\(viewOf\(\)\);\s*\}\s*reflowNow\(\);\s*return;/, "a focused row: held from true layout, then the reflow");
  assert.match(w, /reflow\.commit\(rows, props\.keys\);/, "the whole list's keys: a scroll's window is never a move");
});

test("deliverables: a card says where it opens from; the overlay grows on a fresh open, never on a gallery step; closing leaves a silhouette", () => {
  const card = source("thread/DeliverableCard.tsx");
  assert.match(card, /captureOrigin\(card\);\s*\/\/ Compare and Review/);
  const store = source("deliverables/overlayStore.ts");
  assert.match(store, /if \(current\) \{\s*dropOrigin\(\);\s*open\.shrinkEl = current\.shrinkEl \?\? null;\s*\} else \{\s*captureOrigin\(open\.opener, \{ keep: true \}\);\s*open\.shrinkEl = weakly\(peekOriginElement\(\) \?\? open\.opener\);/);
  assert.match(store, /if \(was && !next && !landed\) \{[\s\S]*collapseGhost\(overlayBox\(\), shrinkTarget\(was\.shrinkEl\?\.deref\(\)\) \?\? shrinkTarget\(was\.opener\)\);/, "P2-2: the opener under the overlay's own inert is still its target");
  assert.doesNotMatch(store, /originElement|clearOriginElement/, "follow-up 1: the overlay keeps its own close target, never the page's");
  assert.ok(store.indexOf("collapseGhost(overlayBox()") < store.indexOf("setShown(next);"), "the box read before it unmounts (at once)");
  const dlo = source("deliverables/DeliverableOverlay.tsx");
  assert.match(dlo, /const from = takeOrigin\(\);\s*onSettled\(\(\) => \{\s*if \(root && from\) expandFrom\(root, from, \{ radius: 12 \}\);/);
  const ss = source("deliverables/sharedSurface.tsx");
  assert.match(ss, /followed\.key !== k\) \{\s*untrack\(\(\) => \{\s*const el = peekOriginElement\(\);\s*openedFrom\(k, el \? \{ el \} : null\);/, "Step 4 P2-1: a swap in place peeks, never takes");
  assert.match(ss, /const taken = takeOriginEntry\(\);\s*const from = taken\?\.rect \?\? \(box && box\.parentElement === park \? parked : surfaceRect\(\)\);/);
  assert.match(ss, /spatialFrom\(from, c\.slot\);\s*\}/);
  assert.match(ss, /const host = hostOf\(slot\);/, "the host's own box, never the first frame's loading state");
  assert.match(ss, /opener = null;\s*collapseGhost\(surfaceRect\(\), shrinkTarget\(o && o\.key === shut \? o\.ref\.deref\(\) : null\)\);\s*toPark\(\);/, "M1: a closed file's card is no other file's");
  const tl = source("thread/ThreadLayout.tsx");
  assert.match(tl, /createEffect\(\s*\(\) => !!props\.expanded,\s*\(expanded, was\) => \{[\s\S]*if \(expanded\) expandFrom\(dlp, from, \{ defer: false \}\);\s*else collapseGhost\(from, to\);/, "V4: in-place Expanded grows from, and shrinks onto, the Side Panel");
  assert.match(ss, /moveInto\(c\.slot, kept\);/, "moveBefore and the offsets kept");
});

test("the engine: Web Animations with fill none, transform/opacity/clip-path alone, layers aria-hidden; transitions.css right to left by :is, still under less motion", () => {
  const e = source("shell/spatialTransition.ts");
  assert.match(e, /el\.animate\(frames, \{ \.\.\.opts, id: ANIM_ID, fill: "none" \}\)/);
  assert.match(e, /put\(dir === "push" \? "u-tx-scrim" : "u-tx-scrim u-tx-pop"\)/);
  assert.match(e, /el\.setAttribute\("inert", ""\);/, "a still picture's buttons are out of the keyboard's reach too");
  assert.match(e, /a\.onfinish = a\.oncancel = null;/, "a cancel told a frame late never touches the next move's pane");
  assert.doesNotMatch(e, /origin = \{ rect, at, el \}/, "M2: no strong hold on the element");
  assert.match(e, /if \(g\.__PILL_TEST__ === true && g\.__PILL_MOTION__ !== true\) return true;/, "a test harness drives the page still, unless it asks for the motion");
  assert.match(e, /el\.setAttribute\("aria-hidden", "true"\);/);
  assert.doesNotMatch(e, /scale\(/);
  assert.doesNotMatch(e, /^import /m, "imports nothing: the units load it under node");
  const css = source("design/transitions.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(css, /:dir\(/);
  assert.match(css, /\.u-tx-scrim\.u-tx-pop\{z-index:5\}/, "V1: the pop's room over the dock (z 4)");
  assert.match(css, /\.u-tx-ghost\.u-tx-pane\{z-index:6\}/, "V1: the screen left slides out over the dock");
  assert.match(css, /\.u-tx-scrim\{[^}]*pointer-events:none/);
  assert.match(css, /\.u-tx-ghost\{[^}]*pointer-events:none/);
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{\s*\.u-tx-scrim,\.u-tx-ghost,\.u-tx-plate,\.u-tx-still,\.u-tx-dock\{display:none\}/);
  assert.doesNotMatch(css, /will-change|transform\s*:/, "no transform or will-change left standing");
  assert.match(css, /\[data-tx-dock=wait\]>\.u-dock\{visibility:hidden\}/, "a dock coming in is never drawn before its pane");
  assert.match(css, /\[data-tx-dock\]>\.u-dock\{pointer-events:none\}/);
  assert.match(css, /\.u-tx-ghost\.u-tx-pane>\.u-tx-frame\{background:var\(--ground\);box-shadow:var\(--_tx-lift\)\}/);
});

test("reflow engine: a row back with Undo fades in and opens its gap; a brand-new row arriving moves nothing", () => {
  const box = { isConnected: true, getBoundingClientRect: () => ({ top: 0, width: 390, height: 600 }) };
  const rf = T.createReflow(() => box);
  const rows = { a: fakeRow(0), b: fakeRow(60), c: fakeRow(120), n: fakeRow(60) };
  const list = (ks) => ks.map((key) => ({ key, el: rows[key] }));
  rf.commit(list(["a", "b", "c"]));
  rows.c.top = 60;
  rf.commit(list(["a", "c"]));
  const before = rows.c.played.length;
  // b back (Undo): c moves down from where it stood, b fades in.
  rows.c.top = 120;
  rf.commit(list(["a", "b", "c"]));
  assert.equal(rows.c.played.length, before + 1);
  assert.deepEqual(rows.c.played.at(-1).frames[0], { transform: "translate3d(0, -60px, 0)" });
  assert.deepEqual(rows.b.played.at(-1).frames, [{ opacity: 0 }, { opacity: 1 }]);
  // A new row n, never seen: nothing moves.
  const counts = () => Object.values(rows).map((r) => r.played.length).join(",");
  const was = counts();
  rows.b.top = 120;
  rows.c.top = 180;
  rf.commit(list(["a", "n", "b", "c"]));
  assert.equal(counts(), was);
});

test("origins (P2-2, M1): a closing silhouette's target may stand under the closing overlay's own inert; forgotten once its file closes", () => {
  const el = { isConnected: true, getClientRects: () => [1], closest: (q) => (q === "[inert]" ? {} : null), getBoundingClientRect: () => ({ top: 400, left: 20, width: 100, height: 40 }) };
  assert.equal(T.shrinkTarget(el), el, "under [inert]: still the target");
  assert.equal(T.shrinkTarget({ ...el, getClientRects: () => [] }), null, "not drawn: none");
  assert.equal(T.shrinkTarget({ ...el, isConnected: false }), null, "gone: none");
  if (typeof WeakRef === "function") {
    // Follow-up 1: the element rides with its origin (weakly) to whoever takes it; there is no page-wide opener.
    assert.equal(T.originElement, undefined);
    assert.equal(T.clearOriginElement, undefined);
    T.captureOrigin(el, { at: 0 });
    assert.equal(T.peekOriginElement(1), el, "peeked");
    assert.equal(T.peekOriginElement(1), el, "and left waiting");
    assert.equal(T.hasOrigin(1), true);
    const e = T.takeOriginEntry(1);
    assert.equal(e.el, el);
    assert.deepEqual(e.rect, { top: 400, left: 20, width: 100, height: 40 });
    assert.equal(T.peekOriginElement(1), null, "taken once");
    assert.equal(T.takeOriginEntry(1), null);
    T.captureOrigin(el, { at: 0 });
    assert.equal(T.peekOriginElement(T.ORIGIN_TTL_MS + 1), null, "stale");
    T.dropOrigin();
    T.captureOrigin({ top: 1, left: 1, width: 10, height: 10 }, { at: 0 });
    assert.deepEqual(T.takeOriginEntry(1), { rect: { top: 1, left: 1, width: 10, height: 10 }, el: null }, "a box alone: no element");
  }
});

/** A scroller on a made-up page: its `overflow-y`, where it is scrolled to, and its scroll listeners. */
function fakeScroller(top = 0) {
  const sc = { overflowY: "auto", scrollTop: top, isConnected: true, parentElement: null, heard: [], contains: () => true, addEventListener: (t, fn) => sc.heard.push(fn), removeEventListener: (t, fn) => (sc.heard = sc.heard.filter((f) => f !== fn)), scroll: (to) => ((sc.scrollTop = to), sc.heard.forEach((f) => f())) };
  return sc;
}

test("reflow engine (P2-3): a row gone above the fold, the browser's scroll anchoring holding the rows in view still, moves nothing", () => {
  const sc = fakeScroller(300);
  const box = { isConnected: true, parentElement: sc, top: -300, getBoundingClientRect: () => ({ top: box.top, width: 390, height: 2000 }) };
  const rf = T.createReflow(() => box);
  const rows = { a: fakeRow(-300), b: fakeRow(-240), c: fakeRow(60), d: fakeRow(120) };
  const list = (ks) => ks.map((key) => ({ key, el: rows[key] }));
  rf.commit(list(["a", "b", "c", "d"]));
  // b (above the fold) goes; anchoring scrolls up by its 60px with the change, so c and d stand where they stood.
  rf.markDirty();
  sc.scroll(240);
  box.top = -240;
  rows.c.top = 60;
  rows.d.top = 120;
  rf.sample();
  rf.commit(list(["a", "c", "d"]));
  assert.equal(rows.c.played.length + rows.d.played.length, 0, "no bounce");
  // Without anchoring (no scroll came with it), the same change moves them up into the gap.
  const box2 = { isConnected: true, parentElement: fakeScroller(0), getBoundingClientRect: () => ({ top: 0, width: 390, height: 600 }) };
  const rf2 = T.createReflow(() => box2);
  const r2 = { a: fakeRow(0), b: fakeRow(60), c: fakeRow(120) };
  rf2.commit(["a", "b", "c"].map((key) => ({ key, el: r2[key] })));
  r2.c.top = 60;
  rf2.commit(["a", "c"].map((key) => ({ key, el: r2[key] })));
  assert.deepEqual(r2.c.played.at(-1).frames[0], { transform: "translate3d(0, 60px, 0)" });
});

test("reflow engine (P2-A): a scroll of the member's (no change pending), or a layout shift above the list with no scroll, never moves a row", () => {
  // <Windowed>: never dirty. Scrolled between two commits (its measure runs on each scroll frame): rows stand still.
  const sc = fakeScroller(0);
  const box = { isConnected: true, parentElement: sc, top: 0, getBoundingClientRect: () => ({ top: box.top, width: 390, height: 2000 }) };
  const rf = T.createReflow(() => box);
  const rows = { a: fakeRow(300), b: fakeRow(360), c: fakeRow(420) };
  const list = (ks) => ks.map((key) => ({ key, el: rows[key] }));
  rf.commit(list(["a", "b", "c"]));
  sc.scroll(200);
  box.top = -200;
  for (const r of Object.values(rows)) r.top -= 200;
  rf.sample();
  rf.commit(list(["a", "b", "c"]));
  // b settled mid-scroll: c moves up by b's 60px, never by the 200px scrolled.
  rows.c.top -= 60;
  rf.sample();
  rf.commit(list(["a", "c"]));
  assert.deepEqual(rows.c.played.at(-1).frames[0], { transform: "translate3d(0, 60px, 0)" });
  assert.equal(rows.a.played.length, 0, "the row above never moves");
  // The Inbox: a banner above the list put away (the list moves up 48px on screen, no scroll), then an ask cleared.
  const sc2 = fakeScroller(0);
  const box2 = { isConnected: true, parentElement: sc2, top: 100, getBoundingClientRect: () => ({ top: box2.top, width: 390, height: 600 }) };
  const rf2 = T.createReflow(() => box2);
  const r2 = { a: fakeRow(100), b: fakeRow(160), c: fakeRow(220) };
  rf2.commit(["a", "b", "c"].map((key) => ({ key, el: r2[key] })));
  box2.top = 52;
  for (const r of Object.values(r2)) r.top -= 48;
  rf2.markDirty();
  r2.c.top -= 60;
  rf2.sample();
  rf2.commit(["a", "c"].map((key) => ({ key, el: r2[key] })));
  assert.equal(r2.a.played.length, 0, "the row above the cleared one stays");
  assert.deepEqual(r2.c.played.at(-1).frames[0], { transform: "translate3d(0, 60px, 0)" }, "the row below closes the gap alone, never by the banner's height");
  // Let go: its scroller is no longer heard.
  rf2.dispose();
  assert.equal(sc2.heard.length, 0);
});

// ------------------------------------------------------------------------------------------------ follow-up (#46222)

test("follow-up 3: a list that never marks a change (<Windowed>) never finds a scroller nor hears a scroll; a first mark finds it, an anchored list (the Inbox) from its first commit", () => {
  const sc = fakeScroller(0);
  const box = { isConnected: true, parentElement: sc, top: 0, getBoundingClientRect: () => ({ top: box.top, width: 390, height: 2000 }) };
  const rf = T.createReflow(() => box);
  const rows = { a: fakeRow(0), b: fakeRow(60), c: fakeRow(120) };
  const list = (ks) => ks.map((key) => ({ key, el: rows[key] }));
  rf.commit(list(["a", "b", "c"]));
  sc.scroll(100);
  box.top = -100;
  for (const r of Object.values(rows)) r.top -= 100;
  rf.sample();
  rf.commit(list(["a", "b", "c"]));
  sc.scroll(150);
  assert.equal(sc.heard.length, 0, "no scroll listener for a list that never marks a change");
  assert.ok(Object.values(rows).every((r) => r.played.length === 0), "a scroll is no move");
  // A first change marked: found, and heard, from now.
  rf.markDirty();
  assert.equal(sc.heard.length, 1, "found at the first mark");
  rf.commit(list(["a", "b", "c"]));
  assert.equal(sc.heard.length, 1, "heard once");
  rf.dispose();
  assert.equal(sc.heard.length, 0, "let go");
  // Anchored: heard from its first commit, the mark reading nothing more.
  const sc2 = fakeScroller(0);
  const box2 = { isConnected: true, parentElement: sc2, getBoundingClientRect: () => ({ top: 0, width: 390, height: 600 }) };
  const rf2 = T.createReflow(() => box2, { anchor: true });
  assert.equal(sc2.heard.length, 0, "nothing before its first commit");
  rf2.commit([{ key: "a", el: fakeRow(0) }]);
  assert.equal(sc2.heard.length, 1, "anchored: heard from the first commit");
  rf2.markDirty();
  assert.equal(sc2.heard.length, 1);
  rf2.dispose();
  assert.equal(sc2.heard.length, 0);
  // The call sites: the Inbox anchored, <Windowed> not.
  assert.match(source("asks/NeedsYou.tsx"), /const reflow = createReflow\(\(\) => list, \{ anchor: true \}\);/);
  assert.match(source("shell/window.tsx"), /const reflow = createReflow\(\(\) => list\);/);
  const e = source("shell/spatialTransition.ts");
  const commit = e.slice(e.indexOf("    commit(rows, all) {"), e.indexOf("    markDirty() {"));
  assert.match(commit, /if \(trackAnchor\) \{\s*resolveScroller\(box\);/, "a commit finds the scroller only once it is followed");
});

/**
 * `path` compiled as it is, with this file's engine (`T`, its origins shared) in place of its own copy, `collapseGhost`
 * noting what each silhouette shrinks onto, Solid's signals as plain values and the view as nothing; `more` appended
 * (exports for the test).
 */
const ghosts = [];
globalThis.__n9bEngine = { ...T, collapseGhost: (_from, to) => (ghosts.push(to ?? null), null) };
async function withEngine(path, more = "") {
  let text = source(path);
  const swap = (re, code) => {
    assert.match(text, re, `${path}: ${re}`);
    text = text.replace(re, code);
  };
  swap(/import \{([^}]*)\} from "\.\.\/shell\/spatialTransition";/, (_, names) => `const { ${names.split(",").map((n) => n.trim()).filter((n) => n && !n.startsWith("type ")).join(", ")} } = globalThis.__n9bEngine;`);
  swap(/import \{[^}]*\} from "solid-js";/, 'const createSignal = (v) => { let x = v; return [() => x, (n) => (x = typeof n === "function" ? n(x) : n)]; }; const untrack = (f) => f(); const createMemo = (f) => f; const onSettled = () => {}; const Show = () => null;');
  if (/import \{ DeliverableView[^;]*;/.test(text)) swap(/import \{ DeliverableView[^;]*;/, "const DeliverableView = () => null; const targetKey = (t) => JSON.stringify(t);");
  const maybe = (re, code) => re.test(text) && swap(re, code);
  // A plain re-insert counted (`surfaceMoves.ts`, the HTML pages' live frames): nothing to count here.
  maybe(/import \{[^}]*\} from "\.\/surfaceMoves";/, "const noteSurfaceReparented = () => {};");
  // The shared surface's leave guard (`ee7005c`), as `deliverables-surface.test.mjs` stands it in: no page to leave.
  maybe(/import \{[^}]*\} from "\.\.\/route";/, "const beforeLeave = () => () => {}; const phone = () => false;");
  maybe(/import \{[^}]*\} from "\.\.\/thread\/besideStore";/, "const besideOf = () => null; const sameTarget = () => false;");
  // Any other value a relative import names (one main adds before this file hears of it): a no-op in its place, so
  // the module still loads and only what these tests drive is real. Type-only names go; side-effect imports go.
  text = text.replace(/import\s*\{([^}]*)\}\s*from\s*"(\.\.?\/[^"]+)";/g, (_, names, spec) => {
    const vals = names.split(",").map((n) => n.trim()).filter((n) => n && !n.startsWith("type ")).map((n) => n.split(/\s+as\s+/).pop());
    return vals.length ? `const ${vals.map((n) => `${n} = () => undefined`).join(", ")}; /* stood in: ${spec} */` : "";
  });
  text = text.replace(/import\s+[A-Za-z_$][\w$]*\s+from\s*"(\.\.?\/[^"]+)";/g, (m) => `const ${m.match(/import\s+([A-Za-z_$][\w$]*)/)[1]} = undefined;`);
  text = text.replace(/import\s*"\.\.?\/[^"]+";/g, "");
  text += more;
  const js = ts.transpileModule(text, { fileName: path, compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "h" } }).outputText;
  const file = join(mkdtempSync(join(tmpdir(), "pill-n9b-")), `${path.replaceAll("/", "__")}.mjs`);
  writeFileSync(file, `const h = () => null;\n${js}`);
  return import(pathToFileURL(file).href);
}

const SS = await withEngine("deliverables/sharedSurface.tsx", "\nexport { claim, release, current, follow };\n");
const OS = await withEngine("deliverables/overlayStore.ts");
/** A card on a made-up page: drawn, on the page, where it stands. */
const cardEl = (name, top = 100) => ({ name, isConnected: true, getClientRects: () => [1], getBoundingClientRect: () => ({ top, left: 20, width: 300, height: 120 }) });
const fileOf = (id) => ({ kind: "deliverable", id });
/** A host of the shared surface: its file (changed in place by `to`), and whether it still holds it. */
function hostOf(id) {
  const h = { target: fileOf(id), held: true };
  h.props = () => ({ target: h.target, placement: "panel", held: h.held });
  h.claim = () => (h.c = SS.claim({}, h.props));
  h.close = () => ((h.held = false), SS.release(h.c));
  return h;
}

test("follow-up 1: an Overlay opened and closed over a Side Panel file shrinks onto its own card, and leaves the Side Panel's alone", () => {
  if (typeof WeakRef !== "function") return;
  const doc = globalThis.document;
  doc.querySelector ??= () => null;
  ghosts.length = 0;
  const cardA = cardEl("A");
  T.captureOrigin(cardA);
  const panel = hostOf("del_a");
  panel.claim();
  assert.equal(T.hasOrigin(), false, "the Side Panel took its card's origin");
  // An overlay from another card (a picture in a page beside), over the Side Panel.
  const cardX = cardEl("X", 500);
  T.captureOrigin(cardX);
  const open = OS.openDeliverableOverlay({ target: fileOf("del_x") });
  assert.equal(open.shrinkEl?.deref(), cardX, "the overlay's own card, noted on its open");
  assert.equal(T.peekOriginElement(), cardX, "the origin is left for the overlay to take as it mounts");
  T.takeOrigin();
  // A gallery's Next in its place: no growth, the first one's card kept.
  const next = OS.openDeliverableOverlay({ target: fileOf("del_y") });
  assert.equal(next.shrinkEl?.deref(), cardX);
  OS.closeDeliverableOverlay(next);
  assert.equal(ghosts.at(-1), cardX, "the overlay shrinks onto its own card");
  panel.close();
  assert.equal(ghosts.at(-1), cardA, "the Side Panel's card is still its own once the overlay closed");
  assert.equal(ghosts.length, 2);
});

test("follow-up 1: the Side Panel swapping file A (from card A) for B (no card) forgets card A; swapped for C from card C, closes onto C", () => {
  if (typeof WeakRef !== "function") return;
  ghosts.length = 0;
  const cardA = cardEl("A");
  T.captureOrigin(cardA);
  const p1 = hostOf("del_a");
  p1.claim();
  SS.follow(SS.current());
  // B opened in A's place, the host the same (no card: a link, the lineage).
  p1.target = fileOf("del_b");
  SS.follow(SS.current());
  p1.close();
  assert.equal(ghosts.at(-1), null, "B never shrinks onto card A");
  // Again, then C from its own card in B's place.
  T.captureOrigin(cardA);
  const p2 = hostOf("del_a");
  p2.claim();
  SS.follow(SS.current());
  p2.target = fileOf("del_b");
  SS.follow(SS.current());
  const cardC = cardEl("C", 300);
  T.captureOrigin(cardC);
  p2.target = fileOf("del_c");
  SS.follow(SS.current());
  SS.follow(SS.current());
  assert.equal(T.hasOrigin(), true, "peeked, never taken: a host mounted afresh for C still takes it");
  T.dropOrigin();
  p2.close();
  assert.equal(ghosts.at(-1), cardC, "C shrinks onto its own card");
  // A host's next file (re-claimed, no card) is no swap's to inherit either.
  T.captureOrigin(cardA);
  const p3 = hostOf("del_a");
  p3.claim();
  p3.held = true;
  SS.release(p3.c);
  const p4 = hostOf("del_d");
  p4.claim();
  p4.close();
  assert.equal(ghosts.at(-1), null, "another file taking the parked surface takes no card");
});

test("follow-up Step 4 (P2-1, M1): file B opened from card B over file A in the thread's keyed Side Panel: the old host's read never takes B's origin; the new host grows B from card B and closes onto it", () => {
  if (typeof WeakRef !== "function") return;
  ghosts.length = 0;
  const cardA = cardEl("A");
  const cardB = cardEl("B", 600);
  T.captureOrigin(cardA);
  const a = hostOf("del_a");
  a.claim();
  SS.follow(SS.current());
  // Card B pressed: the store says B at once, so A's host (still mounted for a moment) reads B through its props.
  T.captureOrigin(cardB);
  a.target = fileOf("del_b");
  SS.follow(SS.current());
  SS.follow(SS.current());
  assert.equal(T.peekOriginElement(), cardB, "the old host's memo, read twice, leaves card B's origin waiting");
  // The keyed host goes (B is beside: held), and B's own host takes the surface.
  SS.release(a.c);
  const b = hostOf("del_b");
  b.claim();
  assert.equal(T.hasOrigin(), false, "B's host took card B's origin (it grows from there)");
  b.close();
  assert.equal(ghosts.at(-1), cardB, "B closes onto card B, never card A");
  assert.equal(ghosts.length, 1);
});

test("follow-up 1: the same file handed from the Side Panel to Expanded (both held, or parked between) keeps its card", () => {
  if (typeof WeakRef !== "function") return;
  ghosts.length = 0;
  const cardA = cardEl("A");
  // Both mounted for a moment: Expanded claims, then the Side Panel lets go.
  T.captureOrigin(cardA);
  const panel = hostOf("del_a");
  panel.claim();
  const exp = hostOf("del_a");
  exp.claim();
  SS.release(panel.c);
  SS.follow(SS.current());
  exp.close();
  assert.equal(ghosts.at(-1), cardA, "Expanded closes onto the card the Side Panel was opened from");
  // Parked between: the Side Panel lets go first, Expanded takes it within the handoff.
  T.captureOrigin(cardA);
  const panel2 = hostOf("del_a");
  panel2.claim();
  SS.release(panel2.c);
  const exp2 = hostOf("del_a");
  exp2.claim();
  SS.follow(SS.current());
  exp2.close();
  assert.equal(ghosts.at(-1), cardA, "kept across the park");
  assert.equal(ghosts.length, 2, "a handoff draws no silhouette of its own");
});

test("follow-up 2 and 4: the Side Panel's box follows what moves it without resizing it, and each toggle's end; depthOf is gone", () => {
  const tl = source("thread/ThreadLayout.tsx");
  assert.match(tl, /for \(const t of \[el, el\.parentElement, el\.closest\("\.app"\) \?\? document\.documentElement\]\)/, "the panel, its layout and the app's frame observed");
  assert.match(tl, /window\.addEventListener\("resize", read, \{ passive: true \}\);/);
  assert.match(tl, /const read = \(\) => \{\s*const r = laidOut\(el\);/, "a size seen mid-move is read without the move's own nudge");
  assert.match(tl, /const from = lastBox;\s*const to = laidOut\(dlp\);/);
  assert.match(tl, /ro\?\.disconnect\(\);\s*window\.removeEventListener\("resize", read\);/, "both let go");
  assert.match(tl, /lastBox = to;\s*(?:\/\/[^\n]*\s*)?if \(!from \|\| morphing\(\)\) return;\s*if \(expanded\) expandFrom\(dlp, from, \{ defer: false \}\);/, "a toggle's end is the next one's start");
  assert.doesNotMatch(source("route.ts"), /depthOf/);
});

// ------------------------------------------------------------------------------------------------ zero-delay moves

/**
 * A phone's frame on a made-up page, its clock and its frames turned by hand: `screens` are its panes, `list` its head,
 * rail and column. Every animation is kept in `played` and runs until `end()`.
 */
function phoneFrame({ side = false, screen = "#/a" } = {}) {
  const played = [];
  const frames = [];
  const clock = { t: 1000 };
  const node = (name, more = {}) => {
    const vars = new Map();
    const el = {
      name,
      dataset: {},
      drawn: true,
      vars,
      style: { setProperty: (k, v) => vars.set(k, v), removeProperty: (k) => vars.delete(k) },
      attrs: {},
      setAttribute: (k, v) => void (el.attrs[k] = v),
      removeAttribute: (k) => (delete el.attrs[k], delete el.dataset[k.replace(/^data-/, "").replace(/-(.)/g, (_, c) => c.toUpperCase())]),
      querySelectorAll: () => [],
      cloneNode: () => node(`${name} copy`, { className: el.className, attrs: { ...el.attrs }, dataset: { ...el.dataset } }),
      box: { top: 0, left: 0, width: 390, height: 844 },
      getClientRects: () => (el.drawn ? [1] : []),
      getBoundingClientRect: () => el.box,
      animate(kf, opts) {
        const a = { el: el.className ?? name, kf, opts, playState: "running", pending: false, startTime: null, cancel() { a.playState = "idle"; a.oncancel?.(); } };
        played.push(a);
        return a;
      },
      append: (kid) => ((kid.on = el), void (el.kids = [...(el.kids ?? []), kid])),
      classList: { add: (c) => void (el.className += ` ${c}`) },
      remove: () => ((app.layers = app.layers.filter((l) => l !== el)), el.on && (el.on.kids = el.on.kids.filter((k) => k !== el))),
      ...more,
    };
    return el;
  };
  const classes = new Set(["phn", ...(side ? ["side"] : [])]);
  const list = [node("sh", { box: { top: 0, left: 12, width: 366, height: 52 } }), node("rail", { box: { top: 60, left: 16, width: 358, height: 44 } }), node("col", { box: { top: 116, left: 12, width: 366, height: 640 } })];
  const app = node("app", {
    layers: [],
    screens: [],
    list,
    classList: { contains: (c) => classes.has(c) },
    querySelectorAll: (q) => (q === T.PANE_SEL ? app.screens : q === T.DOCK_SEL ? app.docks : list),
    docks: side ? [node("dock", { cloneNode: () => node("dock copy") })] : [],
    append: (el) => void app.layers.push(el),
    insertBefore: () => {},
  });
  if (screen !== null) app.dataset.screen = screen;
  const saved = { doc: globalThis.document, raf: globalThis.requestAnimationFrame, caf: globalThis.cancelAnimationFrame, now: performance.now };
  globalThis.document = { documentElement: {}, createElement: () => node("layer") };
  globalThis.requestAnimationFrame = (fn) => frames.push(fn);
  globalThis.cancelAnimationFrame = (id) => void (frames[id - 1] = () => {});
  performance.now = () => clock.t;
  return {
    app,
    list,
    played,
    classes,
    node,
    queued: () => frames.length,
    /** The app draws a move: its screen, and the frame saying so, in one step. */
    draw: (to, panes, onSide = false) => {
      if (app.dataset.screen !== undefined) app.dataset.screen = to;
      app.screens = panes;
      classes[onSide ? "add" : "delete"]("side");
    },
    /** One frame, `ms` after the last. */
    frame: (ms) => {
      clock.t += ms;
      for (const fn of frames.splice(0)) fn();
    },
    end: () => {
      for (const a of played) if (a.playState === "running") a.playState = "finished";
      for (const a of [...played]) a.onfinish?.();
    },
    done: () => {
      T.cancelPhoneTransition();
      globalThis.document = saved.doc;
      globalThis.requestAnimationFrame = saved.raf;
      globalThis.cancelAnimationFrame = saved.caf;
      performance.now = saved.now;
    },
  };
}
/** The microtasks of this turn, all run. */
const turn = () => new Promise((r) => setImmediate(r));

test("RC4: a push is on the page in the turn that made it, before any frame; the list left is held under it, then put away", async () => {
  const f = phoneFrame({ side: true });
  try {
    const peeks = [];
    const pane = f.node("th");
    T.playPhoneTransition("push", f.app, { under: true, onPeek: (on) => peeks.push(on) });
    // Held at once, each part in the box it stood in, before the app has drawn anything.
    assert.equal(f.app.dataset.txPeek, "side");
    assert.deepEqual(peeks, [true]);
    assert.deepEqual(Object.fromEntries(f.list[2].vars), { "--tx-t": "116px", "--tx-l": "12px", "--tx-w": "366px", "--tx-h": "640px" });
    // The app draws in a microtask queued after the move was told, as Solid does.
    queueMicrotask(() => (f.draw("#/b", [pane]), (f.app.docks = [])));
    await turn();
    assert.equal(f.queued(), 0, "no frame was waited for");
    const by = (name) => f.played.find((a) => a.el === name)?.kf.map((k) => k.transform);
    assert.deepEqual(by("th"), ["translate3d(390px, 0, 0)", "translate3d(0px, 0, 0)"], "by the window's width");
    assert.deepEqual(by("u-tx-plate"), by("th"), "on its plate");
    for (const part of ["sh", "rail", "col", "u-tx-dock"]) assert.deepEqual(by(part), ["translate3d(0px, 0, 0)", "translate3d(-93.6px, 0, 0)"], `${part} drifts under it, all by one distance`);
    // One sheet, one number: the pane, its plate, the dimming and the drift, on one time and one curve.
    assert.deepEqual(f.played.find((a) => a.el === "u-tx-scrim").kf, [{ opacity: 0 }, { opacity: 1 }], "dimmed to the end, never brightening again");
    assert.deepEqual([...new Set(f.played.map((a) => `${a.opts.duration} ${a.opts.easing}`))], [`${T.PUSH_MS} ${T.EASE_NAV}`]);
    const still = f.app.layers.find((l) => l.className === "u-tx-dock");
    assert.deepEqual(still?.kids.map((k) => k.name), ["dock copy"], "the dock with it, where the thread has none");
    assert.ok(f.played.every((a) => a.opts.fill === "none"));
    f.end();
    assert.equal(T.phoneTransitionRunning(), false);
    assert.equal(f.app.dataset.txPeek, undefined, "the list is put away");
    assert.ok(f.list.every((el) => el.vars.size === 0), "nothing left on it");
    assert.deepEqual(peeks, [true, false]);
    assert.equal(f.app.layers.length, 0);
  } finally {
    f.done();
  }
});

test("RC4: the list is held only when told, and only when it is the screen left; a move cut short puts it away", async () => {
  for (const [side, move, held] of [[true, { under: false }, false], [true, {}, false], [false, { under: true }, false], [true, { under: true }, true]]) {
    const f = phoneFrame({ side });
    try {
      T.playPhoneTransition("push", f.app, move);
      assert.equal(f.app.dataset.txPeek === "side", held, JSON.stringify({ side, move }));
      T.cancelPhoneTransition();
      assert.equal(f.app.dataset.txPeek, undefined);
      assert.ok(f.list.every((el) => el.vars.size === 0));
      await turn();
      assert.equal(f.played.length, 0, "nothing plays once it is called off");
    } finally {
      f.done();
    }
  }
});

test("RC2: the pane being left is never the one that slides, while the frame still says its screen; a pane kept for the next screen is", async () => {
  const f = phoneFrame();
  try {
    const old = f.node("old");
    const next = f.node("next");
    f.app.screens = [old];
    T.playPhoneTransition("push", f.app);
    await turn();
    f.frame(8);
    f.frame(8);
    assert.equal(f.played.length, 0, "the screen left stands still");
    f.draw("#/b", [next]);
    f.frame(8);
    assert.ok(f.played.some((a) => a.el === "next"));
    assert.ok(!f.played.some((a) => a.el === "old"));
    f.end();
    // The same element drawn as another screen (one Settings page to another): it slides.
    f.played.length = 0;
    T.playPhoneTransition("push", f.app);
    queueMicrotask(() => f.draw("#/c", [next]));
    await turn();
    assert.ok(f.played.some((a) => a.el === "next"));
  } finally {
    f.done();
  }
});

test("RC2: a move waits a time, never a count of frames: a pane 200ms late still slides on a 120Hz screen; past 220ms it is let go", async () => {
  assert.equal(T.PANE_WAIT_FRAMES, undefined);
  assert.equal(T.PANE_WAIT_MS, 220);
  const f = phoneFrame();
  try {
    const next = f.node("next");
    f.app.screens = [f.node("old")];
    T.playPhoneTransition("push", f.app);
    await turn();
    for (let i = 0; i < 24; i++) f.frame(1000 / 120);
    assert.equal(T.phoneTransitionRunning(), true, "24 frames in, 200ms: still waiting");
    f.draw("#/b", [next]);
    f.frame(1000 / 120);
    assert.ok(f.played.some((a) => a.el === "next"));
    T.cancelPhoneTransition();
    // Never drawn: let go of, the list with it.
    f.played.length = 0;
    f.classes.add("side");
    f.app.screens = [];
    T.playPhoneTransition("push", f.app, { under: true });
    await turn();
    for (let i = 0; i < 30; i++) f.frame(1000 / 120);
    assert.equal(T.phoneTransitionRunning(), false);
    assert.equal(f.app.dataset.txPeek, undefined);
    assert.equal(f.played.length, 0);
  } finally {
    f.done();
  }
});

test("RC4: a Back pressed mid-push leaves from where the pane is seen, and the list held under the push is let go of", async () => {
  const f = phoneFrame({ side: true });
  try {
    const pane = f.node("th");
    T.playPhoneTransition("push", f.app, { under: true });
    // A thread has no dock.
    queueMicrotask(() => (f.draw("#/b", [pane]), (f.app.docks = [])));
    await turn();
    // Part way: 120px still to go.
    transformOf.set(pane, "matrix(1, 0, 0, 1, 120, 0)");
    T.playPhoneTransition("pop", f.app);
    transformOf.delete(pane);
    assert.equal(f.app.dataset.txPeek, undefined);
    f.classes.add("side");
    pane.drawn = false;
    f.app.dataset.screen = "#/a";
    await turn();
    const by = (name) => f.played.filter((a) => a.el === name).at(-1)?.kf.map((k) => k.transform ?? k.opacity);
    const p = 1 - 120 / 390;
    assert.deepEqual(by("u-tx-ghost u-tx-pane"), ["translate3d(120px, 0, 0)", "translate3d(390px, 0, 0)"]);
    assert.deepEqual(by("col"), [`translate3d(${Math.round(-0.24 * 390 * p * 100) / 100}px, 0, 0)`, "translate3d(0px, 0, 0)"], "the list from where it had drifted to");
    assert.deepEqual(by("u-tx-scrim u-tx-pop"), [p, 0], "and the room from how dim it was");
  } finally {
    f.done();
  }
});

test("RC4: a file grows in the turn that drew it, before any frame; one with no box yet on the next", async () => {
  const f = phoneFrame();
  try {
    const from = { top: 500, left: 20, width: 200, height: 80 };
    const el = f.node("dlo", { isConnected: true });
    T.expandFrom(el, from);
    await turn();
    assert.equal(f.played.length, 1);
    assert.equal(f.queued(), 0);
    const late = f.node("late", { isConnected: true, box: { top: 0, left: 0, width: 0, height: 0 } });
    T.expandFrom(late, from);
    await turn();
    assert.equal(f.played.length, 1, "no box to grow into yet");
    late.box = { top: 0, left: 0, width: 390, height: 844 };
    f.frame(8);
    assert.equal(f.played.at(-1).el, "late");
  } finally {
    f.done();
  }
});

test("RC4: transitions.css holds the list in its own box under the pane, out of reach, its head as the dock left it", () => {
  const css = source("design/transitions.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(css, /\[data-tx-peek=side\]>:is\(\.sh,\.rail,\.col\)\{\s*position:fixed;[^}]*top:var\(--tx-t\);[^}]*height:var\(--tx-h\);[^}]*pointer-events:none;/);
  // Never a `display` of its own, which would be a guess at each part's (the column is a grid): the rule that hides it lets it be.
  assert.doesNotMatch(css, /\[data-tx-peek=side\]>[^{]*\{[^}]*display:(?!none)/);
  assert.match(source("design/app.css"), /\.app\.r27\.phn:not\(\.side,\[data-tx-peek=side\],\[data-swb-peek=side\]\)>:is\(\.sh,\.rail,\.col\)\{display:none\}/);
  assert.match(css, />\[data-tx-in\]\{z-index:2;background:var\(--ground\)\}/, "the pane hides the list it covers");
});

// ------------------------------------------------------------------------------------------------ the polish round

test("two quick pushes on one pane: the second keeps its mark though the first's cancel is told a frame late, and leaves it clean", async () => {
  const f = phoneFrame();
  try {
    const pane = f.node("main");
    // As a browser does: a cancel's event comes a frame after the call.
    const late = [];
    const animate = pane.animate;
    pane.animate = (kf, opts) => {
      const a = animate(kf, opts);
      a.cancel = () => ((a.playState = "idle"), late.push(() => a.oncancel?.()));
      return a;
    };
    f.app.screens = [pane];
    T.playPhoneTransition("push", f.app);
    queueMicrotask(() => f.draw("#/b", [pane]));
    await turn();
    assert.equal(pane.dataset.txIn, "");
    T.playPhoneTransition("push", f.app);
    assert.equal(pane.dataset.txIn, undefined, "the first's mark is off at once");
    queueMicrotask(() => f.draw("#/c", [pane]));
    await turn();
    assert.equal(pane.dataset.txIn, "");
    for (const tell of late) tell();
    assert.equal(pane.dataset.txIn, "", "still sliding, on its own ground");
    f.end();
    assert.equal(pane.dataset.txIn, undefined);
    assert.equal(T.phoneTransitionRunning(), false);
    assert.equal(f.app.layers.length, 0);
  } finally {
    f.done();
  }
});

test("a screen left with no list to hold is pictured: under a push, and as the sheet a Back slides away; a dock both have stands still", async () => {
  const f = phoneFrame();
  try {
    const asked = [];
    const still = (app, parts) => (asked.push(parts.map((p) => p.name)), { el: f.node("picture"), settle: () => asked.push("settled") });
    const by = (cls) => f.played.find((a) => a.el === cls)?.kf.map((k) => k.transform);
    const inbox = f.node("inbox");
    const ask = f.node("ask");
    f.app.screens = [inbox];
    f.app.docks = [f.node("dock", { cloneNode: () => f.node("dock copy") })];
    T.playPhoneTransition("push", f.app, { still });
    queueMicrotask(() => (f.draw("#/ask", [ask]), (f.app.docks = [])));
    await turn();
    assert.deepEqual(asked, [["inbox"], "settled"], "the pane left, its scrollers put back before the first frame");
    assert.deepEqual(f.app.layers.find((l) => l.className === "u-tx-still").kids.map((k) => k.name), ["picture"]);
    assert.deepEqual(by("u-tx-still"), ["translate3d(0px, 0, 0)", "translate3d(-93.6px, 0, 0)"]);
    f.end();
    assert.equal(f.app.layers.length, 0);

    // Back: the ask pictured on the sheet; the dock comes back with the Inbox, and drifts with it.
    f.played.length = asked.length = 0;
    const dock = f.node("dock");
    T.playPhoneTransition("pop", f.app, { still });
    queueMicrotask(() => (f.draw("#/inbox", [inbox]), (f.app.docks = [dock])));
    await turn();
    assert.deepEqual(asked, [["ask"], "settled"]);
    for (const el of ["inbox", "dock"]) assert.deepEqual(by(el), ["translate3d(-93.6px, 0, 0)", "translate3d(0px, 0, 0)"], el);
    assert.ok(!f.app.layers.some((l) => /u-tx-low/.test(l.className)), "over the dock");
    f.end();

    // Both have the dock: it never moves, and stands over the sheet.
    f.played.length = 0;
    T.playPhoneTransition("pop", f.app, { still });
    queueMicrotask(() => f.draw("#/list", [f.node("list")]));
    await turn();
    assert.equal(by("dock"), undefined);
    assert.ok(f.app.layers.every((l) => /u-tx-low/.test(l.className)));
    f.end();
    assert.equal(f.app.layers.length, 0);
  } finally {
    f.done();
  }
});

// ------------------------------------------------------------------------------------------------ the dock, and a bare sheet (#58817)

const IN = ["translate3d(390px, 0, 0)", "translate3d(0px, 0, 0)"];
const OUT = ["translate3d(0px, 0, 0)", "translate3d(390px, 0, 0)"];
const movesOf = (f, name) => f.played.filter((a) => a.el === name).map((a) => a.kf.map((k) => k.transform));
const sheetOn = (f) => f.app.layers.find((l) => /u-tx-ghost/.test(l.className));

test("Minor 1: a push to a screen with a dock, from one with none: the dock comes in on the pane, and is not drawn before it", async () => {
  const f = phoneFrame();
  try {
    const wiki = f.node("wiki");
    const dock = f.node("dock");
    f.app.screens = [f.node("th")];
    T.playPhoneTransition("push", f.app);
    assert.equal(f.app.dataset.txDock, "wait", "held back before the app has drawn anything");
    // The dock is up at once, its screen two frames later.
    queueMicrotask(() => (f.app.docks = [dock]));
    await turn();
    f.frame(8);
    f.frame(8);
    assert.equal(f.played.length, 0);
    assert.equal(f.app.dataset.txDock, "wait", "still not drawn over the screen left");
    f.draw("#/wiki", [wiki]);
    f.frame(8);
    assert.equal(f.app.dataset.txDock, "in");
    assert.deepEqual(movesOf(f, "dock"), [IN]);
    for (const part of ["wiki", "u-tx-plate"]) assert.deepEqual(movesOf(f, part), [IN], part);
    assert.deepEqual([...new Set(f.played.map((a) => `${a.opts.duration} ${a.opts.easing} ${a.opts.fill}`))], [`${T.PUSH_MS} ${T.EASE_NAV} none`], "one time, one curve");
    f.end();
    assert.equal(f.app.dataset.txDock, undefined);
    assert.equal(f.app.layers.length, 0);

    // Let go of (its screen never drawn), or cut short: the dock is drawn again.
    for (const stop of [() => { for (let i = 0; i < 30; i++) f.frame(10); }, () => T.cancelPhoneTransition()]) {
      f.app.docks = [];
      T.playPhoneTransition("push", f.app);
      await turn();
      assert.equal(f.app.dataset.txDock, "wait");
      stop();
      assert.equal(f.app.dataset.txDock, undefined);
    }

    // Both have it: it stands still, drawn throughout.
    f.played.length = 0;
    f.app.docks = [dock];
    T.playPhoneTransition("push", f.app);
    assert.equal(f.app.dataset.txDock, undefined);
    queueMicrotask(() => f.draw("#/page", [f.node("page")]));
    await turn();
    assert.deepEqual(movesOf(f, "dock"), []);
  } finally {
    f.done();
  }
});

test("Minor 1: a dock that comes up once its pane is sliding (the keyboard gone) gets on it, on its sheet's own clock once that runs, never before it is drawn, and is seen a frame after", async () => {
  /** A push from a thread to a wiki page, sliding, its dock not up yet. */
  const sliding = async (f) => {
    f.played.length = 0;
    f.app.screens = [f.node("th")];
    f.app.docks = [];
    f.app.dataset.screen = "#/t";
    T.playPhoneTransition("push", f.app);
    queueMicrotask(() => f.draw("#/wiki", [f.node("wiki")]));
    await turn();
    assert.ok(f.played.some((a) => a.el === "wiki"), "the pane slides");
    assert.equal(f.app.dataset.txDock, "wait");
    return f.played.find((a) => a.el === "u-tx-plate");
  };
  const f = phoneFrame();
  try {
    const dock = f.node("dock");
    const on = () => f.played.filter((a) => a.el === "dock");
    const sheet = await sliding(f);
    // Up, but the sheet's clock is not running yet (a null start copied would leave the dock off the screen for good).
    f.app.docks = [dock];
    f.frame(8);
    assert.deepEqual([on().length, f.app.dataset.txDock], [0, "wait"], "not before the sheet's clock runs");
    // Running, but the dock is not drawn (WebKit holds a move begun then where it first shows).
    sheet.startTime = 1016;
    dock.drawn = false;
    f.frame(8);
    f.frame(100);
    assert.deepEqual([on().length, f.app.dataset.txDock], [0, "wait"], "not before it is drawn");
    dock.drawn = true;
    f.frame(8);
    assert.deepEqual(movesOf(f, "dock"), [IN]);
    assert.deepEqual([on()[0].startTime, on()[0].opts], [1016, sheet.opts], "where the sheet is by then: its clock, its time, its curve");
    // WebKit shows a move begun part way only from the page's next update: seen before that, the dock would stand still.
    assert.equal(f.app.dataset.txDock, "wait", "its move is handed over before it is seen");
    f.frame(8);
    assert.equal(f.app.dataset.txDock, "in");
    assert.equal(f.queued(), 0, "looked for no more");
    f.frame(8);
    assert.equal(on().length, 1, "once");
    f.end();
    assert.deepEqual([f.app.dataset.txDock, f.app.layers.length, T.phoneTransitionRunning()], [undefined, 0, false]);

    // Never up while the pane slides: drawn as the move is over, and looked for no longer.
    (await sliding(f)).startTime = 2000;
    f.frame(8);
    f.end();
    assert.equal(f.app.dataset.txDock, undefined);
    f.app.docks = [dock];
    f.frame(8);
    assert.deepEqual([on().length, f.queued(), f.app.dataset.txDock], [0, 0, undefined]);

    // Cut short while it is looked for: nothing of it comes after.
    (await sliding(f)).startTime = 3000;
    T.cancelPhoneTransition();
    f.app.docks = [dock];
    f.frame(8);
    assert.deepEqual([on().length, f.queued(), f.app.dataset.txDock], [0, 0, undefined]);
  } finally {
    f.done();
  }
});

test("a pane swapped for another part way in (its screen's code came late) slides on from where its sheet is, seen a frame after; not one swapped once it is home, nor after a cancel", async () => {
  const f = phoneFrame();
  const was = globalThis.MutationObserver;
  const heard = [];
  globalThis.MutationObserver = class {
    constructor(tell) { this.tell = tell; }
    observe(on, what) { assert.deepEqual([on, what], [f.app, { childList: true }]); heard.push(this); }
    disconnect() { this.gone = true; }
  };
  try {
    /** A push onto the empty pane that stands in for a screen still on its way. */
    const sliding = async () => {
      f.played.length = 0;
      const stand = f.node("stand-in", { isConnected: true });
      f.app.screens = [f.node("th")];
      f.app.dataset.screen = "#/t";
      T.playPhoneTransition("push", f.app);
      queueMicrotask(() => f.draw("#/wiki", [stand]));
      await turn();
      const sheet = f.played.find((a) => a.el === "u-tx-plate");
      sheet.startTime = 1016;
      return { stand, sheet, sees: heard.at(-1) };
    };
    const swap = (stand, to) => ((stand.isConnected = false), (f.app.screens = to ? [to] : []));

    const { stand, sheet, sees } = await sliding();
    // Something else in the frame changed (a layer, the dock): nothing begins again.
    sees.tell();
    assert.equal(movesOf(f, "stand-in").length, 1);
    // The old one gone, the new one not in yet; then in.
    swap(stand, null);
    sees.tell();
    const wiki = f.node("wiki", { isConnected: true });
    swap(stand, wiki);
    sees.tell();
    assert.deepEqual(movesOf(f, "wiki"), [IN]);
    const on = f.played.find((a) => a.el === "wiki");
    assert.deepEqual([on.startTime, on.opts], [1016, sheet.opts], "where its sheet is by then: its clock, its time, its curve");
    assert.equal(wiki.dataset.txIn, "wait", "not seen until its move is handed over: the sheet's own ground is");
    f.frame(8);
    assert.equal(wiki.dataset.txIn, "");
    sees.tell();
    assert.equal(movesOf(f, "wiki").length, 1, "once");
    f.end();
    assert.deepEqual([wiki.dataset.txIn, f.app.layers.length, T.phoneTransitionRunning(), sees.gone], [undefined, 0, false, true]);

    // In before its sheet's clock runs: it waits for that clock, unseen, never on one of its own.
    const early = await sliding();
    early.sheet.startTime = null;
    const soon = f.node("wiki", { isConnected: true });
    swap(early.stand, soon);
    early.sees.tell();
    f.frame(8);
    f.frame(8);
    assert.equal(soon.dataset.txIn, "wait", "unseen while there is no clock to be on");
    assert.deepEqual(movesOf(f, "wiki"), [], "nor begun: WebKit leaves a move already begun a frame behind, whatever start it is given");
    early.sheet.startTime = 1048;
    f.frame(8);
    assert.deepEqual([f.played.find((a) => a.el === "wiki").startTime, soon.dataset.txIn], [1048, "wait"], "on its sheet's clock once that runs");
    f.frame(8);
    assert.equal(soon.dataset.txIn, "");
    f.end();

    // Cut short between the swap and the frame it is seen on: nothing is left on it.
    const cut = await sliding();
    const next = f.node("wiki", { isConnected: true });
    swap(cut.stand, next);
    cut.sees.tell();
    T.cancelPhoneTransition();
    f.frame(8);
    assert.deepEqual([next.dataset.txIn, cut.sees.gone], [undefined, true]);
  } finally {
    f.done();
    if (was) globalThis.MutationObserver = was;
    else delete globalThis.MutationObserver;
  }
});

test("Review 1, Minor 1: Back mid-push after a dock both screens had has gone: the sheet stays over the one that comes back, which drifts in under it", async () => {
  const f = phoneFrame();
  try {
    const dock = f.node("dock");
    f.app.screens = [f.node("list")];
    f.app.docks = [dock];
    T.playPhoneTransition("push", f.app);
    queueMicrotask(() => f.draw("#/form", [f.node("form")]));
    await turn();
    f.app.docks = [];
    f.played.length = 0;
    T.playPhoneTransition("pop", f.app);
    queueMicrotask(() => (f.draw("#/list", [f.node("list")]), (f.app.docks = [dock])));
    await turn();
    assert.ok(f.app.layers.length > 0 && !f.app.layers.some((l) => /u-tx-low/.test(l.className)), f.app.layers.map((l) => l.className).join());
    assert.deepEqual(movesOf(f, "dock"), [["translate3d(-93.6px, 0, 0)", "translate3d(0px, 0, 0)"]]);
    f.end();
  } finally {
    f.done();
  }
});

test("Review 1, Minor 3: a picture of the frame never keeps its dock held back (a file opened mid-push, shell/behind.ts)", () => {
  assert.match(source("kit/motion.ts"), /for \(const t of \["id", "data-screen", "data-tx-peek", "data-tx-dock", "inert"\]\) el\.removeAttribute\(t\);/);
});

test("Minor 1: Back from a screen with a dock to one with none takes a still copy of it out on the sheet; where both have it there is one dock, standing still", async () => {
  const f = phoneFrame();
  try {
    const dock = f.node("dock", { attrs: { id: "dk" } });
    const still = () => ({ el: f.node("picture"), settle() {} });
    f.app.screens = [f.node("wiki")];
    f.app.docks = [dock];
    T.playPhoneTransition("pop", f.app, { still });
    const picture = sheetOn(f).kids[0];
    assert.deepEqual(picture.kids.map((k) => [k.name, k.attrs]), [["dock copy", { "aria-hidden": "true", inert: "" }]], "with the page, out of reach, no id twice");
    queueMicrotask(() => (f.draw("#/t", [f.node("th")]), (f.app.docks = [])));
    await turn();
    assert.equal(picture.kids.length, 1, "it leaves on the sheet");
    assert.deepEqual(movesOf(f, "u-tx-ghost u-tx-pane"), [OUT]);
    assert.deepEqual(movesOf(f, "dock"), [], "the live one is never moved");
    f.end();
    assert.equal(f.app.layers.length, 0);

    f.app.screens = [f.node("wiki")];
    f.app.docks = [dock];
    T.playPhoneTransition("pop", f.app, { still });
    const shared = sheetOn(f).kids[0];
    queueMicrotask(() => f.draw("#/list", [f.node("list")]));
    await turn();
    assert.equal(shared.kids.length, 0, "no second dock");
    assert.ok(f.app.layers.every((l) => /u-tx-low/.test(l.className)), "the live one over the sheet");
    f.end();
  } finally {
    f.done();
  }
});

test("Minor 1: Back pressed mid-push: a dock on its way in leaves on the sheet, from where it is; one that stood still stays, with no copy", async () => {
  for (const both of [false, true]) {
    const f = phoneFrame();
    try {
      const wiki = f.node("wiki");
      const dock = f.node("dock");
      f.app.screens = [f.node("left")];
      f.app.docks = both ? [dock] : [];
      T.playPhoneTransition("push", f.app);
      queueMicrotask(() => (f.draw("#/wiki", [wiki]), (f.app.docks = [dock])));
      await turn();
      f.played.length = 0;
      transformOf.set(wiki, "matrix(1, 0, 0, 1, 120, 0)");
      T.playPhoneTransition("pop", f.app);
      transformOf.delete(wiki);
      assert.equal(f.app.dataset.txDock, undefined);
      const ghost = sheetOn(f);
      assert.equal(ghost.style.transform, "translate3d(120px, 0, 0)");
      assert.equal((ghost.kids[0].kids ?? []).length, both ? 0 : 1);
      assert.equal(/u-tx-low/.test(ghost.className), both, "before the screen gone back to is drawn, too");
      f.end();
    } finally {
      f.done();
    }
  }
});

test("Minor 3: Back with no picture given (or none to give) slides away the bare frame: its own mode and way of reading, nothing that names it", async () => {
  for (const still of [undefined, () => null]) {
    const f = phoneFrame();
    try {
      f.app.className = "scr pd app r27 phn";
      f.app.dataset.mode = "paper";
      Object.assign(f.app.attrs, { id: "x", dir: "rtl", inert: "", "aria-hidden": "true" });
      f.app.screens = [f.node("wiki")];
      f.app.docks = [f.node("dock")];
      T.playPhoneTransition("pop", f.app, { still });
      const [frame, ...more] = sheetOn(f).kids;
      assert.equal(more.length, 0);
      assert.equal(frame.className, "scr pd app r27 phn u-tx-frame");
      assert.deepEqual(frame.dataset, { mode: "paper" });
      assert.deepEqual(frame.attrs, { dir: "rtl" });
      assert.deepEqual(frame.kids.map((k) => k.name), ["dock copy"]);
      queueMicrotask(() => (f.draw("#/t", [f.node("th")]), (f.app.docks = [])));
      await turn();
      f.end();
      assert.equal(f.app.layers.length, 0);
    } finally {
      f.done();
    }
  }
});

test("Minor 4: a screen Back leaves is pictured before any layer is on the page, so it is measured as it stands", async () => {
  const f = phoneFrame();
  try {
    f.app.parentElement = f.node("bd", { kids: [] });
    f.app.screens = [f.node("wiki")];
    f.app.docks = [f.node("dock")];
    let seen = null;
    T.playPhoneTransition("pop", f.app, { still: () => ((seen = [f.app.layers.length, f.app.parentElement.kids.length]), { el: f.node("picture"), settle() {} }) });
    assert.deepEqual(seen, [0, 0]);
    assert.deepEqual(f.app.layers.map((l) => l.className), ["u-tx-scrim u-tx-pop"]);
    assert.deepEqual(f.app.parentElement.kids.map((l) => l.className), ["u-tx-ghost u-tx-pane"], "then both");
    T.cancelPhoneTransition();
    assert.deepEqual([f.app.layers.length, f.app.parentElement.kids.length], [0, 0]);
  } finally {
    f.done();
  }
});

test("a finger's press lights its row after a moment, until the list is covered; a scroll never does; pressed again it stays lit", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const heard = {};
  const doc = { addEventListener: (type, fn) => (heard[type] = fn), removeEventListener: (type) => delete heard[type] };
  const row = { dataset: {}, closest: (q) => (q === "[data-sw]" ? null : row) };
  const ev = (more = {}) => ({ pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 100, clientY: 100, target: row, ...more });
  const lit = () => row.dataset.press === "";
  const stop = startPressTint(doc);
  heard.pointerdown(ev());
  t.mock.timers.tick(PRESS_WAIT_MS - 1);
  assert.equal(lit(), false, "not yet: it may be a scroll");
  t.mock.timers.tick(1);
  assert.equal(lit(), true);
  heard.pointermove(ev({ clientY: 111 }));
  assert.equal(lit(), false, "a scroll");
  // A quick tap: lit on its release, and until the push has covered the list.
  heard.pointerdown(ev());
  heard.pointerup(ev());
  assert.equal(lit(), true);
  t.mock.timers.tick(PRESS_KEEP_MS - 100);
  // Pressed again meanwhile: the first press's time running out never puts it out under the finger.
  heard.pointerdown(ev());
  t.mock.timers.tick(PRESS_WAIT_MS);
  t.mock.timers.tick(200);
  assert.equal(lit(), true, "still pressed");
  heard.pointerup(ev());
  t.mock.timers.tick(PRESS_KEEP_MS);
  assert.equal(lit(), false);
  // A mouse has its own hover and press.
  heard.pointerdown(ev({ pointerType: "mouse" }));
  t.mock.timers.tick(500);
  assert.equal(lit(), false);
  heard.pointerdown(ev());
  heard.pointerup(ev());
  stop();
  assert.equal(lit(), false, "stopped: put out");
  assert.deepEqual(Object.keys(heard), []);
});
