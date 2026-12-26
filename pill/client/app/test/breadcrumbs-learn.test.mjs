// What a trail learns of the threads above it that this device does not hold (wiki ux/structured-breadcrumbs, "resolver";
// `shell/useTrail.ts`, `shell/breadcrumbs.ts` `learnAbove`): one read for each lineage it spans, never one lineage's answer
// taken for another's; a thread here after all, over "gone"; what started a topmost one kept; and an answer that comes
// after the app moved to another hub, dropped. The hub is stood in for: `asked` what was read, answered by hand.

import { test } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";

globalThis.location = { hash: "#/" };
globalThis.history = { state: null, length: 1, pushState() {}, replaceState() {}, go() {} };
globalThis.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
// Solid's browser build: the server's runs no effect.
const SOLID = pathToFileURL(resolve(dirname(fileURLToPath(import.meta.url)), "../node_modules/solid-js/dist/solid.js")).href;
const { createRoot, flush } = await import(SOLID);

/** The device's copy (`rows`), the hub's threads by id (`hub`), and what was asked of it. */
const w = (globalThis.__w = { rows: {}, hub: {}, asked: [], byId: [], answers: new Map() });
w.the = {
  view() {},
  list: () => [],
  row: (kind, id) => w.rows[`${kind} ${id}`],
  watchRow: (kind, id, fn) => (fn(w.rows[`${kind} ${id}`] ?? null, false), () => {}),
  workingSetActive: true,
  fetchThreads: async (ids) => (w.byId.push(...ids), ids.flatMap((id) => w.hub[id] ?? [])),
};
w.above = (id) => {
  w.asked.push(id);
  return new Promise((done, failed) => w.answers.set(id, { done, failed }));
};
const STUBS = {
  "solid-js": `import { createEffect, createMemo, createSignal, flush, getObserver, onCleanup, runWithOwner, untrack } from ${JSON.stringify(SOLID)};`,
  "./sync": "const the = () => globalThis.__w.the, warm = () => {};",
  "../sync": "const the = () => globalThis.__w.the, link = () => 'on', threadsAbove = (id) => globalThis.__w.above(id), useRows = () => () => [];",
  "./popoutDesktop": "const isPopoutWindow = () => false;",
  "./SidebarResize": "const sidebarOff = () => true;",
};
const X = "prj_x";
const thr = (id) => ({ project: X, screen: { kind: "thread", id } });
const ask = (id) => ({ project: X, screen: { kind: "needs", ask: id } });
const row = (id, parent, more = {}) => ({ id, title: id.toUpperCase(), project: X, ...(parent ? { parent: { thread: parent } } : {}), ...more });
/** A thread as `threads.index` says it. */
const entry = (id, parent = null, origin_kind = "member") => ({ thread: id, project: X, current: { title: id.toUpperCase() }, lineage: { parent, origin_kind } });
const settle = async () => {
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
  flush();
};

/** The app's modules afresh, and the trail of `p` opened under `under`, drawn as a header draws it. */
async function drawn(p, under, rows, hub = {}) {
  Object.assign(w, { rows, hub, asked: [], byId: [] });
  w.answers.clear();
  const [T, B, R, H] = await loadMany(["shell/useTrail", "shell/breadcrumbs", "route", "shell/hubSwitch"], STUBS);
  let trail;
  let dispose;
  createRoot((stop) => {
    dispose = stop;
    R.go(p, { under });
    flush();
    trail = T.useTrail();
  });
  flush();
  return { T, B, R, H, dispose, says: () => (flush(), trail.all().map((c) => c.label)) };
}
/** Pill › T0 › C › Ask A › D: the ask's thread and those above it are one lineage, the discussion of it another. */
const TWO = () => ({ "project prj_x": { id: X, name: "Pill" }, "ask A": { id: "A", title: "Ask A", thread: "c", state: "open" }, "thread d": row("d", null, { ask: "A" }), "thread c": row("c", "t0"), "thread t0": row("t0") });
const UNDER = { at: ask("A"), under: { at: thr("c") } };

test("a trail through an ask spans two lineages: the hub is asked of the ask's own, and no real thread is taken for gone", async () => {
  const rows = TWO();
  delete rows["thread t0"];
  const t = await drawn(thr("d"), UNDER, rows);
  assert.deepEqual(t.says(), ["Pill", "Thread", "C", "Ask A"]);
  assert.deepEqual(w.asked, ["c"], "asked of C, whose parent is missing, never of D");
  w.answers.get("c").done([entry("t0")]);
  await settle();
  assert.deepEqual(t.says(), ["Pill", "T0", "C", "Ask A"], "named in place, none lost");
  t.dispose();
});

test("the raising thread itself not here: read by its own id, those above it with it", async () => {
  const rows = TWO();
  delete rows["thread t0"];
  delete rows["thread c"];
  const t = await drawn(thr("d"), UNDER, rows, { c: [row("c", "t0")] });
  assert.deepEqual(t.says(), ["Pill", "Thread", "Ask A"]);
  assert.deepEqual(w.asked, ["c"]);
  w.answers.get("c").done([entry("t0")]);
  await settle();
  assert.deepEqual(t.says(), ["Pill", "T0", "C", "Ask A"]);
  t.dispose();
});

test("a thread missing in each lineage: one read for each, neither's answer said of the other, none asked twice", async () => {
  const rows = TWO();
  delete rows["thread t0"];
  delete rows["thread d"];
  const t = await drawn(thr("d"), UNDER, rows, { d: [row("d", null, { ask: "A" })] });
  assert.deepEqual(w.asked, ["d", "c"]);
  w.answers.get("d").done([]);
  await settle();
  assert.deepEqual(t.says(), ["Pill", "Thread", "C", "Ask A"], "D's empty lineage says nothing of T0");
  assert.deepEqual(w.asked, ["d", "c"], "C's read is still on its way: not asked again");
  w.answers.get("c").done([entry("t0")]);
  await settle();
  assert.deepEqual(t.says(), ["Pill", "T0", "C", "Ask A"]);
  assert.deepEqual(w.asked, ["d", "c"]);
  t.dispose();
});

test("what is missing changes while a read is on its way: asked about in its turn, never left as a bare Thread", async () => {
  // D not here yet; its row comes from the device first, and says it began in another project's thread.
  const t = await drawn(thr("d"), null, {}, { o: [{ ...row("o"), project: "prj_y" }] });
  assert.deepEqual(w.asked, ["d"]);
  const first = w.answers.get("d");
  t.B.learnAbove([row("d", null, { origin: { kind: "thread", thread: "o" } })], []);
  flush();
  assert.deepEqual(t.says(), ["Project", "Thread"]);
  assert.deepEqual(w.asked, ["d", "d"], "the same thread, for what is missing now");
  first.done([]);
  w.answers.get("d").done([]);
  await settle();
  assert.deepEqual([t.says(), t.B.liveRows.gone("o")], [["Project"], false]);
  t.dispose();
});

test("the raising thread never held here, and its own parent gone from the hub: read, then left out", async () => {
  const rows = TWO();
  delete rows["thread t0"];
  delete rows["thread c"];
  const t = await drawn(thr("d"), UNDER, rows, { c: [row("c", "t0")] });
  w.answers.get("c").done([]);
  await settle();
  assert.deepEqual(w.asked, ["c", "c"], "its row names a parent nothing was asked about yet");
  w.answers.get("c").done([]);
  await settle();
  assert.deepEqual([t.says(), t.B.liveRows.gone("t0")], [["Pill", "C", "Ask A"], true]);
  assert.deepEqual(w.asked, ["c", "c"], "and no more after that");
  t.dispose();
});

test("gone once the hub leaves it out and its own read finds nothing; back in the trail as its row comes to the device", async () => {
  const rows = { "thread c": row("c", "b"), "thread b": undefined };
  const t = await drawn(thr("c"), null, rows);
  assert.deepEqual(t.says(), ["Project", "Thread"]);
  w.answers.get("c").done([]);
  await settle();
  assert.deepEqual([t.says(), w.byId, t.B.liveRows.gone("b")], [["Project"], ["b"], true]);
  // Held now (opened by its address, synced): real, whatever was said of it before.
  w.rows["thread b"] = row("b", "a");
  w.rows["thread a"] = row("a");
  assert.deepEqual(t.B.trailOf(thr("c"), null, t.B.liveRows).map((c) => c.label), ["Project", "A", "B"]);
  t.dispose();
});

test("a discussion begun in another project's thread: that thread is there, only never above it, so it is not gone", async () => {
  const t = await drawn(thr("d"), null, { "thread d": row("d", null, { origin: { kind: "thread", thread: "o" } }) });
  assert.deepEqual(t.says(), ["Project", "Thread"], "as far as this device knows");
  w.hub.o = [{ ...row("o"), project: "prj_y" }];
  w.answers.get("d").done([]);
  await settle();
  assert.deepEqual([t.says(), t.B.liveRows.gone("o")], [["Project"], false]);
  t.dispose();
});

test("a topmost thread a routine or a contact started, learned from the hub, still stands under it", async () => {
  for (const [kind, more, want] of [
    ["routine", { origin: { kind: "routine", routine: "rtn_1" } }, ["Project", "Routines", "Routine", "A"]],
    ["channel", { origin: { kind: "channel", contact: "ctc_1" } }, ["Assistant", "Contact", "A"]],
    ["member", {}, ["Project", "A"]],
  ]) {
    const t = await drawn(thr("b"), null, { "thread b": row("b", "a") });
    w.hub.a = [row("a", null, more)];
    w.answers.get("b").done([entry("a", null, kind)]);
    await settle();
    assert.deepEqual(t.says(), want, kind);
    assert.deepEqual(w.byId, kind === "member" ? [] : ["a"], "read by its id only where its start names something");
    t.dispose();
  }
});

test("an answer that comes after the app moved to another hub says nothing there: no row, no name, nothing gone", async () => {
  const t = await drawn(thr("c"), null, { "thread c": row("c", "b") });
  const first = w.answers.get("c");
  t.H.hubSwitched();
  flush();
  assert.deepEqual(w.asked, ["c", "c"], "the new hub is asked for itself, the old read still on its way or not");
  first.done([entry("b", "a"), entry("a")]);
  await settle();
  assert.deepEqual([t.says(), t.B.liveRows.row("thread", "b") ?? null, t.B.liveRows.saidName(thr("b"))], [["Project", "Thread"], null, ""]);
  w.answers.get("c").done([entry("b")]);
  await settle();
  assert.deepEqual(t.says(), ["Project", "B"], "the new hub's own answer");
  t.dispose();
  // Between its two reads: the threads above came, the missing one's own read had not.
  const u = await drawn(thr("c"), null, { "thread c": row("c", "b") });
  let own;
  w.the.fetchThreads = () => new Promise((done) => (own = done));
  try {
    w.answers.get("c").done([]);
    await settle();
    u.H.hubSwitched();
    own([]);
    await settle();
    assert.equal(u.B.liveRows.gone("b"), false, "never gone on a hub that was not asked");
  } finally {
    w.the.fetchThreads = async (ids) => (w.byId.push(...ids), ids.flatMap((id) => w.hub[id] ?? []));
    u.dispose();
  }
});
