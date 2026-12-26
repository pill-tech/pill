// Pictures of Settings' Back named by the page it goes to, for looking at by eye (the Step 3 visual audit), each checked
// as it is taken (N1, M1 of #36130): a page of Models opened from Claude Code, OpenCode and pill-router says "Back to
// Claude Code", "Back to OpenCode", "Back to pill-router" (the page's own title, never the address's "Claude code",
// "Opencode", "Router"), on the page's Back and the sidebar's; with the sidebar header's Back on screen, none beside
// "Settings" (owner sign-off: one Back), whose name then starts where the rows' words do. And Models opened cold (a link
// straight to it, nothing behind): no header Back, the list's own Back beside "Settings"; and the iPad's narrowest
// column (180), where the header still draws its Back and the list has none. Desktop 1440x900 with a mouse,
// tablet 834x1194 and phone 390x844 with a finger, Ink and Paper.
//
// A real hub (demo/run.mjs) with OpenCode added and pill-router connected to a stand-in (pill-router.test.mjs).
//
// CHROME=… node test/settings-back-shots.mjs <folder>
// Writes <folder>/*.png, manifest.json and manifest.md; exits 1 when a check failed.

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]);
const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms = 400) => new Promise((r) => setTimeout(r, ms));

const VIEWPORTS = [
  { name: "1440x900", width: 1440, height: 900, finger: false },
  { name: "834x1194-coarse", width: 834, height: 1194, finger: true },
  { name: "390x844-coarse", width: 390, height: 844, finger: true },
];
const MODES = ["ink", "paper"];
const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
const pageBack = `document.querySelector('.us-page .u-bar-back')?.getAttribute('aria-label') ?? ''`;
/** A control's name while it is on screen (it takes up room), else "": what is drawn but hidden says nothing. */
const onScreen = (sel) => `(() => { const e = document.querySelector(${J(sel)}); return e && e.getClientRects().length > 0 ? e.getAttribute('aria-label') ?? '' : ''; })()`;
const sideBack = onScreen("header.sh .sh-back");
/** The list of areas' own Back, beside "Settings" (desktop and iPad). */
const listBack = onScreen(".us-side .us-side-name .u-ib");
/** "Settings" and the first row's words: where each starts, or null without the list. */
const starts = `(() => {
  const h = document.querySelector('.us-side .us-side-name > h2');
  const w = document.querySelector('.us-side .us-side-row > .u-ic');
  if (!h || !w) return null;
  const r = document.createRange();
  r.selectNodeContents(h);
  return { name: Math.round(r.getBoundingClientRect().left), row: Math.round(w.getBoundingClientRect().left) };
})()`;
const at = (...path) => ({ project: null, screen: { kind: "settings-page", area: "models", path } });
// The pages a Back is checked from: where it was opened, its title there, and the Back it should name.
const FROM = [
  { name: "claude-code", path: ["claude-code"], title: "Claude Code", not: "Claude code" },
  { name: "opencode", path: ["opencode"], title: "OpenCode", not: "Opencode" },
  { name: "pill-router", path: ["provider", "router"], title: "pill-router", not: "Router" },
];

const manifest = [];
const failures = [];

/** A stand-in pill-router: `/v1/capabilities` as pill-router answers it, any other path 404 (pill-router.test.mjs). */
const router = await new Promise((done) => {
  const caps = { service: "pill-router", version: "0.2.0", auth: { data_plane_protected: false }, grant_brokers: { antigravity: { available: false } }, models: [{ id: "kimi-k2.5", wires: ["openai_responses", "openai_chat"], recommended_harnesses: ["opencode"] }] };
  const server = createServer((req, res) => {
    res.writeHead(req.url === "/v1/capabilities" ? 200 : 404, { "content-type": "application/json" });
    res.end(req.url === "/v1/capabilities" ? J(caps) : "{}");
  });
  server.listen(0, "127.0.0.1", () => done({ url: `http://127.0.0.1:${server.address().port}`, close: () => server.close() }));
});
const app = await openApp({ width: 1440, height: 900, hover: true });
try {
  cmd(app.hub, "harness.add", { name: "opencode", version: "1" });
  let connected = false;
  for (const vp of VIEWPORTS) {
    for (const mode of MODES) {
      const tag = `${vp.name}-${mode}`;
      for (const from of FROM) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: vp.width, height: vp.height, deviceScaleFactor: 2, mobile: vp.width <= 600 });
        await app.send("Emulation.setTouchEmulationEnabled", vp.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/settings/models` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && ${title} === 'Models'`, 30_000);
        await app.send("Emulation.setEmulatedMedia", { features: vp.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [{ name: "hover", value: "hover" }, { name: "pointer", value: "fine" }] });
        if (!connected) {
          await app.run(`__pill.the().send("pill_router.connect", { url: ${J(router.url)} }).answer.then((a) => a.ok !== false)`);
          connected = true;
        }
        // Models, then the page it is opened from, then Model prices from there: Back names the page before.
        await app.run(`__pill.go(${J(at(...from.path))}), true`);
        await app.until(`${title} === ${J(from.title)}`, 20_000);
        await wait(300);
        await app.run(`__pill.go(${J(at("prices"))}), true`);
        await app.until(`${title} === 'Model prices'`, 15_000);
        await wait(700);
        const file = `back-to-${from.name}-${tag}.png`;
        await app.shot(join(out, file));
        const f = { page: await app.run(pageBack), side: await app.run(sideBack), list: await app.run(listBack), at: await app.run(starts), overflow: await app.run(`document.documentElement.scrollWidth > innerWidth + 1`) };
        const want = `Back to ${from.title}`;
        const failed = [];
        if (f.page !== want) failed.push(`the page's Back says ${J(f.page)}, not ${J(want)}`);
        // The sidebar's Back: on a desktop and an iPad only (the phone has none).
        if (f.side && f.side !== want) failed.push(`the sidebar's Back says ${J(f.side)}, not ${J(want)}`);
        if ([f.page, f.side].some((s) => s.includes(from.not) && from.not !== from.title)) failed.push(`Back says the address's ${J(from.not)}`);
        if (f.overflow) failed.push("the page overflows sideways");
        // One Back: with the header's on screen, none beside "Settings", which lines up with the rows' words; with the
        // list on screen (desktop and iPad), exactly one of the two.
        if (f.side && f.list) failed.push(`a second Back beside Settings (${J(f.list)})`);
        if (vp.width > 600 && !f.side && !f.list) failed.push("no Back on screen in the sidebar");
        if (f.side && f.at && Math.abs(f.at.name - f.at.row) > 1) failed.push(`Settings starts at ${f.at.name}, the rows' words at ${f.at.row}`);
        manifest.push({ route: `Settings > Models > ${from.title} > Model prices`, viewport: vp.name, theme: mode, file, back: f.page, sidebarBack: f.side, listBack: f.list, failed });
        for (const w of failed) failures.push(`${from.name} [${tag}]: ${w}`);
        console.log(`${failed.length ? "FAIL" : "ok  "} ${from.name} [${tag}] page=${J(f.page)} sidebar=${J(f.side)} list=${J(f.list)}${failed.length ? `: ${failed.join("; ")}` : ""}`);
      }
      // Models opened cold, straight from a link: nothing behind, so no header Back and the list's own beside
      // "Settings" (desktop and iPad; the phone draws no list beside the page).
      if (vp.width > 600) {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&cold=${tag}#/settings/models` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && ${title} === 'Models' && !!document.querySelector('.us-side .us-side-name > h2')`, 30_000);
        await wait(700);
        const file = `settings-cold-${tag}.png`;
        await app.shot(join(out, file));
        const f = { side: await app.run(sideBack), list: await app.run(listBack) };
        const failed = [];
        if (f.side) failed.push(`opened cold, the header has a Back (${J(f.side)})`);
        if (f.list !== "Back to Home") failed.push(`the list's Back says ${J(f.list)}, not "Back to Home"`);
        manifest.push({ route: "Settings > Models (opened cold)", viewport: vp.name, theme: mode, file, back: "", sidebarBack: f.side, listBack: f.list, failed });
        for (const w of failed) failures.push(`cold [${tag}]: ${w}`);
        console.log(`${failed.length ? "FAIL" : "ok  "} cold [${tag}] sidebar=${J(f.side)} list=${J(f.list)}${failed.length ? `: ${failed.join("; ")}` : ""}`);
      }
      // An iPad Pro on its side (1366x1024, a finger, no tablet gap) with the column at its narrowest (180): the header
      // (about 204) still draws its Back, so the list has none beside "Settings", with history behind.
      if (vp.finger && vp.width > 600) {
        const tag = `1366x1024-coarse-${mode}`;
        await app.send("Emulation.setDeviceMetricsOverride", { width: 1366, height: 1024, deviceScaleFactor: 2, mobile: false });
        await app.run(`(localStorage.setItem('pill.sidebar.width.v1', '180'), true)`);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&narrow=${tag}#/` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col')`, 30_000);
        await app.run(`__pill.go(${J({ project: null, screen: { kind: "settings-page", area: "models" } })}), true`);
        await app.until(`${title} === 'Models' && Math.round(document.querySelector('.app.r27 > .col')?.getBoundingClientRect().width ?? 0) === 180 && !!document.querySelector('header.sh .sh-back')`, 20_000);
        await wait(700);
        const file = `settings-narrow-${tag}.png`;
        await app.shot(join(out, file));
        const f = { side: await app.run(sideBack), list: await app.run(listBack) };
        const failed = [];
        if (f.side !== "Back to Home") failed.push(`the narrow header's Back says ${J(f.side)}, not "Back to Home"`);
        if (f.list) failed.push(`a second Back beside Settings (${J(f.list)})`);
        manifest.push({ route: "Settings > Models (iPad Pro landscape, narrowest column)", viewport: "1366x1024-coarse", theme: mode, file, back: "", sidebarBack: f.side, listBack: f.list, failed });
        for (const w of failed) failures.push(`narrow [${tag}]: ${w}`);
        console.log(`${failed.length ? "FAIL" : "ok  "} narrow [${tag}] sidebar=${J(f.side)} list=${J(f.list)}${failed.length ? `: ${failed.join("; ")}` : ""}`);
        await app.run(`(localStorage.removeItem('pill.sidebar.width.v1'), true)`);
      }
    }
  }
} finally {
  await app.close();
  router.close();
}

writeFileSync(join(out, "manifest.json"), JSON.stringify({ taken: new Date().toISOString(), viewports: VIEWPORTS, modes: MODES, states: manifest, failures }, null, 2));
const md = [
  "# Settings Back named by the page it goes to: screenshots",
  "",
  `Viewports: ${VIEWPORTS.map((v) => v.name).join(", ")}. Themes: Ink, Paper. ${manifest.length} pictures, ${failures.length} failed checks. Back is an icon: its name (below) is its accessible name and tooltip.`,
  "",
  "| Route | Viewport | Theme | Picture | Page Back | Sidebar header Back | Back beside Settings | Checks |",
  "|---|---|---|---|---|---|---|---|",
  ...manifest.map((s) => `| ${s.route} | ${s.viewport} | ${s.theme} | ${s.file} | ${s.back || "(none)"} | ${s.sidebarBack || "(none)"} | ${s.listBack || "(none)"} | ${s.failed.length ? `FAIL: ${s.failed.join("; ")}` : "ok"} |`),
  "",
];
writeFileSync(join(out, "manifest.md"), md.join("\n"));
console.log(`${manifest.length} pictures, ${failures.length} failed checks; shots in ${out}`);
process.exit(failures.length ? 1 : 0);
