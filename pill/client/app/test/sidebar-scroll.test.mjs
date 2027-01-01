// The sidebar stays where it was scrolled. Picking a thread, a discussion or an outcome changes the screen and leaves
// the sidebar as it was (no list dropped and drawn empty for a frame, so nothing collapses it to its top); on a phone,
// Back brings the drawer back where it was left. First the parts with no page (list specs kept by what they ask for,
// the scroll memory), then a headless Chrome at desktop and phone widths.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { cmd, demoAtRest, loadMorePages, openApp, rows } from "./browser.mjs";
import { hubPid } from "./hub-pid.mjs";
import { viewHtml } from "./views-seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));

// ------------------------------------------------------------- no page

const { ScrollMemory, shouldRestore, reached } = await load("shell/sidebarScroll", { "solid-js": "const createEffect = () => {}, onCleanup = () => {};", "./swipePeek": "const peeking = () => false;" });

test("the scroll memory keeps a place per key, and never the 0 a hidden scroller says", () => {
  const m = new ScrollMemory();
  assert.deepEqual(m.target("prj_a"), { top: 0, left: 0 }, "a key never seen starts at the top");
  assert.equal(m.save("prj_a", { top: 640, left: 0, width: 280, height: 700 }), true);
  assert.equal(m.save("", { top: 120, left: 0, width: 280, height: 700 }), true);
  // Taken out of the page (`display: none`): it says 0 and has no box; where it was left stands.
  assert.equal(m.save("prj_a", { top: 0, left: 0, width: 0, height: 0 }), false);
  assert.deepEqual(m.target("prj_a"), { top: 640, left: 0 });
  assert.deepEqual(m.target(""), { top: 120, left: 0 });
  // Back at the top on purpose, on screen: kept as the top.
  assert.equal(m.save("prj_a", { top: 0, left: 0, width: 280, height: 700 }), true);
  assert.deepEqual(m.target("prj_a"), { top: 0, left: 0 });
  // A rail scrolled sideways.
  m.save("rail", { top: 0, left: 96, width: 390, height: 44 });
  assert.deepEqual(m.get("rail"), { top: 0, left: 96 });
});

test("put back only as it shows again or another key takes its place: never for a screen within the same key", () => {
  assert.equal(shouldRestore(null, { visible: true, key: "p" }), false, "the first showing is left as it is");
  assert.equal(shouldRestore({ visible: true, key: "p" }, { visible: true, key: "p" }), false, "a thread picked on the web");
  assert.equal(shouldRestore({ visible: true, key: "p" }, { visible: false, key: "p" }), false, "hidden: nothing to do");
  assert.equal(shouldRestore({ visible: false, key: "p" }, { visible: true, key: "p" }), true, "Back on a phone");
  assert.equal(shouldRestore({ visible: true, key: "p" }, { visible: true, key: "q" }), true, "another project");
  assert.equal(shouldRestore({ visible: false, key: "p" }, { visible: false, key: "q" }), false);
  assert.equal(reached({ top: 640.5, left: 0 }, { top: 640, left: 0 }), true, "within a pixel");
  assert.equal(reached({ top: 600, left: 0 }, { top: 640, left: 0 }), false);
});

// The list hooks, on Solid's own client build (Node's export is the server's, which never runs an effect) and a
// stand-in for the worker that keeps a list only while it is watched, as the client does.
const solidUrl = (() => {
  const at = import.meta.resolve("solid-js");
  return at.slice(0, at.lastIndexOf("/dist/")) + "/dist/solid.js";
})();
const solid = await import(solidUrl);
const listsDir = mkdtempSync(join(tmpdir(), "pill-lists-"));
const listsUrl = (() => {
  const out = listsDir;
  const src = readFileSync(resolve(here, "../../sync/src/lists.ts"), "utf8");
  const js = ts.transpileModule(src, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  writeFileSync(join(out, "lists.mjs"), js);
  return pathToFileURL(join(out, "lists.mjs")).href;
})();
const { specKey } = await import(listsUrl);
globalThis.__fakePill = { start: async () => globalThis.__fakePillInstance };
const sync = await load("sync", {
  "@pill/sync": `import { specKey } from ${JSON.stringify(listsUrl)}; const Pill = globalThis.__fakePill;`,
  "solid-js": `import { createEffect, createMemo, createSignal } from ${JSON.stringify(solidUrl)};`,
});
// Both are loaded and held by now: the scratch copy of lists.ts is not read again.
rmSync(listsDir, { recursive: true, force: true });

/** A worker stand-in: answers a watch a moment later, forgets a list when its last watcher stops. */
function standIn(data) {
  const watched = new Map();
  const log = { subs: [], unsubs: [] };
  const watch = (key, value, fn) => {
    let w = watched.get(key);
    if (!w) {
      w = { value: undefined, fns: new Set() };
      watched.set(key, w);
      log.subs.push(key);
      queueMicrotask(() => {
        if (watched.get(key) !== w) return;
        w.value = value();
        for (const f of w.fns) f(w.value);
      });
    }
    w.fns.add(fn);
    return () => {
      w.fns.delete(fn);
      if (w.fns.size === 0 && watched.get(key) === w) {
        watched.delete(key);
        log.unsubs.push(key);
      }
    };
  };
  const keysOf = (spec) => data[spec.where?.project ?? ""] ?? [];
  return {
    log,
    status: { line: "open", caughtUp: true },
    onStatus() {},
    onLineOpen() {},
    watchOtherItemCounts() {},
    onCaughtUp() {},
    // The engine's raw status edges (`watchReady`): never ready here, so nothing is read by page or by id.
    until() {
      return new Promise(() => {});
    },
    list: (spec) => watched.get(`l:${specKey(spec)}`)?.value,
    watchList: (spec, fn) => watch(`l:${specKey(spec)}`, () => keysOf(spec), fn),
    picks: (spec, fields) => watched.get(`p:${specKey(spec)}:${JSON.stringify(fields)}`)?.value,
    watchPicks: (spec, fields, fn) => watch(`p:${specKey(spec)}:${JSON.stringify(fields)}`, () => ({ keys: keysOf(spec), picked: Object.fromEntries(keysOf(spec).map((k) => [k, { state: "warm" }])) }), fn),
  };
}

async function settle() {
  for (let i = 0; i < 5; i++) {
    solid.flush();
    await new Promise((r) => setTimeout(r, 0));
  }
  solid.flush();
}

const DATA = { p1: ["t1", "t2", "t3"], p2: ["u1", "u2"] };
globalThis.Worker ??= class {};
const fake = standIn(DATA);
globalThis.__fakePillInstance = fake;
await sync.start("ws://stand-in", "token", null);

for (const [name, hook, sizeOf] of [
  ["useList", (spec) => sync.useList(spec), (v) => v.length],
  ["useListLoaded", (spec) => sync.useListLoaded(spec), (v) => (v === undefined ? -1 : v.length)],
  ["usePicks", (spec) => sync.usePicks(spec, ["state"]), (v) => v.keys.length],
]) {
  test(`${name}: a spec built afresh for the same list keeps its subscription and never draws empty; another list resubscribes`, async () => {
    fake.log.subs.length = 0;
    fake.log.unsubs.length = 0;
    const seen = [];
    let set;
    let dispose;
    solid.createRoot((d) => {
      dispose = d;
      const [place, setPlace] = solid.createSignal({ project: "p1", screen: "none" }, { ownedWrite: true });
      set = setPlace;
      // As the sidebar builds it: a fresh object on every read of the place.
      const value = hook(() => ({ kind: "thread", where: { project: place().project }, order: [{ field: "created_rev" }] }));
      solid.createEffect(
        () => sizeOf(value()),
        (n) => void seen.push(n),
      );
    });
    await settle();
    assert.equal(seen.at(-1), 3, `loaded: ${JSON.stringify(seen)}`);
    assert.equal(fake.log.subs.length, 1);
    const loadedAt = seen.length;
    // Screens switched within the project: a thread, a discussion, an outcome.
    for (const screen of ["thread:t1", "thread:t2", "outcome:o1", "none"]) {
      set({ project: "p1", screen });
      await settle();
    }
    assert.equal(fake.log.subs.length, 1, `subscribed once: ${JSON.stringify(fake.log.subs)}`);
    assert.deepEqual(fake.log.unsubs, [], "never dropped");
    assert.deepEqual(seen.slice(loadedAt), [], `never drawn again, let alone empty: ${JSON.stringify(seen)}`);
    // Another project is another list.
    set({ project: "p2", screen: "none" });
    await settle();
    assert.equal(fake.log.subs.length, 2);
    assert.equal(fake.log.unsubs.length, 1);
    assert.equal(seen.at(-1), 2);
    dispose();
    await settle();
    assert.equal(fake.log.unsubs.length, 2, "let go with its owner");
  });
}
/**
 * `followMoves` with no page, its effect's two steps run by hand: `draw(order, drawn)` is one flush, `drawn` what the
 * rest of it does between them. Rows `a`, `b` and `c` in a pane scrolled to 640; `seen` says the rows brought into sight.
 */
async function follower(t) {
  const { followMoves } = await load("views/followMoves", { "solid-js": "const createEffect = (...steps) => void (globalThis.__followSteps = steps);", "../shell/scrollWithin": "const scrollPane = (row) => row.pane, ensureFieldVisible = (row) => void row.seen.push(row.id);" });
  class Row {
    constructor(id) {
      Object.assign(this, { id, pane, seen, top: 0 });
    }
    closest = () => this;
    contains = (e) => e === this;
    focus = () => void (document.activeElement = this);
    getBoundingClientRect = () => ({ top: this.top, bottom: this.top + 30 });
  }
  const seen = [];
  const pane = { scrollTop: 640, getBoundingClientRect: () => ({ top: 0, bottom: 400 }) };
  const rowsOf = Object.fromEntries(["a", "b", "c"].map((id) => [id, new Row(id)]));
  const frames = [];
  const stands = { document: { activeElement: rowsOf.a }, HTMLElement: Row, requestAnimationFrame: (fn) => frames.push(fn) };
  Object.assign(globalThis, stands);
  t.after(() => [...Object.keys(stands), "__followSteps"].forEach((k) => delete globalThis[k]));
  let order = ["a", "b", "c"];
  const follow = followMoves(() => order, (id) => rowsOf[id]);
  const [compute, apply] = globalThis.__followSteps;
  return {
    pane,
    seen,
    rows: rowsOf,
    follow,
    draw(next, drawn = () => {}) {
      order = next;
      const was = compute();
      drawn();
      apply(was);
    },
    frame: () => frames.splice(0).forEach((fn) => fn()),
  };
}

test("a row that moves as another project's sidebar takes its place leaves that one's scroll alone, drawn in its new place before or not", async (t) => {
  for (const drawnFirst of [false, true]) {
    const f = await follower(t);
    f.follow("a");
    if (drawnFirst) f.draw(["b", "a", "c"]);
    f.seen.length = 0;
    // The other project's order, worked out while this one's rows are still drawn; its own place is put back meanwhile.
    f.draw(["x", "y"], () => (f.pane.scrollTop = 0));
    assert.equal(f.pane.scrollTop, 0, `the other project's column where it was put (drawn first: ${drawnFirst})`);
    assert.deepEqual(f.seen, [], "and nothing brought into sight in it");
    // Back: this project's column is put back where it was left, the row let go of.
    f.draw(["a", "b", "c"], () => (f.pane.scrollTop = 300));
    assert.equal(f.pane.scrollTop, 300, "and this one's own, back in it");
  }
});

test("a move the hub refuses is followed back, its focus given back; not once the person is elsewhere, nor after its time", async (t) => {
  const lose = (f) => () => {
    f.pane.scrollTop = 0;
    document.activeElement = null;
  };
  const moved = async () => {
    const f = await follower(t);
    const over = f.follow("a");
    f.draw(["b", "a", "c"], lose(f));
    assert.deepEqual([f.pane.scrollTop, document.activeElement, f.seen], [640, f.rows.a, ["a"]], "followed as it is drawn");
    return { f, over };
  };
  const back = ["a", "b", "c"];
  {
    const { f, over } = await moved();
    over();
    f.frame();
    f.draw(back, lose(f));
    assert.deepEqual([f.pane.scrollTop, document.activeElement, f.seen], [640, f.rows.a, ["a", "a"]], "followed back, a frame after the answer");
  }
  {
    const { f, over } = await moved();
    document.activeElement = f.rows.c;
    f.draw(back);
    over();
    assert.deepEqual([document.activeElement, f.seen], [f.rows.c, ["a"]], "the focus on another row: neither it nor the scroll taken");
  }
  {
    const { f, over } = await moved();
    f.rows.a.top = 900;
    f.draw(back, lose(f));
    over();
    assert.deepEqual([f.pane.scrollTop, document.activeElement, f.seen], [640, f.rows.a, ["a"]], "scrolled away from: the focus kept, the scroll left");
  }
  {
    const { f, over } = await moved();
    over();
    f.frame();
    f.frame();
    f.draw(back);
    assert.deepEqual(f.seen, ["a"], "its move over: let go of");
  }
  {
    // Pressed twice, the first refused: the second is followed all the same.
    const { f, over } = await moved();
    f.follow("a");
    over();
    f.frame();
    f.frame();
    f.draw(["b", "c", "a"], lose(f));
    assert.deepEqual([f.pane.scrollTop, document.activeElement, f.seen], [640, f.rows.a, ["a", "a"]], "a later press keeps its own");
  }
});

test("sameListSpec: the same list whatever the object, another list or none told apart", () => {
  const a = { kind: "thread", where: { project: "p1" }, order: [{ field: "rank" }] };
  assert.equal(sync.sameListSpec(a, { kind: "thread", where: { project: "p1" }, order: [{ field: "rank" }] }), true);
  assert.equal(sync.sameListSpec(a, { ...a, where: { project: "p2" } }), false);
  assert.equal(sync.sameListSpec(a, { ...a, limit: 10 }), false);
  assert.equal(sync.sameListSpec(null, null), true);
  assert.equal(sync.sameListSpec(a, null), false);
  assert.equal(sync.sameListSpec(null, a), false);
});

// ------------------------------------------------------------- in a real page

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The id of the row a command made, as the demo's seed reads it. */
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;

/**
 * The page's helpers: the column and rail; a sampler that, every frame while the column is laid out, notes where it
 * is scrolled, and on every change to it the fewest rows a list held; a row in view to pick.
 */
const HELPERS = `window.__s = {
  col: () => document.querySelector('.app .col'),
  rail: () => document.querySelector('.app .rail'),
  rows: (sel) => [...document.querySelectorAll(sel)].filter((li) => !li.hasAttribute('data-spacer')),
  // \`list\`: the selector of a list whose part of the view must hold drawn rows on every frame (never a blank spacer).
  watch(sel, list = null) {
    const col = __s.col();
    const out = { tops: [], lefts: [], blank: [], hidden: 0, minRows: Infinity, stop: false, log: [], last: '' };
    const mo = new MutationObserver(() => { out.minRows = Math.min(out.minRows, __s.rows(sel).length); });
    mo.observe(document.querySelector('.app'), { childList: true, subtree: true });
    const tick = () => {
      if (out.stop) return mo.disconnect();
      if (col.clientHeight > 0) {
        out.tops.push(col.scrollTop);
        out.lefts.push(__s.rail().scrollLeft);
        const ul = list && document.querySelector(list);
        if (ul && __s.blank(ul)) out.blank.push(col.scrollTop);
      } else out.hidden++;
      const now = (col.clientHeight > 0 ? 'shown ' : 'hidden ') + document.querySelector('.app').className + ' ' + location.hash;
      if (now !== out.last) { out.log.push(Math.round(performance.now()) + ' ' + now); out.last = now; }
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    window.__samp = out;
    return true;
  },
  done() {
    const o = window.__samp;
    o.stop = true;
    return { tops: o.tops, lefts: o.lefts, blank: o.blank, hidden: o.hidden, minRows: o.minRows === Infinity ? null : o.minRows, log: o.log };
  },
  // A row of the list wholly in the column's view, away from its edges: its middle, to press.
  inView(sel, nth = 0, not = null) {
    const c = __s.col().getBoundingClientRect();
    const ok = __s.rows(sel).filter((li) => { const r = li.getBoundingClientRect(); return r.height > 0 && r.top >= c.top + 40 && r.bottom <= c.bottom - 40 && li !== not && !li.querySelector('[aria-current]'); });
    const li = ok[Math.min(nth, ok.length - 1)];
    if (!li) return { none: true, top: __s.col().scrollTop, col: [c.top, c.bottom], rows: __s.rows(sel).slice(0, 80).map((x) => { const r = x.getBoundingClientRect(); return [Math.round(r.top), Math.round(r.height), x.getAttribute('aria-posinset'), !!x.querySelector('[aria-current]')]; }) };
    const b = li.querySelector('button.row').getBoundingClientRect();
    return { x: b.left + Math.min(b.width / 2, 60), y: b.top + b.height / 2, id: li.dataset.threadId ?? null, name: li.querySelector('.one')?.textContent ?? '' };
  },
  center(el) { const r = el.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; },
  // Some point down the list's part of the view is a spacer standing for rows not drawn, or a row drawn as its stand-in
  // (data-pending: its data not read yet), never what the row says (a list out of view is not).
  blank(list) {
    const s = __s.col().getBoundingClientRect(), l = list.getBoundingClientRect();
    const top = Math.max(s.top, l.top, 0) + 4, bottom = Math.min(s.bottom, l.bottom, innerHeight) - 4;
    for (let y = top; y < bottom; y += 12) {
      const hit = document.elementFromPoint(l.left + Math.min(l.width / 2, 40), y);
      if (!hit || hit === list || !list.contains(hit)) continue;
      const li = hit.closest('li');
      if (!li || li.parentElement !== list || li.hasAttribute('data-spacer') || li.hasAttribute('data-pending')) return true;
    }
    return false;
  },
  frame: () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))),
  // A scroll by the user's hand: the wheel that moves it first (a put-back in progress gives way to it), then the place.
  scroll(top) { const c = __s.col(); c.dispatchEvent(new WheelEvent('wheel', { bubbles: true, cancelable: false })); c.scrollTop = top; return c.scrollTop; },
  // Every point down the list's part of the view holds a drawn row, never a blank spacer or a row's stand-in.
  filled(list) {
    const s = __s.col().getBoundingClientRect(), l = list.getBoundingClientRect();
    const top = Math.max(s.top, l.top, 0) + 4, bottom = Math.min(s.bottom, l.bottom, innerHeight) - 4;
    let rows = 0;
    for (let y = top; y < bottom; y += 12) {
      const hit = document.elementFromPoint(l.left + Math.min(l.width / 2, 40), y);
      if (!hit || hit === list || !list.contains(hit)) continue;
      const li = hit.closest('li');
      if (!li || li.parentElement !== list || li.hasAttribute('data-spacer') || li.hasAttribute('data-pending')) return false;
      rows++;
    }
    return rows > 0;
  },
};`;

const DISCUSSIONS_SEL = ".col section[aria-label=Discussions] > ul";
const DISCUSSIONS_UL = `document.querySelector(${JSON.stringify(DISCUSSIONS_SEL)})`;
const DISCUSSION_ROWS = ".col section[aria-label=Discussions] > ul > li";
const OUTCOME_ROWS = '.col section[aria-label="Outcomes"] ol > li.og';
const THREADS_SEL = ".col section[aria-label=Threads] > ul";
const THREADS_UL = `document.querySelector(${JSON.stringify(THREADS_SEL)})`;
const SETTLED_SEL = ".col #fold-settled";
const SETTLED_ROWS = ".col #fold-settled > li";
const THREAD_ROWS = ".col section[aria-label=Threads] > ul > li";

/** The fewest frames sampled with the column on screen before a pick is judged. */
const FRAMES = 10;

/** A real press: the mouse down and up at a point, as a finger or a pointer does (pointerdown, mousedown, click). */
async function press(app, at) {
  assert.ok(at, "something to press");
  for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
}

/**
 * Opens the list's "Show N more" and returns the list's total (what it folds away and the rows drawn). Found and pressed in one go: the count can move between two reads while the
 * list's rows still come in, and a second look by its old text then finds nothing.
 */
async function openAll(app, section) {
  // Show N more by its toggle; the total is what it folds away and the rows drawn above it.
  const all = await app.until(`(() => { const s = document.querySelector('.col section[aria-label=${section}]'); const b = s?.querySelector('.row.sb-more[data-more-toggle=expand]'); if (!b) return null; const m = /^Show (\\d+) more$/.exec(b.querySelector('.one').textContent.trim()); if (!m) return null; const total = Number(m[1]) + s.querySelectorAll('li.trw').length; b.click(); return total; })()`, 30_000);
  const held = await loadMorePages(app, section);
  return held ?? all;
}

/** Scrolls the column to `top` (clamped) and lets its scroll event go out; where it is. */
async function scrollCol(app, top, wait = true) {
  const at = await app.run(`__s.scroll(${top})`);
  if (wait) await sleep(150);
  return at;
}

/**
 * Scrolls the column to `target` (clamped) the way a person does: in steps no longer than a windowed list's margin,
 * each let draw its rows before the next. Where it is, asserted to be the target.
 */
async function scrollTo(app, target, list = null) {
  const want = await app.run(`Math.max(0, Math.min(${Math.round(target)}, __s.col().scrollHeight - __s.col().clientHeight))`);
  for (let i = 0; i < 400; i++) {
    const at = await app.run(`__s.col().scrollTop`);
    if (Math.abs(at - want) <= 1) break;
    const next = at < want ? Math.min(want, at + 300) : Math.max(want, at - 300);
    await app.run(`(async () => { __s.scroll(${next}); await __s.frame(); })()`);
    if (list) await app.until(`!__s.blank(document.querySelector(${J(list)}))`, 5_000);
  }
  await sleep(150);
  const at = await app.run(`__s.col().scrollTop`);
  assert.ok(Math.abs(at - want) <= 1, `scrolled to ${at}, not ${want}`);
  return at;
}

/** Presses a row in view and waits for its screen: the column kept exactly where it was, the list never empty. */
async function pickKeeps(app, rowsSel, nth, what, list = null) {
  const before = await app.run(`__s.col().scrollTop`);
  const at = await app.run(`__s.inView(${J(rowsSel)}, ${nth})`);
  assert.ok(at && !at.none, `${what}: a row in view: ${J(at)}`);
  await app.run(`__s.watch(${J(rowsSel)}, ${J(list)})`);
  const hash = await app.run(`location.hash`);
  await press(app, at);
  await app.until(`location.hash !== ${J(hash)}`, 10_000);
  if (at.id) await app.until(`location.hash.endsWith(${J(at.id)})`, 10_000);
  // Long enough for its screen and the worker's answers, and enough frames drawn on a busy machine.
  await sleep(700);
  await app.until(`window.__samp.tops.length >= ${FRAMES}`, 15_000).catch(() => null);
  const s = await app.run(`__s.done()`);
  const after = await app.run(`__s.col().scrollTop`);
  assert.ok(s.tops.length >= FRAMES, `${what}: sampled ${s.tops.length} frames: ${J(s.log)}`);
  const off = s.tops.filter((t) => Math.abs(t - before) > 1);
  assert.deepEqual(off, [], `${what}: the column moved from ${before}: ${J(s.tops)}`);
  assert.ok(Math.abs(after - before) <= 1, `${what}: settled at ${after}, was ${before}`);
  assert.ok(s.minRows === null || s.minRows > 0, `${what}: the list was drawn empty (${s.minRows} rows)`);
  assert.deepEqual(s.blank, [], `${what}: blank frames at ${J(s.blank)}`);
  return at;
}

test("desktop (1280x800): picking discussions (windowed, past sixty) and an outcome leaves the sidebar where it was", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ quiet: true, threads: 130, width: 1280, height: 800, signal: t.signal });
  try {
    await app.run(HELPERS);
    await demoAtRest(app);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`__s.rows(${J(DISCUSSION_ROWS)}).length >= 6`, 30_000);
    const total = await openAll(app, "Discussions");
    assert.ok(total > 60, `${total} discussions`);
    await app.until(`${DISCUSSIONS_UL}.querySelectorAll(':scope > [data-spacer]:not([data-gap="0"])').length > 0`, 10_000);
    // The outcomes, with the column scrolled so they sit a little way down the view, off its top.
    await app.until(`__s.rows(${J(OUTCOME_ROWS)}).length >= 3`, 20_000);
    const outcome = await app.run(`(() => { const c = __s.col(); const b = document.querySelector(${J(OUTCOME_ROWS)}); c.scrollTop = Math.max(0, b.getBoundingClientRect().top - c.getBoundingClientRect().top + c.scrollTop - 120); return c.scrollTop; })()`);
    assert.ok(outcome > 0, `the column scrolled to its outcomes (${outcome})`);
    await sleep(150);
    await pickKeeps(app, OUTCOME_ROWS, 1, "an outcome");
    await pickKeeps(app, OUTCOME_ROWS, 2, "another outcome");
    const max = await app.run(`__s.col().scrollHeight - __s.col().clientHeight`);
    assert.ok(max > 1500, `the column scrolls (${max})`);
    for (const [frac, nth] of [[0.35, 2], [0.6, 4], [0.85, 1]]) {
      await scrollTo(app, max * frac, DISCUSSIONS_SEL);
      await app.until(`__s.filled(${DISCUSSIONS_UL})`, 5_000);
      await pickKeeps(app, DISCUSSION_ROWS, nth, `a discussion at ${frac}`, DISCUSSIONS_SEL);
      assert.ok(await app.run(`__s.filled(${DISCUSSIONS_UL})`), "the rows in view still drawn");
    }
    // Pressed at once after a scroll, before its scroll event goes out: still kept. A nudge within the rows drawn.
    await scrollTo(app, max * 0.5, DISCUSSIONS_SEL);
    await app.until(`__s.filled(${DISCUSSIONS_UL})`, 5_000);
    await scrollCol(app, Math.round(max * 0.5) + 37, false);
    await pickKeeps(app, DISCUSSION_ROWS, 3, "a discussion pressed straight after scrolling", DISCUSSIONS_SEL);
  } finally {
    await app.close();
  }
});

/** Home with `n` threads of its own, `settled` of them settled and one snoozed. */
async function homeWith(t, width, height, n = 40, settled = 10) {
  const app = await openApp({ quiet: true, width, height, signal: t.signal });
  try {
    await app.run(HELPERS);
    await demoAtRest(app);
    const ids = [];
    for (let i = 0; i < n; i++) ids.push(made(cmd(app.hub, "thread.create", { title: `Errand ${i + 1}` })));
    const got = ids.filter(Boolean);
    assert.ok(got.length >= n - 1, `${got.length} of ${n} threads made`);
    for (const id of got.slice(0, settled)) cmd(app.hub, "thread.archive", { thread: id });
    if (got[settled]) cmd(app.hub, "thread.snooze", { thread: got[settled], until: Date.now() + 3_600_000 });
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`__s.rows(${J(THREAD_ROWS)}).length >= 6`, 30_000);
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}

test("desktop (1280x800): Home's threads picked, then a settled one with its fold open: the sidebar stays put", { timeout: 240_000 }, async (t) => {
  const app = await homeWith(t, 1280, 800);
  try {
    const total = await openAll(app, "Threads");
    assert.ok(total >= 25, `${total} threads`);
    await app.until(`__s.rows(${J(THREAD_ROWS)}).length >= ${Math.min(total, 25)}`, 10_000);
    const max = await app.run(`__s.col().scrollHeight - __s.col().clientHeight`);
    assert.ok(max > 200, `the column scrolls (${max})`);
    for (const [frac, nth] of [[0.3, 1], [0.55, 3], [0.8, 2]]) {
      await scrollCol(app, Math.round(max * frac));
      await pickKeeps(app, THREAD_ROWS, nth, `a thread at ${frac}`);
    }
    // The Settled fold at the foot, opened, and a thread in it picked.
    await scrollCol(app, 1e6);
    const fold = await app.until(`(() => { const b = document.querySelector('.col section[aria-label=Settled] button.fh'); return b && __s.center(b); })()`, 20_000);
    await press(app, fold);
    await app.until(`document.querySelector('.col section[aria-label=Settled] button.fh').getAttribute('aria-expanded') === 'true' && document.querySelectorAll('.col section[aria-label=Settled] li').length >= 5`, 10_000);
    await scrollCol(app, 1e6);
    const SETTLED = ".col section[aria-label=Settled] ul > li";
    assert.ok(await app.run(`__s.col().scrollTop`) > 0);
    await pickKeeps(app, SETTLED, 2, "a settled thread");
    assert.equal(await app.run(`document.querySelector('.col section[aria-label=Settled] button.fh')?.getAttribute('aria-expanded')`), "true", "the fold stays open");
    await pickKeeps(app, SETTLED, 4, "another settled thread");
    assert.equal(await app.run(`document.querySelector('.col section[aria-label=Settled] button.fh')?.getAttribute('aria-expanded')`), "true", "the fold stays open");
  } finally {
    await app.close();
  }
});

/**
 * On a phone: presses a row in view (the drawer goes, the screen opens), then up by the thread's trail. The column comes back exactly where
 * it was, from its first frame on screen; so does the rail.
 */
async function backKeeps(app, rowsSel, nth, what, list = null, target = null) {
  const before = await app.run(`({ top: __s.col().scrollTop, left: __s.rail().scrollLeft })`);
  if (target !== null) assert.ok(Math.abs(before.top - target) <= 1, `${what}: at ${before.top} before the press, not ${target}`);
  const at = await app.run(`__s.inView(${J(rowsSel)}, ${nth})`);
  assert.ok(at && !at.none, `${what}: a row in view: ${J(at)}`);
  await press(app, at);
  await app.until(`__s.col().clientHeight === 0 && !!document.querySelector('.th .thh .u-cr-it[data-parent]>.u-cr-a')`, 10_000);
  await sleep(300);
  await app.run(`__s.watch(${J(rowsSel)}, ${J(list)})`);
  await press(app, await app.run(`__s.center(document.querySelector('.th .thh .u-cr-it[data-parent]>.u-cr-a'))`));
  await app.until(`__s.col().clientHeight > 0`, 10_000);
  await sleep(700);
  await app.until(`window.__samp.tops.length >= ${FRAMES}`, 15_000).catch(() => null);
  const s = await app.run(`__s.done()`);
  const after = await app.run(`({ top: __s.col().scrollTop, left: __s.rail().scrollLeft })`);
  assert.ok(s.tops.length >= FRAMES, `${what}: sampled ${s.tops.length} frames: ${J(s.log)}`);
  assert.deepEqual(s.tops.filter((t) => Math.abs(t - before.top) > 1), [], `${what}: the column showed away from ${before.top}: ${J(s.tops)}`);
  assert.deepEqual(s.lefts.filter((l) => Math.abs(l - before.left) > 1), [], `${what}: the rail showed away from ${before.left}: ${J(s.lefts)}`);
  assert.ok(Math.abs(after.top - before.top) <= 1, `${what}: back at ${after.top}, was ${before.top}`);
  assert.ok(Math.abs(after.left - before.left) <= 1, `${what}: rail back at ${after.left}, was ${before.left}`);
  assert.deepEqual(s.blank, [], `${what}: blank frames on screen at ${J(s.blank)}`);
  if (list) assert.ok(await app.run(`__s.filled(document.querySelector(${J(list)}))`), `${what}: the rows at the place are drawn`);
  return before;
}

test("phone (390x844): a project's discussions (windowed, past sixty): Back returns to the exact place, the rows there drawn", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ quiet: true, threads: 130, width: 390, height: 844, signal: t.signal });
  try {
    await app.run(HELPERS);
    await demoAtRest(app);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`__s.rows(${J(DISCUSSION_ROWS)}).length >= 6 && __s.col().clientHeight > 0`, 30_000);
    // Six (and Outcomes above): the column scrolled until its discussions sit a third of the way down the view.
    const short = await app.run(`(() => { const c = __s.col(); const li = __s.rows(${J(DISCUSSION_ROWS)})[0]; return Math.max(0, Math.min(c.scrollHeight - c.clientHeight, Math.round(li.getBoundingClientRect().top - c.getBoundingClientRect().top + c.scrollTop - c.clientHeight / 3))); })()`);
    if (short > 0) {
      await scrollCol(app, short);
      await backKeeps(app, DISCUSSION_ROWS, 1, "a discussion, the list short");
    }
    const total = await openAll(app, "Discussions");
    assert.ok(total > 60, `${total} discussions`);
    await app.until(`${DISCUSSIONS_UL}.querySelectorAll(':scope > [data-spacer]:not([data-gap="0"])').length > 0`, 10_000);
    const max = await app.run(`__s.col().scrollHeight - __s.col().clientHeight`);
    assert.ok(max > 2000, `the column scrolls (${max})`);
    for (const [frac, nth] of [[0.4, 2], [0.9, 3]]) {
      const at = await scrollTo(app, max * frac, DISCUSSIONS_SEL);
      await app.until(`__s.filled(${DISCUSSIONS_UL})`, 5_000);
      const was = await backKeeps(app, DISCUSSION_ROWS, nth, `a discussion far down (${frac})`, DISCUSSIONS_SEL, at);
      // The rows at the place are those of the place: far past the first window.
      assert.ok(await app.run(`__s.rows(${J(DISCUSSION_ROWS)}).some((li) => Number(li.getAttribute('aria-posinset')) > 40)`), `rows drawn at ${was.top}`);
    }
    // Pressed straight after a scroll, before its scroll event goes out. A nudge within the rows drawn.
    await scrollTo(app, max * 0.6, DISCUSSIONS_SEL);
    await app.until(`__s.filled(${DISCUSSIONS_UL})`, 5_000);
    const nudged = await scrollCol(app, Math.round(max * 0.6) + 37, false);
    await backKeeps(app, DISCUSSION_ROWS, 2, "pressed straight after scrolling", DISCUSSIONS_SEL, nudged);
  } finally {
    await app.close();
  }
});

test("phone (390x844): a thread opened by no press in the list, before the frame that tells of its last scroll: Back returns to that scroll", { timeout: 240_000 }, async (t) => {
  const app = await homeWith(t, 390, 844, 36, 4);
  try {
    await openAll(app, "Threads");
    await app.until(`__s.rows(${J(THREAD_ROWS)}).length >= 25`, 10_000);
    const max = await app.run(`__s.col().scrollHeight - __s.col().clientHeight`);
    assert.ok(max > 300, `the column scrolls (${max})`);
    const first = await scrollTo(app, max * 0.3, THREADS_SEL);
    const tid = (await app.run(`__s.inView(${J(THREAD_ROWS)}, 1)`)).id;
    assert.ok(tid, "a thread to open");
    // Scrolled on and the thread opened in one go, as a notification's tap or a link opens it: no frame between them, so
    // no scroll event has said where the list is.
    const left = await app.run(`(() => { const at = __s.scroll(${first + 77}); __pill.go({ project: null, screen: { kind: "thread", id: ${J(tid)} } }); return at; })()`);
    assert.ok(left > first + 40, `scrolled on from ${first} to ${left}`);
    await app.until(`__s.col().clientHeight === 0 && !!document.querySelector('.th .thh .u-cr-it[data-parent]>.u-cr-a')`, 10_000);
    await press(app, await app.run(`__s.center(document.querySelector('.th .thh .u-cr-it[data-parent]>.u-cr-a'))`));
    await app.until(`__s.col().clientHeight > 0`, 10_000);
    await sleep(1200);
    const back = await app.run(`__s.col().scrollTop`);
    assert.ok(Math.abs(back - left) <= 1, `back at ${back}, was left at ${left} (told of last at ${first})`);
  } finally {
    await app.close();
  }
});

test("phone (390x844): Home's threads and the rail scrolled sideways: Back returns both to where they were, the top kept as the top", { timeout: 240_000 }, async (t) => {
  const app = await homeWith(t, 390, 844, 36, 4);
  try {
    // Enough projects for the rail to scroll sideways.
    for (let i = 0; i < 12 && !(await app.run(`__s.rail().scrollWidth > __s.rail().clientWidth + 40`)); i++) {
      cmd(app.hub, "project.create", { name: `Errand project ${i + 1}` });
      await sleep(150);
    }
    await app.until(`__s.rail().scrollWidth > __s.rail().clientWidth + 40`, 20_000);
    const total = await openAll(app, "Threads");
    assert.ok(total >= 25, `${total} threads`);
    await app.until(`__s.rows(${J(THREAD_ROWS)}).length >= 25`, 10_000);
    const max = await app.run(`__s.col().scrollHeight - __s.col().clientHeight`);
    assert.ok(max > 300, `the column scrolls (${max})`);
    const railMax = await app.run(`__s.rail().scrollWidth - __s.rail().clientWidth`);
    await app.run(`(() => { __s.rail().scrollLeft = ${Math.round(railMax / 2)}; })()`);
    await scrollCol(app, Math.round(max * 0.5));
    const was = await backKeeps(app, THREAD_ROWS, 2, "a thread at Home", THREADS_SEL);
    assert.ok(was.left > 0, `the rail was scrolled (${was.left})`);
    assert.ok(was.top > 0, `the column was scrolled (${was.top})`);
    await scrollCol(app, max);
    await backKeeps(app, THREAD_ROWS, 1, "a thread near the foot", THREADS_SEL);
    // Scrolled back to the top on purpose: the top it stays.
    await scrollCol(app, 0);
    assert.equal(await app.run(`__s.col().scrollTop`), 0);
    await backKeeps(app, THREAD_ROWS, 1, "at the top", THREADS_SEL);
    assert.equal(await app.run(`__s.col().scrollTop`), 0);
  } finally {
    await app.close();
  }
});

test("desktop (1280x800): each project keeps its own place: B opens at its top, A comes back where it was left", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ quiet: true, threads: 130, width: 1280, height: 800, signal: t.signal });
  try {
    await app.run(HELPERS);
    await demoAtRest(app);
    const [a, b] = app.world.projects;
    await app.run(`__pill.go({ project: ${J(a)}, screen: { kind: "none" } })`);
    await app.until(`__s.rows(${J(DISCUSSION_ROWS)}).length >= 6`, 30_000);
    await openAll(app, "Discussions");
    await app.until(`${DISCUSSIONS_UL}.querySelectorAll(':scope > [data-spacer]:not([data-gap="0"])').length > 0`, 10_000);
    const max = await app.run(`__s.col().scrollHeight - __s.col().clientHeight`);
    const left = await scrollTo(app, max * 0.55, DISCUSSIONS_SEL);
    assert.ok(left > 500, `A scrolled down (${left})`);
    // To B by its rail button, as a person goes.
    await press(app, await app.run(`__s.center(document.querySelector('.rail button[data-project=${J(b)}]'))`));
    await app.until(`location.hash.includes(${J(b)}) && __s.col().getAttribute('aria-label') !== null`, 10_000);
    await sleep(700);
    assert.equal(await app.run(`__s.col().scrollTop`), 0, "B, never seen, opens at its top");
    // B scrolled a little, then back to A.
    const bMax = await app.run(`__s.col().scrollHeight - __s.col().clientHeight`);
    const bAt = bMax > 40 ? await scrollTo(app, Math.min(bMax, 120)) : 0;
    await press(app, await app.run(`__s.center(document.querySelector('.rail button[data-project=${J(a)}]'))`));
    await app.until(`location.hash.includes(${J(a)})`, 10_000);
    await app.until(`Math.abs(__s.col().scrollTop - ${left}) <= 1 && __s.filled(${DISCUSSIONS_UL})`, 10_000).catch(() => null);
    await sleep(1200);
    const back = await app.run(`__s.col().scrollTop`);
    assert.ok(Math.abs(back - left) <= 1, `A back at ${back}, was left at ${left} (B was at ${bAt})`);
    assert.ok(await app.run(`__s.filled(${DISCUSSIONS_UL})`), "A's rows at its place are drawn");
    // And B again: where it was left, not A's place.
    await press(app, await app.run(`__s.center(document.querySelector('.rail button[data-project=${J(b)}]'))`));
    await app.until(`location.hash.includes(${J(b)})`, 10_000);
    await sleep(1200);
    assert.ok(Math.abs((await app.run(`__s.col().scrollTop`)) - bAt) <= 1, `B back at its own ${bAt}`);
  } finally {
    await app.close();
  }
});

test("desktop (1280x800): the project's row changing (renamed) keeps Outcomes' Settled fold open and the column where it was", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ quiet: true, threads: 130, width: 1280, height: 800, signal: t.signal });
  try {
    await app.run(HELPERS);
    await demoAtRest(app);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`__s.rows(${J(DISCUSSION_ROWS)}).length >= 6`, 30_000);
    await openAll(app, "Discussions");
    const FOLD = `document.querySelector('.col section[aria-label="Outcomes"] .tfl button.fh')`;
    await app.until(`!!${FOLD}`, 20_000);
    await press(app, await app.run(`__s.center(${FOLD})`));
    await app.until(`${FOLD}.getAttribute('aria-expanded') === 'true'`, 5_000);
    const top = await scrollTo(app, 150);
    assert.ok(top > 0, `the column scrolled (${top})`);
    await app.run(`__s.watch(${J(OUTCOME_ROWS)})`);
    for (const name of ["Cobalt renamed", "Cobalt again"]) {
      cmd(app.hub, "project.rename", { project, name });
      await app.until(`__s.col().getAttribute('aria-label') === ${J(name)}`, 10_000);
      await sleep(300);
    }
    await app.until(`window.__samp.tops.length >= ${FRAMES}`, 15_000).catch(() => null);
    const s = await app.run(`__s.done()`);
    assert.equal(await app.run(`${FOLD}.getAttribute('aria-expanded')`), "true", "the Settled fold stays open");
    assert.deepEqual(s.tops.filter((t) => Math.abs(t - top) > 1), [], `the column moved from ${top}: ${J(s.tops)}`);
    assert.ok(s.minRows === null || s.minRows > 0, `Outcomes drawn empty (${s.minRows})`);
  } finally {
    await app.close();
  }
});

test("phone (390x844): a Settled fold of sixty and more scrolled to its end: Back returns to the end, rows drawn on every frame", { timeout: 240_000 }, async (t) => {
  const app = await homeWith(t, 390, 844, 80, 70);
  try {
    await scrollTo(app, 1e6);
    await app.until(`!!document.querySelector('.col section[aria-label=Settled] button.fh')`, 20_000);
    await app.run(`document.querySelector('.col section[aria-label=Settled] button.fh').click()`);
    await app.until(`document.querySelector('.col section[aria-label=Settled] button.fh').getAttribute('aria-expanded') === 'true' && !!document.querySelector(${J(SETTLED_SEL)})`, 10_000);
    const size = await app.until(`Number(document.querySelector(${J(SETTLED_ROWS + ":not([data-spacer])")})?.getAttribute('aria-setsize')) >= 60 && Number(document.querySelector(${J(SETTLED_ROWS + ":not([data-spacer])")}).getAttribute('aria-setsize'))`, 20_000);
    await app.until(`document.querySelectorAll(${J(SETTLED_SEL + " > [data-spacer]:not([data-gap='0'])")}).length > 0`, 10_000);
    const end = await scrollTo(app, 1e6, SETTLED_SEL);
    await app.until(`__s.rows(${J(SETTLED_ROWS)}).some((li) => Number(li.getAttribute('aria-posinset')) === ${size}) && __s.filled(document.querySelector(${J(SETTLED_SEL)}))`, 10_000);
    await backKeeps(app, SETTLED_ROWS, 2, "a settled thread at the fold's end", SETTLED_SEL, end);
    assert.ok(await app.run(`__s.rows(${J(SETTLED_ROWS)}).some((li) => Number(li.getAttribute('aria-posinset')) === ${size})`), "the last settled row drawn");
    assert.equal(await app.run(`document.querySelector('.col section[aria-label=Settled] button.fh').getAttribute('aria-expanded')`), "true", "the fold stays open");
    // Again, a row further up the window.
    await backKeeps(app, SETTLED_ROWS, 5, "another settled thread", SETTLED_SEL, end);
  } finally {
    await app.close();
  }
});

// Every pinned View is drawn, however many (no cap, on any screen), and which one is open changes no row: so opening one
// and leaving it for a discussion further down the column moves nothing above the pointer (#23868: the windowed lists
// set `overflow-anchor: none`, and WebKit anchors nothing).
const VIEW_ROWS = ".col li.vw-li:not(.vw-all) > button.vw-row[data-view]";
const VIEW_IDS = `[...document.querySelectorAll(${JSON.stringify(VIEW_ROWS)})].map((b) => b.dataset.view)`;
/** A sidebar's pinned rows as the hub ranks them. */
const pinnedOn = (app, project) => rows(app.hub, "sidebar_page").filter((v) => (v.project ?? null) === project && v.status === "pinned").sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : 0)).map((v) => v.id);
/**
 * The hub has the pinned Views in `want`'s order (`from` the first of them). A move is drawn ahead of its answer, so it is
 * waited for, and to the last of them: a walk passes through its final order on the way.
 */
const hubHas = async (app, project, want, what, from = 0) => {
  let waiting, have;
  for (const end = Date.now() + 30_000; ; await sleep(100)) {
    waiting = await app.run("__pill.the().status.waiting");
    have = pinnedOn(app, project).slice(from, from + want.length);
    if ((waiting === 0 && have.join() === want.join()) || Date.now() >= end) break;
  }
  assert.deepEqual({ waiting, have }, { waiting: 0, have: want }, what);
};
/** `n` Views pinned on a project's sidebar, or on Home's (null). */
const pinViews = (app, project, n, name) => {
  for (let i = 1; i <= n; i++) cmd(app.hub, "sidebar_page.upsert", { ...(project ? { project } : { home: true }), slug: `scroll-view-${i}`, title: `${name} ${i}`, icon: "layout-dashboard", html: viewHtml(`${name} ${i}`, [["Row", String(i)]]) });
};

test("desktop (1280x800): twelve pinned Views all drawn; the last opened, then a discussion picked: no row comes or goes, the row pressed stays under the pointer", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ quiet: true, threads: 130, width: 1280, height: 800, signal: t.signal });
  try {
    await app.run(HELPERS);
    await demoAtRest(app);
    const project = app.world.projects[0];
    pinViews(app, project, 12, "Scroll view");
    const pinned = pinnedOn(app, project);
    assert.ok(pinned.length >= 12, `${pinned.length} pinned Views in the project`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll(${J(VIEW_ROWS)}).length === ${pinned.length}`, 30_000);
    assert.deepEqual(await app.run(VIEW_IDS), pinned, "every one, in the sidebar's order");
    // Discussions opened out to all of them, for a column long enough to scroll well past the slot.
    await app.until(`__s.rows(${J(DISCUSSION_ROWS)}).length >= 6`, 30_000);
    assert.ok((await openAll(app, "Discussions")) > 60, "the discussions opened out");
    const slotHeight = `(() => { const r = [...document.querySelectorAll('.col li.vw-li')]; return r.at(-1).getBoundingClientRect().bottom - r[0].getBoundingClientRect().top; })()`;
    const heightShut = await app.run(slotHeight);
    const last = pinned.at(-1);
    const openLast = async () => {
      await app.run(`document.querySelector(${J(`${VIEW_ROWS}[data-view="${last}"]`)}).click()`);
      await app.until(`location.hash.includes('/view/') && document.querySelector(${J(VIEW_ROWS + "[aria-current=page]")})?.dataset.view === ${J(last)}`, 20_000);
    };
    await openLast();
    assert.deepEqual(await app.run(VIEW_IDS), pinned, "the last one open: the same rows in the same places");
    // Down to the discussions, well past the slot, and one picked: every row in view stays where it was, frame by frame.
    const max = await app.run(`__s.col().scrollHeight - __s.col().clientHeight`);
    for (const [frac, nth] of [[0.4, 2], [0.7, 4]]) {
      await scrollTo(app, max * frac, DISCUSSIONS_SEL);
      await app.until(`__s.filled(${DISCUSSIONS_UL})`, 5_000);
      await app.run(`(() => {
        const out = (window.__rowTops = { stop: false, tops: {} });
        const tick = () => {
          if (out.stop) return;
          for (const li of document.querySelectorAll(${J(DISCUSSION_ROWS + "[data-thread-id]")})) (out.tops[li.dataset.threadId] ??= []).push(li.getBoundingClientRect().top);
          requestAnimationFrame(tick);
        };
        tick();
        return true;
      })()`);
      const at = await pickKeeps(app, DISCUSSION_ROWS, nth, `a discussion at ${frac} with the last View open`, DISCUSSIONS_SEL);
      const tops = await app.run(`(window.__rowTops.stop = true, window.__rowTops.tops[${J(at.id)}] ?? [])`);
      assert.ok(at.id && tops.length >= FRAMES, `the pressed row sampled: ${J({ id: at.id, frames: tops.length })}`);
      const off = tops.filter((t) => Math.abs(t - tops[0]) > 1);
      assert.deepEqual(off, [], `the pressed row moved from ${tops[0]}: ${J(tops)}`);
      assert.deepEqual(await app.run(VIEW_IDS), pinned, "the View closed: the same rows");
      assert.ok(Math.abs((await app.run(slotHeight)) - heightShut) <= 1, "the slot the same height open and closed");
      await openLast();
      assert.ok(Math.abs((await app.run(slotHeight)) - heightShut) <= 1, "and open again");
    }
  } finally {
    await app.close();
  }
});

/**
 * The slot as drawn: its rows in order, and each row brought into view in turn, pressed at its middle with nothing over
 * it, inside the column's box, no row over the next. And whether anything goes sideways, and the last thing in the
 * column (past every View) is reached by scrolling.
 */
const SLOT = `(() => {
  const col = __s.col(), box = () => col.getBoundingClientRect();
  const bs = [...document.querySelectorAll(${JSON.stringify(VIEW_ROWS)})];
  const bad = [];
  for (const [i, b] of bs.entries()) {
    b.scrollIntoView({ block: "nearest" });
    const r = b.getBoundingClientRect(), c = box(), name = b.querySelector('.one').getBoundingClientRect();
    const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    if (!hit || !b.contains(hit)) bad.push([i, 'covered', hit?.className ?? null]);
    if (r.top < c.top - 1 || r.bottom > c.bottom + 1 || r.left < c.left - 1 || r.right > c.right + 1) bad.push([i, 'outside the column', r.toJSON(), c.toJSON()]);
    if (name.left < r.left || name.right > r.right + 1 || name.height > r.height + 1) bad.push([i, 'its name outside it']);
    const next = bs[i + 1]?.getBoundingClientRect();
    if (next && next.top < r.bottom - 1) bad.push([i, 'over the next']);
  }
  const heights = [...new Set(bs.map((b) => Math.round(b.getBoundingClientRect().height)))];
  col.scrollTop = col.scrollHeight;
  const foot = Math.abs(col.scrollTop - (col.scrollHeight - col.clientHeight)) <= 1;
  const scrolls = col.scrollHeight - col.clientHeight;
  col.scrollTop = 0;
  return { ids: bs.map((b) => b.dataset.view), all: document.querySelector('.col li.vw-all .one')?.textContent ?? null, heights, bad, foot, scrolls, overflowY: getComputedStyle(col).overflowY, sideways: [col.scrollWidth - col.clientWidth, document.documentElement.scrollWidth - innerWidth] };
})()`;

for (const [name, width, height, finger] of [
  ["desktop", 1440, 900, false],
  ["iPad", 834, 1194, true],
  ["phone", 390, 844, true],
]) {
  test(`${name} (${width}x${height}${finger ? " touch" : ""}): every pinned View is in the sidebar, twelve in a project and nine at Home, reached by scrolling, and any of them is put in order there`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ quiet: true, width, height, signal: t.signal });
    try {
      if (finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        // Reloaded with touch on, as a touch screen is from the start (sidebar-views-s4-screen's P2-3 says why).
        await app.send("Page.reload", {});
        await sleep(500);
        await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      }
      await app.run(HELPERS);
      await demoAtRest(app);
      const project = app.world.projects[0];
      pinViews(app, project, 12, "Project view");
      pinViews(app, null, 9, "Home view");
      for (const [scope, least] of [[project, 12], [null, 9]]) {
        const where = scope ? "a project" : "Home";
        await app.run(`__pill.go({ project: ${J(scope)}, screen: { kind: "none" } })`);
        const pinned = pinnedOn(app, scope);
        assert.ok(pinned.length >= least, `${where}: ${pinned.length} pinned`);
        await app.until(`${VIEW_IDS}.join() === ${J(pinned.join())} && __s.col().clientHeight > 0`, 30_000);
        await sleep(300);
        const slot = await app.run(SLOT);
        assert.deepEqual(slot.ids, pinned, `${where}: every pinned row, in order`);
        assert.deepEqual(slot.bad, [], `${where}: ${J(slot.bad)}`);
        assert.equal(slot.heights.length, 1, `${where}: one height: ${slot.heights}`);
        if (finger) assert.ok(slot.heights[0] >= 44 || width > 600, `${where}: a finger's row: ${slot.heights}`);
        assert.ok(slot.foot && /auto|scroll/.test(slot.overflowY), `${where}: the column scrolls to its foot: ${J(slot)}`);
        assert.ok(slot.sideways.every((x) => x <= 0), `${where}: nothing goes sideways: ${slot.sideways}`);
        // All views (N) for a hidden or suggested row alone, and always at Home off a phone.
        const total = rows(app.hub, "sidebar_page").filter((v) => (v.project ?? null) === scope).length;
        assert.equal(slot.all, total > pinned.length || (!scope && width > 600) ? `All views (${total})` : null, `${where}: All views`);
      }

      // Home's eighth, past every old cap: up by Alt+Arrow, its focus kept.
      const [seventh, eighth] = pinnedOn(app, null).slice(6, 8);
      await app.run(`document.querySelector(${J(`${VIEW_ROWS}[data-view="${eighth}"]`)}).focus()`);
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "ArrowUp", code: "ArrowUp", windowsVirtualKeyCode: 38, modifiers: 1 });
      await app.until(`(() => { const now = ${VIEW_IDS}; return now[6] === ${J(eighth)} && now[7] === ${J(seventh)} && document.activeElement?.dataset.view === ${J(eighth)}; })()`, 15_000);
      await hubHas(app, null, [eighth, seventh], "the hub has it so too", 6);
      // The last one dragged above the sixth: by a finger held on it, or by the mouse's own drag.
      const before = pinnedOn(app, null);
      const [moving, over] = [before.at(-1), before[5]];
      const at = await app.run(`(() => { const e = (id) => document.querySelector('.col li.vw-li > [data-view="' + id + '"]'); e(${J(moving)}).scrollIntoView({ block: 'nearest' }); const m = e(${J(moving)}).getBoundingClientRect(), o = e(${J(over)}).getBoundingClientRect(); return { x: Math.round(m.left + m.width / 2), y: Math.round(m.top + m.height / 2), to: Math.round(o.top + o.height * 0.25) }; })()`);
      if (finger) {
        const touch = (type, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: at.x, y, id: 1 }] });
        await touch("touchStart", at.y);
        await sleep(500);
        for (let y = at.y - 6; y > at.to; y -= 6) {
          await touch("touchMove", y);
          await sleep(16);
        }
        await touch("touchMove", at.to);
        await sleep(50);
        await touch("touchEnd", at.to);
      } else {
        await app.run(`(async () => {
          const li = document.querySelector('.col li.vw-li:has(> [data-view="${moving}"])'), dt = new DataTransfer();
          const fire = (el, type, y) => el.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, composed: true, clientX: ${at.x}, clientY: y, dataTransfer: dt }));
          const tick = () => new Promise((r) => setTimeout(r, 0));
          fire(li, 'dragstart', ${at.y});
          await tick();
          const on = document.elementFromPoint(${at.x}, ${at.to});
          fire(on, 'dragenter', ${at.to});
          fire(on, 'dragover', ${at.to});
          await tick();
          fire(on, 'drop', ${at.to});
          fire(li, 'dragend', ${at.to});
          return true;
        })()`);
      }
      const want = before.filter((id) => id !== moving).toSpliced(5, 0, moving);
      await app.until(`${VIEW_IDS}.join() === ${J(want.join())}`, 15_000).catch(async () => assert.fail(`the last row was not put sixth: ${J({ before, now: await app.run(VIEW_IDS), want })}`));
      await hubHas(app, null, want, "the hub has it so too");
      assert.ok(!(await app.run("location.hash")).includes("/view/"), "the drag opened no View");
    } finally {
      await app.close();
    }
  });
}

// More pinned Views than a short window shows, in the sidebar and in All views: one put in order by Alt+Arrow or its menu
// keeps the focus and stays in sight, past its pane's foot and back past its top. The pane alone scrolls, by no more than
// it takes to show the row, and not at all for a step that stays in sight (#23868). All of it as the move is drawn, so the
// same with the hub paused (as with the line down); and where the browser has no `moveBefore` (WebKit), too. A move the
// hub refuses is drawn back, and followed back the same way.
const LISTS = {
  sidebar: { pane: "__s.col()", row: VIEW_ROWS, key: "data-view", ids: VIEW_IDS, screen: "none" },
  "All views": { pane: "document.querySelector('.vw-index .u-body')", row: ".vw-index .vw-group:first-child .vw-open[data-row]", key: "data-row", ids: "[...document.querySelectorAll('.vw-index .vw-group:first-child .vw-open[data-row]')].map((b) => b.dataset.row)", screen: "views" },
};

/** A list of `LISTS` open on a project with 18 Views and more pinned, taller than its pane, scrolled to its top. */
async function longList(app, name, { moveBefore = true } = {}) {
  const list = LISTS[name];
  if (!moveBefore) {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "delete Element.prototype.moveBefore;" });
    await app.send("Page.reload", {});
    await sleep(500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    assert.equal(await app.run("'moveBefore' in Element.prototype"), false);
  }
  await app.run(HELPERS);
  await demoAtRest(app);
  const project = app.world.projects[0];
  pinViews(app, project, 18, "Keyboard view");
  const pinned = pinnedOn(app, project);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: ${J(list.screen)} } })`);
  await app.until(`${list.ids}.join() === ${J(pinned.join())} && ${list.pane}.clientHeight > 0`, 30_000);
  const over = await app.run(`(() => { const all = [...document.querySelectorAll(${J(list.row)})]; return all.at(-1).getBoundingClientRect().bottom - all[0].getBoundingClientRect().top - ${list.pane}.clientHeight; })()`);
  assert.ok(over > 0, `the pinned rows are taller than the pane: ${over}`);
  const row = (id) => `document.querySelector(${J(`${list.row}[${list.key}="${id}"]`)})`;
  // Where the row is against the pane's own edges, how far the pane is scrolled, and whatever else moved.
  const look = (id) => app.run(`(() => {
    const c = ${list.pane}, b = c.getBoundingClientRect(), e = ${row(id)}, r = e.getBoundingClientRect(), top = b.top + c.clientTop;
    const outer = [document.scrollingElement.scrollTop];
    for (let p = c.parentElement; p; p = p.parentElement) outer.push(p.scrollTop);
    return { focused: document.activeElement === e, above: top - r.top, below: r.bottom - (top + c.clientHeight), height: r.height, scroll: c.scrollTop, outer: Math.max(...outer) };
  })()`);
  const press = async (key) => {
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key, code: key, windowsVirtualKeyCode: key === "ArrowUp" ? 38 : 40, modifiers: 1 });
  };
  return { ...list, project, pinned, row, look, press };
}

/** Every move of a View from now on is refused by the hub: sent as seen at a revision its row is long past, and drawn ahead as any is. */
const refuseMoves = (app) => app.run(`(() => {
  const p = __pill.the(), send = p.send.bind(p);
  p.send = (name, args, opts) => send(name, args, name === 'sidebar_page.update_meta' ? { ...opts, expect: [{ row: { kind: 'sidebar_page', id: args.page }, rev: 0 }] } : opts);
  return true;
})()`);

/** The list's first View taken to its last place by Alt+Down, a step at a time, and back to the first by Alt+Up. */
async function walk(app, l) {
  const id = l.pinned[0];
  await app.run(`(${l.pane}.scrollTop = 0, ${l.row(id)}.focus({ preventScroll: true }), true)`);
  const all = l.pinned.map((_, i) => i);
  for (const [key, places] of [["ArrowDown", all.slice(1)], ["ArrowUp", all.slice(0, -1).reverse()]]) {
    let was = await l.look(id);
    let [scrolled, still] = [0, 0];
    for (const at of places) {
      await l.press(key);
      await app.until(`${l.ids}[${at}] === ${J(id)}`, 15_000);
      await app.run("__s.frame()");
      const now = await l.look(id);
      const what = `${key} to ${at + 1}: ${J({ was, now })}`;
      assert.ok(now.focused, `the focus kept, ${what}`);
      assert.ok(now.above <= 1 && now.below <= 1, `the row inside its pane, ${what}`);
      assert.equal(now.outer, 0, `nothing round the pane scrolled, ${what}`);
      const moved = now.scroll - was.scroll;
      if (Math.abs(moved) <= 1) still++;
      else {
        scrolled++;
        assert.equal(moved > 0, key === "ArrowDown", `scrolled the way it went, ${what}`);
        assert.ok(Math.abs(key === "ArrowDown" ? now.below : now.above) <= 1, `just far enough, at the nearest edge, ${what}`);
      }
      was = now;
    }
    assert.ok(scrolled > 0 && still > 0, `${key}: some steps went past the edge and some did not: ${J({ scrolled, still })}`);
  }
}

for (const name of Object.keys(LISTS)) {
  test(`desktop (1280x480), ${name}: a View moved by Alt+Arrow past the foot, then past the top, stays in sight with the focus`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ quiet: true, width: 1280, height: 480, signal: t.signal });
    try {
      const l = await longList(app, name);
      await walk(app, l);
      await hubHas(app, l.project, l.pinned, "down to the last place and back to the first");
    } finally {
      await app.close();
    }
  });
}

for (const moveBefore of [true, false]) {
  test(`desktop (1280x480)${moveBefore ? "" : ", no moveBefore"}: with the hub paused, a View moved by Alt+Arrow stays in sight with the focus; the hub's answer takes the focus from nowhere else`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ quiet: true, width: 1280, height: 480, signal: t.signal });
    let paused = 0;
    try {
      const l = await longList(app, "sidebar", { moveBefore });
      const [id, next] = l.pinned;
      process.kill((paused = hubPid(app.hub)), "SIGSTOP");
      await walk(app, l);
      // One more step, then on to another row before the hub has said anything.
      await l.press("ArrowDown");
      await app.until(`${l.ids}[1] === ${J(id)}`, 15_000);
      await app.run(`(${l.row(next)}.focus({ preventScroll: true }), true)`);
      process.kill(paused, "SIGCONT");
      paused = 0;
      await hubHas(app, l.project, [next, id, ...l.pinned.slice(2)], "the hub has every move");
      await sleep(1_000);
      assert.equal(await app.run(`document.activeElement === ${l.row(next)}`), true, "the focus where the person put it");
    } finally {
      if (paused) process.kill(paused, "SIGCONT");
      await app.close();
    }
  });
}

for (const moveBefore of [true, false]) {
  test(`desktop (1280x480)${moveBefore ? "" : ", no moveBefore"}: a View whose moves the hub refuses goes back in sight with the focus; with the person on another row by then, neither their focus nor the scroll follows it`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ quiet: true, width: 1280, height: 480, signal: t.signal });
    let paused = 0;
    try {
      const l = await longList(app, "sidebar", { moveBefore });
      const [id] = l.pinned;
      await refuseMoves(app);
      // To the last place, drawn ahead of a hub that says nothing yet; `then`, and the hub refuses every step.
      const refused = async (then = async () => {}) => {
        await app.run(`(${l.pane}.scrollTop = 0, ${l.row(id)}.focus({ preventScroll: true }), true)`);
        process.kill((paused = hubPid(app.hub)), "SIGSTOP");
        for (let at = 1; at < l.pinned.length; at++) {
          await l.press("ArrowDown");
          await app.until(`${l.ids}[${at}] === ${J(id)}`, 15_000);
        }
        await app.run("__s.frame()");
        const was = await l.look(id);
        assert.ok(was.focused && was.scroll > 0 && was.below <= 1, `at the foot, in sight: ${J(was)}`);
        await then();
        process.kill(paused, "SIGCONT");
        paused = 0;
        await app.until(`${l.ids}.join() === ${J(l.pinned.join())}`, 30_000);
        await hubHas(app, l.project, l.pinned, "the hub took none of it");
        await sleep(300);
        return { was, now: await l.look(id) };
      };
      for (const go of ["first", "again"]) {
        const { was, now } = await refused();
        assert.ok(now.focused, `${go}: the focus kept, ${J({ was, now })}`);
        assert.ok(Math.abs(now.above) <= 1 && now.outer === 0, `${go}: back at the pane's top, by no more than it takes, ${J({ was, now })}`);
      }
      const other = l.pinned.at(-1);
      const { was, now } = await refused(() => app.run(`(${l.row(other)}.focus({ preventScroll: true }), true)`));
      assert.equal(await app.run(`document.activeElement === ${l.row(other)}`), true, "the focus where the person put it");
      // The browser may keep the rows read where they were as the one above them comes back: a row's height, no more.
      assert.ok(Math.abs(now.scroll - was.scroll) <= now.height + 1 && now.above > now.height, `the pane where it was: ${J({ was, now })}`);
    } finally {
      if (paused) process.kill(paused, "SIGCONT");
      await app.close();
    }
  });
}

for (const drawn of [false, true]) {
  test(`desktop (1280x480): with the hub paused, another project opened as a View moves${drawn ? ", drawn in its new place by then," : ""} opens at its own top, and the first comes back where it was`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ quiet: true, width: 1280, height: 480, signal: t.signal });
    let paused = 0;
    try {
      const l = await longList(app, "sidebar");
      const [a, b] = app.world.projects;
      pinViews(app, b, 18, "Other view");
      const theirs = pinnedOn(app, b);
      const id = l.pinned.at(-1);
      // The row at the column's foot, more of the column (its discussions) under it.
      const left = await app.run(`(${l.row(id)}.focus({ preventScroll: true }), __s.scroll(Math.ceil(${l.row(id)}.getBoundingClientRect().bottom - __s.col().getBoundingClientRect().top - __s.col().clientTop - __s.col().clientHeight)))`);
      assert.ok(left > 0 && (await l.look(id)).below <= 1, `scrolled to the row: ${left}`);
      await sleep(200);
      process.kill((paused = hubPid(app.hub)), "SIGSTOP");
      const key = `${l.row(id)}.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', altKey: true, bubbles: true, cancelable: true }))`;
      const go = `__pill.go({ project: ${J(b)}, screen: { kind: "none" } })`;
      if (drawn) {
        await app.run(`(${key}, true)`);
        await app.until(`${VIEW_IDS}.at(-2) === ${J(id)}`, 15_000);
        await app.run(`(${go}, true)`);
      } else {
        // The key and the switch in one turn: the move is drawn, if at all, with the other project's rows.
        await app.run(`(${key}, ${go}, true)`);
      }
      await app.until(`${VIEW_IDS}.join() === ${J(theirs.join())}`, 15_000);
      assert.ok(await app.run("__s.col().scrollHeight - __s.col().clientHeight") > 100, "the other project's column scrolls too");
      // Watched past the time its place is held for (`RESTORE_FOR_MS`).
      await app.run(`__s.watch(${J(VIEW_ROWS)})`);
      await sleep(1_500);
      assert.deepEqual((await app.run("__s.done()")).tops.filter((x) => x > 1), [], "the other project's column at its top");
      // Back, the move still unanswered: the first project's own order, with the row in its new place.
      await app.run(`__pill.go({ project: ${J(a)}, screen: { kind: "none" } })`);
      await app.until(`${VIEW_IDS}.at(-2) === ${J(id)}`, 15_000);
      await sleep(300);
      const now = await l.look(id);
      assert.ok(Math.abs(now.scroll - left) <= 1 && now.above <= 1 && now.below <= 1, `back where it was left, at ${left}: ${J(now)}`);
    } finally {
      if (paused) process.kill(paused, "SIGCONT");
      await app.close();
    }
  });
}

test("desktop (1280x480), All views: a View sent to the top by its menu, the hub paused, is brought just into sight with the focus on its menu's button, and so again as the hub refuses it", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ quiet: true, width: 1280, height: 480, signal: t.signal });
  let paused = 0;
  try {
    const l = await longList(app, "All views");
    const id = l.pinned.at(-1);
    const button = `${l.row(id)}.closest('li').querySelector('.vw-le [aria-haspopup]')`;
    await refuseMoves(app);
    process.kill((paused = hubPid(app.hub)), "SIGSTOP");
    await app.run(`(${l.pane}.scrollTop = ${l.pane}.scrollHeight, ${button}.focus({ preventScroll: true }), ${button}.click(), true)`);
    const item = `[...document.querySelectorAll('[role=menu] [role=menuitem]')].find((b) => b.textContent.trim() === 'Move to top')`;
    await app.until(`!!${item}`, 10_000);
    await app.run(`(${item}.click(), true)`);
    await app.until(`${l.ids}[0] === ${J(id)} && document.activeElement === ${button}`, 15_000);
    await sleep(400);
    const now = await l.look(id);
    assert.ok(Math.abs(now.above) <= 1 && now.outer === 0, `at the pane's top, by no more than it takes: ${J(now)}`);
    assert.equal(await app.run(`document.activeElement === ${button}`), true, "the focus on its menu's button");
    // Refused, it goes back to the last place, and is followed there.
    process.kill(paused, "SIGCONT");
    paused = 0;
    await app.until(`${l.ids}.at(-1) === ${J(id)}`, 30_000);
    await sleep(300);
    const back = await l.look(id);
    assert.ok(Math.abs(back.below) <= 1 && back.outer === 0, `back at the pane's foot, by no more than it takes: ${J(back)}`);
    assert.equal(await app.run(`document.activeElement === ${button}`), true, "the focus still on its menu's button");
  } finally {
    if (paused) process.kill(paused, "SIGCONT");
    await app.close();
  }
});

// "Show N more", "Load more" and "Show N more" pressed with the column scrolled (itm_01MA9NXXH02TTXHA9HBCRK5KKN): the rows
// they bring in come in below the button, and the column stays exactly where it was. The rows read at the top of the
// column hold still in every frame, the scroll never moves by a pixel; the browser's scroll anchoring never takes the
// button (or the fold under it) for what to keep in place and scrolls the column down by every row brought in. At a
// desktop's size, and under a finger at a tablet's and a phone's.

/** The least the column is scrolled by before a press: at its very top there is no place to keep. */
const SCROLLED = 60;

/**
 * Presses the button `button` (an expression for it) with the column scrolled so it sits low in the view (or, in a view
 * so tall that it sits higher than that unscrolled, scrolled by SCROLLED), the rows `rowsSel` above it: the column's
 * scroll and the first row wholly in view stay where they were in every frame, once `grew` (an expression) says the
 * rows came in. Returns what was seen, `ok` false if anything moved.
 */
async function moreKeeps(app, { what, button, rowsSel, grew, finger }) {
  await app.until(`!!(${button})`, 20_000);
  const want = await app.run(`(() => { const c = __s.col(), b = (${button}).getBoundingClientRect(), r = c.getBoundingClientRect(); return Math.min(c.scrollHeight - c.clientHeight, Math.max(${SCROLLED}, Math.round(c.scrollTop + b.top - r.top - r.height * 0.7))); })()`);
  await scrollTo(app, want);
  await sleep(300);
  const ANCHOR = `(() => { const c = __s.col().getBoundingClientRect(); const li = __s.rows(${J(rowsSel)}).find((li) => { const r = li.getBoundingClientRect(); return r.height > 0 && r.top >= c.top; }); return li ? { key: li.dataset.threadId ?? li.querySelector('.one')?.textContent ?? li.textContent.slice(0, 40), y: li.getBoundingClientRect().top - c.top } : null; })()`;
  const before = await app.run(`({ top: __s.col().scrollTop, max: __s.col().scrollHeight - __s.col().clientHeight, anchor: ${ANCHOR}, label: (${button}).textContent.trim(), focus: document.activeElement?.className ?? null })`);
  await app.run(`__s.watch(${J(rowsSel)})`);
  const p = await app.run(`__s.center(${button})`);
  if (finger) {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: p.x, y: p.y }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  } else await press(app, p);
  const came = await app.until(grew, 15_000).then(() => true, () => false);
  await sleep(900);
  await app.until(`window.__samp.tops.length >= ${FRAMES}`, 15_000).catch(() => null);
  const s = await app.run(`__s.done()`);
  const after = await app.run(`({ top: __s.col().scrollTop, max: __s.col().scrollHeight - __s.col().clientHeight, anchor: (() => { const c = __s.col().getBoundingClientRect(); const k = ${J(before.anchor?.key ?? null)}; const li = __s.rows(${J(rowsSel)}).find((li) => (li.dataset.threadId ?? li.querySelector('.one')?.textContent ?? li.textContent.slice(0, 40)) === k); return li ? { key: k, y: li.getBoundingClientRect().top - c.top } : null; })(), focus: document.activeElement?.className ?? null })`);
  const off = s.tops.filter((t) => Math.abs(t - before.top) > 1);
  const ok = came && before.top > 0 && off.length === 0 && Math.abs(after.top - before.top) <= 1 && !!before.anchor && !!after.anchor && Math.abs(after.anchor.y - before.anchor.y) <= 1;
  const res = { what, ok, came, before, after, frames: s.tops.length, off: off.slice(0, 8), grewBy: Math.round(after.max - before.max) };
  console.log(`sidebar-more: ${ok ? "OK" : "FAIL"} ${J(res)}`);
  return res;
}

for (const [width, height, finger] of [
  [1440, 900, false],
  [834, 1194, true],
  [390, 844, true],
]) {
  test(`Show N more (discussions), Load more and Show N more (outcomes) pressed while scrolled keep the column where it was: discussions past sixty, a fold's next page, outcomes (${width}x${height}${finger ? " touch" : ""})`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ quiet: true, threads: 130, width, height, signal: t.signal });
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.run(HELPERS);
      await demoAtRest(app);
      const project = app.world.projects[0];
      // Outcomes past a page (OUTCOME_PAGE, 8): "Show N more" under them.
      for (let i = 0; i < 24; i++) cmd(app.hub, "outcome.create", { project, title: `Scroll-kept outcome ${i + 1}` });
      // Settled past a page (PAGE_LIMIT, 50): the fold reads its first page as it opens, then "Load more" its last.
      const settledIds = [];
      for (let i = 0; i < 70; i++) settledIds.push(made(cmd(app.hub, "thread.create", { project, title: `Scroll-kept settled ${i + 1}` })));
      for (const id of settledIds.filter(Boolean)) cmd(app.hub, "thread.archive", { thread: id });
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`__s.rows(${J(DISCUSSION_ROWS)}).length >= 6 && __s.col().clientHeight > 0`, 30_000);
      const results = [];
      const MORE = (section, re) => `[...document.querySelectorAll('.col section[aria-label=${section}] .row.mo')].find((b) => ${re}.test(b.textContent.trim()))`;
      // "Show N more" under the outcomes.
      await app.until(`!!(${MORE('"Outcomes"', "/^Show \\d+ more/")})`, 30_000);
      const outcomesBefore = await app.run(`__s.rows(${J(OUTCOME_ROWS)}).length`);
      results.push(await moreKeeps(app, { what: "Outcomes: Show N more", button: MORE('"Outcomes"', "/^Show \\d+ more/"), rowsSel: OUTCOME_ROWS, grew: `__s.rows(${J(OUTCOME_ROWS)}).length > ${outcomesBefore}`, finger }));
      // "Show N more" under the first six discussions: past sixty, the list is windowed from now on.
      const shownBefore = await app.run(`__s.rows(${J(DISCUSSION_ROWS)}).length`);
      results.push(await moreKeeps(app, { what: "Discussions: Show N more (past WINDOW_FROM)", button: MORE("Discussions", "/^Show \\d+ more/"), rowsSel: DISCUSSION_ROWS, grew: `__s.rows(${J(DISCUSSION_ROWS)}).length > ${shownBefore}`, finger }));
      // "Load more" once every row read is drawn (a bounded working set only): each page, the last one taking the button.
      for (let page = 0; page < 6; page++) {
        const has = await app.until(`!!(${MORE("Discussions", "/^Load more/")})`, 6_000).then(() => true, () => false);
        if (!has) {
          console.log(`sidebar-more: Discussions: no Load more (page ${page}${page ? "" : ": the copy holds every row"})`);
          break;
        }
        const size = await app.run(`Math.max(0, ...__s.rows(${J(DISCUSSION_ROWS)}).map((li) => Number(li.getAttribute('aria-setsize')) || 0))`);
        results.push(await moreKeeps(app, { what: `Discussions: Load more (page ${page + 1})`, button: MORE("Discussions", "/^Load more/"), rowsSel: DISCUSSION_ROWS, grew: `Math.max(0, ...__s.rows(${J(DISCUSSION_ROWS)}).map((li) => Number(li.getAttribute('aria-setsize')) || 0)) > ${size}`, finger }));
      }
      // The Settled fold at the column's foot: opened, then its "Load more" pressed until its last page (the button goes).
      const SETTLED_SEL = ".col section[aria-label=Settled]";
      const SETTLED_LI = `${SETTLED_SEL} ul > li:not([data-spacer])`;
      const settledHeld = `Math.max(document.querySelectorAll(${J(SETTLED_LI)}).length, ...[...document.querySelectorAll(${J(SETTLED_LI)})].map((li) => Number(li.getAttribute('aria-setsize')) || 0))`;
      // Archived while this page watched, they are all in its copy already (Load more is offered only for what the device
      // has not read): the copy is forgotten (its IndexedDB, the pairing kept) and the page opened again, as a device
      // coming back fresh, so the fold reads its settled threads a page at a time as it opens.
      // The page left first (about:blank), so its engine is gone and can write nothing back; then the copy is cleared
      // and the app opened again, waited for on the new document (the old one is gone by then, never read for it).
      const origin = await app.run(`location.origin`);
      await app.send("Page.navigate", { url: "about:blank" });
      await app.until(`location.href === 'about:blank'`, 10_000);
      await app.send("Storage.clearDataForOrigin", { origin, storageTypes: "indexeddb" });
      await app.send("Page.navigate", { url: `${origin}/` });
      await app.until(`location.origin === ${J(origin)} && typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
      await app.run(HELPERS);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`__s.rows(${J(DISCUSSION_ROWS)}).length >= 6 && __s.col().clientHeight > 0`, 30_000);
      const fold = await app.until(`(() => { const b = document.querySelector(${J(`${SETTLED_SEL} button.fh`)}); return b && __s.center(b); })()`, 30_000);
      await scrollTo(app, 1e6);
      const head = await app.run(`__s.center(document.querySelector(${J(`${SETTLED_SEL} button.fh`)}))`);
      if (finger) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: head.x, y: head.y }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else await press(app, head ?? fold);
      await app.until(`document.querySelector(${J(`${SETTLED_SEL} button.fh`)}).getAttribute('aria-expanded') === 'true' && ${settledHeld} >= 5`, 30_000);
      let settledPages = 0;
      for (let page = 0; page < 4; page++) {
        const has = await app.until(`!!(${MORE("Settled", "/^Load more/")})`, 10_000).then(() => true, () => false);
        if (!has) break;
        const held = await app.run(settledHeld);
        results.push(await moreKeeps(app, { what: `Settled: Load more (page ${page + 1})`, button: MORE("Settled", "/^Load more/"), rowsSel: SETTLED_LI, grew: `${settledHeld} > ${held}`, finger }));
        settledPages++;
      }
      assert.ok(settledPages > 0, `the Settled fold offered Load more: ${await app.run(settledHeld)} held`);
      await app.until(`!(${MORE("Settled", "/^(Load more|Loading)/")})`, 10_000);
      const bad = results.filter((r) => !r.ok);
      assert.deepEqual(bad.map((r) => r.what), [], `the column kept where it was: ${J(bad)}`);
    } finally {
      await app.close();
    }
  });
}
