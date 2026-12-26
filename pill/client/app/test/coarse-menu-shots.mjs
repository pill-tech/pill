// Pictures of the sidebar's project menu open over its ranked Outcomes (UI Quality Gate L2/L3): the menu's rows (44px
// under a finger, 32 with a mouse) and each outcome row's Copy ID clear of its title's words and its rank. Desktop
// 1440x900 (mouse), tablet 834x1194 and phone 390x844 (touch, coarse pointer), Ink (dark) and Paper (light), the rich
// seed. Not a test: what each picture measured is written to notes.txt beside it.
// CHROME=… node test/coarse-menu-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/coarse-menu");
mkdirSync(out, { recursive: true });
const notes = [];
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));

/** The menu's rows, and each outcome row's Copy ID against its title's ink and its rank (overlap in px, 0 is clear). */
const measure = `(() => {
  const box = (e) => e.getBoundingClientRect();
  const cut = (a, b) => Math.max(0, Math.min(a.right, b.right) - Math.max(a.left, b.left)) * (Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 0 ? 1 : 0);
  const menu = [...document.querySelectorAll('[role=menu] .mi')].map((m) => [m.textContent.trim(), Math.round(box(m).height)]);
  const rows = [...document.querySelectorAll('.col ol.ord > li.og.cpw')].map((li) => {
    const c = li.querySelector(':scope > .cpr'), t = li.querySelector(':scope > .row .one'), g = li.querySelector(':scope > .ogh .og-n');
    const shown = c && getComputedStyle(c).display !== 'none' && getComputedStyle(c).opacity !== '0';
    const g2 = document.createRange(); g2.selectNodeContents(t);
    const ink = [...g2.getClientRects()].filter((x) => x.width > 0);
    const cb = c ? box(c) : null;
    // The icon's drawn 16px inside the 44 target: what the eye sees overlapping the words.
    const icon = c?.querySelector('svg, .ic');
    const ib = icon ? box(icon) : cb;
    return {
      name: t.textContent.trim().slice(0, 28), copy: !!shown,
      overText: shown ? Math.round(Math.max(0, ...ink.map((x) => cut(ib, x)))) : 0,
      overRank: shown && g ? Math.round(cut(ib, box(g))) : 0,
    };
  });
  return { menu, rows };
})()`;

for (const [device, width, height] of [
  ["desktop", 1440, 900],
  ["tablet", 834, 1194],
  ["phone", 390, 844],
]) {
  const touch = device !== "desktop";
  const app = await openApp({ width, height, rich: true, hover: !touch });
  try {
    if (device === "phone") await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
    else await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const project = app.world.projects[0];
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
      if (touch) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }] });
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`document.querySelectorAll('.col ol.ord > li.og.cpw').length > 0`, 15_000);
      await wait(600);
      // The outcomes alone first (on a phone the menu covers them), then the menu open over them.
      const rowsOnly = await app.run(measure);
      await app.shot(join(out, `${device}-${width}x${height}${touch ? "-coarse" : ""}-${mode}-outcomes.png`));
      await app.run(`document.querySelector('.pj [data-slot=menu-trigger], .pj .ib').click()`);
      await app.until(`document.querySelectorAll('[role=menu] .mi').length === ${device === "phone" ? 7 : 8}`, 10_000);
      await wait(400);
      const m = await app.run(measure);
      await app.shot(join(out, `${device}-${width}x${height}${touch ? "-coarse" : ""}-${mode}-menu.png`));
      await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);
      notes.push(`${device} ${mode}: menu=${J(m.menu)} outcomes=${J(rowsOnly.rows)}`);
    }
  } catch (e) {
    notes.push(`${device}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), notes.join("\n") + "\n");
console.log(notes.join("\n"));
