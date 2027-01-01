// Scrolling a thread is the reader's alone. A long thread (only the turns near the screen drawn, each measured once it
// is) scrolled up through turns never measured and down again moves on screen by exactly the reader's scroll in every
// frame drawn: turns drawn in place of a spacer, measured, highlighted or rewrapped above the turn read never move it,
// and a narrower or wider pane leaves it where it was. A live thread the reader scrolls up from, however little (a
// trackpad's few pixels, a held scrollbar), is never pulled back down as the reply streams in below; scrolling back down
// to the end, or Jump to latest, follows it again. Real input over the browser's own protocol, against a real hub, at
// desktop and phone sizes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
/** What asks the stand-in node for a long reply streamed a few characters at a time, word for word (demo/seed.mjs `STREAM_ASK`). */
const STREAM_ASK = "show me a long stream";
/**
 * The same, asked for 600 parts: about eleven minutes told at the stand-in's pace, longer than any test here runs, so
 * the reply is still coming at every look however slow the machine (the 48 parts asked by default are about a minute,
 * and a slow box drawing a wide pane can spend most of it before the test first looks). Stopped once it has been read
 * (`stopStream`), never let run out.
 */
const STREAM_LONG = `${STREAM_ASK} 600`;

/**
 * Waits for the reply at the thread's end, just begun, to have grown a good way (400px) past the pane, held at its end.
 * The reply itself is measured, never the whole thread: the turns above it not drawn stand as an estimate (`.vsp`) that
 * is told better, and shorter by thousands of pixels, once the end is drawn, and the message asked goes from the page.
 */
const replyGrown = async (app, within = 60_000) => {
  const at = `(() => { const s = ${MSGS}, r = [...s.querySelectorAll(':scope > [data-k]')].pop(); return { k: r?.dataset.k ?? null, tall: Math.round(r?.getBoundingClientRect().height ?? 0), gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), h: s.scrollHeight, c: s.clientHeight }; })()`;
  const from = await app.run(at);
  await app
    .until(`(() => { const n = ${at}; return n.tall > (n.k === ${J(from.k)} ? ${from.tall} : 0) + 400 && n.h > n.c + 500 && n.gap <= 2; })()`, within)
    .catch(async (e) => {
      throw new Error(`the reply not grown past the pane and followed in time: ${J({ from, now: await app.run(at) })}`, { cause: e });
    });
};
/** Whether the reply at the thread's end grew by more than `by` between two of the probe's states: its own height, as `replyGrown`. */
const grew = (a, b, by = 30) => b.last !== a.last || b.tall - a.tall > by;
/** The reply stopped as the member's Stop stops it (`thread.interrupt`), and waited for until the thread rests. */
async function stopStream(hub, id) {
  const said = cmd(hub, "thread.interrupt", { thread: id });
  let t;
  for (let i = 0; i < 100; i++) {
    t = rows(hub, "thread").find((x) => x.id === id);
    if (t && t.state !== "running" && !t.turn) return;
    await sleep(200);
  }
  throw new Error(`the reply in ${id} was not stopped in time: thread.interrupt said ${J(said)}; the thread is ${J({ state: t?.state, turn: t?.turn ?? null })}`);
}

const MSGS = `document.querySelector('.th .msgs')`;
/** Longer than the list waits for the scroll to be still before it gives back what its spacer took up (virtual.ts `IDLE_MS`). */
const REST_MS = 400;

/**
 * In the page, on the thread's scroller: every write the app makes to its scroll, logged (`from`, `to`); and every
 * frame as it is about to be drawn (after layout, the app's own resize watches and corrections: a resize observer made
 * after the thread's, fed a resize each frame), where each drawn turn is on screen and where the scroll is. Between two
 * frames the turn read moves by the reader's own scroll (what the scroll moved less what the app wrote) and nothing
 * else: anything more is a jump the reader saw.
 */
const PROBE = `(() => {
  const s = ${MSGS};
  const d = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop');
  const t = (window.__t = { log: [], frames: [], sampling: false });
  const J = JSON.stringify;
  Object.defineProperty(s, 'scrollTop', {
    configurable: true,
    get() { return d.get.call(this); },
    set(v) { const from = d.get.call(this); const vsp = !!(this.firstElementChild && this.firstElementChild.classList.contains('vsp')); d.set.call(this, v); t.log.push({ from, to: d.get.call(this), vsp, end: Math.abs(d.get.call(this) - (this.scrollHeight - this.clientHeight)) < 2, at: performance.now(), by: (new Error().stack || '').split('\\n').slice(2, 7).map((l) => l.trim().replace(/\\(?https?:[^)]*\\/assets\\//, '(').slice(0, 70)).join(' < ') }); },
  });
  // Every scroll the app did not write (the reader's, or the browser's own): where it went, how far from the end.
  t.moves = [];
  let seenTop = d.get.call(s), seenWrites = 0;
  s.addEventListener('scroll', () => {
    const now = d.get.call(s);
    let wrote = 0;
    for (const w of t.log.slice(seenWrites)) wrote += w.to - w.from;
    const own = now - seenTop - wrote;
    if (Math.abs(own) > 0.5) t.moves.push([Math.round(performance.now()), Math.round(own), Math.round(now), Math.round(s.scrollHeight - s.clientHeight - now)]);
    seenTop = now;
    seenWrites = t.log.length;
  });
  /** The reader's own scroll (a scrollbar's thumb dragged): not the app's. */
  t.drag = (dy) => d.set.call(s, d.get.call(s) + dy);
  t.box = () => s.getBoundingClientRect();
  t.turns = () => [...s.querySelectorAll(':scope > [data-k]')];
  t.y = (k) => { const a = s.querySelector(':scope > [data-k="' + CSS.escape(k) + '"]'); return a ? a.getBoundingClientRect().top - t.box().top : null; };
  // The turn at the middle of the screen; where the middle falls in the gap between two turns (BETWEEN, virtual.ts), the
  // turn just below it. None only where no turn is drawn there (a spacer).
  t.mid = () => { const r = t.box(), y = r.top + r.height / 2; const a = t.turns().find((a) => { const b = a.getBoundingClientRect(); return b.bottom > y && b.top - 24 <= y; }); return a ? a.dataset.k : null; };
  t.read = () => { const top = t.box().top; const a = t.turns().find((a) => a.getBoundingClientRect().bottom > top + 1); return a ? a.dataset.k : null; };
  // The element at the top of the screen, as deep as it goes (what the reader reads there): kept to be found again.
  t.line = () => {
    const top = t.box().top;
    let n = t.turns().find((a) => a.getBoundingClientRect().bottom > top + 1);
    for (let i = 0; n && i < 12; i++) {
      const c = [...n.children].find((c) => { const r = c.getBoundingClientRect(); return r.height > 0 && r.bottom > top; });
      if (!c) break;
      n = c;
      if (c.getBoundingClientRect().top >= top) break;
    }
    t.held = n ?? null;
    // Its turn, and how far into it: a turn drawn again (a reply's words made markdown again as it streams on) puts a
    // copy in its place, and what is read is found there, as the list itself finds it (virtual.ts \`target\`).
    const turn = n && n.closest('[data-k]');
    t.heldK = turn ? turn.dataset.k : null;
    t.heldOff = turn ? n.getBoundingClientRect().top - turn.getBoundingClientRect().top : 0;
    return n ? n.getBoundingClientRect().top - top : null;
  };
  // The turns from the one across the top of the screen on: each one's key, where it is and how tall.
  t.around = () => { const top = t.box().top; const all = t.turns(); const i = all.findIndex((a) => a.getBoundingClientRect().bottom > top + 1); return all.slice(Math.max(0, i), i + 3).map((a) => { const r = a.getBoundingClientRect(); return [a.dataset.k, Math.round(r.top - top), Math.round(r.height)]; }); };
  t.heldY = () => {
    if (t.held && t.held.isConnected) return t.held.getBoundingClientRect().top - t.box().top;
    const y = t.heldK === null || t.heldK === undefined ? null : t.y(t.heldK);
    return y === null ? null : y + t.heldOff;
  };
  t.state = () => ({ top: d.get.call(s), gap: s.scrollHeight - s.clientHeight - d.get.call(s), h: s.scrollHeight, c: s.clientHeight, jump: !!document.querySelector('.th .desk-dn'), writes: t.log.length, me: [...s.querySelectorAll(':scope > article.me, :scope > .me-nil')].pop()?.dataset.k ?? null, first: t.turns()[0]?.dataset.k ?? null, n: t.turns().length, last: t.turns().at(-1)?.dataset.k ?? null, tall: Math.round(t.turns().at(-1)?.getBoundingClientRect().height ?? 0) });
  // Still: the scroll and the turn read unchanged for six frames in a row.
  t.still = () => new Promise((done) => {
    let k = t.mid(), last = null, same = 0, n = 0;
    (function look() {
      const now = J([d.get.call(s), k && t.y(k)]);
      same = now === last ? same + 1 : 0;
      last = now;
      if (same >= 6 || ++n > 300) return done(same >= 6);
      requestAnimationFrame(look);
    })();
  });
  const dummy = document.createElement('div');
  dummy.style.cssText = 'position:fixed;left:0;top:0;width:1px;height:1px;pointer-events:none;opacity:0';
  document.body.append(dummy);
  new ResizeObserver(() => {
    if (!t.sampling) return;
    const ys = {};
    for (const a of t.turns()) ys[a.dataset.k] = a.getBoundingClientRect().top - t.box().top;
    const c = s.firstElementChild;
    const r = t.box();
    // No turn on screen at all: the reader looks at a blank (a spacer, the room above the first turn).
    const blank = !t.turns().some((a) => { const b = a.getBoundingClientRect(); return b.bottom > r.top && b.top < r.bottom; });
    t.frames.push({ top: d.get.call(s), c: s.clientHeight, writes: t.log.length, ys, mid: t.mid(), vsp: !!(c && c.classList.contains('vsp')), first: t.turns()[0]?.dataset.k ?? null, sp: c && c.classList.contains('vsp') ? c.offsetHeight : 0, n: t.turns().length, h: s.scrollHeight, after: t.after ? t.after() : null, blank });
  }).observe(dummy);
  (function tick() { dummy.style.width = dummy.style.width === '1px' ? '2px' : '1px'; requestAnimationFrame(tick); })();
  return true;
})()`;

/** Frames drawn where the turn read moved by more than the reader's own scroll (2px or more), from `PROBE`'s frames. */
const JUMPS = `(() => {
  const t = window.__t, out = [];
  for (let i = 1; i < t.frames.length; i++) {
    const a = t.frames[i - 1], b = t.frames[i];
    const k = a.mid;
    if (!k || a.ys[k] === undefined || b.ys[k] === undefined) continue;
    let wrote = 0;
    for (const w of t.log.slice(a.writes, b.writes)) wrote += w.to - w.from;
    const own = b.top - a.top - wrote;
    const moved = b.ys[k] - a.ys[k];
    if (Math.abs(moved + own) > 2) out.push({ frame: i, k, moved: Math.round(moved), own: Math.round(own), wrote: Math.round(wrote) });
  }
  return { frames: t.frames.length, jumps: out };
})()`;

/** What asks the stand-in node for a turn played piece by piece (a thought, commands run and failed, a file read, a subagent), held open (demo/seed.mjs `LIVE_ASK`). */
const LIVE_ASK = "show me live work";

/**
 * Where the thread stands in every frame as it is drawn (after layout and the thread's own corrections, just before
 * paint: a resize watch made after the thread's, fed a resize each frame), from `FRAMES_ON` until `FRAMES_OFF`: how far
 * from its end, where its scroll is, how tall, and whether Jump to latest is offered.
 */
const FRAMES_ON = `(() => {
  const s = ${MSGS};
  if (!window.__fbox) {
    const box = (window.__fbox = document.createElement('div'));
    box.style.cssText = 'position:fixed;left:0;top:0;height:1px;width:1px;opacity:0;pointer-events:none';
    document.body.append(box);
    new ResizeObserver(() => { if (window.__fon) window.__fs.push({ gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), top: Math.round(s.scrollTop), h: s.scrollHeight, jump: !!document.querySelector('.th .desk-dn'), anchor: s.dataset.anchor ?? null }); }).observe(box);
  }
  window.__fs = [];
  window.__fon = true;
  let n = 0;
  const tick = () => { window.__fbox.style.width = ((++n % 2) + 1) + 'px'; if (window.__fon) requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
  return true;
})()`;
const FRAMES_OFF = `(window.__fon = false, window.__fs.slice())`;

async function wheel(app, deltaY) {
  const at = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY });
}

async function openThread(app, id) {
  await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await app.until(`${MSGS} && location.hash.includes(${J(id)}) && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 0 && ${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 2`, 30_000);
}

/**
 * What every test here opens the app with beside its own signal: `PILL_TEST_DIST`, another build of the app to serve
 * (one not minified, whose writes' stacks read).
 */
const BUILD = process.env.PILL_TEST_DIST ? { dist: resolve(process.env.PILL_TEST_DIST) } : {};

/**
 * The app with a long thread whose history is told: turns of a short message and a reply with code and a table. `told`:
 * how many of its pieces are waited for (more than this many).
 */
async function workspace(t, width, height, entries, told = 300) {
  const app = await openApp({ ...BUILD, long: 1, entries, width, height, signal: t.signal });
  const id = app.world.long[0];
  for (let i = 0; ; i++) {
    const t = rows(app.hub, "thread").find((x) => x.id === id);
    if (t && Number(t.last_seq ?? 0) > told && !t.turn && t.state !== "running") break;
    if (i > 480) throw new Error(`the long history was not told in time: ${J({ seq: t?.last_seq, state: t?.state })}`);
    await sleep(500);
  }
  return { app, long: id };
}

/**
 * One wheel at a time, each let come to rest: the turn read moved by the reader's own scroll and not a pixel more.
 * `ticks` wheels of `delta`, or until the scroll can go no further that way.
 */
async function wheels(app, delta, ticks) {
  const off = [];
  let moved = 0;
  for (let i = 0; i < ticks; i++) {
    const before = await app.run(`(() => { const t = window.__t, k = t.mid(); return { k, y: k && t.y(k), ...t.state() }; })()`);
    if (!before.k) break;
    if (delta < 0 ? before.top <= 1 : before.gap <= 1) break;
    await wheel(app, delta);
    await app.run(`window.__t.still()`);
    const after = await app.run(`(() => { const t = window.__t; let wrote = 0; for (const w of t.log.slice(${before.writes})) wrote += w.to - w.from; return { y: t.y(${J(before.k)}), wrote, ...t.state() }; })()`);
    const own = after.top - before.top - after.wrote;
    if (after.y === null) off.push({ i, k: before.k, gone: true });
    else if (Math.abs(after.y - before.y + own) > 2) off.push({ i, k: before.k, moved: Math.round(after.y - before.y), own: Math.round(own), wrote: Math.round(after.wrote), writes: await app.run(`window.__t.log.slice(${before.writes}).map((w) => [Math.round(w.from), Math.round(w.to), w.by])`) });
    if (Math.abs(own) > 1) moved++;
  }
  return { off, moved };
}

for (const [width, height] of [
  [1440, 900],
  [390, 844],
]) {
  test(`a long thread scrolled up and down, at rest and made narrower moves only as the reader scrolls it (${width}x${height})`, async (t) => {
    const { app, long } = await workspace(t, width, height, 600);
    try {
      await openThread(app, long);
      await sleep(1_500);
      await app.run(PROBE);
      const first = await app.run(`({ vsp: !!${MSGS}.querySelector(':scope > .vsp'), turns: window.__t.turns().length })`);
      assert.ok(first.vsp, `only the turns near the screen are drawn: ${J(first)}`);

      step("up, a wheel at a time, through turns never drawn or measured: each one moves the turn read by the scroll alone");
      const up = await wheels(app, width < 600 ? -300 : -400, 45);
      assert.ok(up.moved >= 20, `scrolled up a long way: ${up.moved} wheels`);
      assert.deepEqual(up.off, [], `the turn read moved by more than the reader's scroll: ${J(up.off)}`);

      step("up and down again, wheels in quick succession: no frame drawn moves the turn read by more than the scroll");
      await app.run(`(window.__t.frames = [], window.__t.sampling = true)`);
      for (let i = 0; i < 50; i++) {
        await wheel(app, -120);
        await sleep(25);
      }
      await app.run(`window.__t.still()`);
      for (let i = 0; i < 80; i++) {
        await wheel(app, 120);
        await sleep(25);
      }
      await app.run(`window.__t.still()`);
      await app.run(`(window.__t.sampling = false)`);
      const quick = await app.run(JUMPS);
      assert.ok(quick.frames > 30, `frames seen: ${quick.frames}`);
      assert.deepEqual(quick.jumps, [], `frames where the turn read jumped: ${J(quick.jumps.slice(0, 12))}`);

      step("down, a wheel at a time, back towards the end");
      const down = await wheels(app, width < 600 ? 300 : 400, 30);
      assert.deepEqual(down.off, [], `the turn read moved by more than the reader's scroll: ${J(down.off)}`);

      step("at rest: nothing moves and nothing is written");
      await wheels(app, -400, 6);
      // What the spacer above took up while scrolling is given back once the scroll is still (virtual.ts IDLE_MS): one
      // write, nothing on screen moving. At rest is after it.
      await sleep(REST_MS);
      await app.run(`window.__t.still()`);
      const rest = await app.run(`(() => { const t = window.__t, k = t.mid(); return { k, y: t.y(k), ...t.state() }; })()`);
      await sleep(1_000);
      const later = await app.run(`(() => { const t = window.__t; return { y: t.y(${J(rest.k)}), ...t.state() }; })()`);
      assert.equal(later.writes, rest.writes, `no write at rest: ${J({ rest, later })}`);
      assert.ok(Math.abs(later.y - rest.y) <= 1 && later.top === rest.top, `nothing moved at rest: ${J({ rest, later })}`);

      step("narrower, then as wide again: the turn read holds still");
      for (const w of [width - (width < 600 ? 60 : 300), width]) {
        const before = await app.run(`(() => { const t = window.__t; return { y: t.line(), what: t.held?.tagName + '.' + (t.held?.className || ''), writes: t.log.length, turns: t.around() }; })()`);
        await app.send("Emulation.setDeviceMetricsOverride", { width: w, height, deviceScaleFactor: 2, mobile: width <= 600 });
        await sleep(300);
        await app.run(`window.__t.still()`);
        const after = await app.run(`window.__t.heldY()`);
        // Told only if it fails: the turns around the top of the screen before and after (where each is, how tall), and
        // what the app wrote to the scroll in between.
        const told = async () => J({ before, after, turns: await app.run(`window.__t.around()`), writes: await app.run(`window.__t.log.slice(${before.writes}).map((w) => [Math.round(w.from), Math.round(w.to), w.by])`) });
        if (!(after !== null && Math.abs(after - before.y) <= 3)) assert.fail(`at ${w} wide the turn read stayed: ${await told()}`);
      }
      // Still the reader's: never put back at the end.
      assert.ok((await app.run(`window.__t.state().gap`)) > 400);
    } finally {
      await app.close();
    }
  });

  test(`a long thread scrolled a little at a time across its first turn under Show earlier: never back and forth, nothing written at rest (${width}x${height})`, { timeout: 480_000 }, async (t) => {
    const { app, long } = await workspace(t, width, height, 600);
    try {
      await openThread(app, long);
      await sleep(1_500);
      await app.run(PROBE);
      // Older pieces held back (never asked of the hub): the window's top stays where it opened, so its first turn comes
      // to be drawn under Show earlier. Asked for ahead of it as the reader scrolls up (autoMore.ts), they would be read
      // in well before.
      await app.run(`(() => { const c = __pill.the(), post = c.post.bind(c); window.__holdMore = true; c.post = (m) => (window.__holdMore && m && m.op === 'more' ? undefined : post(m)); return true; })()`);
      const EARLIER = `!!${MSGS}.querySelector(':scope > .th-earlier')`;
      const at = () => app.run(`(() => { const t = window.__t, k = t.mid(); return { k, y: k && t.y(k), earlier: ${EARLIER}, ...t.state() }; })()`);

      step("up, a wheel at a time, until the first turn is drawn under Show earlier");
      for (let i = 0; i < 200 && !(await app.run(EARLIER)); i++) {
        await wheel(app, width < 600 ? -300 : -400);
        await app.run(`window.__t.still()`);
      }
      const top = await at();
      assert.ok(top.earlier, `Show earlier drawn above the first turn: ${J(top)}`);
      // Well below the top of what is drawn (`NEAR_TOP`, thread/autoMore.ts).
      assert.ok(top.top > 200, `well below the top of the thread (no older pieces asked for): ${J(top)}`);

      // One small wheel, let come to rest: the turn read moved by the reader's scroll alone; then half a second at rest
      // there, nothing written and nothing moved.
      const off = [];
      const busy = [];
      const seen = [];
      const small = async (delta, i) => {
        const before = await at();
        await wheel(app, delta);
        await app.run(`window.__t.still()`);
        // Past what the spacer gives back once the scroll is still: at rest is after it.
        await sleep(REST_MS);
        await app.run(`window.__t.still()`);
        const after = await app.run(`(() => { const t = window.__t; let wrote = 0; for (const w of t.log.slice(${before.writes})) wrote += w.to - w.from; return { y: t.y(${J(before.k)}), wrote, earlier: ${EARLIER}, ...t.state() }; })()`);
        const own = after.top - before.top - after.wrote;
        // The middle of the screen between two turns (their gap) reads no turn: only what was written is told then.
        if (before.k && (after.y === null || Math.abs(after.y - before.y + own) > 2)) off.push({ i, delta, k: before.k, moved: after.y === null ? null : Math.round(after.y - before.y), own: Math.round(own), wrote: Math.round(after.wrote) });
        else if (!before.k && Math.abs(after.wrote) > 0.5) off.push({ i, delta, k: null, own: Math.round(own), wrote: Math.round(after.wrote) });
        await sleep(500);
        const rest = await app.run(`(() => { const t = window.__t; return { y: t.y(${J(before.k)}), ...t.state() }; })()`);
        if (rest.writes !== after.writes || rest.top !== after.top) busy.push({ i, delta, at: Math.round(after.top), writes: rest.writes - after.writes, log: await app.run(`window.__t.log.slice(${after.writes}, ${after.writes} + 6).map((w) => [Math.round(w.from), Math.round(w.to)])`) });
        seen.push(after.earlier);
        return after;
      };

      // Turns are let go of only well past where they are drawn (virtual.ts): each way is stepped until it crosses.
      step("down, 40 at a time, until the first turn is let go of; up until it is drawn again; and again");
      let i = 0;
      const until = async (delta, want) => {
        for (let n = 1; n <= 60; n++) if ((await small(delta, i++)).earlier === want) return n;
        return -1;
      };
      const crossings = [];
      for (const [delta, want] of [
        [40, false],
        [-40, true],
        [40, false],
        [-40, true],
      ]) {
        crossings.push(await until(delta, want));
        // At rest just past it, then one step back across and one more: the boundary itself, both ways.
        await small(-delta, i++);
        await small(delta, i++);
      }
      assert.ok(crossings.every((n) => n > 0), `crossed where the first turn is drawn, down and up, twice: ${J({ crossings, seen })}`);
      assert.deepEqual(off, [], `the turn read moved by more than the reader's scroll: ${J(off.slice(0, 8))}`);
      assert.deepEqual(busy, [], `written or moved at rest: ${J(busy.slice(0, 6))}`);

      step("still scrolls both ways freely: a long way up and down again");
      // Plain wheels, each let come to rest (`wheels` stops where the middle of the screen falls between two turns).
      const roll = async (delta, n) => {
        for (let j = 0; j < n; j++) {
          await wheel(app, delta);
          await app.run(`window.__t.still()`);
        }
        return at();
      };
      // Down first: the edge is near the top of the thread (the overscan shipped), and up from there would reach where
      // older pieces are read in (NEAR_TOP), moving the scroll by what came in above, which is no scroll of the reader's.
      const from = await at();
      const down = await roll(120, 12);
      const up = await roll(-120, 6);
      assert.ok(down.top > from.top + 400 && up.top < down.top - 200, `moved freely both ways: ${J({ from: from.top, up: up.top, down: down.top })}`);

      step("older pieces let through again, the window's first turn under Show earlier: a page read in there, the turn read held");
      for (let i = 0; i < 200 && !(await app.run(EARLIER)); i++) {
        await wheel(app, width < 600 ? -300 : -400);
        await app.run(`window.__t.still()`);
      }
      await app.run(`(window.__t.after = () => __pill.the().thread(${J(long)})?.after ?? null, true)`);
      const before = await at();
      const after0 = await app.run(`window.__t.after()`);
      await app.run(`(window.__holdMore = false, window.__t.frames = [], window.__t.sampling = true)`);
      await app.run(`document.querySelector('.th .th-earlier button').click()`);
      await app.until(`(window.__t.after() ?? 0) < ${after0}`, 30_000);
      await app.run(`window.__t.still()`);
      await sleep(REST_MS);
      await app.run(`window.__t.still()`);
      await app.run(`(window.__t.sampling = false)`);
      const landed = await app.run(JUMPS);
      assert.deepEqual(landed.jumps, [], `frames where the turn read jumped as the page came in at Show earlier: ${J(landed.jumps.slice(0, 6))}`);
      const y = await app.run(`window.__t.y(${J(before.k)})`);
      assert.ok(y !== null && Math.abs(y - before.y) <= 2, `the turn read held as the page came in: ${J({ k: before.k, was: before.y, now: y })}`);
    } finally {
      await app.close();
    }
  });

  test(`a live thread scrolled up from its end, a few pixels or by a held scrollbar, is never pulled back down (${width}x${height})`, { timeout: 300_000 }, async (t) => {
    const { app, long } = await workspace(t, width, height, 300);
    try {
      const project = app.world.projects[0];
      cmd(app.hub, "thread.create", { project, title: "A long stream", harness: "claude-code" });
      let short;
      for (let i = 0; i < 100 && !short; i++) {
        short = rows(app.hub, "thread").find((t) => t.project === project && t.title === "A long stream")?.id;
        if (!short) await sleep(200);
      }
      assert.ok(short, "the short thread made");

      for (const [kind, id] of [
        ["short", short],
        ["long", long],
      ]) {
        step(`${kind}: a long reply asked for, the thread opened and held at the end while it streams`);
        cmd(app.hub, "thread.send", { thread: id, text: STREAM_LONG });
        await openThread(app, id);
        // The reply under way: its message drawn (a thread already longer than the pane fills it before), a turn after
        // it, then grown a good way since; held at the end all along.
        const replying = `(() => { const s = ${MSGS}, me = [...s.querySelectorAll(':scope > article.me')].pop(); return !!me && me.textContent.includes(${J(STREAM_ASK)}) && !!me.nextElementSibling?.matches('[data-k]'); })()`;
        await app.until(replying, 60_000);
        await replyGrown(app);
        await app.run(PROBE);
        const streaming = () => rows(app.hub, "thread").find((t) => t.id === id)?.state === "running";
        assert.ok(streaming(), `${kind}: still streaming`);

        step(`${kind}: a trackpad's small wheels up from the very end, then the reply streams on below`);
        for (const d of [-15, -20, -25]) {
          await wheel(app, d);
          await sleep(40);
        }
        await sleep(200);
        // What the reader reads at the top of the screen, held to be found again in each sample.
        const off = await app.run(`(window.__t.line(), { ...window.__t.state(), read: window.__t.heldY() })`);
        const samples = [];
        for (let i = 0; i < 40; i++) {
          await sleep(100);
          samples.push(await app.run(`({ ...window.__t.state(), read: window.__t.heldY() })`));
        }
        const last = samples.at(-1);
        const pulled = samples.filter((s) => s.top > off.top + 2);
        if (pulled.length) console.log(`${kind} samples: ${J([off, ...samples.slice(0, 12)].map((x) => [x.top, x.gap, x.h, x.me, x.first, x.n, x.last, x.jump]))}`);
        if (pulled.length) console.log(`${kind} moves the app did not make: ${J(await app.run(`window.__t.moves.slice(-12)`))}`);
        assert.deepEqual(pulled, [], `${kind}: never pulled back down (scrolled up to ${off.top}): ${J(pulled.slice(0, 5))}`);
        assert.ok(grew(off, last), `${kind}: the reply went on streaming below: ${J({ off, last })}`);
        assert.ok(off.gap > 30 && last.gap > off.gap + 40, `${kind}: the end moves away as the reply grows: ${J({ off, last })}`);
        const down = await app.run(`window.__t.log.slice(${off.writes}).filter((w) => w.to > w.from + 0.5)`);
        assert.deepEqual(down, [], `${kind}: the app never scrolled it down while it streamed below`);
        // What is read at the top of the screen never moved, and once settled nothing is written at all: a long thread
        // may make up once for the range it draws when it is let go of (not seen), never after.
        const moved = samples.filter((x) => x.read === null || Math.abs(x.read - off.read) > 1);
        assert.deepEqual(moved.map((x) => x.read), [], `${kind}: what is read at the top stayed where it was (${off.read})`);
        assert.equal(last.writes, samples[9].writes, `${kind}: nothing written once settled: ${J(await app.run(`window.__t.log.slice(${off.writes}).map((w) => [Math.round(w.from), Math.round(w.to)])`))}`);
        if (kind === "short") assert.equal(last.writes, off.writes, `${kind}: nothing written at all while it streamed below`);
        assert.equal(last.jump, true, `${kind}: Jump to latest offered`);

        step(`${kind}: back down to the end by the reader's wheel: held there again, and it follows the reply`);
        for (let i = 0; i < 60; i++) {
          if ((await app.run(`window.__t.state().gap`)) <= 2) break;
          await wheel(app, 250);
          await sleep(60);
        }
        // At the end within a moment of each piece that comes (one may have just been drawn when it is looked at).
        const back = await app.until(`(() => { const s = window.__t.state(); return s.gap <= 2 && !s.jump && s; })()`, 3_000).catch(async () => app.run(`window.__t.state()`));
        assert.ok(streaming(), `${kind}: still streaming`);
        assert.ok(back.gap <= 2 && !back.jump, `${kind}: following the end again, Jump to latest gone: ${J(back)}`);

        step(`${kind}: held down and dragged up a little (a scrollbar's thumb, a finger): never pulled back while held, nor after`);
        const at = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height * 0.6 }; })()`);
        await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", clickCount: 1 });
        for (let i = 0; i < 5; i++) {
          await app.run(`(window.__t.drag(-12), new Promise((r) => requestAnimationFrame(r)))`);
        }
        await sleep(100);
        const held = await app.run(`window.__t.state()`);
        const holding = [];
        for (let i = 0; i < 15; i++) {
          await sleep(100);
          holding.push(await app.run(`window.__t.state()`));
        }
        await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", clickCount: 1 });
        for (let i = 0; i < 8; i++) {
          await sleep(100);
          holding.push(await app.run(`window.__t.state()`));
        }
        assert.ok(grew(held, holding.at(-1)), `${kind}: the reply went on streaming below: ${J({ held, last: holding.at(-1) })}`);
        const dragged = holding.filter((s) => s.top > held.top + 2);
        assert.deepEqual(dragged, [], `${kind}: never pulled back down while held or after (at ${held.top}): ${J(dragged.slice(0, 5))}`);
        assert.equal(holding.at(-1).jump, true, `${kind}: Jump to latest offered`);

        step(`${kind}: Jump to latest: at the end, following the reply again`);
        await app.run(`document.querySelector('.th .desk-dn').click()`);
        const jumped = await app.until(`(() => { const s = window.__t.state(); return s.gap <= 2 && !s.jump && s; })()`, 3_000).catch(async () => app.run(`window.__t.state()`));
        await sleep(800);
        // The reply itself grown, never the whole thread's height (`replyGrown`).
        const grown = `(s.last !== ${J(jumped.last)} || s.tall > ${jumped.tall})`;
        const following = await app.until(`(() => { const s = window.__t.state(); return s.gap <= 2 && ${grown} && s; })()`, 3_000).catch(async () => app.run(`window.__t.state()`));
        assert.ok(streaming(), `${kind}: still streaming`);
        assert.ok(jumped.gap <= 2 && following.gap <= 2 && (following.last !== jumped.last || following.tall > jumped.tall) && !following.jump, `${kind}: following the end: ${J({ jumped, following })}`);

        // Stop this reply before the next thread asks for its own.
        await stopStream(app.hub, id);
      }
    } finally {
      await app.close();
    }
  });

  test(`a live thread at its end follows it through thoughts, actions, clicks, a scroll down and a scrollbar let go of unseen; scrolled up a little it never moves, through a wobble and a queued message taken (${width}x${height})`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ ...BUILD, width, height, signal: t.signal });
    try {
      const project = app.world.projects[0];
      cmd(app.hub, "thread.create", { project, title: "Follow along", harness: "claude-code" });
      let id;
      for (let i = 0; i < 100 && !id; i++) {
        id = rows(app.hub, "thread").find((t) => t.project === project && t.title === "Follow along")?.id;
        if (!id) await sleep(200);
      }
      assert.ok(id, "the thread made");
      const row = () => rows(app.hub, "thread").find((t) => t.id === id);
      const streaming = () => row()?.state === "running";
      cmd(app.hub, "thread.send", { thread: id, text: STREAM_LONG });
      await openThread(app, id);
      const replying = `(() => { const s = ${MSGS}, me = [...s.querySelectorAll(':scope > article.me')].pop(); return !!me && me.textContent.includes(${J(STREAM_ASK)}) && !!me.nextElementSibling?.matches('[data-k]'); })()`;
      await app.until(replying, 60_000);
      await replyGrown(app);
      await app.run(PROBE);
      assert.ok(streaming(), "still streaming");
      const at = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: r.left + r.width * 0.4, y: r.top + r.height / 2 }; })()`);
      // Every frame from `from` on at the very end, Jump to latest never offered, and the thread grown meanwhile.
      const followed = (what, fs, from = 0) => {
        const seen = fs.slice(from);
        assert.ok(seen.length > 10, `${what}: frames looked at: ${seen.length}`);
        const off = seen.filter((f) => f.gap > 2 || f.jump);
        assert.deepEqual(off.slice(0, 5), [], `${what}: at the end in every frame, Jump to latest never offered (${off.length} of ${seen.length} off)`);
      };

      step("at the end: a click on the reply's words while it streams, then a scroll down: still following");
      // Grown on purpose as well as by the stream, right after the click and after each wheel (while the reader's input
      // is still theirs, `own()`): every frame from before the click on is at the very end.
      await app.run(`(() => { const s = ${MSGS}; const d = document.createElement('div'); d.className = 't-grow-a'; d.style.height = '0px'; s.append(d); window.__growA = (px) => (d.style.height = parseFloat(d.style.height) + px + 'px'); return true; })()`);
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
      await app.run(FRAMES_ON);
      const hc = await app.run(`${MSGS}.scrollHeight`);
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", clickCount: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", clickCount: 1 });
      for (let i = 0; i < 4; i++) await app.run(`(window.__growA(20), new Promise((r) => requestAnimationFrame(() => r(true))))`);
      await sleep(1_600);
      for (let i = 0; i < 3; i++) {
        await wheel(app, 120);
        await app.run(`(window.__growA(20), new Promise((r) => requestAnimationFrame(() => r(true))))`);
        await sleep(150);
      }
      await sleep(600);
      const clicked = await app.run(FRAMES_OFF);
      assert.ok(clicked.at(-1).h - hc >= 140, `grown by 140 (forced) or more meanwhile: ${hc} → ${clicked.at(-1).h}`);
      followed("a click, then a scroll down, the thread grown during each", clicked);
      await app.run(`(${MSGS}.querySelector(':scope > .t-grow-a')?.remove(), true)`);

      step("scrolled up a little (a trackpad's tick), then a tiny wobble down: still where the reader left it");
      // Every frame across letting go, sampled from before the wheel: where the wheel came in (the frame and the write
      // it came after, heard before the thread hears it), so the frames that let go of the end are looked at too.
      await app.run(`(() => { const t = window.__t; t.frames = []; t.upAt = null; addEventListener('wheel', (e) => { if (e.deltaY < 0 && t.upAt === null) t.upAt = { frame: t.frames.length, write: t.log.length }; }, { capture: true }); t.sampling = true; return true; })()`);
      // Waited for by frames drawn, not by time: a slow renderer (a software-drawn 2x pane while a long reply streams
      // draws well under 60 a second) would otherwise leave too few frames on either side to look at.
      await sleep(250);
      await app.until(`window.__t.frames.length > 4`, 10_000).catch(() => null);
      await wheel(app, -25);
      await sleep(150);
      await wheel(app, 2);
      await sleep(300);
      await app.until(`(() => { const t = window.__t; return t.upAt !== null && t.frames.length - t.upAt.frame > 12; })()`, 10_000).catch(() => null);
      const across = await app.run(`(() => { const t = window.__t; t.sampling = false; return { frames: t.frames.splice(0), upAt: t.upAt, log: t.log.map((w) => [w.from, w.to]) }; })()`);
      assert.ok(across.upAt && across.upAt.frame > 3 && across.frames.length - across.upAt.frame > 10, `frames sampled before and after the wheel up: ${J({ upAt: across.upAt, n: across.frames.length })}`);
      assert.deepEqual(across.log.slice(across.upAt.write).filter(([from, to]) => to > from + 0.5), [], "from the wheel up on, the app never scrolled it down");
      // A turn on screen as the wheel came: from then on it moves only by the reader's own scroll (what the scroll moved
      // less what the app wrote), never as the end is let go of or as the reply streams below.
      const wrote = (n) => across.log.slice(0, n).reduce((sum, [from, to]) => sum + to - from, 0);
      const base = across.frames[across.upAt.frame - 1];
      const after = across.frames.slice(across.upAt.frame - 1);
      // The lowest turn starting above 400px (the streaming reply itself, its top far above the screen, as often as not).
      const k = Object.keys(base.ys)
        .filter((key) => base.ys[key] < 400 && after.every((f) => f.ys[key] !== undefined))
        .sort((x, y) => base.ys[y] - base.ys[x])[0];
      assert.ok(k, `a turn drawn in every frame from the wheel on: ${J(Object.entries(base.ys).slice(-4))}`);
      const at0 = base.ys[k] + base.top - wrote(base.writes);
      const moved = after.map((f, i) => ({ i, d: Math.round(f.ys[k] + f.top - wrote(f.writes) - at0), top: Math.round(f.top) })).filter((x) => Math.abs(x.d) > 2);
      assert.deepEqual(moved.slice(0, 5), [], `the turn read moved only by the reader's scroll in every frame letting go (${moved.length} of ${after.length} off)`);
      const off = await app.run(`(window.__t.line(), { ...window.__t.state(), read: window.__t.heldY() })`);
      assert.equal(off.jump, true, `let go of: Jump to latest offered: ${J(off)}`);
      assert.ok(off.gap > 4, `short of the end: ${J(off)}`);
      const wobbled = [];
      for (let i = 0; i < 20; i++) {
        await sleep(100);
        wobbled.push(await app.run(`({ ...window.__t.state(), read: window.__t.heldY() })`));
      }
      assert.ok(wobbled.at(-1).h - off.h > 30, `the reply went on streaming below (${off.h} → ${wobbled.at(-1).h})`);
      const pulled = wobbled.filter((x) => Math.abs(x.top - off.top) > 1 || x.read === null || Math.abs(x.read - off.read) > 1 || !x.jump);
      assert.deepEqual(pulled.slice(0, 5), [], `never moved, never held at the end again (at ${off.top}, reading ${off.read})`);
      assert.deepEqual(await app.run(`window.__t.log.slice(${off.writes}).filter((w) => w.to > w.from + 0.5)`), [], "the app never scrolled it down");

      step("still scrolled up: a message queued meanwhile is taken by the next turn, whose work plays below: nothing moves");
      cmd(app.hub, "thread.send", { thread: id, text: LIVE_ASK });
      for (let i = 0; i < 100 && !(row()?.queued ?? []).some((m) => m.text === LIVE_ASK); i++) await sleep(150);
      assert.ok((row()?.queued ?? []).some((m) => m.text === LIVE_ASK), "held by the hub for the next turn");
      const before = await app.run(`(window.__t.line(), { ...window.__t.state(), read: window.__t.heldY() })`);
      cmd(app.hub, "thread.interrupt", { thread: id });
      for (let i = 0; i < 150 && (row()?.queued ?? []).length; i++) await sleep(100);
      assert.equal((row()?.queued ?? []).length, 0, "the queued message was taken");
      const drained = [];
      for (let i = 0; i < 30; i++) {
        await sleep(100);
        drained.push(await app.run(`({ ...window.__t.state(), read: window.__t.heldY() })`));
      }
      assert.ok(streaming(), "the next turn runs");
      const yanked = drained.filter((x) => Math.abs(x.top - before.top) > 1 || x.read === null || Math.abs(x.read - before.read) > 1 || !x.jump);
      assert.deepEqual(yanked.slice(0, 5), [], `never taken to the end, never moved (at ${before.top}, reading ${before.read})`);
      assert.deepEqual(await app.run(`window.__t.log.slice(${before.writes}).filter((w) => w.to > w.from + 0.5)`), [], "the app never scrolled it down");

      step("a scrollbar's thumb pressed and dragged down to the end, its letting go never told (macOS): following again");
      await app.run(`(${MSGS}.dispatchEvent(new PointerEvent('pointerdown', { button: 0, buttons: 1, bubbles: true })), true)`);
      for (let i = 0; i < 80; i++) {
        const gap = await app.run(`(window.__t.drag(200), new Promise((r) => requestAnimationFrame(() => r(window.__t.state().gap))))`);
        if (gap <= 0.5) break;
      }
      await app.run(`(${MSGS}.dispatchEvent(new Event('scrollend')), true)`);
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
      const released = await app.run(`window.__t.state()`);
      assert.ok(released.gap <= 2 && !released.jump, `at the end, Jump to latest gone: ${J(released)}`);
      // Grown meanwhile (the live work goes on): put at its end each time, with no pointer let go of or moved.
      await app.run(`(() => { const s = ${MSGS}; const d = document.createElement('div'); d.className = 't-grow'; d.style.height = '0px'; s.append(d); window.__grow = (px) => (d.style.height = parseFloat(d.style.height) + px + 'px'); return true; })()`);
      await app.run(FRAMES_ON);
      for (let i = 0; i < 12; i++) await app.run(`(window.__grow(30), new Promise((r) => setTimeout(r, 60)))`);
      await sleep(200);
      const dragged = await app.run(FRAMES_OFF);
      followed("let go of unseen on the scrollbar", dragged, 2);
      await app.run(`(${MSGS}.querySelector(':scope > .t-grow')?.remove(), true)`);

      step("at the end with no input: a thought, commands run and failed, a file read, a subagent, each folding into the run before it");
      await stopStream(app.hub, id);
      await app.until(`(() => { const s = ${MSGS}; return s.scrollHeight - s.clientHeight - s.scrollTop <= 2 && !document.querySelector('.th .desk-dn'); })()`, 5_000);
      const hl = await app.run(`${MSGS}.scrollHeight`);
      await app.run(FRAMES_ON);
      cmd(app.hub, "thread.send", { thread: id, text: LIVE_ASK });
      await sleep(6_000);
      const played = await app.run(FRAMES_OFF);
      assert.ok(played.some((f) => f.h !== hl), `the live work drawn at the end: ${hl} → ${played.at(-1).h}`);
      followed("live work, no input", played);
      await stopStream(app.hub, id);
    } finally {
      await app.close();
    }
  });

  test(`keys typed into an ask in a live thread, or a widget's own keys, never let go of its end; a slow finger drag up does, and a running row at the top never moves (${width}x${height})`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ ...BUILD, width, height, signal: t.signal });
    try {
      const project = app.world.projects[0];
      cmd(app.hub, "thread.create", { project, title: "Keys and fingers", harness: "claude-code" });
      let id;
      for (let i = 0; i < 100 && !id; i++) {
        id = rows(app.hub, "thread").find((t) => t.project === project && t.title === "Keys and fingers")?.id;
        if (!id) await sleep(200);
      }
      assert.ok(id, "the thread made");
      cmd(app.hub, "thread.send", { thread: id, text: STREAM_LONG });
      await openThread(app, id);
      const replying = `(() => { const s = ${MSGS}, me = [...s.querySelectorAll(':scope > article.me')].pop(); return !!me && me.textContent.includes(${J(STREAM_ASK)}) && !!me.nextElementSibling?.matches('[data-k]'); })()`;
      await app.until(replying, 60_000);
      // Taller than the pane, held at its end.
      await app.until(`(() => { const s = ${MSGS}; return s.scrollHeight > s.clientHeight + 300 && s.scrollHeight - s.clientHeight - s.scrollTop <= 2; })()`, 60_000);
      const streaming = () => rows(app.hub, "thread").find((t) => t.id === id)?.state === "running";

      step("an ask in the thread waiting for words, its field typed in while the reply streams on: still held at the end");
      const out = cmd(app.hub, "ask.raise", { thread: id, title: "Which part first?", context: "The parts are read in order unless one is more pressing.", parts: [{ kind: "text", question: "Which part first?" }] });
      assert.ok(out.ok !== false, J(out).slice(0, 300));
      const FIELD = `[...${MSGS}.querySelectorAll('input[type=text], textarea')].pop()`;
      await app.until(`!!(${FIELD}) && ${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 2`, 30_000);
      await app.run(PROBE);
      await app.run(`(${FIELD}.focus(), document.activeElement === ${FIELD})`);
      const press = async (key, code, vk, modifiers = 0, text) => {
        await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers, ...(text ? { text, unmodifiedText: text } : {}) });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers });
      };
      for (const word of ["I", "think"]) {
        for (const ch of word) await app.send("Input.insertText", { text: ch });
        await press(" ", "Space", 32, 8, " ");
      }
      // Keys that move the caret in the field, never the thread (Page Up in a one-line field scrolls what it sits in:
      // that is the reader's own scroll, and not tried here).
      await press("ArrowUp", "ArrowUp", 38);
      await press("Home", "Home", 36);
      const typed = [];
      for (let i = 0; i < 12; i++) {
        await sleep(100);
        typed.push(await app.run(`window.__t.state()`));
      }
      assert.ok(streaming(), "still streaming");
      assert.deepEqual(typed.filter((x) => x.gap > 300), [], `the thread itself never scrolled up while typing: ${J(typed.slice(-3))}`);
      assert.deepEqual(typed.filter((x) => x.jump), [], `Jump to latest never offered while typing in the ask: ${J(typed.slice(-3))}`);
      const held = await app.until(`(() => { const s = window.__t.state(); return s.gap <= 2 && s; })()`, 3_000).catch(async () => app.run(`window.__t.state()`));
      assert.ok(held.gap <= 2 && held.h > typed[0].h, `still following the reply: ${J({ first: typed[0], held })}`);

      if (width > 600) {
        step("a sidebar row's own key (Alt+Up reorders it): the thread is still held at its end");
        await app.run(`(() => { const b = document.querySelector('.col button, .col a[href]'); b?.focus(); return !!b; })()`);
        await press("ArrowUp", "ArrowUp", 38, 1);
        await sleep(600);
        const alt = await app.until(`(() => { const s = window.__t.state(); return s.gap <= 2 && !s.jump && s; })()`, 3_000).catch(async () => app.run(`window.__t.state()`));
        assert.ok(alt.gap <= 2 && !alt.jump, `still held after Alt+Up in the sidebar: ${J(alt)}`);
      }

      step("a finger dragged slowly down the thread (under a pixel a move): let go of the end, never pulled back down");
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
      const at = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height * 0.4) }; })()`);
      // Told only if it fails: what the finger said to the thread, and every scroll after it, the app's and not.
      const before = await app.run(`(() => {
        const t = window.__t, s = ${MSGS}, under = document.elementFromPoint(${at.x}, ${at.y});
        t.input = [];
        for (const e of ['touchstart', 'touchmove', 'touchend', 'touchcancel', 'pointerdown', 'pointerup', 'pointercancel']) s.addEventListener(e, (ev) => (e === 'touchstart' && (t.touched = ev.target), t.input.push([e, Math.round(performance.now()), Math.round(ev.touches?.[0]?.clientY ?? ev.clientY ?? -1)])), { capture: true, passive: true });
        return { writes: t.log.length, moves: t.moves.length, under: under ? under.tagName + '.' + (under.className || '') : null, at: Math.round(performance.now()), ...t.state() };
      })()`);
      const told = async (after) =>
        J({ before, after, input: await app.run(`window.__t.input.length > 18 ? window.__t.input.slice(0, 12).concat(window.__t.input.slice(-6)) : window.__t.input`), touched: await app.run(`(() => { const n = window.__t.touched; return n ? { what: n.nodeName + '.' + (n.className || ''), connected: n.isConnected } : null; })()`), moves: await app.run(`window.__t.moves.slice(${before.moves})`), writes: await app.run(`window.__t.log.slice(${before.writes}).map((w) => [Math.round(w.at), Math.round(w.from), Math.round(w.to), w.by])`) });
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
      for (let i = 1; i <= 60; i++) {
        await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: at.x, y: at.y + i * 0.8 }] });
        await sleep(16);
      }
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await sleep(300);
      const let_ = await app.run(`window.__t.state()`);
      const after = [];
      for (let i = 0; i < 20; i++) {
        await sleep(100);
        after.push(await app.run(`window.__t.state()`));
      }
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      assert.ok(streaming(), "still streaming");
      const pulled = after.filter((x) => x.top > let_.top + 2);
      if (!after.at(-1).jump || pulled.length) console.log(`slow drag: ${await told([let_, ...after].map((x) => [x.top, x.gap, x.h, x.jump, x.writes]))}`);
      assert.equal(after.at(-1).jump, true, `let go of: Jump to latest offered (${J(after.at(-1))})`);
      assert.deepEqual(pulled, [], `never pulled back down after the slow drag (at ${let_.top}): ${J(pulled.slice(0, 3))}`);
      assert.ok(after.at(-1).h > let_.h, "the reply went on streaming below");

      step("the top of the screen across a running row's orbiting dot while the reply streams below: nothing written, nothing moves");
      // A running row as the thread draws one (its orbiting dot turning, the app's own styles), at the top of the reply.
      await app.run(`(() => {
        const turn = [...${MSGS}.querySelectorAll(':scope > [data-k]')].pop();
        const row = document.createElement('div');
        row.className = 'arun t-run';
        row.innerHTML = '<span class="run mv"><i></i></span><span class="one">cargo test</span>';
        turn.prepend(row);
        return getComputedStyle(row.querySelector('.run.mv')).animationName;
      })()`);
      const spin = `[...${MSGS}.querySelectorAll('.t-run .run.mv')].find((e) => e.getBoundingClientRect().height > 0)`;
      await app.until(`!!(${spin}) && getComputedStyle(${spin}).animationName !== 'none'`, 10_000);
      // The reader's own scroll (as a held scrollbar does) to put the screen's top a few pixels into the running row.
      await app.run(`(() => { const r = (${spin}).getBoundingClientRect(), m = ${MSGS}.getBoundingClientRect(); window.__t.drag(r.top - m.top + 3); return true; })()`);
      await sleep(400);
      const row = await app.run(`(() => { const sp = ${spin}, m = ${MSGS}.getBoundingClientRect(); window.__row = sp.parentElement; return { y: window.__row.getBoundingClientRect().top - m.top, spin: sp.getBoundingClientRect().top - m.top, ...window.__t.state() }; })()`);
      assert.ok(row.spin < 0 && row.spin > -20, `the screen's top is across the running row's dot: ${J(row)}`);
      const still = [];
      for (let i = 0; i < 20; i++) {
        await sleep(100);
        still.push(await app.run(`({ y: window.__row.isConnected ? window.__row.getBoundingClientRect().top - ${MSGS}.getBoundingClientRect().top : null, ...window.__t.state() })`));
      }
      assert.ok(streaming(), "still streaming");
      assert.ok(still.at(-1).h > row.h, "the reply went on streaming below");
      assert.equal(still.at(-1).writes, row.writes, `nothing written while the row runs at the top: ${J(await app.run(`window.__t.log.slice(${row.writes}).map((w) => [Math.round(w.from), Math.round(w.to)])`))}`);
      assert.deepEqual(still.filter((x) => x.y === null || Math.abs(x.y - row.y) > 1).map((x) => x.y), [], `the running row never moved (${row.y})`);

      step("a fling down that coasts on past the reader's last input (about 2 s, no input after its first wheel): reaching the end holds it there again");
      const flung = await app.run(`({ moves: window.__t.moves.length, writes: window.__t.log.length, at: Math.round(performance.now()) })`);
      // The fling's own scrolls, made in the page from its wheel on: one in every frame drawn, however long a frame takes, as
      // momentum's come, ending at the end. Never a round trip to the test apart: on a busy machine those come several
      // frames apart, and a scroll that many frames after the last is not taken for the fling's (follow.ts
      // `COAST_FRAMES`). No wheel, key or finger after the first. Each is told as [when, how far from the end before it].
      const LONG = 2_000;
      const REMEMBERED = 1_200; // how long the reader's input is (follow.ts `own`)
      await app.run(`(() => {
        const s = ${MSGS}, t = window.__t;
        t.wheels = 0;
        s.addEventListener('wheel', () => {
          if (t.wheels++) return;
          t.coast = new Promise((done) => {
            const from = performance.now(), at = [];
            let last = 0;
            requestAnimationFrame(function go() {
              const now = performance.now() - from, left = s.scrollHeight - s.clientHeight - s.scrollTop;
              at.push([Math.round(now), Math.round(left)]);
              t.drag(Math.max(2, now >= ${LONG} ? left : (left * (now - last)) / (${LONG} - last)));
              last = now;
              if (now >= ${LONG}) done(at);
              else requestAnimationFrame(go);
            });
          });
        }, { capture: true, passive: true });
        return true;
      })()`);
      // That wheel is all that makes the fling the reader's: it has to have reached the thread, not something over it.
      await wheel(app, 120);
      await app.until(`window.__t.wheels > 0`, 5_000).catch(async () => assert.fail(`the fling's wheel reached the thread: over it is ${await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(), n = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return n && n.nodeName + '.' + (n.className || ''); })()`)}`));
      const coast = await app.run(`window.__t.coast`);
      // Held there any sooner, this would say nothing of a fling the reader's input no longer speaks for.
      assert.ok(coast.find(([ms]) => ms > REMEMBERED)[1] > 40, `the fling was still short of the end once its wheel was forgotten: ${J(coast.slice(-10))}`);
      assert.equal(await app.run(`window.__t.wheels`), 1, "no input after the fling's first wheel");
      const coasted = await app.until(`(() => { const s = window.__t.state(); return s.gap <= 2 && !s.jump && s; })()`, 3_000).catch(async () => app.run(`window.__t.state()`));
      assert.ok(streaming(), "still streaming");
      // Told only if it fails: the last scrolls the app did not write ([when, by, top, gap]) and its writes since the fling.
      if (!(coasted.gap <= 2 && !coasted.jump)) assert.fail(`held at the end once the fling reached it: ${J({ coasted, flung, coast: coast.slice(-10), moves: await app.run(`window.__t.moves.slice(${flung.moves}).slice(-10)`), writes: await app.run(`window.__t.log.slice(${flung.writes}).map((w) => [Math.round(w.at), Math.round(w.from), Math.round(w.to)])`) })}`);
      await sleep(800);
      const after2 = await app.until(`(() => { const s = window.__t.state(); return s.gap <= 2 && s.h > ${coasted.h} && s; })()`, 3_000).catch(async () => app.run(`window.__t.state()`));
      assert.ok(after2.gap <= 2 && after2.h > coasted.h, `and following the reply again: ${J({ coasted, after2 })}`);

      step("a finger resting on words drawn again under it (what it touched taken off the page), then dragged slowly down: its moves never reach the thread, and still let go of the end");
      // Words at the end of the reply, as the renderer draws them and draws them again while it streams: the finger lands
      // on them, and they are put back as a copy while it rests there, longer than the reader's input is remembered
      // (so only the finger's own moves can say it is scrolling up, never the touch that began it).
      await app.run(`(() => {
        const s = ${MSGS}, turn = [...s.querySelectorAll(':scope > [data-k]')].pop(), n = document.createElement('p');
        n.textContent = 'Words drawn again under the finger.';
        n.style.cssText = 'height:160px;margin:0';
        turn.append(n);
        const t = window.__t;
        t.redrawn = n;
        t.lands = null;
        t.fin = [];
        s.addEventListener('touchstart', (ev) => (t.lands = ev.target), { capture: true, passive: true });
        for (const e of ['touchmove', 'touchend', 'touchcancel']) s.addEventListener(e, () => t.fin.push(e), { capture: true, passive: true });
        return true;
      })()`);
      // The middle of what is on screen of them: the page goes on growing below as the reply streams, and a spot at their
      // very edge can be off them by the time the finger lands.
      const ON = `(() => { const t = window.__t, n = t.redrawn, r = n.getBoundingClientRect(), m = ${MSGS}.getBoundingClientRect(), top = Math.max(r.top, m.top), bottom = Math.min(r.bottom, m.bottom); if (!n.isConnected || bottom - top < 60) return null; const at = { x: Math.round(r.left + Math.min(r.width / 2, 120)), y: Math.round((top + bottom) / 2) }; return document.elementFromPoint(at.x, at.y) === n && t.state().gap <= 2 ? at : null; })()`;
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
      // The finger put down on the words: again (taken back first) if it landed elsewhere, the words having moved between the
      // look and the touch. Where it landed is told if it never did.
      let spot = null;
      let pre = null;
      const missed = [];
      for (let i = 0; i < 3; i++) {
        spot = await app.until(ON, 10_000).catch(async () => assert.fail(`the words at the end were on screen to touch: ${J(await app.run(`window.__t.state()`))}`));
        pre = await app.run(`(window.__t.lands = null, window.__t.state())`);
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: spot.x, y: spot.y }] });
        const landed = await app.run(`(() => { const t = window.__t, n = t.lands; return n === t.redrawn ? null : { spot: ${J(spot)}, on: n ? n.nodeName + '.' + (n.className || '') : 'outside the thread', words: (() => { const r = t.redrawn.getBoundingClientRect(); return [Math.round(r.top), Math.round(r.bottom)]; })() }; })()`);
        if (!landed) break;
        missed.push(landed);
        // Taken back, never lifted: a lift would be a tap on whatever it landed on (a fold, a button, a link streamed in).
        await app.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
        await sleep(300);
      }
      const swapped = await app.run(`(() => { const t = window.__t, n = t.redrawn, ok = t.lands === n; n.replaceWith(n.cloneNode(true)); t.fin = []; return { ok, connected: n.isConnected }; })()`);
      assert.deepEqual(swapped, { ok: true, connected: false }, `the finger landed on the words, then taken off the page (missed: ${J(missed)})`);
      await sleep(1_400);
      for (let i = 1; i <= 60; i++) {
        await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: spot.x, y: spot.y + i * 0.8 }] });
        await sleep(16);
      }
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await sleep(300);
      const gone = await app.run(`window.__t.state()`);
      const later = [];
      for (let i = 0; i < 20; i++) {
        await sleep(100);
        later.push(await app.run(`window.__t.state()`));
      }
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      const heard = await app.run(`window.__t.fin`);
      assert.deepEqual(heard, [], "the finger's moves and its lifting never reached the thread itself (aimed at the words taken off it)");
      assert.ok(streaming(), "still streaming");
      const back = later.filter((x) => x.top > gone.top + 2);
      assert.equal(later.at(-1).jump, true, `let go of: Jump to latest offered (${J({ pre, gone, last: later.at(-1) })})`);
      assert.deepEqual(back, [], `never pulled back down after the slow drag (at ${gone.top}): ${J(back.slice(0, 3))}`);
      assert.ok(later.at(-1).h > gone.h, "the reply went on streaming below");
    } finally {
      await app.close();
    }
  });
}

// A long thread with older history not read in yet: the spacer above its turns makes room for that history (virtual.ts
// `reserve`), and the scrollbar's track stands for it. A click on the track there (or a thumb dragged there fast, an
// iPhone's indicator scrubbed) lands in that room, above every turn held: the window's top is put on screen at once, with
// no blank frame drawn, never the thread's end; and it stays there at rest.
test("a long thread's scrollbar track clicked a third of the way down, in the room for older history: the window's top on screen, never its end, no blank frame (1440x900)", { timeout: 300_000 }, async (t) => {
  const { app, long } = await workspace(t, 1440, 900, 600);
  try {
    await openThread(app, long);
    await sleep(1_500);
    await app.run(PROBE);
    const room = await app.run(`(() => { const s = ${MSGS}, c = s.firstElementChild; return { vsp: !!(c && c.classList.contains('vsp')), sp: c ? c.offsetHeight : 0, h: s.scrollHeight }; })()`);
    assert.ok(room.vsp && room.sp > room.h * 0.3, `room above the turns held: ${J(room)}`);
    await app.run(`(window.__t.frames = [], window.__t.sampling = true)`);
    await sleep(250);
    const w0 = (await app.run(`window.__t.state()`)).writes;
    // The reader's own jump (not the app's write): a third of the way down the track.
    await app.run(`(window.__t.drag(Math.round(${MSGS}.scrollHeight * 0.3) - ${MSGS}.scrollTop), true)`);
    await app.run(`window.__t.still()`);
    await sleep(REST_MS);
    await app.run(`window.__t.still()`);
    await app.run(`(window.__t.sampling = false)`);
    const landed = await app.run(`window.__t.state()`);
    assert.ok(landed.gap > landed.c, `never put at the thread's end: ${J(landed)}`);
    // The app's first write after the jump puts the window's top on screen (older pieces read in there after it, the
    // turn read held, move the scroll on by their height).
    const writes = await app.run(`window.__t.log.slice(${w0}).map((w) => [Math.round(w.from), Math.round(w.to), w.vsp])`);
    assert.ok(writes.length > 0 && writes[0][1] <= 1, `the window's top put on screen: ${J({ writes: writes.slice(0, 4), landed })}`);
    const blank = await app.run(`window.__t.frames.filter((f) => f.blank).map(({ ys, ...f }) => ({ ...f, top: Math.round(f.top) }))`);
    const frames = await app.run(`window.__t.frames.length`);
    assert.ok(frames > 5, `frames seen: ${frames}`);
    assert.deepEqual(blank.slice(0, 4), [], `frames drawn with no turn on screen after the jump: ${blank.length}`);
    // At rest: it stays.
    const rest = await app.run(`window.__t.state()`);
    await sleep(800);
    const later = await app.run(`window.__t.state()`);
    assert.ok(Math.abs(later.top - rest.top) <= 1 && later.gap > later.c, `stays at the window's top at rest: ${J({ rest, later })}`);
  } finally {
    await app.close();
  }
});

test("an earlier message edited and sent again while scrolled up: its new reply is followed to the end, Jump to latest gone (1440x900)", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ ...BUILD, width: 1440, height: 900, signal: t.signal });
  try {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Edit and resend", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, J(made));
    const id = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(id)})`);
    const row = () => rows(app.hub, "thread").find((t) => t.id === id);
    // Sent as the member (their own message, so it may be edited), a long reply asked for and let run tall.
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(STREAM_LONG)} }).answer`);
    assert.equal(sent.ok, true, J(sent));
    await openThread(app, id);
    await app.until(`(() => { const s = ${MSGS}; return !!s && s.scrollHeight > s.clientHeight + 1200; })()`, 120_000);
    await stopStream(app.hub, id);
    await sleep(500);
    await app.run(PROBE);

    step("scrolled up to the first message: let go of the end, Jump to latest offered");
    for (let i = 0; i < 60; i++) {
      if ((await app.run(`window.__t.state().top`)) <= 1) break;
      await wheel(app, -600);
      await sleep(120);
    }
    await app.run(`window.__t.still()`);
    const up = await app.run(`window.__t.state()`);
    assert.ok(up.top <= 1 && up.gap > 400 && up.jump, `scrolled up, short of the end: ${J(up)}`);

    step("the earlier message edited and sent again: its new reply is followed to the end, Jump to latest gone");
    const press = async (expr) => {
      await app.until(`!!(${expr})`, 10_000);
      const at = await app.run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    };
    await press(`${MSGS}.querySelector(':scope > article.me .me-edit')`);
    await app.until(`!!${MSGS}.querySelector('.me-ed-t')`, 5_000);
    const edited = `${STREAM_ASK} 599`;
    await app.run(`(() => { const t = ${MSGS}.querySelector('.me-ed-t'); t.value = ${J(edited)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await press(`${MSGS}.querySelector('.me-ed-a .btn.pri')`);
    for (let i = 0; i < 150 && row()?.state !== "running"; i++) await sleep(100);
    assert.equal(row()?.state, "running", "the edited message runs again");
    const followed = await app
      .until(`(() => { const s = window.__t.state(); return s.h > s.c + 400 && s.gap <= 2 && !s.jump && s; })()`, 90_000)
      .catch(async () => app.run(`window.__t.state()`));
    assert.ok(followed.h > followed.c + 400 && followed.gap <= 2 && !followed.jump, `the new reply grew past the pane and is followed, Jump to latest gone: ${J(followed)}`);
    const later = await app
      .until(`(() => { const s = window.__t.state(); return s.h > ${followed.h} + 200 && s.gap <= 2 && s; })()`, 30_000)
      .catch(async () => app.run(`window.__t.state()`));
    assert.ok(later.h > followed.h + 200 && later.gap <= 2 && !later.jump, `still following as it grows: ${J({ followed, later })}`);
    await stopStream(app.hub, id);

  } finally {
    await app.close();
  }
});

test("a message sent carrying a reference while scrolled up: its reply is followed to the end, Jump to latest gone (1440x900)", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ ...BUILD, width: 1440, height: 900, signal: t.signal });
  try {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Send with a reference", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, J(made));
    const id = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(id)})`);
    const row = () => rows(app.hub, "thread").find((t) => t.id === id);
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(STREAM_LONG)} }).answer`);
    assert.equal(sent.ok, true, J(sent));
    await openThread(app, id);
    await app.until(`(() => { const s = ${MSGS}; return !!s && s.scrollHeight > s.clientHeight + 1200; })()`, 120_000);
    await stopStream(app.hub, id);
    await sleep(500);
    await app.run(PROBE);
    const press = async (expr) => {
      await app.until(`!!(${expr})`, 10_000);
      const at = await app.run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    };

    step("scrolled up: a message carrying a reference (thread.send_attached, never drawn as sent at once) is followed to the end");
    const other = await app.run(`__pill.the().send("thread.create", { project: null, title: "Referenced", harness: "claude-code" }).answer`);
    assert.equal(other.ok, true, J(other));
    await sleep(500);
    for (let i = 0; i < 60; i++) {
      if ((await app.run(`window.__t.state().top`)) <= 1) break;
      await wheel(app, -600);
      await sleep(120);
    }
    await app.run(`window.__t.still()`);
    const up2 = await app.run(`window.__t.state()`);
    assert.ok(up2.gap > 400 && up2.jump, `scrolled up, short of the end: ${J(up2)}`);
    const field = `document.querySelector('.th #msg')`;
    await app.until(`!!${field}?.__api`, 10_000);
    await app.run(`(${field}.focus(), ${field}.__api.focus(), true)`);
    for (const ch of `${STREAM_ASK} 598 `) await app.send("Input.insertText", { text: ch });
    await app.until(`${field}.textContent.includes(${J(`${STREAM_ASK} 598`)})`, 5_000);
    await app.run(`(() => { ${field}.__api.insertChip({ type: 'ref', value: ${J(other.output.row.id)}, label: 'Referenced', data: { kind: 'thread' } }); return true; })()`);
    await app.until(`!!${field}.querySelector('.ich[data-token-type=ref]') && ${field}.textContent.includes(${J(`${STREAM_ASK} 598`)})`, 5_000);
    // What is looked at is the thread: the composer sends it as thread.send_attached (no bubble drawn at once, so no
    // `pnd` id for the thread to see) and tells the thread it sent. The message goes on to the stand-in hub as the same
    // words sent alone (thread.send: no bubble either), for a reply the stand-in node streams to be followed; how the
    // hub reads a reference is not what this looks at.
    await app.run(`(() => { const p = __pill.the(); const o = p.send; window.__sentNames = []; window.__answers = []; p.send = (n, a, x) => { window.__sentNames.push(n); const r = n === 'thread.send_attached' ? o.call(p, 'thread.send', { thread: a.thread, text: ${J(`${STREAM_ASK} 598`)} }) : o.call(p, n, a, x); if (n === 'thread.send_attached') Promise.resolve(r.answer).then((v) => window.__answers.push(v), (e) => window.__answers.push(String(e))); return r; }; return true; })()`);
    await press(`document.querySelector('.th .sendc .snd')`);
    await app.until(`window.__sentNames.includes('thread.send_attached')`, 5_000);
    assert.equal(await app.run(`window.__sentNames.includes('thread.send')`), false, "the composer sent it as thread.send_attached alone");
    const why = async () =>
      J({ answers: await app.run(`window.__answers`), row: (({ state, turn }) => ({ state, turn }))(row() ?? {}), said: await app.run(`document.querySelector('.th .cmp')?.querySelector('[role=alert], .why, .cmp-why')?.textContent ?? null`), last: await app.run(`[...${MSGS}.querySelectorAll(':scope > article.me')].pop()?.textContent.slice(0, 120) ?? null`), at: await app.run(`window.__t.state()`) });
    await app.until(`window.__answers.length > 0`, 30_000).catch(async () => assert.fail(`the hub took it: ${await why()}`));
    assert.equal(await app.run(`window.__answers[0]?.ok`), true, `the hub took it: ${await why()}`);
    const pinned = await app
      .until(`(() => { const s = window.__t.state(); return s.h > ${up2.h} + 200 && s.gap <= 2 && !s.jump && s; })()`, 90_000)
      .catch(async () => app.run(`window.__t.state()`));
    if (!(pinned.h > up2.h + 200 && pinned.gap <= 2 && !pinned.jump)) assert.fail(`its reply followed to the end, Jump to latest gone: ${J({ up2, pinned })} ${await why()}`);
    const still = await app
      .until(`(() => { const s = window.__t.state(); return s.h > ${pinned.h} + 200 && s.gap <= 2 && s; })()`, 30_000)
      .catch(async () => app.run(`window.__t.state()`));
    assert.ok(still.h > pinned.h + 200 && still.gap <= 2 && !still.jump, `still following as it grows: ${J({ pinned, still })}`);
    await stopStream(app.hub, id);
  } finally {
    await app.close();
  }
});

// A fling up a long thread, as a phone's or a tablet's momentum (a finger's swipe let go of, the compositor coasting on)
// or a desktop's quick wheel runs it: turns drawn and measured above the screen are taken up by the spacer above them,
// never by a write to the scroll while that spacer is there (a write mid-fling is what a WebKit phone draws as the
// screen yanked back or snapped on). No frame drawn moves the turn read by more than the scroll; at rest the spacer's
// take-up is given back; flung on to the top, the first turn arrives with no blank above it.
for (const [width, height, finger] of [
  [390, 844, true],
  [834, 1194, true],
  [1440, 900, false],
  // A short pane: a phone on its side (or a keyboard up): the end let go of with less than one turn's estimate of screen.
  [844, 390, true],
  // Shorter still: a phone on its side with the browser's bars shown. Flung on to the top, a rest on the way after the
  // last older page is read in kept no room in the spacer for the thread's opening turns, drawn taller than estimated:
  // the scroll was written mid-fling with the spacer drawn (waves/active #46205, virtual.ts `spare`).
  [844, 346, true],
]) {
  test(`a long thread flung up fast: never a write while turns are above those drawn, no frame jumps, the top reached with no blank above it (${width}x${height}${finger ? " touch" : ""})`, { timeout: 480_000 }, async (t) => {
    const { app, long } = await workspace(t, width, height, 600);
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await openThread(app, long);
      await sleep(1_500);
      await app.run(PROBE);
      // Where the window starts (its `after`) in every frame sampled: older pieces read in drop it.
      await app.run(`(window.__t.after = () => __pill.the().thread(${J(long)})?.after ?? null, true)`);
      const at = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height * 0.3) }; })()`);
      // A fling: a scroll a frame (16ms apart), fast at first and slowing as momentum does, `dy` up in all. Chrome's own
      // synthetic gesture moves nothing on a headless page with touch emulated: the wheel stands in for the finger (the
      // list reads only where the scroll went).
      const fling = async (dy) => {
        let left = dy;
        for (let v = dy / 12; left > 0; v = Math.max(8, v * 0.9)) {
          const step = Math.min(left, Math.round(v));
          await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: -step });
          left -= step;
          await sleep(16);
        }
      };
      const TOPSP = `!!(${MSGS}.firstElementChild && ${MSGS}.firstElementChild.classList.contains('vsp'))`;

      // The writes between two frames, for a message: where they went and what made them.
      const writesIn = (f) => app.run(`(() => { const t = window.__t, f = ${f}; return t.log.slice(t.frames[f - 1].writes, t.frames[f].writes).map((w) => [Math.round(w.from), Math.round(w.to), w.by]); })()`);

      step("let go of the end by a first wheel up, every frame sampled: the turn read moves by the scroll alone");
      // The first scroll up from the end lets go of it (the end no longer followed, the range found from the screen, the
      // turns above it drawn in place of the spacer): no frame of it is drawn with the turn read anywhere but where the
      // scroll put it.
      await app.run(`(window.__t.frames = [], window.__t.sampling = true)`);
      await sleep(250);
      const w0 = (await app.run(`window.__t.state()`)).writes;
      await wheel(app, -399);
      await app.run(`window.__t.still()`);
      await sleep(REST_MS);
      await app.run(`window.__t.still()`);
      await app.run(`(window.__t.sampling = false)`);
      const off = await app.run(`window.__t.state()`);
      assert.ok(off.jump && off.gap > 100, `let go of the end: ${J(off)}`);
      const detach = await app.run(JUMPS);
      assert.ok(detach.frames > 10, `frames seen: ${detach.frames}`);
      const detachWrites = await app.run(`window.__t.log.slice(${w0}).map((w) => [Math.round(w.from), Math.round(w.to), w.by])`);
      const around = detach.jumps.length ? await app.run(`window.__t.frames.slice(Math.max(0, ${detach.jumps[0].frame} - 2), ${detach.jumps[0].frame} + 2).map(({ ys, ...f }) => ({ ...f, top: Math.round(f.top) }))`) : [];
      assert.deepEqual(detach.jumps, [], `frames where the turn read jumped as the end was let go of: ${J(detach.jumps.slice(0, 6))}; the writes in the first: ${J(detach.jumps.length ? await writesIn(detach.jumps[0].frame) : [])}; all: ${J(detachWrites.slice(0, 8))}; frames around it: ${J(around)}`);
      // The thread's pane kept its size in every frame as the end was let go of: Jump to latest (the Desk's band, there
      // only while away) is laid over the thread's foot, never a 44px row taken from the pane. Taken from it, the pane
      // resized on the very frame of the reader's first scroll up, and both follows read it as the end moving: the end
      // written back under the reader (a write down by 44px), the turn read nudged (waves/active #43654).
      const panes = await app.run(`[...new Set(window.__t.frames.map((f) => f.c))]`);
      assert.equal(panes.length, 1, `the pane resized as the end was let go of: ${J({ panes, frames: await app.run(`window.__t.frames.filter((f, i, a) => i && f.c !== a[i - 1].c).slice(0, 4).map(({ ys, ...f }) => ({ ...f, top: Math.round(f.top) }))`) })}`);
      assert.deepEqual(await app.run(`window.__t.log.slice(${w0}).filter((w) => w.end && w.to > w.from + 0.5).map((w) => [Math.round(w.from), Math.round(w.to), w.by])`), [], "nothing wrote the scroll back to the end as it was let go of");

      step("back to the end (Jump to latest), then let go of it by a fling straight off it: no frame jumps either");
      // A fling's first frames come several wheels at a time, the end let go of in the middle of them.
      await app.run(`(window.__t.frames = [], window.__t.sampling = true)`);
      await app.run(`document.querySelector('.th .desk-dn').click()`);
      await app.until(`(() => { const s = window.__t.state(); return !s.jump && s.gap <= 2; })()`, 10_000);
      await sleep(REST_MS);
      await app.run(`window.__t.still()`);
      // Held again: Jump to latest gone from over the thread's foot, the pane as it was.
      const backPanes = await app.run(`[...new Set(window.__t.frames.map((f) => f.c))]`);
      assert.deepEqual(backPanes, panes, "the pane kept its size as Jump to latest took it back to the end");
      await app.run(`(window.__t.frames = [], window.__t.sampling = true)`);
      await sleep(250);
      await fling(Math.round(height * 1.6));
      await app.run(`window.__t.still()`);
      await sleep(REST_MS);
      await app.run(`window.__t.still()`);
      await app.run(`(window.__t.sampling = false)`);
      const offFling = await app.run(`window.__t.state()`);
      assert.ok(offFling.jump && offFling.gap > height, `let go of the end by the fling: ${J(offFling)}`);
      const detach2 = await app.run(JUMPS);
      assert.ok(detach2.frames > 10, `frames seen: ${detach2.frames}`);
      const around2 = detach2.jumps.length ? await app.run(`window.__t.frames.slice(Math.max(0, ${detach2.jumps[0].frame} - 2), ${detach2.jumps[0].frame} + 2).map(({ ys, ...f }) => ({ ...f, top: Math.round(f.top) }))`) : [];
      assert.deepEqual(detach2.jumps, [], `frames where the turn read jumped as a fling let go of the end: ${J(detach2.jumps.slice(0, 6))}; the writes in the first: ${J(detach2.jumps.length ? await writesIn(detach2.jumps[0].frame) : [])}; frames around it: ${J(around2)}`);
      assert.deepEqual(await app.run(`[...new Set(window.__t.frames.map((f) => f.c))]`), panes, "the pane kept its size as the fling let go of the end");

      step("flung up, again and again, through turns never drawn or measured");
      await app.run(`(window.__t.frames = [], window.__t.sampling = true)`);
      const from = await app.run(`window.__t.state()`);
      for (let i = 0; i < 6; i++) {
        await fling(Math.round(height * 1.6));
        await sleep(120);
      }
      await app.run(`window.__t.still()`);
      await app.run(`(window.__t.sampling = false)`);
      const mid = await app.run(`({ ...window.__t.state(), spacer: ${TOPSP} })`);
      // How far the reader's own flings took it: the scroll's move less the app's own writes (a page of older pieces read
      // in on the way is given back at the rest after, by a write down by its height, the turn read still).
      const wrote = await app.run(`window.__t.log.slice(${from.writes}).reduce((a, w) => a + (w.to - w.from), 0)`);
      assert.ok(from.top - mid.top + wrote > height * 3, `flung a long way up: ${J({ from: from.top, to: mid.top, wrote })}`);
      assert.ok(mid.spacer, `still turns above those drawn: ${J(mid)}`);
      // Mid-fling: a write within 120ms of a scroll of the reader's (a fling's scrolls come a frame apart). What the spacer
      // gives back once the scroll has been still longer is no write mid-fling.
      const above = await app.run(`(() => { const t = window.__t; return t.log.filter((w) => w.vsp && !w.end && t.moves.some((m) => m[0] <= w.at + 1 && w.at - m[0] < 120)).map((w) => [Math.round(w.from), Math.round(w.to), w.by]); })()`);
      assert.deepEqual(above, [], `the scroll written mid-fling while turns were above those drawn: ${J(above.slice(0, 6))}`);
      const quick = await app.run(JUMPS);
      assert.ok(quick.frames > 20, `frames seen: ${quick.frames}`);
      const jumpWrites = quick.jumps.length ? await writesIn(quick.jumps[0].frame) : [];
      assert.deepEqual(quick.jumps, [], `frames where the turn read jumped: ${J(quick.jumps.slice(0, 12))}; the writes in the first: ${J(jumpWrites)}`);

      step("at rest: what the spacer took up given back, the turn read still");
      const k = await app.run(`window.__t.mid()`);
      const y0 = await app.run(`window.__t.y(${J(k)})`);
      await sleep(REST_MS);
      await app.run(`window.__t.still()`);
      const y1 = await app.run(`window.__t.y(${J(k)})`);
      assert.ok(y1 !== null && Math.abs(y1 - y0) <= 1, `the turn read held as it was given back: ${J({ k, y0, y1 })}`);
      const rested = await app.run(`window.__t.state()`);
      await sleep(600);
      assert.equal((await app.run(`window.__t.state()`)).writes, rested.writes, "nothing more written at rest");

      step("flung on to the top, across the window's tops (older pieces read in ahead of the first turn): no frame jumps, no write with the spacer drawn");
      // Every frame sampled on the way: the window's older pieces are asked for while turns are still above those drawn
      // (autoMore.ts) and read in there, taken up by the room the spacer above makes for them (virtual.ts `reserve`):
      // never a write to the scroll mid-fling while that spacer is drawn, and no frame drawn with the turn read moved.
      await app.run(`(window.__t.frames = [], window.__t.sampling = true)`);
      const b0 = (await app.run(`window.__t.state()`)).writes;
      for (let i = 0; i < Math.ceil(80 * (844 / height)); i++) {
        const s = await app.run(`({ top: ${MSGS}.scrollTop, spacer: ${TOPSP} })`);
        if (s.top <= 0 && !s.spacer) break;
        await fling(Math.round(height * 2));
        await sleep(120);
      }
      await sleep(REST_MS);
      await app.run(`window.__t.still()`);
      await app.run(`(window.__t.sampling = false)`);
      const toTop = await app.run(`(() => {
        const t = window.__t, fs = t.frames;
        // A window's top crossed: older pieces read in above it (its start dropped) from one frame to the next; read in
        // late, with the first turn drawn (no spacer left above it to take them up).
        let tops = 0, late = 0;
        for (let i = 1; i < fs.length; i++) if (fs[i - 1].after !== null && fs[i].after !== null && fs[i].after < fs[i - 1].after) (tops++, !fs[i - 1].vsp && late++);
        const ws = t.log.slice(${b0}).filter((w) => !w.end && t.moves.some((m) => m[0] <= w.at + 1 && w.at - m[0] < 120));
        // Each such write with the spacer drawn, told with the frames either side of it (where the window started, the
        // spacer's height, the first turn drawn) and every window top crossed (a page read in: from, to, the spacer then).
        const at = (w) => { const i = t.log.indexOf(w), f = fs.findIndex((x) => x.writes > i); const one = (x) => x && { top: Math.round(x.top), sp: x.sp, after: x.after, first: x.first, n: x.n, h: x.h }; return f < 0 ? null : [one(fs[f - 1]), one(fs[f])]; };
        const pages = [];
        for (let i = 1; i < fs.length; i++) if (fs[i - 1].after !== null && fs[i].after !== null && fs[i].after < fs[i - 1].after) pages.push({ frame: i, after: [fs[i - 1].after, fs[i].after], sp: [fs[i - 1].sp, fs[i].sp], top: Math.round(fs[i].top), h: [fs[i - 1].h, fs[i].h] });
        const spaced = ws.filter((w) => w.vsp);
        return { frames: fs.length, tops, late, writes: ws.length, withSpacer: spaced.length, sample: ws.slice(0, 4).map((w) => [Math.round(w.from), Math.round(w.to), w.vsp, w.by]), ...(spaced.length ? { around: spaced.slice(0, 3).map(at), pages } : {}) };
      })()`);
      console.log(`window tops crossed on the way to the top (${width}x${height}): ${J(toTop)}`);
      assert.ok(toTop.tops >= 1, `at least one window's top crossed: ${J(toTop)}`);
      assert.equal(toTop.withSpacer, 0, `the scroll written mid-fling with the spacer drawn on the way to the top: ${J(toTop)}`);
      assert.equal(toTop.late, 0, `every window top crossed with the page read in ahead of it (none with the first turn drawn): ${J(toTop)}`);
      const boundary = await app.run(JUMPS);
      assert.deepEqual(boundary.jumps, [], `frames where the turn read jumped on the way to the top: ${J(boundary.jumps.slice(0, 8))}; the writes in the first: ${J(boundary.jumps.length ? await writesIn(boundary.jumps[0].frame) : [])}; ${J(toTop)}`);
      const top = await app.run(`(() => {
        const s = ${MSGS}, c = s.firstElementChild, pad = parseFloat(getComputedStyle(s).paddingTop) || 0;
        return { top: s.scrollTop, first: c ? c.className : null, gap: c ? Math.round(c.getBoundingClientRect().top - s.getBoundingClientRect().top - pad) : null };
      })()`);
      assert.equal(top.top, 0, `at the top: ${J(top)}`);
      assert.ok(top.first && !/\bvsp\b/.test(top.first), `the first thing drawn is no spacer: ${J(top)}`);
      assert.ok(Math.abs(top.gap) <= 1, `nothing blank above it: ${J(top)}`);
    } finally {
      await app.close();
    }
  });
}

// Send from the end (itm_01MA9NXXH02TTXHA9HBCRK5KKN): a message the reader sends while at the end of the thread takes
// them down with it, at a desktop's size and under a finger at a tablet's and a phone's. Idle or running, one line or
// many (the composer shrinking as it clears), right after a click or a tap on a turn or a scroll back down to the end
// (the reader's own input still counting), with a reference (thread.send_attached), steered into a running turn or
// queued for the next: the message sent is on screen above the composer, the thread at its very end, and Jump to latest
// never offered, in every frame from a moment after Send on.
for (const [width, height, finger] of [
  [1440, 900, false],
  [834, 1194, true],
  [390, 844, true],
]) {
  test(`a message sent from the end of a thread takes the reader down with it: idle, many lines, after a click or a scroll, with a reference, steered and queued (${width}x${height}${finger ? " touch" : ""})`, { timeout: 480_000 }, async (t) => {
    const app = await openApp({ ...BUILD, width, height, signal: t.signal });
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Send from the end", harness: "claude-code" }).answer`);
      assert.equal(made.ok, true, J(made));
      const id = made.output.row.id;
      await app.until(`!!__pill.the().row('thread', ${J(id)})`);
      const row = () => rows(app.hub, "thread").find((t) => t.id === id);
      const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(STREAM_LONG)} }).answer`);
      assert.equal(sent.ok, true, J(sent));
      await openThread(app, id);
      await app.until(`(() => { const s = ${MSGS}; return !!s && s.scrollHeight > s.clientHeight + 1500; })()`, 120_000);
      await stopStream(app.hub, id);
      await sleep(600);
      await app.run(PROBE);
      const field = `document.querySelector('.th #msg')`;
      const SND = `document.querySelector('.th .sendc .snd')`;
      const QUEUE = `[...document.querySelectorAll('.th .sendc button')].find((b) => b.textContent.trim() === 'Queue')`;
      const at = async (expr, fx = 0.5) => app.run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: r.left + r.width * ${fx}, y: r.top + r.height / 2 }; })()`);
      /** A click, or a tap under a finger. */
      const tap = async (p) => {
        if (finger) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: p.x, y: p.y }] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        } else {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y });
          for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: "left", clickCount: 1 });
        }
      };
      /** A finger's drag over the thread, `dy` down the screen (a finger moving up scrolls the thread down). */
      const swipe = async (dy) => {
        const p = await at(MSGS, 0.4);
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: p.x, y: p.y }] });
        for (let i = 1; i <= 10; i++) await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: p.x, y: p.y + (dy * i) / 10 }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      };
      const key = async (k, shift = false) => {
        const vk = { Enter: 13 }[k];
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code: k, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers: shift ? 8 : 0, text: "\r", unmodifiedText: "\r" });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code: k, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers: shift ? 8 : 0 });
      };
      const write = async (text) => {
        await app.until(`!!${field}?.__api`, 10_000);
        await app.run(`(${field}.focus(), ${field}.__api.focus(), true)`);
        const lines = text.split("\n");
        for (let i = 0; i < lines.length; i++) {
          if (i) await key("Enter", true);
          await app.send("Input.insertText", { text: lines[i] });
        }
        await app.until(`${field}.textContent.includes(${J(lines.at(-1))})`, 5_000);
      };
      // At rest: no turn, none waiting to start (`queued`: a message the turn took, a slot not yet given) and nothing
      // queued, and still so a second later (a queued message taken between two looks starts its turn just after).
      const idle = async () => {
        let still = 0;
        for (let i = 0; i < 300; i++) {
          const t = row();
          if (t && t.state !== "running" && t.state !== "queued" && !t.turn && !(t.queued ?? []).length) {
            if (++still >= 5) return;
          } else still = 0;
          if (i === 150) cmd(app.hub, "thread.interrupt", { thread: id });
          await sleep(200);
        }
        throw new Error(`the thread did not come to rest: ${J((({ state, turn, queued }) => ({ state, turn, queued }))(row() ?? {}))}`);
      };
      const toTheEnd = async () => {
        await app.run(`(() => { const s = ${MSGS}; s.scrollTop = s.scrollHeight; return true; })()`);
        await app.until(`(() => { const s = window.__t.state(); return s.gap <= 1 && !s.jump; })()`, 10_000).catch(async () => {
          // Let go of the end earlier (Jump to latest offered): its button takes the reader back.
          if (await app.run(`!!document.querySelector('.th .desk-dn')`)) await tap(await at(`document.querySelector('.th .desk-dn')`));
          await app.until(`(() => { const s = window.__t.state(); return s.gap <= 1 && !s.jump; })()`, 10_000);
        });
        await app.run(`window.__t.still()`);
      };
      /** Where the message sent stands: on screen above the composer, and the thread at its end, Jump to latest gone. */
      const SEEN = (mark) => `(() => {
        const s = ${MSGS}, box = s.getBoundingClientRect();
        const me = [...s.querySelectorAll(':scope > article.me, :scope > [data-k]')].filter((a) => a.textContent.includes(${J(mark)})).pop();
        const r = me ? me.getBoundingClientRect() : null;
        const cmp = document.querySelector('.th .cmp, .th #msg');
        const c = cmp ? cmp.getBoundingClientRect() : null;
        return { me: !!me, inView: !!r && r.top >= box.top - 1 && r.bottom <= box.bottom + 1 && (!c || r.bottom <= c.top + 1), gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), jump: !!document.querySelector('.th .desk-dn'), top: Math.round(s.scrollTop), h: s.scrollHeight, c: s.clientHeight, meBottom: r && Math.round(r.bottom - box.top), meTop: r && Math.round(r.top - box.top), view: Math.round(box.height), anchor: s.dataset.anchor ?? null };
      })()`;
      const fails = [];
      /** Sends `mark` (typed as `text`) by `how`, from where `before` leaves the reader, and judges where it lands. */
      // `waits`: sent to a thread that takes no message now (a blocking ask): queued, never drawn as sent at once, so the
      // thread at its end is what is judged, and the message on screen wherever the thread draws it.
      // `steer`: given to a running turn: never held at the top (promptAnchor.ts), the end followed as before.
      const sendCase = async (what, { text, before, how = "enter", within = 6_000, running = false, waits = false, steer = false }) => {
        step(what);
        const mark = text.split("\n").at(-1);
        await write(text);
        if (before) await before();
        const from = await app.run(`window.__t.state()`);
        // Waiting: it must never be drawn as sent at once (a `pnd` bubble): the Send this case is about is the one no
        // bubble tells the thread of (Composer.tsx `message`, `takes() === false`).
        if (waits)
          await app.run(`(() => {
            window.__pnd = false;
            const look = () => { if ([...document.querySelectorAll('.th article.me[data-pending^="pnd"]')].some((a) => a.textContent.includes(${J(mark)}))) window.__pnd = true; };
            window.__pndWatch?.disconnect();
            window.__pndWatch = new MutationObserver(look);
            window.__pndWatch.observe(document.querySelector('.th'), { childList: true, subtree: true });
            return true;
          })()`);
        await app.run(FRAMES_ON);
        const sentAt = Date.now();
        if (how === "queue") await tap(await at(QUEUE));
        else if (how === "enter" && !finger) await key("Enter");
        else await tap(await at(SND));
        let seen = null;
        const end = Date.now() + within;
        for (; Date.now() < end; await sleep(100)) {
          seen = await app.run(SEEN(mark));
          if ((how === "queue" || waits || seen.me) && (how === "queue" || waits || seen.inView) && ((seen.gap <= 2 && !seen.jump) || seen.anchor === "parked")) break;
        }
        // The frames drawn from here on: what was drawn before the Send landed (Jump to latest offered, as it was) is not judged.
        const landed = await app.run(`window.__fs.length`);
        // Held there for a second and a half more (the composer settling, the copy replacing what was drawn as sent).
        await sleep(1_500);
        const later = await app.run(SEEN(mark));
        const frames = await app.run(FRAMES_OFF);
        if (waits) assert.equal(await app.run(`(window.__pndWatch.disconnect(), window.__pnd)`), false, `${what}: queued, never drawn as sent at once`);
        const loose = how === "queue" || waits;
        // Prompt-to-Top (promptAnchor.ts): the message sent is held at the top of the screen, the room below it reaching
        // the screen's foot (no gap, Jump to latest not offered); once its reply fills the screen it parks there, the
        // rest below the fold and Jump to latest offered: never left behind, never chased.
        const settled = (s) => (s.gap <= 2 && !s.jump) || s.anchor === "parked";
        const ok = (s) => (loose || (s.me && s.inView)) && (!waits || !s.me || s.inView) && settled(s);
        // Held there since: read in every frame as it is drawn (a reply streaming in grows the thread between a read
        // here and the frame that follows it, so a read between frames can be short of the end for that moment).
        const tail = frames.slice(landed);
        const held = (loose || (later.me && later.inView)) && tail.length > 5 && tail.every(settled);
        // Sent from the end of a long thread and drawn as sent at once (a `pnd` bubble): held at the top of the screen,
        // once settled (steered into a running turn, the turn's last pieces may still land above it first).
        const atTop = loose || later.anchor !== "anchored" || (later.meTop !== null && later.meTop <= 40);
        const res = { what, ms: Date.now() - sentAt, from, seen, later, atTop, drawnAt: waits ? await app.run(`(() => { const e = [...document.querySelectorAll('.th *')].filter((n) => n.children.length === 0 && n.textContent.includes(${J(mark)})).pop(); return e ? e.closest('.msgs') ? 'thread' : e.closest('.qs, .cmp, form') ? 'composer' : (e.parentElement?.className ?? 'elsewhere') : null; })()`) : undefined, frames: frames.length, off: frames.filter((f) => f.gap > 2 || f.jump).length, lastFrames: frames.slice(-6), writes: await app.run(`window.__t.log.slice(-6).map((w) => [Math.round(w.from), Math.round(w.to), w.end])`), row: (({ state, turn }) => ({ state, turn }))(row() ?? {}) };
        console.log(`send-at-bottom ${width}x${height}${finger ? " touch" : ""}: ${ok(seen) && held && atTop && (!steer || (later.anchor === null && tail.every((f) => !f.anchor))) ? "OK" : "FAIL"} ${J(res)}`);
        const unheld = !steer || (later.anchor === null && tail.every((f) => !f.anchor));
        res.unheld = unheld;
        if (!(ok(seen) && held && atTop && unheld)) fails.push(res);
        if (!running) await idle();
      };

      await idle();
      await toTheEnd();
      await sendCase("idle, one line, from the end", { text: "send-at-bottom one line" });
      await toTheEnd();
      await sendCase("idle, many lines (the composer shrinks as it clears)", { text: "send-at-bottom many\nlines\nof\nwords\nhere\nsend-at-bottom many lines" });
      await toTheEnd();
      const TURN_IN_VIEW = `([...${MSGS}.querySelectorAll(':scope > [data-k]')].filter((a) => { const r = a.getBoundingClientRect(), b = ${MSGS}.getBoundingClientRect(); return r.top > b.top + 20 && r.bottom < b.bottom - 20; }).pop() ?? [...${MSGS}.querySelectorAll(':scope > [data-k]')].pop())`;
      // A click or a tap on a turn (the reader's hand on the thread: what is on screen held, `own()` for 1.2s), then
      // Send pressed straight after: the button, or (with a keyboard) the words clicked again and Enter.
      await sendCase("idle, Send pressed straight after a click or a tap on a turn", {
        text: "send-at-bottom after a tap",
        before: async () => tap(await at(TURN_IN_VIEW, 0.3)),
        how: "button",
      });
      if (!finger) {
        await toTheEnd();
        await sendCase("idle, Enter straight after a click on a turn and back in the words", {
          text: "send-at-bottom after a click, by Enter",
          before: async () => {
            await tap(await at(TURN_IN_VIEW, 0.3));
            await tap(await at(field, 0.9));
          },
        });
      }
      await toTheEnd();
      await sendCase("idle, straight after scrolling up and back down to the end", {
        text: "send-at-bottom after a scroll",
        before: async () => {
          if (finger) {
            await swipe(240);
            await sleep(300);
            await swipe(-900);
          } else {
            await wheel(app, -240);
            await sleep(300);
            await wheel(app, 900);
          }
          await sleep(250);
        },
      });
      await toTheEnd();
      await sendCase("idle, scrolled up a little by the page (not the reader) and back, then sent", {
        text: "send-at-bottom after the page moved",
        before: async () => {
          await app.run(`(window.__t.drag(-300), true)`);
          await sleep(200);
          await app.run(`(window.__t.drag(400), true)`);
          await sleep(200);
        },
      });
      await toTheEnd();
      // A reference: thread.send_attached, sent on as the same words alone so the stand-in answers it (as above).
      const other = await app.run(`__pill.the().send("thread.create", { project: null, title: "Referenced", harness: "claude-code" }).answer`);
      assert.equal(other.ok, true, J(other));
      await app.run(`(() => { const p = __pill.the(); if (p.__sendOrig) return true; const o = (p.__sendOrig = p.send); p.send = (n, a, x) => (n === 'thread.send_attached' ? o.call(p, 'thread.send', { thread: a.thread, text: a.text }) : o.call(p, n, a, x)); return true; })()`);
      await sendCase("idle, with a reference (thread.send_attached)", {
        text: "send-at-bottom with a reference",
        before: async () => {
          await app.run(`(() => { ${field}.__api.insertChip({ type: 'ref', value: ${J(other.output.row.id)}, label: 'Referenced', data: { kind: 'thread' } }); return true; })()`);
          await app.until(`!!${field}.querySelector('.ich[data-token-type=ref]')`, 5_000);
        },
        within: 15_000,
      });
      await toTheEnd();
      // Running: a turn played piece by piece and held open; Send steers into it, Queue holds it for the next turn.
      await write(LIVE_ASK);
      if (finger) await tap(await at(SND));
      else await key("Enter");
      await app.until(`!!${QUEUE}`, 30_000);
      await toTheEnd();
      await sendCase("running, steered into the turn", { text: "send-at-bottom steered", running: true, steer: true });
      await toTheEnd();
      await sendCase("running, queued for the next turn", { text: "send-at-bottom queued", how: "queue", running: true });
      // The negative twin: scrolled up while the turn runs, Queue is no Send of theirs: the reader stays where they read.
      step("running, scrolled up: Queue keeps the reader where they are");
      for (let i = 0; i < 6; i++) {
        if (finger) await swipe(400);
        else await wheel(app, -400);
        await sleep(120);
      }
      await app.run(`window.__t.still()`);
      await write("send-at-bottom queued while reading up");
      // Where the turn read sits on screen: the list may give back what its spacer took up (a write to the scroll) while
      // the screen holds still, so the turn's place is judged, not the scroll's (as `wheels` does).
      const up = await app.run(`(() => { const t = window.__t, k = t.mid(); return { k, y: k && t.y(k), ...t.state() }; })()`);
      if (!(up.gap > 300 && up.jump && up.k)) fails.push({ what: "scrolled up before Queue", up });
      else {
        await tap(await at(QUEUE));
        await sleep(1_500);
        const stay = await app.run(`(() => { const t = window.__t; return { y: t.y(${J(up.k)}), ...t.state() }; })()`);
        const kept = stay.y !== null && Math.abs(stay.y - up.y) <= 2 && stay.jump;
        console.log(`send-at-bottom ${width}x${height}${finger ? " touch" : ""}: ${kept ? "OK" : "FAIL"} ${J({ what: "running, scrolled up: Queue keeps the reader where they are", up, stay })}`);
        if (!kept) fails.push({ what: "running, scrolled up: Queue keeps the reader where they are", up, stay });
      }
      cmd(app.hub, "thread.interrupt", { thread: id });
      // Waiting: a blocking ask holds what is sent (pending.ts `takesNow`: no message taken now, nothing drawn as sent).
      // The end let go of by the page (not the reader), as above, then Send: the reader's own say takes them down.
      await idle();
      const asked = cmd(app.hub, "ask.raise", {
        thread: id,
        title: "Pick the release window",
        blocking: true,
        context: "Two windows are free this week.",
        parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" }],
      });
      assert.ok(asked.ok !== false, `the blocking ask raised: ${J(asked).slice(0, 400)}`);
      await app.until(`!!document.querySelector('.th .ask')`, 30_000).catch(async (e) => {
        const asks = rows(app.hub, "ask").filter((a) => a.thread === id).map(({ id, state, blocking, turn }) => ({ id, state, blocking, turn }));
        // What the app holds of it and draws: its copy of the ask's row, and what in the thread is about an ask.
        const page = await app.run(`(() => {
          const p = __pill.the();
          const rows = ${J(asks.map((a) => a.id))}.map((k) => { const r = p.row('ask', k); return r ? { id: k, state: r.state, thread: r.thread, surfaced: !!r.surfaced_at } : { id: k, missing: true }; });
          const drawn = [...document.querySelectorAll('.th [class*="ask"], .th [class*="desk"], .th [data-ask]')].slice(0, 10).map((n) => n.className || n.tagName);
          return { rows, drawn, status: p.status?.state ?? null };
        })()`).catch((x) => String(x));
        throw new Error(`${e.message}: ${J({ asks, thread: (({ state, turn, queued }) => ({ state, turn, queued }))(row() ?? {}), page })}`);
      });
      await sleep(500);
      await toTheEnd();
      await sendCase("waiting on a blocking ask (takes nothing now), the end let go of by the page, then sent", {
        text: "send-at-bottom while waiting",
        before: async () => {
          await app.run(`(window.__t.drag(-300), true)`);
          await sleep(200);
          await app.run(`(window.__t.drag(400), true)`);
          await sleep(200);
        },
        waits: true,
        running: true,
      });
      assert.deepEqual(fails.map((f) => f.what), [], `every message sent from the end taken down with it: ${J(fails)}`);
    } finally {
      await app.close();
    }
  });
}

// A message sent from a window jumped to, away from the live tail (Find, Wave F): the reader's own say takes them back to
// the live tail, the message they sent on screen, the window's banner and Jump to latest gone.
test("a message sent from a window jumped to (Find) takes the reader back to the live tail with it (1440x900)", { timeout: 600_000 }, async (t) => {
  // A history long enough that its first piece is farther back from what is held than the engine reads on to (engine.ts
  // `JUMP_NEAR`): jumped to, it gets a window of its own, away from the tail, as in composer-history's far jump.
  const { app, long } = await workspace(t, 1440, 900, 1200, 1000);
  try {
    await openThread(app, long);
    await app.run(PROBE);
    // Jumped to an early piece, as a Find result far back is: the engine's window for the thread, away from its tail.
    const win = `__pill.the().thread(${J(long)})`;
    await app.run(`(window.__jw = __pill.the().watchThread(${J(long)}, () => {}), window.__jw.jumpTo(5), true)`);
    await app.until(`!!${win}?.detached && !${win}.jumping && !!document.querySelector('.th .tf-jump')`, 30_000).catch(async (e) => {
      throw new Error(`${e.message}: ${J(await app.run(`(() => { const w = ${win}; return w && { after: w.after, last: w.last, detached: w.detached, jumping: w.jumping, jumpFailed: w.jumpFailed, n: w.pieces.length }; })()`))}`);
    });
    await sleep(800);
    const away = await app.run(`({ ...window.__t.state(), banner: !!document.querySelector('.th .tf-jump') })`);
    const field = `document.querySelector('.th #msg')`;
    await app.until(`!!${field}?.__api`, 10_000);
    await app.run(`(${field}.focus(), ${field}.__api.focus(), true)`);
    const mark = "send-at-bottom from a window jumped to";
    await app.send("Input.insertText", { text: mark });
    await app.until(`${field}.textContent.includes(${J(mark)})`, 5_000);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, text: "\r", unmodifiedText: "\r" });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
    const LANDED = `(() => {
      const s = ${MSGS}, box = s.getBoundingClientRect();
      const me = [...s.querySelectorAll(':scope > [data-k]')].filter((a) => a.textContent.includes(${J(mark)})).pop();
      const r = me && me.getBoundingClientRect();
      return { me: !!me, inView: !!r && r.top >= box.top - 1 && r.bottom <= box.bottom + 1, gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), banner: !!document.querySelector('.th .tf-jump'), jump: !!document.querySelector('.th .desk-dn') };
    })()`;
    const back = await app
      .until(`(() => { const l = ${LANDED}; return l.me && l.inView && l.gap <= 2 && !l.banner && !l.jump && l; })()`, 30_000)
      .catch(async () => app.run(LANDED));
    const sentOk = back.me && back.inView && back.gap <= 2 && !back.banner && !back.jump;
    // What moved the scroll from the Send on: the app's writes (where from, by what) and every move it did not write.
    const since = sentOk ? null : await app.run(`({ writes: window.__t.log.slice(${away.writes}).slice(-12).map((w) => [Math.round(w.from), Math.round(w.to), w.end, w.by]), moves: window.__t.moves.slice(-12) })`);
    console.log(`send-at-bottom detached: ${sentOk ? "OK" : "FAIL"} ${J({ away, back, since })}`);
    assert.ok(away.banner, `the window jumped to is away from the tail: ${J(away)}`);
    assert.ok(sentOk, `back at the live tail with the message sent: ${J({ away, back, since })}`);
    await stopStream(app.hub, long);

    // The banner's own Jump to latest goes back the same way: at the live tail's end, held there, nothing offered.
    step("jumped far back again, then the banner's Jump to latest");
    await app.run(`(window.__jw.jumpTo(5), true)`);
    await app.until(`!!${win}?.detached && !${win}.jumping && !!document.querySelector('.th .tf-jump')`, 30_000);
    await sleep(800);
    const writes = await app.run(`window.__t.log.length`);
    await app.until(`!!document.querySelector('.th .tf-jump .tf-jump-b')`, 5_000);
    const b = await app.run(`(() => { const r = document.querySelector('.th .tf-jump .tf-jump-b').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.x, y: b.y });
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: b.x, y: b.y, button: "left", clickCount: 1 });
    const END = `(() => { const s = ${MSGS}; return { gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), banner: !!document.querySelector('.th .tf-jump'), jump: !!document.querySelector('.th .desk-dn') }; })()`;
    const latest = await app
      .until(`(() => { const l = ${END}; return l.gap <= 2 && !l.banner && !l.jump && l; })()`, 30_000)
      .catch(async () => ({ ...(await app.run(END)), since: await app.run(`({ writes: window.__t.log.slice(${writes}).slice(-12).map((w) => [Math.round(w.from), Math.round(w.to), w.end, w.by]), moves: window.__t.moves.slice(-12) })`) }));
    await sleep(1_000);
    const held = await app.run(END);
    const latestOk = latest.gap <= 2 && !latest.banner && !latest.jump && held.gap <= 2 && !held.jump;
    console.log(`jump-to-latest detached: ${latestOk ? "OK" : "FAIL"} ${J({ latest, held })}`);
    assert.ok(latestOk, `Jump to latest lands at the live tail's end and holds it: ${J({ latest, held })}`);
  } finally {
    await app.run(`(window.__jw?.stop(), true)`).catch(() => {});
    await app.close();
  }
});
