// Wave S3b: every client holds a bounded working set (`workingSet: true`, phone and desktop alike) and reads the rest on
// demand. `paging.ts` is the pure half: each list's pages (first page once per line, 50 rows a page, one request at a
// time, nothing before the line is *ready*, a page the copy could not take or a failed read asked again at the next
// ready edge, every list read again on a new line), single rows asked for by id in batches (8 threads, 200 items an ask;
// an id the hub left out never asked again on the line, one given back but not taken asked again at the next ready edge
// a few times at most), a deep link's fallbacks, and the "Load more" words. The screens' wiring is read from their sources.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

// `usePage` runs in effects: Node resolves solid-js to its server build, which runs none, so the browser's is used.
const solidUrl = pathToFileURL(join(dirname(createRequire(import.meta.url).resolve("solid-js/package.json")), "dist/solid.js")).href;
const { createRoot, flush } = await import(solidUrl);

const P = await load("paging");
const R = await load("asks/rowAnswer");
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));

const tick = () => new Promise((r) => setTimeout(r, 0));

/** A wire whose pages are answered by hand: each ask waits in `asks` until `resolve` (or `reject`) settles it. */
function fakeWire(opts = {}) {
  const w = {
    on: opts.active ?? true,
    isReady: opts.ready ?? true,
    line: 1,
    asks: [],
    laters: [],
    active: () => w.on,
    ready: () => w.isReady,
    epoch: () => w.line,
    page: (kind, query) =>
      new Promise((resolve, reject) => {
        w.asks.push({ kind, query, resolve, reject });
      }),
    later: (fn, ms) => w.laters.push({ fn, ms }),
  };
  return w;
}
/** `sync.ts` as the app has it, over a stand-in engine whose line is ready and whose copy is a working set. */
async function syncOver(pill, onLineOpen = () => {}) {
  const status = { line: "open", caughtUp: true, workingSetActive: true, sync: { phase: "ready" } };
  const had = globalThis.Worker;
  globalThis.Worker = class {};
  globalThis.__pagingPill = { start: async () => ({ status, onLineOpen, onStatus() {}, onCaughtUp() {}, watchOtherItemCounts() {}, until: (ok) => (ok(status) ? Promise.resolve() : new Promise(() => {})), ...pill }) };
  try {
    const sync = await load("sync", {
      "@pill/sync": "const Pill = globalThis.__pagingPill;",
      "solid-js": `import {${source("sync.ts").match(/import\s*\{([^}]*)\}\s*from\s*"solid-js";/)[1]}} from "${solidUrl}";`,
    });
    await sync.start("wss://hub.test", "token", null);
    return sync;
  } finally {
    globalThis.Worker = had;
    delete globalThis.__pagingPill;
  }
}
const rowsOf = (kind, n, from = 0) => Array.from({ length: n }, (_, i) => ({ kind, row: { id: `${kind}_${from + i}` } }));
const pageOf = (kind, n, { from = 0, total = 120, cursor = "c1", held = true, extra = 0 } = {}) => ({
  rev: 9,
  rows: [...rowsOf(kind, n, from), ...rowsOf("seen", extra)],
  total,
  hasMore: cursor !== null,
  nextCursor: cursor,
  held,
});

test("every client starts a working set; reads wait for the engine's own ready edge, never the page's quieted status", () => {
  const sync = source("sync.ts");
  const start = sync.slice(sync.indexOf("export async function start("), sync.indexOf("export function rawReady("));
  assert.match(start, /Pill\.start\(\{[^}]*workingSet: true/, "workingSet: true, unconditionally");
  assert.doesNotMatch(start, /phone\(\)\s*\?\s*\{\s*workingSet/, "never only on a phone");
  // 5a402f0's write lanes stay beside it.
  assert.match(start, /resetWriteLanes\(\);\s*const fresh = sessionWatch\(\);/);
  assert.match(start, /if \(fresh\(s\)\) resetWriteLanes\(fresh\.wentBack\(\)\);/);
  assert.match(start, /watchReady\(pill\);/);
  assert.match(start, /setLineReady\(false\);/, "a new engine's line is not ready yet");
  assert.match(start, /onLineOpen\(\(\) => \{\s*lines\+\+;\s*openedAt = Date\.now\(\);\s*setLink\(\(n\) => n \+ 1\);\s*paging\.relink\(\);/);
  // The pages' epoch is a plain count beside `link`, read with no reactive scope (no Solid at import).
  assert.match(sync, /const epochNow = \(\) => lines;/);
  // Ready is the engine's `sync.phase` (welcomed, no catch-up going, caught up), read off `pill.status` and its `until`.
  assert.match(sync, /export function rawReady\(s: Status \| null \| undefined\): boolean \{\s*return s\?\.sync\?\.phase === "ready" && s\.workingSetActive === true;/);
  assert.match(sync, /await p\.until\(rawReady\);[\s\S]*?paging\.ready\(\);\s*hydrator\.ready\(\);\s*await p\.until\(\(s\) => !rawReady\(s\)\);/);
  assert.match(sync, /const readyNow = \(\) => !!pill && rawReady\(pill\.status\);/);
  assert.doesNotMatch(sync, /untrack\(status\)\?\.caughtUp/, "never the quieted caughtUp");
});

test("a page asks 50 rows at most, never 200, and keys a list by what it asks (never its cursor or limit)", () => {
  assert.equal(P.PAGE_LIMIT, 50);
  assert.equal(P.FETCH_CHUNK, 200);
  assert.equal(P.THREADS_CHUNK, 8, "threads by id: what the hub answers in order");
  assert.equal(P.pageKey("threads", { project: "prj_a", bucket: "settled" }), P.pageKey("threads", { bucket: "settled", project: "prj_a", after: "x", limit: 9 }));
  assert.notEqual(P.pageKey("threads", { project: "prj_a", bucket: "settled" }), P.pageKey("threads", { project: "prj_a", bucket: "listed" }));
  assert.notEqual(P.pageKey("threads", { project: "prj_a" }), P.pageKey("items", { project: "prj_a" }));
  assert.equal(P.pageKey("items", {}), P.pageKey("items", { homeOnly: false, project: undefined }));

  const w = fakeWire();
  const paging = P.createPaging(w);
  void paging.ensure("threads", { project: "prj_a", bucket: "settled" });
  assert.equal(w.asks.length, 1);
  assert.deepEqual(w.asks[0].query, { project: "prj_a", bucket: "settled", limit: 50 }, "the first page: no cursor, 50 rows");
});

test("nothing is read before the line is ready (caught up at line open, phase not ready): the ready edge reads it", async () => {
  // A reconnect: the old line's caughtUp still reads true, but the engine's phase is not ready (no welcome yet).
  const w = fakeWire({ ready: false });
  const paging = P.createPaging(w);
  const q = { project: "prj_a", bucket: "listed" };
  paging.subscribe("threads", q, () => {});
  void paging.ensure("threads", q);
  void paging.more("threads", { project: "prj_b" });
  assert.equal(w.asks.length, 0, "no page mid-catch-up: no 64 KiB read thrown away");
  assert.equal(paging.state("threads", q).started, false, "no Load more flash: nothing started");
  w.isReady = true;
  paging.ready();
  assert.equal(w.asks.length, 1, "the list a screen shows is read at the ready edge");
  assert.deepEqual(w.asks[0].query, { project: "prj_a", bucket: "listed", limit: 50 });
  paging.ready();
  assert.equal(w.asks.length, 1, "one request at a time");
});

test("the cursor advances page by page; only the list's own rows are counted; hasMore and total come from the hub", async () => {
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { project: "prj_a", bucket: "listed" };
  const seen = [];
  paging.subscribe("threads", q, (s) => seen.push(s));
  void paging.ensure("threads", q);
  assert.equal(paging.state("threads", q).loading, true);
  w.asks[0].resolve(pageOf("thread", 50, { extra: 50, total: 120, cursor: "c1" }));
  await tick();
  let s = paging.state("threads", q);
  assert.deepEqual([s.loading, s.started, s.hasMore, s.total, s.nextCursor, s.loaded, s.stale], [false, true, true, 120, "c1", 50, false], "seen rows are not counted");
  assert.deepEqual(s.ids, rowsOf("thread", 50).map((r) => r.row.id), "the page's own rows by id, never its seen rows");
  assert.deepEqual(P.IDLE.ids, [], "nothing read yet");
  assert.equal(P.loadMoreLabel(s), "Load more · 70");
  assert.equal(P.loadMoreLabel(s, 0, false), "Load more", "no count where the bucket is not the screen's list");
  assert.equal(P.offersMore(true, s), true);
  assert.equal(P.offersMore(false, s), false, "nothing offered on a copy that holds every row");

  void paging.more("threads", q);
  assert.deepEqual(w.asks[1].query, { project: "prj_a", bucket: "listed", limit: 50, after: "c1" });
  w.asks[1].resolve(pageOf("thread", 50, { from: 50, total: 120, cursor: "c2" }));
  await tick();
  void paging.more("threads", q);
  assert.equal(w.asks[2].query.after, "c2");
  w.asks[2].resolve(pageOf("thread", 20, { from: 100, total: 120, cursor: null }));
  await tick();
  s = paging.state("threads", q);
  assert.deepEqual([s.hasMore, s.loaded, s.nextCursor], [false, 120, null]);
  assert.equal(s.ids.length, 120, "every page's ids, in the order read");
  assert.equal(s.ids[119], "thread_119");
  assert.equal(P.offersMore(true, s), false);
  assert.equal(P.loadMoreLabel(s), "Load more");
  void paging.more("threads", q);
  assert.equal(w.asks.length, 3, "nothing more is asked once the hub has none");
  assert.ok(seen.length >= 6, "each change is heard");
});

test("a working set holds some rows before any page: the count says what a press adds, and a press reads past them", async () => {
  // The Inbox holds the newest 100 notices of 134: page 1 (50) and page 2 (100) hold nothing new.
  const s = { ...P.IDLE, started: true, hasMore: true, total: 134, loaded: 50, nextCursor: "c1" };
  assert.equal(P.loadMoreLabel(s), "Load more · 84", "without held: the pages' own count");
  assert.equal(P.loadMoreLabel(s, 100), "Load more · 34", "with held: what a press can add");
  assert.equal(P.offersMore(true, s, 100), true);
  assert.equal(P.offersMore(true, s, 134), false, "the device holds every row: nothing to load");
  assert.equal(P.offersMore(true, { ...s, stale: true }, 134), false, "a stale page of a list held whole flashes nothing");
  assert.equal(P.offersMore(true, { ...s, stale: true, hasMore: false }, 100), true, "a page the copy could not take still waits");
  assert.equal(P.offersMore(true, { ...s, hasMore: false, error: "offline" }, 0), true, "a failed read: a press asks again");
  assert.equal(P.offersMore(true, { ...s, loading: true }, 0), true, "still offered while a page is read: the focus stays on it");
  assert.equal(P.offersMore(true, { ...s, loading: true }, 134), false, "but never once the device holds every row");
  assert.equal(P.offersMore(true, { ...P.IDLE, loading: true }, 0), false, "nor before the first page was asked");
  assert.equal(P.loadMoreLabel({ total: 134, loaded: 134 }, 100), "Load more");

  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { project: "prj_a" };
  void paging.ensure("notices", q);
  w.asks[0].resolve(pageOf("notice", 50, { total: 134, cursor: "c1" }));
  await tick();
  void paging.more("notices", q, { atLeast: 101 });
  assert.equal(w.asks[1].query.after, "c1");
  w.asks[1].resolve(pageOf("notice", 50, { from: 50, total: 134, cursor: "c2" }));
  await tick();
  assert.equal(w.asks.length, 3, "read on past the rows already shown");
  assert.equal(w.asks[2].query.after, "c2");
  w.asks[2].resolve(pageOf("notice", 34, { from: 100, total: 134, cursor: null }));
  await tick();
  assert.equal(paging.state("notices", q).loaded, 134);
  assert.equal(w.asks.length, 3);
  // An ordinary press reads one page.
  const w2 = fakeWire();
  const p2 = P.createPaging(w2);
  void p2.ensure("items", q);
  w2.asks[0].resolve(pageOf("item", 50, { total: 500, cursor: "c1" }));
  await tick();
  void p2.more("items", q, { atLeast: 51 });
  w2.asks[1].resolve(pageOf("item", 50, { from: 50, total: 500, cursor: "c2" }));
  await tick();
  assert.equal(w2.asks.length, 2, "one page a press");
  // The chase is bounded.
  const w3 = fakeWire();
  const p3 = P.createPaging(w3);
  void p3.more("items", q, { atLeast: 100000 });
  for (let i = 0; i < 20; i++) {
    const a = w3.asks[w3.asks.length - 1];
    a.resolve(pageOf("item", 50, { from: i * 50, total: 999999, cursor: `c${i + 1}` }));
    await tick();
  }
  assert.equal(w3.asks.length, 1 + P.CHASE_PAGES, `at most ${P.CHASE_PAGES} pages past the first a press`);
});

test("usePage's press reads past what its screen shows, or past fewer (`past`) while the count and the button keep to all it shows", async () => {
  // The hub's 500 tasks of a project, 50 a page. The device shows `held` of them; the first `pages` are read on their own.
  const asks = [];
  const sync = await syncOver({
    itemsPage: async (q) => {
      asks.push(q);
      const from = Number(q.after ?? 0);
      return { ...pageOf("item", 50, { from, total: 500 }), hasMore: from + 50 < 500, nextCursor: String(from + 50) };
    },
  });
  const settle = async () => {
    for (let n = 0; n < 5; n++) {
      flush();
      await tick();
    }
  };
  /** A list of its own (`outcome`) on screen, its four pages in; what a press then reads. */
  const pressed = async (outcome, opts) => {
    let page;
    const dispose = createRoot((d) => {
      page = sync.usePage("items", () => ({ project: "prj_a", outcome }), { pages: 4, ...opts });
      return d;
    });
    await settle();
    assert.equal(asks.length, 4, "the premise: four pages on their own");
    const [label, offered] = [page.label(), page.hasMore()];
    page.more();
    await settle();
    dispose();
    return { label, offered, read: asks.splice(0).slice(4).map((q) => Number(q.after)) };
  };
  assert.deepEqual(await pressed("out_a", { held: () => 400 }), { label: "Load more · 100", offered: true, read: [200, 250, 300, 350, 400] }, "past the 400 shown");
  assert.deepEqual(await pressed("out_b", { held: () => 400, past: () => 200 }), { label: "Load more · 100", offered: true, read: [200] }, "one page; the count is of the 400 all the same");
  assert.deepEqual(await pressed("out_c", { held: () => 400, past: () => 260 }), { label: "Load more · 100", offered: true, read: [200, 250] });
  assert.deepEqual(await pressed("out_d", {}), { label: "Load more · 300", offered: true, read: [200] }, "none said: a page a press");
  const whole = await pressed("out_e", { held: () => 500, past: () => 200 });
  assert.deepEqual([whole.label, whole.offered], ["Load more", false], "gone once every one is shown, however few a press reads past");
});

/**
 * The project's page's two lists, as `Project.tsx` asks them, over the real `sync.ts`, `paging.ts` and `readPast.ts`: the
 * hub's `hub` tasks in its order (`outcome` null: Other's), the device holding `held` before any page. `drop`: the line
 * cut and open again, the tasks held still held.
 */
async function projectPages({ hub, held = [], newer = true }) {
  const copy = new Set(held);
  const reads = [];
  let open;
  const sync = await syncOver(
    {
      itemsPage: async (q) => {
        const list = q.noOutcome ? hub.filter((i) => !i.outcome) : hub;
        const from = Number(q.after ?? 0);
        const rows = list.slice(from, from + q.limit);
        const next = from + rows.length;
        reads.push([q.noOutcome ? "other" : "project", from]);
        for (const i of rows) copy.add(i.id);
        return { rev: 9, rows: rows.map((row) => ({ kind: "item", row })), total: list.length, hasMore: next < list.length, nextCursor: next < list.length ? String(next) : null, held: true };
      },
    },
    (fn) => (open = fn),
  );
  const solid = { "solid-js": `import { createMemo } from "${solidUrl}";` };
  const { useReadPast } = await load("project/readPast", solid);
  const settle = async () => {
    for (let n = 0; n < 12; n++) {
      flush();
      await tick();
    }
  };
  let own, past;
  const dispose = createRoot((d) => {
    own = sync.usePage("items", () => ({ project: "prj_a" }), { pages: 4, held: () => copy.size, past: () => past() });
    const others = sync.usePage("items", () => (newer ? { project: "prj_a", noOutcome: true } : null), { pages: 4 });
    past = useReadPast(() => "prj_a", () => [...copy], () => own.state().ids, () => others.state().ids);
    return d;
  });
  await settle();
  return {
    copy,
    past: () => past(),
    button: () => [own.label(), own.hasMore()],
    /** A press: how many of the project's pages it read, and how many tasks it added. */
    async press() {
      const [asked, had] = [reads.length, copy.size];
      own.more();
      await settle();
      assert.ok(reads.slice(asked).every(([list]) => list === "project"), "the project's own pages alone");
      return [reads.length - asked, copy.size - had];
    },
    /** The lists read again as the new line has them. */
    async drop() {
      const asked = reads.length;
      open();
      await settle();
      return reads.slice(asked);
    },
    dispose,
  };
}
const owing = (n, outcome, name) => Array.from({ length: n }, (_, i) => ({ id: `itm_${name}${i}`, outcome }));

test("a project's Load more after a reconnect reads on past its own tasks held once, never as far as Other's behind them", async () => {
  const at = await projectPages({ hub: [...owing(1_000, "out_a", "a"), ...owing(260, null, "l")] });
  assert.deepEqual([at.copy.size, at.past()], [400, 200], "the premise: four pages of each");
  assert.deepEqual(await at.press(), [1, 50]);
  assert.deepEqual([at.button(), at.past()], [["Load more · 810", true], 250]);

  assert.deepEqual(await at.drop(), [["project", 0], ["other", 0]], "nothing grew: the first page of each alone");
  assert.deepEqual([at.button(), at.past()], [["Load more · 810", true], 250], "the button and what a press reads past, as before it");
  // The list starts again at its first page: pages 2 to 5 are held already, and the sixth is new. Other's 200 counted
  // too, it would read four more.
  assert.deepEqual(await at.press(), [5, 50]);
  assert.deepEqual(await at.press(), [1, 50], "and a page a press from there");
  assert.deepEqual(await at.press(), [1, 50]);

  // Again, before anything is pressed and twice over: what the lines before gave is not forgotten.
  await at.drop();
  await at.drop();
  assert.equal(at.past(), 400);
  assert.deepEqual(await at.press(), [8, 50]);
  assert.deepEqual(await at.press(), [1, 50]);
  at.dispose();
});

test("after a reconnect a press still reads past the tasks held before any page; on an older hub, past every one held", async () => {
  // 260 of an outcome's 500 held before any page: past those, on either line.
  const own = owing(500, "out_a", "a");
  const mixed = await projectPages({ hub: [...own, ...owing(260, null, "l")], held: own.slice(0, 260).map((i) => i.id) });
  assert.equal(mixed.past(), 260);
  assert.deepEqual(await mixed.press(), [2, 40]);
  await mixed.drop();
  assert.equal(mixed.past(), 300, "the project's own, whichever way they came");
  assert.deepEqual(await mixed.press(), [6, 50]);
  mixed.dispose();

  // Loose tasks alone: the project's pages gave them as Other's did, so they are its own on the next line too.
  const loose = await projectPages({ hub: owing(400, null, "l") });
  assert.deepEqual([loose.copy.size, loose.past()], [200, 200]);
  await loose.drop();
  assert.equal(loose.past(), 200);
  assert.deepEqual(await loose.press(), [4, 50]);
  loose.dispose();

  const older = await projectPages({ hub: [...own, ...owing(260, null, "l")], held: own.slice(0, 210).map((i) => i.id), newer: false });
  assert.deepEqual([older.past(), older.copy.size], [210, 210]);
  await older.drop();
  assert.deepEqual([older.past(), older.copy.size], [210, 210]);
  older.dispose();
});

test("one request at a time per list: screens and presses asking the same list at once send one", async () => {
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { project: "prj_a" };
  const a = paging.ensure("items", q);
  const b = paging.ensure("items", { project: "prj_a" });
  const c = paging.more("items", q);
  assert.equal(w.asks.length, 1, "deduplicated in flight");
  assert.equal(a, b);
  assert.equal(a, c);
  w.asks[0].resolve(pageOf("item", 50, { cursor: null, total: 50 }));
  await a;
  void paging.ensure("items", q);
  assert.equal(w.asks.length, 1, "idempotent per line");
});

test("ensure drains `pages` on its own while the hub has more, even when another screen read page 1 first", async () => {
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { project: "prj_a" };
  // The routine editor reads page 1 of the project's items, then the Project page asks for 4.
  void paging.ensure("items", q);
  w.asks[0].resolve(pageOf("item", 50, { total: 500, cursor: "c1" }));
  await tick();
  void paging.ensure("items", q, { pages: 4 });
  for (let i = 1; i < 4; i++) {
    assert.equal(w.asks.length, i + 1, `page ${i + 1} asked`);
    w.asks[i].resolve(pageOf("item", 50, { from: i * 50, total: 500, cursor: `c${i + 1}` }));
    await tick();
  }
  assert.equal(w.asks.length, 4, "four pages, no fifth on its own");
  assert.equal(paging.state("items", q).loaded, 200);
});

test("a page the copy could not take is not counted: asked again at the next ready edge, with a fresh budget each edge", async () => {
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { homeOnly: true, bucket: "settled" };
  paging.subscribe("threads", q, () => {});
  void paging.ensure("threads", q);
  // A `behind` came: the line is not ready when the answer lands.
  w.isReady = false;
  w.asks[0].resolve(pageOf("thread", 50, { held: false, cursor: "c1" }));
  await tick();
  let s = paging.state("threads", q);
  assert.equal(s.stale, true);
  assert.equal(s.loaded, 0, "not taken, not counted");
  assert.deepEqual(s.ids, [], "nor its ids: a screen waiting on its rows waits on");
  assert.equal(s.nextCursor, null, "the cursor stays");
  assert.equal(w.laters.length, 0, "not ready: nothing is asked until the edge");
  void paging.ensure("threads", q);
  assert.equal(w.asks.length, 1, "a screen drawn again never asks it again by itself");
  w.isReady = true;
  paging.ready();
  assert.equal(w.asks.length, 2, "asked again at the ready edge");
  assert.equal(w.asks[1].query.after, undefined, "the same page");
  w.asks[1].resolve(pageOf("thread", 50, { cursor: "c1" }));
  await tick();
  s = paging.state("threads", q);
  assert.deepEqual([s.stale, s.loaded, s.nextCursor], [false, 50, "c1"]);
});

test("a held === false page while the line is ready is retried a moment later, bounded between edges (never a storm)", async () => {
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { project: "prj_a" };
  paging.subscribe("notices", q, () => {});
  void paging.ensure("notices", q);
  for (let i = 0; i < 4; i++) {
    const ask = w.asks[w.asks.length - 1];
    ask.resolve(pageOf("notice", 10, { held: false }));
    await tick();
    const l = w.laters.shift();
    if (l) l.fn();
  }
  assert.equal(w.asks.length, 1 + P.HELD_RETRIES, `retried ${P.HELD_RETRIES} times, then left for the next edge`);
  // The next ready edge gives a fresh budget (the timers never spend the edge's).
  paging.ready();
  assert.equal(w.asks.length, 2 + P.HELD_RETRIES);
});

test("a failed read is never stuck: the next ready edge, or a press, or a re-toggle asks again", async () => {
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { project: "prj_a" };
  paging.subscribe("items", q, () => {});
  void paging.ensure("items", q);
  w.asks[0].reject(new Error("this connection's queue is full"));
  await tick();
  const s = paging.state("items", q);
  assert.equal(s.error, "this connection's queue is full");
  assert.equal(P.offersMore(true, s), true, "a press can ask again");
  void paging.ensure("items", q);
  assert.equal(w.asks.length, 1, "a screen drawn again does not hammer the hub");
  paging.ready();
  assert.equal(w.asks.length, 2, "asked again at the ready edge");
  w.asks[1].reject(new Error("offline"));
  await tick();
  void paging.more("items", q);
  assert.equal(w.asks.length, 3, "a press asks again");
});

test("a new line forgets every page: lists a screen still shows read their first page again once ready; others wait", async () => {
  const w = fakeWire();
  const paging = P.createPaging(w);
  const shown = { project: "prj_a", bucket: "agent" };
  const gone = { project: "prj_b", bucket: "agent" };
  const stop = paging.subscribe("threads", gone, () => {});
  paging.subscribe("threads", shown, () => {});
  void paging.ensure("threads", shown);
  void paging.ensure("threads", gone);
  w.asks[0].resolve(pageOf("thread", 50, { cursor: "c1" }));
  w.asks[1].resolve(pageOf("thread", 50, { cursor: "c9" }));
  await tick();
  stop();
  w.line = 2;
  w.isReady = false;
  assert.equal(paging.state("threads", shown).started, false, "a new line's state starts idle");
  paging.relink();
  assert.equal(w.asks.length, 2, "nothing at the line's open: it is not ready");
  w.isReady = true;
  paging.ready();
  assert.equal(w.asks.length, 3, "only the list still on screen");
  assert.deepEqual(w.asks[2].query, { project: "prj_a", bucket: "agent", limit: 50 }, "from its first page");
  // A page of the line that went, answered late, is dropped.
  const w2 = fakeWire();
  const p2 = P.createPaging(w2);
  void p2.ensure("items", {});
  w2.line = 2;
  w2.asks[0].resolve(pageOf("item", 50));
  await tick();
  assert.equal(p2.state("items", {}).loaded, 0);
});

test("a list a screen subscribes to, asked before the line is ready, loads at the ready edge and again on a new line (Outcome parts)", async () => {
  const w = fakeWire({ ready: false });
  const paging = P.createPaging(w);
  const part = { project: "prj_a", outcome: "out_part" };
  const stop = paging.subscribe("items", part, () => {});
  void paging.ensure("items", part);
  assert.equal(w.asks.length, 0, "nothing before ready");
  w.isReady = true;
  paging.ready();
  assert.equal(w.asks.length, 1, "the part's page at the ready edge");
  w.asks[0].resolve(pageOf("item", 10, { total: 10, cursor: null }));
  await tick();
  w.line = 2;
  w.isReady = false;
  paging.relink();
  w.isReady = true;
  paging.ready();
  assert.equal(w.asks.length, 2, "read again on the new line while subscribed");
  w.asks[1].resolve(pageOf("item", 10, { total: 10, cursor: null }));
  await tick();
  stop();
  w.line = 3;
  paging.relink();
  paging.ready();
  assert.equal(w.asks.length, 2, "unsubscribed (the outcome closed): not read again");
  // An unsubscribed ensure before ready waits too, but is never read by an edge.
  const w2 = fakeWire({ ready: false });
  const p2 = P.createPaging(w2);
  void p2.ensure("items", part);
  w2.isReady = true;
  p2.ready();
  assert.equal(w2.asks.length, 0, "a list nobody listens to is never read by an edge");
  assert.match(source("outcome/Outcome.tsx"), /const stop = paging\.subscribe\("items", q, \(\) => \{\}\);\s*void paging\.ensure\("items", q\);/);
});

test("on a copy that holds every row (an older hub) nothing is asked", async () => {
  const w = fakeWire({ active: false });
  const paging = P.createPaging(w);
  await paging.ensure("threads", { project: "prj_a", bucket: "settled" });
  await paging.more("threads", { project: "prj_a", bucket: "settled" });
  paging.ready();
  paging.relink();
  assert.equal(w.asks.length, 0);
  assert.equal(P.offersMore(false, paging.state("threads", { project: "prj_a", bucket: "settled" })), false);
});

/** An id the hub reads, made from a short name: its letters as hex, a ULID's shape (a fake id is never asked for). */
const ulidOf = (name) => `0${[...name].map((c) => c.charCodeAt(0).toString(16).toUpperCase().padStart(2, "0")).join("")}`.padEnd(26, "0");
const T = (name) => `thr_${ulidOf(name)}`;
const I = (name) => `itm_${ulidOf(name)}`;

/** A hydrator whose batch window is run by hand, and whose hub answers as `answer` says. */
function fakeHydrate(opts = {}) {
  const h = { on: opts.active ?? true, isReady: opts.ready ?? true, line: 1, fetched: [], due: [], held: new Set(), answer: opts.answer ?? ((kind, ids) => ids) };
  h.wire = {
    active: () => h.on,
    ready: () => h.isReady,
    epoch: () => h.line,
    fetch: (kind, ids) => {
      h.fetched.push({ kind, ids });
      try {
        return Promise.resolve(h.answer(kind, ids));
      } catch (e) {
        return Promise.reject(e);
      }
    },
    held: (kind, id) => h.held.has(`${kind}:${id}`),
    schedule: (fn, ms) => h.due.push({ fn, ms }),
  };
  h.flush = () => {
    const d = h.due.splice(0);
    for (const x of d) x.fn();
  };
  return h;
}

test("rows by id go 8 threads or 200 items an ask, in one micro-batch per kind", () => {
  const h = fakeHydrate();
  const hy = P.createHydrator(h.wire);
  for (let i = 0; i < 450; i++) hy.want("item", I(String(i)));
  for (let i = 0; i < 20; i++) hy.want("thread", T(String(i)));
  assert.equal(h.due.length, 1, "one batch window");
  assert.equal(h.due[0].ms, P.HYDRATE_DELAY_MS);
  h.flush();
  assert.deepEqual(h.fetched.filter((f) => f.kind === "item").map((f) => f.ids.length), [200, 200, 50], "items: 200 an ask");
  assert.deepEqual(h.fetched.filter((f) => f.kind === "thread").map((f) => f.ids.length), [8, 8, 4], "threads: 8 an ask, answered in order");
});

test("nothing is asked by id before the line is ready (caught up at line open): the ids wait for the ready edge", () => {
  const h = fakeHydrate({ ready: false });
  const hy = P.createHydrator(h.wire);
  assert.equal(hy.want("thread", T("1")), true, "wanted");
  assert.equal(h.due.length, 0, "no batch before ready");
  assert.equal(h.fetched.length, 0);
  h.isReady = true;
  hy.ready();
  h.flush();
  assert.deepEqual(h.fetched.map((f) => f.ids), [[T("1")]], "asked at the ready edge");
  h.on = false;
  assert.equal(hy.want("thread", T("2")), false, "an older hub: never");
  h.on = true;
  assert.equal(hy.want("thread", ""), false);
  assert.equal(hy.want("thread", null), false);
});

test("only an id the hub left out is gone for the line; one given back but not taken is asked again, a few times", async () => {
  // The hub gives thr_a back (the copy does not take it: it moved past the answer) and leaves thr_gone out.
  const h = fakeHydrate({ answer: (kind, ids) => ids.filter((id) => id !== T("gone")) });
  const hy = P.createHydrator(h.wire);
  hy.want("thread", T("a"));
  hy.want("thread", T("gone"));
  h.flush();
  await tick();
  assert.equal(hy.gone("thread", T("gone")), true, "left out of a whole answer: gone");
  assert.equal(hy.want("thread", T("gone")), false, "never asked again on the line");
  assert.equal(hy.gone("thread", T("a")), false, "given back: not gone");
  // Not taken: asked again at each ready edge, `ROW_RETRIES` times at most.
  for (let i = 0; i < 5; i++) {
    hy.ready();
    h.flush();
    await tick();
  }
  assert.equal(hy.tries("thread", T("a")), 1 + P.ROW_RETRIES, "bounded");
  assert.equal(h.fetched.filter((f) => f.ids.includes(T("gone"))).length, 1);
  // A failed ask is asked again at the next edge, never marked gone.
  const f = fakeHydrate({
    answer: () => {
      throw new Error("this connection's queue is full");
    },
  });
  const hf = P.createHydrator(f.wire);
  hf.want("item", I("1"));
  f.flush();
  await tick();
  assert.equal(hf.gone("item", I("1")), false);
  hf.ready();
  f.flush();
  assert.equal(f.fetched.length, 2, "asked again at the ready edge");
  // Given back and taken: done, never asked again (even at an edge).
  const t = fakeHydrate();
  const ht = P.createHydrator(t.wire);
  ht.want("item", I("t"));
  t.flush();
  // The copy takes it as the answer lands.
  t.held.add(`item:${I("t")}`);
  await tick();
  ht.ready();
  t.flush();
  assert.equal(t.fetched.length, 1, "taken: done");
  // A new line forgets every id.
  h.line = 2;
  assert.equal(hy.gone("thread", T("gone")), false);
  assert.equal(hy.want("thread", T("gone")), true, "a new line asks once more");
});

test("a failed ask by id on a ready line is asked again a moment later (one timer), cancelled when the line changes", async () => {
  assert.equal(P.ROW_RETRY_MS, 2000);
  let fail = true;
  const timers = [];
  const h = fakeHydrate({
    answer: (kind, ids) => {
      if (fail) throw new Error("this connection's queue is full");
      return ids;
    },
  });
  h.wire.later = (fn, ms) => {
    const t = { fn, ms, cancelled: false };
    timers.push(t);
    return () => (t.cancelled = true);
  };
  const hy = P.createHydrator(h.wire);
  hy.want("item", I("1"));
  hy.want("item", I("2"));
  h.flush();
  await tick();
  assert.equal(timers.length, 1, "one timer for the failed batch");
  assert.equal(timers[0].ms, P.ROW_RETRY_MS);
  fail = false;
  timers[0].fn();
  h.flush();
  await tick();
  assert.deepEqual(h.fetched.map((f) => f.ids), [[I("1"), I("2")], [I("1"), I("2")]], "asked again without waiting for a ready edge");
  // A failure, then a new line: the timer is cancelled.
  fail = true;
  hy.want("item", I("3"));
  h.flush();
  await tick();
  assert.equal(timers.length, 2);
  h.line = 2;
  hy.want("item", I("4"));
  assert.equal(timers[1].cancelled, true, "a new line cancels the retry");
});

test("an id the hub cannot read is never queued, asked or retried: a bad one never costs a good one its batch", async () => {
  const h = fakeHydrate();
  const hy = P.createHydrator(h.wire);
  for (const bad of ["thr_bad", "thr_sent_ref", "thr_ZZZZZZZZZZZZZZZZZZZZZZZZZZ", "thr_81M9D36J8FN91HZWKXSJH465TX", I("a")]) {
    assert.equal(hy.want("thread", bad), false, bad);
  }
  for (const bad of ["itm_bad", "itm_01M9D36J8FN91HZWKXSJH465TI", T("a")]) assert.equal(hy.want("item", bad), false, bad);
  assert.equal(h.due.length, 0, "no batch for bad ids alone");
  assert.equal(hy.want("thread", T("good")), true);
  h.flush();
  assert.deepEqual(h.fetched.map((f) => f.ids), [[T("good")]], "only the good id went");
  await tick();
  // At the ready edge rows not taken are asked again: never a bad one.
  hy.ready();
  h.flush();
  assert.ok(h.fetched.every((f) => f.ids.every((id) => id === T("good"))), JSON.stringify(h.fetched));
  assert.equal(hy.tries("thread", "thr_bad"), 0);
});

test("a shared bucket read on for one contact or routine: a press that brought none of its rows ends the hub path for it on the line", () => {
  const x = P.hubExhaustion();
  const k = "1\u0000imessage\u0000ctc_noor";
  assert.equal(x.exhausted(k), false);
  x.pressed(k, 3);
  assert.equal(x.loading(k, false), null, "not read yet (the line not ready, or the read not begun): nothing weighed");
  assert.equal(x.loading(k, true), null);
  assert.equal(x.loading(k, false), "settle", "read: weigh it");
  assert.equal(x.settle(k, 5), false, "it brought two of theirs: the path stays");
  x.pressed(k, 5);
  x.loading(k, true);
  x.loading(k, false);
  assert.equal(x.settle(k, 5), true, "none of theirs: spent");
  assert.equal(x.exhausted(k), true);
  assert.equal(x.exhausted("2\u0000imessage\u0000ctc_noor"), false, "a new line starts again");
  x.pressed("1\u0000imessage\u0000ctc_jordan", 0);
  assert.equal(x.exhausted(k), false, "another contact starts again");
});

test("useRow asks for a missing item or thread through the hydrator, which waits for the line to be ready", () => {
  const sync = source("sync.ts");
  const useRow = sync.slice(sync.indexOf("export function useRow("), sync.indexOf("function specText("));
  assert.match(useRow, /if \(kind === "item" \|\| kind === "thread"\)/);
  assert.match(useRow, /key && readable && value\(\) === null && workingSetActive\(\)/);
  assert.match(useRow, /const readable = kind === "item" \? isTypedId\("itm", key\) : isThreadId\(key\);/, "an id the hub cannot read is never asked for");
  assert.match(useRow, /hydrator\.want\(kind,/);
  assert.match(sync, /\(await the\(\)\.fetchItems\(ids\)\)\.filter\(\(r\) => r\.kind === "item"\)\.map\(\(r\) => String\(r\.row\.id\)\)/, "the ids the hub gave back");
  assert.match(sync, /held: \(kind, id\) => !!rowNow\(kind, id\)/);
});

test("a deep link to an item outside the working set asks the hub by id; a late answer never moves a screen left", async () => {
  const calls = [];
  const wire = (held, ws, answer) => ({
    row: (kind, id) => (kind === "item" && held ? { id, outcome: "out_held" } : null),
    workingSetActive: ws,
    fetchItems: async (ids) => (calls.push(ids), typeof answer === "function" ? answer() : answer),
  });
  assert.deepEqual(await P.itemOrFetched(wire(true, true, []), "itm_1"), { id: "itm_1", outcome: "out_held" }, "the copy's row first");
  assert.equal(calls.length, 0);
  const got = await P.itemOrFetched(wire(false, true, [{ kind: "item_thing", row: { id: "x" } }, { kind: "item", row: { id: "itm_1", outcome: "out_far", project: "prj_b" } }]), "itm_1");
  assert.deepEqual(got, { id: "itm_1", outcome: "out_far", project: "prj_b" });
  assert.deepEqual(calls, [["itm_1"]]);
  assert.equal(await P.itemOrFetched(wire(false, false, []), "itm_1"), null, "an older hub: nothing asked");
  assert.equal(await P.itemOrFetched(wire(false, true, () => Promise.reject(new Error("offline"))), "itm_1"), null, "a failed ask falls back");

  const g = P.latestGen();
  const a = g.next();
  const b = g.next();
  assert.equal(g.isLatest(a), false, "an earlier press is overtaken");
  assert.equal(g.isLatest(b), true);
  const ent = source("attach/entities.ts");
  assert.match(ent, /row = await itemOrFetched\(the\(\), id\);/);
  assert.match(ent, /const off = onLeave\(\(\) => void \(left = true\)\);/, "a move said as it happens, never place() read after an await");
  assert.match(ent, /if \(!opens\.isLatest\(n\) \|\| left\) return;/);
  // Effects over live rows or status are keyed on memos (an effect runs again on every run of its compute).
  assert.match(source("sync.ts"), /const missing = createMemo\(/);
  assert.match(source("thread/SubagentCard.tsx"), /const key = createMemo\(/);
  assert.match(source("outcome/Outcome.tsx"), /const partsKey = createMemo\(/);
  assert.match(source("asks/NoticeView.tsx"), /const seekKey = createMemo\(/);
});

test("a deep-linked notice is sought through 8 pages at most, once the line is ready, and again if cut short", async () => {
  assert.equal(P.SEEK_PAGES, 8);
  const asked = [];
  const pages = (n, hitOn) => async (after) => {
    asked.push(after);
    const i = asked.length;
    return { rev: 1, rows: i === hitOn ? [{ kind: "notice", row: { id: "ntc_x" } }] : rowsOf("notice", 2), total: 999, hasMore: i < n, nextCursor: i < n ? `c${i}` : null, held: true };
  };
  const find = (rows) => rows.find((r) => r.kind === "notice" && r.row.id === "ntc_x")?.row ?? null;
  assert.deepEqual(await P.seekPages(pages(10, 3), find), { id: "ntc_x" });
  assert.deepEqual(asked, [null, "c1", "c2"]);
  asked.length = 0;
  assert.equal(await P.seekPages(pages(20, 0), find), null);
  assert.equal(asked.length, 8, "never past eight pages");
  asked.length = 0;
  assert.equal(await P.seekPages(pages(2, 0), find), null);
  assert.equal(asked.length, 2, "stops where the hub has no more");

  const view = source("asks/NoticeView.tsx");
  assert.match(view, /held\(\) === null && lineReady\(\)/, "the engine's ready, never the quieted caughtUp");
  assert.match(view, /if \(!live\) return;[\s\S]*?sought = key;/, "a seek cut short is not marked sought");
  assert.match(view, /seeking\(\) \? undefined : null/, "Loading while sought, never Notice not found");
});

test("sub-agent cards ask only for their direct children they do not list, 64 at most, by one read a thread a line", () => {
  const entries = [
    { thread: "thr_listed", parent: "thr_p", state: "warm" },
    { thread: "thr_asleep", parent: "thr_p", state: "asleep" },
    { thread: "thr_asleep", parent: "thr_p", state: "asleep" },
    { thread: "thr_archived", parent: "thr_p", state: "archived" },
    { thread: "thr_grandchild", parent: "thr_asleep", state: "warm" },
    { thread: "", parent: "thr_p", state: "warm" },
  ];
  const listed = new Set(["thr_listed"]);
  assert.deepEqual(P.directChildrenMissing(entries, "thr_p", listed), ["thr_asleep"], "depth 1, not listed, not archived");
  assert.deepEqual(P.directChildrenMissing(entries, "thr_p", listed, { archived: true }), ["thr_asleep", "thr_archived"], "a thread's flow wants settled discussions too");
  const many = Array.from({ length: 100 }, (_, i) => ({ thread: `thr_${i}`, parent: "thr_p", state: "warm" }));
  assert.equal(P.directChildrenMissing(many, "thr_p", new Set()).length, 64, "capped per card");

  const card = source("thread/SubagentCard.tsx");
  assert.doesNotMatch(card, /usePage\(/, "no eager agent bucket page");
  assert.doesNotMatch(card, /threadsUnder|the\(\)\.row\("thread"/, "never every depth, never the watched-rows guess");
  assert.match(card, /useHydrateChildren\(id, \(\) => new Set\(\[\.\.\.under(?:\.rows)?\(\), \.\.\.from(?:\.rows)?\(\)\]\.map\(\(t\) => str\(t\.id\)\)\)\);/);
  assert.match(card, /threadsStartedBy\(thread\)/);
  assert.match(source("sync.ts"), /read<\{ threads\?: unknown\[\] \}>\("threads\.index", \{ parent_thread: thread, limit: most \}\)/);
  // The JSDoc sits on the function it tells.
  assert.match(card, /never one of `ancestors`\.[\s\S]{0,400}\*\/\nexport function useChildThreads\(/);
});

test("discussion lines are never paired onto the wrong action while the device may lack an earlier discussion", async () => {
  const { withDiscussions } = await load("thread/blocks", { "@pill/sync": 'import { startOf } from "../../../sync/src/frames";' });
  const action = (k) => ({ kind: "action", text: "Started a discussion", state: "done", key: k, at: 1, end: 2 });
  const turns = [{ kind: "ag", live: false, blocks: [{ kind: "work", items: [action("a1")] }, { kind: "work", items: [action("a2")] }] }];
  const one = [{ thread: "thr_2", title: "Second", project: null, discussion: true }];
  // A working set holding the second discussion only: no line at all, never "Second" on the first action.
  assert.equal(withDiscussions(turns, one, { whole: false }), turns);
  // A copy that holds every row pairs as ever.
  assert.notEqual(withDiscussions(turns, one), turns);
  const two = [{ thread: "thr_1", title: "First", project: null, discussion: true }, ...one];
  assert.notEqual(withDiscussions(turns, two, { whole: false }), turns, "every one known: paired");
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /withDiscussions\(withBackground\(readTurns\(\), jobs\(\)\), started\(\), \{ whole: !workingSetActive\(\) \|\| originComplete\(\) \}\)/);
  assert.match(thread, /useHydrateChildren\(hubTid, \(\) => new Set\(started\(\)\.map\(\(t\) => t\.thread\)\), \{ archived: true \}\)/);
});

test("a malformed thread route asks the hub for none of its children: both hooks read the parsed tid, never props.id", () => {
  const thread = source("thread/Thread.tsx");
  const pane = thread.slice(thread.indexOf("export function ThreadPane("));
  // The route's id as the hub parses it, null for a malformed one.
  assert.match(pane, /const tid = \(\) => \(isThreadId\(props\.id\) \? props\.id : null\);/);
  assert.match(pane, /useChildThreadsLoaded\(\s*tid,\s*\(\) => new Set<string>\(\),\s*\)/);
  assert.match(pane, /const hubTid = \(\) => \(painted\(\) \? tid\(\) : null\);/, "asked of the hub once the pane is drawn");
  assert.match(pane, /useHydrateChildren\(hubTid, /);
  assert.doesNotMatch(pane, /useChildThreadsLoaded\(\s*\(\) => props\.id/, "never the raw route id");
  assert.doesNotMatch(pane, /useHydrateChildren\(\(\) => props\.id/, "never the raw route id");
  // And a null id reads nothing: no rows watched, no `threads.index` (`threadsStartedBy`) asked.
  const card = source("thread/SubagentCard.tsx");
  const hydrate = card.slice(card.indexOf("export function useHydrateChildren("), card.indexOf("export function useChildThreads("));
  assert.match(hydrate, /const t = id\(\);\s*return t && workingSetActive\(\) \? `\$\{link\(\)\}\\u0000\$\{t\}` : "";/);
  assert.match(hydrate, /if \(!key\) return;/);
  const loaded = card.slice(card.indexOf("export function useChildThreadsLoaded("));
  assert.match(loaded, /useRowsLoaded\("thread", \(\) => \(id\(\) \? \{ kind: "thread", where: \{ "parent\.thread": id\(\)! \} \} : null\)\)/);
  assert.match(loaded, /useRowsLoaded\("thread", \(\) => \(id\(\) \? \{ kind: "thread", where: \{ "origin\.thread": id\(\)! \} \} : null\)\)/);
});

test("the hub's own alerts left in the copy never make a phantom Load more, nor hide one that loads real notices (#27057)", async () => {
  const hubAlerts = (n, from = 0) => Array.from({ length: n }, (_, i) => ({ id: `ntc_hub_${from + i}`, from: { kind: "hub" }, past: false, project: "prj_a" }));
  const listed = (n, kind = "thread", from = 0) =>
    Array.from({ length: n }, (_, i) => ({ id: `ntc_${kind}_${from + i}`, from: kind === "thread" ? { kind, thread: "thr_1" } : { kind, routine: "rtn_1" }, past: false, project: "prj_a" }));
  const projectOf = (n) => n.project ?? "";
  // Never listed: the hub's own alerts, and one past (dismissed and confirmed by the hub). The hub's for the member is.
  assert.equal(R.listedNotice({ from: { kind: "hub" }, past: false }), false);
  assert.equal(R.listedNotice({ from: { kind: "thread", thread: "thr_1" }, past: true }), false);
  assert.equal(R.listedNotice({ from: { kind: "hub" }, for_member: true, past: false }), true);
  assert.equal(R.listedNotice({ from: { kind: "member", member: "mbr_1" }, past: false }), true);
  assert.equal(R.listedNotice({ from: { kind: "routine", routine: "rtn_1" }, past: false }), true);

  // 1,113 of the hub's alerts left in the copy and one listed notice; the hub pages the listed alone: `Notices 1`,
  // and no Load more.
  const one = [...hubAlerts(1113), ...listed(1)];
  for (const where of [null, "prj_a"]) {
    const held = R.listedNoticesHeld(one, where, projectOf);
    assert.equal(held, 1, "the hub's alerts never count");
    const w = fakeWire();
    const paging = P.createPaging(w);
    const q = where ? { project: where } : {};
    void paging.ensure("notices", q);
    w.asks[0].resolve(pageOf("notice", 1, { total: 1, cursor: null }));
    await tick();
    const s = paging.state("notices", q);
    assert.equal(P.offersMore(true, s, held), false, "no phantom Load more");
    assert.equal(P.offersMore(true, { ...s, stale: true }, held), false, "nor while a page is read again");
    assert.equal(P.loadMoreLabel(s, held), "Load more", "no count to say");
  }
  assert.equal(R.listedNoticesHeld(one, "prj_b", projectOf), 0, "another project's scope holds none of them");
  assert.equal(R.listedNoticesHeld(one, "home", projectOf), 0, "nor Home's own");
  assert.equal(R.listedNoticesHeld([...one, { id: "ntc_h", from: { kind: "thread", thread: "thr_h" }, past: false }], "home", projectOf), 1, "Home's: those of no project");

  // 200 of the hub's alerts left in the copy, 50 listed notices (30 an agent's, 20 a routine's) of 55 the hub lists:
  // Load more · 5, and a press reads the 5 real ones past those held. Counting every row held (250) would hide it.
  const some = [...hubAlerts(200), ...listed(30), ...listed(20, "routine")];
  const held = R.listedNoticesHeld(some, null, projectOf);
  assert.equal(held, 50);
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = {};
  void paging.ensure("notices", q);
  w.asks[0].resolve(pageOf("notice", 50, { total: 55, cursor: "c1" }));
  await tick();
  let s = paging.state("notices", q);
  assert.equal(P.offersMore(true, s, held), true, "Load more is offered");
  assert.equal(P.loadMoreLabel(s, held), "Load more · 5");
  assert.equal(P.offersMore(true, s, some.length), false, "the old count (every row held) hid it");
  void paging.more("notices", q, { atLeast: held + 1 });
  assert.equal(w.asks[1].query.after, "c1");
  w.asks[1].resolve(pageOf("notice", 5, { from: 50, total: 55, cursor: null }));
  await tick();
  s = paging.state("notices", q);
  assert.equal(s.loaded, 55, "the 5 real notices are read");
  assert.equal(P.offersMore(true, s, held + 5), false, "and nothing more is offered");
});

test("every surface of #23664 pages its list while the copy is a working set, with a quiet Load more", () => {
  const sidebar = source("shell/Sidebar.tsx");
  assert.match(sidebar, /usePage\("threads", \(\) => \(\{ \.\.\.scope\(\), bucket: "listed" as const \}\), \{ held: placeHeld \}\)/, "project switch: the listed discussions, counted as the hub counts");
  // A lower bound of what the hub's `listed` bucket holds: in play and snoozed, and at Home the Assistant's listed ones.
  assert.match(sidebar, /return g\.active\.filter\(listedByHub\)\.length \+ g\.snoozed\.filter\(\(s\) => listedByHub\(s\.key\)\)\.length;/);
  // S3c (#24344 P2-A Minor 1) and S3c-FU M1 (#26706): in a project only what the hub's `listed` bucket holds counts.
  assert.match(sidebar, /const listedByHub = \(id: string\) => !props\.project \|\| hubListsDiscussion\(g\.picked\[id\] \?\? \{\}\);/);
  assert.doesNotMatch(sidebar, /homePicks/, "no dead subscription of every Home thread");
  assert.doesNotMatch(sidebar, /placeStates/, "never every thread held in the place (an overcount hid Load more)");
  assert.match(sidebar, /bucket: "settled" as const \}\), \{ held: \(\) => groups\(\)\.settled\.length \}\)/, "Settled: its first page read as the list is shown");
  assert.match(sidebar, /usePage\("threads", \(\) => \(settledHidden\(\) \? null : \{ \.\.\.scope\(\), bucket: "settled"/, "hidden in General: nothing asked");
  assert.match(sidebar, /<Fold id="settled" name="Settled" count=\{groups\(\)\.settled\.length\} keys=\{groups\(\)\.settled\} page=\{settledPage\} held=\{\(id\) => Object\.hasOwn\(groups\(\)\.picked, id\)\} scope=\{props\.project\}>/);
  // The Settled fold: drawn only while it counts some; never gone from under the keyboard; retried.
  assert.match(sidebar, /const shown = \(\) => count\(\) > 0 \|\| focused\(\);/);
  assert.match(sidebar, /const openFold = \(\) => \{\s*setOpen\(true\);\s*if \(paged\(\) && \(!pageState\(\)\?\.started \|\| pageState\(\)\?\.error !== null\)\) props\.page!\.more\(\);/);
  assert.doesNotMatch(sidebar, /<p class="pgw" role="status">/, "no live region in the column");

  const agents = source("agents/AgentDiscussions.tsx");
  assert.match(agents, /bucket: "agent" as const/);
  assert.match(agents, /bucket: "settled" as const/, "settled check-ins too");
  assert.match(agents, /actions=\{\s*page\.hasMore\(\) \?/, "Load more in the empty state");
  assert.doesNotMatch(agents, /page\.label\(\)|loadMoreLabel/, "no count on Agent Activity");

  const needs = source("asks/NeedsYou.tsx");
  assert.match(needs, /usePage\("notices", \(\) => \(isHomeScope\(where\) \? \{ homeOnly: true \} : where \? \{ project: where \} : \{\}\), \{ held: \(\) => listedNoticesHeld\(noticeRows\(\), where, noticeProject\) \}\)/, "the listed notices held in scope count, as the hub's page counts them");
  assert.match(needs, /noticesPage=\{noticesPage\}/, "the phone's Inbox too");
  const mobile = source("asks/MobileInbox.tsx");
  assert.match(mobile, /page=\{props\.noticesPage\}/);

  const outcome = source("outcome/Outcome.tsx");
  assert.match(outcome, /const own = createMemo\(\(\) => mine\(\)\.filter\(\(i\) => str\(i\.outcome\) === props\.id\)\.length\);/, "own tasks only");
  assert.match(outcome, /\{ held: own \}/);
  assert.match(outcome, /const q = \{ project, outcome \};/, "each open part read too");
  assert.match(outcome, /<Show when=\{!\(itemsLoaded\(\) && openCount\(\) === 0 && closed\(\)\.length === 0\)\}>/, "the strip stays while the hub still holds tasks past the pages read");
  assert.match(source("search/Search.tsx"), /usePage\("items", \(\) => \(open\(\) \? \{\} : null\)\)/);
  // ⌘K finds settled and listed threads by title on a working set: their newest pages, every place, read as it opens.
  // S3c: a hub that narrows pages finds a title itself (`titlePageQuery`); an older one is read for its newest settled page.
  assert.match(source("search/Search.tsx"), /usePage\("threads", \(\) => \(open\(\) && workingSetActive\(\) && !narrows\(\) \? \{ bucket: "settled" as const \} : null\)\)/);
  assert.doesNotMatch(source("search/Search.tsx"), /bucket: "listed" as const/, "no eager listed page as ⌘K opens");
  assert.match(source("search/Search.tsx"), /titlePageQuery\(titleAsked\(\), choice\(\), searchKind\(\)\)/);
  // A tablet draws the desktop's Inbox: its Show N more and Load more take 44px to a finger.
  assert.match(source("shell/sync.css"), /@media \(pointer:coarse\)\{\.akn \.lk\.sa\{min-height:44px\}\}/);
  assert.match(source("attach/RefPicker.tsx"), /usePage\("items", \(\) => \(props\.open \? \{\} : null\)\)/);
  const runs = source("runs/Runs.tsx");
  assert.match(runs, /usePage\("items", \(\) => \(project\(\) \? \{ project: project\(\)! \} : null\)\)/);
  assert.match(runs, /\{ project, bucket: "agent" as const \} : \{ homeOnly: true, bucket: "agent" as const \}/, "a routine's threads");
  assert.match(runs, /if \(read\.count\(\) <= shown\(\) && read\.hubMore\(\)\) read\.readMore\(\);/);
  const chat = source("chat/ChannelChat.tsx");
  // A hub from before S3c: Home's pages, two of each, spent per contact and line.
  assert.match(chat, /usePage\("threads", \(\) => \(filtered\(\) \? null : \{ homeOnly: true, bucket: "listed" as const \}\), \{ pages: 2 \}\)/);
  assert.match(chat, /usePage\("threads", \(\) => \(filtered\(\) \? null : \{ homeOnly: true, bucket: "settled" as const \}\), \{ pages: 2 \}\)/);
  assert.match(chat, /threads\(\)\.length > visible\(\)\.length \|\| hubEarlier\(\)/);
  assert.match(chat, /const hubEarlier = \(\) => \(filtered\(\) \? contactPage\.hasMore\(\) : spentAt\(\) !== target\(\) && \(homeListed\.hasMore\(\) \|\| homeSettled\.hasMore\(\)\)\);/, "spent for this contact and line");
  assert.match(runs, /hubMore: \(\) => \(filtered\(\) \? routinePage\.hasMore\(\) : spentAt\(\) !== target\(\) && page\.hasMore\(\)\)/, "spent for this routine and line");
  assert.match(source("assistant/data.ts"), /usePage\("threads", \(\) => \(\{ homeOnly: true, bucket: "settled" as const \}\), \{ pages: 2 \}\)/);
  // Reach's pickers read Home's listed threads only while "Which threads" is open (S3c: reach.test.mjs's refusal flow reads no page).
  assert.match(source("settings/Reach.tsx"), /usePage\("threads", \(\) => \(atHome\(\)\.kind === "only" \? HOME_LISTED : null\), \{ held: \(\) => roots\(\)\.filter\(listedByHub\)\.length \}\)/);
  assert.match(source("settings/Reach.tsx"), /usePage\("threads", \(\) => \(threadsOpen\(\) \? HOME_LISTED : null\), \{ held: \(\) => roots\(\)\.filter\(listedByHub\)\.length \}\)/);
  assert.equal((source("settings/Reach.tsx").match(/usePage\(/g) ?? []).length, 2);

  // "Load more" is words of the app's quiet chrome: a count, never a sentence, said through `loadMoreLabel`.
  assert.match(source("sync.ts"), /label: \(\) => \(state\(\)\.loading \? "Loading" : loadMoreLabel\(state\(\), opts\.held\?\.\(\) \?\? 0\)\)/);
  for (const path of ["shell/Sidebar.tsx", "asks/NeedsYou.tsx", "asks/MobileInbox.tsx", "project/Project.tsx", "outcome/Outcome.tsx"]) {
    assert.match(source(path), /\.label\(\)/, `${path} says Load more through the page's label`);
  }
  assert.doesNotMatch(source("paging.ts"), /Showing \d|older archived/);
  const css = source("shell/sync.css");
  assert.match(css, /\.pgm\{[^}]*color:var\(--u-text-2\);font:var\(--u-t-ui\)/, "unified tokens");
  assert.doesNotMatch(css, /\.pg[mw][^{]*\{[^}]*var\(--(text|text-2|t-ui)\)/, "no legacy tokens");
  assert.match(css, /@media \(pointer:coarse\)\{\.pgm\{height:44px\}\}/, "44px on a coarse pointer");
});

// ---------------------------------------------------------------------------------------------------------------------
// Wave S3c: hub-side filters (`threads_page_filters`) and the residuals of #24309 / #24344.

test("a second press while the first's read is weighed never skips weighing that round (#24344 Minor 3)", () => {
  const x = P.hubExhaustion();
  const k = "1\u0000imessage\u0000ctc_noor";
  x.pressed(k, 3);
  assert.equal(x.loading(k, true), null, "the read begins");
  x.pressed(k, 3);
  assert.equal(x.loading(k, false), "settle", "the read seen before the second press is still weighed");
  assert.equal(x.settle(k, 3), true, "none of theirs: spent");
  // A press for another target starts again.
  x.pressed("1\u0000imessage\u0000ctc_jordan", 0);
  assert.equal(x.loading("1\u0000imessage\u0000ctc_jordan", false), null);
});

test("a failed first page asked again keeps its error (and Load more) until the answer lands (#24344 Minor 2)", async () => {
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { project: "prj_a", bucket: "settled" };
  void paging.ensure("threads", q);
  w.asks[0].reject(new Error("offline"));
  await tick();
  assert.equal(paging.state("threads", q).error, "offline");
  assert.equal(P.offersMore(true, paging.state("threads", q)), true);
  void paging.more("threads", q);
  const mid = paging.state("threads", q);
  assert.equal(mid.loading, true);
  assert.equal(mid.error, "offline", "kept while the page is read again");
  assert.equal(P.offersMore(true, mid), true, "Load more never unmounts mid-read");
  w.asks[1].resolve(pageOf("thread", 50, { cursor: "c1" }));
  await tick();
  assert.equal(paging.state("threads", q).error, null, "cleared once it lands");
  // A page the copy could not take clears it too.
  void paging.more("threads", q);
  w.asks[2].reject(new Error("queue full"));
  await tick();
  void paging.more("threads", q);
  w.asks[3].resolve(pageOf("thread", 50, { cursor: "c2", held: false }));
  await tick();
  assert.equal(paging.state("threads", q).error, null);
  assert.equal(paging.state("threads", q).stale, true);
});

test("a new line reads a list's first page, and the pages read before only when it says the list grew (#24309 Minor 6)", async () => {
  for (const [grown, expect] of [[false, 1], [true, 4]]) {
    const w = fakeWire();
    const paging = P.createPaging(w);
    const q = { project: "prj_a", bucket: "listed" };
    paging.subscribe("threads", q, () => {});
    void paging.ensure("threads", q, { pages: 6 });
    for (let i = 0; i < 6; i++) {
      w.asks[i].resolve(pageOf("thread", 50, { from: i * 50, total: 400, cursor: `c${i + 1}` }));
      await tick();
    }
    assert.equal(w.asks.length, 6);
    w.line = 2;
    paging.relink();
    // The screen's own ensure on the new line (usePage's effect runs again with `link`) asks no more than the probe.
    void paging.ensure("threads", q, { pages: 6 });
    assert.equal(w.asks.length, 7, "the first page alone");
    assert.deepEqual(w.asks[6].query, { project: "prj_a", bucket: "listed", limit: 50 });
    w.asks[6].resolve(pageOf("thread", 50, { total: grown ? 401 : 400, cursor: "n1" }));
    for (let i = 7; i < 12; i++) {
      await tick();
      if (w.asks[i]) w.asks[i].resolve(pageOf("thread", 50, { from: i * 50, total: 401, cursor: `n${i}` }));
    }
    await tick();
    assert.equal(w.asks.length - 6, expect, grown ? "grown: on to 4 pages at most" : "the same: page 1 alone");
  }
  // A list never read before (no total known) drains as before.
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { homeOnly: true, bucket: "listed" };
  paging.subscribe("threads", q, () => {});
  void paging.ensure("threads", q, { pages: 2 });
  w.line = 2;
  paging.relink();
  w.asks[1].resolve(pageOf("thread", 50, { cursor: "c1" }));
  await tick();
  assert.equal(w.asks.length, 3, "no total before: the second page too");
});

test("lists of a typed query nobody listens to are let go past 32; those listened to stay (⌘K, a long session)", async () => {
  assert.equal(P.QUERY_ENTRIES_MOST, 32);
  const w = fakeWire();
  const paging = P.createPaging(w);
  const kept = { bucket: "all", hiddenHub: false, query: "kept" };
  paging.subscribe("threads", kept, () => {});
  void paging.ensure("threads", kept);
  const first = { bucket: "all", hiddenHub: false, query: "a" };
  const stop = paging.subscribe("threads", first, () => {});
  void paging.ensure("threads", first);
  for (const a of w.asks.splice(0)) a.resolve(pageOf("thread", 1, { total: 1, cursor: null }));
  await tick();
  stop();
  assert.equal(paging.state("threads", first).started, true, "kept a while once let go");
  for (let i = 0; i < 40; i++) {
    const q = { bucket: "all", hiddenHub: false, query: `q${i}` };
    const off = paging.subscribe("threads", q, () => {});
    void paging.ensure("threads", q);
    w.asks.at(-1).resolve(pageOf("thread", 1, { total: 1, cursor: null }));
    await tick();
    off();
  }
  assert.equal(paging.state("threads", first).started, false, "the oldest let go");
  assert.equal(paging.state("threads", { bucket: "all", hiddenHub: false, query: "q39" }).started, true, "the newest kept");
  assert.equal(paging.state("threads", kept).started, true, "one a screen listens to is never let go");
  // A list asked with no query is never let go this way.
  const plain = { project: "prj_a", bucket: "settled" };
  void paging.ensure("threads", plain);
  w.asks.at(-1).resolve(pageOf("thread", 1, { total: 1, cursor: null }));
  await tick();
  for (let i = 0; i < 40; i++) paging.subscribe("threads", { bucket: "all", query: `r${i}` }, () => {})();
  assert.equal(paging.state("threads", plain).started, true);
});

test("a hub that narrows pages is asked for a contact's and a routine's own threads; an older one through the bounded fallback", () => {
  const chat = source("chat/ChannelChat.tsx");
  assert.match(chat, /const filtered = \(\) => status\(\)\?\.threadsPageFilters === true;/);
  assert.match(
    chat,
    /\(\) => \(filtered\(\) && contact\(\) !== undefined && isContactId\(props\.contact\) \? \{ homeOnly: true, bucket: "listed" as const, contact: props\.contact, \.\.\.\(owner\(\) \? \{\} : \{ channel: props\.channel \}\) \} : null\),[\s\S]{0,240}\{ held: \(\) => threads\(\)\.filter\(\(t\) => !t\.project && \(originOf\(t\) \|\| t\.assistant\)\)\.length \},/,
    "this contact's own, on this line unless it is the owner",
  );
  assert.match(chat, /if \(filtered\(\)\) contactPage\.more\(\);\s*else \{\s*spent\.pressed/);
  // #38756: read on by itself as the top nears; a failed page says so, with Try again a finger can press.
  assert.doesNotMatch(chat, /class="lk more"/);
  assert.match(chat, /<div class="cc-hud" role="status" aria-live="polite" data-find-skip="">\s*<Show when=\{[^}]*\}>\s*<p class="cc-more">/);
  assert.match(source("design/chat.css"), /@media \(pointer:coarse\)\{\.s10k \.cc-err>button\{min-height:44px;/);
  const runs = source("runs/Runs.tsx");
  assert.match(runs, /if \(filtered\(\) \|\| !routine\(\) \|\| !r\(\)\) return null;/, "the agent bucket only on an older hub");
  assert.match(runs, /return \{ \.\.\.\(project \? \{ project \} : \{ homeOnly: true \}\), bucket: "all" as const, routine: routine\(\)! \};/);
  assert.match(runs, /\{ held: \(\) => shown\(\)\.length \},/);
  assert.match(source("runs/runs2.css"), /@media \(pointer: coarse\) \{\s*\.rt-threads \.rmo \{\s*min-height: 44px;/);
  // Never a sentence for a count.
  assert.doesNotMatch(chat + runs, /older (threads|conversations|runs) (left|remain)/);
});

test("a page asking all but the hidden check-ins is a list of its own, never the one asking both (#26706 M5)", () => {
  const all = P.pageKey("threads", { bucket: "all", query: "plan" });
  const shown = P.pageKey("threads", { bucket: "all", query: "plan", hiddenHub: false });
  const hidden = P.pageKey("threads", { bucket: "all", query: "plan", hiddenHub: true });
  assert.notEqual(all, shown);
  assert.notEqual(shown, hidden);
  assert.notEqual(all, hidden);
  // Other false fields still say nothing: `homeOnly: false` is the list that leaves it out.
  assert.equal(P.pageKey("threads", { homeOnly: false, bucket: "listed" }), P.pageKey("threads", { bucket: "listed" }));
});

test("a project's list counts only what the hub's `listed` bucket holds: the member's own and the hub's open discussions (S3c-FU M1)", async () => {
  const { hubListsDiscussion, LISTED_BY } = await load("thread/messageable");
  assert.ok(LISTED_BY.includes("origin.scope.kind"), "the scope of a hub thread is picked, so a dispatched worker is told apart");
  const p = (fields) => ({ project: "prj_a", ...fields });
  assert.equal(hubListsDiscussion(p({ "origin.kind": "member" })), true);
  assert.equal(hubListsDiscussion(p({ "origin.kind": "hub" })), true, "a hub discussion from before scopes");
  assert.equal(hubListsDiscussion(p({ "origin.kind": "hub", "origin.scope.kind": "project" })), true);
  assert.equal(hubListsDiscussion(p({ "origin.kind": "hub", "origin.scope.kind": "outcome" })), true);
  assert.equal(hubListsDiscussion(p({ "origin.kind": "hub", "origin.scope.kind": "item" })), false, "a worker the hub dispatched");
  assert.equal(hubListsDiscussion(p({ "origin.kind": "hub", "origin.hidden": true })), false, "a hidden check-in");
  assert.equal(hubListsDiscussion(p({ "origin.kind": "member", "parent.as": "helper" })), false, "a helper");
  // Listed by `membersDiscussion`, filed by the hub under `agent`: an over-count hid Load more while a page could add rows.
  for (const kind of ["thread", "import", "page", "channel", "routine", undefined]) {
    assert.equal(hubListsDiscussion(p(kind ? { "origin.kind": kind, pinned: true } : { pinned: true })), false, `origin ${kind ?? "none"}`);
  }
});

test("a chat reads its shown threads' older pieces before older threads, and its count is its conversations alone (#32663, #38756)", () => {
  const chat = source("chat/ChannelChat.tsx");
  // Older pieces of a thread shown, as its feed hands them up, keep reading earlier and read first.
  assert.match(chat, /const piecesEarlier = \(\) => visible\(\)\.some\(\(t\) => pagers\(\)\[str\(t\.id\)\]\?\.hasMore\);/);
  assert.match(chat, /const piecesLoading = \(\) => visible\(\)\.some\(\(t\) => pagers\(\)\[str\(t\.id\)\]\?\.loading\);/);
  const earlier = chat.slice(chat.indexOf("const earlier = () => {"), chat.indexOf("const retryEarlier"));
  assert.ok(earlier.indexOf("piecesEarlier()") < earlier.indexOf("contactPage.more()"), "pieces first, then the hub's pages");
  assert.match(earlier, /\} else \{\s*if \(threads\(\)\.length <= visible\(\)\.length && hubEarlier\(\)\) \{[\s\S]*setShown\(shown\(\) \+ SHOWN\);\s*\}/, "threads only once no shown one has older pieces");
  // What the hub counts for this contact's page leaves out helpers and handoffs too: `threads()` holds conversations alone.
  assert.match(chat, /\{ held: \(\) => threads\(\)\.filter\(\(t\) => !t\.project && \(originOf\(t\) \|\| t\.assistant\)\)\.length \}/);
  assert.match(chat, /!isConversationThread\(t, mine\)/);
});

test("a paged fold's count follows rows restored and settled after its page was read, whatever draws it (Settled, itm_01MA5QBA10)", () => {
  const page = (total, ids, more = {}) => ({ total, ids: Object.freeze(ids), ...more });
  // `held`: the rows the device's copy holds for the list (the sidebar's `groups().picked`), in any state.
  const holds = (...ids) => (id) => ids.includes(id);
  // No page read yet (or a new line): the rows the fold holds.
  assert.equal(P.foldCount(null, ["a"], holds("a")), 1);
  assert.equal(P.foldCount({ total: null, ids: [] }, ["a", "b"], holds("a", "b")), 2);
  // The page said one, the fold holds it: one. Restored (the hub says nothing till the next read): none, at once.
  const one = page(1, ["s"]);
  assert.equal(P.foldCount(one, ["s"], holds("s")), 1);
  assert.equal(P.foldCount(one, [], holds("s")), 0, "restored: off the count at once");
  // Worked out afresh from the same page state: another project opened and this one again, the fold drawn anew, the
  // restore seen while the page was read. Never "Settled 1" over an empty fold (Review 1 P2-1).
  for (let i = 0; i < 3; i++) assert.equal(P.foldCount(one, [], holds("s", "other")), 0, `A -> B -> A, pass ${i}`);
  // Settled anew, then restored by another device (the test's `thread.unarchive`): one, then none.
  assert.equal(P.foldCount(one, ["l"], holds("s", "l")), 1);
  assert.equal(P.foldCount(one, [], holds("s", "l")), 0);
  // The page's answer comes before its rows reach the copy and the list: no dip while they arrive, never counted twice.
  const big = page(120, Array.from({ length: 50 }, (_, i) => `p${i}`));
  assert.equal(P.foldCount(big, [], holds()), 120);
  assert.equal(P.foldCount(big, big.ids.slice(0, 20), holds(...big.ids.slice(0, 20))), 120);
  assert.equal(P.foldCount(big, big.ids, holds(...big.ids)), 120);
  // One the hub counted but the pages had not given, asked for by id: still 120.
  assert.equal(P.foldCount(big, [...big.ids, "old"], holds(...big.ids, "old")), 120);
  // One restored from the rows read: 119; read again from the same state (drawn anew): 119.
  const after = [...big.ids.slice(1), "old"];
  assert.equal(P.foldCount(big, after, holds(...big.ids, "old")), 119);
  assert.equal(P.foldCount({ ...big, loading: true }, after, holds(...big.ids, "old")), 119);
  // Never fewer than the fold holds.
  assert.equal(P.foldCount(page(1, ["s"]), ["a", "b", "c"], holds("s", "a", "b", "c")), 3);
  // The hub said none, then one is settled live and restored: one, then none again (the total stays 0 throughout, so
  // the fold goes by its count, never by the total alone).
  const empty = page(0, []);
  assert.equal(P.foldCount(empty, [], holds()), 0);
  assert.equal(P.foldCount(empty, ["l"], holds("l")), 1, "settled live");
  assert.equal(P.foldCount(empty, [], holds("l")), 0, "restored");
});

test("Settled left open into a project whose page is read already asks nothing, then or after a reconnect; one not read asks its first page", async () => {
  // The fold asks `first` (`ensure`), never `more`: a press owed and left over read on past the rows held at the next
  // new line, where one page is meant (Review 1 Minor 1: 4 pages for 180 rows).
  const w = fakeWire();
  const paging = P.createPaging(w);
  const q = { project: "prj_b", bucket: "settled" };
  paging.subscribe("threads", q, () => {});
  for (let i = 0; i < 4; i++) {
    void paging.more("threads", q);
    w.asks[i].resolve(pageOf("thread", i < 3 ? 50 : 30, { from: i * 50, total: 180, cursor: i < 3 ? `c${i + 1}` : null }));
    await tick();
  }
  assert.equal(w.asks.length, 4, "all 180 read by presses");
  void paging.ensure("threads", q);
  assert.equal(w.asks.length, 4, "moved to with Settled open: nothing asked");
  w.line = 2;
  paging.relink();
  w.asks[4].resolve(pageOf("thread", 50, { total: 180, cursor: "n1" }));
  for (let i = 0; i < 4; i++) await tick();
  assert.equal(w.asks.length, 5, "a reconnect reads one page");
  const other = { project: "prj_c", bucket: "settled" };
  void paging.ensure("threads", other);
  assert.deepEqual(w.asks[5].query, { ...other, limit: 50 }, "a project not read: its first page");
  const sync = source("sync.ts");
  assert.match(sync, /first: \(\) => \{\s*const q = untrack\(asked\);\s*if \(q\) void paging\.ensure\(kind, q\);/);
  // Asked by an effect of its own, keyed by the project and by the list being paged at all: so also once the hub's first
  // welcome comes to a fold already open (settled-fold-race.test.mjs runs it).
  assert.match(source("shell/Sidebar.tsx"), /createEffect\(\s*\(\) => \(open\(\) && paged\(\) \? `1:\$\{props\.scope \?\? ""\}` : null\),\s*\(on\) => \{\s*if \(on !== null\) props\.page\?\.first\(\);\s*\},\s*\);/);
});

test("a fold the member opened that a none closed before it drew a row opens again as rows come; one that lost the rows it drew, folded by the member, or another project's, never does", async () => {
  const { foldOpening } = await load("shell/foldOpen");
  // Opened, its first page says none before the row the hub just settled reaches the device: closed, then open again.
  let f = foldOpening();
  f.toggled(true);
  assert.equal(f.none(true, 0), true, "closed while it holds none");
  assert.equal(f.rows(), true, "the row comes: open again");
  assert.equal(f.rows(), false, "once");
  // It drew rows, the member restored the last: closed for good; a thread settled an hour later finds it closed.
  f = foldOpening();
  f.toggled(true);
  f.drew();
  assert.equal(f.none(true, 0), true);
  assert.equal(f.rows(), false, "a row settled later never opens it");
  // The member folds it after a none closed it (or opens and folds it): theirs.
  f = foldOpening();
  f.toggled(true);
  f.none(true, 0);
  f.toggled(false);
  assert.equal(f.rows(), false, "folded by the member: stays folded");
  // Another project's list (the column keeps the list): nothing carries over.
  f = foldOpening();
  f.toggled(true);
  f.none(true, 0);
  f.scoped();
  assert.equal(f.rows(), false, "Project B's fold never opens on A's none");
  // Left open into another project's list that holds none: closed there for good, as the member never opened it there. A
  // thread settled there later finds it closed.
  f = foldOpening();
  f.toggled(true);
  f.drew();
  f.scoped();
  assert.equal(f.none(true, 0), true, "closed: the list holds none");
  assert.equal(f.rows(), false, "a thread settled there later never opens it");
  // The same with no row drawn on the list it was opened on.
  f = foldOpening();
  f.toggled(true);
  f.scoped();
  assert.equal(f.none(true, 0), true);
  assert.equal(f.rows(), false);
  // Opened by the member on the list it moved to: theirs again.
  f.toggled(true);
  assert.equal(f.none(true, 0), true);
  assert.equal(f.rows(), true);
  // Closed, or still holding rows: a none closes nothing and opens nothing again.
  f = foldOpening();
  assert.equal(f.none(false, 0), false);
  assert.equal(f.rows(), false);
  f.toggled(true);
  assert.equal(f.none(true, 2), false, "rows on the device: not closed");
  assert.equal(f.rows(), false);
  // Opened again by the member after drawing rows: its next none before a row is a moment's again.
  f = foldOpening();
  f.toggled(true);
  f.drew();
  f.toggled(false);
  f.toggled(true);
  assert.equal(f.none(true, 0), true);
  assert.equal(f.rows(), true);
});

test("the Settled fold counts through `foldCount` with the rows the list holds, and goes once every row it counted has left", () => {
  const side = source("shell/Sidebar.tsx");
  const fold = side.slice(side.indexOf("function Fold("), side.indexOf("// ------------------------------------------------------------ the two halves"));
  assert.match(fold, /const count = createMemo\(\(\) => \(paged\(\) \? foldCount\(pageState\(\), props\.keys, props\.held \?\? \(\(\) => false\)\) : props\.count\)\);/);
  // A none always counts none: a total of 0 read before a thread was settled live is no none while that one is there,
  // so restoring it is a none anew. A derived none only while the hub has no more to read (Minor-1).
  assert.match(fold, /return count\(\) === 0 && \(s\.total === 0 \|\| !s\.hasMore\);/);
  // The focus that went with a removed row is let go (Minor-2), in a fold that is not paged too.
  assert.match(fold, /\(\) => count\(\) === 0,\s*\(empty\) => \{\s*if \(empty && focused\(\) && !\(section\?\.isConnected && section\.contains\(document\.activeElement\)\)\) setFocused\(false\);/);
  // Whether it opens again by itself is `foldOpen.ts`'s (tested on its own below), wired to the fold's own state: the
  // project shown, the rows drawn while open, a none, rows coming, the member's toggle. Reopened, or opened, it reads
  // its first page through one `openFold`, if it is not read yet or its read failed (never "Load more" missing).
  assert.match(fold, /const openFold = \(\) => \{\s*setOpen\(true\);\s*if \(paged\(\) && \(!pageState\(\)\?\.started \|\| pageState\(\)\?\.error !== null\)\) props\.page!\.more\(\);\s*\};/);
  assert.match(fold, /\(\) => props\.scope,\s*\(\) => \{\s*opening\.scoped\(\);/, "another project's list carries nothing over");
  assert.match(fold, /\(\) => open\(\) && props\.keys\.length > 0,\s*\(drew\) => \{\s*if \(drew\) opening\.drew\(\);/);
  assert.match(fold, /\(\) => \(none\(\) \? `1:\$\{props\.scope \?\? ""\}` : null\),\s*\(n\) => \{\s*if \(n !== null && opening\.none\(untrack\(open\), props\.count\)\) setOpen\(false\);/, "a none closes it, on each list");
  assert.match(fold, /\(\) => props\.count > 0,\s*\(rows\) => \{\s*if \(rows && opening\.rows\(\)\) openFold\(\);/, "reopened through openFold: its first page read");
  assert.match(fold, /const toggle = \(\) => \{\s*const next = !open\(\);\s*opening\.toggled\(next\);\s*if \(next\) openFold\(\);\s*else setOpen\(false\);/);
  assert.doesNotMatch(fold, /createFoldCount|Math\.max\(props\.count, total\)/, "nothing remembered per fold; never the page's total as it was read");
  assert.match(side, /<Fold id="settled" name="Settled" count=\{groups\(\)\.settled\.length\} keys=\{groups\(\)\.settled\} page=\{settledPage\} held=\{\(id\) => Object\.hasOwn\(groups\(\)\.picked, id\)\}/);
});
