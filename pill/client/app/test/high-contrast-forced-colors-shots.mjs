// Pictures of Windows' High Contrast (`forced-colors: active`) in the running app, for the UI quality gate's look by eye
// (engineering/ui-quality-gate): where one is (the open View's row and Home's tile, a project's tile, an open discussion
// under a mouse and swiped by a finger, an open outcome, the phone's dock, the Assistant's rows and its filled buttons), the fields (Settings' search, a list's, a count, a role's sheet, a sealed
// secret), a sheet's edge and a harness's Source choice, at the desktop (1440x900, a mouse), a tablet (834x1194, a finger)
// and a phone (390x844, a finger), in the dark and the light High Contrast; each also as it was (`-before`: this change's
// own rules taken out of the page, and the older class it dropped put back on the Source choice). The Source choice is
// shown with no forced colors too, before and after; the rest so on the desktop alone, as the control. What it shares with
// high-contrast-forced-colors.test.mjs is exported. Not a test of the suite.
//
//   CHROME=… node test/high-contrast-forced-colors-shots.mjs <folder>

import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { ROUTES, opened, seed } from "./input-counter-sizing.mjs";

const J = JSON.stringify;
export const wait = (ms) => new Promise((r) => setTimeout(r, ms));
/** The demo hub's settings `had` (PILL_DEMO_HUB_ENV), with `feature` on too: what else they set, or turn off, stays so. */
export function offering(had, feature) {
  const env = JSON.parse(had || "{}");
  const words = (env.PILL_HUB_FEATURES ?? "").split(",").map((w) => w.trim()).filter((w) => w && w !== feature);
  return JSON.stringify({ ...env, PILL_HUB_FEATURES: [...words, feature].join(",") });
}
export const VIEWS = [
  { view: "desktop", width: 1440, height: 900, finger: false },
  { view: "tablet", width: 834, height: 1194, finger: true },
  { view: "phone", width: 390, height: 844, finger: true },
];
export const MODES = ["ink", "paper"];

/** The media a page is drawn for: the pointer's, the system's scheme (High Contrast's palette follows it; the app's mode unless said), forced colors. */
export const media = ({ finger, mode, forced, scheme = mode }) => [
  ...["hover", "any-hover"].map((name) => ({ name, value: finger ? "none" : "hover" })),
  ...["pointer", "any-pointer"].map((name) => ({ name, value: finger ? "coarse" : "fine" })),
  { name: "prefers-color-scheme", value: scheme === "ink" ? "dark" : "light" },
  { name: "forced-colors", value: forced ? "active" : "none" },
];

/** The app at `hash`, in one mode, with forced colors or without, waited on until `ready`, and `settle` ms more. */
export async function at(app, { width, height, finger, mode, scheme, forced, hash, ready, settle = 600 }) {
  await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: media({ finger, mode, scheme, forced }) });
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  // From a blank page: a move to another `#` alone keeps the document, and the stylesheets BEFORE took rules out of.
  await app.send("Page.navigate", { url: "about:blank" });
  // Waited on: Chrome never answers a second `Page.navigate` sent while it is still leaving a page that asks first (a save is out).
  await app.until(`location.href === "about:blank"`, 10_000);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.until(`matchMedia('(forced-colors: active)').matches === ${!!forced}`, 5_000);
  await app.until(ready, 30_000);
  await app.run(`document.fonts.ready.then(() => true)`);
  if (settle) await wait(settle);
}

const PAGE = `!!document.querySelector('.us-page #us-t')?.textContent`;
export const HARNESS = { name: "harness", hash: "#/settings/models/claude-code", ready: `${PAGE} && !!document.querySelector('.us-page .hx-seg') && !!document.querySelector('.us-page .u-btn')` };
/** Every sheet where it stands: it opens from 98.5% of its size, and on a busy machine is still growing after any fixed wait. */
const still = (app) => app.until(`[...document.querySelectorAll('.u-sheet-in')].every((e) => e.getAnimations().every((a) => a.playState !== 'running'))`, 15_000);
/** WhatsApp's setup sheet: "Can do" is a choice, its foot a primary button beside a second one. */
export const SETUP = { name: "setup", hash: "#/settings/integrations/wacli", ready: `${PAGE} && !!document.querySelector('.us-page .u-btn.pri')` };
export async function openSetup(app) {
  await app.run(`(document.querySelector('.us-page .u-btn.pri').click(), true)`);
  await app.until(`!!document.querySelector('.u-sheet .u-seg') && !!document.querySelector('.u-sheet .u-sheet-f .u-btn')`, 15_000);
  await wait(500);
  await still(app);
}

/** A new Home discussion: the model's and the place's chips, buttons of the kit's own, in the composer's bar. */
export const COMPOSER = { name: "composer", hash: "", ready: `!!document.querySelector('.col, .main')` };
export async function openComposer(app) {
  await app.run(`(__pill.go({ project: null, screen: { kind: "new" } }), true)`);
  await app.until(`!!document.querySelector('.comp .u-mp-chip')`, 15_000);
  await wait(500);
}

const SLUG = "high-contrast";
const HTML = `<main class="u-page"><section class="u-sec"><h2 class="u-h2">Open issues</h2>
<div class="u-seg" aria-label="Show"><button type="button" aria-pressed="true">Open</button><button type="button" aria-pressed="false">Waiting</button><button type="button" aria-pressed="false" disabled>Closed</button></div>
<div class="u-seg" role="tablist" aria-label="Group by"><span role="tab" tabindex="0" aria-selected="true">Owner</span><span role="tab" tabindex="-1" aria-selected="false">Priority</span></div>
<div class="u-seg" role="radiogroup" aria-label="Density"><button type="button" role="radio" aria-checked="true">Compact</button><button type="button" role="radio" aria-checked="false">Roomy</button></div>
<div class="u-seg" aria-label="Sort"><button type="button" data-on="true">Newest</button><button type="button">Oldest</button></div>
<div class="acts"><button type="button" class="u-btn pri">Save</button><button type="button" class="u-btn">Refresh</button><button type="button" class="u-btn quiet">Cancel</button><button type="button" class="u-btn danger">Remove</button><button type="button" class="u-btn soft">Archive</button><button type="button" class="u-btn line">Details</button><button type="button" class="u-btn" disabled>Export</button><button type="button" class="u-btn pri" disabled>Send</button></div>
</section></main><style>.u-sec{display:grid;gap:12px;justify-items:start}.acts{display:flex;flex-wrap:wrap;gap:8px}</style><script>pill.ready();</script>`;
/** A View on the kit alone, on Home: every way a choice says it is made, every button. */
export function seedView(app) {
  if (!rows(app.hub, "sidebar_page").some((r) => r.slug === SLUG && !r.project)) cmd(app.hub, "sidebar_page.upsert", { home: true, slug: SLUG, title: "High contrast", icon: "check-square", html: HTML });
}
export const VIEW = { name: "view", hash: "", ready: `!!document.querySelector('.col, .main')` };
/**
 * Opens the View and attaches to its own frame (a process of its own, told the same media): `run` an expression there,
 * `hold` the nth element of a selector in states such as `hover` as the inspector does (none lets it go), its fade over.
 */
export async function openView(app, features) {
  await app.run(`(__pill.go({ project: null, screen: { kind: "view", slug: ${J(SLUG)} } }), true)`);
  await app.until(`(() => { const e = document.querySelector('.vw-screen iframe'); return !!e && e.getBoundingClientRect().height > 0; })()`, 30_000);
  let target;
  for (let tries = 0; tries < 200 && !target; tries++) {
    target = (await app.cdp("Target.getTargets", {})).targetInfos.find((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"));
    if (!target) await wait(50);
  }
  if (!target) throw new Error("no View frame of its own");
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: target.targetId, flatten: true });
  await app.cdp("Emulation.setEmulatedMedia", { features }, sessionId);
  const run = async (expression) => {
    const { result, exceptionDetails } = await app.cdp("Runtime.evaluate", { expression, returnByValue: true }, sessionId);
    if (exceptionDetails) throw new Error(`in the View: ${J(exceptionDetails).slice(0, 600)}`);
    return result.value;
  };
  let drawn = false;
  for (let tries = 0; tries < 100 && !drawn; tries++) {
    drawn = await run(`document.querySelectorAll('.acts > .u-btn').length === 8 && !!document.documentElement.dataset.pointer`);
    if (!drawn) await wait(100);
  }
  if (!drawn) throw new Error("the View drew nothing");
  /** The kit fades a control's colours (0.12s), from a frame's normal ones to High Contrast's too: read once none does. */
  const settled = async () => {
    for (let tries = 0; tries < 100; tries++) {
      if (await run(`(document.body.offsetHeight, document.getAnimations().length === 0)`)) return;
      await wait(50);
    }
    throw new Error("the View never settled");
  };
  await settled();
  await app.cdp("DOM.enable", {}, sessionId);
  await app.cdp("CSS.enable", {}, sessionId);
  const { root } = await app.cdp("DOM.getDocument", { depth: 0 }, sessionId);
  const hold = async (selector, states) => {
    const { nodeId } = await app.cdp("DOM.querySelector", { nodeId: root.nodeId, selector }, sessionId);
    if (!nodeId) throw new Error(`in the View: no ${selector}`);
    await app.cdp("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: states }, sessionId);
    await settled();
  };
  // Left attached: its media are its session's, and go with it.
  return { run, hold };
}

/** A place in the app, by its own router: `ready` once it is drawn. */
const go = (place) => `(__pill.go(${J(place)}), true)`;
/** The same in a project, then a press on the first `selector` once the column is that project's. */
const pick = (place, selector) => `${go(place)}; const press = () => { const e = document.querySelector('.rail > button[data-project="${place.project}"][aria-current]') && document.querySelector(${J(selector)}); e ? e.click() : setTimeout(press, 50); }; press()`;
export const OPEN_DISCUSSION = ".col li.trw:has(> .row[aria-current])";
const boxOf = (app, selector) => app.run(`(() => { const e = document.querySelector(${J(selector)}); e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
export const mouse = (app, type, x, y, buttons = 0) => app.send("Input.dispatchMouseEvent", { type, x, y, buttons, ...(type === "mouseMoved" ? {} : { button: "left", clickCount: 1 }) });
/** A mouse over the middle of the first `selector`; `away`: in the window's corner, over nothing. */
export async function hover(app, selector) {
  const b = await boxOf(app, selector);
  await mouse(app, "mouseMoved", b.x + b.w / 2, b.y + b.h / 2);
  await wait(300);
  return b;
}
export const away = (app) => app.run(`[innerWidth, innerHeight]`).then(([w, h]) => mouse(app, "mouseMoved", w - 2, h - 2));
/** A row swiped left by a finger until its tray stands open (again if a list still settling took the first one). */
export async function swipeOpen(app, selector) {
  const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
  for (let tries = 0; tries < 3; tries++) {
    const b = await boxOf(app, selector);
    const [x, y] = [b.x + b.w - 24, b.y + b.h / 2];
    await touch("touchStart", x, y);
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", x - 15 * i, y);
      await wait(16);
    }
    await touch("touchEnd");
    if (await app.until(`document.querySelector(${J(selector)})?.dataset.sw === 'open'`, 3_000).then(() => true, () => false)) return wait(400);
  }
  throw new Error("the row never stood open");
}
/** What the scenes below read, on top of the demo's: a channel with settings and a key, and what input-counter-sizing's pages need. */
export function seedScenes(app) {
  seedView(app);
  const added = cmd(app.hub, "channel.add", { name: "Telegram", plugin: "dev.pill.telegram", settings: { base_url: "http://127.0.0.1:9" }, secrets: [{ name: "bot_token", value: "1:tg-a" }], assistant: false });
  if (added.ok === false) throw new Error(`Telegram not added: ${J(added)}`);
  return seed(app);
}
/**
 * The scenes of the main navigation, the fields, the sheets' edge and the Assistant's buttons: `open` what is opened once
 * the page is drawn, `opened` what says it is.
 */
export function scenes(ids) {
  const route = (name) => ROUTES(ids).find((r) => r.name === name);
  const HOME = { hash: "", ready: `!!document.querySelector('.col, .main')` };
  return {
    // The open View's row beside Home's tile; a phone shows its list, Home's tile and the dock.
    nav: (phone) => (phone ? { name: "nav", ...HOME, ready: `!!document.querySelector('.u-dock-b[aria-current="page"]') && !!document.querySelector('.rail > button[aria-current]')` } : { name: "nav", ...HOME, open: go({ project: null, screen: { kind: "view", slug: SLUG } }), opened: `!!document.querySelector('.col .row.vw-row[aria-current="page"]')`, view: true }),
    project: (phone) => ({ name: "project", ...HOME, open: go({ project: ids.project, screen: { kind: phone ? "none" : "runs" } }), opened: `!!document.querySelector('.rail > button[data-project][aria-current]')${phone ? "" : ` && !!document.querySelector('.col .row[aria-current]')`}` }),
    // An open discussion: under a mouse its actions, else its time at rest; and on a tablet swiped by a finger, its tray.
    discussion: (phone) => (phone ? null : { name: "discussion", ...HOME, open: pick({ project: ids.project, screen: { kind: "runs" } }, ".col li.trw:has(> .tr-at) > .row"), opened: `!!document.querySelector('.col li.trw > .row[aria-current]')`, hover: OPEN_DISCUSSION }),
    swiped: (phone, finger) => (phone || !finger ? null : { name: "discussion-swiped", ...HOME, open: pick({ project: ids.project, screen: { kind: "runs" } }, ".col li.trw:has(> .tr-at) > .row"), opened: `!!document.querySelector('.col li.trw > .row[aria-current]')`, act: (app) => swipeOpen(app, OPEN_DISCUSSION) }),
    // An open outcome with its rank and grip, and one put off for later.
    outcome: (phone) => (phone ? null : { name: "outcome", ...HOME, open: pick({ project: ids.project, screen: { kind: "runs" } }, ".col li.og:not(.og-later) > .row"), opened: `!!document.querySelector('.col li.og:not(.og-later) > .row[aria-current]')` }),
    later: (phone) => (phone ? null : { name: "outcome-later", ...HOME, open: pick({ project: ids.project, screen: { kind: "runs" } }, ".col li.og-later > .row"), opened: `!!document.querySelector('.col li.og-later > .row[aria-current]')` }),
    // The assistant's own card over Home's list, one message not read yet, on the app's stand-in conversation (`__pill.inApp`).
    card: (phone) => ({ name: "card", ...HOME, open: `__pill.inApp.standIn({ feed: { rev: 1, thread: "thr_stand_in", typing: false, in_app_read_at: 1, messages: [{ message_id: "m1", side: "in", text: "Moved to Thursday, 15:00.", at: Date.now() - 60_000 }], reactions: {} } }).then(() => __pill.go({ project: null, screen: { kind: ${phone ? '"none"' : '"in-app"'} } }))`, opened: `!!document.querySelector(${phone ? "'.ia-card'" : `'.ia-card[aria-current="true"]'`})` }),
    assistant: (phone) => ({ name: "assistant", ...HOME, open: go({ project: null, screen: { kind: "assistant", tab: "lines", sel: "line:Telegram" } }), opened: `!!document.querySelector('.asx .lnv > .u-btn.quiet:not(.lnlink)') && !!document.querySelector('.asx .lnnum')${phone ? "" : ` && !!document.querySelector('.asx .chrow[aria-current]')`}` }),
    // A person open from the Approved list: the list's own row, beside them where there is room for both.
    people: () => ({ name: "people", ...HOME, open: go({ project: null, screen: { kind: "assistant", tab: "approved" } }) + `; const pick = () => { const e = document.querySelector('.asx .ait[data-id^="ctc_"]'); e ? e.click() : setTimeout(pick, 50); }; pick()`, opened: `!!document.querySelector('.asx .ait[data-id^="ctc_"][aria-current], .asx.adet')` }),
    // Once its data is in: until then "Days begin in" is disabled, and drawn in the disabled ink.
    search: (phone) => ({ ...route("settings"), name: "search", open: "0", opened: `!!document.querySelector('.u-search')${phone ? "" : ` && !!document.querySelector('.us-page .us-long') && !document.querySelector('.us-page :is(.us-long, select):disabled')`}` }),
    provider: () => ({ ...route("provider"), name: "provider" }),
    list: () => ({ ...route("days-sheet"), name: "list-sheet" }),
    role: () => ({ name: "role-sheet", hash: `#/p/${ids.project}/roles`, ready: `!!document.querySelector('.rlp .rl-add')`, open: `document.querySelector('.rlp .rl-add').click()`, opened: `!!document.querySelector('.rl-sh textarea.u-input') && !!document.querySelector('.rl-sh input.u-input')` }),
    secret: () => ({ name: "secret-sheet", hash: "#/settings/integrations/exa", ready: `${PAGE} && !!document.querySelector('.us-page .u-btn.pri')`, open: `document.querySelector('.us-page .u-btn.pri').click()`, opened: `!!document.querySelector('.u-sheet .um-secret-box')` }),
  };
}
/** The app at one of `scenes`, opened. */
export async function atScene(app, o, scene) {
  await at(app, { ...o, hash: scene.hash, ready: scene.ready });
  await opened(app, scene);
  await still(app);
  if (scene.act) await scene.act(app);
}

/** The page as it was: this change's forced-colors rules taken out of its stylesheets, the older class back on the Source choice; how many went. */
export const BEFORE = `(() => {
  let gone = 0;
  const own = /\\.rail\\b|\\.u-row\\b|\\.u-search\\b|\\.u-sheet-in\\b|\\.u-dock-b\\b|\\.ia-card\\b|\\.ait\\b|\\.lnv\\b|\\.fld\\b|\\.hh-e\\b/;
  const walk = (sheet) => { for (let i = sheet.cssRules.length - 1; i >= 0; i--) { const r = sheet.cssRules[i]; if (r instanceof CSSMediaRule && /forced-colors/.test(r.conditionText) && own.test(r.cssText)) { sheet.deleteRule(i); gone++; } } };
  for (const s of document.styleSheets) walk(s);
  for (const e of document.querySelectorAll('.hx-seg')) e.classList.add('seg');
  return gone;
})()`;

async function main() {
  // Roles as it was and Cloud sandboxes' Jobs section are what is pictured: drawn only on a hub that does not offer what took their place.
  process.env.PILL_DEMO_HUB_ENV ??= JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2,-sandbox_capacity_limits" });
  const out = resolve(process.argv[2] ?? "high-contrast-shots");
  mkdirSync(out, { recursive: true });
  const missed = [];
  let taken = 0;
  // Each size its own app, all three at once.
  await Promise.all(VIEWS.map(async (v) => {
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger });
    try {
      const phone = v.view === "phone";
      const all = scenes(seedScenes(app));
      for (const mode of MODES)
        for (const forced of [true, false])
          for (const scene of [HARNESS, SETUP, ...Object.values(all).map((f) => f(phone, v.finger)).filter(Boolean)]) {
            // With no forced colors only the Source choice changed: the others are a control, on the desktop.
            if (!forced && scene !== HARNESS && v.finger) continue;
            const name = `${scene.name}-${v.view}-${forced ? "hc" : "normal"}-${mode === "ink" ? "dark" : "light"}`;
            const shoot = async (file) => (await wait(450), await app.shot(join(out, `${file}.png`)), taken++, console.log(`shot ${file}.png`));
            try {
              await atScene(app, { ...v, mode, forced }, scene);
              if (scene === SETUP) await openSetup(app);
              // A View's frame is told the same media, or it would be drawn with no forced colors beside a page with them.
              if (scene.view) await openView(app, media({ ...v, mode, forced }));
              if (scene.hover && !v.finger) await hover(app, scene.hover);
              await shoot(name);
              if (forced || scene === HARNESS) {
                if (!(await app.run(BEFORE))) throw new Error("no rule of this change in the page");
                await shoot(`${name}-before`);
              }
            } catch (e) {
              missed.push(`${name}: ${String(e.message).slice(0, 300)}`);
            }
            if (scene.hover && !v.finger) await away(app);
          }
    } finally {
      await app.close();
    }
  }));
  console.log(`high contrast shots: ${taken} in ${out}, ${missed.length} missed`);
  for (const m of missed) console.log(`MISS ${m}`);
  process.exit(missed.length ? 1 : 0);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
