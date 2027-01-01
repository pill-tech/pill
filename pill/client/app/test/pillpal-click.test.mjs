// A click on a live Pill Pal (board/pillPal/anim.js, live.js, Stage.tsx): one of five click reactions,
// picked at random with equal weight and never the same group twice running (pickClickClip, pure); the
// fifth follows what the pal is doing (a startled peek while thinking or at a tool, an eager double-hop
// while it needs approval, a twist-hop otherwise). In a real browser drawing software WebGL: a click
// plays a reaction and the stage settles and stops; rapid clicks switch cleanly; a held loop (thinking)
// is kept and comes back; pressing the pal leaves a text box's focus where it was; a drag on a turntable
// spins it with no reaction, and a click in place reacts without turning it; `clickable: false` opts out;
// with reduced motion a click is a smile and a glow with nothing moving, then still again; a click during a
// one-shot (a spawn) is ignored; every click reaction that moves (and the merged spin-hop and the spawn's drop,
// bare pals with no harness too) grows the picture upward, so no tall hat, crown or halo is ever cut off at the
// top; a jump nobody clicked (the spawn, the merged spin-hop) lets pointers through its taller canvas, a click's
// keeps them, and a turntable still turns by its own box mid-spawn; the Assistant first visit's pal, bare or wearing
// its model's harness, its hops and its spawn, is never cut by the welcome pane's own top edge, on a phone, a
// tablet or a desktop; and not one console error
// or warning (but software WebGL's own "GPU stall due to ReadPixels" note).

import { test } from "node:test";
import assert from "node:assert/strict";
import { CLICK_CLIPS, CLICK_GROUPS, pickClickClip } from "../src/board/pillPal/anim.js";
import { openApp } from "./browser.mjs";
import { LIVE, mount, mouse, pose, reopen, setProps, sleep, troubles, until3d } from "./pillpal.mjs";

// The Pill Pals are drawn only on a hub without capsules (`craft/which.ts`): the demo's is told to leave those out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-capsules" });

const GROUP = { click_hop: 0, click_wave: 1, click_curious: 1, click_boop: 2, click_twirl: 3, click_twirl_ccw: 3, click_hop_2: 4, click_busy: 4, click_eager: 4 };
/** An rng that gives these numbers in turn (then the last again). */
const seq = (...xs) => {
  let i = 0;
  return () => xs[Math.min(i++, xs.length - 1)];
};

test("pickClickClip: five equal groups, never the same group twice running, the fifth by state", () => {
  assert.equal(CLICK_GROUPS, 5);
  // Every group from its own slice of the rng's range.
  for (let g = 0; g < 5; g++) assert.equal(pickClickClip("idle", null, seq((g + 0.5) / 5, 0.1)).group, g);
  // Uniform: each group about a fifth of many draws.
  const n = 20_000;
  const counts = [0, 0, 0, 0, 0];
  for (let i = 0; i < n; i++) counts[pickClickClip("idle", null).group]++;
  for (const c of counts) assert.ok(Math.abs(c / n - 0.2) < 0.02, JSON.stringify(counts));
  // With a last group, the other four, equally: never the last.
  const after = [0, 0, 0, 0, 0];
  for (let i = 0; i < n; i++) after[pickClickClip("idle", 2).group]++;
  assert.equal(after[2], 0);
  for (const g of [0, 1, 3, 4]) assert.ok(Math.abs(after[g] / n - 0.25) < 0.02, JSON.stringify(after));
  for (let g = 0; g < 5; g++) for (const r of [0, 0.3, 0.6, 0.999999]) assert.notEqual(pickClickClip("idle", g, seq(r, 0.5)).group, g);
  // Fifty draws in a row: no two running from the same group, and every one a known clip of its group.
  let last = null;
  for (let i = 0; i < 50; i++) {
    const p = pickClickClip("idle", last);
    assert.notEqual(p.group, last, `draw ${i}`);
    assert.equal(GROUP[p.clip], p.group, p.clip);
    assert.ok(CLICK_CLIPS.includes(p.clip));
    last = p.group;
  }
  // A last group that is not 0..4 is no group: all five stay open.
  assert.equal(pickClickClip("idle", 7, seq(0.99)).group, 4);
  assert.equal(pickClickClip("idle", "2", seq(0.5, 0.1)).group, 2);
  // The fifth group follows the pal's state.
  const fifth = (steady) => pickClickClip(steady, null, seq(0.99, 0.1)).clip;
  assert.equal(fifth("thinking"), "click_busy");
  assert.equal(fifth("tool"), "click_busy");
  assert.equal(fifth("approval"), "click_eager");
  assert.equal(fifth("idle"), "click_hop_2");
  assert.equal(fifth(undefined), "click_hop_2");
  // Group 1 waves or tilts its head, group 3 spins either way: both of each.
  assert.equal(pickClickClip("idle", null, seq(0.3, 0.1)).clip, "click_wave");
  assert.equal(pickClickClip("idle", null, seq(0.3, 0.9)).clip, "click_curious");
  assert.equal(pickClickClip("idle", null, seq(0.7, 0.1)).clip, "click_twirl");
  assert.equal(pickClickClip("idle", null, seq(0.7, 0.9)).clip, "click_twirl_ccw");
  const seen = new Set();
  for (let i = 0; i < 2000; i++) seen.add(pickClickClip("idle", null).clip);
  assert.deepEqual([...seen].sort(), ["click_boop", "click_curious", "click_hop", "click_hop_2", "click_twirl", "click_twirl_ccw", "click_wave"]);
  // The same rng, the same pick: pure.
  assert.deepEqual(pickClickClip("tool", 1, seq(0.8, 0.2)), pickClickClip("tool", 1, seq(0.8, 0.2)));
});

const P = (sel) => `__pillStage.pose(document.querySelector(${JSON.stringify(sel + " canvas.pps-cv")}))`;
const AT_MOST = 60_000;
const AT_REST = `new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => done(!__pillStage.stats().running)))))`;

/** The canvas's centre, on the page. */
const centre = (app, sel) => app.run(`(() => { const r = document.querySelector(${JSON.stringify(sel + " canvas")}).getBoundingClientRect(); return [Math.round(r.left + r.width / 2), Math.round(r.top + r.height / 2)]; })()`);
/**
 * Records, on every click the stage's canvas hears, the clip it plays straight after (the stage's own
 * listener goes first: it listens on the stage, capturing), in `window.__clicks[key]`.
 */
const record = (app, sel, key) =>
  app.run(`(() => { const c = document.querySelector(${JSON.stringify(sel + " canvas.pps-cv")}); (window.__clicks ??= {})[${JSON.stringify(key)}] = []; c.addEventListener('click', () => { const p = __pillStage.pose(c); window.__clicks[${JSON.stringify(key)}].push({ clip: p.clip, steady: p.steady, yaw: p.yaw, pitch: p.pitch }); }); return true; })()`);
const clicks = (app, key) => app.run(`window.__clicks[${JSON.stringify(key)}]`);
/** A real mouse click (CDP input: pointer, mouse and click events as the browser makes them). */
async function click(app, x, y) {
  await mouse(app, "mouseMoved", x, y);
  await mouse(app, "mousePressed", x, y);
  await mouse(app, "mouseReleased", x, y);
}

test("a click plays one of the click reactions, on every placement's stage, and settles", async (t) => {
  const app = await openApp({ webgl: true, signal: t.signal });
  try {
    await app.listen();
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LIVE });
    await reopen(app);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);

    // A Desk pal: on a UI edge, calm, not interactive (the composer's pal).
    const a = await mount(app, "pk-a", { role: "workhorse", handle: "workhorse-k3", hue: 4, harness: "claude-code", size: 112, edge: true, calm: true }, 200, 200);
    await until3d(app, `${P(a)}?.frames > 1`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);
    assert.ok(await app.run(`document.querySelector(${JSON.stringify(a)}).classList.contains('poke')`), "clickable by default");
    assert.equal(await app.run(`getComputedStyle(document.querySelector(${JSON.stringify(a + " canvas")})).cursor`), "pointer");
    assert.equal(await app.run(`document.querySelector(${JSON.stringify(a)}).querySelector('button')`), null, "no button inside the decoration");
    await record(app, a, "a");
    const [ax, ay] = await centre(app, a);

    // One click: a click reaction plays, frames run, back to idle, and the frame loop stops.
    const f0 = (await pose(app, a)).frames;
    await click(app, ax, ay);
    await app.until(`window.__clicks.a.length === 1`, AT_MOST);
    const [c1] = await clicks(app, "a");
    assert.ok(c1.clip.startsWith("click_") && c1.clip in GROUP, JSON.stringify(c1));
    await until3d(app, `${P(a)}?.frames > ${f0 + 3}`, AT_MOST);
    await until3d(app, `${P(a)}?.clip === 'idle'`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);
    assert.equal((await pose(app, a)).steady, "idle");

    // A second click: another group. Then rapid clicks mid-clip: each switches cleanly, never the same group twice running.
    await click(app, ax, ay);
    await app.until(`window.__clicks.a.length === 2`, AT_MOST);
    for (let i = 0; i < 6; i++) await click(app, ax, ay);
    await app.until(`window.__clicks.a.length === 8`, AT_MOST);
    const all = await clicks(app, "a");
    for (const c of all) assert.ok(c.clip in GROUP, JSON.stringify(all));
    for (let i = 1; i < all.length; i++) assert.notEqual(GROUP[all[i].clip], GROUP[all[i - 1].clip], JSON.stringify(all.map((c) => c.clip)));
    await until3d(app, `${P(a)}?.clip === 'idle'`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);

    // Thinking: a click plays a reaction over the loop and the loop is kept, then comes back.
    await setProps(app, "pk-a", { clip: "thinking" });
    await until3d(app, `${P(a)}?.clip === 'thinking'`, AT_MOST);
    await click(app, ax, ay);
    await app.until(`window.__clicks.a.length === 9`, AT_MOST);
    const busy = (await clicks(app, "a"))[8];
    assert.ok(busy.clip in GROUP, JSON.stringify(busy));
    assert.equal(busy.steady, "thinking", "the click does not change what the pal is doing");
    if (GROUP[busy.clip] === 4) assert.equal(busy.clip, "click_busy");
    await until3d(app, `${P(a)}?.clip === 'thinking'`, AT_MOST);
    assert.equal((await pose(app, a)).steady, "thinking");
    await setProps(app, "pk-a", { clip: "idle" });
    await until3d(app, `${P(a)}?.clip === 'idle'`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);

    // A text box with the focus (the composer): pressing the pal leaves the focus there, and the pal still reacts.
    await app.run(`(() => { const t = document.createElement('textarea'); t.id = 'pk-text'; t.style.cssText = 'position:fixed;left:600px;top:600px;width:200px;height:60px;z-index:99999'; document.body.appendChild(t); t.focus(); return document.activeElement === t; })()`);
    assert.equal(await app.run(`document.activeElement?.id`), "pk-text");
    await click(app, ax, ay);
    await app.until(`window.__clicks.a.length === 10`, AT_MOST);
    assert.ok((await clicks(app, "a"))[9].clip in GROUP);
    assert.equal(await app.run(`document.activeElement?.id`), "pk-text", "the text box keeps the focus");
    await until3d(app, `${P(a)}?.clip === 'idle'`, AT_MOST);

    // clickable: false opts out; turned back on, a click reacts again.
    const c = await mount(app, "pk-c", { role: "tester", harness: "codex", size: 112, edge: true, clickable: false }, 520, 200);
    await until3d(app, `${P(c)}?.frames > 1`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);
    assert.ok(!(await app.run(`document.querySelector(${JSON.stringify(c)}).classList.contains('poke')`)));
    await record(app, c, "c");
    const [cx, cy] = await centre(app, c);
    await click(app, cx, cy);
    await app.until(`window.__clicks.c.length === 1`, AT_MOST);
    assert.equal((await clicks(app, "c"))[0].clip, "idle", "no reaction");
    await sleep(300);
    assert.equal((await pose(app, c)).clip, "idle");
    await setProps(app, "pk-c", { clickable: true });
    await app.until(`document.querySelector(${JSON.stringify(c)}).classList.contains('poke')`, AT_MOST);
    // the stage's click listener is attached again now: read the clip from the pose
    await click(app, cx, cy);
    await until3d(app, `${P(c)}?.clip.startsWith('click_')`, AT_MOST);
    assert.ok((await pose(app, c)).clip in GROUP, "clickable again");
    await until3d(app, `${P(c)}?.clip === 'idle'`, AT_MOST);

    // A turntable (interactive): a drag spins it with no reaction; a click in place reacts and does not turn it.
    const d = await mount(app, "pk-d", { role: "assistant", harness: "claude-code", size: 112, interactive: true, calm: true }, 860, 200);
    await until3d(app, `${P(d)}?.frames > 1`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);
    assert.equal(await app.run(`getComputedStyle(document.querySelector(${JSON.stringify(d + " canvas")})).cursor`), "grab", "a turntable keeps its grab cursor");
    await record(app, d, "d");
    const [dx, dy] = await centre(app, d);
    await app.run(`(() => { const c = document.querySelector(${JSON.stringify(d + " canvas")}); window.__ups = 0; window.__movedTo = null; c.addEventListener('pointermove', (e) => (window.__movedTo = e.clientX)); c.addEventListener('pointerup', () => window.__ups++); return true; })()`);
    const o0 = (await pose(app, d)).orbit;
    await mouse(app, "mouseMoved", dx, dy);
    await mouse(app, "mousePressed", dx, dy);
    for (let i = 1; i <= 8; i++) await mouse(app, "mouseMoved", dx + i * 20, dy, { buttons: 1 });
    await app.until(`window.__movedTo === ${dx + 160}`, AT_MOST);
    await sleep(200);
    await mouse(app, "mouseReleased", dx + 160, dy);
    await app.until(`window.__ups === 1`, AT_MOST);
    await sleep(100);
    const afterDrag = await clicks(app, "d");
    assert.ok(afterDrag.every((x) => !x.clip.startsWith("click_")), `a drag is no click: ${JSON.stringify(afterDrag)}`);
    assert.equal((await pose(app, d)).clip, "idle");
    const o1 = (await pose(app, d)).orbit;
    assert.ok(Math.abs(o1 - o0) > 1.5, `a 160px drag turns it: ${o0} to ${o1}`);
    await until3d(app, AT_REST, AT_MOST);
    const o2 = (await pose(app, d)).orbit;
    const n = (await clicks(app, "d")).length;
    await click(app, dx, dy);
    await app.until(`window.__clicks.d.length === ${n + 1}`, AT_MOST);
    assert.ok((await clicks(app, "d"))[n].clip in GROUP, "a click in place reacts");
    assert.ok(Math.abs((await pose(app, d)).orbit - o2) < 0.05, "and does not turn it");
    await until3d(app, `${P(d)}?.clip === 'idle'`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);
    // Mid-spawn the taller canvas lets pointers through (.pps-pass): the stage's own box still takes a drag, and turns.
    const D = JSON.stringify(d);
    await app.run(`(() => { const st = document.querySelector(${D}); window.__dMoved = null; window.__dUps = 0; st.addEventListener('pointermove', (e) => (window.__dMoved = e.clientX)); st.addEventListener('pointerup', () => window.__dUps++); return true; })()`);
    assert.equal(await app.run(`__pillStage.poke(document.querySelector(${JSON.stringify(d + " canvas.pps-cv")}), 'spawn')`), "spawn");
    await app.until(`document.querySelector(${D}).classList.contains('pps-pass')`, AT_MOST);
    const hit = await app.run(`(() => { const st = document.querySelector(${D}), b = st.getBoundingClientRect(), cv = st.querySelector('canvas'), c = cv.getBoundingClientRect(); return { box: document.elementFromPoint(${dx}, ${dy}) === st, above: c.top < b.top - 4 && !st.contains(document.elementFromPoint(${dx}, (c.top + b.top) / 2)), cursor: getComputedStyle(st).cursor }; })()`);
    assert.deepEqual(hit, { box: true, above: true, cursor: "grab" }, "mid-spawn: the box takes the pointer (grab), the sky above it does not");
    const o3 = (await pose(app, d)).orbit;
    await mouse(app, "mouseMoved", dx, dy);
    await mouse(app, "mousePressed", dx, dy);
    for (let i = 1; i <= 8; i++) await mouse(app, "mouseMoved", dx + i * 20, dy, { buttons: 1 });
    await app.until(`window.__dMoved === ${dx + 160}`, AT_MOST);
    // Read while still held: let go mid-move it turns on by itself, and its orbit starts over at each full turn, so at
    // some speeds that brings it back to near where it began.
    const o4 = (await pose(app, d)).orbit;
    assert.ok(Math.abs(o4 - o3) > 1.5, `a 160px drag mid-spawn turns it: ${o3} to ${o4}`);
    await mouse(app, "mouseReleased", dx + 160, dy);
    await app.until(`window.__dUps === 1`, AT_MOST);
    await until3d(app, `${P(d)}?.clip === 'idle'`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);
    assert.equal(await app.run(`document.querySelector(${D}).classList.contains('pps-pass')`), false, "settled: the whole canvas takes pointers again");

    await app.run(`window.__stages['pk-a'].stop(), window.__stages['pk-c'].stop(), window.__stages['pk-d'].stop(), true`);
    assert.deepEqual(troubles(app), []);
  } finally {
    await app.close();
  }
});

test("a click with reduced motion: a smile and a glow, nothing moving, then still again", async (t) => {
  const app = await openApp({ webgl: true, signal: t.signal });
  try {
    await app.listen();
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LIVE });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    await reopen(app);
    const a = await mount(app, "pk-r", { role: "workhorse", handle: "workhorse-k3", hue: 4, harness: "codex", size: 112, edge: true, calm: true }, 200, 200);
    await until3d(app, `${P(a)}?.frames >= 1`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);
    const p0 = await pose(app, a);
    assert.equal(p0.reduced, true);
    const [ax, ay] = await centre(app, a);
    // The cursor passing by draws nothing.
    await mouse(app, "mouseMoved", 10, 250);
    await sleep(600);
    await mouse(app, "mouseMoved", ax, ay);
    await sleep(600);
    assert.equal((await pose(app, a)).frames, p0.frames, "not drawn again: nothing moved");

    await record(app, a, "r");
    await mouse(app, "mousePressed", ax, ay);
    await mouse(app, "mouseReleased", ax, ay);
    await app.until(`window.__clicks.r.length === 1`, AT_MOST);
    const [r] = await clicks(app, "r");
    assert.equal(r.clip, "click_reduced");
    // While it plays: frames run, and nothing moves.
    const seen = [];
    for (let i = 0; i < 40; i++) {
      const p = await pose(app, a);
      seen.push(p);
      if (p.clip === "idle") break;
      await sleep(40);
    }
    await until3d(app, `${P(a)}?.clip === 'idle'`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);
    const p1 = await pose(app, a);
    assert.ok(p1.frames > p0.frames, "the glow was drawn");
    for (const p of [...seen, p1]) {
      assert.equal(p.yaw, p0.yaw, "no turn");
      assert.equal(p.pitch, p0.pitch, "no tip");
      assert.equal(p.orbit, p0.orbit);
    }
    // Still again: the cursor draws nothing, the loop has stopped.
    assert.equal(await app.run(`__pillStage.stats().running`), false);
    await mouse(app, "mouseMoved", 10, 250);
    await sleep(600);
    assert.equal((await pose(app, a)).frames, p1.frames, "settled: not drawn again");

    // A held loop asked for while still is kept through a click.
    await setProps(app, "pk-r", { clip: "thinking" });
    await sleep(300);
    await click(app, ax, ay);
    await app.until(`window.__clicks.r.length === 2`, AT_MOST);
    const [, r2] = await clicks(app, "r");
    assert.deepEqual([r2.clip, r2.steady], ["click_reduced", "thinking"]);
    await until3d(app, `${P(a)}?.clip === 'idle'`, AT_MOST);
    await until3d(app, AT_REST, AT_MOST);
    assert.equal((await pose(app, a)).steady, "thinking");
    assert.deepEqual(troubles(app), []);
  } finally {
    await app.close();
  }
});

/**
 * Watches a stage's canvas on every frame it draws once `clip` is asked for (its pose's frame count past `f0`), until
 * the clip is over and the headroom gone: whether the headroom is on, the canvas's height, the alpha of its top two
 * rows, the highest row with ink, where its bottom and the stage's own box stand, whether it lets pointers through
 * (.pps-pass), and whether the point halfway up its sky hits the canvas.
 */
const WATCH = (sel, clip, f0) => `(() => new Promise((done) => {
  const st = document.querySelector(${JSON.stringify(sel)});
  const cv = st.querySelector('canvas.pps-cv');
  const out = [];
  let began = false, last = ${f0};
  const cp = document.createElement('canvas');
  const look = () => {
    const p = __pillStage.pose(cv);
    if (p.clip === ${JSON.stringify(clip)}) began = true;
    if (began && p.clip === 'idle' && !st.classList.contains('pps-jump')) return done(out);
    if (p.frames > last && cv.width && cv.height) {
      last = p.frames;
      cp.width = cv.width; cp.height = cv.height;
      const g = cp.getContext('2d', { willReadFrequently: true });
      g.clearRect(0, 0, cp.width, cp.height);
      g.drawImage(cv, 0, 0);
      const px = g.getImageData(0, 0, cv.width, cv.height).data;
      let topAlpha = 0, inkTop = -1;
      for (let y = 0; y < cv.height && inkTop < 0; y++) {
        for (let x = 0; x < cv.width; x++) {
          const a = px[(y * cv.width + x) * 4 + 3];
          if (y < 2) topAlpha = Math.max(topAlpha, a);
          if (a > 24) { inkTop = y; break; }
        }
      }
      const r = cv.getBoundingClientRect(), b = st.getBoundingClientRect();
      // in the sky above the stage's box: the canvas, or whatever is under it
      const sky = r.top < b.top - 2 ? document.elementFromPoint(r.left + r.width / 2, (r.top + b.top) / 2) === cv : null;
      out.push({ clip: p.clip, jump: st.classList.contains('pps-jump'), pass: st.classList.contains('pps-pass'), sky, h: cv.height, nominal: p.h, topAlpha, inkTop, bottom: r.bottom, box: [b.width, b.height] });
    }
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
  setTimeout(() => done(out), 50000);
}))()`;

// Every click reaction that moves, the merged spin-hop and the spawn's drop: each raises the top of the bot.
const MOVING = ["click_hop", "click_hop_2", "click_twirl", "click_twirl_ccw", "click_eager", "click_busy", "click_boop", "click_wave", "click_curious", "merged", "spawn"];

test("no click reaction, merged spin or spawn drop cuts off the head, hat or halo: the picture grows upward while it plays, then goes back", async (t) => {
  const app = await openApp({ webgl: true, signal: t.signal });
  try {
    await app.listen();
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LIVE });
    await reopen(app);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);

    // A click never cuts into a one-shot (here the spawn on mount); asked for by id, a clip still plays.
    const sp = await mount(app, "pk-sp", { role: "tester", seed: "tall-142", harness: "claude-code", size: 56, edge: true, clip: "spawn" }, 600, 300);
    const SPC = JSON.stringify(sp + " canvas.pps-cv");
    const during = await until3d(app, `(() => { const c = document.querySelector(${SPC}); const p = c && __pillStage.pose(c); return p && p.clip === 'spawn' ? { poked: __pillStage.poke(c) } : false; })()`, AT_MOST);
    assert.deepEqual(during, { poked: null }, "a click during the spawn is ignored");
    await until3d(app, `${P(sp)}?.clip === 'idle'`, AT_MOST);
    const after = await app.run(`__pillStage.poke(document.querySelector(${SPC}))`);
    assert.ok(after in GROUP, `once it stands, a click plays: ${after}`);
    await until3d(app, `${P(sp)}?.clip === 'idle'`, AT_MOST);
    await app.run(`window.__stages['pk-sp'].stop(), true`);

    // Tall hats in both windows: a wizard cone (classic body at 56px, sleek at 112px) and Hive's crown. Window A at
    // 56px (the composer's edge), Window B at 112px under its Crown Halo (the wide pane's side). And bare pals (no
    // harness, so Window A at any size, no halo): one at 124px (New project's bare pals are 97px; the share
    // does not depend on the size) and a small one.
    const STAGES = [
      ["pk-wa", { role: "tester", seed: "tall-142", harness: "claude-code", size: 56, edge: true, calm: true }, "A"],
      ["pk-ca", { role: "hive", harness: "claude-code", size: 56, edge: true, calm: true }, "A"],
      ["pk-wb", { role: "tester", seed: "tall-216", harness: "claude-code", size: 112, edge: true, calm: true }, "B"],
      ["pk-cb", { role: "hive", harness: "claude-code", size: 112, edge: true, calm: true }, "B"],
      ["pk-na", { role: "tester", seed: "tall-142", size: 56, edge: true, calm: true }, "A"],
      ["pk-nb", { role: "tester", seed: "tall-216", size: 124, edge: true, calm: true }, "A"],
    ];
    for (const [id, props, win] of STAGES) {
      const sel = await mount(app, id, props, 300, 300);
      const C = JSON.stringify(sel + " canvas.pps-cv");
      await until3d(app, `${P(sel)}?.frames > 1`, AT_MOST);
      await until3d(app, AT_REST, AT_MOST);
      const p0 = await pose(app, sel);
      assert.equal(p0.win, win);
      const rest = await app.run(`(() => { const st = document.querySelector(${JSON.stringify(sel)}); const cv = st.querySelector('canvas'); const b = st.getBoundingClientRect(); return { h: cv.height, bottom: cv.getBoundingClientRect().bottom, box: [b.width, b.height], jump: st.classList.contains('pps-jump') }; })()`);
      assert.equal(rest.h, p0.h);
      assert.equal(rest.jump, false);
      for (const clip of MOVING) {
        const what = `${id} ${win} ${clip}`;
        // The spawn drops from higher than any hop (live.js SPAWN_HEADROOM).
        const extra = Math.round(p0.h * (clip === "spawn" ? 0.5 : 0.4));
        const f0 = (await pose(app, sel)).frames;
        const watching = app.run(WATCH(sel, clip, f0));
        if (clip === "merged") await setProps(app, id, { clip: "merged" });
        else assert.equal(await app.run(`__pillStage.poke(document.querySelector(${C}), ${JSON.stringify(clip)})`), clip);
        const seen = await watching;
        assert.ok(seen.length >= 3, `${what}: drawn while it plays (${seen.length} frames)`);
        for (const f of seen) {
          // Every frame it draws, whether or not the clip is still playing (the blend back too): nothing in the top rows.
          assert.equal(f.topAlpha, 0, `${what}: nothing reaches the top rows: ${JSON.stringify(f)}`);
          assert.ok(f.jump, `${what}: the headroom is on for every frame it moves: ${JSON.stringify(f)}`);
          assert.equal(f.h, p0.h + extra, `${what}: the canvas grows upward by the headroom`);
          assert.ok(Math.abs(f.bottom - rest.bottom) < 0.6, `${what}: the feet stay put: ${f.bottom} vs ${rest.bottom}`);
          assert.deepEqual(f.box, rest.box, `${what}: the stage's own box does not change`);
          // A click's jump keeps the pointer on its whole canvas; a jump nobody clicked lets it through its sky.
          const byClick = clip.startsWith("click_");
          assert.equal(f.pass, !byClick, `${what}: pointers ${byClick ? "kept" : "let through"}: ${JSON.stringify(f)}`);
          assert.equal(f.sky, byClick, `${what}: the sky above the box ${byClick ? "is the pal's" : "is what is under it"}: ${JSON.stringify(f)}`);
        }
        if (clip === "click_hop_2" || clip === "spawn") {
          const highest = Math.min(...seen.map((f) => f.inkTop).filter((y) => y >= 0));
          assert.ok(highest < extra, `${what}: at the top of the hop (or drop) the bot rises past where the stage's picture used to end (${highest} < ${extra})`);
        }
        if (clip === "merged") await setProps(app, id, { clip: "idle" });
        // Settled: back to the stage's own picture.
        await until3d(app, `${P(sel)}?.clip === 'idle'`, AT_MOST);
        await until3d(app, AT_REST, AT_MOST);
        const back = await app.run(`(() => { const st = document.querySelector(${JSON.stringify(sel)}); const cv = st.querySelector('canvas'); return { h: cv.height, bottom: cv.getBoundingClientRect().bottom, jump: st.classList.contains('pps-jump'), hr: st.style.getPropertyValue('--pps-hr') }; })()`);
        assert.deepEqual(back, { h: p0.h, bottom: rest.bottom, jump: false, hr: "" }, `${what}: settled`);
      }
      await app.run(`window.__stages[${JSON.stringify(id)}].stop(), true`);
    }
    assert.deepEqual(troubles(app), []);
  } finally {
    await app.close();
  }
});

test("a jump's room outlives the stage's own class changes: its first picture, drawn mid-spawn, and new props never drop the pal out of its place", async (t) => {
  const app = await openApp({ webgl: true, signal: t.signal });
  try {
    await app.listen();
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LIVE });
    await reopen(app);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    // Each time a stage's class is written, before the next frame could put the jump's back: how the canvas stands.
    await app.run(`(() => {
      window.__cls = [];
      new MutationObserver((ms) => {
        for (const st of new Set(ms.map((m) => m.target))) {
          if (!st.matches?.('#pk-cls .pps')) continue;
          const cv = st.querySelector('canvas'), b = st.getBoundingClientRect(), c = cv.getBoundingClientRect();
          __cls.push({ cls: st.className, tall: cv.height / (b.height * devicePixelRatio) > 1.1, jump: st.classList.contains('pps-jump'), under: Math.round((c.bottom - b.bottom) * 10) / 10 });
        }
      }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ['class'] });
      return true;
    })()`);
    const sel = await mount(app, "pk-cls", { role: "tester", seed: "tall-142", harness: "claude-code", size: 96, edge: true, clip: "spawn" }, 600, 300);
    await until3d(app, `document.querySelector(${JSON.stringify(sel)})?.classList.contains('on')`, AT_MOST);
    await until3d(app, `${P(sel)}?.clip === 'idle' && !document.querySelector(${JSON.stringify(sel)}).classList.contains('pps-jump')`, AT_MOST);
    const spawn = await app.run(`__cls.splice(0)`);
    assert.ok(spawn.some((r) => r.tall && / on( |$)/.test(r.cls)), `its first picture was drawn mid-spawn: ${JSON.stringify(spawn)}`);
    // New props in the middle of a jump.
    await app.run(`__pillStage.poke(document.querySelector(${JSON.stringify(sel + " canvas.pps-cv")}), 'click_hop')`);
    await until3d(app, `document.querySelector(${JSON.stringify(sel)}).classList.contains('pps-jump')`, AT_MOST);
    await setProps(app, "pk-cls", { interactive: true });
    await until3d(app, `document.querySelector(${JSON.stringify(sel)}).classList.contains('spin')`, AT_MOST);
    await until3d(app, `${P(sel)}?.clip === 'idle' && !document.querySelector(${JSON.stringify(sel)}).classList.contains('pps-jump')`, AT_MOST);
    const hop = await app.run(`__cls.splice(0)`);
    for (const r of [...spawn, ...hop]) {
      if (r.tall) assert.ok(r.jump, `the taller canvas always has the jump's room: ${JSON.stringify(r)}`);
      assert.ok(r.under < 96 * 0.05, `its feet stay in its place: ${JSON.stringify(r)}`);
    }
    assert.deepEqual(troubles(app), []);
  } finally {
    await app.close();
  }
});

/**
 * The Assistant's first-visit pal (`.awel-pal`) stands first in `.awel`, a pane that scrolls (overflow-y: auto) and so
 * clips anything above its top edge. While `clip` plays, on every frame the stage draws: where its topmost visible
 * pixel (alpha > 8) is on the page, the pane's top edge, and how far the pane is scrolled.
 */
const AWEL = (clip, f0) => `(() => new Promise((done) => {
  const box = document.querySelector('.asx .awel'), st = box.querySelector('.awel-pal .pps'), cv = st.querySelector('canvas.pps-cv');
  const out = [];
  let began = false, last = ${f0};
  const cp = document.createElement('canvas');
  const look = () => {
    const p = __pillStage.pose(cv);
    if (p.clip === ${JSON.stringify(clip)}) began = true;
    if (began && p.clip === 'idle' && !st.classList.contains('pps-jump')) return done(out);
    if (p.frames > last && cv.width && cv.height) {
      last = p.frames;
      cp.width = cv.width; cp.height = cv.height;
      const g = cp.getContext('2d', { willReadFrequently: true });
      g.clearRect(0, 0, cp.width, cp.height);
      g.drawImage(cv, 0, 0);
      const px = g.getImageData(0, 0, cv.width, cv.height).data;
      let row = -1;
      for (let y = 0; y < cv.height && row < 0; y++) for (let x = 0; x < cv.width; x++) if (px[(y * cv.width + x) * 4 + 3] > 8) { row = y; break; }
      const r = cv.getBoundingClientRect(), b = box.getBoundingClientRect();
      out.push({ top: row < 0 ? null : r.top + (row * r.height) / cv.height, edge: b.top + box.clientTop, scrollTop: box.scrollTop, jump: st.classList.contains('pps-jump') });
    }
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
  __pillStage.poke(cv, ${JSON.stringify(clip)});
  setTimeout(() => done(out), 50000);
}))()`;

test("the Assistant's first visit: its pal's spawn and jumps stay inside the welcome pane's top edge, on a phone, a tablet and a desktop", async (t) => {
  const app = await openApp({ webgl: true, width: 390, height: 844, signal: t.signal });
  try {
    await app.listen();
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LIVE });
    // A bare pal (no model set: Window A) and one wearing its model's harness (Window B, under its Crown Halo).
    for (const [width, height, harness] of [[390, 844, null], [390, 844, "claude-code"], [834, 1194, null], [1440, 900, null], [1440, 900, "claude-code"]]) {
      const phone = width <= 600;
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: phone });
      await reopen(app, null, "!!__pill.assistant");
      await app.run(`__pill.assistant.fixture(${JSON.stringify({ firstTime: true, unnamed: true, ...(harness ? { harness } : {}) })})`);
      await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "requests" } })`);
      const sel = ".asx .awel .awel-pal .pps";
      await until3d(app, `document.querySelector(${JSON.stringify(sel)})?.dataset.pal === 'live'`, AT_MOST);
      assert.equal(await app.run(`document.querySelector('.asx').classList.contains('aphn')`), phone, "the phone layout only on the phone");
      assert.equal((await pose(app, sel)).win, harness ? "B" : "A", `${harness ?? "bare"}: its window`);
      await until3d(app, `${P(sel)}?.clip === 'idle'`, AT_MOST);
      await until3d(app, AT_REST, AT_MOST);
      // The highest jumps there are: the spawn's drop (played on every first visit), a hop, the twist-hop, the
      // spin-hop and the eager double-hop.
      for (const clip of ["spawn", "click_hop", "click_hop_2", "click_twirl", "click_eager"]) {
        const what = `${width}x${height} ${harness ?? "bare"} ${clip}`;
        const f0 = (await pose(app, sel)).frames;
        const seen = await app.run(AWEL(clip, f0));
        assert.ok(seen.length >= 3 && seen.some((f) => f.jump), `${what}: drawn while it jumps (${seen.length} frames)`);
        for (const f of seen) {
          assert.equal(f.scrollTop, 0, `${what}: the pane is at its top`);
          assert.ok(f.top !== null && f.top > f.edge, `${what}: the pal's top is inside the pane, not cut by its top edge: ${JSON.stringify(f)}`);
        }
        const room = Math.min(...seen.map((f) => f.top - f.edge));
        assert.ok(room > 0, `${what}: ${room.toFixed(1)}px to spare at the highest frame`);
        console.log(`# ${what}: ${room.toFixed(1)}px to spare at the highest frame`);
        await until3d(app, `${P(sel)}?.clip === 'idle'`, AT_MOST);
        await until3d(app, AT_REST, AT_MOST);
      }
    }
    assert.deepEqual(troubles(app), []);
  } finally {
    await app.close();
  }
});
