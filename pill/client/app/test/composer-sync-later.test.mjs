// When the composer's sync is fetched and started (`composerSyncLater.ts`): once, in its turn after the launch or when the
// hub comes to offer it, and never after this device signed out. That no launch asks for it, and that it is the first to
// come after one, is boot-launch.test.mjs's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const { createRoot, createSignal, flush } = await import(SOLID);
const wipes = (globalThis.__syncLaterWiped = new Set());
const { startsOnce, syncSlot } = await load("composerSyncLater", {
  "solid-js": `import { createEffect, createMemo, untrack } from ${JSON.stringify(SOLID)};`,
  "./drafts": "const onDraftsWiped = (fn) => (globalThis.__syncLaterWiped.add(fn), () => {});",
  "./features": "const hasFeature = () => false;",
});
const { ahead } = await load("shell/ahead");

/** A chunk that comes as `come` is called, with how often it was asked for and started. */
function chunk() {
  const said = { asked: 0, started: 0 };
  let come;
  const load = () => (said.asked++, new Promise((r) => (come = () => r({ startComposerSync: () => void said.started++ }))));
  return { said, load, come: () => come() };
}

test("offered, it is fetched and started once, however often it is offered", async () => {
  const c = chunk();
  const sync = startsOnce(c.load);
  assert.deepEqual(c.said, { asked: 0, started: 0 });
  const first = sync.offered();
  await sync.offered();
  assert.deepEqual(c.said, { asked: 1, started: 0 });
  c.come();
  await first;
  await sync.offered();
  assert.deepEqual(c.said, { asked: 1, started: 1 });
});

test("signed out first, it is never fetched; signed out as it is on its way, never started", async () => {
  const c = chunk();
  const sync = startsOnce(c.load);
  sync.wiped();
  await sync.offered();
  assert.deepEqual(c.said, { asked: 0, started: 0 });

  const late = chunk();
  const other = startsOnce(late.load);
  const going = other.offered();
  other.wiped();
  late.come();
  await going;
  assert.deepEqual(late.said, { asked: 1, started: 0 });
});

/** The place in the first wave over a chunk, on a hub that offers it or not (`offer`), mounted as the app is drawn. */
function slotOf(offers, load) {
  const c = chunk();
  const [offered, setOffered] = createSignal(offers);
  const slot = syncSlot(load ?? c.load, offered);
  wipes.clear();
  let gone;
  createRoot((dispose) => ((gone = dispose), slot.mount()));
  flush();
  return { ...c, ...slot, gone, offer: (on) => (setOffered(on), flush()), wipe: () => wipes.forEach((fn) => fn()) };
}
const tick = () => new Promise((r) => setImmediate(r));

test("offered: nothing before its turn; in its turn fetched and started once, the part after it waiting for that", async () => {
  const s = slotOf(true);
  await tick();
  assert.deepEqual([s.said, s.part.here()], [{ asked: 0, started: 0 }, false], "offered alone, before its turn");
  let done = false;
  const turn = s.part.preload().then(() => (done = true));
  flush();
  await tick();
  assert.deepEqual([s.said, done], [{ asked: 1, started: 0 }, false]);
  s.come();
  await turn;
  assert.deepEqual(s.said, { asked: 1, started: 1 });
  flush();
  assert.equal(s.part.here(), true);
  // Asked for again, or offered again (the line lost and back): the same one.
  await s.part.preload();
  s.offer(false);
  s.offer(true);
  await tick();
  assert.deepEqual(s.said, { asked: 1, started: 1 });
  s.gone();
});

test("not offered: its turn fetches nothing and holds up none; offered later, it is fetched and started then", async () => {
  const s = slotOf(false);
  await s.part.preload();
  flush();
  await tick();
  assert.deepEqual([s.said, s.part.here()], [{ asked: 0, started: 0 }, true]);
  s.offer(true);
  await tick();
  assert.equal(s.said.asked, 1);
  s.come();
  await tick();
  assert.deepEqual(s.said, { asked: 1, started: 1 });
  s.gone();
});

test("signed out before its turn, never fetched, offered again or not; signed out as it is on its way, never started", async () => {
  const s = slotOf(true);
  s.wipe();
  await s.part.preload();
  s.offer(false);
  s.offer(true);
  await tick();
  assert.deepEqual(s.said, { asked: 0, started: 0 });
  s.gone();

  const late = slotOf(true);
  const turn = late.part.preload();
  flush();
  late.wipe();
  late.come();
  await turn;
  await tick();
  assert.deepEqual(late.said, { asked: 1, started: 0 });
  late.gone();
});

test("drafts wiped while the page was still the sign-in page stop nothing: signed in with no reload, it starts", async () => {
  const c = chunk();
  const slot = syncSlot(c.load, () => true);
  wipes.forEach((fn) => fn());
  wipes.clear();
  createRoot(() => slot.mount());
  const turn = slot.part.preload();
  c.come();
  await turn;
  assert.deepEqual(c.said, { asked: 1, started: 1 });
});

test("first in the wave, a chunk that fails to come is said, and the part after it still comes", async (t) => {
  const said = t.mock.method(console, "error", () => {});
  const s = slotOf(true, () => Promise.reject(new Error("no chunk")));
  let next = 0;
  const wave = ahead({ soon: () => [s.part, { here: () => false, preload: async () => void next++ }], later: () => [], test: true, settled: () => true, painted: async () => {} });
  wave.start();
  await wave.soonIn;
  assert.equal(next, 1);
  assert.ok(said.mock.callCount() >= 1);
  s.gone();
});

/** A slot whose chunk never comes, on a hub whose every status is a new one (`status`), as the engine's are. */
function failing(t, features) {
  t.mock.method(console, "error", () => {});
  let asked = 0;
  const [status, setStatus] = createSignal({ features });
  const slot = syncSlot(() => (asked++, Promise.reject(new TypeError("Failed to fetch dynamically imported module"))), () => status().features.includes("synced_drafts"));
  wipes.clear();
  let gone;
  createRoot((dispose) => ((gone = dispose), slot.mount()));
  flush();
  const says = async (f) => (setStatus({ features: f }), flush(), await tick());
  return { ...slot, says, asked: () => asked, gone };
}

test("one that fails to come in its turn is asked for once, however many times the hub says its status; again only as it is offered anew", async (t) => {
  const s = failing(t, ["synced_drafts"]);
  await s.part.preload();
  flush();
  await tick();
  assert.equal(s.asked(), 1, "its turn alone, not once more as the page takes in that it came");
  for (let i = 0; i < 20; i++) await s.says(["synced_drafts"]);
  assert.equal(s.asked(), 1);
  await s.says([]);
  await s.says(["synced_drafts"]);
  assert.equal(s.asked(), 2);
  for (let i = 0; i < 20; i++) await s.says(["synced_drafts"]);
  assert.equal(s.asked(), 2);
  s.gone();
});

test("one that fails to come once the hub offers it, after its turn: asked for once too", async (t) => {
  const s = failing(t, []);
  await s.part.preload();
  for (let i = 0; i < 5; i++) await s.says([]);
  assert.equal(s.asked(), 0);
  for (let i = 0; i < 20; i++) await s.says(["synced_drafts"]);
  assert.equal(s.asked(), 1);
  s.gone();
});

test("one that did not come is fetched again the next time it is offered, and started once", async () => {
  const c = chunk();
  let down = true;
  const sync = startsOnce(() => (down ? (c.said.asked++, Promise.reject(new TypeError("Failed to fetch dynamically imported module"))) : c.load()));
  await assert.rejects(sync.offered(), /Failed to fetch/, "told, as ever");
  down = false;
  const again = sync.offered();
  await sync.offered();
  assert.deepEqual(c.said, { asked: 2, started: 0 }, "once while it is on its way");
  c.come();
  await again;
  await sync.offered();
  assert.deepEqual(c.said, { asked: 2, started: 1 });
});

test("one that did not come, and this device signed out since: never fetched again, nor started", async () => {
  let asked = 0;
  const sync = startsOnce(() => (asked++, Promise.reject(new Error("offline"))));
  await assert.rejects(sync.offered());
  sync.wiped();
  await sync.offered();
  assert.equal(asked, 1);
});

test("one that came and threw as it started is not started a second time", async () => {
  let started = 0;
  const sync = startsOnce(async () => ({
    startComposerSync: () => {
      started++;
      throw new Error("half started");
    },
  }));
  await assert.rejects(sync.offered(), /half started/);
  await sync.offered();
  assert.equal(started, 1);
});
