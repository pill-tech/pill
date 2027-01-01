// What the app costs while nothing is asked of it (board waves/active #93540):
// - a project's Wiki docs and every routine's runs are read by the sidebar and the Views as one list snapshot of a few
//   fields, never a subscription per row with its whole body;
// - no gesture keeps a `touchmove` listener that may refuse a scroll while it is not under way, where the engine lets one
//   added as the finger comes down refuse that finger's moves; where it does not (WebKit), it stays, so no swipe is lost;
// - an observer of the whole frame looks only while what it serves is on screen.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { load, loadMany } from "./ts.mjs";

const src = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");
const require = createRequire(import.meta.url);
// Node resolves solid-js to its server build, which runs no effects: these tests need the browser's.
const solidUrl = pathToFileURL(join(dirname(require.resolve("solid-js/package.json")), "dist/solid.js")).href;
const { createRoot, createSignal, flush } = await import(solidUrl);

const CHROME = "Mozilla/5.0 (Linux; Android 16; Pixel 9 Build/X; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/151.0.0.0 Mobile Safari/537.36";
// Word for word what a headless Chromium sends: no `Chrome/` of its own, and no `Chromium/`.
const HEADLESS = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/151.0.0.0 Safari/537.36";
const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";

// ------------------------------------------------------------------ 1. one snapshot, never a row each

/** A stand-in for the worker's client over `tables` (`{ kind: { id: row } }`), every watch logged. */
function fakePill(tables) {
  const log = [];
  const watched = new Map();
  const listed = (s) => Object.keys(tables[s.kind] ?? {}).filter((id) => Object.entries(s.where ?? {}).every(([k, v]) => tables[s.kind][id][k] === v));
  const cut = (row, fields) => Object.fromEntries(fields.filter((f) => row[f] !== undefined).map((f) => [f, row[f]]));
  const watch = (what, key, answer, fn) => {
    log.push([what, key]);
    const w = { live: true };
    queueMicrotask(() => w.live && (watched.set(key, answer()), fn(answer())));
    return () => ((w.live = false), watched.delete(key), log.push(["stop", key]));
  };
  const pk = (s, f) => `p:${s.kind}:${JSON.stringify(s.where ?? {})}:${f}`;
  return {
    log,
    status: { line: "open", caughtUp: true },
    onStatus() {}, onLineOpen() {}, watchOtherItemCounts() {}, onCaughtUp() {},
    // The line's own edges (`watchReady`): never ready here, so nothing is read by page or by id.
    until: () => new Promise(() => {}),
    row: () => undefined,
    list: () => undefined,
    picks: (s, f) => watched.get(pk(s, f)),
    watchRow: (kind, key, fn) => watch("row", `r:${kind}:${key}`, () => tables[kind]?.[key] ?? null, fn),
    watchList: (s, fn) => watch("list", `l:${s.kind}`, () => listed(s), fn),
    watchPicks: (s, f, fn) => watch("picks", pk(s, f), () => ({ keys: listed(s), picked: Object.fromEntries(listed(s).map((id) => [id, cut(tables[s.kind][id], f)])) }), fn),
  };
}

globalThis.Worker ??= class {};
let current = null;
globalThis.__perfPill = { start: async () => current };
const solidNames = [...new Set([...src("sync.ts").match(/import\s*\{([^}]*)\}\s*from\s*"solid-js";/)[1].split(",").map((x) => x.trim()).filter(Boolean), "createMemo", "createSignal"])];
const [sync, pages, data] = await loadMany(["sync", "wiki/pages", "views/data"], {
  "@pill/sync": "const Pill = globalThis.__perfPill;",
  "solid-js": `import { ${solidNames.join(", ")} } from "${solidUrl}";`,
  "../route": "const go = () => {}, place = () => ({ project: null, screen: { kind: 'home' } });",
});
const settle = async () => {
  for (let i = 0; i < 3; i++) {
    flush();
    await new Promise((r) => setTimeout(r, 0));
  }
  flush();
};
const doc = (id, project, over = {}) => ({ id, project, slug: `docs/${id}`, title: `Doc ${id}`, summary: "s", body: "x".repeat(5000), version: 3, verified_at: 1, archived: false, needs_review: false, ...over });
const wiki = () => ({
  wiki_page: Object.fromEntries([
    ...Array.from({ length: 745 }, (_, i) => doc(`wk_a${i}`, "prj_a", i === 0 ? { archived: true } : {})),
    ...Array.from({ length: 41 }, (_, i) => doc(`wk_b${i}`, "prj_b")),
  ].map((d) => [d.id, d])),
});
const started = async (tables) => {
  current = fakePill(tables);
  await sync.start("wss://hub.test", "token", null);
  return current;
};

test("a project's Wiki docs: one snapshot for the pages, the slugs and the live docs, no row watched, no body read", async () => {
  const p = await started(wiki());
  const read = createRoot((dispose) => ({ dispose, rows: pages.useWikiPages(() => "prj_a"), slugs: data.useWikiSlugs(() => "prj_a"), docs: data.useWikiDocState(() => "prj_a") }));
  assert.deepEqual([read.docs().loaded, read.docs().live.size], [false, 0], "not known while it is on its way");
  await settle();
  assert.equal(read.rows().length, 745);
  assert.equal(read.slugs().get("wk_a3"), "docs/wk_a3");
  assert.equal(read.docs().loaded, true);
  assert.equal(read.docs().live.size, 744, "the archived one is not live");
  assert.deepEqual(p.log.filter(([what]) => what !== "picks"), [], "no list of keys, no subscription per row");
  assert.equal(new Set(p.log.map(([, key]) => key)).size, 1, "all three ask for the same snapshot, which the copy shares");
  assert.deepEqual(Object.keys(read.rows()[5]).sort(), ["archived", "id", "needs_review", "project", "slug", "title", "verified_at"]);
  for (const heavy of ["body", "content", "summary"]) assert.ok(!pages.WIKI_PICKED.includes(heavy), heavy);
  read.dispose();
});

test("from one project to another and Home: its docs come whole or not at all, and one snapshot is let go of", async () => {
  const p = await started(wiki());
  const [project, setProject] = createSignal("prj_a");
  const seen = [];
  const read = createRoot((dispose) => ({ dispose, rows: pages.useWikiPages(project) }));
  await settle();
  const sample = () => seen.push(read.rows().length);
  sample();
  setProject("prj_b");
  for (let i = 0; i < 4; i++) {
    flush();
    sample();
    await Promise.resolve();
  }
  await settle();
  sample();
  assert.equal(seen.at(-1), 41);
  assert.ok(seen.every((n) => [745, 0, 41].includes(n)), `never a part of either: ${seen}`);
  setProject(null);
  await settle();
  assert.equal(read.rows().length, 0, "Home has none");
  assert.deepEqual(p.log.map(([what]) => what), ["picks", "stop", "picks", "stop"], "one let go of for each asked, never one a row");
  read.dispose();
});

test("a doc named away from its Wiki (a chip, a Back label) is read off the snapshot a screen holds, and only then", async () => {
  await started(wiki());
  assert.deepEqual(pages.heldWikiPages("prj_a"), [], "nobody holds it yet");
  const dispose = createRoot((d) => (pages.useWikiPages(() => "prj_a"), d));
  await settle();
  assert.equal(pages.heldWikiPages("prj_a").length, 745);
  assert.deepEqual([pages.heldWikiPage("prj_a", "wk_a7").title, pages.heldWikiPage("prj_a", "wk_a7").id], ["Doc wk_a7", "wk_a7"]);
  assert.equal(pages.heldWikiPage("prj_a", "wk_b1"), undefined, "another project's");
  assert.equal(pages.heldWikiPage("prj_a", "toString"), undefined);
  assert.equal(pages.heldWikiPage(null, "wk_a7"), undefined);
  dispose();
  assert.match(src("attach/entities.ts"), /the\(\)\.row\(rowKindOf\(kind\), id\) \?\? \(kind === "wiki" \? heldWikiPage\(place\(\)\.project, id\) : undefined\)/);
  assert.match(src("shell/backLabel.ts"), /heldWikiPages\(scope\?\.project\)\.find\(\(r\) => r\.slug === slug\)/);
});

test("Routines' runs: not known until the list and every run of it is in, known from then on, and with no network too", async () => {
  const run = (id, over = {}) => ({ id, routine: "rtn_1", started: 1, ended: 2, result: "failed", ...over });
  const p = await started({ run: { r1: run("r1"), r2: run("r2") } });
  // Offline: the copy is as it was kept, never caught up. And one run answered later than the rest.
  p.status = { line: "closed", caughtUp: false };
  p.onStatus = () => {};
  const row = p.watchRow;
  let late;
  p.watchRow = (kind, key, fn) => (key === "r2" ? ((late = () => fn(run("r2"), false)), () => {}) : row(kind, key, fn));
  const read = createRoot((dispose) => ({ dispose, ...sync.useRowsAnswered("run", () => ({ kind: "run" })) }));
  flush();
  assert.equal(read.answered(), false, "nothing is in");
  await settle();
  assert.deepEqual([read.rows().length, read.answered()], [1, false], "a part of them is not them");
  late();
  await settle();
  assert.deepEqual([read.rows().length, read.answered()], [2, true]);
  read.dispose();

  // None at all is an answer; so is a run the copy no longer has. One that comes later takes nothing back.
  const none = await started({ run: {} });
  let said;
  none.watchList = (_, fn) => ((said = fn), queueMicrotask(() => fn([])), () => {});
  const empty = createRoot((dispose) => ({ dispose, ...sync.useRowsAnswered("run", () => ({ kind: "run" })) }));
  flush();
  assert.equal(empty.answered(), false);
  await settle();
  assert.deepEqual([empty.rows().length, empty.answered()], [0, true]);
  none.watchRow = () => () => {};
  said(["r9"]);
  await settle();
  assert.equal(empty.answered(), true, "a new run on its way leaves the screen as it is");
  empty.dispose();
  const gone = await started({ run: {} });
  gone.watchList = (_, fn) => (queueMicrotask(() => fn(["r_gone"])), () => {});
  const lost = createRoot((dispose) => ({ dispose, ...sync.useRowsAnswered("run", () => ({ kind: "run" })) }));
  await settle();
  assert.deepEqual([lost.rows().length, lost.answered()], [0, true], "one deleted as the list comes holds nothing up");
  lost.dispose();
});

/** `row`, every field read of it noted in `read`. */
const noted = (row, read) => new Proxy(row, { get: (o, k) => (typeof k === "string" && read.add(k), o[k]) });

test("the fields picked are all that is read: a doc's freshness, a run's part in a failing routine", async () => {
  const [F, R] = await Promise.all([load("wiki/freshness"), load("runs/model")]);
  const read = new Set();
  F.freshness(noted({ needs_review: false, verified_at: Date.now() }, read), Date.now());
  for (const k of read) assert.ok(pages.WIKI_PICKED.includes(k), `freshness reads ${k}`);
  const run = (id, result, started, over = {}) => ({ id, routine: "rtn_1", started, ended: started + 1, result, error: "boom ".repeat(200), summary: "long", ...over });
  const cases = [
    [run("a", "failed", 3), run("b", "ok", 2)],
    [run("a", "ok", 3), run("b", "failed", 2)],
    [run("a", "failed", 4, { infra: true }), run("b", "test", 3), run("c", "failed", 2)],
    [run("a", "failed", 3, { ended: null })],
    [],
  ];
  const cut = (r) => ({ id: r.id, ...Object.fromEntries(R.RUN_MARK_PICKED.filter((f) => r[f] !== undefined).map((f) => [f, r[f]])) });
  for (const runs of cases) assert.equal(!!R.failing(R.runsOf(runs.map(cut), "rtn_1")), !!R.failing(R.runsOf(runs, "rtn_1")), JSON.stringify(runs.map((r) => r.result)));
  for (const words of ["error", "summary"]) assert.ok(!R.RUN_MARK_PICKED.includes(words), "the mark says none of the failure's words");
  const side = src("shell/Sidebar.tsx");
  assert.doesNotMatch(side, /useRows(Loaded)?\("(run|wiki_page)"/);
  assert.match(side, /const wikiLook = createMemo\(/, "counted again only as its docs or the time move");
});

// ------------------------------------------------------------------ 2. no idle touchmove listener that may refuse a scroll

/** An event target that keeps its listeners in sight. */
function target(over = {}) {
  const on = [];
  const same = (type, fn, o) => (l) => l.type === type && l.fn === fn && l.capture === !!(typeof o === "object" ? o?.capture : o);
  return Object.assign({
    on,
    addEventListener(type, fn, o) {
      if (!on.some(same(type, fn, o))) on.push({ type, fn, capture: !!(typeof o === "object" ? o?.capture : o), passive: typeof o === "object" ? o?.passive : undefined });
    },
    removeEventListener(type, fn, o) {
      const i = on.findIndex(same(type, fn, o));
      if (i >= 0) on.splice(i, 1);
    },
    fire(type, e) {
      for (const l of on.filter((x) => x.type === type)) l.fn(e);
      return e;
    },
    refusing: () => on.filter((l) => l.type === "touchmove" && l.passive === false).length,
  }, over);
}

const plain = { closest: () => null, parentElement: null, scrollLeft: 0, scrollWidth: 0, clientWidth: 0 };
const touch = (type, x, y = 400, { id = 1, t = 0, fingers = 1 } = {}) => {
  const e = {
    type, target: plain, timeStamp: t, cancelable: true, defaultPrevented: false, preventDefault: () => (e.defaultPrevented = true),
    touches: Array.from({ length: /end|cancel/.test(type) ? fingers - 1 : fingers }, (_, k) => ({ identifier: id + k, clientX: x, clientY: y })),
    changedTouches: [{ identifier: id, clientX: x, clientY: y }],
  };
  return e;
};
const swipePage = (userAgent) => {
  const body = { append() {} };
  const el = () => ({ dataset: {}, style: { setProperty() {} }, setAttribute() {}, append() {}, remove() {} });
  return target({ body, activeElement: null, querySelectorAll: () => [], createElement: el, createElementNS: el, defaultView: { innerWidth: 390, navigator: { userAgent }, getComputedStyle: () => ({ overflowX: "visible" }) } });
};
const T = await load("shell/touchMoves");
const SB = await load("shell/swipeBack");

test("which engines may take a listener added as the finger comes down: Chromium alone, never a browser on iOS", () => {
  assert.equal(T.refusesLate(CHROME), true);
  assert.equal(T.refusesLate(HEADLESS), true, "the browser the browser tests run, so they draw what Android does");
  assert.equal(T.refusesLate(IPHONE), false);
  assert.equal(T.refusesLate(`${IPHONE} CriOS/151.0.0.0 Safari/604.1`), false, "Chrome on iOS is WebKit");
  assert.equal(T.refusesLate("Mozilla/5.0 (Android 16; Mobile; rv:150.0) Gecko/150.0 Firefox/150.0"), false);
  assert.equal(T.refusesLate(undefined), false);
});

test("swipe back on Chromium: nothing listened for at rest or under a scroll, only from an edge touch to its end", () => {
  let went = 0;
  const page = swipePage(CHROME);
  const off = SB.installSwipeBack({ doc: page, back: () => (went++, true), can: () => true });
  assert.equal(page.refusing(), 0, "at rest");
  page.fire("touchstart", touch("touchstart", 200));
  assert.equal(page.refusing(), 0, "a touch away from the edge");
  page.fire("touchend", touch("touchend", 200));

  page.fire("touchstart", touch("touchstart", 10));
  assert.equal(page.refusing(), 1, "from the edge it may be a swipe");
  const moves = [40, 100, 160].map((x, i) => page.fire("touchmove", touch("touchmove", x, 400, { t: 16 * (i + 1) })));
  assert.ok(moves.every((e) => e.defaultPrevented), "every move of the swipe holds the page");
  page.fire("touchend", touch("touchend", 160, 400, { t: 64 }));
  assert.deepEqual([went, page.refusing()], [1, 0], "gone back, and no longer listened for");

  // From the edge but down: the page's scroll, let go of at once and not taken up again by the same finger.
  page.fire("touchstart", touch("touchstart", 10));
  assert.equal(page.fire("touchmove", touch("touchmove", 12, 440)).defaultPrevented, false);
  assert.equal(page.refusing(), 0, "read as a scroll");
  page.fire("touchend", touch("touchend", 12, 440));

  for (const [what, end] of [["cancelled", () => page.fire("touchcancel", touch("touchcancel", 60))], ["a second finger", () => page.fire("touchstart", touch("touchstart", 60, 400, { fingers: 2 }))]]) {
    page.fire("touchstart", touch("touchstart", 10));
    page.fire("touchmove", touch("touchmove", 60));
    assert.equal(page.refusing(), 1, what);
    end();
    assert.equal(page.refusing(), 0, what);
    page.fire("touchend", touch("touchend", 60));
  }

  page.fire("touchstart", touch("touchstart", 10));
  off();
  assert.deepEqual(page.on, [], "undone mid-swipe, it listens to nothing");
});

test("a browser's own Back held past the edge, on Chromium: listened for while that finger is down, and dropped with it", () => {
  const page = swipePage(CHROME);
  let can = false;
  const off = SB.installSwipeBack({ doc: page, back: () => true, can: () => can, browserBack: true });
  const down = (x = 200) => page.fire("touchstart", touch("touchstart", x));
  assert.equal(page.refusing(), 0, "at rest");

  down();
  assert.equal(page.refusing(), 1, "a finger past the edge, where Back goes nowhere");
  assert.ok([240, 300].every((x) => page.fire("touchmove", touch("touchmove", x)).defaultPrevented), "sideways, it is kept from the browser");
  page.fire("touchend", touch("touchend", 300));
  assert.equal(page.refusing(), 0, "lifted");

  for (const [what, x, y] of [["a scroll", 202, 440], ["leftward", 150, 400]]) {
    down();
    assert.equal(page.fire("touchmove", touch("touchmove", x, y)).defaultPrevented, false, `${what}: the page's`);
    assert.equal(page.refusing(), 0, `${what}: let go of at once`);
    page.fire("touchend", touch("touchend", x, y));
  }
  down();
  page.fire("touchmove", touch("touchmove", 240));
  page.fire("touchmove", touch("touchmove", 242, 600));
  assert.equal(page.refusing(), 0, "a scroll begun askew");
  page.fire("touchend", touch("touchend", 242, 600));

  down();
  page.fire("touchcancel", touch("touchcancel", 200));
  assert.equal(page.refusing(), 0, "cancelled");
  down();
  page.fire("touchstart", touch("touchstart", 220, 400, { id: 2, fingers: 2 }));
  assert.equal(page.refusing(), 0, "a second finger");
  page.fire("touchend", touch("touchend", 220, 400, { id: 2 }));
  down();
  page.fire("touchend", touch("touchend", 90, 400, { id: 9, fingers: 2 }));
  assert.equal(page.refusing(), 1, "another finger's lift is not its own");

  // Its lift never heard, the next touch lets go of it: here one from the edge, the swipe's own.
  down(10);
  assert.equal(page.refusing(), 1);
  page.fire("touchend", touch("touchend", 10));
  assert.equal(page.refusing(), 0, "the edge's, lifted");
  down();
  can = true;
  down();
  assert.equal(page.refusing(), 0, "where Back goes somewhere, a touch past the edge is the page's");
  can = false;
  down();
  off();
  assert.deepEqual(page.on, [], "undone with a finger down, it listens to nothing");
});

test("an agent's page in a frame: the document listens for one that may refuse a move, until it is let go of", () => {
  const page = target();
  assert.equal(T.frameMoves(page, "<p>Words</p>"), undefined);
  assert.deepEqual(page.on, []);
  for (const html of ['<script>box.addEventListener("touchmove", go, { passive: false })</script>', "<script>box.ontouchmove = go</script>", "<script>pill.ui.kanban(b)</script>"]) {
    const moves = T.frameMoves(page, html);
    assert.equal(page.refusing(), 1, html);
    assert.equal(page.fire("touchmove", touch("touchmove", 10)).defaultPrevented, false, "it refuses nothing itself");
    moves.stop();
    assert.deepEqual(page.on, []);
  }
  // Each place that hands a page to such a frame holds it so, and lets go of it wherever it lets go of the frame.
  const view = src("viz/HtmlView.tsx"), card = src("chat/InAppCard.tsx"), sandbox = src("sidebar-pages/sandbox.ts");
  for (const [what, text] of Object.entries({ view, card })) assert.equal(text.match(/^ +moves\?\.stop\(\);$/gm)?.length, text.match(/^ +unhand\?\.\(\);$/gm)?.length, `${what}: with its page`);
  for (const text of [view, card, sandbox]) assert.equal(text.match(/moves = frameMoves\(/g)?.length, 1);
});

test("swipe back on iOS: listened for from the start, as ever, so no first move is lost to a scroll", () => {
  const page = swipePage(IPHONE);
  const off = SB.installSwipeBack({ doc: page, back: () => true, can: () => true });
  assert.equal(page.refusing(), 1);
  page.fire("touchstart", touch("touchstart", 10));
  page.fire("touchend", touch("touchend", 10));
  assert.equal(page.refusing(), 1, "the one, kept");
  off();
  assert.deepEqual(page.on, []);
});

/** Runs `fn` with these globals in place of the page's, then puts back what was there. */
async function withGlobals(over, fn) {
  const was = Object.keys(over).map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
  for (const [k, value] of Object.entries(over)) Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  try {
    return await fn();
  } finally {
    for (const [k, d] of was) d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k];
  }
}

test("a sweep down the list: nothing listened for at rest, held or under a mouse; only while a finger sweeps", async () => {
  const win = target({ getSelection: () => null });
  const row = { dataset: { sweep: "threads", sw: "open", rowId: "a" }, isConnected: true, contains: () => false, getBoundingClientRect: () => ({ top: 0, left: 0, width: 300, height: 40, right: 300, bottom: 40 }) };
  const button = { closest: () => row, releasePointerCapture() {} };
  const page = target({ documentElement: { dataset: {} }, activeElement: null, querySelectorAll: () => [], elementFromPoint: () => ({ closest: () => row }) });
  await withGlobals({ document: page, window: win, HTMLElement: class {}, innerWidth: 390, getSelection: () => null, requestAnimationFrame: () => 1, cancelAnimationFrame() {} }, async () => {
    const { createSweep, TICK_HOLD_MS } = await load("shell/sweep", {
      "solid-js": `import { createMemo, createSignal, onCleanup, untrack } from "${solidUrl}";`,
      "./swipe": "const closeSwiped = () => {}, edgeStep = () => 0, within = () => true;",
      "./window": "const scrollerAbove = () => null;",
    });
    const settled = [];
    const [sweep, dispose] = createRoot((d) => [createSweep({ key: "threads", order: () => ["a", "b"], settle: (ids) => settled.push(...ids), one: (id) => settled.push(id) }), d]);
    const at = (over) => ({ target: button, isPrimary: true, pointerId: 7, pointerType: "touch", button: 0, buttons: 1, clientX: 20, clientY: 20, ...over });
    assert.equal(page.refusing(), 0, "at rest");

    sweep.startTick("a", at());
    assert.equal(page.refusing(), 0, "a finger on Settle, a tap as yet");
    await new Promise((r) => setTimeout(r, TICK_HOLD_MS + 40));
    assert.equal(sweep.active(), true);
    assert.equal(page.refusing(), 1, "sweeping");
    assert.equal(page.fire("touchmove", touch("touchmove", 20)).defaultPrevented, true, "the list holds still under it");
    win.fire("pointerup", at());
    assert.deepEqual([settled, page.refusing()], [["a"], 0], "let go");

    for (const [what, end] of [
      ["cancelled", () => win.fire("pointercancel", at())],
      ["Escape", () => win.fire("keydown", { key: "Escape", preventDefault() {}, stopPropagation() {} })],
      ["a second finger", () => win.fire("pointerdown", at({ pointerId: 8 }))],
      ["the window left", () => win.fire("blur", {})],
    ]) {
      sweep.startTick("a", at());
      win.fire("pointermove", at({ clientY: 40 }));
      assert.equal(page.refusing(), 1, `${what}: drawn down, it sweeps at once`);
      end();
      assert.equal(page.refusing(), 0, what);
    }

    row.dataset.sw = "";
    sweep.startTick("a", at({ pointerType: "mouse" }));
    win.fire("pointermove", at({ pointerType: "mouse", clientY: 40 }));
    assert.equal(sweep.active(), true);
    assert.equal(page.refusing(), 0, "a mouse has no touch to hold");
    win.fire("pointerup", at({ pointerType: "mouse" }));

    row.dataset.sw = "open";
    sweep.startTick("a", at());
    win.fire("pointermove", at({ clientY: 40 }));
    dispose();
    flush();
    assert.equal(page.refusing(), 0, "the list gone mid-sweep");
    // A release takes the click after it for 450 ms, then lets go of `window`: not once this page is gone.
    await new Promise((r) => setTimeout(r, 500));
  });
  // What makes a listener this late soon enough on every engine: the browser never pans from Settle.
  assert.match(src("design/settle-touch.css"), /\.bd \.ra \.stl\{touch-action:none\}/);
});

test("a sweep down the Inbox: the document listens only while a finger is on a tick, and refuses only once it sweeps", async () => {
  const win = target({ getSelection: () => null });
  const page = target({ documentElement: { dataset: {} }, querySelectorAll: () => [] });
  await withGlobals({ document: page, window: win, innerWidth: 390, innerHeight: 844, getSelection: () => null, requestAnimationFrame: () => 1, cancelAnimationFrame() {} }, async () => {
    const [{ createInboxSweep }, { TICK_HOLD_MS }] = await loadMany(["asks/inboxSweep", "shell/sweep"], {
      "solid-js": `import { createEffect, createMemo, createSignal, onCleanup, untrack } from "${solidUrl}";`,
      "../platform/haptics": "const hapticTick = () => {};",
      "../shell/swipe": "const edgeStep = () => 0;",
      "./swipe": "const closeSwiped = () => {}, edgeStep = () => 0, within = () => true;",
      "../shell/window": "const scrollerOf = () => null;",
      "./window": "const scrollerAbove = () => null;",
      "./focusQueue": "const clickStart = () => 0, pressCounts = () => true;",
    });
    const box = (top) => ({ top, bottom: top + 40, left: 0, right: 390, width: 390, height: 40 });
    const rows = ["a", "b", "c"].map((id, i) => ({ dataset: { askId: id }, getBoundingClientRect: () => box(i * 40) }));
    const list = { closest: () => null, querySelectorAll: () => rows, getBoundingClientRect: () => ({ ...box(0), bottom: 120, height: 120 }) };
    const approved = [];
    const [sweep, dispose] = createRoot((d) => [createInboxSweep({ list: () => list, all: () => [], tickable: () => true, risky: () => false, says: () => [], approve: (keys) => approved.push(keys.length) }), d]);
    const at = (over) => ({ target: {}, isPrimary: true, pointerId: 7, pointerType: "touch", button: 0, buttons: 1, clientX: 370, clientY: 20, preventDefault() {}, stopPropagation() {}, ...over });
    // The first row's own key, as the list says it.
    const { askKey } = await load("asks/sweepApprove");
    const key = askKey("a");
    const moved = () => page.fire("touchmove", touch("touchmove", 370)).defaultPrevented;
    const held = () => new Promise((r) => setTimeout(r, TICK_HOLD_MS + 40));
    assert.equal(page.refusing(), 0, "at rest");

    sweep.down(key, at());
    assert.deepEqual([page.refusing(), moved()], [1, false], "a finger on a tick: heard, and free to scroll");
    win.fire("pointermove", at({ clientY: 40 }));
    assert.equal(page.refusing(), 0, "moved before its hold, it scrolls");

    sweep.down(key, at());
    win.fire("pointerup", at());
    assert.equal(page.refusing(), 0, "a tap");

    sweep.down(key, at());
    await held();
    assert.deepEqual([page.refusing(), moved()], [1, true], "held, the list stays still under it");
    win.fire("pointermove", at({ clientY: 100 }));
    win.fire("pointerup", at({ clientY: 100 }));
    assert.deepEqual([approved, page.refusing()], [[3], 0], "let go");

    for (const [what, end] of [
      ["cancelled", () => win.fire("pointercancel", at())],
      ["Escape", () => win.fire("keydown", { key: "Escape", preventDefault() {}, stopPropagation() {} })],
      ["a second finger", () => win.fire("pointerdown", at({ pointerId: 8 }))],
      ["the window left", () => win.fire("blur", {})],
    ]) {
      sweep.down(key, at());
      await held();
      assert.equal(page.refusing(), 1, what);
      end();
      assert.equal(page.refusing(), 0, what);
    }

    sweep.down(key, at({ pointerType: "mouse" }));
    assert.equal(page.refusing(), 0, "a mouse has no touch to hold");
    win.fire("pointerup", at({ pointerType: "mouse" }));

    sweep.down(key, at());
    dispose();
    flush();
    assert.equal(page.refusing(), 0, "the list gone under the finger");
    // A release takes the click after it for a while, then lets go of `window`: not once this page is gone.
    await new Promise((r) => setTimeout(r, 500));
  });
});

test("a file pulled away: its moves are listened for from the start on every engine, on the document, until it closes", async () => {
  const P = await load("kit/pullAway");
  class El {}
  const root = Object.assign(new El(), target(), { scrollTop: 0, matches: () => false });
  root.contains = (n) => n === root;
  const page = target();
  const ev = (type, y) => ({ type, target: root, cancelable: true, timeStamp: 0, preventDefault() {}, composedPath: () => [root], touches: y === undefined ? [] : [{ identifier: 1, clientX: 100, clientY: y }] });
  for (const userAgent of [CHROME, HEADLESS, IPHONE]) {
    await withGlobals({ Element: El, document: page, getSelection: () => null, navigator: { userAgent }, window: { matchMedia: () => ({ matches: false }), innerHeight: 800, innerWidth: 390 } }, () => {
      const stop = P.pullAway(root, { held: () => null, leave: () => true });
      // One added as the finger lands comes too late on a busy page, and a pull begins only on a move it can refuse.
      // On the document, never the file: a layer as large as the window over it (the toasts' host was one) has Chromium pass a file's own by.
      assert.equal(page.refusing(), 1, "before any finger");
      assert.equal(root.refusing(), 0, "the file has none of its own");
      root.fire("touchstart", ev("touchstart", 100));
      page.fire("touchmove", ev("touchmove", 60));
      root.fire("touchend", ev("touchend"));
      assert.equal(page.refusing(), 1, "the one, kept");
      // A finger that came down off the file: heard, and left to scroll what it is on.
      let refused = 0;
      page.fire("touchmove", { ...ev("touchmove", 300), preventDefault: () => refused++ });
      assert.equal(refused, 0, "never refused");
      stop();
      assert.deepEqual([root.on, page.on], [[], []], "closed, it listens to nothing, on the file or the document");
      stop();
      assert.deepEqual(page.on, [], "stopped twice, the same");
    });
  }
});

// ------------------------------------------------------------------ 3. the frame's observers

test("the frame is watched only for what is on screen, and never measured as it changes", () => {
  const pill = src("shell/SessionChromePill.tsx");
  assert.match(pill, /createEffect\(\s*\(\) => \(on\(\) \? frameEl\(\) : null\),\s*\(el\) => \{\s*if \(!el\) return;\s*const mo = new MutationObserver/, "the live sessions' pill: none in a header, nothing observed");
  assert.match(pill, /return \(\) => \{\s*mo\.disconnect\(\);\s*ro\?\.disconnect\(\);\s*\};/);
  const mini = src("shell/MiniActivityPill.tsx");
  assert.match(mini, /createEffect\(shown, \(on\) => \{\s*if \(on\) return;\s*ro\?\.disconnect\(\);\s*mo\?\.disconnect\(\);\s*watched\.clear\(\);\s*desks = new WeakSet<Element>\(\);/, "put away, it lets go, and finds them anew as it shows");
  const sync = src("shell/InitialSync.tsx");
  assert.match(sync, /new MutationObserver\(\(records\) => void \(records\.every\(inTerminal\) \|\| \(\(stirred = true\), soon\(\)\)\)\)/, "headers looked for on the frame, once");
  assert.match(sync, /if \(stirred\) watch\(\);\s*stirred = false;\s*measure\(\);/);
});

test("an icon that changes with no hand in it is looked at only while one may still turn back", async () => {
  let clock = 100_000;
  let told;
  let looked = 0;
  await withGlobals({ Element: class {}, MutationObserver: class { constructor(f) { told = f; } observe() {} disconnect() {} }, performance: { now: () => clock } }, async () => {
    const M = await load("kit/motion");
    const stop = M.startMotion({ documentElement: { dataset: {} }, addEventListener() {}, removeEventListener() {} });
    told([{ attributeName: "href", target: { localName: "use", closest: () => (looked++, null) } }]);
    assert.equal(looked, 0, "no control has turned to a tick");
    stop();
  });
});
