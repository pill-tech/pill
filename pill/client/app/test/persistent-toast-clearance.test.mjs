// Home, an overview, the Inbox, its History and Settings under a toast that stays ("Update ready"): the deck stands under
// the bar, over a page's first rows, so while one is up each of them starts under it (design/toast-clear.css). In the
// live app, on the realistic seed, with a mouse and with a finger, Dark and Light:
//
//   - no control on the page stands under the deck, and a press at the middle of each reaches it, never the toast;
//   - what the page starts with stands 10px to 16px under the deck: clear of it, and never pushed further than it needs;
//   - a pane wide enough to hold the deck beside its column moves nothing;
//   - under a status bar (24px, an iPad's; 59px, a phone's) and offline (the strip under the header) it holds the same;
//   - a toast that goes, an Undo's on the phone too, moves nothing; the toast gone, each page is back where it was;
//   - Home at every reading width, and Settings' wide page (Integrations), beside the deck or under it;
//   - a page already scrolled holds still as such a toast comes, grows and goes (kit/toastScrollHold.ts), frame by frame.
//
// TOAST_CLEAR_SHOTS=<dir> writes the pictures (Home, Inbox, Settings > General and the rest, each view, Dark and Light).
//
//   CHROME=/path/to/chrome node --test test/persistent-toast-clearance.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { demoAtRest, openApp, PHONE_MAX } from "./browser.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => readFileSync(join(SRC, p), "utf8");
const bare = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const out = process.env.TOAST_CLEAR_SHOTS ? resolve(process.env.TOAST_CLEAR_SHOTS) : null;
if (out) mkdirSync(out, { recursive: true });

/* ---------------------------------------------------------------- the sheet */

test("toast-clear.css: the pane decides, a toast that stays alone is read, and the deck itself is never moved", () => {
  const css = bare(read("design/toast-clear.css"));
  assert.doesNotMatch(css, /@media[^{]*(?:width|height)/, "no window size query: the sidebar's width moves the pane, not the window");
  assert.doesNotMatch(css, /u-toast-phone-act/, "an Undo on the phone moves nothing");
  assert.doesNotMatch(css, /\.u-toast-stack|\.u-toasts/, "the deck keeps the place unified.css gives it");
  assert.doesNotMatch(css, /:has\(/);
  assert.doesNotMatch(bare(read("design/unified.css")), /u-toast-persistent/, "unified.css never reads the mark");
  assert.doesNotMatch(css, /container(?:-type|-name)?:/, "no query container of its own: Home's pane and Inbox's are none on purpose (app.css, asks-focus.css)");
  // Where the deck stands is said twice, here and in unified.css: one changed alone fails.
  const uni = bare(read("design/unified.css"));
  assert.match(uni, /\.u-toast-stack\[data-persistent="1"\] \{\s*top: max\(\s*calc\(max\(14px, var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 14px\),\s*calc\(var\(--u-sy-off-foot, 0px\) \+ 14px\),/);
  assert.match(css, /html\[data-u-toast-persistent="1"\]\{--tc-clear:calc\(max\(calc\(max\(14px,var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 14px\),calc\(var\(--u-sy-off-foot,0px\) \+ 14px\)\) \+ var\(--u-toast-persistent-h,52px\) \+ 12px\)/);
  assert.match(uni, /top: max\(calc\(max\(12px, var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 8px\), calc\(var\(--u-sy-off-foot, 0px\) \+ 8px\)\);/);
  assert.match(css, /html\[data-u-at="phone"\]\[data-u-toast-persistent="1"\]\{--tc-clear:calc\(max\(calc\(max\(12px,var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 8px\),calc\(var\(--u-sy-off-foot,0px\) \+ 8px\)\) \+ var\(--u-toast-persistent-h,52px\) \+ 12px\)/);
  // Each thing that moves eases there, and does not with less motion.
  const still = css.match(/@media \(prefers-reduced-motion:reduce\)\{((?:[^{}]*\{[^{}]*\})*)\s*\}/);
  assert.ok(still, "less motion is answered");
  const eased = [...css.replace(still[0], "").matchAll(/([^{}]+)\{transition:(?:padding|margin)-top var\(--u-move\) var\(--u-ease\)\}/g)].flatMap((m) => m[1].trim().split(/,(?![^(]*\))/));
  assert.ok(eased.length >= 5, `the surfaces ease (${eased.length})`);
  for (const s of eased) assert.ok(still[1].includes(s.trim()), `${s} holds still with less motion`);
  assert.match(read("main.tsx"), /import "\.\/design\/toast-clear\.css";/);
  // What a scrolled page holds still for is what is spaced here, the surfaces whose tabs or rail stand outside the
  // scroller aside: one added here alone, or renamed, fails.
  const spaced = css.match(/html\[data-u-toast-persistent="1"\] :is\((.*)\)\{--tc-pad:/)[1];
  const outside = [".app.phn>.rail", ".mbi-page>.u-body>.mbi-body", ".ih-page>.u-body>.ih-body"];
  assert.equal(read("kit/toastScrollHold.ts").match(/const SPACED = "([^"]+)"/)[1], spaced.split(/,(?![^(]*\))/).filter((s) => !outside.includes(s)).join(","));
});

/* ------------------------------------------------------------ the live app */

const DESK = { name: "desktop", width: 1440, height: 900, finger: false };
const NARROW = { name: "narrow", width: 720, height: 860, finger: false };
const WIDE = { name: "wide", width: 2560, height: 1200, finger: false };
const IPAD = { name: "tablet", width: 834, height: 1194, finger: true };
const PHONE = { name: "phone", width: 390, height: 844, finger: true };
const SHORT = { name: "phone-short", width: 390, height: 600, finger: false };

/** The routes: `at` the address, `on` drawn, `first` what the page's rows start with. */
const HOME = { name: "home", at: () => "#/", on: `document.querySelector('.home-th .gl-more, .home-th .gl-do')`, first: ".home-th > .home-msgs > :not(:empty)" };
const LIST = { name: "home", at: () => "#/", on: `document.querySelector('.app.side > .rail > button') && document.querySelector('.app.side > .col > .pj')`, first: ".app.side > .rail" };
const PLIST = { name: "project-list", at: (w) => `#/p/${w.projects[0]}`, on: `document.querySelector('.app.side > .rail > button[aria-current]') && document.querySelector('.app.side > .col > .pj')`, first: ".app.side > .rail" };
const OVER = { name: "overview", at: () => "#/overview", on: `document.querySelector('.main.pjo > .pj-gl .gl-p')`, first: ".main.pjo > .pj-gl > *" };
const PROJ = { name: "project", at: (w) => `#/p/${w.projects[0]}/overview`, on: `document.querySelector('.main.pjo > .pj-gl .gl-p')`, first: ".main.pjo > .pj-gl > *" };
const INBOX = { name: "inbox", at: () => "#/inbox", on: `document.querySelector('.main.akn .akn-l li.akr, .main.akn.mbi .mbi-r')`, first: ".main.akn > .akn-l, .main.akn.mbi .mbi-tabs" };
const PINBOX = { ...INBOX, name: "project-inbox", at: (w) => `#/p/${w.projects[0]}/inbox` };
const HISTORY = { name: "history", at: () => "#/inbox/history", on: `document.querySelector('.main.ih .ih-tab') && document.querySelector('.main.ih .ih-scroll')`, first: ".main.ih .ih-tabs" };
const settings = (part) => ({ name: `settings-${part || "root"}`, at: () => `#/settings${part ? `/${part}` : ""}`, on: `document.querySelector('.main.us-main .u-page > .u-body > .u-col > *')`, first: ".main.us-main .u-page > .u-body > .u-col > :not(:empty)" });
const GENERAL = settings("general");
/** Settings' own list and every other page of it, as Settings.tsx names them. */
const PARTS = ["", ...[...read("settings/Settings.tsx").match(/export const SETTINGS_AREAS[^=]*= \[([\s\S]*?)\n\];/)[1].matchAll(/\{ id: "([a-z-]+)"/g)].map((m) => m[1])].filter((p) => p !== "general");
/** A project's own settings: a page of its own class (`.pjp`). */
const PSET = { ...GENERAL, name: "settings-project", at: (w) => `#/settings/projects/${w.projects[0]}` };

/** Update ready, or the one a pop-out is given (it never offers the update). */
const CARD = `document.querySelector('.u-toast-card[data-update=ready], .u-toast-item[data-toast="stays"] .u-toast-card')`;
/** Every toast standing still, and nothing of the page's still on its way. */
const STILL = `(() => { const els = [...document.querySelectorAll('.u-toasts .u-toast-item')]; return els.every((e) => !e.dataset.entering && !e.getAnimations({ subtree: true }).length) && !document.getAnimations().some((a) => a.transitionProperty === 'padding-top' || a.transitionProperty === 'margin-top'); })()`;
const top = (r) => `(() => { const e = [...document.querySelectorAll(${J(r.first)})].find((x) => x.getBoundingClientRect().height > 0); return e ? Math.round(e.getBoundingClientRect().top * 10) / 10 : null; })()`;

/**
 * The deck, and every control the page draws at rest: those it covers, and those whose middle a press does not reach
 * for the toast over it. `gap`: from the deck's foot to where the page starts. `column`: how far the nearest control
 * at the deck's height ends left of it.
 */
const measure = (r, within = ".app") => `(() => {
  const cards = [...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving], [data-tucked]) .u-toast-card')].map((e) => e.getBoundingClientRect()).filter((b) => b.width > 0);
  if (!cards.length) return null;
  const c = { top: Math.min(...cards.map((b) => b.top)), bottom: Math.max(...cards.map((b) => b.bottom)), left: Math.min(...cards.map((b) => b.left)), right: Math.max(...cards.map((b) => b.right)) };
  const under = [], blocked = []; let seen = 0, beside = Infinity;
  for (const el of document.querySelectorAll('${within} :is(button, a[href], input, select, textarea, summary, [role=button], [role=tab], [role=link], [role=switch], [contenteditable=true])')) {
    if (el.closest('.u-toasts') || !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const b = el.getBoundingClientRect();
    if (b.width < 2 || b.height < 2 || b.bottom <= 0 || b.top >= innerHeight || b.right <= 0 || b.left >= innerWidth) continue;
    seen++;
    const say = (el.getAttribute('aria-label') || el.textContent || el.className).trim().slice(0, 40) + ' @' + [b.left, b.top, b.right, b.bottom].map(Math.round).join(',');
    if (b.left < c.right && b.right > c.left && b.top < c.bottom && b.bottom > c.top) under.push(say);
    if (b.top < c.bottom && b.bottom > c.top && b.right <= c.left) beside = Math.min(beside, c.left - b.right);
    const at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
    if (at?.closest('.u-toasts')) blocked.push(say);
  }
  const first = ${top(r)};
  return { deck: { top: Math.round(c.top), bottom: Math.round(c.bottom), left: Math.round(c.left), right: Math.round(c.right) }, seen, under, blocked, first, gap: first === null ? null : Math.round((first - c.bottom) * 10) / 10, beside: beside === Infinity ? null : Math.round(beside) };
})()`;

const url = (app, mode, hash, q = "") => `http://127.0.0.1:${app.port}/?mode=${mode}${q}${hash}`;

async function size(app, v) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: v.finger });
  if (v.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
}
/** The page at `r`, drawn afresh with no toast up. */
async function open(app, v, mode, r, what, q = "") {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(150);
  await app.send("Page.navigate", { url: url(app, mode, r.at(app.world), q) });
  const phone = v.width <= PHONE_MAX;
  try {
    await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && document.documentElement.dataset.uAt === ${J(phone ? "phone" : "desk")} && !!(${r.on})`, 45_000);
  } catch (e) {
    const seen = await app.run(`({ href: location.href, mode: document.documentElement.dataset.mode, at: document.documentElement.dataset.uAt, text: document.body.innerText.slice(0, 300) })`).catch(() => null);
    throw new Error(`${what}: ${e.message} (${J(seen)})`);
  }
  assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), v.finger, `${what}: the pointer it was given`);
  await app.until(STILL, 10_000);
  // Rows still arriving move what is under them, never where the page starts: two looks alike and it stands.
  let last = null;
  for (let i = 0; i < 40; i++) {
    const now = await app.run(`${top(r)} + '|' + document.querySelectorAll('.app button').length`);
    if (now === last) break;
    last = now;
    await wait(150);
  }
  return app.run(top(r));
}
async function up(app, stays = false) {
  await app.run(stays ? `(__pill.toast({ id: "stays", text: "Moving 12 threads to another machine", action: { label: "View", run() {} }, duration: 0 }), true)` : `(__pill.showUpdate("1.0.3"), true)`);
  await app.until(`!!${CARD} && document.documentElement.dataset.uToastPersistent === '1'`, 10_000);
  await wait(60);
  await app.until(STILL, 10_000);
}
async function down(app) {
  await app.run(`(document.querySelectorAll('.u-toasts .u-toast-x').forEach((b) => b.click()), true)`);
  await app.until(`!document.querySelector('.u-toasts .u-toast-item') && !document.documentElement.dataset.uToastPersistent`, 10_000);
  await wait(60);
  await app.until(STILL, 10_000);
}
async function shoot(app, name) {
  if (!out) return;
  const p = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}.png`), Buffer.from(p.data, "base64"));
}
const problems = [];
/** Held to be clear, each failure kept so one run says them all (`settled`). */
function hold(m, what, { shift = true } = {}) {
  console.log(`${what}: ${m ? `deck ${m.deck.top}..${m.deck.bottom} x${m.deck.left}..${m.deck.right} first ${m.first} gap ${m.gap} beside ${m.beside} controls ${m.seen}` : "no deck"}`);
  const no = (s) => problems.push(`${what}: ${s}`);
  if (!m) return no("the deck is not drawn");
  if (m.seen < 3) no(`only ${m.seen} controls seen`);
  if (m.under.length) no(`under the deck ${J(m.deck)}: ${m.under.join(" | ")}`);
  if (m.blocked.length) no(`a press reaches the toast, not ${m.blocked.join(" | ")}`);
  if (shift && !(m.gap >= 10 && m.gap <= 16)) no(`starts ${m.gap}px under the deck (10 to 16)`);
}
function settled() {
  const p = problems.splice(0);
  assert.equal(p.length, 0, `\n${p.join("\n")}`);
}
const modeName = (m) => (m === "ink" ? "dark" : "light");

/** One route in one view and mode: clear with the toast up, back where it was with it gone. */
async function pass(app, v, mode, r, { shift = true, shots = true, q = "", within } = {}) {
  const what = `${v.name} ${v.width}x${v.height} ${modeName(mode)} ${r.name}`;
  const rest = await open(app, v, mode, r, what, q);
  await up(app, q.includes("popout"));
  hold(await app.run(measure(r, within)), what, { shift });
  const now = await app.run(top(r));
  if (!shift && now !== rest) problems.push(`${what}: the pane has room beside the deck, yet the page moved ${rest} -> ${now}`);
  if (shots) await shoot(app, `${v.name}-${modeName(mode)}-${r.name}`);
  await down(app);
  const back = await app.run(top(r));
  if (back !== rest) problems.push(`${what}: ${back}, not back at ${rest} with the toast gone`);
}

const MINUTES = 60_000;

test("a mouse: Home, a project, the Inbox, its History and Settings start clear of Update ready", { timeout: 25 * MINUTES }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, realistic: true, signal: t.signal });
  try {
    for (const v of [DESK, NARROW]) {
      await size(app, v);
      for (const mode of ["ink", "paper"]) for (const r of [HOME, PROJ, INBOX, PINBOX, HISTORY, GENERAL, PSET]) await pass(app, v, mode, r);
      for (const part of PARTS) await pass(app, v, "ink", settings(part), { shots: false });
    }
    await size(app, SHORT);
    for (const mode of ["ink", "paper"]) for (const r of [LIST, PLIST, OVER, PROJ, INBOX, HISTORY, GENERAL]) await pass(app, SHORT, mode, r);
    settled();
  } finally {
    await app.close();
  }
});

test("a finger: the iPad's and the phone's pages start clear of Update ready, an Undo's toast on the phone moving nothing", { timeout: 25 * MINUTES }, async (t) => {
  const app = await openApp({ width: 834, height: 1194, realistic: true, signal: t.signal });
  try {
    await size(app, IPAD);
    for (const mode of ["ink", "paper"]) for (const r of [HOME, PROJ, INBOX, PINBOX, HISTORY, GENERAL, PSET]) await pass(app, IPAD, mode, r);
    await size(app, PHONE);
    for (const mode of ["ink", "paper"]) for (const r of [LIST, PLIST, OVER, PROJ, INBOX, PINBOX, HISTORY, GENERAL, PSET]) await pass(app, PHONE, mode, r);
    // A toast with an action, alone, stands under the phone's bar for its seven seconds: the page holds still under it.
    for (const r of [LIST, OVER, INBOX, HISTORY, GENERAL]) {
      const what = `phone Undo ${r.name}`;
      const rest = await open(app, PHONE, "ink", r, what);
      await app.run(`(__pill.toast({ id: "undo", text: "Settled", action: { label: "Undo", run() {} }, duration: 7000 }), true)`);
      await app.until(`!!document.querySelector('.u-toast-item[data-toast="undo"]')`, 5_000);
      await wait(400);
      const s = await app.run(`({ mark: document.documentElement.dataset.uToastPersistent ?? null, act: document.documentElement.dataset.uToastPhoneAct ?? null, top: ${top(r)} })`);
      if (s.mark !== null || s.top !== rest) problems.push(`${what}: moved ${rest} -> ${J(s)}`);
      assert.equal(s.act, "1", `${what}: it stands under the bar`);
    }
    settled();
  } finally {
    await app.close();
  }
});

test("a pane wide enough to hold the deck beside its column moves nothing; the sidebar, not the window, decides", { timeout: 15 * MINUTES }, async (t) => {
  const app = await openApp({ width: 2560, height: 1200, hover: true, realistic: true, signal: t.signal });
  const sidebar = (w) => app.run(`(localStorage.setItem('pill.sidebar.width.v1', '${w}'), true)`);
  try {
    await size(app, WIDE);
    for (const r of [HOME, PROJ, HISTORY, GENERAL]) await pass(app, WIDE, "ink", r, { shift: false });
    // One window, two sidebars: past the step the page stays, short of it the page moves.
    const v = { name: "sidebar", width: 1880, height: 1000, finger: false };
    await size(app, v);
    for (const [w, shift] of [[232, false], [560, true]]) {
      await sidebar(w);
      for (const r of [HOME, PROJ, GENERAL]) await pass(app, { ...v, name: `sidebar-${w}` }, "ink", r, { shift, shots: false });
    }
    // The Inbox beside what is open from it: its list ends left of the deck, unless the sidebar leaves it little room, or
    // the page reads right to left, where the list is on the deck's side.
    for (const [width, w, shift, dir] of [[1440, 232, false], [1250, 560, true], [1440, 232, true, "rtl"]]) {
      await sidebar(w);
      const at = { name: `split-${width}`, width, height: 900, finger: false };
      await size(app, at);
      const r = { ...INBOX, name: `inbox-split-${w}${dir ? "-rtl" : ""}`, first: ".app.ib-on > .main.akn > .akn-l" };
      await open(app, at, "ink", { ...INBOX }, r.name);
      await app.run(`(document.querySelector('.main.akn .akn-l li.akr:not(.akno) .ar').click(), true)`);
      await app.until(`!!document.querySelector('.app.ib-on > .main.akv .akv-a')`, 15_000);
      if (dir) await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      await wait(600);
      const rest = await app.run(top(r));
      await up(app);
      // Right to left the sidebar is on the deck's side too, on every page: the deck's own place, not the list's.
      hold(await app.run(measure(r, dir ? ".app > .main.akn" : ".app")), `${at.name} ${r.name}`, { shift });
      const now = await app.run(top(r));
      if (!shift && now !== rest) problems.push(`${r.name}: the list moved ${rest} -> ${now}`);
      await shoot(app, `${at.name}-dark-${r.name}`);
      await down(app);
    }
    settled();
  } finally {
    await app.close();
  }
});

test("a pop-out, Home's picked threads and less motion", { timeout: 15 * MINUTES }, async (t) => {
  const app = await openApp({ width: 1000, height: 800, hover: true, realistic: true, signal: t.signal });
  try {
    // A pop-out's own bar stands over the pane: it is counted once. The rows alone are held: the deck stands as high as
    // it does with no such bar (unified.css), over the end of the page's head there.
    const within = ":is(.home-msgs, .pj-gl, .akn-l, .mbi-body, .ih-body, .us-main .u-col)";
    const pop = { name: "popout", width: 1000, height: 800, finger: false };
    await size(app, pop);
    for (const r of [HOME, PROJ, INBOX, HISTORY, GENERAL]) await pass(app, pop, "ink", r, { q: "&popout=1", within });
    const small = { ...pop, name: "popout-narrow", width: 420 };
    await size(app, small);
    for (const r of [{ ...OVER, at: () => "#/" }, PROJ, INBOX]) await pass(app, small, "ink", r, { q: "&popout=1", within });

    // The bar over Home's picked threads sticks to the scroller's top: scrolled, it stands under the deck, never behind it.
    const v = { name: "picked", width: 1000, height: 800, finger: false };
    await size(app, v);
    await open(app, v, "ink", HOME, "picked");
    await up(app);
    await app.run(`(() => { const b = document.querySelector('.home-msgs .htl .htr'); b.scrollIntoView({ block: 'center' }); b.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, ctrlKey: true })); return true; })()`);
    await app.until(`!!document.querySelector('.home-msgs > .bulk-bar')`, 10_000);
    await app.run(`(() => { const s = document.querySelector('.home-msgs'); s.scrollTop = s.scrollHeight; return true; })()`);
    await wait(300);
    const bar = await app.run(`(() => { const s = document.querySelector('.home-msgs'), b = s.querySelector(':scope > .bulk-bar').getBoundingClientRect(), c = ${CARD}.getBoundingClientRect(); return { scrolled: s.scrollTop, top: b.top, foot: c.bottom }; })()`);
    console.log(`picked ${J(bar)}`);
    assert.ok(bar.scrolled > 0 && bar.top >= bar.foot, `the picked threads' bar under the deck (${J(bar)})`);

    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    for (const [r, sel] of [[HOME, ".home-msgs"], [PROJ, ".pjo > .pj-gl"], [INBOX, ".main.akn > .akn-l"], [HISTORY, ".ih-body"], [GENERAL, ".us-main .u-body > .u-col"]]) {
      await open(app, v, "ink", r, `less motion ${r.name}`);
      const p = await app.run(`getComputedStyle(document.querySelector(${J(sel)})).transitionDuration`);
      if (!/^0s(, 0s)*$/.test(p)) problems.push(`less motion ${r.name}: eases for ${p}`);
    }
    settled();
  } finally {
    await app.close();
  }
});

test("Home at every reading width, and Settings' wide page: the column's own margin decides", { timeout: 15 * MINUTES }, async (t) => {
  // The reading width is Appearance's, which the hub offers by name.
  const env = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(env || "{}"), PILL_HUB_FEATURES: "appearance_customization" });
  let app;
  try {
    app = await openApp({ width: 2056, height: 1100, hover: true, realistic: true, signal: t.signal });
  } finally {
    if (env === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = env;
  }
  const reads = (w) => app.run(`(localStorage.setItem('pill.appearance.device', ${J(J({ readingWidth: w }))}), true)`);
  try {
    // A 1593px pane at 2056; 2907px at 3440, where Full's column still runs to the deck and Wide's no longer does.
    for (const [width, most] of [[2056, { narrow: false, default: false, wide: true, full: true }], [3440, { wide: false, full: true }]]) {
      const v = { name: `reading-${width}`, width, height: 1100, finger: false };
      await size(app, v);
      for (const [w, shift] of Object.entries(most)) {
        await reads(w);
        await pass(app, v, "ink", { ...HOME, name: `home-${w}`, on: `${HOME.on} && (document.documentElement.dataset.uWidth ?? 'default') === ${J(w)}` }, { shift });
      }
      await reads("default");
      const wide = width < 2500;
      await pass(app, v, "ink", { ...settings("integrations"), on: `document.querySelector('.main.us-main .u-page[data-layout=wide] .um-int-root button')` }, { shift: wide });
      await pass(app, v, "ink", GENERAL, { shift: false, shots: false });
      await pass(app, v, "ink", HISTORY, { shift: wide, shots: false });
    }
    settled();
  } finally {
    await app.close();
  }
});

/** The box a row is scrolled in. */
const BOX = `((el) => { for (let e = el; e && !e.classList.contains('app'); e = e.parentElement) if (e.scrollHeight > e.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(e).overflowY)) return e; return null; })`;
/**
 * Scrolls the page's rows to `at` and follows one in the middle of the window from there, its top read on every frame:
 * `worst`, the furthest it was from where it stood; `steps`, how many places it stood in; `lost`, drawn anew meanwhile;
 * `within`, how far it moved from the page's own first row: rows between the two that changed, never the toast; `rooms`,
 * the heights the toast was said to have, frame by frame.
 */
const follow = (r, at) => `(() => {
  const box = ${BOX}(document.querySelector(${J(r.first)}));
  if (!box) return { at: null };
  if (${at} !== null) box.scrollTop = ${at};
  // One in the middle; Home's threads, drawn a window at a time, only where nothing else is in sight.
  const seen = [...box.querySelectorAll('li, .us-row, .u-row, h2, h3')].filter((e) => { const b = e.getBoundingClientRect(); return b.height > 0 && b.top > innerHeight * 0.3 && b.top < innerHeight * 0.85; });
  const row = seen.find((e) => !e.closest('.htl')) ?? seen[0];
  if (window.__f) window.__f.on = false;
  const head = document.querySelector(${J(r.first)});
  const off = () => row.getBoundingClientRect().top - head.getBoundingClientRect().top;
  const f = window.__f = { on: true, box, row, from: row?.getBoundingClientRect().top, apart: row ? off() : 0, within: 0, worst: 0, n: 0, places: new Set(), rooms: new Set() };
  const room = () => parseFloat(document.documentElement.style.getPropertyValue('--u-toast-persistent-h')) || 0;
  const look = () => { if (!f.on || !row) return; f.n++; const y = row.getBoundingClientRect().top; f.within = Math.max(f.within, Math.abs(off() - f.apart)); f.worst = Math.max(f.worst, Math.abs(y - f.from)); f.places.add(Math.round(y)); f.rooms.add(room()); requestAnimationFrame(look); };
  requestAnimationFrame(look);
  return { at: box.scrollTop, row: row ? row.textContent.trim().slice(0, 40) : null };
})()`;
const followed = `(() => { const f = window.__f; return { worst: Math.round(f.worst * 10) / 10, within: Math.round(f.within * 10) / 10, frames: f.n, steps: f.places.size, rooms: [...f.rooms].filter(Boolean), lost: !f.row?.isConnected, at: f.box.scrollTop, by: Math.round((f.row.getBoundingClientRect().top - f.from) * 10) / 10, h: parseFloat(document.documentElement.style.getPropertyValue('--u-toast-persistent-h')) || 0 }; })()`;

test("a page already scrolled holds still as a toast that stays comes, grows and goes", { timeout: 20 * MINUTES }, async (t) => {
  // Quiet: rows that come and go by themselves would move what is followed, and nothing here would be the toast's.
  const app = await openApp({ width: 1440, height: 560, hover: true, realistic: true, quiet: true, signal: t.signal });
  const desk = { name: "scrolled", width: 1440, height: 560, finger: false };
  const phone = { name: "scrolled-phone", width: 390, height: 600, finger: true };
  /** Past any page's end: the scroller stops at its own. */
  const END = 1_000_000;
  let n = 0;
  /** Another version each time: one dismissed is never offered again. */
  const update = async () => {
    await app.run(`(__pill.showUpdate("9.0.${++n}"), true)`);
    await app.until(`!!document.querySelector('.u-toast-card[data-update=ready]') && document.documentElement.dataset.uToastPersistent === '1'`, 10_000);
    await wait(500);
    await app.until(STILL, 10_000);
  };
  const looked = async (what, still = true) => {
    const f = await app.run(followed);
    console.log(`${what}: ${J(f)}`);
    if (f.lost) problems.push(`${what}: the row was drawn anew`);
    if (f.frames < 10) problems.push(`${what}: only ${f.frames} frames seen`);
    if (still && f.worst > 1) problems.push(`${what}: the row moved ${f.worst}px (${f.within}px of it the page's own rows)`);
    return f;
  };
  try {
    // "Working now" gains and loses rows, and their second lines, as threads work.
    await demoAtRest(app, { ms: 300_000 });
    for (const [v, routes] of [[desk, [HOME, PROJ, INBOX, GENERAL]], [{ ...IPAD, name: "scrolled-tablet", height: 700 }, [HOME, GENERAL]], [phone, [OVER, PROJ, GENERAL]]]) {
      await size(app, v);
      for (const r of routes) {
        const what = `${v.name} ${r.name}`;
        await one(v, r, what).catch((e) => problems.push(`${what}: ${e.message}`));
      }
    }
    settled();
  } finally {
    await app.close();
  }

  async function one(v, r, what) {
    const fresh = async (at) => {
      await open(app, v, "ink", r, what);
      await app.run(`(document.querySelectorAll('.main.akn .akn-l h2 .fw[aria-expanded=false]').forEach((b) => b.click()), true)`);
      await wait(300);
      await app.run(`(document.querySelectorAll('.main.akn .akn-l .sa').forEach((b) => b.click()), true)`);
      await wait(300);
      const s = await app.run(follow(r, at));
      if (at === END) assert.ok(s.at > 0, `${what}: scrolled to its end (${J(s)})`);
      else assert.equal(s.at, at, `${what}: scrolled to ${at} (${J(s)})`);
      assert.ok(s.row, `${what}: a row to follow`);
      await wait(200);
      return s.at;
    };
    await fresh(240);
    await update();
    const up1 = await looked(`${what} comes`);
    const space = up1.at - 240;
    if (space < 40) problems.push(`${what}: the space was not given (${space}px)`);
    // A second that stays: the deck deepens.
    await app.run(follow(r, null));
    await app.run(`(__pill.toast({ id: "second-${n}", text: "Moving 12 threads", subtitle: "To another machine", action: { label: "View", run() {} }, duration: 0 }), true)`);
    await app.until(`document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])').length === 2`, 10_000);
    await wait(500);
    const up2 = await looked(`${what} grows`);
    if (!(up2.h > up1.h)) problems.push(`${what}: the deck did not grow (${up1.h} -> ${up2.h})`);
    if (up2.at - up1.at !== up2.h - up1.h) problems.push(`${what}: scrolled by ${up2.at - up1.at} for ${up2.h - up1.h} more`);
    await app.run(follow(r, null));
    await down(app);
    const gone = await looked(`${what} goes`);
    if (gone.at !== 240) problems.push(`${what}: left at ${gone.at}, not 240`);

    // At the page's end, where the browser itself pulls a scroller in as the page grows shorter.
    const end0 = await fresh(END);
    await update();
    await looked(`${what} comes at the end`);
    await app.run(follow(r, null));
    await down(app);
    const end1 = await looked(`${what} goes at the end`);
    if (Math.abs(end1.at - end0) > 1) problems.push(`${what}: left at ${end1.at}, not its end, ${end0}`);

    // Scrolled by less than the space: it ends at the top, in one step.
    await fresh(0);
    await update();
    await app.run(follow(r, 30));
    await down(app);
    const end = await looked(`${what} goes near the top`, false);
    if (end.at !== 0 || end.steps > 2 || end.by !== 30 - space) problems.push(`${what}: near the top it ends at ${end.at}, moved ${end.by} (${30 - space}) in ${end.steps - 1} steps`);
    // At the very top it eases, as ever.
    await fresh(0);
    await update();
    const eased = await looked(`${what} comes at the top`, false);
    if (eased.at !== 0 || eased.by !== space || eased.steps < 4) problems.push(`${what}: at the top, scrolled ${eased.at}, moved ${eased.by} (${space}) through ${eased.steps} places`);
    // Its own height from the first frame: never a guess, put right in the next as the page is on its way.
    if (eased.rooms.join() !== String(eased.h)) problems.push(`${what}: at the top, its room was ${eased.rooms.join(", then ")}`);
    await down(app);
  }
});

test("under a status bar and offline: neither counted twice, the strip's Try again and the first row both clear", { timeout: 20 * MINUTES }, async (t) => {
  const app = await openApp({ width: 834, height: 1194, realistic: true, signal: t.signal });
  const OFF = `document.querySelector('.sy-off:not([hidden])')`;
  try {
    for (const [v, inset, routes] of [[IPAD, 24, [HOME, PROJ, INBOX, HISTORY, GENERAL]], [PHONE, 59, [LIST, OVER, INBOX, HISTORY, GENERAL]]]) {
      await size(app, v);
      for (const r of routes) {
        const what = `${v.name} safe-area ${inset} ${r.name}`;
        for (const safe of [0, inset]) {
          await open(app, v, "ink", r, what);
          await app.run(`(document.documentElement.style.setProperty('--u-safe-t', '${safe}px'), true)`);
          await up(app);
          hold(await app.run(measure(r)), `${v.name} safe ${safe} ${r.name}`);
          if (safe) await shoot(app, `${v.name}-dark-${r.name}-safe`);
          await app.run(`(__pill.showSync({ phase: "offline", initial: false }), true)`);
          await app.until(`!!${OFF} && !!document.documentElement.style.getPropertyValue('--u-sy-off-foot')`, 10_000);
          await wait(400);
          await app.until(STILL, 10_000);
          hold(await app.run(measure(r)), `${v.name} safe ${safe} offline ${r.name}`);
          const foot = await app.run(`({ said: parseFloat(document.documentElement.style.getPropertyValue('--u-sy-off-foot')), drawn: Math.ceil(${OFF}.getBoundingClientRect().bottom) })`);
          assert.equal(foot.said, foot.drawn, `${what}: the strip stays where it was measured`);
          if (safe) await shoot(app, `${v.name}-dark-${r.name}-offline`);
          await app.run(`(__pill.showSync(null), true)`);
        }
      }
    }
    settled();
  } finally {
    await app.close();
  }
});
