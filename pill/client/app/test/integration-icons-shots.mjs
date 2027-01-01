#!/usr/bin/env node
// Integration icons in threads and Settings (itm_01MACQTRT9PTGDTZGV5QCTKVWQ, waves/active #44752), for the UI quality
// gate's screenshot pack and the owner's visual sign-off: on the real app and a real hub (demo/run.mjs), at Desktop
// (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), in Dark (ink) and Light (paper).
//
//   - A turn whose actions used integrations (demo/seed.mjs `integrationIconsWork`), its run opened: built-ins through
//     `integration_exec` (Cloudflare, Stripe), `gh` (GitHub), built-in MCP servers (Better Stack, Exa), Perplexity
//     from a transcript from before (read by its tool), a custom plugin with its own icon (Weatherdesk) and one with
//     none (Shipyard: the plug), and a failed one (its fault mark). Weatherdesk's icon is full colour (the owner's
//     choice, ask_01MACQXGXXV0YEPRA3XCT02R2F): its colours are drawn as they are, in Dark and Light alike.
//   - The subagent's run as a screen: its steps' integration icons.
//   - A live turn held open on an integration still running (its spinner).
//   - Settings → Integrations: the Connected list with both plugins, each plugin's page, and Add custom plugin's check
//     showing the plugin's icon before it is added.
//
// The demo's stand-in node reads no plugin files, so the catalog's plugin rows and `integration.plugin_check` are
// answered in the page, as the hub answers them (`icon_svg` as it keeps it); everything else is the real hub's.
//
//   CHROME=/path/to/chrome node test/integration-icons-shots.mjs --out /tmp/int-icons [--stamp "<branch> <sha>"]

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openAppWithRoom as openApp } from "./browser.mjs";

const argv = process.argv.slice(2);
const arg = (flag, fallback) => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1] : fallback);
const OUT = arg("--out", "/tmp/int-icons");
const STAMP = arg("--stamp", "");
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;

const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((f) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(f.name));
const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];

/**
 * Weatherdesk's own icon, a full-colour brand mark as a member's editor writes it: its own 16 grid, a sun in its brand's
 * orange and a cloud in its blue (kept as they are), its outline in the text's colour.
 */
const WEATHER_SVG = `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
  <title>Weatherdesk</title>
  <circle cx="5.5" cy="5.5" r="2.6" fill="#F5A623"/>
  <path d="M5.5 1v1.2M1 5.5h1.2M2.3 2.3l.8.8M8.7 2.3l-.8.8" stroke="#F5A623" stroke-width="1.2" stroke-linecap="round"/>
  <path d="M5.2 14.2h6.6a2.8 2.8 0 0 0 0-5.6 3.7 3.7 0 0 0-7.1 1.1A2.3 2.3 0 0 0 5.2 14.2z" fill="#4A90E2" stroke="currentColor" stroke-width=".6" stroke-linejoin="round"/>
</svg>`;
const WEATHERDESK = "com.example.weatherdesk";
const SHIPYARD = "com.example.shipyard";

const STUB = `(() => {
  const icon = ${J(WEATHER_SVG)};
  const rows = [
    { id: ${J(WEATHERDESK)}, name: "Weatherdesk", line: "Forecasts for the places a team ships from.", cat: "web_media_design", group: "web", aliases: [], type: "mcp", program: "weatherdesk-mcp", state: "ok", from: "file", levels: ["read_only", "standard"], level: "standard", icon_svg: icon },
    { id: ${J(SHIPYARD)}, name: "Shipyard", line: "Releases and their rollouts, for agents and routines.", cat: "software_cloud", group: "app_hosting", aliases: [], type: "cli", program: "shipyard", state: "ok", from: "file", levels: ["read_only", "standard", "admin"], level: "admin" },
  ];
  const checked = { kind: "integration_plugin_checked", id: ${J(WEATHERDESK)}, name: "Weatherdesk", plugin_kind: "mcp", category: "web_media_design", subcategory: "web", program: "weatherdesk-mcp", summary: "Forecasts for the places a team ships from.", file: "/Users/sam/weatherdesk/pill-plugin.json", manifest_sha256: "sha256:" + "a".repeat(64), icon_svg: icon };
  const catalogReqs = new Set();
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => {
        try {
          const d = ev.data;
          if (!d || d.op !== "reply" || !catalogReqs.has(d.req)) return;
          catalogReqs.delete(d.req);
          const v = d.value && typeof d.value === "object" ? d.value : null;
          if (v && !v.only) v.plugins = [...(Array.isArray(v.plugins) ? v.plugins : []).filter((r) => !rows.some((x) => x.id === r.id)), ...rows];
        } catch {}
      });
    }
    postMessage(m, ...rest) {
      try {
        if (m && m.op === "cmd" && m.name === "integration.plugin_check") {
          const data = { op: "answer", answer: { id: m.id, ok: true, rev: 0, output: checked } };
          setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), 60);
          return;
        }
        if (m && m.op === "get" && m.ask && m.ask.what === "read" && m.ask.name === "integration.catalog") catalogReqs.add(m.req);
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

const app = await openApp({ width: 1440, height: 900, plugins: true, listen: true });
const base = `http://127.0.0.1:${app.port}/`;
const manifest = { stamp: STAMP, surfaces: [], shots: [], notes: [] };
await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB });

/** A new thread at Home, sent `text`, waited on until `until` (a piece's words) is in. */
async function threadWith(title, text, until) {
  await app.send("Page.navigate", { url: base });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
  const made = await app.run(`__pill.the().send("thread.create", { project: null, title: ${J(title)}, harness: "claude-code" }).answer`);
  if (!made.ok) throw new Error(J(made));
  const id = made.output.row.id;
  await app.until(`!!__pill.the().row('thread', ${J(id)})`);
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
  await app.until(`!!document.querySelector('#th-title')`, 15_000);
  const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(text)} }).answer`);
  if (!sent.ok) throw new Error(J(sent));
  await app.until(`(__pill.the().thread(${J(id)})?.pieces ?? []).some((p) => p.entry?.text === ${J(until)} || p.entry?.label === ${J(until)})`, 60_000);
  return id;
}

const DONE = await threadWith("Integration icons", "Show me integration icons", "All set.");
const LIVE = await threadWith("Integration at work", "Show me an integration at work", "Checking the Stripe balance");

let touched = false;
async function frame(f, mode, go) {
  if (!f.finger && touched) {
    await app.renew();
    touched = false;
  }
  // deviceScaleFactor 0: the launch's own scale (browser.mjs, PILL_DSF_STRICT).
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.finger });
  await app.send("Emulation.setEmulatedMedia", { features: f.finger ? [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }] : [] });
  if (f.finger) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    touched = true;
  }
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`__pill.go({ project: null, screen: ${J(go)} })`);
  await sleep(900);
}

const settle = () => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
const center = async (sel) => {
  await settle();
  const ok = await app.run(`(() => { const e = ${sel}; e?.scrollIntoView({ block: 'center' }); return !!e; })()`);
  await settle();
  return ok;
};
const click = async (sel) => {
  const ok = await app.run(`(() => { const e = ${sel}; if (!e) return false; e.click(); return true; })()`);
  await settle();
  return ok;
};
/** What the action lines in view lead with: an integration's own icon (`int-ic`), else the sprite's id. */
const MARKS = `[...document.querySelectorAll('.alh')].filter((b) => { const r = b.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight; }).map((b) => [b.querySelector('.ax')?.textContent.trim().slice(0, 48), b.querySelector('.alc .int-ic') ? 'integration' : (b.querySelector('.alc use')?.getAttribute('href') ?? (b.querySelector('.alc .run') ? 'spinner' : ''))])`;

let n = 0;
async function shot(surface, f, theme, ready) {
  if (ready) await app.until(ready, 15_000).catch(() => manifest.notes.push(`${surface}-${f.name}-${theme}: not ready (${ready.slice(0, 120)})`));
  await settle();
  await sleep(450);
  const file = `${String(++n).padStart(3, "0")}-${surface}-${f.name}-${theme}.png`;
  await app.shot(join(OUT, file));
  const facts = await app.run(`({ pointer: matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine', marks: ${MARKS} })`);
  manifest.shots.push({ file, surface, viewport: `${f.width}x${f.height}`, pointer: facts.pointer, theme, marks: facts.marks });
  if (!manifest.surfaces.includes(surface)) manifest.surfaces.push(surface);
  console.log(`shot: ${file}`);
}

const turnOf = `[...document.querySelectorAll('.th article.ag')].find((a) => a.textContent.includes('Checking the release across the integrations'))`;
const settings = (...path) => ({ kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) });
const page = `!!document.querySelector('.us-page #us-t')?.textContent`;

for (const [mode, theme] of MODES) {
  for (const f of FRAMES) {
    // 1. The run opened: each action's integration icon; the failed one's fault mark.
    await frame(f, mode, { kind: "thread", id: DONE });
    await app.until(`!!${turnOf}`, 20_000).catch(() => manifest.notes.push(`${f.name}-${theme}: no turn`));
    await click(`${turnOf}?.querySelector('.btw .wkh .fold')`);
    await app.until(`!!${turnOf}?.querySelector('.btw .wl .alc .int-ic')`, 10_000).catch(() => manifest.notes.push(`${f.name}-${theme}: no integration icon drawn`));
    await center(`${turnOf}?.querySelector('.btw .wl')`);
    await shot("thread-run-open", f, theme);
    await center(`[...(${turnOf}?.querySelectorAll('.btw .wl > .al') ?? [])].at(-1)`);
    await shot("thread-run-open-end", f, theme);

    // 2. The subagent's run as a screen: its steps' icons.
    await frame(f, mode, { kind: "thread", id: DONE, run: "run_ii1" });
    await app.until(`!!document.querySelector('.th-run-flow')`, 15_000).catch(() => manifest.notes.push(`${f.name}-${theme}: no run screen`));
    await click(`document.querySelector('.th-run-flow .btw .wkh .fold')`);
    await center(`document.querySelector('.th-run-flow .btw')`);
    await shot("subagent-run-open", f, theme, `!!document.querySelector('.th-run-flow .alc .int-ic')`);

    // 3. Live: an integration still running keeps its spinner.
    await frame(f, mode, { kind: "thread", id: LIVE });
    await click(`[...document.querySelectorAll('.th article.ag .btw .wkh .fold')].at(-1)`);
    await center(`[...document.querySelectorAll('.th article.ag')].at(-1)`);
    await shot("thread-live", f, theme);

    // 4. Settings → Integrations: both plugins in the list, each one's page, and Add custom plugin's check.
    await frame(f, mode, settings());
    await center(`[...document.querySelectorAll('.um-int-row, .us-table-b')].find((r) => r.textContent.includes('Weatherdesk'))`);
    await shot("settings-integrations", f, theme, `${page} && document.body.textContent.includes('Weatherdesk') && document.body.textContent.includes('Shipyard')`);
    await frame(f, mode, settings("plugins", WEATHERDESK));
    await shot("plugin-page-with-icon", f, theme, `${page} && !!document.querySelector('.um-int-intro .um-int-ic')`);
    await frame(f, mode, settings("plugins", SHIPYARD));
    await shot("plugin-page-no-icon", f, theme, `${page} && !!document.querySelector('.um-int-intro .um-int-ic')`);
    await frame(f, mode, settings("plugins", "add"));
    await app.until(`${page} && !!document.querySelector('.um-int-add input, .um-int-add textarea')`, 12_000).catch(() => manifest.notes.push(`${f.name}-${theme}: no Add plugin field`));
    await app.run(`(() => { const i = document.querySelector('.um-int-add input, .um-int-add textarea'); if (!i) return false; i.focus(); i.value = '~/weatherdesk/pill-plugin.json'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await click(`[...document.querySelectorAll('.um-int-add button')].find((b) => b.textContent.trim() === 'Check file')`);
    await app.until(`!!document.querySelector('.um-int-add-ic')`, 12_000).catch(() => manifest.notes.push(`${f.name}-${theme}: no checked icon`));
    await center(`document.querySelector('.um-int-add-ic')`);
    await shot("add-plugin-checked", f, theme);
  }
}

writeFileSync(join(OUT, "manifest.json"), `${J(manifest, null, 1)}\n`);
if (STAMP) writeFileSync(join(OUT, "STAMP"), `${STAMP}\n`);
console.log(`shots: ${n} in ${OUT}; notes: ${manifest.notes.length}`);
for (const note of manifest.notes) console.log(`note: ${note}`);
await app.close?.();
process.exit(0);
