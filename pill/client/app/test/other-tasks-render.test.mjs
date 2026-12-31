// A project's page and its "Other", drawn: what each asks the hub for, what it counts and what a press of "Load more"
// reads, on a hub that counts the tasks in no outcome and pages them alone (`other_item_counts`,
// `items_page_no_outcome`) and on one from before both. The real `Project` and `Outcome`, rendered on the server
// through the app's own Vite and Solid, with `../sync` stood in for: a hub's tasks in their order, the ones the device
// holds, and the pages read by the real `paging.ts`. No browser and no hub (`usePage` itself: `paging.test.mjs`).

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { load } from "./ts.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const P = await load("paging");

const PRJ = "prj_01JD0000000000000000000001";
const OUT = "out_01JD0000000000000000000021";

// What stands in for each module, by its path under `src/`. The page's parts that are not its tasks draw nothing.
const STUBS = {
  sync: `
    const w = () => globalThis.__other;
    export const status = () => ({ member: "mem_1", caughtUp: true });
    export const link = () => 1;
    export const workingSetActive = () => true;
    export const itemsPageNoOutcome = () => w().newer;
    export const useOtherItemCount = (project) => () => (project() ? w().count : null);
    export const usePage = (kind, query, opts) => w().usePage(kind, query, opts);
    export const useRow = (kind, key) => (w().asked.push([kind, key()]), () => w().row(kind, key()));
    export const useRows = (kind, spec) => () => (spec() ? w().rows(kind, spec()) : []);
    export const useRowsLoaded = (kind, spec) => ({ rows: useRows(kind, spec), loaded: () => true });
    export const useRowsOf = () => () => [];
    export const usePicks = () => () => ({ keys: [], picked: {} });
    export const paging = { subscribe: () => () => {}, ensure: async () => {} };
    export const the = () => ({ closedItems: () => new Promise(() => {}) });`,
  route: `
    export const OTHER_OUTCOME = "other";
    export const isOtherOutcome = (id) => id === OTHER_OUTCOME;
    export const phone = () => false;
    export const place = () => globalThis.__other.place;
    export const previousPlace = () => null;
    export const go = () => {}, goBack = () => {}, closeTo = () => {}, parentOf = () => null;`,
  "shell/shownPlace": `
    export const shownPlace = () => globalThis.__other.place;
    export const shownScreen = () => globalThis.__other.place.screen;
    export const shownPreviousPlace = () => null;`,
  "shell/ScreenTrail": `export const ScreenTrail = () => null;`,
  "shell/useTrail": `export const useTrail = () => ({ all: () => [], drawn: () => [] });`,
  "shell/viewport": `export const paneWidth = () => 0;`,
  "shell/popoutDesktop": `export const isPopoutWindow = () => false;`,
  "shell/listScroll": `export const keepListScroll = () => () => {};`,
  "shell/sendSaid": `export const sendSaid = () => {};`,
  "shell/InitialSync": `export const SyncChromeStatus = () => null, SyncOfflineBar = () => null;`,
  "attach/drag": `export const dragProps = () => ({});`,
  clipboard: `export const copyEntityId = () => {};`,
  model: `export const pastCountOf = () => 0;`,
  ui: `
    export const Ic = () => null, Pg = () => null, ProjectIcon = () => null;
    export const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));
    export const cap = (s) => (s ? s[0].toUpperCase() + s.slice(1) : "");`,
  CopyId: `export const CopyIdButton = (props) => (globalThis.__other.copies.push(props.kind), null);`,
  "thread/Composer": `export const Composer = () => null;`,
  "thread/ExecBadge": `
    import { createContext } from "solid-js";
    export const ExecEnvContext = createContext(null);
    export const makeExecEnv = () => null;
    export const ItemExecWhere = () => null;`,
  "outcome/Task": `export const TaskMenu = () => null, TaskPanel = () => null, proofText = () => "", when = () => "";`,
  "outcome/Long": `export const lines = (s) => s; export const LongText = () => null;`,
  "outcome/Priority": `export const PriorityInfo = () => null;`,
  "outcome/CheckIns": `
    export const CheckIns = () => null;
    export const useHiveWorkers = () => Object.assign(() => [], { held: () => 0 });`,
  "glance/Glance": `export const Notices = () => null, WaitingOnYou = () => null, WorkingNow = () => null;`,
};

const stubs = () => ({
  name: "other-tasks-stubs",
  enforce: "pre",
  async resolveId(source, importer, options) {
    if (!importer || !source.startsWith(".")) return null;
    const r = await this.resolve(source, importer, { ...options, skipSelf: true });
    const path = r?.id?.split("?")[0];
    if (!path?.startsWith(`${SRC}/`)) return null;
    const key = path.slice(SRC.length + 1).replace(/\.tsx?$/, "");
    return STUBS[key] === undefined ? null : `\0oth:${key}`;
  },
  load: (id) => (id.startsWith("\0oth:") ? STUBS[id.slice(5)] : null),
});

let src;
let out;
let app;
before(async () => {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  // The entry sits inside the app, and the bundle inside its node_modules, so what each imports resolves there.
  src = mkdtempSync(join(here, ".oth-ssr-src-"));
  out = mkdtempSync(join(APP, "node_modules", ".oth-ssr-"));
  writeFileSync(
    join(src, "entry.tsx"),
    `import { renderToString } from "@solidjs/web";
import { Project } from ${J(join(SRC, "project/Project.tsx"))};
import { Outcome } from ${J(join(SRC, "outcome/Outcome.tsx"))};
export const project = (id: string) => renderToString(() => <Project id={id} />, { manifest: {} as any });
export const outcome = (id: string, project: string) => renderToString(() => <Outcome id={id} project={project} />, { manifest: {} as any });
`,
  );
  await build({
    configFile: false,
    root: src,
    logLevel: "warn",
    plugins: [stubs(), solid()],
    resolve: { alias: SYNC_ALIAS },
    ssr: { noExternal: [/^@ui-sdk\//] },
    build: { ssr: join(src, "entry.tsx"), outDir: out, emptyOutDir: true, target: "node22", sourcemap: false },
  });
  writeFileSync(join(out, "package.json"), '{"type":"module"}\n');
  const entry = ["entry.mjs", "entry.js"].map((f) => join(out, f)).find((f) => existsSync(f));
  assert.ok(entry, "the server bundle was written");
  app = await import(pathToFileURL(entry).href);
});
after(() => {
  for (const dir of [out, src]) if (dir) rmSync(dir, { recursive: true, force: true });
});

// ------------------------------------------------------------------ a hub's tasks, and a device that reads them

let made = 0;
/** `n` open tasks in the project, in an outcome or (null) none; `claim`: at work, so a list draws them unfolded. */
const tasks = (n, outcome, more = {}) =>
  Array.from({ length: n }, () => ({ id: `itm_${++made}`, project: PRJ, outcome, title: `Task ${made}`, state: "open", holder: { kind: "none" }, ...more }));

/**
 * The hub's open tasks of the project in its own order (`hub`), those the working set holds before any page (`held`),
 * the hub's count of those in no outcome (`count`, null: it says none) and whether it pages them alone (`newer`).
 * `draw` draws a page as the device stands; `ready` lets the pages it asked for on its own come in.
 */
function device({ hub, held = [], newer = true, count = newer ? hub.filter((i) => !i.outcome).length : null }) {
  const copy = new Map(held.map((i) => [i.id, i]));
  const reads = [];
  const paging = P.createPaging({
    active: () => true,
    ready: () => true,
    epoch: () => 1,
    page: async (_kind, q) => {
      assert.ok(newer || !q.noOutcome, "an older hub is never asked for the tasks in no outcome alone");
      const list = hub.filter((i) => (q.noOutcome ? !i.outcome : !q.outcome || i.outcome === q.outcome));
      const from = Number(q.after ?? 0);
      const rows = list.slice(from, from + q.limit);
      await null; // Asked now, answered later, as over a line.
      const next = from + rows.length;
      reads.push(q.noOutcome ? "other" : "project");
      for (const i of rows) copy.set(i.id, i);
      return { rev: 1, rows: rows.map((row) => ({ kind: "item", row })), total: list.length, hasMore: next < list.length, nextCursor: next < list.length ? String(next) : null, held: true };
    },
  });
  const w = {
    newer,
    count,
    place: { project: PRJ, screen: { kind: "none" } },
    row: (kind) => (kind === "project" ? { id: PRJ, name: "Launch" } : kind === "outcome" ? { id: OUT, project: PRJ, title: "Ship it", state: "open" } : null),
    rows: (kind, spec) => (kind === "item" ? [...copy.values()] : kind === "outcome" && !spec.where.parent ? [{ id: OUT, project: PRJ, title: "Ship it", state: "open" }] : []),
    // As `sync.ts` has it, for one drawing: its state as the pages stand, the words and the press off the page's options.
    usePage(kind, query, opts = {}) {
      const q = query();
      w.pages.push({ q, opts });
      if (q) void paging.ensure(kind, q, opts.pages ? { pages: opts.pages } : {});
      const state = () => (q ? paging.state(kind, q) : P.IDLE);
      return { state, hasMore: () => P.offersMore(true, state(), opts.held?.() ?? 0), label: () => P.loadMoreLabel(state(), opts.held?.() ?? 0), more: () => {} };
    },
  };
  const settle = async () => {
    for (let n = 0; n < 200; n++) await Promise.resolve();
  };
  const draw = (id) => {
    Object.assign(w, { pages: [], asked: [], copies: [], place: { project: PRJ, screen: id ? { kind: "outcome", id } : { kind: "none" } } });
    globalThis.__other = w;
    const html = (id ? app.outcome(id, PRJ) : app.project(PRJ)).replace(/<!--.*?-->/g, "");
    return { html, text: html.replace(/<[^>]*>/g, " ").replace(/\s+/g, " "), pages: w.pages, asked: w.asked, copies: w.copies };
  };
  return {
    copy,
    reads,
    draw,
    /** Drawn, its own pages read, and drawn again as they left it. */
    async ready(id) {
      draw(id);
      await settle();
      return draw(id);
    },
    /** A press of the drawn page's "Load more", as `usePage` asks it: the pages it read. */
    async press({ pages: [{ q, opts }] }) {
      const before = reads.length;
      void paging.more("items", q, { atLeast: (opts.past ?? opts.held)() + 1 });
      await settle();
      return reads.slice(before);
    },
  };
}
const more = (drawn) => /Load more(?: · ([\d,]+))?/.exec(drawn.text)?.[0] ?? null;
const otherRow = (drawn) => /Other (\d+) of (\d+) active/.exec(drawn.text)?.slice(1).map(Number) ?? null;

// ------------------------------------------------------------------ the project's page

test("the project's page reads Other's own pages beside the project's, unless the hub counts none; its row says the hub's count", async () => {
  const hub = [...tasks(3, OUT), ...tasks(1, null, { claim: { thread: "thr_1" } }), ...tasks(2, null)];
  const at = device({ hub, count: 72 });
  const first = at.draw();
  assert.deepEqual(first.pages.map((p) => [p.q, p.opts.pages]), [[{ project: PRJ }, 4], [{ project: PRJ, noOutcome: true }, 4]]);
  assert.deepEqual(otherRow(first), [0, 72], "before any of them is read");
  assert.deepEqual(otherRow(await at.ready()), [1, 72], "how many are at work, of the hub's count");

  // None counted: nothing of Other's to read, and no row.
  const none = device({ hub: tasks(3, OUT) });
  const drawn = await none.ready();
  assert.deepEqual(drawn.pages.map((p) => p.q), [{ project: PRJ }, null]);
  assert.deepEqual(none.reads, ["project"]);
  assert.equal(otherRow(drawn), null);
  // Not said yet: read all the same.
  assert.deepEqual(device({ hub, count: null }).draw().pages.map((p) => p.q), [{ project: PRJ }, { project: PRJ, noOutcome: true }]);
  // Counted with nothing else to show: the Outcomes part is there for the row.
  assert.deepEqual(otherRow(device({ hub: [], count: 2 }).draw()), [0, 2]);
});

test("on an older hub the project's page reads the project's pages alone, and Other counts what the device holds", async () => {
  const at = device({ hub: [...tasks(3, OUT), ...tasks(1, null, { claim: { thread: "thr_1" } }), ...tasks(2, null, { state: "later" })], newer: false });
  const drawn = await at.ready();
  assert.deepEqual(drawn.pages.map((p) => p.q), [{ project: PRJ }, null]);
  assert.deepEqual(at.reads, ["project"]);
  assert.deepEqual(otherRow(drawn), [1, 3]);
  const held = drawn.pages[0].opts;
  assert.deepEqual([held.held(), held.past()], [6, 6], "a press reads past every one held");
});

test("over 200 tasks in no outcome behind the outcomes' own: a press reads one page of the project's, not as far as those", async () => {
  const at = device({ hub: [...tasks(1_000, OUT), ...tasks(260, null)] });
  let drawn = await at.ready();
  assert.equal(at.copy.size, 400, "the premise: four pages of each");
  assert.deepEqual([drawn.pages[0].opts.held(), drawn.pages[0].opts.past()], [400, 200]);
  assert.equal(more(drawn), "Load more · 860", "what is left is of all the page holds, Other's too");
  assert.deepEqual(await at.press(drawn), ["project"]);
  drawn = at.draw();
  assert.equal(more(drawn), "Load more · 810", "50 more");
  assert.deepEqual(await at.press(drawn), ["project"], "and one for the next");
  assert.equal(more(at.draw()), "Load more · 760");
});

test("a press still reads past the tasks the device held before any page, whichever pages brought them since", async () => {
  // No outcome's task: Other's pages are the project's own, and 260 of 400 were held already.
  const loose = tasks(400, null);
  const at = device({ hub: loose, held: loose.slice(0, 260) });
  const drawn = await at.ready();
  assert.deepEqual([drawn.pages[0].opts.held(), drawn.pages[0].opts.past()], [260, 260]);
  assert.equal(more(drawn), "Load more · 140");
  assert.deepEqual(await at.press(drawn), ["project", "project"], "the fifth page holds nothing new: on to the sixth");
  assert.equal(at.copy.size, 300);

  // An outcome's held, and Other's own behind them: past the first, never as far as the second.
  const own = tasks(500, OUT);
  const mixed = device({ hub: [...own, ...tasks(260, null)], held: own.slice(0, 260) });
  const both = await mixed.ready();
  assert.deepEqual([both.pages[0].opts.held(), both.pages[0].opts.past()], [460, 260]);
  assert.deepEqual(await mixed.press(both), ["project", "project"]);
});

test("a task closed since a page brought it is held no longer, and is not taken off what a press reads past", async () => {
  const hub = [...tasks(300, OUT), ...tasks(60, null)];
  const at = device({ hub });
  await at.ready();
  for (const i of hub.slice(300, 310)) at.copy.delete(i.id);
  const { held, past } = at.draw().pages[0].opts;
  assert.deepEqual([held(), past()], [250, 200]);
});

test("Load more goes once every task is held, by whichever pages they came", async () => {
  // 200 of the outcomes' and the 30 in no outcome: all there are, though the project's own pages hold more.
  const at = device({ hub: [...tasks(200, OUT), ...tasks(30, null)] });
  const drawn = await at.ready();
  assert.equal(at.copy.size, 230);
  assert.equal(more(drawn), null);
  // One more task than is held: offered, and it says so.
  const one = device({ hub: [...tasks(201, OUT), ...tasks(30, null)] });
  assert.equal(more(await one.ready()), "Load more · 1");
});

// ------------------------------------------------------------------ Other's own page

const doing = { claim: { thread: "thr_1" } };
/** Outcome-only chrome a drawn page has: its ID to copy, its menu. */
const chrome = (drawn) => ({ id: drawn.copies.includes("outcome"), menu: /aria-label="More"/.test(drawn.html) });
const outcomesAsked = (drawn) => drawn.asked.filter(([kind, key]) => kind === "outcome" && key !== null).map(([, key]) => key);

test("Other pages its own tasks and counts them alone; on an older hub, the project's pages and every task it owes", async () => {
  const hub = [...tasks(3, OUT, doing), ...tasks(2, null, doing)];
  for (const [newer, q, held] of [[true, { project: PRJ, noOutcome: true }, 2], [false, { project: PRJ }, 5]]) {
    const at = device({ hub, held: hub, newer });
    const drawn = await at.ready("other");
    const why = newer ? "a newer hub" : "an older one";
    assert.deepEqual(drawn.pages.map((p) => [p.q, p.opts.pages]), [[q, 4]], `${why}: never \`outcome: "other"\``);
    assert.equal(drawn.pages[0].opts.held(), held, why);
    assert.deepEqual(outcomesAsked(drawn), [], `${why}: no outcome's row is asked for`);
    assert.match(drawn.html, /<h1[^>]*>\s*Other\s*<\/h1>/, why);
    for (const i of hub) assert.equal(drawn.html.includes(`>${i.title}<`), !i.outcome, `${why}: ${i.title}`);
    assert.deepEqual(chrome(drawn), { id: false, menu: false }, `${why}: nothing of an outcome's own`);
  }
});

test("an outcome beside it: its own pages, its row and its chrome", async () => {
  const hub = [...tasks(3, OUT, doing), ...tasks(2, null, doing)];
  for (const newer of [true, false]) {
    const drawn = await device({ hub, held: hub, newer }).ready(OUT);
    assert.deepEqual(drawn.pages.map((p) => p.q), [{ project: PRJ, outcome: OUT }]);
    assert.equal(drawn.pages[0].opts.held(), 3);
    assert.deepEqual(outcomesAsked(drawn), [OUT]);
    assert.match(drawn.html, /<h1[^>]*>\s*Ship it\s*<\/h1>/);
    for (const i of hub) assert.equal(drawn.html.includes(`>${i.title}<`), !!i.outcome, i.title);
    assert.deepEqual(chrome(drawn), { id: true, menu: true }, "the premise of Other's having none");
  }
});

test("an outcome's id the hub cannot parse (a hand-typed link) asks it for nothing", () => {
  for (const id of ["others", "out_bad", "Other"]) {
    const drawn = device({ hub: tasks(2, null) }).draw(id);
    assert.deepEqual([drawn.pages.map((p) => p.q), outcomesAsked(drawn)], [[null], []], id);
  }
});
