// The Deliverables Library held to the layout lint's own floors (test/layout-lint.mjs, whose walk never opens it): no
// sideways overflow, finger targets, text and icon contrast, spacing, words. Grid and List, on a desktop with a mouse, a
// tablet and a phone with a finger, Dark and Light, read at each screenful from the top to the end. The list alone, too,
// on a hub that does not offer the grid (`deliverables_library_v2`).

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { GRID_OFF, GRID_ON, seedLibrary } from "./deliverables-library-seed.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { AUDIT_EXPR, COPY_FLOOR, FLOORS_EXPR, GLOSSARY_FLOOR, UUX_EXPR, settleAnimations } from "./layout-lint.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const apps = {};
// The apps outlive `before`, whose own signal node:test never aborts: `after` aborts this one.
const stop = new AbortController();
before(async () => {
  for (const [hub, env] of [["grid", GRID_ON], ["list alone", GRID_OFF]]) {
    const app = await withHubEnv(env, () => openApp({ width: 1440, height: 900, webgl: true, hover: true, signal: stop.signal }));
    apps[hub] = { app };
    apps[hub].world = await seedLibrary(app.hub);
  }
});
after(async () => {
  for (const { app } of Object.values(apps)) await app.close();
  stop.abort();
});

const SCROLLER = `(() => { let s = document.querySelector(".dlx-c, .dlx-r"); while (s && !(s.scrollHeight > s.clientHeight + 40 && /auto|scroll/.test(getComputedStyle(s).overflowY))) s = s.parentElement; return s ?? document.scrollingElement; })()`;
const UNDRAWN = `[...document.querySelectorAll(".dlx-show:not([data-drawn])")].filter((e) => { const r = e.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight; }).length`;
const asList = (v) => (Array.isArray(v) ? v : (v?.issues ?? []));

for (const [hub, views] of [["grid", ["Grid", "List"]], ["list alone", ["List"]]])
  for (const [name, width, height, finger] of [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]])
    for (const mode of ["dark", "light"])
      test(`${hub}, ${name}, ${mode}: every floor holds, ${views.join(" and ").toLowerCase()}, top to end`, async () => {
        const { app, world } = apps[hub];
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
        if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), localStorage.removeItem("pill.deliverables.view"), true)`);
        await app.send("Page.reload", { ignoreCache: false });
        await sleep(400);
        await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
        await app.run(`__pill.go({ project: ${J(world.project)}, screen: { kind: "deliverables" } })`);
        await app.until(`document.querySelectorAll(".dlx-c, .dlx-r").length >= 30`, 20_000);
        const found = new Set();
        for (const view of views) {
          await app.run(`(document.querySelector('.dlx-vw button[aria-label="${view}"]')?.click(), ${SCROLLER}.scrollTop = 0, true)`);
          await app.until(`!!document.querySelector(${J(view === "Grid" ? ".dlx-c" : ".dlx-r")})`, 5_000);
          // Each target whose tap area an edge cut at some screenful, less those another measured whole.
          const cut = new Map(), whole = new Set();
          for (let at = 0; at < 40; at++) {
            await app.until(`${UNDRAWN} === 0`, 60_000);
            await settleAnimations(app);
            for (const [rule, expr] of [["layout", AUDIT_EXPR], ["floors", FLOORS_EXPR(finger)], ["uux", UUX_EXPR], ["copy", COPY_FLOOR], ["glossary", GLOSSARY_FLOOR]]) {
              const told = await app.run(expr);
              for (const f of asList(told)) found.add(`${view} ${rule}: ${typeof f === "string" ? f : J(f).slice(0, 400)}`);
              for (const k of told?.taps?.measured ?? []) whole.add(k);
              for (const c of told?.taps?.cut ?? []) cut.set(c.key, c.detail);
            }
            const more = await app.run(`(() => { const s = ${SCROLLER}; const was = s.scrollTop; s.scrollTop += s.clientHeight * 0.8; return s.scrollTop > was + 1; })()`);
            if (!more) break;
            await sleep(150);
          }
          for (const [k, detail] of cut) if (!whole.has(k)) found.add(`${view} floors: ${detail}`);
        }
        assert.deepEqual([...found], []);
      });
