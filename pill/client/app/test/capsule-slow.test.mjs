// A device too slow for capsules (`craft/stage.ts`): how its frames tell, and what becomes of the one on screen then. The
// real stage, ring and clock on a clock of the test's own, with the drawing itself (`craft/engine.ts`) stood in for: how
// long a frame takes is what each test says. Runs with no browser and no hub. The sheet over it is in capsules-live.

import { test, after, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const J = JSON.stringify;
const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const ENGINE = `
  const e = globalThis.__engine;
  export const canDraw = () => !e.slow && e.ready;
  export const ready = () => e.ready;
  export const tooSlow = () => void (e.slow = true);
  export const behind = () => !!e.behind;
  export const share = () => 1;
  export const warm = (then) => then();
  export const drained = async () => (e.asked++, typeof e.drain === "function" ? e.drain(e.draws.at(-1)) : e.drain);
  export const draw = (cv, scene, look, spp, band) => !e.fails && (e.draws.push({ at: performance.now(), cv, caps: scene.caps.length, spp, band, width: cv.width, height: cv.height, cap: scene.caps[0] }), e.hold?.(e.draws.at(-1)), true);
`;

const server = await createServer({
  configFile: false,
  root: APP,
  logLevel: "error",
  appType: "custom",
  // What this test loads alone is scanned for dependencies, not every lab's page (Vite's default, which fails on their styles).
  optimizeDeps: { entries: ["src/craft/stage.ts", "src/craft/ring.ts", "src/home/capPose.ts"] },
  server: { middlewareMode: true, hmr: false, ws: false },
  plugins: [{ name: "engine-stood-in-for", enforce: "pre", load: (id) => (id.split("?")[0].endsWith("/src/craft/engine.ts") ? ENGINE : null) }],
  resolve: { alias: SYNC_ALIAS },
  ssr: { noExternal: true },
  css: { postcss: { plugins: [] } },
});
after(() => server.close());

// ── A page, as far as a stage asks for one ──────────────────────────────────────────────────────────────────────────
let now = 0;
let frames = [];
let heard = {};
let visible = "visible";
/** How long the page takes to have a turn with nothing drawn (ms); `held`: none is had until each of these is called. */
let turn = () => 0;
let held = null;
/** A canvas; `shown`: each picture put on it whole, from another. */
const canvas = () => {
  const cv = { width: 0, height: 0, parentElement: null, shown: [], getContext: () => ({ drawImage: (from) => cv.shown.push({ from, at: now }) }) };
  return cv;
};
const put = (name, value) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
put("performance", { now: () => now });
put("devicePixelRatio", 2);
put("requestAnimationFrame", (f) => frames.push(f));
put("cancelAnimationFrame", () => {});
put("MessageChannel", class {
  port1 = { onmessage: null, close() {} };
  port2 = {
    postMessage: () => {
      const had = () => ((now += turn()), this.port1.onmessage({}));
      if (held) held.push(had);
      else void Promise.resolve().then(had);
    },
  };
});
put("MutationObserver", class {
  constructor(f) { globalThis.__themed = f; }
  observe() {}
  disconnect() {}
});
put("IntersectionObserver", class {
  constructor(f) { globalThis.__seen = (on) => f([{ isIntersecting: on }]); }
  observe() {}
  disconnect() {}
});
put("getComputedStyle", () => ({ backgroundColor: "", getPropertyValue: () => "#121311" }));
put("document", {
  documentElement: { dataset: {} },
  createElement: canvas,
  addEventListener: (type, f) => (heard[type] = f),
  removeEventListener: () => {},
  get visibilityState() { return visible; },
});

/** The page draws a frame, `ms` after the one before. */
function frame(ms) {
  now += ms;
  const due = frames;
  frames = [];
  for (const f of due) f(now);
}
/** Frames, each as long as `ms` says, until none is asked for or `most` have been. How many there were. */
function play(ms, most) {
  let n = 0;
  while (frames.length && n < most) frame(typeof ms === "function" ? ms(n) : ms), n++;
  return n;
}
/** Left alone, a frame every 16 ms, until none is asked for. */
function quiet() {
  play(16, 5000);
  assert.equal(frames.length, 0, "it is still");
}
const settled = async () => { for (let i = 0; i < 50; i++) await null; };

let S, R, P;
beforeEach(async () => {
  // Each test on a page just loaded: what a device was found to be is kept for as long as one is open.
  server.moduleGraph.invalidateAll();
  now = 1000;
  [frames, heard, visible, turn, held] = [[], {}, "visible", () => 0, null];
  globalThis.__engine = { slow: false, ready: true, fails: false, draws: [], drain: 0, asked: 0 };
  S = await server.ssrLoadModule("/src/craft/stage.ts");
  R = await server.ssrLoadModule("/src/craft/ring.ts");
  P = await server.ssrLoadModule("/src/home/capPose.ts");
});
const e = () => globalThis.__engine;
/** The New project ring, going round, on a stage the size it has there. */
function ring(o = {}) {
  const r = new R.Ring();
  const cv = canvas();
  return { r, cv, stage: new S.Stage(cv, W, H, (dt) => r.play(dt), { rest: () => r.rest(), ...o }) };
}
/** Plays until the device is found too slow; how many frames that took, or null after `most`. */
function found(ms, most = 2000) {
  for (let n = 1; n <= most; n++) {
    if (!frames.length) return null;
    frame(typeof ms === "function" ? ms(n) : ms);
    if (e().slow) return n;
  }
  return null;
}

/** The ring's stage as it is drawn there: its size in points; pixels a point at its lightest, and clean. */
const [W, H, LIGHT, CLEAN] = [560, 200, 1.2, 2];
/** Looks, in millions, of one whole picture. */
const looks = (dpr, spp) => (W * dpr * H * dpr * spp) / 1e6;
/**
 * What was drawn from the `n`th drawing on is one light picture on the ring's own canvas and then a clean one, `spp`
 * looks a pixel: beside it, from the top, a band a frame, every row once, and shown the once, whole.
 */
function sharpened(cv, n, shown, spp, [w, h] = [W, H]) {
  const [light, ...bands] = e().draws.slice(n);
  assert.deepEqual([light.cv === cv, light.spp, light.band, light.width], [true, 1, undefined, w * LIGHT], "light at once");
  assert.ok(bands.length > 1, "band by band");
  let row = 0;
  for (const b of bands) {
    assert.ok(b.cv === bands[0].cv && b.cv !== cv, "beside what is on screen");
    assert.deepEqual([b.spp, b.band[0], b.width, b.height], [spp, row, w * CLEAN, h * CLEAN]);
    row += b.band[1];
  }
  assert.equal(row, h * CLEAN, "all of it");
  assert.equal(new Set(bands.map((b) => b.at)).size, bands.length, "one a frame");
  assert.deepEqual(cv.shown.slice(shown).map((s) => [s.from === bands[0].cv, s.at]), [[true, bands.at(-1).at]], "shown once, whole");
  assert.deepEqual([cv.width, cv.height], [w * CLEAN, h * CLEAN]);
}
/** What was drawn from the `n`th drawing on is one whole picture, and then a finer one over it, band by band from the top. */
function wholeThenFiner(cv, n) {
  const [whole, ...bands] = e().draws.slice(n);
  assert.deepEqual([whole.cv === cv, whole.band], [true, undefined], "whole");
  let row = 0;
  for (const b of bands) {
    assert.deepEqual([b.cv === cv, b.band?.[0]], [true, row], "finer, from the top");
    row += b.band[1];
  }
  assert.equal(row, H * 2, "all of it");
}
/** A ring on a device found too slow, named, and part of the way through being drawn clean; `half`: the last band of it. */
function halfway() {
  const it = ring();
  found(1000);
  quiet();
  it.r.call("Harbour");
  it.stage.wake();
  play(16, 60);
  const half = e().draws.at(-1);
  assert.ok(half.band && half.band[0] + half.band[1] < half.height, "part of the way");
  return { ...it, half };
}

// ── How it is told ──────────────────────────────────────────────────────────────────────────────────────────────────
for (const ms of [401, 1000, 3000]) test(`every frame ${ms} ms: pictures within a dozen frames`, () => {
  ring();
  const n = found(ms);
  assert.ok(n && n <= 12, `found after ${n}`);
});

test("frames from 0.2 to 3 s, as a Chrome that draws in software has them: pictures", () => {
  ring();
  const n = found((i) => [200, 3000, 450, 220, 1200, 300][i % 6]);
  assert.ok(n && n <= 24, `found after ${n}`);
});

test("frames of 60 ms: pictures, as ever", () => {
  ring();
  const n = found(60);
  assert.ok(n && n <= 45, `found after ${n}`);
});

test("one long wait now and then among frames in time turns nothing off, nor draws it rougher", () => {
  ring();
  play((i) => (i % 10 === 9 ? 2500 : 16), 200);
  assert.equal(e().slow, false);
  assert.equal(e().draws.at(-1).spp, e().draws[0].spp);
});

test("one hiccup, a late frame and then a long one, draws it no rougher", () => {
  ring();
  play(16, 10);
  for (const ms of [60, 450]) frame(ms);
  play(16, 5);
  assert.equal(e().draws.at(-1).spp, e().draws[0].spp);
});

test("two long ones on end: at its roughest from the next frame", () => {
  ring();
  play(16, 10);
  for (const ms of [450, 450, 16]) frame(ms);
  assert.equal(e().draws.at(-1).spp, 1);
});

test("long waits in a row while the page is busy, then frames in time: still drawn", () => {
  ring();
  play((i) => (i >= 20 && i < 24 ? 700 : 16), 200);
  assert.equal(e().slow, false);
});

// Each comes after a frame of 60 ms, slow enough that a stall straight after it would be the drawing's; and between two
// long ones, which are not two on end.
for (const [what, away] of [
  ["a page that was away", () => {
    visible = "hidden";
    heard.visibilitychange();
    now += 5000;
    visible = "visible";
    heard.visibilitychange();
  }],
  ["a ring that was out of sight", () => {
    globalThis.__seen(false);
    frame(5000);
    globalThis.__seen(true);
  }],
]) test(`${what}: the time is no frame's`, () => {
  ring();
  play(16, 10);
  for (let i = 0; i < 20; i++) {
    frame(60);
    away();
    play(16, 6);
  }
  assert.equal(e().slow, false);
  assert.equal(e().draws.at(-1).spp, e().draws[0].spp, "nor is it drawn rougher for it");
  frame(450);
  away();
  for (const ms of [16, 450, 16]) frame(ms);
  assert.equal(e().draws.at(-1).spp, e().draws[0].spp, "nor for a long frame to either side of it");
});

test("where the page is busy meanwhile (the first sync), no frame counts", () => {
  ring({ busy: true });
  assert.equal(found(1000, 60), null);
});

// ── What becomes of the one on screen ───────────────────────────────────────────────────────────────────────────────
test("the ring on screen comes to rest at once, on the one in front: a light drawing, a clean one, then no frame", () => {
  const { r, cv } = ring();
  assert.ok(found(1000));
  const [n, shown] = [e().draws.length, cv.shown.length];
  const front = r.finish.id;
  const told = [];
  r.onPick = (f) => told.push(f.id);
  quiet();
  sharpened(cv, n, shown, 2);
  assert.equal(r.near.x, 0);
  assert.equal(r.rise.x, 1, "all of it is there");
  assert.equal(r.angle.x, r.angle.to, "the one in front is square to the front");
  assert.deepEqual([r.finish.id, told], [front, []], "the one that was in front, and no other on the way");
});

test("then a name typed on it is there in one drawing, lying in front, and clean once left alone; and taken off again", () => {
  const { r, cv, stage } = ring();
  found(1000);
  quiet();
  for (const [name, near] of [["Spring catalogue", 1], ["", 0]]) {
    const [n, shown] = [e().draws.length, cv.shown.length];
    r.call(name);
    stage.wake();
    frame(16);
    assert.equal(e().draws.length, n + 1, `${J(name)}: in the next frame`);
    assert.equal(r.near.x, near);
    quiet();
    sharpened(cv, n, shown, 2);
  }
});

test("letters typed one after another: each is a light drawing, and nothing is drawn clean within 300 ms of the last", () => {
  const { r, cv, stage } = ring();
  found(1000);
  quiet();
  const [n, shown] = [e().draws.length, cv.shown.length];
  let name = "";
  for (const letter of "Harbour") {
    r.call((name += letter));
    stage.wake();
    play(16, 11);
  }
  assert.deepEqual(e().draws.slice(n).map((d) => [d.cv === cv, d.spp, d.band]), Array(7).fill([true, 1, undefined]));
  const last = e().draws.at(-1).at;
  quiet();
  const first = e().draws.find((d) => d.band && d.at > last).at;
  assert.ok(first - last >= 300 && first - last < 300 + 2 * 16, `${first - last} ms after`);
  sharpened(cv, n + 6, shown, 2);
});

for (const [what, wake] of [
  ["a letter", ({ r, stage }) => (r.call("Harbour w"), stage.wake())],
  ["another theme", () => globalThis.__themed()],
  ["another size", ({ stage }) => (stage.size(W, H - 40), stage.size(W, H))],
  ["a finger, put down and lifted", ({ r, stage }) => (r.grab(), stage.wake(), frame(16), r.free(), stage.wake())],
]) test(`${what} while it is being drawn clean: that one is dropped, never shown, and it is begun again`, () => {
  const it = halfway();
  const { cv, half } = it;
  const shown = cv.shown.length;
  wake(it);
  frame(16);
  const n = e().draws.length - 1;
  quiet();
  sharpened(cv, n, shown, 2);
  assert.ok(e().draws.at(-1).cv !== half.cv, "on a canvas of its own");
});

test("taken off the page while it is being drawn clean: no more of it is drawn, and it is never shown", () => {
  const { cv, stage } = halfway();
  const [n, shown] = [e().draws.length, cv.shown.length];
  stage.dispose();
  quiet();
  assert.deepEqual([e().draws.length, cv.shown.length], [n, shown]);
});

// Lost between two frames, or as a band is drawn.
for (const [when, lose, back] of [
  ["between two bands", () => (e().ready = false), () => (e().ready = true)],
  ["in the middle of one", () => (e().fails = true), () => (e().fails = false)],
]) test(`the drawing is taken away ${when}: what is on screen stays, and it is begun again once it is back`, () => {
  const { cv, stage, half } = halfway();
  const [n, shown, size] = [e().draws.length, cv.shown.length, [cv.width, cv.height]];
  lose();
  assert.equal(play(16, 100), 1, "nothing goes on asking");
  assert.deepEqual([e().draws.length, cv.shown.length, [cv.width, cv.height]], [n, shown, size]);
  back();
  stage.wake();
  quiet();
  sharpened(cv, n, shown, 2);
  assert.ok(e().draws.at(-1).cv !== half.cv, "on a canvas of its own");
});

test("scrolled out of sight while it is being drawn clean: no more of it is drawn, and it is begun again in sight", () => {
  const { cv, half } = halfway();
  const [n, shown] = [e().draws.length, cv.shown.length];
  globalThis.__seen(false);
  assert.equal(play(16, 100), 1, "nothing goes on asking");
  assert.deepEqual([e().draws.length, cv.shown.length], [n, shown]);
  globalThis.__seen(true);
  quiet();
  sharpened(cv, n, shown, 2);
  assert.ok(e().draws.at(-1).cv !== half.cv, "on a canvas of its own");
});

// How long a light picture takes there, and what follows from it: 4 looks a pixel within 2 s in all, or 2 within 6 s.
for (const [ms, spp] of [[100, 4], [175, 4], [185, 2], [1000, 2], [1070, 2], [1090, null], [4400, null]]) test(`at ${ms} ms a light picture: ${spp ? `clean with ${spp} looks` : "it stays light"}`, () => {
  const { cv } = ring();
  assert.ok(found(ms));
  const [n, shown] = [e().draws.length, cv.shown.length];
  if (spp) return quiet(), sharpened(cv, n, shown, spp);
  assert.equal(play(16, 100), 1);
  assert.deepEqual(e().draws.slice(n).map((d) => [d.cv === cv, d.spp, d.band]), [[true, 1, undefined]]);
  assert.equal(cv.shown.length, shown);
});

test("what drawing takes is told from the shortest of the frames that came far too late: a band is 16 ms of it", () => {
  ring();
  // Nothing has been measured: as first guessed, all of it would be one band.
  assert.ok(found((i) => [900, 300, 1200, 640][i % 4]));
  const n = e().draws.length;
  quiet();
  const rows = e().draws.slice(n + 1).map((d) => d.band[1]);
  const cost = 300 / looks(LIGHT, 1);
  const { spp } = e().draws.at(-1);
  assert.equal(spp, 2);
  assert.equal(rows[0], Math.floor(16e6 / (cost * W * CLEAN * spp)));
  assert.ok(rows.slice(0, -1).every((x) => x === rows[0]), J(rows));
});

test("one picked meanwhile is brought to the front all the same", () => {
  const { r, stage } = ring();
  found(1000);
  quiet();
  const other = R.RING.find((f) => f.id !== r.finish.id).id;
  r.pick(other);
  stage.wake();
  frame(16);
  assert.equal(r.finish.id, other);
  assert.equal(r.angle.x, r.angle.to);
});

test("a finger on it is still followed", () => {
  const { r, stage } = ring();
  found(1000);
  quiet();
  r.grab();
  stage.wake();
  const n = e().draws.length;
  assert.equal(play(1000, 5), 5);
  assert.equal(e().draws.length, n + 5);
  assert.ok(e().draws.slice(n).every((d) => !d.band), "none of it drawn clean meanwhile");
  r.free();
  quiet();
  assert.equal(r.angle.x, r.angle.to);
});

test("one on its way lands by its own time, and is not taken there at once", () => {
  const { stage: first } = ring();
  found(1000);
  first.dispose();
  play(16, 5);
  let t = 0;
  new S.Stage(canvas(), 80, 80, (dt) => ({ moving: (t += dt) < 0.5, scene: { caps: [] } }), { passing: true });
  play(16, 5);
  assert.ok(t > 0 && t < 0.2, `${t}`);
});

// ── Less motion ─────────────────────────────────────────────────────────────────────────────────────────────────────
// The ring stands a little turned, and is square at once when the one in front is picked: two pictures, never half of each.
for (const [what, meanwhile] of [
  ["at rest", () => {}],
  ["while the chip is not done with the last drawing", () => {
    e().behind = true;
    play(16, 3);
    e().behind = false;
  }],
  ["scrolled out of sight, and back", () => {
    globalThis.__seen(false);
    play(16, 3);
    globalThis.__seen(true);
  }],
]) test(`with less motion, the one in front picked ${what}: first drawn whole, and then finer band by band`, (t) => {
  document.documentElement.dataset.uMotion = "reduced";
  t.after(() => delete document.documentElement.dataset.uMotion);
  const { r, cv, stage } = ring();
  quiet();
  const n = e().draws.length;
  assert.ok(e().draws[n - 1].band, "what is there was drawn finer in bands");
  const was = r.angle.x;
  assert.equal(r.pick(r.finish.id), true);
  assert.notEqual(r.angle.x, was, "it stood turned");
  stage.wake();
  meanwhile();
  quiet();
  wholeThenFiner(cv, n);
});

// ── Another theme ───────────────────────────────────────────────────────────────────────────────────────────────────
for (const [what, before, meanwhile] of [
  ["at rest", quiet, () => {}],
  ["while it is being drawn finer", () => {
    while (!e().draws.at(-1)?.band) frame(16);
    const { band, height } = e().draws.at(-1);
    assert.ok(band[0] + band[1] < height, "part of the way");
  }, () => {}],
  ["at rest, while the chip is not done with the last drawing", quiet, () => {
    e().behind = true;
    play(16, 3);
    e().behind = false;
  }],
  ["at rest and out of sight, and scrolled back", () => (quiet(), globalThis.__seen(false)), () => {
    play(16, 3);
    globalThis.__seen(true);
  }],
]) test(`another theme ${what}: first drawn whole, and then finer band by band`, () => {
  const { cv } = ring();
  before();
  const n = e().draws.length;
  assert.ok(e().draws[n - 1].band, "what is there was drawn finer in bands");
  globalThis.__themed();
  meanwhile();
  quiet();
  wholeThenFiner(cv, n);
});

// ── What is measured while nothing is drawn ─────────────────────────────────────────────────────────────────────────
test("measured once no capsule moves, however long one did; twice as slow, and it is pictures", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { stage } = ring();
  e().drain = 400;
  S.prepare();
  // Six tries' worth, and more, with the ring on screen: none is spent.
  for (let i = 0; i < 12; i++) (await settled(), t.mock.timers.tick(5000));
  assert.equal(e().asked, 0);
  await settled();
  stage.dispose();
  play(16, 5);
  t.mock.timers.tick(5000);
  await settled();
  assert.equal(e().asked, 4);
  assert.equal(e().slow, false, "not on the first word of it");
  t.mock.timers.tick(5000);
  await settled();
  assert.equal(e().slow, true);
  // And it is over with: nothing goes on asking.
  const n = e().asked;
  for (let i = 0; i < 5; i++) (await settled(), t.mock.timers.tick(5000));
  assert.equal(e().asked, n);
});

test("found too slow by that measure with a ring on screen, at rest: it is not played from then on either", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { r, stage } = ring();
  play(16, 3000);
  assert.equal(frames.length, 0, "at rest by itself");
  e().drain = 400;
  S.prepare();
  await settled();
  t.mock.timers.tick(5000);
  await settled();
  assert.equal(e().slow, true);
  r.call("Harbour");
  stage.wake();
  assert.equal(play(16, 100), 1);
  assert.equal(r.near.x, 1);
});

// What a million looks take there (ms): slow enough for pictures, and quick enough to be drawn clean at rest.
for (const [ms, spp] of [[150, 4], [2000, 2]]) test(`found too slow by that measure, at ${ms} ms a million looks: clean with ${spp}, in bands of 16 ms by what was measured`, async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { r, cv, stage } = ring();
  play(16, 3000);
  e().drain = (d) => (ms * d.width * d.height * d.spp) / 1e6;
  S.prepare();
  await settled();
  t.mock.timers.tick(5000);
  await settled();
  assert.equal(e().slow, true);
  const [n, shown] = [e().draws.length, cv.shown.length];
  r.call("Harbour");
  stage.wake();
  quiet();
  sharpened(cv, n, shown, spp);
  const rows = 16e6 / (ms * W * CLEAN * spp);
  // to within one: the measure is a difference of two times, divided
  assert.ok(Math.abs(e().draws[n + 1].band[1] - rows) <= 1, `${e().draws[n + 1].band[1]} rows for ${rows}`);
});

// ── A stage that measures first, and finds out frame by frame how finely it may be drawn (the guide's) ──────────────
test("found too slow as the guide is about to open: a ring on screen is at rest from then on, clean by what was measured", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { r, cv, stage } = ring();
  play(16, 3000);
  e().drain = (d) => (150 * d.width * d.height * d.spp) / 1e6;
  const asked = S.gauge(() => true);
  await settled();
  assert.equal(e().slow, false, "not on the first word of it");
  t.mock.timers.tick(200);
  await asked;
  assert.equal(e().slow, true);
  const [n, shown] = [e().draws.length, cv.shown.length];
  r.call("Harbour");
  stage.wake();
  quiet();
  sharpened(cv, n, shown, 4);
});

test("in doubt, and then found too slow by its frames: the guide is not held up to measure it again", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  e().drain = 400;
  S.prepare();
  await settled();
  assert.equal(e().slow, false, "in doubt");
  ring();
  assert.ok(found(1000));
  const { asked } = e();
  let doubted = 0;
  await S.gauge(() => true, () => doubted++);
  assert.deepEqual([e().asked, doubted], [asked, 0]);
});

test("the guide's own stage, on a device found too slow meanwhile: it plays on by its own time, as finely as it had climbed", () => {
  const cv = canvas();
  let t = 0;
  new S.Stage(cv, 1600, 1000, (dt) => ((t += dt), { moving: true, scene: { caps: [] } }), { busy: true, climb: true });
  const own = () => e().draws.filter((d) => d.cv === cv);
  play(16, 60);
  const [first, climbed] = [own()[0], own().at(-1)];
  assert.ok(climbed.width * climbed.spp > first.width * first.spp, `finer than it began: ${J([first.width, climbed.width])}`);
  const { stage } = ring();
  assert.ok(found(1000));
  stage.dispose();
  const [n, from] = [own().length, t];
  play(16, 10);
  const since = own().slice(n);
  assert.equal(since.length, 10, "each frame drawn");
  assert.ok(t - from < 0.3, `not taken to its rest: ${t - from}`);
  assert.deepEqual(since.map((d) => [d.width, d.spp, d.band]), Array(10).fill([climbed.width, climbed.spp, undefined]));
  assert.equal(cv.shown.length, 0);
});

// ── The sign-in page's capsule, whose page may be busy with something else meanwhile (home/PairCapsule.tsx) ─────────
/** It, as the page has it: its size in points. */
const SIDE = 400;
function capsule(at = "open") {
  const pose = new P.Pose();
  pose.to(at);
  const cv = canvas();
  const stage = new S.Stage(cv, SIDE, SIDE, pose.play("Phone"), { unsure: true });
  return { cv, stage, own: () => e().draws.filter((d) => d.cv === cv), to: (next) => (pose.to(next), stage.wake()) };
}
/** All that waits for no timer and no frame is done. */
const idle = async () => { for (let i = 0; i < 6; i++) await settled(); };
/** Frames of `ms`, and the page's timers with them, until `done` or none is asked for, `most` at most: how many, or null. */
async function until(t, ms, done, most = 200) {
  for (let n = 1; n <= most && frames.length; n++) {
    frame(ms);
    await idle();
    if (done()) return n;
    t.mock.timers.tick(ms);
    await idle();
    if (done()) return n;
  }
  return null;
}
/** The capsule sent from one stage of pairing to another for 200 frames of `ms`, so it never rests: found too slow? */
async function busily(t, ms, it) {
  for (let i = 0; i < 20 && !e().slow; i++) {
    it.to(i % 2 ? "open" : "held");
    await until(t, ms, () => e().slow, 10);
  }
  return e().slow;
}
/** What `looks` take on a device where a million take `ms`, the page's own `wait` with them. */
const takes = (ms, wait = () => 0) => (d) => {
  const took = (ms * d.width * d.height * d.spp) / 1e6 + wait();
  now += took;
  return took;
};

test("the sign-in capsule on a device that keeps up: to its rest, drawn finer there, then no frame; nothing is measured", () => {
  const it = capsule();
  for (const [at, gap] of [["open", 0.74], ["near", 0.2], ["held", 0.1], ["off", 0.8]]) {
    it.to(at);
    quiet();
    assert.equal(it.own().at(-1).cap.gap, gap, at);
    assert.ok(it.own().at(-1).band, `${at}: finer, in bands`);
  }
  assert.deepEqual([e().asked, e().slow], [0, false]);
});

test("the sign-in capsule on a slow device: at its rest at once, a light drawing, a clean one, then no frame; and so at each stage of pairing", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const it = capsule();
  e().drain = takes(2000);
  const n = await until(t, 1000, () => e().slow);
  assert.ok(n && n <= 16, `found after ${n}`);
  for (const [at, gap] of [["open", 0.74], ["near", 0.2], ["held", 0.1], ["off", 0.8]]) {
    const [from, shown] = [e().draws.length, it.cv.shown.length];
    if (at !== "open") it.to(at);
    quiet();
    sharpened(it.cv, from, shown, 2, [SIDE, SIDE]);
    assert.ok(e().draws.slice(from).every((d) => d.cap.gap === gap), `${at}: where it rests, from the first of them on`);
  }
  const { asked } = e();
  t.mock.timers.tick(60_000);
  await idle();
  assert.deepEqual([frames.length, e().asked], [0, asked], "and that is the end of it");
});

for (const [what, set] of [
  ["a drawing quickly done between them", () => (e().drain = takes(5))],
  ["its measure held up with them", () => ((turn = () => 450), (e().drain = takes(5, () => 450)))],
  ["its measure held up with them, every other turn of the page quick", () => {
    let i = 0;
    turn = () => (i++ % 2 ? 20 : 450);
    e().drain = takes(5, () => 450);
  }],
]) for (const ms of [60, 450]) test(`frames of ${ms} ms that are the page's own doing, ${what}: never pictures`, async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const it = capsule();
  set();
  assert.equal(await busily(t, ms, it), false);
  assert.ok(e().asked > 0, "it was measured");
  // The page done with it, the capsule goes on as before, and rests as it does anywhere.
  [turn, e().drain] = [() => 0, takes(5)];
  it.to("near");
  const n = it.own().length;
  quiet();
  assert.ok(it.own().length - n > 10, "it moves there");
  assert.deepEqual([it.own().at(-1).cap.gap, !!it.own().at(-1).band], [0.2, true]);
});

test("the sign-in capsule on a slow device whose browser waits for each picture as it is asked for: pictures", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const it = capsule();
  // all it takes is over before anyone asks how long it takes; only what is measured is, its own frames being told apart
  e().hold = (d) => void (d.cv !== it.cv && takes(2000)(d));
  e().drain = 1;
  const n = await until(t, 250, () => e().slow);
  assert.ok(n && n <= 40, `found after ${n}`);
});

test("a slow device whose page is busy as well: found out once the page is done", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const it = capsule();
  turn = () => 450;
  e().drain = takes(2000, () => 450);
  assert.equal(await busily(t, 1000, it), false, "no telling yet");
  turn = () => 0;
  e().drain = takes(2000);
  assert.equal(await busily(t, 1000, it), true);
});

test("slow at the first look and not at the second, a moment later: no pictures", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  capsule();
  e().drain = takes(2000);
  while (!e().asked) (frame(1000), await idle());
  const { asked } = e();
  assert.ok(asked > 1, "looked at");
  e().drain = takes(5);
  t.mock.timers.tick(200);
  await idle();
  assert.ok(e().asked > asked, "and again");
  assert.equal(e().slow, false);
});

test("gone from the page while it is measured: what its frames said is kept, and the next one asks almost at once", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const first = capsule();
  e().drain = takes(2000);
  const asks = async () => {
    const { asked } = e();
    for (let n = 1; n <= 30; n++) {
      frame(1000);
      await idle();
      if (e().asked > asked) return n;
    }
    return null;
  };
  const took = await asks();
  assert.ok(took > 6, `${took} frames`);
  first.stage.dispose();
  t.mock.timers.tick(200);
  await idle();
  assert.equal(e().slow, false, "no answer");
  play(1000, 3);
  capsule("near");
  const next = await asks();
  assert.ok(next && next <= 6, `${next} frames`);
  t.mock.timers.tick(200);
  await idle();
  assert.equal(e().slow, true);
});

for (const [what, count] of [["still on its way", 4], ["at its rest by then", 300]]) test(`while it is measured nothing of it is drawn; then, ${what}, it is drawn whole first`, async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const it = capsule();
  e().drain = takes(5);
  held = [];
  for (let n = 0; !held.length; n++) {
    assert.ok(n < 40, "never measured");
    frame(450);
    await idle();
  }
  const n = it.own().length;
  assert.equal(play(16, count), count, "its frames go on");
  assert.equal(it.own().length, n);
  const turns = held;
  held = null;
  for (const had of turns) had();
  await idle();
  quiet();
  const [whole, ...rest] = it.own().slice(n);
  assert.equal(whole.band, undefined, "whole");
  assert.equal(rest.some((d) => !d.band), count === 4, "and goes on from there");
  assert.deepEqual([it.own().at(-1).cap.gap, !!it.own().at(-1).band, e().slow], [0.74, true, false]);
});
