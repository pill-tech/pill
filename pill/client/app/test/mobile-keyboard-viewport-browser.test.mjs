// The keyboard and the shell in a real Chrome on a real hub (waves/active #18443; the engine's own cases, with no page,
// are mobile-keyboard-viewport.test.mjs). The keyboard is brought up as iOS brings it: the visual viewport shortened
// to 508px of the phone's 844 and said with its resize, the window and the layout viewport unchanged.
//
// - a desktop: a focus into the composer and out of it changes nothing on the root;
// - a phone: the shell is what the keyboard leaves, the composer above the keys, slid there (WAAPI `translate`, 250ms,
//   iOS's curve) and nothing left on it once the slide ends; the thread kept at its end;
// - the focus moving from one field to the next never takes the heights off;
// - the visual viewport slid down (`offsetTop`): the page follows it (`--vv-top`), the composer still above the keys;
// - New project's sheet (kit/Sheet) stands on the keyboard with its name in sight;
// - with less motion asked for, nothing slides.
// - #22178: an empty thread, Hive's intro (the Desk) over the composer: the two slide as one, the same
//   distance at every point of the slide, the keys coming up and going down; the native keyboard's 0ms says no slide.
// - #22178 addendum: with the document's own scroll locked in the native app, what else stands on the keys does so by
//   the shell's heights: a deliverable on the phone (its Notes sheet written in, and what is under it), and Dismiss ask's
//   sheet, the board's channel dialog, Places' confirm and its drawer's foot, each slid there and back.
// - Step 4: the model picker (whose library reads the keyboard from the window's height alone) stands on the keys in
//   an iOS home-screen app (A.1: the window as short as the visual viewport) and under the native app's keys, with
//   either of the library's drivers; a field low in a page with a pinned foot ends 16px above the foot once the slide
//   is over (the field brought into sight against the settled layout).
// - Residuals (waves/active #21847): the picker's host slid by the shell wherever its library does not slide it
//   (Safari going down; A.1 and the native app both ways), and never where it does (P2-1); New project's body keeps
//   16px under its last row with the keys up (M1); Go to file, Review and the setup guide start where the panned
//   visual viewport does, once (M5); a tablet's centred sheet is centred in what its keys leave, panned too (M7),
//   and a phone on its side (the phone's frame, F2a) stands its sheet on the keys, its body never crushed (Step 4 F1).
// - itm_01MA9P1XJPTCCW2DKN3PAQJPHZ: on its side down to 120px left (a 667x375 phone's keys, Safari's bar), the sheet is one
//   row (Close, the title, the actions) over a body that keeps the name whole.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp, synced } from "./browser.mjs";
import { seedDeliverables } from "./deliverables-seed.mjs";
import { TEAM } from "./np-team.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const VV = 508;
const RTE = `document.querySelector('.app.r27>.th form.comp .rte')`;
const CMP = `document.querySelector('.app.r27>.th>.cmp')`;
const prop = (n) => `document.documentElement.style.getPropertyValue(${J(n)})`;

/** The keyboard up as iOS has it (`h` the visual viewport's height, `top` its offset), said with its resize. */
const keyboardUp = (h = VV, top = 0) =>
  `(Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${h} }), Object.defineProperty(visualViewport, 'offsetTop', { configurable: true, get: () => ${top} }), visualViewport.dispatchEvent(new Event('resize')), true)`;
const keyboardDown = `(delete visualViewport.height, delete visualViewport.offsetTop, visualViewport.dispatchEvent(new Event('resize')), true)`;
/** Every write to the root's style or data from now on, kept on `window.__rootWrites`. */
const watchRoot = `(() => { window.__rootWrites = []; const mo = new MutationObserver((l) => { for (const m of l) window.__rootWrites.push([m.attributeName, document.documentElement.getAttribute(m.attributeName)]); }); mo.observe(document.documentElement, { attributes: true, attributeFilter: ['style', 'data-u-kb'] }); window.__rootMo = mo; return true; })()`;

let app;
let thread;

// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  app = await openApp({ width: 390, height: 844, signal: stop.signal });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  thread = app.world.threads.map((t) => (typeof t === "string" ? t : t?.id)).find(Boolean);
  assert.ok(thread, "a seeded thread");
});
after(async () => {
  await app?.close();
  stop.abort();
});

async function openThread() {
  await app.run(`__pill.go({ project: __pill.the().row('thread', ${J(thread)})?.project ?? null, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`!!${RTE} && !!${CMP}`, 20_000);
  await app.run(`(() => { const m = document.querySelector('.app.r27>.th>.msgs'); if (m) m.scrollTop = m.scrollHeight; return true; })()`);
  await sleep(200);
}
async function reset() {
  await app.run(`document.activeElement?.blur?.(); ${keyboardDown}`);
  await app.until(`!${prop("--app-h")} && !document.documentElement.hasAttribute('data-u-kb')`, 5_000);
}

test("a desktop: a focus into the composer and out of it changes nothing on the root", async () => {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
  try {
    await openThread();
    await app.run(watchRoot);
    for (let i = 0; i < 3; i++) {
      await app.run(`${RTE}.focus(), true`);
      await sleep(120);
      await app.run(`document.activeElement.blur(), true`);
      await sleep(500);
    }
    const writes = await app.run(`(window.__rootMo.disconnect(), window.__rootWrites)`);
    assert.deepEqual(writes, [], "no write on the root");
  } finally {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await sleep(300);
  }
});

test("a phone: the shell is what the keyboard leaves, the composer slid above the keys, nothing left on it after", async () => {
  await openThread();
  await app.run(`${RTE}.focus(), true`);
  // The slide can finish between two trips to the browser. Keep the real
  // animation from the resize, then check the live page for cleanup below.
  await app.run(watchAnims);
  let slide;
  try {
    await app.run(keyboardUp());
    await app.until(`${prop("--app-h")} === '${VV}px'`, 5_000);
    assert.equal(await app.run(prop("--kb")), "336px");
    assert.equal(await app.run(`document.documentElement.hasAttribute('data-u-kb')`), true);
    slide = await app.run(`(() => {
      // The newest: a slide stopped part way (stopSlide, shell/viewport.ts) is kept here too, and reads "idle".
      const a = window.__anims.findLast((x) => x.id === "pill-kb" && x.effect.target === ${CMP});
      if (!a) return null;
      const t = a.effect.getTiming(), k = a.effect.getKeyframes();
      return { duration: t.duration, easing: t.easing, from: k[0].translate, to: k.at(-1).translate, on: a.effect.target.matches(".app.r27.phn > .th > .cmp"), state: a.playState };
    })()`);
  } finally {
    await app.run(unwatchAnims);
  }
  assert.ok(slide, "the composer slid");
  assert.notEqual(slide.state, "idle", `its slide ran, not stopped part way: ${J(slide)}`);
  assert.equal(slide.duration, 250);
  assert.equal(slide.easing, "cubic-bezier(0.38, 0.7, 0.125, 1)");
  assert.ok(["0px", "0px 0px"].includes(slide.to), `it ends where it stands: ${J(slide)}`);
  assert.ok(slide.on, J(slide));
  await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb')`, 2_000);
  const at = await app.run(`(() => { const c = ${CMP}.getBoundingClientRect(); const m = document.querySelector('.app.r27>.th>.msgs'); return { bottom: Math.round(c.bottom), translate: getComputedStyle(${CMP}).translate, transform: getComputedStyle(${CMP}).transform, end: m ? Math.round(m.scrollHeight - m.scrollTop - m.clientHeight) : 0, pad: getComputedStyle(${CMP}).paddingBottom }; })()`);
  assert.ok(at.bottom <= VV && at.bottom > VV - 200, `the composer above the keys: ${J(at)}`);
  assert.equal(at.translate, "none", "nothing left on it at rest");
  assert.equal(at.transform, "none");
  assert.ok(at.end <= 64, `the thread at its end: ${J(at)}`);
  assert.equal(at.pad, "12px", "no safe-area gap under it with the keyboard up (--u-safe-b 0 under data-u-kb)");
  await reset();
});

test("the focus moving from one field to the next never takes the heights off", async () => {
  await openThread();
  await app.run(`(() => { for (const id of ['kb-a', 'kb-b']) { const i = document.createElement('input'); i.id = id; i.style.cssText = 'position:fixed;top:60px;left:10px'; document.querySelector('.app').append(i); } document.getElementById('kb-a').focus(); return true; })()`);
  await app.run(keyboardUp());
  await app.until(`${prop("--app-h")} === '${VV}px'`, 5_000);
  await app.run(watchRoot);
  // iOS's arrows: A lets go, a beat, B takes it.
  await app.run(`document.getElementById('kb-a').blur(), true`);
  await sleep(60);
  await app.run(`document.getElementById('kb-b').focus(), true`);
  await sleep(700);
  const writes = await app.run(`(window.__rootMo.disconnect(), window.__rootWrites)`);
  assert.deepEqual(writes, [], "nothing written, nothing taken off");
  assert.equal(await app.run(prop("--app-h")), `${VV}px`);
  await app.run(`document.getElementById('kb-a').remove(), document.getElementById('kb-b').remove(), true`);
  await reset();
});

test("the visual viewport slid down (iOS offsetTop): the page follows it, the composer above the keys", async () => {
  await openThread();
  await app.run(`${RTE}.focus(), true`);
  await app.run(keyboardUp(VV, 200));
  await app.until(`${prop("--vv-top")} === '200px'`, 5_000);
  assert.equal(await app.run(prop("--kb")), "136px");
  await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb')`, 2_000);
  const at = await app.run(`({ body: Math.round(document.body.getBoundingClientRect().top), cmp: Math.round(${CMP}.getBoundingClientRect().bottom) })`);
  assert.equal(at.body, 200, "the page starts where the visual viewport does");
  // The foot's mark (`markFoot`): fixed to the window, not to the page carried down, and with no size to draw a bar from.
  const marks = await app.run(`[...document.body.children].filter((e) => getComputedStyle(e).position === 'fixed' && e.style.cssText.includes('bottom: 0')).map((e) => { const r = e.getBoundingClientRect(); return [r.width, r.height, r.bottom - innerHeight]; })`);
  assert.deepEqual(marks, [[0, 0, 0]], J(marks));
  assert.ok(at.cmp <= 200 + VV && at.cmp > 200 + VV - 200, J(at));
  await reset();
  assert.equal(await app.run(prop("--vv-top")), "");
});

test("New project's sheet (kit/Sheet) stands on the keyboard, its name in sight", async () => {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  const plus = await app.until(`!!document.querySelector('.rail button.npr')`, 8_000).catch(() => false);
  await app.run(plus ? `document.querySelector('.rail button.npr').click()` : `window.__pillNewProject?.open(); true`);
  await app.until(`!!document.querySelector('.u-sheet.np-sh .np-name')`, 15_000);
  await sleep(500);
  const BODY_PAD = `getComputedStyle(document.querySelector('.u-sheet.np-sh .u-sheet-b')).paddingBottom`;
  assert.equal(await app.run(BODY_PAD), "4px", "the sheet's own phone padding at rest");
  await app.run(`document.querySelector('.u-sheet.np-sh .np-name').focus(), true`);
  await app.run(keyboardUp());
  await app.until(`${prop("--app-h")} === '${VV}px'`, 5_000);
  await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb')`, 2_000);
  await sleep(200);
  const at = await app.run(`(() => { const s = document.querySelector('.u-sheet.np-sh').getBoundingClientRect(); const n = document.querySelector('.u-sheet.np-sh .np-name').getBoundingClientRect(); return { top: Math.round(s.top), bottom: Math.round(s.bottom), name: [Math.round(n.top), Math.round(n.bottom)] }; })()`);
  assert.ok(at.bottom <= VV + 1 && at.bottom >= VV - 2, `on the keyboard: ${J(at)}`);
  assert.ok(at.top >= 0, `never taller than what the keyboard leaves: ${J(at)}`);
  assert.ok(at.name[0] >= at.top && at.name[1] <= VV, `the name in sight: ${J(at)}`);
  assert.equal(await app.run(BODY_PAD), "16px", "16px under the body's last row with the keys up (#21847 M1)");
  await reset();
  await app.run(`document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`);
  await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000);
});

test("less motion asked for: the keyboard's heights follow with no slide", async () => {
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  try {
    await openThread();
    await app.run(`${RTE}.focus(), true`);
    await app.run(keyboardUp());
    await app.until(`${prop("--app-h")} === '${VV}px'`, 5_000);
    assert.equal(await app.run(`document.getAnimations().some((a) => a.id === 'pill-kb')`), false);
    await reset();
  } finally {
    await app.send("Emulation.setEmulatedMedia", { features: [] });
  }
});

/**
 * The keyboard's slides (`pill-kb`) on the Desk and the composer, each sought to `at` of the way through: the
 * composer's top less the Desk's bottom at each point, and where each slide starts from. Run once the slides started.
 */
const stackThroughSlide = `(() => {
  const desk = document.querySelector('.app.r27.phn>.th>.desk');
  const cmp = ${CMP};
  const slides = document.getAnimations().filter((a) => a.id === 'pill-kb');
  const on = (el) => slides.find((a) => a.effect.target === el);
  const d = on(desk);
  const c = on(cmp);
  if (!d || !c) return { desk: !!d, cmp: !!c, gaps: [] };
  const from = (a) => String(a.effect.getKeyframes()[0].translate);
  // Which paints on the pal's feet where they stand over the composer's top edge (its 8px overhang): the Desk's.
  const onTop = () => {
    const intro = desk.querySelector('.desk-intro');
    // Not drawn beside capsules (craft.css): no feet to stand over anything.
    if (!intro || !intro.getClientRects().length) return null;
    const pal = (intro.firstElementChild ?? intro).getBoundingClientRect();
    const y = intro.getBoundingClientRect().bottom - 3;
    // Below the shell's foot (the keys' place) the shell clips what slides in: nothing of the pal is drawn there.
    if (y >= document.querySelector('.app.r27').getBoundingClientRect().bottom) return null;
    const hit = document.elementFromPoint(pal.left + pal.width / 2, y);
    return !!hit?.closest('.desk');
  };
  const gaps = [];
  const over = [];
  for (const at of [0, 0.25, 0.5, 0.75, 1]) {
    for (const a of slides) a.currentTime = a.effect.getTiming().duration * at;
    gaps.push(Math.round(cmp.getBoundingClientRect().top - desk.getBoundingClientRect().bottom));
    if (at < 1) over.push(onTop());
  }
  for (const a of slides) a.finish();
  return { desk: true, cmp: true, from: [from(d), from(c)], duration: [d.effect.getTiming().duration, c.effect.getTiming().duration], gaps, over };
})()`;
/** After the next two frames: the keyboard's measure (a frame after its resize) has written and slid. */
const twoFrames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;

test("#22178: an empty thread: Hive's intro (the Desk) and the composer slide as one, keys up and down", async () => {
  const project = app.world.projects?.[0];
  assert.ok(project, "a seeded project");
  const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "" }).answer`);
  assert.equal(made.ok, true, J(made));
  await synced(app, made.output.row.id);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(made.output.row.id)} } })`);
  await app.until(`!!document.querySelector('.app.r27.phn>.th>.desk .desk-intro') && !!${RTE} && !!${CMP}`, 20_000);
  await sleep(300);
  const rest = await app.run(`Math.round(${CMP}.getBoundingClientRect().top - document.querySelector('.app.r27.phn>.th>.desk').getBoundingClientRect().bottom)`);
  try {
    await app.run(`${RTE}.focus(), true`);
    await app.run(`(${keyboardUp()}, ${twoFrames})`);
    assert.equal(await app.run(prop("--app-h")), `${VV}px`);
    const up = await app.run(stackThroughSlide);
    assert.ok(up.desk && up.cmp, `both slid up: ${J(up)}`);
    assert.equal(up.from[0], up.from[1], `one distance for both: ${J(up)}`);
    assert.deepEqual(up.duration, [250, 250]);
    assert.ok(up.gaps.every((g) => Math.abs(g - rest) <= 1), `the Desk on the composer all the way up (${rest}px): ${J(up)}`);
    const upSeen = up.over.filter((o) => o !== null);
    const pals = !(await app.run(`document.documentElement.hasAttribute('data-capsule')`));
    assert.ok(pals ? upSeen.length >= 2 && upSeen.every((o) => o === true) : upSeen.length === 0, `the pal's feet painted over the composer mid-slide, never cut by it: ${J(up)}`);
    // Down: the field let go and the viewport whole again, at once.
    await app.run(`(document.activeElement?.blur?.(), ${keyboardDown}, ${twoFrames})`);
    assert.equal(await app.run(prop("--app-h")), "");
    const down = await app.run(stackThroughSlide);
    assert.ok(down.desk && down.cmp, `both slid down: ${J(down)}`);
    assert.equal(down.from[0], down.from[1], `one distance for both: ${J(down)}`);
    assert.ok(down.gaps.every((g) => Math.abs(g - rest) <= 1), `the composer never passes through the Desk going down (${rest}px): ${J(down)}`);
    const downSeen = down.over.filter((o) => o !== null);
    assert.ok(pals ? downSeen.length >= 2 && downSeen.every((o) => o === true) : downSeen.length === 0, `the pal's feet painted over the composer going down: ${J(down)}`);
    // P2-1: the native keyboard going is said by the bridge before WebKit's viewport is whole: believed at once.
    for (const [duration, slid] of [
      [0, null],
      [400, 400],
    ]) {
      await app.run(`${RTE}.focus(), true`);
      await app.run(`(${keyboardUp()}, window.__pillKeyboardInset(336, { duration: 250 }), ${twoFrames})`);
      assert.equal(await app.run(prop("--app-h")), `${VV}px`);
      await app.run(`(document.getAnimations().forEach((a) => a.id === 'pill-kb' && a.finish()), true)`);
      const gone = await app.run(`(() => { window.__pillKeyboardInset(0, { duration: ${duration} }); return new Promise((r) => requestAnimationFrame(() => setTimeout(() => setTimeout(r)))); })().then(() => { const a = document.getAnimations().find((x) => x.id === 'pill-kb' && x.effect.target === ${CMP}); return { appH: ${prop("--app-h")}, kb: document.documentElement.hasAttribute('data-u-kb'), vv: visualViewport.height, slid: a ? a.effect.getTiming().duration : null }; })`);
      assert.equal(gone.vv, VV, "WebKit's viewport still short as the bridge speaks");
      assert.ok(gone.appH === "" && !gone.kb, `${duration}ms: whole at once: ${J(gone)}`);
      assert.equal(gone.slid, slid, `${duration}ms: slid for as long as the keyboard says: ${J(gone)}`);
      await app.run(`(document.getAnimations().forEach((a) => a.id === 'pill-kb' && a.finish()), ${twoFrames})`);
      assert.equal(await app.run(prop("--app-h")), "", `${duration}ms: the stale viewport never brings the keys back`);
      await app.run(`(document.activeElement?.blur?.(), ${keyboardDown}, ${twoFrames})`);
      const after = await app.run(`({ appH: ${prop("--app-h")}, slides: document.getAnimations().filter((a) => a.id === 'pill-kb').length })`);
      assert.deepEqual(after, { appH: "", slides: 0 }, `${duration}ms: WebKit's update after: no second slide`);
    }
    // The native app's keyboard that says it does not animate: written at once, nothing slid.
    await app.run(`${RTE}.focus(), true`);
    await app.run(`(window.__pillKeyboardInset(336, { duration: 0 }), true)`);
    assert.equal(await app.run(prop("--app-h")), `${VV}px`, "measured at once, with no frame's wait");
    assert.equal(await app.run(`document.getAnimations().some((a) => a.id === 'pill-kb')`), false, "a 0ms keyboard is not slid");
    await app.run(`(window.__pillKeyboardInset(0, { duration: 0 }), true)`);
    assert.equal(await app.run(prop("--app-h")), "");
  } finally {
    await app.run(`window.__pillKeyboardInset?.(0); true`);
    await reset();
  }
});

/** The keyboard's slide of ours on the first element `sel` matches, then every slide of ours finished. */
const slideOn = (sel) => `(() => {
  const el = document.querySelector(${J(sel)});
  const a = document.getAnimations().find((x) => x.id === 'pill-kb' && x.effect.target === el);
  const out = a ? { from: String(a.effect.getKeyframes()[0].translate), duration: a.effect.getTiming().duration } : null;
  for (const x of document.getAnimations()) if (x.id === 'pill-kb') x.finish();
  return out;
})()`;
/** Where the first element `sel` matches stands, rounded. */
const boxOf = (sel) => `(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), height: Math.round(r.height) }; })()`;

test("#22178 addendum: a deliverable on the phone is what the keys leave, its Notes slid onto them (no Steer bar, #38561)", async () => {
  const w = seedDeliverables(app.hub);
  await sleep(500);
  const DLV = ".dlv[data-placement=mobile]";
  await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.deliverable)} } })`);
  await app.until(`!!document.querySelector(${J(`${DLV} .dlv-notes-btn`)})`, 30_000);
  await sleep(500);
  try {
    const rest = await app.run(boxOf(DLV));
    assert.ok(rest.top === 0 && Math.abs(rest.bottom - 844) <= 1, `the whole screen at rest: ${J(rest)}`);
    assert.equal(await app.run(`!!document.querySelector(${J(`${DLV} :is(.dlv-steer-foot, .dlv-steer)`)})`), false, "no Steer bar");
    /** What stands under the canvas at the foot, shown: the tray (what waits) or else the bottom nav; null when neither. */
    const UNDER = `[...document.querySelectorAll(${J(`${DLV} > .dlv-foot, ${DLV} > .dlv-bottom`)})].find((e) => e.getClientRects().length > 0 && e.getBoundingClientRect().height > 0)`;

    // Notes, written in: the sheet stands on what is under it (the tray or the bottom nav) and takes what is left above
    // the keys; slid as one.
    await app.run(`document.querySelector(${J(`${DLV} .dlv-notes-btn`)})?.click(); true`);
    await app.until(`!!document.querySelector(${J(`${DLV} > .dlv-body > .dlv-notes .dlv-notes-field textarea`)})`, 10_000);
    await sleep(400);
    const NOTES = `${DLV} > .dlv-body > .dlv-notes`;
    // How the sheet's height is eased as it stands (what the browser makes of its `transition`, in ms; 0: not at all),
    // whether a motion of its own runs on its height now, and its height.
    const eased = `(() => {
      const a = document.querySelector(${J(NOTES)});
      const cs = getComputedStyle(a);
      const props = cs.transitionProperty.split(",").map((p) => p.trim());
      const times = cs.transitionDuration.split(",").map((t) => parseFloat(t) * (t.trim().endsWith("ms") ? 1 : 1000));
      const at = props.findIndex((p) => p === "height" || p === "all");
      return { ms: at < 0 ? 0 : Math.round(times[at % times.length]), moving: a.getAnimations().some((x) => x.transitionProperty === "height" && x.playState === "running"), h: Math.round(a.getBoundingClientRect().height) };
    })()`;
    // At rest a press on its grab eases it to its other height: the sheet's own 320ms.
    const atRest = await app.run(eased);
    assert.deepEqual([atRest.ms, atRest.moving], [320, false], `at rest its height is eased by the sheet's own time: ${J(atRest)}`);
    await app.run(`(document.querySelector(${J(`${NOTES} .dlv-notes-field textarea`)}).focus({ preventScroll: true }), true)`);
    // A note being written: no motion of its own on its height, before the keys are up and once they are. The height
    // it takes above them comes with the keyboard's slide alone, never eased under that slide on another curve
    // (Review 1 #30808 P2-1: an older rule eased its height in every state, these too).
    const inFocus = await app.run(eased);
    assert.equal(inFocus.ms, 0, `a field of its own in focus: its height is not eased: ${J(inFocus)}`);
    await app.run(`(${keyboardUp()}, ${twoFrames})`);
    const slides = await app.run(`(() => { const under = ${UNDER}; const on = (el) => !!el && document.getAnimations().some((a) => a.id === 'pill-kb' && a.effect.target === el); return { notes: on(document.querySelector(${J(NOTES)})), under: under ? { cls: under.className, slid: on(under) } : null }; })()`);
    assert.ok(slides.notes, `the Notes sheet slid onto the keys: ${J(slides)}`);
    if (slides.under) assert.ok(slides.under.slid, `what is under it slid with it: ${J(slides)}`);
    // The shell is what the keys leave, the surface with it, and the keyboard's slide its own 250ms (#40228 m1).
    assert.equal(await app.run(prop("--app-h")), `${VV}px`);
    const kbSlide = await app.run(`(() => { const a = document.getAnimations().find((x) => x.id === 'pill-kb' && x.effect.target === document.querySelector(${J(NOTES)})); return a ? a.effect.getTiming().duration : null; })()`);
    assert.equal(kbSlide, 250, `the Notes sheet slid onto the keys in the keyboard's 250ms: ${J(kbSlide)}`);
    const onKeys = await app.run(boxOf(DLV));
    assert.ok(onKeys.top === 0 && Math.abs(onKeys.bottom - VV) <= 1, `the surface is what the keys leave: ${J(onKeys)}`);
    const written = await app.run(eased);
    assert.deepEqual([written.ms, written.moving], [0, false], `the keys up, a note being written: the keyboard's slide is the sheet's one motion: ${J(written)}`);
    await app.run(`(document.getAnimations().forEach((a) => a.id === 'pill-kb' && a.finish()), true)`);
    const own = await app.run(`document.getAnimations().filter((a) => a.effect?.target === document.querySelector(${J(NOTES)}) && a.playState === 'running').map((a) => a.id || a.transitionProperty || a.animationName || "?")`);
    assert.deepEqual(own, [], "its slide ended, nothing else moves it");
    const n = await app.run(`(() => { const u = ${UNDER}?.getBoundingClientRect(); return { notes: ${boxOf(NOTES)}, body: ${boxOf(`${DLV} > .dlv-body`)}, under: u ? { top: Math.round(u.top), bottom: Math.round(u.bottom) } : null }; })()`);
    assert.ok(n.notes.bottom <= (n.under ? n.under.top : VV) + 1 && (n.under ? n.under.bottom : n.notes.bottom) <= VV + 1, `Notes over what is under it, all above the keys: ${J(n)}`);
    assert.ok(n.notes.top - n.body.top <= 9, `writing a note, the sheet takes what is left above the keys: ${J(n)}`);
    assert.equal(written.h, n.notes.height, `that height at once, as the keys' slide began: ${J([written, n])}`);
    // Its field let go with the keys still up: it eases back to its own height ahead of their way out, as it always
    // has (220ms), never dropped there in one frame. Nothing slides it then: the keyboard has not moved yet.
    // Read in the page as the field is let go, then a frame at a time while the keys stay up: the easing's own path,
    // never its end raced against the keys' own going (a let-go field keeps them 350ms, viewport.ts STALE_MS, counted
    // from the first frame drawn after it: letting go restyles the whole workbook first, 350-600ms in a headless
    // Chrome, which used to spend all of them before the easing could move, itm_01MAC75X).
    const letGo = await app.run(`(async () => {
      const el = document.querySelector(${J(NOTES)});
      const kb = () => document.documentElement.hasAttribute("data-u-kb");
      document.activeElement?.blur?.();
      const first = ${eased};
      const keysAtFirst = kb();
      const frames = [];
      const t0 = performance.now();
      await new Promise((done) => {
        const tick = () => {
          if (!kb() || performance.now() - t0 > 900) return done();
          frames.push({ h: Math.round(el.getBoundingClientRect().height), moving: el.getAnimations().some((x) => x.transitionProperty === "height" && x.playState === "running") });
          requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      });
      return { first, keys: keysAtFirst, frames };
    })()`);
    assert.deepEqual([letGo.first.ms, letGo.first.moving, letGo.keys], [220, true, true], `let go with the keys still up: eased back, not dropped: ${J(letGo)}`);
    assert.equal(letGo.first.h, n.notes.height, `from the height it had, as its field is let go: ${J([letGo, n])}`);
    const hs = letGo.frames.map((f) => f.h);
    const low = Math.min(...hs);
    // Eased: frames on its way, between where it stood and where it comes to, never one jump.
    assert.ok(hs.some((h) => h < n.notes.height - 1 && h > low + 1), `on its way down a frame at a time, the keys up: ${J([letGo, n])}`);
    assert.ok(low < n.notes.height - 40, `and at its own height (well short of all that is left above the keys) with the keys still up: ${J([letGo, n])}`);
    await reset();

    // From an ask or a notice its foot is the host's answers (`.dlv-host-foot`): it slides with the
    // bottom nav all the same. Drawn from the surface's own classes over the page.
    await app.run(`(document.body.insertAdjacentHTML('beforeend', ${J(`<section class="dlv" data-placement="mobile" id="kb-dlv"><div class="dlv-body"><div class="dlv-main"></div></div><div class="dlv-nav dlv-bottom">Page 1 of 3</div><div class="dlv-foot dlv-host-foot"><input id="kb-dlv-f" aria-label="Answer"></div></section>`)}), document.getElementById('kb-dlv-f').focus({ preventScroll: true }), true)`);
    try {
      await app.run(`(${keyboardUp()}, ${twoFrames})`);
      const host = await app.run(`(() => { const on = (s) => { const el = document.querySelector(s); const a = document.getAnimations().find((x) => x.id === 'pill-kb' && x.effect.target === el); return a ? String(a.effect.getKeyframes()[0].translate) : null; }; const out = { nav: on('#kb-dlv > .dlv-bottom'), foot: on('#kb-dlv > .dlv-host-foot') }; document.getAnimations().forEach((a) => a.id === 'pill-kb' && a.finish()); return out; })()`);
      assert.ok(host.foot && host.nav && host.foot === host.nav, `an ask's answers and the bottom nav slid as one: ${J(host)}`);
      const hb = await app.run(boxOf("#kb-dlv > .dlv-host-foot"));
      assert.ok(Math.abs(hb.bottom - VV) <= 1, `an ask's answers on the keys: ${J(hb)}`);
    } finally {
      await app.run(`document.getElementById('kb-dlv')?.remove(); true`);
    }
  } finally {
    await reset();
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  }
});

// Each overlay drawn from its own classes and the app's own CSS, a field in it: [the foot slid, its markup].
const OVERLAYS = [
  [".akd", `<div class="akd akd-ph" id="kb-ov" role="dialog"><div class="akd-in"><p class="akd-t">Dismiss ask</p><textarea class="akd-n" id="kb-ov-f" aria-label="Why"></textarea><div class="akd-b"><button type="button" class="btn">Keep ask</button></div></div></div>`],
  [".ab-dlg", `<div class="ab-dlg" id="kb-ov" role="dialog"><div class="ab-form"><input id="kb-ov-f" aria-label="Channel"><button type="button" class="btn">Create</button></div></div>`],
  [".pcf", `<div class="pcf" id="kb-ov" role="dialog"><h2>Remove this place?</h2><input id="kb-ov-f" aria-label="Type its name"><button type="button" class="btn">Remove</button></div>`],
  [".pdr > .pdf", `<div class="pdr" id="kb-ov" role="dialog"><div class="pdh"><h2>Add a place</h2></div><div class="pdb"><input id="kb-ov-f" aria-label="Name"></div><div class="pdf"><button type="button" class="btn">Save</button></div></div>`],
];

test("#22178 addendum: Dismiss ask, the board's channel dialog, Places' confirm and drawer stand on the keys, slid there and back", async () => {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.until(`!!document.querySelector('.app.r27.phn')`, 15_000);
  for (const [foot, html] of OVERLAYS) {
    try {
      await app.run(`(document.body.insertAdjacentHTML('beforeend', ${J(html)}), document.getElementById('kb-ov-f').focus({ preventScroll: true }), true)`);
      await sleep(100);
      const rest = await app.run(boxOf(foot));
      await app.run(`(${keyboardUp()}, ${twoFrames})`);
      assert.equal(await app.run(prop("--app-h")), `${VV}px`, foot);
      const up = await app.run(slideOn(foot));
      assert.ok(up && up.duration === 250, `${foot}: slid onto the keys: ${J(up)}`);
      const at = await app.run(boxOf(foot));
      assert.ok(at.bottom <= VV + 1 && at.top >= 0, `${foot}: above the keys, never taller than what they leave: ${J({ rest, at })}`);
      assert.ok(at.bottom < rest.bottom - 2, `${foot}: lifted from where it stood: ${J({ rest, at })}`);
      // Every field and button in it above the keys (Dismiss ask's note and its Keep ask, #22178 addendum 2).
      const parts = await app.run(`[...document.querySelectorAll('#kb-ov :is(input,textarea,button)')].map((e) => Math.round(e.getBoundingClientRect().bottom))`);
      assert.ok(parts.length > 0 && parts.every((b) => b <= VV), `${foot}: its field and buttons above the keys' top (${VV}): ${J(parts)}`);
      await app.run(`(document.activeElement?.blur?.(), ${keyboardDown}, ${twoFrames})`);
      const down = await app.run(slideOn(foot));
      assert.ok(down, `${foot}: slid back down`);
      const back = await app.run(boxOf(foot));
      assert.ok(Math.abs(back.bottom - rest.bottom) <= 1, `${foot}: back where it stood: ${J({ rest, back })}`);
    } finally {
      await app.run(`document.getElementById('kb-ov')?.remove(); true`);
      await reset();
    }
  }
});

test("#22178 P2-3: Review on the phone: its note box, its notes and its foot slide as one, never through each other", async () => {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.until(`!!document.querySelector('.app.r27.phn')`, 15_000);
  const html = `<div class="s10h rvw" id="kb-rv"><div class="rvx" role="dialog"><div style="flex:1 1 auto"></div><div class="rvc"><textarea id="kb-rv-f" aria-label="Note"></textarea></div><ol class="rvl"><li>A note on the picture</li><li>Another</li></ol><footer class="rvft"><button type="button" class="btn">Done</button></footer></div></div>`;
  const parts = ["#kb-rv .rvx > .rvc", "#kb-rv .rvx > .rvl", "#kb-rv .rvx > .rvft"];
  const fromOf = `(() => { const out = ${J(parts)}.map((s) => { const el = document.querySelector(s); const a = document.getAnimations().find((x) => x.id === 'pill-kb' && x.effect.target === el); return a ? String(a.effect.getKeyframes()[0].translate) : null; }); document.getAnimations().forEach((a) => a.id === 'pill-kb' && a.finish()); return out; })()`;
  try {
    await app.run(`(document.body.insertAdjacentHTML('beforeend', ${J(html)}), document.getElementById('kb-rv-f').focus({ preventScroll: true }), true)`);
    await sleep(100);
    await app.run(`(${keyboardUp()}, ${twoFrames})`);
    const up = await app.run(fromOf);
    assert.ok(up.every((f) => f && f === up[0]), `up: the note box, the notes and the foot by one distance: ${J(up)}`);
    const ft = await app.run(boxOf("#kb-rv .rvx > .rvft"));
    assert.ok(ft.bottom <= VV + 1, `the foot above the keys: ${J(ft)}`);
    await app.run(`(document.activeElement?.blur?.(), ${keyboardDown}, ${twoFrames})`);
    const down = await app.run(fromOf);
    assert.ok(down.every((f) => f && f === down[0]), `down: one distance for all three: ${J(down)}`);
  } finally {
    await app.run(`document.getElementById('kb-rv')?.remove(); true`);
    await reset();
  }
});

/** New project's sheet, then Hive's model picker over it, its search focused. */
async function openPicker() {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  const plus = await app.until(`!!document.querySelector('.rail button.npr')`, 8_000).catch(() => false);
  await app.run(plus ? `document.querySelector('.rail button.npr').click()` : `window.__pillNewProject?.open(); true`);
  await app.until(`${TEAM} && document.querySelectorAll('.u-sheet.np-sh .np-role').length === 2`, 15_000);
  await sleep(400);
  await app.run(`document.querySelector('.u-sheet.np-sh .np-role[data-role=hive] .u-mp-chip').click(), true`);
  await app.until(`!!document.querySelector('.u-mp .u-mp-q input, .u-mp input.u-mp-q')`, 10_000);
  await sleep(600);
  await app.run(`(document.querySelector('.u-mp .u-mp-q input, .u-mp input.u-mp-q').focus(), true)`);
}
/** Whatever a picker case left: the window's own height back, the keys down, the picker and the sheet closed. */
async function closePicker() {
  await app.run(`(window.__ih !== undefined && (window.__ih ? Object.defineProperty(window, 'innerHeight', window.__ih) : delete window.innerHeight), delete window.__ih, window.__pillKeyboardInset?.(0), ${keyboardDown})`);
  await app.run(`document.activeElement?.blur?.(); document.querySelector('.u-mp .u-mp-sheet-h [aria-label=Close]')?.click(); true`);
  await app.until(`!document.querySelector('.u-mp')`, 10_000).catch(() => null);
  await app.run(`document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`);
  await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000).catch(() => null);
  await app.until(`!${prop("--app-h")}`, 5_000).catch(() => null);
}
/**
 * The shell's slides over, then `ms` for the library to settle its sheet in the host. A frame held by a long restyle
 * (the picker over New project's sheet restyles the page as the keys come or go) can keep a slide at its start well
 * past its 250ms: a fixed wait then read the sheet before it had moved (itm_01MAC75X).
 */
async function slidesDone(ms) {
  await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb' && a.playState === 'running')`, 5_000);
  await sleep(ms);
}
/** The picker's box, its first row and which of the library's drivers holds it. */
const pickerAt = `(() => { const m = document.querySelector('.u-mp'); const r = m.getBoundingClientRect(); const row = m.querySelector('.u-mp-row'); const rr = row?.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), row: rr ? [Math.round(rr.top), Math.round(rr.bottom)] : null, driver: m.dataset.driver ?? null, library: m.parentElement.style.getPropertyValue('--keyboard-inset').trim(), kb: ${prop("--kb")} }; })()`;

for (const [driver, features] of [
  ["scroll-snap (a finger)", [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }]],
  ["pointer (a mouse on a phone frame)", [{ name: "hover", value: "hover" }, { name: "pointer", value: "fine" }, { name: "any-hover", value: "hover" }, { name: "any-pointer", value: "fine" }]],
]) {
  test(`the model picker stands on the keys where its library sees none: A.1 home-screen app and the native app (${driver})`, async () => {
    await app.send("Emulation.setEmulatedMedia", { features });
    try {
      for (const mode of ["Safari", "A.1", "native"]) {
        try {
          await openPicker();
          if (mode === "Safari") await app.run(keyboardUp());
          else if (mode === "A.1") {
            // An iOS home-screen app: the window (innerHeight) as short as the visual viewport, the layout viewport whole.
            await app.run(`(window.__ih = Object.getOwnPropertyDescriptor(window, 'innerHeight') ?? null, Object.defineProperty(window, 'innerHeight', { configurable: true, get: () => ${VV} }), ${keyboardUp()})`);
          } else await app.run(`(window.__pillKeyboardInset(336), true)`);
          await app.until(`${prop("--kb")} === '336px' && ${prop("--app-h")} === '${VV}px'`, 5_000);
          await slidesDone(700);
          const at = await app.run(pickerAt);
          // The library's own reading: the keys where it sees them (Safari), none where it cannot (A.1, native).
          assert.equal(at.library, mode === "Safari" ? "336px" : "0px", `${mode}: the library's own inset: ${J(at)}`);
          assert.ok(at.bottom <= VV + 1 && at.bottom >= VV - 2, `${mode}: on the keys, not under them nor lifted twice: ${J(at)}`);
          assert.ok(at.top >= 0, `${mode}: never taller than what is left: ${J(at)}`);
          assert.ok(at.row && at.row[0] >= at.top && at.row[1] <= VV, `${mode}: its first row in sight: ${J(at)}`);
        } finally {
          await closePicker();
        }
      }
    } finally {
      await app.send("Emulation.setEmulatedMedia", { features: [] });
    }
  });
}

test("a field low in a pane with a pinned foot glides up with the keys and ends 16px above the foot once the slide is over", async () => {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await app.until(`!!document.querySelector('.app.r27.phn')`, 15_000);
  // A long form in a pane that scrolls, its actions pinned at the pane's foot (as a sheet's body, a routine's form or
  // Channel setup's), the pane standing on the keys (--kb) as the shell's panes do.
  await app.run(`(() => {
    const pane = document.createElement('div');
    pane.id = 'kb-form';
    pane.style.cssText = 'position:fixed;top:60px;left:0;right:0;bottom:var(--kb,0px);z-index:50;overflow-y:auto;background:var(--ground);padding:0 16px';
    pane.innerHTML = '<div style="height:900px"></div><input id="kb-low" aria-label="Low field" style="display:block;width:100%;height:44px"><div style="height:600px"></div><div class="u-phone-foot"><button class="u-btn" type="button">Save</button></div>';
    document.querySelector('.app').append(pane);
    // The field's foot at 484: above the keys' top (508), under where the pinned foot will stand once they are up.
    const f = document.getElementById('kb-low');
    pane.scrollTop += f.getBoundingClientRect().bottom - 484;
    f.focus({ preventScroll: true });
    return true;
  })()`);
  await sleep(150);
  const before = await app.run(`Math.round(document.getElementById('kb-low').getBoundingClientRect().bottom)`);
  assert.ok(Math.abs(before - 484) <= 2, `the field set at 484: ${before}`);
  // The pane's scroll, frame by frame, from just before the keys come (#22178 addendum 2: it glides with them).
  await app.run(`(() => { const pane = document.getElementById('kb-form'); const out = (window.__glide = [pane.scrollTop]); let n = 0; const tick = () => { out.push(pane.scrollTop); if (++n < 40) requestAnimationFrame(tick); }; requestAnimationFrame(tick); return true; })()`);
  await app.run(keyboardUp());
  await app.until(`${prop("--app-h")} === '${VV}px'`, 5_000);
  await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb')`, 2_000);
  // The pane's own glide ends with the slide, give or take a frame.
  await app.until(`window.__glide.length >= 40`, 3_000);
  const glide = await app.run(`window.__glide`);
  const from = glide[0];
  const end = glide.at(-1);
  const between = new Set(glide.filter((v) => v > from && v < end));
  assert.ok(end > from, `the pane scrolled the field up: ${J(glide)}`);
  assert.ok(between.size >= 3, `glided there over several frames, not in one jump: ${J(glide)}`);
  assert.ok(glide.every((v, i) => i === 0 || v >= glide[i - 1]), `only ever onward: ${J(glide)}`);
  const at = await app.run(`(() => { const f = document.getElementById('kb-low').getBoundingClientRect(); const b = document.querySelector('#kb-form .u-phone-foot').getBoundingClientRect(); return { field: Math.round(f.bottom), bar: Math.round(b.top), barBottom: Math.round(b.bottom) }; })()`);
  try {
    assert.ok(at.barBottom <= VV + 1, `the foot on the keys: ${J(at)}`);
    assert.ok(at.field <= at.bar - 16 + 1, `the field 16px above the pinned foot: ${J(at)}`);
  } finally {
    await app.run(`document.getElementById('kb-form')?.remove(); true`);
    await reset();
  }
});

/** Every animation started from now on, kept on `window.__anims` (the shell's slides are named only once started). */
const watchAnims = `(() => { window.__anims = []; const own = Element.prototype.animate; window.__ownAnimate = own; Element.prototype.animate = function (...a) { const x = own.apply(this, a); window.__anims.push(x); return x; }; return true; })()`;
/** The shell's slides of the picker's host since `watchAnims`, by where each starts; and the watch put back. */
const hostSlides = `(() => { const out = window.__anims.filter((a) => a.id === 'pill-kb' && a.effect?.target?.matches('[popover]') && !!a.effect.target.querySelector(':scope > .u-mp')).map((a) => String(a.effect.getKeyframes()[0].translate)); window.__anims = []; return out; })()`;
const unwatchAnims = `(window.__ownAnimate && (Element.prototype.animate = window.__ownAnimate), delete window.__ownAnimate, delete window.__anims, true)`;
const dy = (t) => Math.round(parseFloat(String(t).trim().split(/\s+/)[1] ?? "0"));
/**
 * Where the picker's sheet stands through a change of the keys, from now on (`window.__kbProbe`): in the frame before
 * the shell's (`pre`, queued ahead of the resize), and in each of the three frames after it (`f1`..`f3`), with
 * `start` the reading with any slide of the shell's put back to its start: where the eye sees the slide begin. It is
 * read a frame after the change is first seen: the library lays the sheet out in its host by a resize observer, after
 * a frame's script and before its paint, so a change written outside a frame (the native app's keys, measured as the
 * bridge says them, #22178) is not yet laid out when that frame's own script reads it; it is by the next. A slide that
 * starts where the sheet stood (`start` = `pre`) is no jump.
 */
const probe = `(() => { const sheet = () => document.querySelector('.u-mp'); const top = () => Math.round(sheet()?.getBoundingClientRect().top ?? -1); const p = (window.__kbProbe = []); const was = document.documentElement.hasAttribute('data-u-kb'); let seen = false; const startOf = () => { const a = (sheet()?.parentElement?.getAnimations() ?? []).filter((x) => x.id === 'pill-kb' && x.playState === 'running'); const t = a.map((x) => x.currentTime); a.forEach((x) => (x.currentTime = 0)); const v = top(); a.forEach((x, i) => (x.currentTime = t[i])); return v; }; const frame = (n) => requestAnimationFrame(() => { const kb = document.documentElement.hasAttribute('data-u-kb') !== was; p.push(['f' + n, top(), kb]); if (kb && !seen) { seen = true; requestAnimationFrame(() => p.push(['start', startOf()])); } if (n < 6) frame(n + 1); }); requestAnimationFrame(() => { p.push(['pre', top()]); frame(1); }); return true; })()`;
const at = (p, k) => p.find((x) => x[0] === k)?.[1];

for (const [driver, features] of [
  ["scroll-snap (a finger)", [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }]],
  ["pointer (a mouse on a phone frame)", [{ name: "hover", value: "hover" }, { name: "pointer", value: "fine" }, { name: "any-hover", value: "hover" }, { name: "any-pointer", value: "fine" }]],
]) {
  test(`the model picker's host slides with the keys both ways: the library's slide in Safari going up, the shell's everywhere else (${driver})`, async () => {
    await app.send("Emulation.setEmulatedMedia", { features });
    try {
      for (const mode of ["Safari", "A.1", "native"]) {
        try {
          await openPicker();
          await sleep(300);
          // The sheet's top at rest: a slide of the shell's starts it there.
          const top0 = (await app.run(pickerAt)).top;
          await app.run(watchAnims);
          await app.run(probe);
          if (mode === "Safari") await app.run(keyboardUp());
          else if (mode === "A.1") await app.run(`(window.__ih = Object.getOwnPropertyDescriptor(window, 'innerHeight') ?? null, Object.defineProperty(window, 'innerHeight', { configurable: true, get: () => ${VV} }), ${keyboardUp()})`);
          else await app.run(`(window.__pillKeyboardInset(336), true)`);
          await app.until(`${prop("--kb")} === '336px' && ${prop("--app-h")} === '${VV}px'`, 5_000);
          await slidesDone(700);
          await app.until(`window.__kbProbe.some((x) => x[0] === 'f6')`, 5_000);
          const up = await app.run(hostSlides);
          const upAt = await app.run(`window.__kbProbe`);
          const on = await app.run(pickerAt);
          if (mode === "Safari") assert.deepEqual(up, [], `Safari up: the library slides its host, the shell never a second time: ${J(up)}`);
          else {
            assert.ok(up.length === 1 && dy(up[0]) > 200, `${mode} up: the shell slides the host up: ${J(up)} ${J(upAt)}`);
            assert.ok(Math.abs(at(upAt, "start") - top0) <= 2, `${mode} up: the slide starts where the sheet stood (${top0}), no jump: ${J(upAt)}`);
          }
          assert.ok(on.bottom <= VV + 1 && on.bottom >= VV - 2, `${mode}: on the keys: ${J(on)}`);

          // The keys go down with the picker still open (Done on the keys): its search lets go, the viewport whole again.
          await app.run(probe);
          if (mode === "A.1") await app.run(`(document.activeElement?.blur?.(), window.__ih ? Object.defineProperty(window, 'innerHeight', window.__ih) : delete window.innerHeight, delete window.__ih, ${keyboardDown})`);
          else if (mode === "Safari") await app.run(`(document.activeElement?.blur?.(), ${keyboardDown})`);
          else await app.run(`(window.__pillKeyboardInset(0), true)`);
          await app.until(`!document.documentElement.hasAttribute('data-u-kb') && !${prop("--kb")}`, 5_000);
          await slidesDone(400);
          await app.until(`window.__kbProbe.some((x) => x[0] === 'f6')`, 5_000);
          const down = await app.run(hostSlides);
          const rest = await app.run(pickerAt);
          const downAt = await app.run(`window.__kbProbe`);
          // The library may lay the sheet out again in the taller host after the shell's frame (its own motion, a few
          // pixels): the shell's slide is the host's move, from where the sheet stood.
          assert.ok(down.length === 1 && dy(down[0]) < -200, `${mode} down: the shell slides the host down (#18443 Review 2 P2-1): ${J(down)} ${J(downAt)}`);
          assert.ok(Math.abs(at(downAt, "start") - on.top) <= 2, `${mode} down: the slide starts where the sheet stood (${on.top}), no jump: ${J(downAt)}`);
          assert.ok(rest.bottom >= 844 - 2 && rest.bottom <= 844 + 1, `${mode}: back at the window's foot: ${J(rest)}`);
          assert.equal(await app.run(`getComputedStyle(document.querySelector('.u-mp').parentElement).translate`), "none", `${mode}: nothing left on the host`);
        } finally {
          await app.run(unwatchAnims);
          await closePicker();
        }
      }
    } finally {
      await app.send("Emulation.setEmulatedMedia", { features: [] });
    }
  });
}

test("the model picker stays at the window's foot when the window grows under it, its search focused or not", async () => {
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
  const size = (height) => app.send("Emulation.setDeviceMetricsOverride", { width: 390, height, deviceScaleFactor: 2, mobile: true });
  // The host's size read as the window says it changed: laid out then, its scroll is clamped (and said to be at rest)
  // before the library's resize observer has laid the sheet out again.
  const readEarly = `(window.__early = () => void document.querySelector('.u-mp')?.parentElement.clientHeight, window.addEventListener('resize', window.__early), true)`;
  try {
    for (const early of [false, true]) {
      for (const focused of [false, true]) {
        const what = `${early ? "read as it is resized" : "resized"}, its search ${focused ? "focused" : "not focused"}`;
        try {
          await size(600);
          await openPicker();
          if (!focused) await app.run(`(document.activeElement?.blur?.(), true)`);
          if (early) await app.run(readEarly);
          await sleep(300);
          const from = await app.run(pickerAt);
          assert.equal(from.driver, "scroll-snap", J(from));
          assert.ok(Math.abs(from.bottom - 600) <= 2, `${what}: at the short window's foot: ${J(from)}`);
          await size(844);
          await app.until(`window.innerHeight === 844`, 5_000);
          await sleep(900);
          const to = await app.run(pickerAt);
          assert.ok(Math.abs(to.bottom - 844) <= 2 && to.top < 844 - 100, `${what}: at the taller window's foot, in sight: ${J({ from, to })}`);
        } finally {
          await app.run(`(window.__early && window.removeEventListener('resize', window.__early), delete window.__early, true)`);
          await closePicker();
        }
      }
    }
  } finally {
    await size(844);
    await app.send("Emulation.setEmulatedMedia", { features: [] });
  }
});

test("Go to file, Review and the setup guide start where the panned visual viewport does, once (not carried by body as well)", async () => {
  const PAN = 200;
  const panOn = `(() => { const s = document.documentElement.style; s.setProperty('--vv-top', '${PAN}px'); s.setProperty('--app-h', '${VV}px'); s.setProperty('--kb', '136px'); document.documentElement.dataset.uKb = ''; return true; })()`;
  const panOff = `(() => { const s = document.documentElement.style; for (const n of ['--vv-top', '--app-h', '--kb']) s.removeProperty(n); delete document.documentElement.dataset.uKb; return true; })()`;
  // The pan put on and read back in one script: the layout is read as it forces it, before any of the engine's checks
  // (a timer, a focus landing late) can run and take a hand-made pan off again (it measures a whole viewport).
  const pannedBoxOf = (sel) => `(() => { ${panOn}; const e = document.querySelector(${J(sel)}); if (!e) return null; const r = e.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), position: getComputedStyle(e).position, body: Math.round(document.body.getBoundingClientRect().top) }; })()`;
  const holds = (b, what) => {
    assert.ok(b, `${what} is drawn`);
    assert.equal(b.position, "fixed", `${what}: fixed to the window (${J(b)})`);
    assert.equal(b.body, PAN, `the page follows the pan (${J(b)})`);
    assert.equal(b.top, PAN, `${what}: starts where the visual viewport does, once (${J(b)})`);
    assert.equal(b.bottom, PAN + VV, `${what}: ends at the keys (${J(b)})`);
  };
  // The engine measures again after each focus and blur, and would take a hand-made pan off: no field, and its checks
  // run out, before the pan is put on (a focus landing after this, the guide's heading taking it back, starts them over:
  // hence the pan is put on and read in one script).
  const still = async () => {
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await sleep(650);
  };
  try {
    // Go to file: the desktop's ⌘P, then the window narrowed to the phone's (it turns into the phone's sheet).
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await sleep(400);
    await app.run(`(document.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', ctrlKey: true, metaKey: true, bubbles: true, cancelable: true })), true)`);
    await app.until(`!!document.querySelector('.fx-goto')`, 10_000);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.until(`!!document.querySelector('.fx-goto[data-at=phone]')`, 10_000);
    await still();
    holds(await app.run(pannedBoxOf(".fx-goto[data-at=phone]")), "Go to file");
    await app.run(panOff);
    await app.run(`(document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
    await app.until(`!document.querySelector('.fx-goto')`, 10_000);

    // A picture opened full size (the Deliverable Overlay), on the phone: the whole of what the keys leave.
    await openThread();
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="800" height="400"><rect width="800" height="400" fill="#ccc"/></svg>';
    await app.run(`(__pill.canvas.overlay({ bytes: btoa(${J(svg)}), mime: "image/svg+xml", name: "pan.svg", noteSink: { kind: "draft", thread: ${J(thread)}, subjectName: "shots/pan.png" } }), true)`);
    await app.until(`!!document.querySelector('.dlo .dlv')`, 10_000);
    await still();
    holds(await app.run(pannedBoxOf(".dlo")), "The Deliverable Overlay");
    await app.run(panOff);
    await app.run(`(document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
    await app.until(`!document.querySelector('.dlo')`, 10_000).catch(() => null);

    // The setup guide.
    await app.run(`(__pill.onboarding.open(), true)`);
    await app.until(`!!document.querySelector('.onbw')`, 10_000);
    await still();
    holds(await app.run(pannedBoxOf(".onbw")), "The setup guide");
  } finally {
    await app.run(panOff);
    await app.run(`(__pill.onboarding.close(), true)`).catch(() => null);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await sleep(300);
  }
});

/** New project's sheet opened at the window's size now, its name field ready to focus. */
async function openNewProjectHere() {
  await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  const plus = await app.until(`!!document.querySelector('.rail button.npr')`, 8_000).catch(() => false);
  await app.run(plus ? `document.querySelector('.rail button.npr').click()` : `window.__pillNewProject?.open(); true`);
  await app.until(`!!document.querySelector('.u-sheet.np-sh .np-name')`, 15_000);
  await sleep(500);
}
const npSheet = `(() => { const r = document.querySelector('.u-sheet.np-sh').getBoundingClientRect(); const n = document.querySelector('.u-sheet.np-sh .np-name').getBoundingClientRect(); const b = document.querySelector('.u-sheet.np-sh .u-sheet-b'); return { top: Math.round(r.top), bottom: Math.round(r.bottom), mid: Math.round((r.top + r.bottom) / 2), name: [Math.round(n.top), Math.round(n.bottom), Math.round(n.height)], body: b ? b.clientHeight : null }; })()`;
/** New project's sheet on a phone on its side: its grab's height, its name and body (top, bottom), its two actions, its
 *  Close and title, and the hairline over its body. */
const sideParts = `(() => { const q = (s) => document.querySelector('.u-sheet.np-sh ' + s); const tb = (e) => { const r = e.getBoundingClientRect(); return [Math.round(r.top), Math.round(r.bottom)]; }; const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(), cs = e instanceof Element ? getComputedStyle(e) : null; return { left: Math.round(r.left), right: Math.round(r.right), top: Math.round(r.top), bottom: Math.round(r.bottom), mid: Math.round((r.top + r.bottom) / 2), h: Math.round(r.height), bw: cs?.borderTopWidth, oo: cs?.outlineOffset }; }; const btns = ['.np-agent', '.np-create'].map((s) => box(q('.u-sheet-f > ' + s))); const t = q('.u-sheet-h > h2'); const tr = document.createRange(); if (t) tr.selectNodeContents(t); const title = t ? box({ getBoundingClientRect: () => { const r = tr.getBoundingClientRect(), o = t.getBoundingClientRect(); return { left: r.left, right: r.right, top: o.top, bottom: o.bottom, height: o.height }; } }) : null; return { grab: q('.u-grab')?.getBoundingClientRect().height ?? 0, name: tb(q('.np-name')), body: tb(q('.u-sheet-b')), rule: getComputedStyle(q('.u-sheet-b')).borderTopWidth, btns, x: box(q('.u-sheet-x')), title }; })()`;
async function closeNewProject() {
  await app.run(`document.querySelector('.u-sheet.np-sh .u-sheet-x')?.click(); true`);
  await app.until(`!document.querySelector('.u-sheet.np-sh')`, 10_000).catch(() => null);
}

test("a tablet's keys (an iPad's): a centred sheet is centred in what they leave, not in the window behind them, panned or not", async () => {
  const TH = 1194;
  const TV = 790;
  await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: TH, deviceScaleFactor: 2, mobile: true });
  try {
    await openNewProjectHere();
    assert.notEqual(await app.run(`document.documentElement.dataset.uAt`), "phone", "a tablet's frame");
    const rest = await app.run(npSheet);
    assert.ok(Math.abs(rest.mid - TH / 2) <= 2, `centred in the window at rest: ${J(rest)}`);
    // The visual viewport at the window's top, then slid 120px down (iOS's pan: `--vv-top`, the sheet's window from it).
    for (const pan of [0, 120]) {
      await app.run(`document.querySelector('.u-sheet.np-sh .np-name').focus(), true`);
      await app.run(keyboardUp(TV, pan));
      await app.until(`${prop("--app-h")} === '${TV}px' && ${prop("--vv-top")} === '${pan ? `${pan}px` : ""}'`, 5_000);
      await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb')`, 2_000);
      await sleep(250);
      const at = await app.run(npSheet);
      assert.ok(Math.abs(at.mid - (pan + TV / 2)) <= 2, `pan ${pan}: centred in what the keys leave: ${J(at)}`);
      assert.ok(at.top >= pan && at.bottom <= pan + TV, `pan ${pan}: wholly in what can be seen, above the keys: ${J(at)}`);
      assert.ok(at.name[1] <= pan + TV, `pan ${pan}: its name in sight: ${J(at)}`);
      await reset();
      await sleep(400);
      const back = await app.run(npSheet);
      assert.ok(Math.abs(back.mid - TH / 2) <= 2, `pan ${pan}: centred in the window again once the keys are down: ${J(back)}`);
    }
  } finally {
    await closeNewProject();
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await sleep(300);
  }
});

test("#59804: a page left taller than its window (1194, 780 seen): a centred sheet is centred in the window, wholly in it; whole again, in the page", async () => {
  await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, screenWidth: 834, screenHeight: 1194, deviceScaleFactor: 2, mobile: true });
  try {
    await openNewProjectHere();
    await app.run(`(() => {
      document.activeElement?.blur?.();
      window.__inner = Object.getOwnPropertyDescriptor(window, 'innerHeight');
      Object.defineProperty(window, 'innerHeight', { configurable: true, get: () => 780 });
      Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => 780 });
      window.dispatchEvent(new Event('resize'));
      return true;
    })()`);
    await app.until(`${prop("--app-h")} === '780px' && !document.documentElement.hasAttribute('data-u-kb')`, 5_000);
    await sleep(250);
    const at = await app.run(npSheet);
    assert.ok(Math.abs(at.mid - 390) <= 2, `centred in the window: ${J(at)}`);
    assert.ok(at.top >= 0 && at.bottom <= 780, `wholly in it: ${J(at)}`);
    await app.run(`(() => { Object.defineProperty(window, 'innerHeight', window.__inner); delete visualViewport.height; window.dispatchEvent(new Event('resize')); return true; })()`);
    await app.until(`!${prop("--app-h")}`, 5_000);
    await sleep(250);
    const back = await app.run(npSheet);
    assert.ok(Math.abs(back.mid - 597) <= 2, `centred in the page again: ${J(back)}`);
  } finally {
    await app.run(`(() => { if (window.__inner) Object.defineProperty(window, 'innerHeight', window.__inner); delete visualViewport.height; return true; })()`);
    await closeNewProject();
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await sleep(300);
  }
});

// A phone on its side with the keys up (itm_01MA9P1XJPTCCW2DKN3PAQJPHZ): 190px left on an 844x390 home-screen app,
// 150 on a 667x375 one (an iPhone mini's or SE's keys), 120 under Safari's bar on its side. The sheet is one 44px row
// (Close, the title, the actions) over its body, so the name stays whole down to 120.
for (const [W, H, LV] of [
  [844, 390, 190],
  [667, 375, 150],
  [667, 375, 120],
]) {
  test(`a phone on its side (${W}x${H}, ${LV}px left) with the keys up: the phone's frame, its sheet one row over a body that keeps the name whole`, async () => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: W, height: H, deviceScaleFactor: 2, mobile: true });
    try {
      await openNewProjectHere();
      // A finger on a phone's short side is a phone, on its side too (route.ts `phone()`, F2a #34282).
      assert.equal(await app.run(`document.documentElement.dataset.uAt`), "phone", "the phone's frame");
      await app.run(`document.querySelector('.u-sheet.np-sh .np-name').focus(), true`);
      await app.run(keyboardUp(LV));
      await app.until(`${prop("--app-h")} === '${LV}px' && document.documentElement.hasAttribute('data-u-kb')`, 5_000);
      await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb')`, 2_000);
      await sleep(250);
      const at = await app.run(npSheet);
      const side = await app.run(sideParts);
      // The phone's sheet stands on the keys, no taller than what they leave; squeezed to that it must still keep a
      // body to use (#21847 Step 3 P2-A): no grab, the name whole inside the body.
      assert.ok(Math.abs(at.bottom - LV) <= 1 && at.top >= 0, `the sheet on the keys, in what they leave: ${J(at)}`);
      assert.ok(at.body !== null && at.body >= LV - 58, `the body is what the one row leaves (--app-h less 57): ${J(at)}`);
      const [nt, nb] = side.name, [bt, bb] = side.body;
      assert.ok(at.name[2] >= 32 && nt >= bt && nb <= bb && nb <= LV + 1, `the name field whole in the body, above the keys: ${J(side)}`);
      assert.ok(side.grab === 0, `no grab with the keys up: ${J(side)}`);
      assert.equal(side.rule, "1px", `a hairline over the body, under the row: ${J(side)}`);
      // One row over the body: Close at the start, the title, then the other way in and Create at the end.
      const [a, c] = side.btns;
      const { x, title } = side;
      assert.ok(a && c && x && title, `every part of the row drawn: ${J(side)}`);
      for (const b of [a, c, x]) assert.ok(Math.abs(b.mid - title.mid) <= 2 && b.bottom <= bt + 1 && b.top >= at.top, `one row, over the body: ${J(side)}`);
      assert.ok(x.right <= title.left && title.right <= a.left && a.right <= c.left, `Close, the title, the other way in, Create: ${J(side)}`);
      for (const b of [a, c, x]) assert.ok(b.h >= 44 && b.right <= W, `each a finger wide, in sight: ${J(side)}`);
      // The actions paint 36 in their 44 (#26945's pill), clear of the row's edges; the row's focus rings drawn inside.
      for (const b of [a, c]) assert.ok(b.h === 44 && b.bw === "4px", `each action a 36px pill in its 44px box: ${J(side)}`);
      for (const b of [a, c, x]) assert.equal(b.oo, "-2px", `the focus ring inside the sheet's clipped top: ${J(side)}`);
      await reset();
      await sleep(400);
      const back = await app.run(sideParts);
      assert.ok(back.grab > 0, "the grab back once the keys are down");
      assert.ok(back.btns[1].top >= back.body[1] - 1 && back.x.left > back.title.right, `the foot under the body and Close at the end again: ${J(back)}`);
    } finally {
      await closeNewProject();
      await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
      await sleep(300);
    }
  });
}

// An upright Android phone whose keys shrink its window under its width (`resizes-content`: 360x640, 330 left) matches
// the same short, wide query: narrower than any phone on its side, its sheet keeps the foot as a row of its own (the
// other way in at the start, Create at the end) and Close at the end of the head, the title never cut for the row.
test("an upright Android phone's keys (360px wide, 330 left): the foot keeps its own row, Close at the head's end", async () => {
  const W = 360, LV = 330;
  await app.send("Emulation.setDeviceMetricsOverride", { width: W, height: 640, deviceScaleFactor: 2, mobile: true });
  try {
    await openNewProjectHere();
    await app.send("Emulation.setDeviceMetricsOverride", { width: W, height: LV, deviceScaleFactor: 2, mobile: true });
    await sleep(400);
    await app.run(`(() => { const s = document.documentElement.style; s.setProperty('--app-h', '${LV}px'); s.setProperty('--kb', '0px'); document.documentElement.dataset.uKb = ''; return true; })()`);
    await sleep(400);
    assert.equal(await app.run(`document.documentElement.dataset.uAt`), "phone", "the phone's frame");
    assert.equal(await app.run(`matchMedia('(max-height: 500px) and (orientation: landscape)').matches`), true, "the short, wide query holds");
    const side = await app.run(sideParts);
    const [a, c] = side.btns;
    assert.ok(side.grab === 0 && side.rule === "0px", `no grab, no hairline over the body: ${J(side)}`);
    assert.ok(a && c && a.top >= side.body[1] - 1 && c.top >= side.body[1] - 1, `the foot under the body: ${J(side)}`);
    assert.ok(Math.abs(a.mid - c.mid) <= 2 && a.right <= c.left && c.right <= W, `its actions on one row: ${J(side)}`);
    assert.ok(side.x.left >= side.title.right && side.x.bottom <= side.body[0] + 1, `Close at the head's end, over the body: ${J(side)}`);
  } finally {
    await app.run(`(() => { const s = document.documentElement.style; for (const n of ['--app-h', '--kb']) s.removeProperty(n); delete document.documentElement.dataset.uKb; return true; })()`);
    await closeNewProject();
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await sleep(300);
  }
});

/** The sheet open now (the last kit sheet), measured: its box, its head's title words, Close, the foot's buttons, its body. */
const openSheet = (sel) => `(() => {
  const s = [...document.querySelectorAll(${J(sel)})].at(-1);
  if (!s) return null;
  const b = (e) => { if (!e) return null; const r = e.getBoundingClientRect(), cs = getComputedStyle(e); return { left: Math.round(r.left), right: Math.round(r.right), top: Math.round(r.top), bottom: Math.round(r.bottom), mid: Math.round((r.top + r.bottom) / 2), h: Math.round(r.height), bw: cs.borderTopWidth }; };
  const t = s.querySelector(':scope > .u-sheet-h > h2');
  const range = document.createRange();
  if (t) range.selectNodeContents(t);
  const tr = t ? range.getBoundingClientRect() : null;
  return { sheet: b(s), title: tr ? { left: Math.round(tr.left), right: Math.round(tr.right), mid: Math.round((tr.top + tr.bottom) / 2) } : null, x: b(s.querySelector(':scope > .u-sheet-h > .u-sheet-x')), btns: [...s.querySelectorAll(':scope > .u-sheet-f > :is(.u-btn, .btn)')].map(b), body: b(s.querySelector(':scope > .u-sheet-b')), bodyPad: s.querySelector(':scope > .u-sheet-b') ? getComputedStyle(s.querySelector(':scope > .u-sheet-b')).paddingTop : null };
})()`;
const keysBy = (LV, H) => `(() => { const s = document.documentElement.style; s.setProperty('--app-h', '${LV}px'); s.setProperty('--kb', '${H - LV}px'); document.documentElement.dataset.uKb = ''; return true; })()`;
const keysOff = `(() => { const s = document.documentElement.style; for (const n of ['--app-h', '--kb']) s.removeProperty(n); delete document.documentElement.dataset.uKb; return true; })()`;

// Review 1 #41706 P2-1 / m1 (itm_01MA9P1XJPTCCW2DKN3PAQJPHZ Step 4): the one row on sheets other than New project's. A
// confirm (no Close: "Fork thread?") starts its title on the 16px rail and ends its actions 16px from the edge, each a
// 36px pill in its 44; a sheet with no foot (Settings' searchable picker: Time zone) keeps Close at the end of its head.
test("a phone on its side (667x375, 150px left) with the keys up: a confirm with no Close and a picker with no foot", async () => {
  const W = 667, H = 375, LV = 150;
  await app.send("Emulation.setDeviceMetricsOverride", { width: W, height: H, deviceScaleFactor: 2, mobile: true });
  const CF = ".u-sheet.u-confirm";
  try {
    // "Fork thread?": a kit Confirm, held open by hand with the keys up (it has no field of its own).
    await openThread();
    await app.run(`(localStorage.removeItem('pill.fork.skip_confirm'), true)`);
    await app.until(`!!document.querySelector('.th .ma-fork')`, 20_000);
    await app.run(`document.querySelector('.th .ma-fork').click()`);
    await app.until(`!!document.querySelector(${J(CF)})`, 10_000);
    // The confirm settles (its way in, its focus) before the keys are written by hand: a confirm has no field, so the
    // engine takes the heights back on whatever it measures meanwhile. Written again until they hold.
    await sleep(600);
    for (let i = 0; i < 5; i++) {
      await app.run(keysBy(LV, H));
      await sleep(400);
      if (await app.run(`document.documentElement.hasAttribute('data-u-kb') && ${prop("--app-h")} === '${LV}px' && Math.abs([...document.querySelectorAll(${J(CF)})].at(-1).getBoundingClientRect().bottom - ${LV}) <= 1`)) break;
    }
    const cf = await app.run(openSheet(CF));
    assert.ok(cf && cf.x === null && cf.btns.length === 2 && cf.title, `a confirm: no Close, two actions: ${J(cf)}`);
    assert.ok(Math.abs(cf.title.left - cf.sheet.left - 16) <= 1, `its title on the 16px rail: ${J(cf)}`);
    const [safe, ok] = cf.btns;
    assert.ok(Math.abs(cf.sheet.right - ok.right - 16) <= 1, `its actions end 16px from the edge: ${J(cf)}`);
    for (const b of cf.btns) assert.ok(Math.abs(b.mid - cf.title.mid) <= 2 && b.bottom <= cf.body.top + 1 && b.h === 44 && b.bw === "4px", `one row over the body, a 36px pill in its 44: ${J(cf)}`);
    assert.ok(cf.title.right <= safe.left && safe.right <= ok.left, `the title, then Cancel, then the action: ${J(cf)}`);
    assert.equal(cf.bodyPad, "4px", "4px between the hairline and the first row");
    await app.run(keysOff);
    await app.run(`[...document.querySelectorAll(${J(CF + " .u-sheet-f button")})].find((b) => b.textContent.trim() === 'Cancel')?.click()`);
    await app.until(`!document.querySelector(${J(CF)})`, 10_000);

    // Time zone (Settings, General): a sheet with a search and no foot.
    await app.run(`(location.hash = '#/settings/general', true)`);
    const tzRow = `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'Time zone')?.querySelector('button.us-row')`;
    await app.until(`!!${tzRow} && !${tzRow}.disabled`, 20_000);
    await app.run(`${tzRow}.click()`);
    const PK = ".u-sheet.u-sheet-in:has([role=radiogroup][aria-label='Time zone'])";
    await app.until(`!!document.querySelector(${J(PK)})`, 10_000);
    const rest = await app.run(openSheet(PK));
    await app.run(`document.querySelector(${J(PK + " .u-search input")}).focus(), true`);
    await app.run(keyboardUp(LV));
    await app.until(`${prop("--app-h")} === '${LV}px' && document.documentElement.hasAttribute('data-u-kb')`, 5_000);
    await app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb')`, 2_000);
    await sleep(250);
    const pk = await app.run(openSheet(PK));
    assert.ok(pk && pk.btns.length === 0 && pk.x && pk.title, `a picker: Close, no foot: ${J(pk)}`);
    assert.ok(pk.x.left >= pk.title.right && Math.abs(pk.sheet.right - pk.x.right - 4) <= 1, `Close stays at the end of its head, as with the keys down: ${J([rest, pk])}`);
    assert.ok(rest.x.left >= rest.title.right, `Close at the end with the keys down too: ${J(rest)}`);
    assert.ok(Math.abs(pk.sheet.bottom - LV) <= 1 && pk.body.top >= pk.x.bottom, `the sheet on the keys, its body under the head: ${J(pk)}`);
    await reset();
    await app.run(`document.querySelector(${J(PK + " .u-sheet-x")})?.click(); true`);
    await app.until(`!document.querySelector(${J(PK)})`, 10_000).catch(() => null);
  } finally {
    await app.run(keysOff).catch(() => null);
    await app.run(`document.querySelectorAll('.u-sheet .u-sheet-x').forEach((x) => x.click()); true`).catch(() => null);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await sleep(300);
  }
});

test("#80069: an iPad on its side whose page, window and visual viewport grow 442px past its screen: the composer and the sidebar's foot stay on it", async () => {
  const ipad = (height) =>
    app.send("Emulation.setDeviceMetricsOverride", { width: 1376, height, screenWidth: 1376, screenHeight: 1032, screenOrientation: { type: "landscapePrimary", angle: 90 }, deviceScaleFactor: 2, mobile: true });
  const feet = `(() => { const b = (s) => { const e = document.querySelector(s); const r = e?.getBoundingClientRect(); return r && r.height ? Math.round(r.bottom) : null; }; return { inner: innerHeight, page: document.documentElement.clientHeight, screen: [screen.width, screen.height, screen.orientation.type], cmp: b('.app.r27>.th>.cmp'), foot: b('.app.r27 .sft') }; })()`;
  await ipad(1032);
  try {
    await openThread();
    await app.until(`!${prop("--app-h")}`, 5_000);
    const rest = await app.run(feet);
    assert.deepEqual(rest.screen, [1376, 1032, "landscape-primary"], J(rest));
    assert.ok(rest.cmp && rest.foot, `the composer and the sidebar's foot are drawn: ${J(rest)}`);
    await app.run(`${RTE}.focus(), true`);
    await ipad(1032 + 442);
    await app.until(`innerHeight === 1474 && ${prop("--app-h")} === '1032px'`, 5_000);
    assert.equal(await app.run(`document.documentElement.hasAttribute('data-u-kb') || document.documentElement.hasAttribute('data-u-kb-bar')`), false, "no keys read");
    const grown = await app.run(feet);
    assert.equal(grown.page, 1474, J(grown));
    assert.deepEqual([grown.cmp, grown.foot], [rest.cmp, rest.foot], `both where they were: ${J([rest, grown])}`);
    await app.run(`document.activeElement.blur(), true`);
    await sleep(600);
    const after = await app.run(feet);
    assert.deepEqual([after.cmp, after.foot], [rest.cmp, rest.foot], `and with the field let go: ${J([rest, after])}`);
    await ipad(1032);
    await app.until(`innerHeight === 1032 && !${prop("--app-h")}`, 5_000);
    const back = await app.run(feet);
    assert.deepEqual([back.cmp, back.foot], [rest.cmp, rest.foot], J([rest, back]));
  } finally {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await sleep(300);
  }
});
