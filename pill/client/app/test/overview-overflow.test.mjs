// No overview scrolls sideways (itm_01MAGNNACKGQ63BBJDH67ZJP35): Home's and a project's, on a phone, a tablet and a
// computer, in panes from 400px up, Ink and Paper, left to right and right to left. On an iPhone Home's
// overview ran 8px past the screen, and iOS let a finger drag it far further: an answer under its words was pushed in
// 40px and still as wide as the row less 16.
//
// What is seeded, measured and held is overview-overflow-seed.mjs's, shared with the WebKit run beside this one.
// Measured, never masked: a scrollWidth counts what a box clips.
// OVERVIEW_DIST serves another build (the control: origin/main's, which must fail here); OVERVIEW_SHOTS=<folder> keeps
// a picture of each screen on each device, and of two narrow panes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { DRAWN, MEASURE, OVERLAY, SCREENS, SHAPE, seedOverviews, wrongs } from "./overview-overflow-seed.mjs";

const J = JSON.stringify;
const DIST = process.env.OVERVIEW_DIST ? resolve(process.env.OVERVIEW_DIST) : "";
const SHOTS = process.env.OVERVIEW_SHOTS ? resolve(process.env.OVERVIEW_SHOTS) : "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

// What points, said as Chrome starts (over CDP it takes no `any-hover`): 1 none, 2 a finger or a hover, 4 a mouse.
const points = (hover, anyHover, pointer, anyPointer) => [`--blink-settings=primaryHoverType=${hover},availableHoverTypes=${anyHover},primaryPointerType=${pointer},availablePointerTypes=${anyPointer}`];
const POINTERS = [
  {
    name: "finger",
    chrome: points(1, 1, 2, 2),
    hover: false,
    coarse: true,
    devices: [
      { name: "phone-320", width: 320, height: 568, mobile: true },
      { name: "phone-360", width: 360, height: 800, mobile: true },
      { name: "phone-375", width: 375, height: 667, mobile: true },
      { name: "phone", width: 390, height: 844, mobile: true },
      { name: "phone-max", width: 440, height: 956, mobile: true },
      { name: "phone-landscape", width: 667, height: 375, mobile: true },
      { name: "tablet", width: 834, height: 1194 },
      { name: "tablet-landscape", width: 1194, height: 834 },
    ],
  },
  {
    name: "finger and trackpad",
    chrome: points(1, 2, 2, 6),
    hover: true,
    coarse: true,
    devices: [
      { name: "tablet-trackpad", width: 834, height: 1194 },
      { name: "tablet-trackpad-landscape", width: 1194, height: 834 },
    ],
  },
  { name: "mouse", chrome: points(2, 2, 4, 4), hover: true, coarse: false, devices: [{ name: "desktop", width: 1440, height: 900 }, { name: "window", width: 480, height: 800 }], sweep: true },
];
// Each side of every width the overview changes at: its list at 440 and 560, and the pane at 848, where Copy ID has its own room.
const PANES = [400, 456, 480, 580, 600, 700, 799, 801, 815, 832, 846, 850, 900];

for (const p of POINTERS)
  test(`no overview scrolls sideways, whatever its rows say: ${p.name}`, { timeout: 600_000 }, async (t) => {
    const app = await openApp({ bare: true, chrome: p.chrome, signal: t.signal, ...(DIST ? { dist: DIST } : {}) });
    try {
      const s = seedOverviews(app.hub);
      const failures = [];
      const load = async (d, mode) => {
        await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: !!d.mobile });
        await app.send("Page.navigate", { url: "about:blank" });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
        await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.app.r27')`, 30_000);
        await app.run(OVERLAY(s));
        return app.run(`!!document.querySelector('.app.phn')`);
      };
      const look = async (where, screen, dir, pane) => {
        await app.run(`(__pill.go(${J(screen.go)}), true)`);
        await app.until(DRAWN(screen), 20_000).catch(async (e) => {
          throw new Error(`${where}: not drawn: ${await app.run(`document.querySelector('.app.r27')?.innerText.slice(0, 1500)`)}`, { cause: e });
        });
        await app.run(SHAPE(dir, pane));
        const m = await app.run(MEASURE);
        assert.deepEqual([m.hover, m.coarse], [p.hover, p.coarse], `${where}: the pointer is ${p.name}`);
        // Redesigned, a finger's rows have none, with a trackpad beside it or not: its handle stands at their end.
        if (screen.outcomes) (m.v2 ? assert.equal(m.copies, p.coarse || m.phone ? 0 : screen.outcomes, `${where}: each outcome's Copy ID with a mouse alone`) : m.phone || assert.equal(m.copies, p.hover ? screen.outcomes : 0, `${where}: each outcome's Copy ID with a pointer that hovers, none under a finger alone`));
        for (const w of wrongs(m)) failures.push(`${where} (pane ${m.pane}, list ${m.list}): ${w}`);
        // Its other lists of now, each in turn.
        for (let i = 1; m.v2 && i < (await app.run(`document.querySelectorAll('.nb-seg > button').length`)); i++) {
          await app.run(`(document.querySelectorAll('.nb-seg > button')[${i}].click(), new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
          for (const w of wrongs(await app.run(MEASURE))) if (!/long answer beside/.test(w)) failures.push(`${where}, list ${i + 1} (pane ${m.pane}, list ${m.list}): ${w}`);
        }
        return m;
      };
      for (const d of p.devices)
        for (const mode of ["ink", "paper"]) {
          const phone = await load(d, mode);
          for (const dir of ["ltr", "rtl"])
            for (const screen of SCREENS(s, phone)) {
              await look(`${d.name} ${mode} ${dir} ${screen.name}`, screen, dir, 0);
              if (SHOTS) await app.shot(join(SHOTS, `${d.name}-${screen.name}-${mode}${dir === "rtl" ? "-rtl" : ""}.png`));
            }
        }
      if (p.sweep) {
        await load(p.devices[0], "ink");
        for (const pane of PANES)
          for (const dir of ["ltr", "rtl"])
            for (const screen of SCREENS(s, false)) {
              const m = await look(`desktop pane ${pane} ${dir} ${screen.name}`, screen, dir, pane);
              assert.equal(m.pane, pane, "the pane is as wide as asked");
              if (SHOTS && (pane === 400 || pane === 815)) await app.shot(join(SHOTS, `desktop-pane-${pane}-${screen.name}-ink${dir === "rtl" ? "-rtl" : ""}.png`));
            }
      }
      assert.deepEqual(failures, [], `${failures.length} wrong:\n${failures.join("\n")}`);
    } finally {
      await app.close();
    }
  });
