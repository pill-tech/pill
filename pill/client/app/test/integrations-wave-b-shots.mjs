// Pictures of Settings → Integrations (Wave B) for looking at by eye: the UI quality gate's screenshot pack (rule
// `rul_01M9VA4X1FS09AJ5W2H5XT5CJE`, engineering/ui-quality-gate, Layer 3). Every route and sheet the wave touches,
// at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), in Ink and Paper. Not a
// test: it says what it could not reach and goes on.
//
//   CHROME=… node test/integrations-wave-b-shots.mjs <folder>
//
// What it shows is seeded the way a member makes it, through the hub's own commands: GitHub with two profiles (one
// with Git settings), Docker and Your Browser on the Studio machine, Notion on its vendor's servers, a project's access
// to GitHub, and a custom connection (Deploy tool) beside the demo's own. A plugin of the member's own (Weatherdesk) is
// given to the page in the hub's `integration.catalog` answer, as custom-plugin-runs-shots.mjs does: the demo's
// stand-in node reads no plugin files. Before any of it, each view is pictured with nothing connected (the demo's
// custom connections removed, the plugin held back): the first page then has no Connected tab. A thread is then asked to "show me integrations" (demo/run.mjs): it calls the hub's integration tools
// as an agent does, so its setup card, its access request and the same request in Inbox are the hub's own records.

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { WAKE_ROOM, openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const root = resolve(process.argv[2] ?? "integrations-shots");
// The pack as the gate reads it: every picture in png/, an index sheet per surface and size in contact-sheets/.
const out = join(root, "png");
const sheets = join(root, "contact-sheets");
mkdirSync(out, { recursive: true });
mkdirSync(sheets, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const taken = [];

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    try {
      return JSON.parse(String(e.stdout || "{}") || "{}");
    } catch {
      return { ok: false, error: String(e.stderr || e.message).slice(0, 300) };
    }
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const said = (o) => (o?.ok === false || o?.result?.ok === false ? `refused: ${J(o).slice(0, 300)}` : "ok");

/**
 * A plugin of the member's own in the hub's `integration.catalog` answer, unless the address asks for an empty page
 * (`?empty`). Wraps the sync worker as custom-plugin-runs-shots.mjs does.
 */
const PLUGIN_STUB = `(() => {
  if (new URLSearchParams(location.search).has("empty")) return;
  const rows = [{ id: "com.example.weatherdesk", name: "Weatherdesk", line: "Deploys and their status, for agents and routines.", cat: "software_cloud", group: "app_hosting", aliases: [], type: "cli", program: "example", file: "/Users/sam/weatherdesk/pill-plugin.json", state: "ok", from: "file", levels: ["read_only", "standard"], level: "standard" }];
  const reqs = new Set();
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => {
        try {
          const d = ev.data;
          if (!d || d.op !== "reply" || !reqs.has(d.req)) return;
          reqs.delete(d.req);
          const v = d.value && typeof d.value === "object" ? d.value : null;
          if (v && Array.isArray(v.plugins)) v.plugins.push(...rows);
          else if (v) v.plugins = [...rows];
        } catch {}
      });
    }
    postMessage(m, ...rest) {
      try {
        if (m && m.op === "get" && m.ask && m.ask.what === "read" && m.ask.name === "integration.catalog") reqs.add(m.req);
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

/** Nothing connected: the demo's custom connections removed (built-ins and Git accounts are not seeded yet). */
function unseed(app) {
  for (const c of rows(app.hub, "connection")) console.log(`unseed: remove ${c.name}: ${said(cmd(app.hub, "connection.remove", { connection: c.id }))}`);
}

/** Seeds what the pictures show, as a member makes it. */
function seed(app) {
  const hub = app.hub;
  const nodes = rows(hub, "node");
  const own = nodes.filter((n) => !n.revoked && !n.sandbox);
  const studio = own.find((n) => /studio/i.test(String(n.name))) ?? own[0];
  const project = app.world.projects[0];
  const log = (what, o) => console.log(`seed: ${what}: ${said(o)}`);
  // A custom connection made before Wave B: Custom on its row and its page.
  log("custom connection", cmd(hub, "connection.make", { name: "Deploy tool", runs_on: { on: "node", node: studio?.id }, backend: { type: "cli", program: "deployctl", health_cmd: ["deployctl", "status"] }, summary: "Ships builds to staging", declares: { reads: [], things: [], events: [], does: [], needs: [] } }));
  log("connect github", cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id }));
  log("github Work", cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard", git: { forge: "github", clone_mode: "ssh", ssh_key_summary: "ED25519 SHA256:9x4…Qk", prs_enabled: true } }));
  log("github Personal", cmd(hub, "integration.profile_add", { integration_id: "github", name: "Personal", account_label: "octo", capability_tier: "read_only", git: { forge: "github", clone_mode: "https", prs_enabled: false } }));
  log("connect docker", cmd(hub, "integration.connect", { integration_id: "docker", default_node: studio?.id }));
  log("docker profile", cmd(hub, "integration.profile_add", { integration_id: "docker", name: studio?.name ?? "Mac Studio", node: studio?.id, capability_tier: "standard" }));
  log("connect your-browser", cmd(hub, "integration.connect", { integration_id: "your-browser", default_node: studio?.id }));
  log("browser Chrome", cmd(hub, "integration.profile_add", { integration_id: "your-browser", name: "Chrome", account_label: `Chrome on ${studio?.name ?? "Mac Studio"}`, node: studio?.id, capability_tier: "standard", fields: { browser_id: "chrome-1", browser_app: "Google Chrome", browser_name: "Chrome" } }));
  log("browser Edge", cmd(hub, "integration.profile_add", { integration_id: "your-browser", name: "Edge", account_label: `Edge on ${studio?.name ?? "Mac Studio"}`, node: studio?.id, capability_tier: "read_only", fields: { browser_id: "edge-1", browser_app: "Microsoft Edge", browser_name: "Edge" } }));
  log("connect notion", cmd(hub, "integration.connect", { integration_id: "notion" }));
  log("notion profile", cmd(hub, "integration.profile_add", { integration_id: "notion", name: "Northfield", account_label: "Northfield workspace", capability_tier: "read_only" }));
  // Signed in, as these pictures mean them: a new profile starts unchecked (itm_01MA7KBN3MNKNZXSTJW38FBPSA).
  log("signed in", signInSeeded(HUB, hub));
  const profiles = rows(hub, "integration_profile");
  const work = profiles.find((p) => p.integration_id === "github" && p.name === "Work");
  if (project && work) log("access", cmd(hub, "integration.set_access", { place: { kind: "project", project }, integration_id: "github", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: work.id, max_capability_tier: "read_only" }] }));
  log("home access", cmd(hub, "integration.set_access", { place: { kind: "home" }, integration_id: "docker", all_profiles: true, max_capability_tier: "read_only", profiles: [] }));
  return { studio, project, work };
}

const go = (app, screen, project = null) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
const settings = (app, area, ...path) => go(app, { kind: "settings-page", area, ...(path.length ? { path } : {}) });
const press = (app, scope, words) =>
  app.run(`(() => { const b = [...document.querySelectorAll(${J(`${scope} button, ${scope} a, ${scope} [role=tab]`)})].find((b) => b.textContent.trim() === ${J(words)} || b.getAttribute('aria-label') === ${J(words)}); if (!b) return false; b.click(); return true; })()`);
// The kit's sheet is ui-sdk's dialog (`.u-sheet`), closed by its own Close.
const SHEET = `!!document.querySelector('.u-sheet')`;
const closeSheets = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
};
/** The page's own primary (Connect, Add Web Browser, Set up). */
const primary = (app) => app.run(`(() => { const b = document.querySelector('.us-page .u-btn.pri, .us-page button.pri'); if (!b) return false; b.click(); return true; })()`);

async function shot(app, name, ready, tag) {
  try {
    if (ready) await app.until(ready, 12_000);
    await wait(450);
    const file = join(out, `${name}-${tag}.png`);
    await app.shot(file);
    taken.push(file);
  } catch (e) {
    missed.push(`${name}-${tag}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

const toTop = (app) => app.run(`for (let p = document.querySelector('.um-int-top'); p; p = p.parentElement) if (p.scrollTop) p.scrollTop = 0;`);
const typeSearch = (app, q) => app.run(`(() => { const i = document.querySelector('.um-int-top input'); if (!i) return false; i.focus(); i.value = ${J(q)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
const tab = (app, id) => app.run(`(() => { const t = document.getElementById(${J(`um-int-tab-${id}`)}); if (!t) return false; t.click(); return true; })()`);
const selected = (id) => `document.querySelector('.um-int-tab[aria-selected=true]')?.id === ${J(`um-int-tab-${id}`)}`;

/** The first page with nothing connected: no Connected tab, the first category shown, no Add a Git account. */
async function walkEmpty(app, tag) {
  const page = `!!document.querySelector('.us-page #us-t')?.textContent`;
  await settings(app, "integrations");
  await shot(app, "a-empty-connected", `${page} && !!document.querySelector('.um-int-tabs') && !document.getElementById('um-int-tab-connected') && ${selected("everyday_personal")}`, tag);
  if (await app.run(`!!document.getElementById('um-int-tab-connected')`)) missed.push(`a-empty-connected-${tag}: a Connected tab with nothing connected`);
}

async function walk(app, tag, w) {
  const page = `!!document.querySelector('.us-page #us-t')?.textContent`;
  // Surface A: the area (Connected first and shown), each category, a search, Add custom plugin, the retired Git page.
  await settings(app, "integrations");
  await shot(app, "a-root", `${page} && ${selected("connected")} && !!document.querySelector('#um-int-shelf[data-tab=connected] .um-int-ic') && !!document.querySelector('#um-int-shelf .um-int-tier-custom')`, tag);
  // The page scrolls inside the app (html and body do not): the rest of the Connected table, then back to the top.
  await app.run(`document.querySelector('#um-int-shelf .us-table tbody tr:last-child, #um-int-shelf .us-rows > li:last-child')?.scrollIntoView({ block: 'end' })`);
  await shot(app, "a-connected-end", null, tag);
  await toTop(app);
  await tab(app, "everyday_personal");
  await shot(app, "a-category-everyday", selected("everyday_personal"), tag);
  // Business, Finance & Sales: its four shelves, People & Hiring last (Ashby ... Workable).
  await tab(app, "business_finance");
  await shot(app, "a-category-business", `${selected("business_finance")} && document.body.textContent.includes('People & Hiring')`, tag);
  const shelfRow = (name) => `[...document.querySelectorAll('#um-int-shelf .um-int-name')].find((n) => n.textContent.trim() === ${J(name)})`;
  if (await app.run(`(() => { const r = ${shelfRow("Workable")}; r?.scrollIntoView({ block: 'center' }); return !!r; })()`)) {
    // Ready once the People & Hiring rows are on the shelf and Workable has scrolled into view.
    await shot(app, "a-category-business-people", `${selected("business_finance")} && !!${shelfRow("Greenhouse")} && (() => { const b = ${shelfRow("Workable")}?.getBoundingClientRect(); return !!b && b.height > 0 && b.top >= 0 && b.bottom <= innerHeight; })()`, tag);
  } else missed.push(`a-category-business-people-${tag}: no Workable row on the Business, Finance & Sales shelf`);
  await toTop(app);
  await tab(app, "software_cloud");
  await shot(app, "a-category-software", `${selected("software_cloud")} && document.body.textContent.includes('Weatherdesk')`, tag);
  // Weatherdesk, the member's own, under App hosting: Custom beside its name.
  await app.run(`(() => { const r = [...document.querySelectorAll('#um-int-shelf .um-int-name')].find((n) => n.textContent.trim() === 'Weatherdesk'); r?.scrollIntoView({ block: 'center' }); return !!r; })()`);
  await shot(app, "a-category-software-custom", null, tag);
  await toTop(app);
  await tab(app, "connected");
  await typeSearch(app, "ffmpeg");
  await shot(app, "a-search-ffmpeg", `!!document.querySelector('.um-int-found')?.textContent.includes('FFmpeg')`, tag);
  await typeSearch(app, "weather");
  await shot(app, "a-search-custom", `!!document.querySelector('.um-int-found .um-int-tier-custom')`, tag);
  await typeSearch(app, "");
  await settings(app, "integrations", "plugins", "add");
  await shot(app, "a-add-plugin", page, tag);
  await settings(app, "integrations", "git");
  await shot(app, "a-git-retired", page, tag);

  // Surface C: one integration, a profile, a place's access, the member's plugin and a custom connection (Custom).
  await settings(app, "integrations", "plugins", "com.example.weatherdesk");
  await shot(app, "c-plugin-custom", `${page} && !!document.querySelector('.us-page .u-bar-end .um-int-tier-custom')`, tag);
  const custom = rows(app.hub, "connection").find((c) => c.name === "Deploy tool");
  if (custom) {
    await settings(app, "integrations", custom.id);
    await shot(app, "c-connection-custom", `${page} && !!document.querySelector('.us-page .u-bar-end .um-int-tier-custom')`, tag);
  } else missed.push(`c-connection-custom-${tag}: no Deploy tool`);
  await settings(app, "integrations", "your-browser");
  await shot(app, "c-your-browser", page, tag);
  await settings(app, "integrations", "docker");
  await shot(app, "c-docker", page, tag);
  await settings(app, "integrations", "github");
  await shot(app, "c-github", page, tag);
  await settings(app, "integrations", "github", "work");
  await shot(app, "c-github-profile-work", page, tag);
  await settings(app, "integrations", "notion");
  await shot(app, "c-notion", page, tag);
  await settings(app, "integrations", "github");
  await app.until(page, 10_000).catch(() => {});
  const opened = await app.run(`(() => { const s = [...document.querySelectorAll('.us-sec')].find((s) => /^Access/.test(s.querySelector('h2')?.textContent.trim() ?? '')); const b = s?.querySelector('button.us-row, .us-row-go'); if (!b) return false; b.click(); return true; })()`);
  if (opened) await shot(app, "c-access-sheet", SHEET, tag);
  else missed.push(`c-access-sheet-${tag}: no Access row to press`);
  await closeSheets(app);

  // Surface B: the sheet, for a key with fields and secrets, several ways in, the extension's Decide and Set up.
  for (const [id, name] of [["contabo", "b-sheet-keys-contabo"], ["emails", "b-sheet-providers-email"], ["whoop", "b-sheet-oauth-fields-whoop"], ["wacli", "b-sheet-qr-whatsapp"], ["imessage", "b-sheet-permission-imessage"], ["agent-browser", "b-sheet-none-web-browser"]]) {
    await settings(app, "integrations", id);
    await app.until(page, 10_000).catch(() => {});
    const ok = await primary(app);
    if (!ok) {
      missed.push(`${name}-${tag}: no Connect on ${id}'s page`);
      continue;
    }
    await shot(app, name, SHEET, tag);
    if (id === "emails") {
      await app.run(`(() => { const b = document.querySelector('.u-sheet .us-rows button, .u-sheet .u-seg button'); b?.click(); return !!b; })()`);
      await shot(app, "b-sheet-providers-email-way", SHEET, tag);
    }
    await closeSheets(app);
    await wait(250);
  }
  // Your Browser: Pair another browser, at its live setup (Set up), and its Decide from the catalog.
  await settings(app, "integrations", "your-browser");
  await app.until(page, 10_000).catch(() => {});
  if (await press(app, ".us-page", "Pair another browser")) await shot(app, "b-sheet-extension-setup", SHEET, tag);
  else missed.push(`b-sheet-extension-setup-${tag}: no Pair another browser`);
  await closeSheets(app);

  // Where else the area is met: a project's page, a machine's page.
  if (w.project) {
    await settings(app, "projects", w.project);
    await shot(app, "x-project-integrations", null, tag);
    await app.run(`(() => { const h = [...document.querySelectorAll('h2')].find((h) => h.textContent.trim() === 'Integrations'); h?.scrollIntoView({ block: 'start' }); return !!h; })()`);
    await shot(app, "x-project-integrations-section", null, tag);
  }
  if (w.studio) {
    await settings(app, "places", w.studio.id);
    await app.run(`(() => { const h = [...document.querySelectorAll('h2')].find((h) => h.textContent.trim() === 'Integrations kept here'); h?.scrollIntoView({ block: 'start' }); return !!h; })()`);
    await shot(app, "x-machine-kept-here", page, tag);
  }

  // Surface D: the thread's two cards, and the request in Inbox.
  if (w.thread) {
    await go(app, { kind: "thread", id: w.thread }, w.threadProject);
    await app.run(`(() => { const c = document.querySelector('.um-int-asked, [data-int-card], details.ue-card'); c?.scrollIntoView({ block: 'center' }); return !!c; })()`);
    await shot(app, "d-thread-cards", `document.body.textContent.includes('Not now') || document.body.textContent.includes('Allow once')`, tag);
  }
  await go(app, { kind: "needs" });
  await shot(app, "d-inbox", `!!document.querySelector('.col')`, tag);
  const askOpened = await app.run(`(() => { const r = [...document.querySelectorAll('button, a')].find((b) => /GitHub/.test(b.textContent) && /access|use/i.test(b.textContent)); if (!r) return false; r.click(); return true; })()`);
  if (askOpened) await shot(app, "d-inbox-access-request", `document.body.textContent.includes('Allow once')`, tag);
  else missed.push(`d-inbox-access-request-${tag}: no request row in Inbox`);
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

for (const [view, width, height, finger] of VIEWS) {
  // SHOTS_DIST: a build of its own, so a lint reading dist/ meanwhile is left alone.
  const app = await openApp({ width, height, plugins: true, room: WAKE_ROOM, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    // Each view is a demo of its own (openApp starts one): first with nothing connected, then seeded the same way.
    unseed(app);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PLUGIN_STUB });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: "about:blank" });
      await wait(300);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?empty=1${mode === "paper" ? "&mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await wait(400);
      await walkEmpty(app, `${view}-${mode === "ink" ? "dark" : "light"}`);
    }
    const seeded = seed(app);
    // A thread asks for integrations; its agent's calls are the hub's own (demo/run.mjs, "show me integrations").
    // A thread of its own in the project, so its turn starts at once (as steer-scroll.test.mjs makes one).
    const made = cmd(app.hub, "thread.create", { project: seeded.project ?? null, title: "Checkout errors", harness: "claude-code" });
    const thread = made?.result?.output?.row?.id ?? made?.output?.row?.id ?? made?.result?.row?.id ?? null;
    console.log(`seed: thread: ${thread ?? said(made)}`);
    if (thread) {
      console.log(`seed: ask thread: ${said(cmd(app.hub, "thread.send", { thread, text: "show me integrations" }))}`);
      seeded.thread = thread;
      seeded.threadProject = rows(app.hub, "thread").find((x) => x.id === thread)?.project ?? null;
      for (let i = 0; i < 60 && !rows(app.hub, "integration_access_request").length; i++) await wait(500);
      for (const f of ["integration-turn.json", "integration-calls.json"]) {
        try {
          console.log(`seed: ${f}: ${readFileSync(join(dirname(app.hub), f), "utf8").slice(0, 1200)}`);
        } catch {
          console.log(`seed: no ${f}`);
        }
      }
    }
    console.log(`seed: ${rows(app.hub, "integration_access_request").length} access request(s)`);
    // Your Browser's live checklist needs the page to know its machine (Ruling 44: the desktop app says it) and a
    // machine that runs the helper; the stand-in answers as one whose extension is on and not yet paired.
    const poll = { kind: "pair_status", helper_installed: true, daemon_running: true, extension_connected: true, paired: false, browsers: [], detected_browsers: ["Chrome", "Edge"] };
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ here: seeded.studio?.id, poll }) });
    for (const mode of ["ink", "paper"]) {
      // A new document each time (Ink's address differs from the first only by its hash), so the stand-in runs first.
      await app.send("Page.navigate", { url: "about:blank" });
      await wait(300);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await wait(400);
      await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, seeded);
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "manifest.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed }, null, 1));
await contactSheets();
console.log(`shots: ${taken.length} taken in ${out}`);
if (missed.length) console.log(`shots: not taken:\n  ${missed.join("\n  ")}`);

/**
 * The index sheets: one per surface (a, b, c, d, x) and size, every picture of it in Dark and Light side by side under
 * its name, drawn by a Chrome of its own (no image tool needed) as a JPEG.
 */
async function contactSheets() {
  const names = taken.map((f) => f.slice(out.length + 1)).sort();
  const groups = new Map();
  for (const f of names) {
    const m = /^([a-z])-(.+)-(desktop|tablet|phone)-(dark|light)\.png$/.exec(f);
    if (!m) continue;
    const key = `${m[1]}-${m[3]}`;
    if (!groups.has(key)) groups.set(key, new Map());
    const g = groups.get(key);
    const route = `${m[1]}-${m[2]}`;
    g.set(route, { ...(g.get(route) ?? {}), [m[4]]: f });
  }
  if (!groups.size) return;
  const app = await openApp({ width: 1600, height: 1000, bare: true, scale: 1, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) }).catch((e) => (console.log(`sheets: no browser: ${e.message}`), null));
  if (!app) return;
  try {
    const { targetId } = await app.cdp("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
    await app.cdp("Page.enable", {}, sessionId);
    let made = 0;
    for (const [key, routes] of groups) {
      const col = key.endsWith("desktop") ? 520 : key.endsWith("tablet") ? 300 : 200;
      const cells = [...routes].map(([route, v]) => {
        const img = (f) => (f ? `<img src="data:image/png;base64,${readFileSync(join(out, f)).toString("base64")}" style="width:${col}px;display:block;border:1px solid #444">` : `<div style="width:${col}px;height:${col}px;border:1px dashed #a33;color:#a33">missing</div>`);
        return `<figure style="margin:0;display:grid;gap:4px"><figcaption style="font:600 13px system-ui;color:#ddd">${route}</figcaption><div style="display:flex;gap:6px">${img(v.dark)}${img(v.light)}</div></figure>`;
      });
      const html = `<!doctype html><body style="margin:0;padding:16px;background:#1b1c1a"><h1 style="font:700 18px system-ui;color:#fff;margin:0 0 12px">Integrations Wave B: ${key} (Dark, Light)</h1><div style="display:flex;flex-wrap:wrap;gap:18px">${cells.join("")}</div></body>`;
      const { frameTree } = await app.cdp("Page.getFrameTree", {}, sessionId);
      await app.cdp("Emulation.setDeviceMetricsOverride", { width: 1600, height: 1000, deviceScaleFactor: 0, mobile: false }, sessionId);
      await app.cdp("Page.setDocumentContent", { frameId: frameTree.frame.id, html }, sessionId);
      await wait(600);
      const { cssContentSize } = await app.cdp("Page.getLayoutMetrics", {}, sessionId);
      const g = await app.cdp("Page.captureScreenshot", { format: "jpeg", quality: 82, captureBeyondViewport: true, clip: { x: 0, y: 0, width: 1600, height: Math.ceil(cssContentSize.height), scale: 1 } }, sessionId);
      writeFileSync(join(sheets, `sheet-${key}.jpg`), Buffer.from(g.data, "base64"));
      made++;
    }
    console.log(`sheets: ${made} contact sheets in ${sheets}`);
  } finally {
    await app.close();
  }
}
