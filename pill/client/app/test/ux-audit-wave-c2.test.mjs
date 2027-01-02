// UI/UX Audit Wave C2 (waves/active #34672): the Android app's keyboard over its web view, in a real Chrome on a real
// hub. From Android 11 the app keeps the WebView at full height under the keys (`adjustNothing`): the visual viewport
// never moves, and the bridge alone says where the keys are and how long they take (`keyboardInset` `{ height,
// duration }`, `WindowInsetsAnimationCompat` `onStart`), as iOS's does. Stood in here by the test harness's bridge
// (`__pillKeyboardInset`) with the visual viewport left whole, and no document lock (that is iOS's alone).
//
// - the composer: the shell is what the keys leave (`--app-h`, `--kb`, `data-u-kb`), the composer slid above them
//   for their length, the dock away and a stand-in 34px home-indicator room folded to 0 under the keys (no double
//   padding), nothing left on it at rest;
// - Back: whole again at once, slid down for the keys' length, never brought back by a later measure;
// - a sheet's field (New project's name): the sheet stands on the keys, its name in sight.
// The engine's own cases, with no page, are in mobile-keyboard-viewport.test.mjs ("Wave C2").

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const H = 844;
const KEYS = 300;
const LEFT = H - KEYS;
const RTE = `document.querySelector('.app.r27>.th form.comp .rte')`;
const CMP = `document.querySelector('.app.r27>.th>.cmp')`;
const prop = (n) => `document.documentElement.style.getPropertyValue(${J(n)})`;
/** The frame the slide starts in, and the task after it that writes the heights. */
const WRITTEN = `new Promise((r) => requestAnimationFrame(() => setTimeout(() => setTimeout(r))))`;
const twoFrames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;
/** The keyboard's slide (`pill-kb`) on `el`: where it starts from, where it goes and its length; then every slide of ours finished. */
const slideOn = (el) => `(() => {
  const a = document.getAnimations().find((x) => x.id === 'pill-kb' && x.effect.target === ${el});
  const out = a ? { from: String(a.effect.getKeyframes()[0].translate), to: String(a.effect.getKeyframes().at(-1).translate), duration: a.effect.getTiming().duration, easing: a.effect.getTiming().easing } : null;
  for (const x of document.getAnimations()) if (x.id === 'pill-kb') x.finish();
  return out;
})()`;

let app;
let thread;

// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  app = await openApp({ width: 390, height: H, signal: stop.signal });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  thread = app.world.threads.map((t) => (typeof t === "string" ? t : t?.id)).find(Boolean);
  assert.ok(thread, "a seeded thread");
});
after(async () => {
  await app?.close();
  stop.abort();
});

async function down() {
  await app.run(`(window.__pillKeyboardInset?.(0, { duration: 0 }), document.activeElement?.blur?.(), true)`);
  await app.until(`!${prop("--app-h")} && !document.documentElement.hasAttribute('data-u-kb')`, 5_000);
}

test("Wave C2: the Android app's keys over its full-height web view lift the composer for their length, and go on Back", async () => {
  await app.run(`__pill.go({ project: __pill.the().row('thread', ${J(thread)})?.project ?? null, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`!!${RTE} && !!${CMP}`, 20_000);
  await sleep(300);
  // A home indicator's room at the foot (34px, as a phone's): headless Chrome has none, so the fold under the keys
  // (`html[data-u-kb]`, unified.css) is pinned against a stand-in. `:root`, after the app's own sheets: the same weight
  // as its default, lighter than the fold.
  await app.run(`(() => { const st = document.createElement('style'); st.id = 'c2-safe'; st.textContent = ':root{--u-safe-b:34px}'; document.head.append(st); return true; })()`);
  const SAFE = `getComputedStyle(document.documentElement).getPropertyValue('--u-safe-b').trim()`;
  try {
    assert.equal(await app.run(SAFE), "34px", "the home indicator's room at rest");
    await app.run(`${RTE}.focus(), true`);
    await app.run(twoFrames);
    // Where the composer stands at rest, the stand-in room under it: what the keys going slides it back to.
    const restTop = await app.run(`Math.round(${CMP}.getBoundingClientRect().top)`);
    // onStart: the keys' end and their length, the visual viewport untouched (SystemBars hands the WebView no IME insets).
    // The composer on its way with no frame's wait; the heights a frame after it, under the same slide (viewport.ts `Lead`).
    const up = await app.run(`(window.__pillKeyboardInset(${KEYS}, { duration: 220 }), { slide: ${slideOn(CMP)} })`);
    Object.assign(up, await app.run(`${WRITTEN}.then(() => ({ appH: ${prop("--app-h")}, kb: ${prop("--kb")}, top: ${prop("--vv-top")}, flag: document.documentElement.hasAttribute('data-u-kb') }))`));
    assert.equal(up.appH, `${LEFT}px`, "written a frame after it");
    assert.equal(up.kb, `${KEYS}px`);
    assert.equal(up.top, "", "no pan");
    assert.ok(up.flag, "data-u-kb");
    assert.ok(up.slide, `the composer slid: ${J(up)}`);
    assert.equal(up.slide.duration, 220, "for as long as the keys take");
    assert.equal(up.slide.easing, "cubic-bezier(0.38, 0.7, 0.125, 1)");
    await app.run(twoFrames);
    const at = await app.run(`(() => { const c = ${CMP}.getBoundingClientRect(); const r = getComputedStyle(document.documentElement); return { top: Math.round(c.top), bottom: Math.round(c.bottom), translate: getComputedStyle(${CMP}).translate, pad: getComputedStyle(${CMP}).paddingBottom, safe: r.getPropertyValue('--u-safe-b').trim(), dock: r.getPropertyValue('--u-dock').trim(), appH: ${prop("--app-h")} }; })()`);
    assert.ok(at.bottom <= LEFT && at.bottom > LEFT - 200, `the composer above the keys: ${J(at)}`);
    assert.equal(at.translate, "none", "nothing left on it at rest");
    assert.equal(at.safe, "0px", "the 34px folded under the keys (never padded twice)");
    assert.equal(at.pad, "12px");
    assert.equal(at.dock, "0px", "the dock away");
    assert.equal(at.appH, `${LEFT}px`, "held after the WebView's own layout passes");
    // Back: the keys go, for their own length; whole at once.
    // Its slide read as it starts: a slow machine may take longer than its 200 ms to the frame after.
    const gone = await app.run(`(window.__pillKeyboardInset(0, { duration: 200 }), { slide: ${slideOn(CMP)} })`);
    Object.assign(gone, await app.run(`${WRITTEN}.then(() => ({ appH: ${prop("--app-h")}, kb: ${prop("--kb")}, flag: document.documentElement.hasAttribute('data-u-kb') }))`));
    assert.ok(gone.appH === "" && gone.kb === "" && !gone.flag, `whole at once: ${J(gone)}`);
    assert.equal(gone.slide?.duration, 200, `slid down for the keys' length: ${J(gone)}`);
    // From where it stood on the keys back to its rest: the keys' height less the room it gets back under it at rest.
    const dy = Number(/^0px (-?[\d.]+)px$/.exec(gone.slide.to)?.[1]);
    assert.ok(Math.abs(dy - (restTop - at.top)) <= 1, `slid from the keys to its rest (${restTop - at.top}px): ${J(gone)}`);
    assert.ok(restTop - at.top < KEYS, `the 34px room never lifted with the keys as well: ${J({ restTop, at })}`);
    await app.run(twoFrames);
    await sleep(700);
    assert.equal(await app.run(prop("--app-h")), "", "a later measure never brings the keys back");
    assert.equal(await app.run(`document.getAnimations().filter((a) => a.id === 'pill-kb').length`), 0, "one slide down, not two");
    assert.equal(await app.run(SAFE), "34px", "the room back with the keys gone");
  } finally {
    await app.run(`(document.getElementById('c2-safe')?.remove(), true)`);
    await down();
  }
});

test("Wave C2: a sheet's field (New project's name) stands on the Android app's keys, its name in sight", async () => {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  const plus = await app.until(`!!document.querySelector('.rail button.npr')`, 8_000).catch(() => false);
  await app.run(plus ? `document.querySelector('.rail button.npr').click()` : `window.__pillNewProject?.open(); true`);
  await app.until(`!!document.querySelector('.u-sheet.np-sh .np-name')`, 15_000);
  await sleep(500);
  try {
    await app.run(`document.querySelector('.u-sheet.np-sh .np-name').focus(), true`);
    await app.run(`(window.__pillKeyboardInset(${KEYS}, { duration: 220 }), true)`);
    assert.equal(await app.run(prop("--app-h")), `${LEFT}px`);
    await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb')`, 2_000);
    await sleep(200);
    const at = await app.run(`(() => { const s = document.querySelector('.u-sheet.np-sh').getBoundingClientRect(); const n = document.querySelector('.u-sheet.np-sh .np-name').getBoundingClientRect(); return { top: Math.round(s.top), bottom: Math.round(s.bottom), name: [Math.round(n.top), Math.round(n.bottom)] }; })()`);
    assert.ok(at.bottom <= LEFT + 1 && at.bottom >= LEFT - 2, `on the keys: ${J(at)}`);
    assert.ok(at.top >= 0, `never taller than what the keys leave: ${J(at)}`);
    assert.ok(at.name[0] >= at.top && at.name[1] <= LEFT, `the name in sight: ${J(at)}`);
  } finally {
    await down();
    await app.run(`document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`);
    await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000).catch(() => undefined);
  }
});
