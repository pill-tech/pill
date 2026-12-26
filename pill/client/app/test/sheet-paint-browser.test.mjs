// A sheet that is open is on the screen (itm_01MAJ07BKFDT6VQ504WWYV7GQT). The shared Sheet's way in was filled `both`:
// once it had run it was still held, so the open sheet and its scrim stood on layers the browser went on marking as
// animating, and Chrome now and then left both off the screen, or stopped part way in with the page showing through (30
// of 430 openings missing on a phone, every core busy), though the page had them whole at opacity 1. Two checks: nothing
// of the way in is held once it has run (every time, on every surface), and the picture itself shows the sheet, opened
// again and again with every core kept busy.
//
// `SHEET_PAINT_N` openings a surface for the second (3 left out): a miss was rare, so a count that means something wants
// a hundred and more (`node test/sheet-paint-lib.mjs --help`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { DRAWN, MISSING, SPOILED, SURFACES, busy, closeSheet, look, openOn, openSheet, painted, picture, seen, sleep, toSettings } from "./sheet-paint-lib.mjs";

const N = Number(process.env.SHEET_PAINT_N) || 3;
const J = JSON.stringify;

/** What still holds the sheet and its scrim, and where the sheet stands. */
const AT_REST = `(() => {
  const el = document.querySelector('.u-sheet-in'), scrim = document.querySelector('.u-scrim');
  const held = (e) => e.getAnimations().map((a) => a.animationName + ':' + a.playState);
  const r = el.getBoundingClientRect(), s = getComputedStyle(el);
  return { sheet: held(el), scrim: held(scrim), opacity: s.opacity, scrimOpacity: getComputedStyle(scrim).opacity, x: r.x, y: r.y, w: r.width, h: r.height, wide: innerWidth, high: innerHeight };
})()`;
/** The ways in begun from here on, by name (a CSS animation says so as it starts). */
const HEAR = `(globalThis.__ways = [], document.addEventListener('animationstart', (e) => e.target.matches?.('.u-sheet-in, .u-scrim') && __ways.push(e.animationName), true), true)`;

for (const [surface, s] of Object.entries(SURFACES))
  test(`${surface}: the sheet comes in with its motion, and nothing of it is held once it has run`, { timeout: 170_000 }, async (t) => {
    const app = await openOn(surface, { signal: t.signal });
    try {
      await toSettings(app);
      await app.run(HEAR);
      await openSheet(app);
      assert.deepEqual((await app.run("__ways")).sort(), [s.rise, "u-fade"].sort(), "it still comes in, and its scrim with it");
      const at = await app.run(AT_REST);
      assert.deepEqual([at.sheet, at.scrim], [[], []], "nothing held");
      assert.deepEqual([at.opacity, at.scrimOpacity], ["1", "1"]);
      if (s.rise === "u-up") assert.ok(Math.abs(at.y + at.h - at.high) < 1 && at.x === 0 && at.w === at.wide, `it stands at the foot: ${J(at)}`);
      else assert.ok(Math.abs(at.x + at.w / 2 - at.wide / 2) < 1 && Math.abs(at.y + at.h / 2 - at.high / 2) < 1, `it stands in the middle: ${J(at)}`);

      // Closed and opened again in the same page: the same.
      await closeSheet(app);
      await openSheet(app);
      const again = await app.run(AT_REST);
      assert.deepEqual([again.sheet, again.scrim], [[], []], "nothing held the second time");
      assert.deepEqual([again.x, again.y, again.w, again.h], [at.x, at.y, at.w, at.h], "it stands where it stood");

      // Less motion asked: there at once, in the same place.
      await closeSheet(app);
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
      await app.run("(__ways.length = 0, true)");
      await openSheet(app);
      const still = await app.run(AT_REST);
      assert.deepEqual(await app.run("__ways"), [], "no way in under less motion");
      assert.deepEqual([still.x, still.y, still.w, still.h], [at.x, at.y, at.w, at.h]);
    } finally {
      await app.close();
    }
  });

for (const surface of Object.keys(SURFACES))
  test(`${surface}: the picture shows the open sheet, ${N} openings with every core busy`, { timeout: Math.max(170_000, N * 60_000) }, async (t) => {
    const app = await openOn(surface, { signal: t.signal });
    const rest = busy();
    try {
      const missed = [];
      for (let n = 0; n < N; n++) {
        await toSettings(app);
        await openSheet(app);
        await sleep(500);
        const { missing, share, drawn, at } = await seen(app);
        assert.ok(drawn >= DRAWN, `opening ${n}: the check itself sees the sheet once drawn again (${drawn}%)`);
        if (missing > MISSING) missed.push({ n, missing, share, held: at.held });
      }
      assert.deepEqual(missed, [], "openings whose sheet was not on the screen");

      // The check itself: the same sheet spoiled on purpose is told from one that is drawn.
      const { at } = await look(app);
      for (const [how, css] of Object.entries(SPOILED)) {
        await app.run(`(document.head.append(Object.assign(document.createElement('style'), { id: 'spoiled', textContent: ${J(css)} })), true)`);
        await sleep(300);
        const share = painted(await picture(app), at);
        assert.ok(share < DRAWN, `${how}: the check tells it from a drawn sheet (${share}%)`);
        await app.run("(document.getElementById('spoiled').remove(), true)");
      }
    } finally {
      rest();
      await app.close();
    }
  });
