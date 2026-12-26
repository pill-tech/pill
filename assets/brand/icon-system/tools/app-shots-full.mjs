#!/usr/bin/env node
// Every surface the icon system reaches, in the real app: `pill/client/app` served by a real hub with the realistic
// demo workspace and the File Format Showcase, on a desktop (1440×900, a mouse), a tablet (834×1194) and a phone
// (390×844), both under a finger, dark and light. `app-shots.mjs` holds the first round's before and after; this is the
// whole rollout: the agent board, Views and their `<pill-icon>`, the PDF, Docs, Sheets and Slides editors, tapbacks,
// integrations, an ask's options, the wiki's trail, the model picker, onboarding.
//
//   CHROME=… node assets/brand/icon-system/tools/app-shots-full.mjs --out <dir> [--dist <built app>] [--frames desktop,phone] [--only board,pdf]
//
// Each frame has its own hub and browser, so the three run side by side. A surface that did not open is still taken and
// named in notes.json, with every icon on screen that names a symbol the sprite does not hold (there must be none).

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
const APP = join(ROOT, "pill/client/app");
const { openApp } = await import(join(APP, "test/browser.mjs"));
const { seedShowcase } = await import(join(APP, "demo/deliverables-showcase.mjs"));
const { cmd, rows } = await import(join(APP, "test/deliverables-seed.mjs"));
const { viewHtml } = await import(join(APP, "test/views-seed.mjs"));
const { readFileSync } = await import("node:fs");
/** Every name a View may draw, from the kit's own table. */
const KIT = [...readFileSync(join(APP, "src/sidebar-pages/icons.ts"), "utf8").match(/ICON_SYMBOLS[^{]*\{([\s\S]*?)\n\};/)[1].matchAll(/^ {2}"?([a-z-]+)"?:/gm)].map((m) => m[1]);
const arg = (n) => (process.argv.includes(n) ? process.argv[process.argv.indexOf(n) + 1] : null);
const list = (n) => (arg(n) ?? "").split(",").filter(Boolean);
const OUT = resolve(arg("--out"));
mkdirSync(OUT, { recursive: true });
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const notes = [], taken = [];
const FRAMES = [["desktop", 1440, 900], ["tablet", 834, 1194], ["phone", 390, 844]].filter(([f]) => !list("--frames").length || list("--frames").includes(f));

/** A conversation with every tapback on it, and a spoken message being written down. */
const feed = () => {
  const now = Date.now(), at = (min) => now - min * 60_000;
  const lines = ["Move my 2pm with Tariq to Thursday?", "Done. Thursday 15:00, and Tariq confirmed.", "The old venue fell through", "I read “see you at the dessert” as desert. Fixed.", "The visa slot is tomorrow, not Friday", "Want me to text Sam your afternoon slots too?"];
  const taps = ["love", "like", "dislike", "laugh", "emphasize", "question"];
  return {
    rev: 9, thread: "thr_stand_in", typing: false, in_app_read_at: now + 60_000,
    messages: lines.map((text, i) => ({ message_id: `m${i}`, side: i % 2 ? "in" : "out", text, at: at(20 - i * 2), ...(i % 2 ? {} : { read_at: at(19 - i * 2) }) })),
    reactions: Object.fromEntries(taps.map((emoji, i) => [`m${i}`, [{ emoji, by: i % 2 ? "member" : "assistant", at: at(1) }]])),
  };
};
/**
 * A member's plugin with no icon of its own, so the catalog shows its stand-in, and a server it brought, so Cloud
 * sandboxes shows the Sandbox logo a plugin without an icon gets: both added to what the hub answers.
 */
const PLUGIN = `(() => {
  const row = { id: "com.example.shipyard", name: "Shipyard", line: "Releases and their rollouts, for agents and routines.", cat: "software_cloud", group: "app_hosting", aliases: [], type: "cli", program: "shipyard", state: "ok", from: "file", levels: ["read_only", "standard"], level: "standard", kind: "cli" };
  const server = { id: "nod_01JD0000000000000000000000", label: "Release runner", purpose: "Builds and signs each release", state: "on", up: true, persistent: true, transport: "outbound_join", capacity: { total_cpus: 4, total_ram_mb: 8192 }, last_seen: Date.now(), created_at: Date.now() - 864e5, running_threads: 1 };
  const places = new Set(), asked = new Set(), Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) { super(...a); this.addEventListener("message", ({ data: d }) => { if (d?.op === "reply" && places.delete(d.req) && d.value && typeof d.value === "object") d.value.agent_managed_sandboxes = [...(d.value.agent_managed_sandboxes ?? []), { integration_id: "com.example.shipyard", integration_name: "Shipyard", nodes: [server] }]; if (d?.op === "reply" && asked.delete(d.req) && d.value && typeof d.value === "object" && !d.value.only) d.value.plugins = [...(d.value.plugins ?? []), row]; }); }
    postMessage(m, ...r) { if (m?.op === "get" && m.ask?.what === "read" && m.ask.name === "integration.catalog") asked.add(m.req); if (m?.op === "get" && m.ask?.what === "read" && m.ask.name === "places.list") places.add(m.req); return super.postMessage(m, ...r); }
  };
})();`;

async function run([frame, w, h]) {
  const finger = frame !== "desktop", phone = frame === "phone";
  const app = await openApp({ width: 1440, height: 900, hover: !finger, quiet: true, realistic: true, scale: 2, ...(arg("--dist") ? { dist: resolve(arg("--dist")) } : {}) });
  try {
    const show = await seedShowcase(app.hub, { log: () => {} });
    // A View of its own that draws each of the kit's icons in its frame, where the app's sprite cannot be read.
    cmd(app.hub, "sidebar_page.upsert", { home: true, slug: "kit-icons", title: "Kit icons", icon: "inbox", layout: "reading", html: viewHtml("Kit icons", KIT.map((n) => [n, `<pill-icon name="${n}"></pill-icon> <pill-icon name="${n}" size="24"></pill-icon>`])) });
    const projects = app.world.realistic?.projects ?? {}, dense = projects["Billing Engine"] ?? app.world.projects?.[0] ?? null;
    const shown = (sel, words) => `[...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length${words ? ` && ((x.getAttribute("aria-label") ?? "") === ${J(words)} || x.textContent.trim() === ${J(words)})` : ""})`;
    const there = (expr, ms = 15_000) => app.until(`!!(${expr})`, ms);
    const click = async (expr, ms) => (await there(expr, ms), app.run(`(${expr}).click(), true`));
    const go = (screen, project = null) => app.run(`(__pill.go(${J({ project, screen })}), true)`);
    const file = async (kind, ready) => {
      await go({ kind: "needs" });
      await sleep(300);
      await go({ kind: "deliverable", id: show.files[kind].deliverable }, show.project);
      await there(shown(ready), 45_000);
      await sleep(900);
    };
    const key = async (k, code, vk) => { for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code, windowsVirtualKeyCode: vk }); };
    /** A tool in a strip that scrolls is brought into it first, as a hand would: its menu hangs from where it stands. */
    const menu = async (tool) => { await there(tool, 8_000); await app.run(`(${tool}).scrollIntoView({ block: "nearest", inline: "center" }), true`); await sleep(300); await click(tool, 8_000); await there(shown("[role=menu]"), 5_000); await sleep(450); };
    /** A press where `expr` stands, by the frame's own pointer: what picks a cell hears a pointer, never `click()`. */
    const press = async (expr) => {
      await there(expr);
      const p = await app.run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
      if (finger) { await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] }); await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }); }
      else for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
      await sleep(400);
    };
    const pdfEdit = async () => { await file("pdf", ".dla-pdf-canvas"); for (let i = 0; i < 3; i++) { await there(shown(".pdfe-toggle:not(:disabled,[aria-disabled=true])"), 25_000); await app.run(`(() => { const t = ${shown(".pdfe-toggle")}; if (t && t.getAttribute("aria-pressed") !== "true") t.click(); return true; })()`); if (await there(shown(".pdfe-bar"), 10_000).then(() => true, () => false)) break; } await there(shown(".pdfe-bar"), 1_000); await sleep(500); };
    /** A finger in from the left edge, held: the mark that says where Back goes. */
    const swipe = async () => { const y = Math.round(h / 2), at = (type, x) => app.send("Input.dispatchTouchEvent", { type, touchPoints: [{ x, y, id: 1 }] }); await at("touchStart", 6); for (let i = 1; i <= 12; i++) { await at("touchMove", 6 + Math.round((w * 0.45 * i) / 12)); await sleep(16); } await there(`document.querySelector(".u-swb")`, 3_000); };
    const wide = !phone;

    const SURFACES = [
      ["project", async () => go({ kind: "overview" }, dense)],
      ["home", async () => go({ kind: "none" })],
      ["inbox", async () => go({ kind: "needs" })],
      ["ask-options", async () => { const ask = rows(app.hub, "ask").find((a) => a.state === "open" && (a.parts ?? []).some((p) => (p.spec?.kind ?? p.kind) === "choice" || J(p).includes('"options":[{'))); if (!ask) throw new Error("no ask with options"); await go({ kind: "needs", ask: ask.id }, ask.project ?? null); await click(`document.querySelectorAll('.aop-o > input')[0]`); }],
      ["board", async () => { await go({ kind: "board" }, app.world.projects[0]); await there(`document.querySelectorAll('.s10m .ab-log .ab-row').length > 4`, 20_000); }],
      ["board-thread", async () => { await go({ kind: "board" }, app.world.projects[0]); await there(`document.querySelectorAll('.s10m .ab-log .ab-row').length > 4`, 20_000); await click(`[...document.querySelectorAll('.s10m .ab-log .ab-row .ab-body')].at(-2)`); }],
      ["board-tree", async () => { await go({ kind: "board" }, app.world.projects[0]); await click(shown(".s10m .ab-bar .ab-ib[aria-controls=ab-tree]")); }, !wide],
      ["views", async () => { await go({ kind: "views" }, projects["Cobalt"] ?? dense); await there(shown(".vw-index, .main")); }],
      ["view-kit", async () => { await go({ kind: "view", slug: "kit-icons" }); await there(`document.querySelector('.vw-stage[data-state="ready"] iframe')`, 30_000); }],
      ["pdf-read", async () => file("pdf", ".dla-pdf-canvas")],
      ["pdf-edit", pdfEdit],
      ["pdf-draw", async () => { await pdfEdit(); await click(shown(".pdfe-bar button", "Draw")); }],
      ["pdf-pages", async () => { await pdfEdit(); await click(`[...document.querySelectorAll(".pdfe-bar button")].find((b) => b.getClientRects().length && b.getAttribute("aria-label") === "Pages")`); await there(shown(".pdfe-organizer")); }],
      ["docs", async () => file("docx", ".dlv-office-doc .dlv-para")],
      ["docs-insert", async () => { await file("docx", ".dlv-office-doc .dlv-para"); await menu(wide && !finger ? shown(".dlv-docs-menubar .dlv-docs-menu", "Format") : shown(".dlv-docs-menus")); }],
      // The same pages read right to left, and in Windows' High Contrast (`as`, below).
      ["slides-picked-rtl", async () => { await file("pptx", ".dlv-od-film .dlv-film"); await app.run(`document.querySelectorAll('.dlv-od-film .dlv-film')[2].click(), true`); await click(`[...document.querySelectorAll('.dlv-od-hit')].at(-1)`); }, true, "rtl"],
      ["slides-show-rtl", async () => { await file("pptx", ".dlv-sp-present-btn"); await click(shown(".dlv-sp-present-btn")); await there(`document.querySelector('.dlv-sp-show[data-open="true"] img')`); }, true, "rtl"],
      ["settings-general-rtl", async () => { await go({ kind: "settings-page", area: "general" }); const last = `[...document.querySelectorAll('.us-row-e use[href="#i-open"]')].at(-1)`; await there(last); await app.run(`(${last}.closest(".us-row").scrollIntoView({ block: "end" }), true)`); }, true, "rtl"],
      ["project-rtl", async () => go({ kind: "overview" }, dense), true, "rtl"],
      ["ask-options-contrast", async () => { const ask = rows(app.hub, "ask").find((a) => a.state === "open" && (a.parts ?? []).some((p) => (p.spec?.kind ?? p.kind) === "choice" || J(p).includes('"options":[{'))); await go({ kind: "needs", ask: ask.id }, ask.project ?? null); await click(`document.querySelectorAll('.aop-o > input')[0]`); }, true, "contrast"],
      ["sheets", async () => file("xlsx", ".dlv-grid td")],
      ["sheets-filter", async () => { await file("xlsx", ".dlv-filter-btn"); await click(`[...document.querySelectorAll('.dlv-filter-btn')].at(-1)`); await there(shown(".dlv-filter-pop")); }],
      ["sheets-borders", async () => { await file("xlsx", ".dlv-grid td"); await press(`(() => { const g = document.querySelector('.dlv-grid').getBoundingClientRect(); return [...document.querySelectorAll('.dlv-grid td')].find((c) => { const r = c.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; return r.left > g.left && x < Math.min(g.right, innerWidth) - 8 && y < innerHeight - 160 && document.elementFromPoint(x, y)?.closest('td') === c; }); })()`); await menu(shown(".dlv-sheet-tools [aria-label^='Borders']")); }],
      ["slides", async () => file("pptx", ".dlv-od-slide")],
      ["slides-shapes", async () => { await file("pptx", ".dlv-od-slide"); await menu(shown(".dlv-sp-toolbar [aria-label^='Shape'], .dlv-sp-toolbar [aria-label^='Insert shape']")); }],
      ["slides-menu", async () => { await file("pptx", ".dlv-od-slide"); await menu(wide && !finger ? shown(".dlv-sp-menu-t", "Format") : shown(".dlv-sp-menus")); }],
      ["slides-picked", async () => { await file("pptx", ".dlv-od-film .dlv-film"); await app.run(`document.querySelectorAll('.dlv-od-film .dlv-film')[2].click(), true`); await click(`[...document.querySelectorAll('.dlv-od-hit')].at(-1)`); }],
      ["film", async () => { await file("mp4", ".dla-media"); }],
      ["audio", async () => file("mp3", ".dla-track")],
      ["csv", async () => file("csv", ".dla-grid-c")],
      ["tapbacks", async () => { await app.run(`__pill.inApp.standIn(${J({ feed: feed() })})`); await go({ kind: "in-app" }); await there(`document.querySelectorAll('.iac-tm').length >= 6`); }],
      ["tapback-bar", async () => { await app.run(`__pill.inApp.standIn(${J({ feed: feed() })})`); await go({ kind: "in-app" }); await there(shown(".iac-run.in .iac-bw")); await app.run(`(() => { const b = [...document.querySelectorAll('.iac-run.in .iac-bw')].at(-1); b.scrollIntoView({ block: 'center' }); b.focus(); return true; })()`); await key("Enter", "Enter", 13); await there(shown(".iac-opt")); }, !finger],
      ["integrations", async () => { await go({ kind: "settings-page", area: "integrations" }); await there(`document.querySelectorAll('.um-int-ic').length > 2`); }],
      ["integrations-plugin", async () => { await go({ kind: "settings-page", area: "integrations", path: ["plugins", "com.example.shipyard"] }); await there(`document.querySelector('.um-int-intro .um-int-ic')`); }],
      ["settings", async () => go({ kind: "settings-page" })],
      ["prices", async () => { await app.run(`(location.hash = "#/settings/models/prices", true)`); await click(shown(".us-page .r5p-pick"), 20_000); await there(shown(".r5p-ed .r5p-more")); await app.run(`(() => { const d = [...document.querySelectorAll(".r5p-ed .r5p-more")]; d[0].open = true; d.at(-1).open = false; d.at(-1).scrollIntoView({ block: "center" }); return true; })()`); }],
      ["snooze", async () => { await go({ kind: "none" }); await click(`[...document.querySelectorAll(".col li.trw .ra .row-more")].at(1)`); await there(shown(".rmn .rmn-sub")); await click(shown(".rmn .rmn-sub")); await there(shown(".snz .mi")); }, wide],
      ["vault", async () => go({ kind: "settings-page", area: "vault" })],
      ["places", async () => go({ kind: "settings-page", area: "places" })],
      ["sandboxes", async () => { await go({ kind: "settings-page", area: "places", path: ["sandboxes"] }); await there(`document.querySelector('.amn-ic use[href="#h-sandbox"]')`); }],
      ["sandboxes-page", async () => { await go({ kind: "settings-page", area: "places", path: ["sandboxes", "managed", "com.example.shipyard"] }); await there(`document.querySelector('.amn-ic use[href="#h-sandbox"]')`); }],
      ["files", async () => go({ kind: "files" })],
      ["deliverables", async () => go({ kind: "deliverables" })],
      ["wiki", async () => { await go({ kind: "wiki" }, dense); }],
      ["wiki-trail", async () => { const deep = (w) => (w.slug.match(/\//g) ?? []).length, w = rows(app.hub, "wiki_page").sort((a, b) => deep(b) - deep(a))[0]; await go({ kind: "wiki", slug: w.slug }, w.project ?? null); await there(shown(".wk-trail")); }, wide],
      ["new-thread", async () => go({ kind: "new" })],
      ["model-picker", async () => { await go({ kind: "new" }); await click(shown(".comp .u-mp-chip, .u-mp-chip")); await there(shown(".u-mp, .u-mp-in")); }],
      ["model-star", async () => { await go({ kind: "new" }); await click(shown(".comp .u-mp-chip, .u-mp-chip")); await there(shown(".u-mp-star")); await app.run(`(() => { const s = ${shown(".u-mp-star")}; if (s.getAttribute("aria-pressed") !== "true") s.click(); return true; })()`); await there(shown('.u-mp-star[aria-pressed="true"]'), 5_000); }],
      ["onboarding-devices", async () => go({ kind: "onboarding", step: "devices" })],
      ["more", async () => { await go({ kind: "none" }); await click(`[...document.querySelectorAll('.u-dock-b')].find((b) => b.dataset.tab === 'more')`); }, phone],
      ["swipe-back", async () => { /* From a page, not the list: over the list the pane follows the finger and there is no mark. */ await app.run(`(location.hash = "#/settings/models/prices", true)`); await there(shown(".us-page .r5p-pick"), 20_000); await go({ kind: "settings-page", area: "vault" }); await sleep(700); await swipe(); }, finger],
    ].filter(([name, , on = true]) => on && (!list("--only").length || list("--only").includes(name)));

    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PLUGIN });
    await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: phone });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [mode, theme] of [["ink", "dark"], ["paper", "light"]]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      const as = (how) => app.send("Emulation.setEmulatedMedia", { features: [...["hover", "any-hover"].map((n) => ({ name: n, value: finger ? "none" : "hover" })), ...["pointer", "any-pointer"].map((n) => ({ name: n, value: finger ? "coarse" : "fine" })), { name: "prefers-color-scheme", value: theme }, { name: "forced-colors", value: how === "contrast" ? "active" : "none" }] });
      for (const [name, open, , how] of SURFACES) {
        const said = `${frame}-${name}-${theme}`;
        // The pointer waits in the corner: left where the last surface pressed, it tinted whichever row it stood on.
        if (!finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: w - 2, y: h - 2, button: "none" });
        await open().catch((e) => notes.push(`${said}: ${String(e.message).split("\n")[0].slice(0, 220)}`));
        if (how === "rtl") await app.run(`(document.documentElement.dir = "rtl", true)`);
        if (how === "contrast") await as(how);
        await app.run("document.fonts.ready.then(() => true)").catch(() => {});
        await sleep(650);
        const { data } = await app.send("Page.captureScreenshot", { format: "webp", quality: 82 });
        writeFileSync(join(OUT, `${said}.webp`), Buffer.from(data, "base64"));
        taken.push(said);
        // An icon that names a symbol the sprite does not hold draws nothing; one squeezed out of its box is not itself.
        const off = await app.run(`(() => { const bad = []; for (const u of document.querySelectorAll('svg > use')) { const h = u.getAttribute('href') ?? '', r = u.parentElement.getBoundingClientRect(); if (h.startsWith('#') && !document.getElementById(h.slice(1))) bad.push('no symbol ' + h); else if (r.width && /^#[ih]-/.test(h) && ((c) => c.stroke === 'none' && c.fill === 'rgb(0, 0, 0)')(getComputedStyle(u.parentElement))) bad.push(h + ' has no icon style, so it is a black shape'); else if (r.width && /^#[ih]-/.test(h) && Math.abs(r.width - r.height) > 1) bad.push(h + ' is ' + r.width.toFixed(1) + '×' + r.height.toFixed(1)); } return [...new Set(bad)]; })()`).catch(() => []);
        for (const o of off) notes.push(`${said}: ${o}`);
        if (name === "swipe-back") await app.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [] });
        if (how === "rtl") await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
        if (how === "contrast") await as("");
        for (let i = 0; i < 2; i++) await key("Escape", "Escape", 27);
      }
    }
  } finally {
    await app.close?.();
  }
}
/** A hub with nothing delivered yet: the empty page, with the Deliverable logo on it. */
async function empty([frame, w, h]) {
  if (list("--only").length && !list("--only").includes("deliverables-empty")) return;
  const app = await openApp({ width: w, height: h, hover: frame === "desktop", quiet: true, scale: 2, ...(arg("--dist") ? { dist: resolve(arg("--dist")) } : {}) });
  try {
    for (const [mode, theme] of [["ink", "dark"], ["paper", "light"]]) {
      const said = `${frame}-deliverables-empty-${theme}`;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await app.run(`(__pill.go({ project: null, screen: { kind: "deliverables" } }), true)`);
      await app.until(`!!document.querySelector('.dlx .u-empty use[href="#h-deliverable"]')`, 20_000).catch((e) => notes.push(`${said}: ${String(e.message).split("\n")[0].slice(0, 220)}`));
      await sleep(700);
      writeFileSync(join(OUT, `${said}.webp`), Buffer.from((await app.send("Page.captureScreenshot", { format: "webp", quality: 82 })).data, "base64"));
      taken.push(said);
    }
  } finally {
    await app.close?.();
  }
}

const done = await Promise.allSettled(FRAMES.flatMap((f) => [run(f), empty(f)]));
for (const d of done) if (d.status === "rejected") notes.push(String(d.reason?.stack ?? d.reason).slice(0, 900));
writeFileSync(join(OUT, "notes.json"), J(notes, null, 1));
console.log(`${taken.length} pictures${notes.length ? `, notes:\n${notes.join("\n")}` : ", no notes"}`);
process.exit(done.some((d) => d.status === "rejected") ? 1 : 0);
