// Pictures of Your Browser with every Chromium browser and Dia among them (wiki
// `architecture/integrations/your-browser-and-dia-unification` 4, itm_01MAED3K0PSNSPX3CSVN31BF3R), in the real app,
// for the UI quality gate's screenshot pack (engineering/ui-quality-gate, Layer 2): a desktop's 1440x900 (a mouse), an
// iPad's 834x1194 and a phone's 390x844 (a finger), in Ink and Paper. Not a test: it says what it could not reach
// and goes on, and writes `shots.json` beside the pictures (what each was taken at, overflow and the chips' heights).
//
//   CHROME=… node test/your-browser-unified-shots.mjs <folder>
//
// The demo's Studio server says it is a Mac (`studioOs`), so Dia is offered; its checklist is the e2e stand-in's
// (`integrations-stand-in.mjs`): six Chromium browsers and Dia found there. The states, each at the views and modes the
// Step 4 matrix asks for (`WANT`):
//   1  sheet-mac / sheet-mac-others   the sheet on a Mac, six found and Dia third; Other browsers opened
//   2  sheet-dia-standard / -readonly Dia chosen: its consent words, debug mode at Standard; Read-only
//   3  sheet-add                      Add a browser: Added chips, Dia chosen where it is connected (Allow again)
//   4  sheet-r44                      a phone (no desktop bridge): Edge chosen, the Ruling 44 note, Close
//   5  sheet-none                     nothing found on the Mac: Chrome, Edge and Dia still offered
//   6  offer-mac / offer-linux        the page before anything is connected; with no Mac: no Dia tool under What runs
//   7  detail-dia / ledger-dia        Dia alone connected: its page, and the Added tab's folded row
//   8  detail-both(-bottom)           Chrome, Brave and Dia: the page's top, then Access, Runs on, What runs, Disconnect
//   9  access-before-dia              Every profile given before Dia: Brave and Chrome Standard, Dia No access
//   9b access-many(-open)             thirteen projects: the ones alike in one row, and that row unfolded
//   10 deep-dia                       …/dia/<profile>: Dia's profile page, its Back to Your Browser
//   11 sheet-done                     Dia connected through the sheet: its last step
//   12 detail-well / confirm-both     Chrome, Brave and Dia, all well: the page, and Disconnect's confirm

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "your-browser-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const taken = [];
const geometry = {};
const MAC_OS = "macOS 26.1";

/** Which views and modes each state is taken at: `desktop-dark`, `phone-light`, … */
const WANT = {
  "offer-mac": ["desktop-dark", "desktop-light", "tablet-light", "phone-dark", "phone-light"],
  "sheet-mac": ["desktop-dark", "desktop-light", "phone-light"],
  "sheet-mac-others": ["desktop-dark", "desktop-light", "phone-light"],
  "sheet-dia-standard": ["desktop-dark", "desktop-light", "phone-light"],
  "sheet-dia-readonly": ["desktop-dark", "desktop-light"],
  "sheet-add": ["desktop-dark", "phone-light"],
  "sheet-r44": ["phone-dark", "phone-light"],
  "sheet-none": ["desktop-dark"],
  "offer-linux": ["desktop-light"],
  "detail-dia": ["desktop-dark", "desktop-light", "tablet-dark"],
  "ledger-dia": ["desktop-dark", "desktop-light", "tablet-dark"],
  "detail-both": ["desktop-dark", "desktop-light", "tablet-light", "phone-dark"],
  "detail-both-bottom": ["desktop-dark", "desktop-light", "tablet-light", "phone-dark"],
  "access-before-dia": ["desktop-dark", "desktop-light", "phone-light"],
  "access-many": ["desktop-dark", "tablet-light", "phone-light"],
  "access-many-open": ["desktop-light", "phone-dark"],
  "deep-dia": ["desktop-dark"],
  "sheet-done": ["desktop-dark", "phone-light"],
  "detail-well": ["desktop-dark", "phone-light"],
  "confirm-both": ["desktop-dark", "phone-light"],
};
const wanted = (name, tag) => (WANT[name] ?? []).includes(tag);
const wantsAny = (names, tag) => names.some((n) => wanted(n, tag));

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return { ok: false, error: String(e.stderr || e.message).slice(0, 300) };
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const go = (app, screen) => app.run(`(__pill.go({ project: null, screen: ${J(screen)} }), true)`);
const settings = (app, ...path) => go(app, { kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) });
const TITLE = `(document.querySelector('.us-page #us-t')?.textContent.trim() ?? '')`;
const SHEET = `document.querySelector('.um-int-sheet')`;

/** What a picture was taken at: the pointer, sideways overflow, the chips' sizes and whether any clips. */
const GEO = `(() => {
  const chips = [...document.querySelectorAll('.um-int-sheet .um-int-chip, .um-int-sheet .um-int-chips-more')].map((c) => { const r = c.getBoundingClientRect(); return { t: c.textContent.trim(), w: Math.round(r.width), h: Math.round(r.height), right: Math.round(r.right) }; });
  const body = document.querySelector('.um-int-sheet .u-sheet-b');
  const edge = body ? Math.round(body.getBoundingClientRect().right) : innerWidth;
  return { at: document.documentElement.dataset.uAt ?? null, coarse: matchMedia('(pointer: coarse)').matches, overflowX: document.scrollingElement.scrollWidth > innerWidth, chips, clipped: chips.filter((c) => c.right > edge).map((c) => c.t), hosts: document.querySelectorAll('#int-host').length };
})()`;

async function shot(app, name, ready, tag) {
  if (!wanted(name, tag)) return;
  const key = `${name}-${tag}`;
  try {
    await app.until(ready, 15_000);
    await wait(600);
    const file = join(out, `${key}.png`);
    await app.shot(file);
    taken.push(file);
    geometry[key] = await app.run(GEO);
  } catch (e) {
    missed.push(`${key}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

/** Presses the visible button in `scope` whose words match, as a mouse does. */
async function press(app, scope, words) {
  const at = await app.run(`(() => {
    const re = new RegExp(${J(words.source)}, ${J(words.flags)});
    const all = [...document.querySelectorAll(${J(`${scope} button, ${scope} [role=radio], ${scope} [role=tab]`)})].filter((b) => b.getClientRects().length && !b.disabled);
    const b = all.filter((b) => re.test((b.textContent || '').trim()) || re.test(b.getAttribute('aria-label') || '')).at(-1);
    if (!b) return null; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  if (!at) return false;
  await wait(150);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  return true;
}
const closeSheet = async (app) => {
  await app.run(`(document.querySelector('.um-int-sheet .u-sheet-x')?.click(), true)`).catch(() => {});
  await app.until(`!${SHEET}`, 5_000).catch(() => {});
  await wait(300);
};
const chipChecked = (id) => `${SHEET}?.querySelector('.um-int-chip[data-browser="${id}"]')?.getAttribute('aria-checked') === 'true'`;
const setPoll = (app, detected) => app.run(`(globalThis.__wbPoll = ${J({ kind: "pair_status", helper_installed: false, daemon_running: false, extension_connected: false, paired: false, browsers: [], detected_browsers: detected })}, true)`);

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

const FOUND = ["chrome", "arc", "dia", "brave", "helium", "edge", "vivaldi"];

const open = async (app, mode, finger) => {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
  if (finger && !(await app.run(`matchMedia('(pointer: coarse)').matches`))) missed.push(`${mode}: no coarse pointer where one was wanted`);
};
async function openSheet(app, tag, from = /^Connect$/, scope = ".us-page") {
  if (!(await press(app, scope, from))) {
    missed.push(`sheet-${tag}: no ${from.source} in ${scope}`);
    return false;
  }
  try {
    await app.until(`!!${SHEET}?.querySelector('.um-int-chip')`, 15_000);
    // The chips are held hidden while the machine is first asked (`data-wait`): a press then would land on nothing.
    await app.until(`!${SHEET}?.querySelector('.um-int-chips[data-wait]')`, 10_000).catch(() => {});
    await wait(500);
    return true;
  } catch {
    missed.push(`sheet-${tag}: no chips`);
    return false;
  }
}

/** Nothing connected yet: the sheet on a Mac, Dia chosen, nothing found, and (a phone) Ruling 44. */
async function before(app, tag, phone) {
  if (!wantsAny(["offer-mac", "sheet-mac", "sheet-mac-others", "sheet-dia-standard", "sheet-dia-readonly", "sheet-r44", "sheet-none"], tag)) return;
  await setPoll(app, FOUND);
  await settings(app, "your-browser");
  await app.until(`${TITLE} === 'Your Browser'`, 15_000).catch(() => {});
  await shot(app, "offer-mac", `!!document.querySelector('section:has(#int-setup) .um-int-setup-guide')`, tag);
  if (await openSheet(app, tag)) {
    await shot(app, "sheet-mac", `!!${SHEET}?.querySelector('.um-int-chip[data-browser="brave"]') && !!${SHEET}?.querySelector('.um-int-chip[data-browser="dia"]')`, tag);
    if (wanted("sheet-mac-others", tag)) {
      if (await press(app, ".um-int-sheet", /^Other browsers$/)) await shot(app, "sheet-mac-others", `!!${SHEET}?.querySelector('.um-int-chip[data-browser="chrome_canary"]')`, tag);
      else missed.push(`sheet-mac-others-${tag}: no Other browsers`);
    }
    if (wantsAny(["sheet-dia-standard", "sheet-dia-readonly"], tag)) {
      if (await press(app, ".um-int-sheet .um-int-chips", /^Dia/)) {
        await shot(app, "sheet-dia-standard", `${chipChecked("dia")} && /debug mode/.test(${SHEET}?.innerText ?? '')`, tag);
        if (await press(app, ".um-int-sheet", /^Read-only/)) await shot(app, "sheet-dia-readonly", `${chipChecked("dia")} && !/debug mode/.test(${SHEET}?.innerText ?? '')`, tag);
        else missed.push(`sheet-dia-readonly-${tag}: no Read-only`);
      } else missed.push(`sheet-dia-${tag}: no Dia chip`);
    }
    if (phone && wanted("sheet-r44", tag)) {
      if (await press(app, ".um-int-sheet .um-int-chips", /^Edge/)) await shot(app, "sheet-r44", `${chipChecked("edge")} && /Pair Edge from Pill's desktop app/.test(${SHEET}?.innerText ?? '') && [...${SHEET}.querySelectorAll('.u-sheet-f button')].some((b) => b.textContent.trim() === 'Close')`, tag);
      else missed.push(`sheet-r44-${tag}: no Edge chip`);
    }
    await closeSheet(app);
  }
  if (wanted("sheet-none", tag)) {
    await setPoll(app, []);
    // A page loaded again: what the machine was last found to have (`foundOn`) is not kept from the read before.
    await open(app, tag.endsWith("dark") ? "ink" : "paper", false);
    await setPoll(app, []);
    await settings(app, "your-browser");
    if (await openSheet(app, tag)) {
      await shot(app, "sheet-none", `!!${SHEET}?.querySelector('.um-int-chip[data-browser="dia"]') && !${SHEET}?.querySelector('.um-int-chips[data-wait]')`, tag);
      await closeSheet(app);
    }
    await setPoll(app, FOUND);
  }
}

/** Dia alone connected: its page, and the Added tab. */
async function diaOnly(app, tag) {
  if (!wantsAny(["detail-dia", "ledger-dia"], tag)) return;
  await settings(app, "your-browser");
  await shot(app, "detail-dia", `${TITLE} === 'Your Browser' && !!document.querySelector('section[data-sec-name="Profiles"]') && /By Pill/.test(document.querySelector('section[data-sec-name="What runs"]')?.innerText ?? '')`, tag);
  await settings(app);
  if (await press(app, ".um-int-tabs", /^Added/)) await shot(app, "ledger-dia", `/Your Browser/.test(document.querySelector('.um-int-shelf')?.innerText ?? '')`, tag);
  else if (wanted("ledger-dia", tag)) missed.push(`ledger-dia-${tag}: no Added tab`);
}

/** Chrome, Brave and Dia connected, Every profile given on Your Browser before Dia. */
async function both(app, tag) {
  await settings(app, "your-browser");
  await shot(app, "detail-both", `${TITLE} === 'Your Browser' && !!document.querySelector('section[data-sec-name="Profiles"]') && /Dia/.test(document.querySelector('section[data-sec-name="Profiles"]')?.innerText ?? '')`, tag);
  if (wanted("detail-both-bottom", tag)) {
    await app.run(`(document.querySelector('section[data-sec-name="Access"]')?.scrollIntoView({ block: 'start' }), true)`);
    await shot(app, "detail-both-bottom", `!!document.querySelector('#int-host')`, tag);
  }
  if (wanted("access-before-dia", tag)) {
    if (await press(app, 'section[data-sec-name="Access"]', /Personal & Home/)) {
      await shot(app, "access-before-dia", `/Your Browser in/.test(${SHEET}?.innerText ?? '') && /Dia/.test(${SHEET}?.innerText ?? '')`, tag);
      await closeSheet(app);
    } else missed.push(`access-before-dia-${tag}: no Personal & Home row`);
  }
  if (wanted("sheet-add", tag)) {
    await settings(app, "your-browser");
    await app.until(`!!document.querySelector('section[data-sec-name="Profiles"]')`, 10_000).catch(() => {});
    if (await openSheet(app, tag, /^Add browser/, 'section[data-sec-name="Profiles"]')) {
      if (await press(app, ".um-int-sheet .um-int-chips", /^Dia/)) await shot(app, "sheet-add", `${chipChecked("dia")} && /already connected/.test(${SHEET}?.innerText ?? '') && /Added/.test(${SHEET}?.innerText ?? '')`, tag);
      else missed.push(`sheet-add-${tag}: no Dia chip`);
      await closeSheet(app);
    }
  }
  if (wanted("deep-dia", tag)) {
    const dia = rows(app.hub, "integration_profile").find((p) => p.integration_id === "dia");
    await settings(app, "dia", dia?.slug || dia?.id || "");
    await shot(app, "deep-dia", `${TITLE} === 'Dia' && !!document.querySelector('.us-page')`, tag);
  }
}

const seedDia = (hub, node) => {
  cmd(hub, "integration.connect", { integration_id: "dia", default_node: node.id });
  const p = cmd(hub, "integration.profile_add", { integration_id: "dia", name: "Dia", account_label: `Dia on ${node.name}`, node: node.id, capability_tier: "standard" });
  if (p?.ok === false) missed.push(`seed Dia: ${J(p).slice(0, 200)}`);
};
const seedChromium = (hub, node) => {
  const k = cmd(hub, "integration.connect", { integration_id: "your-browser", default_node: node.id });
  if (k?.ok === false) missed.push(`seed connect: ${J(k).slice(0, 200)}`);
  for (const [name, app_, id] of [["Chrome", "Google Chrome", "chrome-shot"], ["Brave", "Brave Browser", "brave-shot"]]) {
    const o = cmd(hub, "integration.profile_add", { integration_id: "your-browser", name, account_label: `${name} on ${node.name}`, node: node.id, capability_tier: "standard", fields: { browser_id: id, browser_app: app_, browser_name: name } });
    if (o?.ok === false) missed.push(`seed ${name}: ${J(o).slice(0, 200)}`);
  }
  // Every profile at Standard in Personal & Home, given before Dia's access was set there.
  const a = cmd(hub, "integration.set_access", { place: { kind: "home" }, integration_id: "your-browser", all_profiles: true, max_capability_tier: "standard", profiles: [] });
  if (a?.ok === false) missed.push(`seed access: ${J(a).slice(0, 200)}`);
};

const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];

for (const [view, width, height, finger] of VIEWS) {
  const phone = view === "phone";
  const app = await openApp({ width, height, plugins: true, hover: !finger, studioOs: MAC_OS });
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const nodes = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox);
    const studio = nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0];
    // A phone is never the desktop app: no host proof, so pairing sends the member there (Ruling 44).
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ poll: { kind: "pair_status", detected_browsers: FOUND, browsers: [] }, ...(phone ? {} : { here: studio?.id }) }) });
    for (const [mode, word] of MODES) {
      await open(app, mode, finger);
      await before(app, `${view}-${word}`, phone);
    }
    seedDia(app.hub, studio);
    for (const [mode, word] of MODES) {
      if (!wantsAny(["detail-dia", "ledger-dia"], `${view}-${word}`)) continue;
      await open(app, mode, finger);
      await diaOnly(app, `${view}-${word}`);
    }
    seedChromium(app.hub, studio);
    for (const [mode, word] of MODES) {
      const tag = `${view}-${word}`;
      if (!wantsAny(["detail-both", "detail-both-bottom", "access-before-dia", "sheet-add", "deep-dia"], tag)) continue;
      await open(app, mode, finger);
      await both(app, tag);
    }
    // Thirteen projects, all but Personal & Home with no access: one row for them, then unfolded.
    for (let n = 1; n <= 8; n++) cmd(app.hub, "project.create", { name: `Client ${String(n).padStart(2, "0")}` });
    for (const [mode, word] of MODES) {
      const tag = `${view}-${word}`;
      if (!wantsAny(["access-many", "access-many-open"], tag)) continue;
      await open(app, mode, finger);
      await settings(app, "your-browser");
      await app.until(`!!document.querySelector('.um-int-acc-g')`, 15_000).catch(() => {});
      await app.run(`(document.querySelector('section[data-sec-name="Access"]')?.scrollIntoView({ block: 'start' }), true)`);
      await shot(app, "access-many", `document.querySelector('.um-int-acc-g')?.getAttribute('aria-expanded') === 'false'`, tag);
      await app.run(`(document.querySelector('.um-int-acc-g')?.click(), true)`);
      await shot(app, "access-many-open", `document.querySelector('.um-int-acc-g')?.getAttribute('aria-expanded') === 'true'`, tag);
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

/** Dia connected through the sheet, to its last step; then the browsers beside it, all well, and Disconnect's confirm. */
for (const [view, width, height, finger] of VIEWS) {
  const [mode, word] = view === "phone" ? MODES[1] : MODES[0];
  const tag = `${view}-${word}`;
  if (!wantsAny(["sheet-done", "detail-well", "confirm-both"], tag)) continue;
  const app = await openApp({ width, height, plugins: true, hover: !finger, studioOs: MAC_OS });
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const nodes = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox);
    const studio = nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0];
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ poll: { kind: "pair_status", detected_browsers: FOUND, browsers: [] }, here: studio?.id }) });
    await open(app, mode, finger);
    await settings(app, "your-browser");
    await app.until(`${TITLE} === 'Your Browser'`, 15_000).catch(() => {});
    if (await openSheet(app, tag)) {
      const allowed = `[...${SHEET}.querySelectorAll('.u-sheet-f button')].some((b) => b.textContent.trim() === 'Connect' && !b.disabled) && /Allowed/.test(${SHEET}.innerText)`;
      await press(app, ".um-int-sheet .um-int-chips", /^Dia/);
      await app.until(allowed, 15_000).catch(() => {});
      await press(app, ".um-int-sheet .u-sheet-f", /^Connect$/);
      await shot(app, "sheet-done", `/Dia on [^\\n]+\\s+Connected/.test(${SHEET}?.innerText ?? '')`, tag);
      await press(app, ".um-int-sheet .u-sheet-f", /^Done$/);
      await app.until(`!${SHEET}`, 10_000).catch(() => {});
    }
    seedChromium(app.hub, studio);
    const { refused } = signInSeeded(HUB, app.hub, (p) => p.integration_id === "dia" || p.integration_id === "your-browser");
    if (refused.length) missed.push(`sign in ${tag}: ${J(refused).slice(0, 200)}`);
    await settings(app, "your-browser");
    await shot(app, "detail-well", `/Status\\s+Connected/.test(document.querySelector('section[data-sec-name="Health"]')?.innerText ?? '')`, tag);
    if (await press(app, ".us-page", /^Disconnect Your Browser$/)) await shot(app, "confirm-both", `/Disconnect Your Browser\\?/.test(document.body.innerText)`, tag);
    else missed.push(`confirm-both-${tag}: no Disconnect`);
  } catch (e) {
    missed.push(`done ${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

// A workspace with no Mac (the Studio server says nothing of its system): Your Browser's offer has no Dia tool.
if (!process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes("desktop")) {
  const app = await openApp({ width: 1440, height: 900, plugins: true, hover: true });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({}) });
    await open(app, "paper", false);
    await settings(app, "your-browser");
    await shot(app, "offer-linux", `${TITLE} === 'Your Browser' && !!document.querySelector('.us-page .um-int-intro') && !/Dia/.test(document.querySelector('section[data-sec-name="What runs"]')?.innerText ?? 'Dia')`, "desktop-light");
  } catch (e) {
    missed.push(`linux: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "shots.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed, geometry }, null, 2));
console.log(`your-browser shots: ${taken.length} taken, ${missed.length} missed`);
for (const m of missed) console.log(`  missed: ${m}`);
for (const [k, g] of Object.entries(geometry)) if (g?.overflowX || g?.clipped?.length || g?.hosts > 1) console.log(`  layout: ${k} ${J(g)}`);
