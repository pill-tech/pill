// New project's layout at the four sizes the owner uses it (itm_01MAC1VXYFHXX1ACW7J2S0RGXX, waves/active #43105):
// what each reading must be is new-project-layout.mjs (`layoutFaults`); the pictures are new-project-clean-shots.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { at } from "./input-counter-sizing.mjs";
import { CAPSULED, DRAWS, END, FOLDED, MEASURE, SHEET, TIGHT, UNRESTED, VIEWS, atRest, capsuledFaults, layoutFaults, rested } from "./new-project-layout.mjs";
import { TEAM } from "./np-team.mjs";

// Software WebGL is WebGL here, with nothing drawn and no time taken over it: the capsules to choose from have their place,
// and this Chrome is never found too slow for them (capsules-live.test.mjs).
const RINGS = `(() => {
  const own = HTMLCanvasElement.prototype.getContext;
  const off = OffscreenCanvas.prototype.getContext;
  const asked = (of) => function (kind, how) { return of.call(this, kind, kind === "webgl2" ? { ...how, failIfMajorPerformanceCaveat: false } : how); };
  HTMLCanvasElement.prototype.getContext = asked(own);
  OffscreenCanvas.prototype.getContext = asked(off);
  WebGL2RenderingContext.prototype.drawArrays = function () {};
  globalThis.requestIdleCallback = () => 0;
})()`;

/**
 * The app on a hub told whether to offer capsules (`craft/which.ts`). With them, as every hub is unless told otherwise, no
 * role has a Pill Pal and its words take the pal's place; without them each role's pal stands beside its words.
 */
async function opened(t, v, capsules) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: capsules ? "capsules" : "-capsules" });
  try {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.finger, webgl: capsules, signal: t.signal });
    // Each reading loads the page anew (`at`), with this in it.
    if (capsules) await app.send("Page.addScriptToEvaluateOnNewDocument", { source: RINGS });
    return app;
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
// On the phone there is no rail +: its opener comes with the sheet's own chunk, and pressed before that nothing opens.
const OPENS = `!!(document.querySelector('.rail button.npr') || window.__pillNewProject)`;
const OPEN = `(document.querySelector('.rail button.npr') ? (document.querySelector('.rail button.npr').click(), true) : (window.__pillNewProject?.open(), true))`;

const said = (v) => `${v.finger ? "a finger" : "a mouse"}${v.safe ? `, ${v.safe} at its foot` : ""}`;
/** What the device keeps at the screen's foot, as the page reads it (`--u-safe-b`). */
const footed = (app, v) => app.run(`(document.documentElement.style.setProperty('--u-safe-b', '${v.safe ?? 0}px'), true)`);

/** As it opens, its team folded, everything is in sight; opened, the last role's limit can be reached. */
async function folded(app, mode) {
  const f = await app.until(atRest(FOLDED), 20_000);
  assert.ok(f.folded && f.h <= f.client + 1, `${mode}: folded, the body never scrolls: ${J(f)}`);
}
async function reached(app, mode) {
  const e = await app.run(END);
  assert.ok(e.last <= e.foot + 0.5, `${mode}: the last role's limit clears the foot: ${J(e)}`);
}

for (const v of [...VIEWS, ...TIGHT]) {
  test(`New project: two start edges, the roles stacked, their controls on one line and one height: ${v.view} (${v.width}x${v.height}, ${said(v)})`, async (t) => {
    const app = await opened(t, v, false);
    try {
      for (const mode of ["ink", "paper"]) {
        // With motion reduced: a pal's jump and the sheet's way in play out frame by frame, and a busy machine with no GPU
        // draws less than one a second. Where they come to rest is the same; that a jump never moves a pal out of its
        // place is pillpal-click.test.mjs's to check, with motion on.
        await at(app, { ...v, mode, hash: "", still: true, ready: `typeof __pill !== 'undefined' && __pill.the().status.caughtUp && ${OPENS}` });
        if (v.safe) await footed(app, v);
        await app.run(OPEN);
        await folded(app, mode);
        await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role .nst').length === 2`, 15_000);
        await app.run(`(() => { document.activeElement?.blur?.(); return true; })()`);
        // Both pals' pictures in, where this browser draws any. A machine with no GPU, busy, may take longer than this over
        // a first picture: read with its capsule then, which holds the same place.
        const m = await app.until(rested(await app.run(DRAWS)), 10_000).catch(async () => {
          console.log(`${v.view} ${mode}: read before both pals' pictures were in`);
          return app.until(rested(false), 20_000).catch(async () => assert.fail(`${mode}: never at rest: ${J(await app.run(UNRESTED))}`));
        });
        assert.deepEqual(layoutFaults(m, v), [], `${mode}: ${J(m)}`);
        await reached(app, mode);
        // A long model name keeps the line: its chip ellipsizes, never wraps under (the desktop and the tablet).
        if (v.view !== "phone") {
          const long = await app.run(`(() => { const n = ${SHEET}.querySelector('.np-role[data-role=workhorse] .u-mp-chip-n'); if (!n) return null; n.textContent = 'claude-opus-5-5 with a much longer name than any model has'; return true; })()`);
          if (long) {
            await wait(100);
            const l = await app.run(MEASURE);
            assert.ok(Math.abs(l.workhorse.chipTop - l.workhorse.stTop) <= 2 && l.workhorse.chipRight <= l.workhorse.colRight + 0.5, `${mode} long name: ${J(l.workhorse)}`);
          }
        }
        await app.run(`${SHEET}?.querySelector('.u-sheet-x')?.click()`);
        await app.until(`!${SHEET}`, 10_000);
      }
    } finally {
      await app.close();
    }
  });
}

for (const v of [...VIEWS, ...TIGHT]) {
  test(`New project beside capsules: no pal and no column kept for one, the controls on one line: ${v.view} (${v.width}x${v.height}, ${said(v)})`, async (t) => {
    const app = await opened(t, v, true);
    try {
      for (const mode of ["ink", "paper"]) {
        await at(app, { ...v, mode, hash: "", still: true, ready: `typeof __pill !== 'undefined' && __pill.the().status.caughtUp && document.documentElement.hasAttribute('data-capsule') && ${OPENS}` });
        if (v.safe) await footed(app, v);
        await app.run(OPEN);
        await folded(app, mode);
        await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role .nst').length === 2`, 15_000);
        const m = await app.until(atRest(CAPSULED), 20_000);
        assert.deepEqual(capsuledFaults(m, v), [], `${mode}: ${J(m)}`);
        await reached(app, mode);
        await app.run(`${SHEET}?.querySelector('.u-sheet-x')?.click()`);
        await app.until(`!${SHEET}`, 10_000);
      }
    } finally {
      await app.close();
    }
  });
}
