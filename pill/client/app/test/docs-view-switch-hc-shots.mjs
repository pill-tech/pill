// The Edit | Pages switch of a Word file in Windows' High Contrast (`forced-colors: active`), in the running app: a pressed
// tool scrolled half past the pinned switch's end, before (this change's rule taken out of the page) and after. 834×1194,
// 1280×800 and 1440×900 under a mouse, dark and light, left to right (834 right to left too); 834×1194 and 390×844 under a
// finger, where nothing is pinned; and 834 without High Contrast, as the control. Each `-near` is the strip's end, 6 times
// as large. A window whose strip holds no pressed tool that passes under the switch is taken at rest, and says so.
//
//   CHROME=… node test/docs-view-switch-hc-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { seedShowcase } from "../demo/deliverables-showcase.mjs";
import { media } from "./high-contrast-forced-colors-shots.mjs";
import { awayFromFiles, still } from "./minimal-chrome-probe.mjs";
import { reloaded } from "./office-menu-bars-probe.mjs";
import { MAIN, PRESSED, ROOM, STRIP, WORDS, scrollStrip } from "./docs-view-switch-pin-probe.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "docs-view-switch-hc-shots");
mkdirSync(out, { recursive: true });
const SCREENS = [
  { name: "834-mouse", width: 834, height: 1194 },
  { name: "834-mouse-rtl", width: 834, height: 1194, rtl: true },
  { name: "834-mouse-control", width: 834, height: 1194, forced: false },
  { name: "1280-desktop", width: 1280, height: 800 },
  { name: "1440-desktop", width: 1440, height: 900 },
  // Under a finger, last: Chrome drops the launch flags' mouse once touch emulation has been on.
  { name: "834-tablet", width: 834, height: 1194, finger: true },
  { name: "390-phone", width: 390, height: 844, finger: true },
];
/** This change's rule out of the page's sheets, wherever it is nested: how many went. */
const BEFORE = `(() => {
  let gone = 0;
  const walk = (of) => { for (let i = of.cssRules.length - 1; i >= 0; i--) { const r = of.cssRules[i]; if (r.selectorText?.includes(".dlv-office-viewswitch::after") && r.style.forcedColorAdjust === "none") { of.deleteRule(i); gone++; } else if (r.cssRules?.length) walk(r); } };
  for (const s of document.styleSheets) walk(s);
  return gone;
})()`;

const app = await openApp({ width: 834, height: 1194, hover: true });
const faults = [];
let taken = 0;
try {
  const w = await seedShowcase(app.hub, { log: () => {} });
  const mouse = (type, [x, y], more = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, ...more });
  const shot = async (name, clip) => {
    const { data } = await app.send("Page.captureScreenshot", { format: "png", ...(clip ? { clip } : {}) });
    writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
    taken++;
  };
  for (const { name, width, height, rtl = false, finger = false, forced = true } of SCREENS)
    for (const mode of ["ink", "paper"]) {
      const id = `${name}-${mode === "ink" ? "dark" : "light"}`;
      try {
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode === "ink" ? "dark" : "light")}), true)`);
        await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
        await app.send("Emulation.setEmulatedMedia", { features: media({ finger, mode, forced }) });
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
        await reloaded(app);
        await awayFromFiles(app);
        if (rtl) await app.run(`(document.documentElement.dir = "rtl", true)`);
        await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.files.docx.deliverable)} } })`);
        await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-office-viewswitch`)}) && !!${WORDS}`, 45_000);
        await app.run(`document.fonts.ready.then(() => true)`);
        if (finger) {
          // A finger's strip is its own scroller: its far end, where the switch is. Scrolled there at each read until it has no
          // more past it: a tool that comes in late makes it longer, and `Pages` was cut by the strip's fade.
          const v = await still(app, `(() => {
            const sw = document.querySelector(${J(`${MAIN} .dlv-office-viewswitch`)}), row = sw.closest("[data-strip]"), rtl = getComputedStyle(row).direction === "rtl";
            row.scrollLeft = (rtl ? -1 : 1) * row.scrollWidth;
            const b = row.getBoundingClientRect(), s = sw.getBoundingClientRect();
            return { position: getComputedStyle(sw).position, more: row.hasAttribute("data-more"), room: Math.round((rtl ? s.left - b.left : b.right - s.right) * 10) / 10 };
          })()`, { ok: (x) => !!x && !x.more, what: id, reads: 6, ms: 20_000 });
          if (v.position === "sticky") faults.push(`${id}: pinned under a finger`);
          if (v.room < ROOM - 0.5) faults.push(`${id}: ${v.room}px after the switch at the strip's far end, ${ROOM} expected`);
          await shot(id);
          console.log(`SHOT ${id} ${J(v)}`);
          continue;
        }
        const word = await still(app, WORDS, { what: `${id}: the words`, reads: 4 });
        await mouse("mousePressed", word, { button: "left", buttons: 1, clickCount: 1 });
        await mouse("mouseReleased", word, { button: "left", clickCount: 1 });
        await mouse("mouseMoved", [Math.round(width / 2), height - 90]);
        await still(app, STRIP, { scope: `${MAIN} .dlv-docs-head`, what: id, reads: 8 });
        const [tool] = await app.run(PRESSED);
        if (tool) await app.run(scrollStrip(tool.at));
        const v = await still(app, STRIP, { ok: (x) => !!x && (!tool || Math.abs(x.scrollLeft - tool.at) <= 1), scope: `${MAIN} .dlv-docs-head`, what: id, reads: 4 });
        const near = { x: v.cover.x - (rtl ? 0 : 40), y: v.cover.y, width: v.cover.w + 40, height: v.cover.h, scale: 3 };
        await shot(`${id}-after`);
        await shot(`${id}-after-near`, near);
        if (forced) {
          const gone = await app.run(BEFORE);
          if (gone !== 1) faults.push(`${id}: ${gone} rules taken out for the picture before, 1 expected`);
          await still(app, STRIP, { scope: `${MAIN} .dlv-docs-head`, what: `${id}, before`, reads: 4 });
          await shot(`${id}-before`);
          await shot(`${id}-before-near`, near);
        }
        console.log(`SHOT ${id} ${J({ pressed: tool ?? null, scrollWidth: v.scrollWidth, clientWidth: v.clientWidth, under: v.under, ground: v.ground, position: v.position })}`);
      } catch (e) {
        faults.push(`${id}: ${String(e?.message ?? e)}`);
      }
    }
} finally {
  await app.close();
}
for (const f of faults) console.log(`FAULT ${f}`);
console.log(`docs-view-switch-hc-shots: ${taken} pictures, ${faults.length} faults`);
process.exit(faults.length ? 1 : 0);
