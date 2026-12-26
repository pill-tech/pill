#!/usr/bin/env node
// The real app with the icon system in it, beside the app without it: `pill/client/app` served by a real hub with the
// realistic demo workspace, on a desktop (1440×900) and a phone (390×844), dark and light.
//
//   CHROME=... node assets/brand/icon-system/tools/app-shots.mjs --out <dir> --after <dist> [--before <dist>]
//
// Each build has its own hub and browser, so the two run side by side.

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const { openApp } = await import(join(ROOT, "pill/client/app/test/browser.mjs"));
const arg = (n) => (process.argv.includes(n) ? process.argv[process.argv.indexOf(n) + 1] : null);
const OUT = resolve(arg("--out"));
mkdirSync(OUT, { recursive: true });
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const notes = [];

const page = (kind, more = {}) => ({ project: true, screen: { kind, ...more } });
const home = (kind, more = {}) => ({ project: null, screen: { kind, ...more } });
const DESKTOP = [["project", page("overview")], ["inbox", home("needs")], ["wiki", page("wiki")], ["files", home("files")], ["vault", home("settings-page", { area: "vault" })], ["deliverables", home("deliverables")], ["empty", page("deliverables")], ["places", home("settings-page", { area: "places" })]];
const TABLET = [["project", page("overview")], ["inbox", home("needs")], ["vault", home("settings-page", { area: "vault" })]];
const PHONE = [["project", page("none")], ["inbox", home("needs")], ["more", home("none"), `[...document.querySelectorAll('.u-dock-b')].find((b) => b.dataset.tab === 'more')?.click()`], ["settings", home("settings-page")]];

const ALIGN = `(() => {
  const bad = [], mid = (r) => (r.top + r.bottom) / 2, seen = (r) => r.width > 0 && r.bottom > 0 && r.top < innerHeight;
  for (const svg of document.querySelectorAll('.row>.one>.nvi, .hf>.nvi, .us-side-row>.u-ic, .us-row-l>.u-ic, .u-more-l button>.u-ic:first-child')) {
    const r = svg.getBoundingClientRect(), id = svg.querySelector('use')?.getAttribute('href');
    if (!seen(r)) continue;
    const range = document.createRange(), host = svg.closest('.one, .hf, .us-side-row, .us-row, button');
    const words = [...document.createTreeWalker(host, 4) && (function* (w) { while (w.nextNode()) yield w.currentNode; })(document.createTreeWalker(host, 4))].find((n) => n.data.trim() && !n.parentElement.closest('.sr'));
    if (!words) continue;
    range.selectNodeContents(words);
    const t = range.getBoundingClientRect(), gap = t.left - r.right;
    if (Math.abs(mid(r) - mid(t)) > 1.5) bad.push(id + ' is ' + (mid(r) - mid(t)).toFixed(1) + 'px off its words');
    if (r.width > 22) bad.push(id + ' is ' + r.width + 'px wide');
    if (gap < 4 || gap > 20) bad.push(id + ' stands ' + gap.toFixed(1) + 'px from its words');
  }
  for (const b of document.querySelectorAll('.u-dock-b')) if (b.dataset.tab !== 'new' && seen(b.getBoundingClientRect()) && !(b.querySelector('span')?.getBoundingClientRect().height > 8)) bad.push('the dock lost ' + b.dataset.tab);
  for (const w of document.querySelectorAll('.hf>.one, .us-side-row>span')) if (seen(w.getBoundingClientRect()) && w.scrollWidth > w.clientWidth + 1) bad.push('"' + w.textContent.trim() + '" is cut short');
  return [...new Set(bad)];
})()`;

async function run(tag, dist) {
  const app = await openApp({ width: 1440, height: 900, hover: true, quiet: true, realistic: true, dist: resolve(dist), scale: 2 });
  const base = `http://127.0.0.1:${app.port}/`;
  try {
    for (const [frame, w, h, list] of [["desktop", 1440, 900, DESKTOP], ["tablet", 834, 1194, TABLET], ["phone", 390, 844, PHONE]]) {
      const phone = frame === "phone", finger = frame !== "desktop";
      await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: finger });
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const [mode, theme] of [["ink", "dark"], ["paper", "light"]]) {
        await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : "?mode=ink"}` });
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        // The demo's dense project: outcomes, pinned and settled discussions, roles and a nested wiki.
        const project = app.world?.realistic?.projects?.["Billing Engine"] ?? null;
        if (!project) notes.push(`${tag}: no Billing Engine in the demo's world`);
        for (const [name, to, then] of list) {
          await app.run(`__pill.go(${J({ ...to, project: to.project ? project : null })})`);
          await sleep(500);
          if (then) await app.run(then).catch((e) => notes.push(`${tag} ${frame} ${name}: ${e.message.slice(0, 160)}`));
          await sleep(700);
          const { data } = await app.send("Page.captureScreenshot", { format: "png" });
          writeFileSync(join(OUT, `${frame}-${name}-${theme}-${tag}.png`), Buffer.from(data, "base64"));
          // An icon stands on its words' middle line, at the size it was given, and the dock keeps its words.
          const off = tag === "after" ? await app.run(ALIGN) : [];
          for (const o of off) notes.push(`${frame} ${name} ${theme}: ${o}`);
        }
        // Every icon on screen that names a symbol the sprite does not hold draws nothing: there must be none.
        const lost = await app.run(`[...new Set([...document.querySelectorAll('svg use')].map((u) => u.getAttribute('href')).filter((h) => h?.startsWith('#') && !document.getElementById(h.slice(1))))]`);
        if (lost.length) notes.push(`${tag} ${frame} ${theme}: no symbol for ${lost.join(" ")}`);
      }
    }
  } finally {
    await app.close?.();
  }
}
const done = await Promise.allSettled([["before", arg("--before")], ["after", arg("--after")]].filter(([, d]) => d).map(([t, d]) => run(t, d)));
for (const d of done) if (d.status === "rejected") notes.push(String(d.reason?.stack ?? d.reason).slice(0, 900));
console.log(notes.length ? `notes:\n${[...new Set(notes)].join("\n")}` : "no notes: every icon has its symbol, its size and its line");
process.exit(done.some((d) => d.status === "rejected") ? 1 : 0);
