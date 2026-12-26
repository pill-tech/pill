// A long thread flung through on a phone, a tablet and a desktop while a reply streams at its end (bugs/triage #55512, a
// 60fps recording of an iPhone): never a blank screen, never what is read jumping, on the app as a person meets it
// (demo/run.mjs: a real hub, a stand-in node, the built app) in a real Chrome, slowed to about a phone's speed. Told
// for each: how long the frames took, for the build before and after (PILL_TEST_DIST: another build to serve).
//
//   PILL_RUN_SCROLL_PERF=1 CHROME=<headless chrome> node --test test/long-thread-scroll-perf.test.mjs
//
// Only when asked for (PILL_RUN_SCROLL_PERF=1): a fling follows the clock, so a machine busy with something else turns it
// red with nothing wrong in the app. What of it can be read from the files alone, css-diet.test.mjs holds in every run.
//
// The fling is a phone's: where the scroll is follows the clock, never the page. A compositor scrolls on while the page
// is busy and shows what was drawn before, so at each frame's start the scroll is put where the fling has got to and the
// screen looked at as it is, before the app answers: a spacer there is the blank the reader saw. What is read is held
// against the frame before as each is about to be drawn (after layout and the app's own corrections).
//
// The clock is the page's own: how long its main thread was busy (script, style, layout, paint) since the frame before, a
// 60th of a second at least. A machine with no GPU also waits seconds for the screen's pixels, which no phone does and
// neither build decides: time the main thread stood idle is no time the fling ran on unanswered. Nor is a second and more
// in one frame (`STALL_MS`): a shared machine now and then stops the browser for as long, in the middle of whatever it was
// at (the same style pass, 160 ms every other time, once took 4.3 s; the next run it was a paint). Such a frame is counted
// apart, and more than a few in one fling fail it: they would be the page's own.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
/** Why these are passed over, unless asked for. */
const skip = process.env.PILL_RUN_SCROLL_PERF === "1" ? false : "measures speed: set PILL_RUN_SCROLL_PERF=1";
const MSGS = `document.querySelector('.th .msgs')`;
/** How many turns of a message and its reply (a thought, work, words, code, a table) the thread holds. */
const TURNS = 300;
/** How much slower than this machine the page runs (1: as it is). */
const SLOWER = Number(process.env.PILL_PERF_SLOWER) || 1;
/** A frame longer than this is the machine's, not the page's (ms); and how many of them one fling may meet. */
const STALL_MS = 1_000;
const STALLS_MOST = 2;
/** How many looks, half a second apart, find the thread at rest on the same turn before it is taken as settled. */
const SETTLED = 12;

const SURFACES = [
  { name: "phone", width: 390, height: 844, finger: true },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "desktop", width: 1440, height: 900, finger: false },
];

const PROBE = `(() => {
  const s = ${MSGS};
  const d = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop');
  const at = () => d.get.call(s);
  const t = (window.__f = { on: false });
  // How far the reader's fling has moved the scroll in all; anything else that moves it is the app's or the page's own.
  let reader = 0;
  Object.defineProperty(s, 'scrollTop', { configurable: true, get() { return at(); }, set(v) { const from = at(); d.set.call(this, v); if (t.on && Math.abs(at() - from) > 0.5) t.writes++; } });
  const box = () => s.getBoundingClientRect();
  /** How much of the screen is spacer (px): turns are there, none drawn. */
  const blank = () => {
    const b = box();
    let px = 0;
    for (const v of s.querySelectorAll(':scope > .vsp')) { const r = v.getBoundingClientRect(); px += Math.max(0, Math.min(r.bottom, b.bottom) - Math.max(r.top, b.top)); }
    return px;
  };
  const middle = () => { const b = box(), y = b.top + b.height / 2; for (const a of s.querySelectorAll(':scope > [data-k]')) { const r = a.getBoundingClientRect(); if (r.bottom + 24 > y) return r.top <= y ? { a, k: a.dataset.k, y: r.top - b.top } : null; } return null; };
  // As each frame is about to be drawn: a resize watch made after the thread's own, fed a resize a frame.
  let was = null;
  const feed = document.createElement('div');
  feed.style.cssText = 'position:fixed;left:0;top:0;width:1px;height:1px;opacity:0;pointer-events:none';
  document.body.append(feed);
  new ResizeObserver(() => {
    if (!t.on) return void (was = null);
    const top = at();
    if (was) {
      const a = was.a.isConnected ? was.a : s.querySelector(':scope > [data-k="' + CSS.escape(was.k) + '"]');
      if (a) {
        // It moves by the reader's scroll alone.
        const off = a.getBoundingClientRect().top - box().top - was.y + (reader - was.reader);
        if (Math.abs(off) > 2) t.jumps.push([t.frames.length, Math.round(off), was.k, Math.round(top - was.top), Math.round(reader - was.reader)]);
      } else t.lost++;
    }
    const m = middle();
    was = m && { ...m, top, reader };
    t.most = Math.max(t.most, s.querySelectorAll(':scope > [data-k]').length);
    const px = blank();
    if (px > 1) t.drawnBlank++;
  }).observe(feed);
  // How long the main thread was busy: a message sent to itself again and again comes at once with nothing else to do, and
  // as late as whatever ran before it took.
  let busy = 0, heard = 0;
  const line = new MessageChannel();
  line.port1.onmessage = () => { const now = performance.now(); if (now - heard > 0.5) busy += now - heard; heard = now; if (t.on) line.port2.postMessage(0); };
  let long = [];
  try { new PerformanceObserver((l) => { for (const e of l.getEntries()) long.push([e.startTime, e.duration]); }).observe({ type: 'longtask' }); } catch {}
  /**
   * Flicks of \`v0\` px a ms one after another, \`every\` ms apart, each slowing as a phone's does (\`tau\` ms), \`way\` up (-1)
   * or down, for \`ms\` or until there is nowhere left to go.
   */
  t.fling = ({ way, v0, every, tau, ms }) => new Promise((done) => {
    Object.assign(t, { on: true, began: performance.now(), frames: [], stalls: 0, blanks: [], jumps: [], lost: 0, writes: 0, drawnBlank: 0, most: 0 });
    long = [];
    was = null;
    let now = 0, next = 0, v = 0, moved = 0;
    busy = 0;
    heard = t.began;
    line.port2.postMessage(0);
    const frame = () => {
      // What ran since the last message was heard, up to here, is this frame's too.
      const at0 = performance.now();
      busy += at0 - heard > 0.5 ? at0 - heard : 0;
      heard = at0;
      if (busy > ${STALL_MS}) (t.stalls++, busy = 0);
      const dt = Math.max(1000 / 60, busy);
      busy = 0;
      now += dt;
      t.frames.push(dt);
      feed.style.width = feed.style.width === '1px' ? '2px' : '1px';
      // As far as it got since the last frame, flicked again on the way if it was time to.
      let left = dt, by = 0;
      while (left > 0) {
        const part = Math.min(left, Math.max(0.01, next - (now - left)));
        by += v * tau * (1 - Math.exp(-part / tau));
        v *= Math.exp(-part / tau);
        left -= part;
        if (now - left >= next) { v = v0; next += every; }
      }
      const from = at();
      d.set.call(s, from + way * by);
      reader += at() - from;
      moved += Math.abs(at() - from);
      const px = blank();
      if (px > 1) t.blanks.push([Math.round(now), Math.round(px), Math.round(dt)]);
      const edge = way < 0 ? at() <= 0 : s.scrollHeight - s.clientHeight - at() <= 1;
      if (now < ms && !edge) return void requestAnimationFrame(frame);
      requestAnimationFrame(() => {
        t.on = false;
        const f = t.frames.slice(1).sort((a, b) => a - b);
        const q = (p) => Math.round((f[Math.min(f.length - 1, Math.floor(f.length * p))] ?? 0) * 10) / 10;
        const c = s.clientHeight;
        const longs = long.filter(([a]) => a >= t.began);
        done({ ms: Math.round(now), wallMs: Math.round(performance.now() - t.began), px: Math.round(moved), frames: f.length, fps: Math.round((f.length * 1000) / now), p50: q(0.5), p95: q(0.95), p99: q(0.99), max: q(1), over33: f.filter((x) => x > 33.4).length, over100: f.filter((x) => x > 100).length, longTasks: longs.length, blockedMs: Math.round(longs.reduce((a, [, x]) => a + Math.max(0, x - 50), 0)), blank: t.blanks.filter(([, px]) => px >= c - 1).length, partBlank: t.blanks.length, drawnBlank: t.drawnBlank, worstBlank: t.blanks.reduce((a, b) => (b[1] > (a?.[1] ?? 0) ? b : a), null), stalls: t.stalls, jumps: t.jumps.length, worstJump: t.jumps.reduce((a, b) => (Math.abs(b[1]) > Math.abs(a?.[1] ?? 0) ? b : a), null), lost: t.lost, writes: t.writes, mostDrawn: t.most });
      });
    };
    requestAnimationFrame(frame);
  });
  return true;
})()`;

async function show(app, id, s, mode) {
  await app.send("Emulation.setCPUThrottlingRate", { rate: 1 });
  const base = await app.run("location.origin + location.pathname");
  await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), s.finger, "the pointer asked for");
  await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await app.until(`${MSGS} && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 0 && ${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 2`, 60_000);
  await sleep(1_500);
  await app.run(PROBE);
}

for (const s of SURFACES) {
  test(`${TURNS} turns flung through as a reply streams (${s.name} ${s.width}x${s.height}, dark and light): no blank screen, nothing read jumps`, { timeout: 900_000, skip }, async (t) => {
    const app = await openApp({ signal: t.signal, room: 48, long: 1, entries: TURNS * 8, width: s.width, height: s.height, hover: !s.finger, scale: process.env.PILL_SHOTS ? 2 : 1, ...(process.env.PILL_TEST_DIST ? { dist: resolve(process.env.PILL_TEST_DIST) } : {}) });
    try {
      const id = app.world.long[0];
      const thread = () => rows(app.hub, "thread").find((x) => x.id === id);
      // Told, and settled: its entries are kept long before the hub has worked through them, and until it has, the thread
      // is running and at rest by turns and a message sent waits or is stopped. So the same last turn, at rest, for a while.
      for (let i = 0, still = 0, last = null; still < SETTLED; i++) {
        const r = thread();
        const told = existsSync(join(app.hub, "../long.json")) && r && Number(r.last_seq ?? 0) >= TURNS * 8 && !r.turn && r.state !== "running";
        const turn = r?.last_turn?.turn ?? null;
        still = told && turn === last ? still + 1 : 0;
        last = turn;
        if (i > 900) throw new Error(`the long history was not told in time: ${J({ seq: r?.last_seq, state: r?.state })}`);
        await sleep(500);
      }
      await app.send("Emulation.setDeviceMetricsOverride", { width: s.width, height: s.height, deviceScaleFactor: 0, mobile: s.finger });
      if (s.finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      }
      const before = Number(thread().last_seq);
      cmd(app.hub, "thread.send", { thread: id, text: "show me a long stream 2000" });
      const bad = [];
      for (const mode of ["ink", "paper"]) {
        await show(app, id, s, mode);
        // The hub takes a moment to hand the message to a turn, longer on a busy machine: it streams once it is written.
        const streams = (r = thread()) => r?.state === "running" && Number(r.last_seq) > before;
        for (let i = 0; i < 120 && !streams(); i++) await sleep(500);
        assert.ok(streams(), `a reply streaming: ${J({ state: thread()?.state, seq: thread()?.last_seq, before })}`);
        await app.send("Emulation.setCPUThrottlingRate", { rate: SLOWER });
        // Let go of the end by the reader's own input.
        const p = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 3 }; })()`);
        await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: p.x, y: p.y, deltaX: 0, deltaY: -240 });
        await sleep(400);
        for (const [what, how] of [
          ["up", { way: -1, v0: 7, every: 420, tau: 325, ms: 9_000 }],
          // Back down over turns drawn a moment ago, and up again over them.
          ["down", { way: 1, v0: 7, every: 420, tau: 325, ms: 6_000 }],
          ["up again", { way: -1, v0: 7, every: 420, tau: 325, ms: 5_000 }],
        ]) {
          const r = await app.run(`window.__f.fling(${J(how)})`);
          console.log(`perf ${s.name} ${mode} ${what}: ${J(r)}`);
          assert.ok(r.px > s.height * 5, `flung a long way: ${J(r)}`);
          assert.ok(r.stalls <= STALLS_MOST, `frames of a second and more: ${J(r)}`);
          if (r.partBlank || r.drawnBlank || r.jumps || r.lost) bad.push({ mode, what, blank: r.blank, partBlank: r.partBlank, drawnBlank: r.drawnBlank, worstBlank: r.worstBlank, jumps: r.jumps, worstJump: r.worstJump, lost: r.lost });
          await sleep(500);
        }
        await app.send("Emulation.setCPUThrottlingRate", { rate: 1 });
        if (process.env.PILL_SHOTS) await app.shot(join(resolve(process.env.PILL_SHOTS), `long-thread-${s.name}-${mode === "ink" ? "dark" : "light"}.png`));
      }
      assert.deepEqual(bad, [], "frames with a spacer on screen, or what is read moved by more than the fling");
      cmd(app.hub, "thread.interrupt", { thread: id });
    } finally {
      await app.close();
    }
  });
}
