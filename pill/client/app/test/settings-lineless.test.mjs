// Desktop Settings as a pure lineless canvas (Option B; spec waves/active
// #19777): every Settings page on the desktop frame (`html[data-u-at="desk"]`) draws no hairline under a section's
// name and none between its rows, names each section with a quiet uppercase eyebrow (at least 4.5:1 on the ground in
// Dark and Light), sets 36 of space between sections, and follows the pointer with a soft rounded fill painted by the
// row's own ::before (never a negative margin on the row). The phone's frame (390, `html[data-u-at="phone"]`) draws no
// line either: its lists are each one soft panel (settings-surfaces.css); a tablet's finger (834, coarse) keeps every
// 44 target and gets no hover fill.
//
// Read from the files first (the sheet's scope, its imports, its hover recipe), then drawn in a headless Chrome
// against a real hub: the desktop with a mouse (1440x900) in Ink and Paper, then a finger at 834x1194 and 390x844.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { execFileSync, spawn } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, rows } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { FOUR, LAYER } from "./resets.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
/** The stand-in node an agent-managed server joins with, as amn3-visual-qa.mjs joins one. */
const NODE = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/examples/stand_in_node");
/** A command run on the demo's hub, as resource-reach-ui.test.mjs runs one. */
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const CSS = source("design/settings-lineless.css");
const code = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");

/** A selector list split on the commas outside brackets. */
function split(list) {
  const out = [];
  let depth = 0;
  let cur = "";
  for (const c of list) {
    if (c === "(" || c === "[") depth++;
    if (c === ")" || c === "]") depth--;
    if (c === "," && depth === 0) {
      out.push(cur.trim());
      cur = "";
      continue;
    }
    cur += c;
  }
  if (cur.trim()) out.push(cur.trim());
  return out;
}

/** Every style rule's selectors, at-rule preludes (`@media …`) left out. */
const selectors = (css) =>
  [...code(css).matchAll(/([^{};]+)\{[^{}]*\}/g)]
    .map((m) => m[1].trim())
    .filter((s) => !s.startsWith("@"))
    .flatMap(split);

// ------------------------------------------------------------ the sheet, read

test("every rule hangs on the desktop frame: nothing reaches the phone's", () => {
  const all = selectors(CSS);
  assert.ok(all.length > 40, `the sheet's selectors read: ${all.length}`);
  const off = all.filter((s) => !s.startsWith('html[data-u-at="desk"]'));
  assert.deepEqual(off, [], "a selector outside html[data-u-at=\"desk\"]");
  assert.doesNotMatch(code(CSS), /data-u-at="phone"|\.phn\b|\.phw\b/, "nothing of the phone's frame");
  // No window width query of its own: the frame is the kit's (kit/frame.ts).
  assert.doesNotMatch(code(CSS), /@media[^{]*width/);
  // The Mobile Settings wave (#19458) sizes the tablet's selects and buttons (`.sel.pd-sel`, `.u-btn` under a coarse
  // pointer): this sheet never styles them, and holds nothing of its own for a coarse pointer.
  assert.doesNotMatch(code(CSS), /\.pd-sel|\.u-btn|pointer:\s*coarse/);
  // Kit tokens only: no colour literal.
  assert.deepEqual(code(CSS).match(/#[0-9a-fA-F]{3,8}\b|rgba?\(/g) ?? [], []);
  // Held inside a Settings page: a project page's own parts (`.pj*`, and its `.pjc` column), the Settings column
  // (`.us-col`, LPage's alone), or `.us-page` / `.pjp` named first. Kit parts that other screens share (an account's
  // rows in Onboarding's Harnesses step) keep their lines there.
  const loose = all
    .map((s) => s.slice('html[data-u-at="desk"]'.length).trim())
    .filter((s) => !/^(:is\(\.us-page, \.pjp\)|\.us-page\b|\.pjp\b|\.pj[a-z0-9]*\b|button\.pjr\b)/.test(s))
    .filter((s) => !/^:is\(\n/.test(s)); // the eyebrow's one list (written over lines), read item by item below
  assert.deepEqual(loose, [], "a selector not held inside a Settings page");
  const eyebrow = code(CSS).match(/html\[data-u-at="desk"\]\n\s*:is\(\n([\s\S]*?)\n\s*\) \{\s*color: var\(--u-text-2\)/);
  assert.ok(eyebrow, "the eyebrow's list");
  const items = split(eyebrow[1]);
  assert.ok(items.length >= 7, J(items));
  for (const i of items) assert.match(i, /^(:is\(\.us-page, \.pjp\)|\.us-page\b|\.pj[a-z0-9]*\b)/, `the eyebrow's ${i} inside a Settings page`);
});

test("imported by Settings (after its own sheets) and by a project's page (after project-page.css), the older sheets left as they are", () => {
  const settings = source("settings/Settings.tsx");
  assert.match(settings, /import "\.\.\/design\/settings2\.css";\nimport "\.\.\/design\/r5b-accounts-usage\.css";\nimport "\.\.\/design\/settings-lineless\.css";/);
  const project = source("settings/ProjectParts.tsx");
  assert.match(project, /import "\.\.\/design\/project-page\.css";\nimport "\.\.\/design\/settings-lineless\.css";/);
  // The older sheets keep their rules as they are: this sheet takes their lines away on the desktop, settings-surfaces.css
  // on the phone, both imported after them.
  assert.match(settings, /import "\.\.\/design\/settings-ends\.css";\nimport "\.\.\/design\/settings-surfaces\.css";/);
  assert.match(project, /import "\.\.\/design\/settings-ends\.css";\nimport "\.\.\/design\/settings-surfaces\.css";/);
  assert.match(source("design/settings2.css"), /\.us-rows > li \+ li \{\s*border-top: 1px solid var\(--u-rule\);/);
  assert.match(source("design/project-page.css"), /\.pjr \{[^}]*border-bottom: 1px solid var\(--u-rule\);/);
});

test("the lines it takes away, the eyebrow, the rhythm", () => {
  const c = code(CSS);
  for (const sel of [
    ':is(.us-page, .pjp) .us-sec-h,',
    ".pjs2 > h2,",
    ".pjc .ppl > h2,",
    ".us-page .sec.dsx > .dsh,",
    ".us-page .um-int-part-h,",
    ':is(.us-page, .pjp) .us-rows > li + li,',
    ".pjc .ppu > .ppr[data-a21],",
    ".us-page .acx .acx-rows > li + li,",
    ".us-page .us-table :is(th, td),",
    ".us-page .um-int-part:not(:has(> .um-int-part-h)) > .um-int-grid,",
    ".us-page .ppg,",
    ".us-page .mmh + .mmh,",
    ".us-page .gw-status,",
    ".us-page .mmcp,",
    ".us-page .dph .dpm {",
  ])
    assert.ok(c.includes(`html[data-u-at="desk"] ${sel}`), `takes the line off ${sel}`);
  assert.match(c, /\{\s*border-top: 0;\s*border-bottom: 0;\s*\}/);
  assert.match(c, /color: var\(--u-text-2\);\s*font: 600 11\.5px\/16px var\(--u-sans\);\s*letter-spacing: 0\.04em;\s*text-transform: uppercase;/);
  assert.match(c, /:is\(\.us-sec-note, \.us-sec-a\) \{\s*letter-spacing: normal;\s*text-transform: none;/);
  // A long head action wraps under the eyebrow on a narrow column instead of running past it (layout-lint, 601).
  assert.match(c, /:is\(\.us-page, \.pjp\) \.us-sec-h \{\s*flex-wrap: wrap;\s*row-gap: 4px;/);
  assert.match(c, /html\[data-u-at="desk"\] \.us-page \.gwz > \* \+ \.us-sec \{\s*margin-top: 36px;/);
  // No boxes: What's new's parts lie flat on the desktop (Hive, #19777 Review 1 P2-1); Changes' head keeps its 32 and
  // no padding under it.
  assert.match(c, /html\[data-u-at="desk"\] \.us-page \.pfn-g \{\s*border: 0;\s*border-radius: 0;\s*background: none;/);
  assert.match(c, /\.us-page \.us-sec\.upw-changes > \.us-sec-h \{\s*min-height: 32px;\s*padding-bottom: 0;/);
  // Models and Devices: 36 above sections, 20 after the lead (the section head's band is the kit's, for its action).
  assert.match(c, /\.us-page \.u-set-col > \.u-set-lead \+ \.u-set-sec \{\s*margin-top: 20px;/);
  // Markup that is gone is not styled: the catalogue's old flat lists.
  assert.doesNotMatch(c, /\.um-int-part\.flat/);
  // What frames the pane is kept: the top bar, the Settings list's divider, a sheet's chrome.
  assert.doesNotMatch(c, /\.u-bar|\.us-side|\.u-sheet/);
});

test("the phone's room under a name and between sections, and a refusal in the fault colour (measured by settings-phone-sec-shots.mjs)", () => {
  const s = code(source("design/settings-surfaces.css"));
  const rules = [...s.matchAll(/([^{};]+)\{([^{}]*)\}/g)].map((m) => [split(m[1]).map((x) => x.replace(/\s+/g, " ").trim()), m[2].replace(/\s+/g, " ").trim()]);
  const NAME = 'html[data-u-at="phone"] .us-page .u-set-col > .u-set-sec > h2';
  const named = rules.filter(([sel, body]) => sel.includes(NAME) && /padding/.test(body)).map(([, body]) => body);
  assert.equal(named.length, 1, "one rule sets a name's room: a second would take it back");
  assert.match(named[0], /padding: 0 0 8px;/);
  // 32 over every part but the first, whatever the first is: Transcription's switch is no section.
  assert.ok(rules.some(([sel, body]) => sel.includes('html[data-u-at="phone"] .us-page .u-set-col > :not(:first-child)') && body === "margin-top: 32px;"));
  // None over the first, nor over the first after an empty line kept for a screen reader.
  assert.ok(rules.some(([sel, body]) => sel.includes('html[data-u-at="phone"] .us-page .u-set-col > .u-set-sec.u-set-sec:first-child') && sel.includes('html[data-u-at="phone"] .us-page .u-set-col > :is(.sr, .u-sr):first-child + :is(.u-set-sec, .u-set-lead, .u-set-mode)') && body === "margin-top: 0;"));
  // An alert alone turns red: a status or a hint that shares its class keeps its own colour.
  const red = rules.filter(([sel, body]) => /--u-fault/.test(body) && sel.some((x) => /\.why/.test(x)));
  assert.deepEqual(red.map(([sel]) => sel), [[':is(.us-page, .pjp, .us-sheet) .why[role="alert"]']]);
  assert.match(source("settings/Form.tsx"), /<p class="q why" role="alert">/, "every <Why> is one");
});

test("the pointer's fill: a ::before under (hover: hover), never a negative margin or a wider row", () => {
  const c = code(CSS);
  const hover = c.slice(c.indexOf("@media (hover: hover)"));
  assert.ok(hover.length > 200, "a hover block");
  assert.match(hover, /::before \{\s*content: "";\s*position: absolute;\s*inset: 1px -8px;\s*border-radius: 10px;\s*background: transparent;\s*pointer-events: none;/);
  assert.match(hover, /background: var\(--u-hover\);/);
  assert.match(hover, /background: color-mix\(in srgb, var\(--u-control-g\) 40%, transparent\);/);
  // The keyboard's row the pointer's fill; a Models row's own; a table's rows a whisper that reaches past both ends.
  assert.match(hover, /:is\(button, a\)\.us-row:focus-visible::before/);
  assert.match(hover, /\.u-set-col \.u-list button\.u-row::before/);
  // What's new's folded parts are rows that open in place: the same fill under the pointer and the keyboard, which the
  // app gives no ring.
  // An update's progress block is parted from its rows by space too: the one line the page Updates still drew.
  assert.match(c, /html\[data-u-at="desk"\] \.us-page \.upu \.upg,[^{}]*\{\s*border-top: 0;\s*border-bottom: 0;/);
  for (const at of ["::before", ":hover::before", ":focus-visible::before"]) assert.ok(hover.includes(`html[data-u-at="desk"] .us-page .pfn-g > summary${at}`), at);
  assert.match(hover, /:hover > :is\(th, td\):first-child \{\s*border-start-start-radius: 10px;\s*border-end-start-radius: 10px;\s*box-shadow: -8px 0 0 var\(--ll-row\);/);
  // The table whisper only while the column is a table (under 580 Machines folds into cards), its borders kept apart so
  // every engine paints the rounded ends and their reach.
  assert.match(hover, /@container sdb \(min-width: 580px\) \{\s*html\[data-u-at="desk"\] \.us-page :is\(\.us-table tbody tr\)/);
  assert.equal((hover.match(/:is\(\.us-table tbody tr\)/g) ?? []).length, (hover.slice(hover.indexOf("@container sdb (min-width: 580px)")).match(/:is\(\.us-table tbody tr\)/g) ?? []).length, "every table hover rule inside the container query");
  assert.match(c, /@container sdb \(min-width: 580px\) \{\s*html\[data-u-at="desk"\] \.us-page \.us-table \{\s*border-collapse: separate;\s*border-spacing: 0;/);
  // Machines is a list's rows since UX-06: its whisper is the row's own, and nothing styles the old table.
  assert.match(hover, /\.plc2 \.pls-nodes \.nds > li\.ndr:hover \{\s*--ll-row: color-mix\(in srgb, var\(--u-control-g\) 40%, transparent\);\s*border-radius: 10px;\s*background: var\(--ll-row\);\s*box-shadow: -8px 0 0 var\(--ll-row\), 8px 0 0 var\(--ll-row\);/);
  assert.doesNotMatch(c, /\.ptb\.nds/);
  // Every ::before and every :hover is inside the hover block.
  assert.equal(c.indexOf("::before"), c.indexOf("::before", c.indexOf("@media (hover: hover)")));
  assert.equal(c.indexOf(":hover"), c.indexOf(":hover", c.indexOf("@media (hover: hover)")));
  // No negative margin anywhere, no width past the column, no stacking context of a row's own.
  assert.doesNotMatch(c, /margin[a-z-]*:\s*[^;]*-\d/);
  assert.doesNotMatch(c, /calc\(100% \+/);
  assert.doesNotMatch(c, /z-index|isolation|overflow/);
  // Rows a little tighter under a mouse only: a finger keeps the kit's heights.
  assert.match(c, /@media \(pointer: fine\) \{[^@]*min-height: 44px;\s*padding-block: 7px;/);
});

// ------------------------------------------------------------ drawn

/** What the open Settings page draws: its heads, rows and their lines, the eyebrow and its contrast, the gaps between
 *  sections, and whether anything runs sideways. */
const MEASURE = `(() => {
  const page = document.querySelector('.main :is(.us-page, .pjp)');
  if (!page) return null;
  const parse = (c) => {
    let m = c.match(/^rgba?\\(([\\d.]+),\\s*([\\d.]+),\\s*([\\d.]+)(?:,\\s*([\\d.]+))?\\)$/);
    if (m) return [+m[1] / 255, +m[2] / 255, +m[3] / 255, m[4] === undefined ? 1 : +m[4]];
    m = c.match(/^color\\(srgb ([\\d.e-]+) ([\\d.e-]+) ([\\d.e-]+)(?: \\/ ([\\d.]+))?\\)$/);
    if (m) return [+m[1], +m[2], +m[3], m[4] === undefined ? 1 : +m[4]];
    return null;
  };
  const ground = (e) => {
    for (let n = e; n; n = n.parentElement) {
      const p = parse(getComputedStyle(n).backgroundColor);
      if (p && p[3] > 0.99) return p;
    }
    return parse(getComputedStyle(document.body).backgroundColor) ?? [1, 1, 1, 1];
  };
  const lum = ([r, g, b]) => [r, g, b].map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((a, v, i) => a + v * [0.2126, 0.7152, 0.0722][i], 0);
  const contrast = (e) => {
    const fg = parse(getComputedStyle(e).color), bg = ground(e);
    if (!fg) return null;
    const mixed = fg.slice(0, 3).map((v, i) => v * fg[3] + bg[i] * (1 - fg[3]));
    const [a, b] = [lum(mixed), lum(bg)].sort((x, y) => y - x);
    return Math.round(((a + 0.05) / (b + 0.05)) * 100) / 100;
  };
  const shown = (e) => e.getClientRects().length > 0;
  const heads = [...page.querySelectorAll('.us-sec-h, .pjs2 > h2, .ppl > h2')].filter(shown);
  const names = [...page.querySelectorAll('.us-sec-h > h2, .pjs2 > h2, .ppl > h2')].filter(shown);
  const rows = [...page.querySelectorAll('.us-rows > li + li, .pjr, .ppu > .ppr[data-a21]')].filter(shown);
  const lines = (e) => { const s = getComputedStyle(e); return s.borderTopWidth + ' ' + s.borderBottomWidth; };
  const col = page.querySelector('.us-col, .pjc');
  const secs = col ? [...col.children].filter((e) => shown(e) && e.matches('.us-sec, .pjs2, .sec')) : [];
  // Between a section and the one right after it (a page's first sentence or a row of buttons between them aside).
  const gaps = secs.filter((s) => secs.includes(s.previousElementSibling)).map((s) => Math.round((s.getBoundingClientRect().top - s.previousElementSibling.getBoundingClientRect().bottom) * 10) / 10);
  let sc = page.querySelector('.us-col, .pjc')?.parentElement;
  while (sc && sc !== document.body && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  const rowStart = [...page.querySelectorAll('.us-row, .pjr')].filter(shown).map((r) => Math.round((r.getBoundingClientRect().left - col.getBoundingClientRect().left) * 10) / 10);
  return {
    uAt: document.documentElement.dataset.uAt,
    hover: matchMedia('(hover: hover)').matches,
    heads: heads.map(lines),
    rows: rows.map(lines),
    names: names.map((h) => { const s = getComputedStyle(h); return { text: h.textContent.trim(), transform: s.textTransform, size: s.fontSize, weight: s.fontWeight, spacing: s.letterSpacing, contrast: contrast(h) }; }),
    gaps,
    rowStart: [...new Set(rowStart)],
    before: [...page.querySelectorAll('.us-row, .pjr')].filter(shown).slice(0, 3).map((r) => getComputedStyle(r, '::before').content),
    minRow: Math.min(...[...page.querySelectorAll('.pjr, .us-rows > li > .us-row')].filter(shown).map((r) => r.getBoundingClientRect().height)),
    hScroll: document.documentElement.scrollWidth - innerWidth,
    scrollerH: sc && sc !== document.body ? sc.scrollWidth - sc.clientWidth : 0,
  };
})()`;

const usTitle = `document.querySelector('.us-page #us-t')?.textContent.trim()`;

/** Where every drawn row of the open Settings page stands (its top, left, width and height, to the pixel). */
const ROWS = `JSON.stringify([...document.querySelectorAll('.us-page .us-rows > li > .us-row')].filter((e) => e.getClientRects().length).map((e) => { const b = e.getBoundingClientRect(); return [Math.round(b.top), Math.round(b.left), Math.round(b.width), Math.round(b.height)]; }))`;

/** Waits until the page's rows have stood still for `quiet` ms (read every 100): General draws rows in once the hub
 *  answers after its title (the member's own row brings "Your name", `settings.defaults` Time zone's line), moving every
 *  row under them, so a row measured before that is not the row under the pointer after it. */
async function rowsSettled(app, quiet = 800, most = 15_000) {
  const end = Date.now() + most;
  let last = await app.run(ROWS);
  let since = Date.now();
  while (Date.now() - since < quiet) {
    if (Date.now() > end) throw new Error(`the page's rows never stood still for ${quiet}ms: ${last}`);
    await wait(100);
    const now = await app.run(ROWS);
    if (now !== last) (last = now, (since = Date.now()));
  }
  return last;
}

/** A page opened in a mode (a reload), measured only once its rows stand still: General's synced rows (Your name,
 *  Merge drafts, Time zone) come in after its title, so a fixed wait can measure the page
 *  before them; a page with no Settings rows stands still at once (after `quiet`). */
async function open(app, mode, hash, ready) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}${hash}` });
  await app.until(`document.documentElement.dataset.mode === ${J(mode)} && (${ready})`, 20_000);
  await rowsSettled(app);
}

const PAGES = (project) => [
  // General draws its rows once its first answers are in (its flat bars before): measured once they are.
  ["General", "#/settings/general", `${usTitle} === 'General' && !!document.querySelector('.main .us-page .us-rows > li > .us-row')`],
  ["Notifications", "#/settings/notifications", `${usTitle} === 'Notifications'`],
  ["Places", "#/settings/places", `${usTitle} === 'Places'`],
  ["Project", `#/settings/projects/${project}`, `!!document.querySelector('.pjp #pj-n')`],
];

// ------------------------------------------------------------ General on a cold load: drawn whole, never moved

/** Read from the document's start on a load of General (or Agents): every frame from the first that draws a row of its page to
 *  1500 ms after it, each row by its name (and which of that name it is) and where its top stands. */
const SAMPLER = `(() => {
  if (!/^#\\/settings\\/(general|agents)/.test(location.hash)) return;
  const got = (window.__genShift = { frames: [], first: null, done: false });
  const tick = () => {
    const rows = [...document.querySelectorAll('.main .us-page .us-rows > li > .us-row')].filter((e) => e.getClientRects().length);
    const now = performance.now();
    if (rows.length) {
      if (got.first === null) got.first = now;
      const seen = {};
      got.frames.push({ at: Math.round(now - got.first), rows: rows.map((r) => { const n = (r.querySelector('.us-row-n')?.textContent ?? '').trim(); seen[n] = (seen[n] ?? 0) + 1; return [n + '#' + seen[n], Math.round(r.getBoundingClientRect().top * 10) / 10]; }) });
    }
    if (got.first === null || now - got.first < 1500) requestAnimationFrame(tick);
    else got.done = true;
  };
  requestAnimationFrame(tick);
})()`;

/** General's synced rows: each must be on the page's first frame of rows, not brought in under the pointer later. */
const SYNCED = ["Your name", "Assistant name", "Merge drafts", "Time zone", "Days begin in", "Setup guide"];

/** Loads General (or `area`) cold (a new document) and reads its frames: what the first drew, and the most any row moved after.
 *  `before`: a script of the test's own, run in the new document before the app's. */
async function coldGeneral(app, mode, before = "", area = "general") {
  const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `${before}\n${SAMPLER}` });
  try {
    // An address of its own each time, so it is a new document (a load), never a move within the one open.
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&cold=${Date.now()}#/settings/${area}` });
    await app.until(`document.documentElement.dataset.mode === ${J(mode)} && window.__genShift?.done === true`, 30_000);
  } finally {
    await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
  }
  const { frames } = await app.run(`window.__genShift`);
  const first = frames[0].rows.map(([k]) => k.replace(/#\d+$/, ""));
  const tops = new Map();
  for (const f of frames) for (const [k, top] of f.rows) tops.set(k, [...(tops.get(k) ?? []), top]);
  const drift = [...tops].map(([k, t]) => [k, Math.round((Math.max(...t) - Math.min(...t)) * 10) / 10]).filter(([, d]) => d > 1);
  return { frames: frames.length, first, drift, moved: drift.length ? frames.filter((f, i) => i === 0 || J(f.rows) !== J(frames[i - 1].rows)).slice(0, 4) : [] };
}

/** Both ways General ends: with the mode's own row, and on a hub that offers the Appearance area, without it. */
const GENERAL_ENDS = [["the mode's own row", "-appearance_customization"], ["the Appearance area", "appearance_customization"]];
for (const [hub, features] of GENERAL_ENDS)
  test("General on a cold load (Paper, then Ink; the desktop and the phone; then with a resource): every synced row is on the first frame of rows, and none moves after it: " + hub, async (t) => {
    const app = await withHubEnv({ PILL_HUB_FEATURES: features }, () => openApp({ width: 1440, height: 900, hover: true, signal: t.signal }));
    try {
      await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
      const bad = [];
      const check = async (at, mode, more = []) => {
        const g = await coldGeneral(app, mode);
        const missing = [...SYNCED, ...more].filter((n) => !g.first.includes(n));
        if (features[0] !== "-" && g.first.includes("Appearance")) bad.push(`${at} the mode's row is drawn beside its area: ${J(g.first)}`);
        if (missing.length) bad.push(`${at} the first frame of rows lacks ${J(missing)}: ${J(g.first)}`);
        if (g.drift.length) bad.push(`${at} rows moved after the first frame (${g.frames} frames): ${J(g.drift)}; ${J(g.moved)}`);
      };
      for (const mode of ["paper", "ink"]) await check(`[1440 ${mode}]`, mode);
      await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await check("[390 ink]", "ink");
      // A resource: its section is drawn with the rest (it came in after the page once, moving every section under it).
      const added = cmd(app.hub, "resource.add", { name: "GPU box", at_once: 2 });
      assert.ok(added?.result?.output?.row?.id ?? added?.output?.row?.id ?? added?.result?.row?.id ?? added?.row?.id, `the resource: ${J(added)}`);
      const below = ["GPU box", "Working", "Settled outcomes", ...(features[0] === "-" ? ["Appearance"] : []), "Snooze intervals"];
      await check("[390 ink, a resource]", "ink", below);
      await app.send("Emulation.clearDeviceMetricsOverride");
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      await check("[1440 ink, a resource]", "ink", below);
      assert.deepEqual(bad, [], bad.join("\n"));
    } finally {
      await app.close();
    }
  });

test("Agents on a cold load (Paper, then Ink; the desktop and the phone): every row is on the first frame of rows, and none moves after it; its flat bars, past the limit too, while the hub's list of settings is not in", async (t) => {
  const was = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "redpill" });
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal }).finally(() => {
    if (was === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = was;
  });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
    const bad = [];
    const check = async (at, mode) => {
      const g = await coldGeneral(app, mode, "", "agents");
      if (J(g.first) !== J(["Approvals", "Auto-settle", "Advanced"])) bad.push(`${at} the first frame of rows: ${J(g.first)}`);
      if (g.drift.length) bad.push(`${at} rows moved after the first frame (${g.frames} frames): ${J(g.drift)}; ${J(g.moved)}`);
    };
    for (const mode of ["paper", "ink"]) await check(`[1440 ${mode}]`, mode);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["paper", "ink"]) await check(`[390 ${mode}]`, mode);
    assert.deepEqual(bad, [], bad.join("\n"));

    // The list never answered, as with a hub that cannot be reached: past the page's limit its bars, never a bare title.
    const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `(() => {
      const post = Worker.prototype.postMessage, held = [];
      window.__letSettings = () => { for (const [w, a] of held.splice(0)) post.apply(w, a); return true; };
      Worker.prototype.postMessage = function (m, ...rest) {
        if (m && m.op === 'get' && m.ask && m.ask.what === 'settings') return void held.push([this, [m, ...rest]]);
        return post.call(this, m, ...rest);
      };
    })()` });
    try {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink&held=1#/settings/agents` });
      const bars = `!!document.querySelector('.main .us-page .us-gen-wait .u-sk')`;
      await app.until(`location.search.includes('held=1') && ${usTitle} === 'Agents' && ${bars}`, 30_000);
      await wait(3_500);
      assert.deepEqual(await app.run(`[${bars}, document.querySelectorAll('.main .us-page .us-row').length]`), [true, 0], "past the limit: the bars, no row");
      await app.run(`window.__letSettings()`);
      await app.until(`!${bars} && document.querySelectorAll('.main .us-page .us-row').length === 3`, 10_000);
    } finally {
      await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
    }
  } finally {
    await app.close();
  }
});

/** Run in a new document before the app: a wait as long as General's own limit (`GENERAL_WAIT_MS`) never ends. What
 *  General draws is then its gate's answer alone, however slow this machine: never the limit's, run out before the test
 *  let its held answers go. A gate that never opens draws no row, and fails the test. `window.__limits`: how many were
 *  held, General's among them. */
const NO_LIMIT = `(() => {
  const later = window.setTimeout;
  window.__limits = 0;
  window.setTimeout = function (fn, ms, ...rest) {
    if (ms !== 2500) return later.call(window, fn, ms, ...rest);
    window.__limits++;
    return later.call(window, () => {}, 2 ** 31 - 1);
  };
})();`;

/** Run in a new document before the app: the worker's messages to the page put in the order of a cold load that loses the
 *  race, whatever this machine's own is. Resources' list is answered empty and what it holds is kept back, with the
 *  status that says so (`disk`: the device's copy not read whole; `core`: the catch-up in its first part; `drop`: that
 *  part, then the line dropped in it before the frames are counted), while every other message goes on. `workspace`: the
 *  workspace's list instead, the status as it is. Once `settings`, `settings.defaults` and the member's row have reached
 *  the page and the real copy is past both, 12 more frames are counted (what General draws on them is kept), then the
 *  list and the status are told as the worker tells them, the list first. */
const RACE = (stage) => `(() => {
  const got = (window.__race = { answered: [], emptied: 0, frames: 0, rows: 0, bars: 0, released: false });
  const lists = new Set(), members = new Set();
  const asks = new Map(), kept = new Map();
  let rev = 0, status = null, hear = null, open = false, member = false, counting = false;
  const inCore = (s) => ({ ...s, caughtUp: false, first: false, sync: { ...s.sync, phase: 'core' } });
  const down = (s) => ({ ...s, line: 'dialling', caughtUp: false, first: false, sync: { ...s.sync, phase: 'reconnecting' } });
  const cut = (s) => (${J(stage)} === 'workspace' ? s : ${J(stage)} === 'disk' ? { ...s, whole: false, core: false } : ${J(stage)} === 'drop' && counting ? down(s) : inCore(s));
  const give = (data) => hear(new MessageEvent('message', { data }));
  const count = () => {
    got.frames++;
    got.rows = Math.max(got.rows, document.querySelectorAll('.main .us-page .us-rows > li > .us-row').length);
    if (document.querySelector('.main .us-page .us-gen-wait')) got.bars++;
    if (got.frames < 12) return void requestAnimationFrame(count);
    open = got.released = true;
    give({ op: 'values', values: [...kept.values()], rev });
    give({ op: 'status', status });
  };
  const ready = () => {
    if (counting || new Set(got.answered).size < 2 || !member || !status?.whole || !status.caughtUp || ![...kept.values()].some((v) => v.value.length)) return;
    counting = true;
    if (${J(stage)} === 'drop') give({ op: 'status', status: cut(status) });
    got.phase = __pill.the().status.sync?.phase;
    requestAnimationFrame(count);
  };
  const take = (m) => {
    if (open) return give(m);
    if (m.op === 'status') (status = m.status), give({ op: 'status', status: cut(m.status) });
    else if (m.op === 'values') {
      rev = m.rev;
      const out = m.values.map((v) => (lists.has(v.sub) ? (kept.set(v.sub, v), got.emptied++, { ...v, value: [] }) : v));
      give({ ...m, values: out });
      if (out.some((v) => members.has(v.sub) && v.value)) member = true;
    } else {
      give(m);
      if (m.op === 'reply' && m.failed === undefined && asks.has(m.req)) got.answered.push(asks.get(m.req));
    }
    ready();
  };
  const post = Worker.prototype.postMessage;
  Worker.prototype.postMessage = function (m, ...rest) {
    for (const s of m?.op === 'sub' ? [m] : m?.op === 'subs' ? m.subs : []) {
      if (s.what.list?.kind === ${J(stage === "workspace" ? "workspace" : "resource")}) lists.add(s.sub);
      if (s.what.row?.kind === 'member') members.add(s.sub);
    }
    if (m?.op === 'get' && (m.ask.what === 'settings' || (m.ask.what === 'read' && m.ask.name === 'settings.defaults'))) asks.set(m.req, m.ask.name ?? m.ask.what);
    return post.call(this, m, ...rest);
  };
  const on = EventTarget.prototype.addEventListener;
  Worker.prototype.addEventListener = function (type, fn, ...rest) {
    if (type !== 'message' || hear) return on.call(this, type, fn, ...rest);
    hear = fn;
    return on.call(this, type, (e) => take(e.data), ...rest);
  };
})();`;

for (const [hub, features] of GENERAL_ENDS)
  test("General on a cold load whose settings are answered before its resources are in (the device's copy still read, the catch-up's first part still coming, or the line dropped in it), or before the workspace's row: its flat bars until then, GPU box on the first frame of rows, and none moves: " + hub, async (t) => {
    const app = await withHubEnv({ PILL_HUB_FEATURES: features }, () => openApp({ width: 1440, height: 900, hover: true, signal: t.signal }));
    try {
      await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
      const added = cmd(app.hub, "resource.add", { name: "GPU box", at_once: 2 });
      assert.ok(added?.result?.output?.row?.id ?? added?.output?.row?.id ?? added?.result?.row?.id ?? added?.row?.id, `the resource: ${J(added)}`);
      const bad = [];
      const check = async (width, stage) => {
        const at = `[${width} ${stage}]`;
        const g = await coldGeneral(app, "ink", `${NO_LIMIT}\n${RACE(stage)}`);
        const race = await app.run(`({ ...window.__race, limits: window.__limits })`);
        if (!race.released || !race.emptied || !race.limits) bad.push(`${at} the race was not run: ${J(race)}`);
        if (stage === "drop" && race.phase !== "reconnecting") bad.push(`${at} the line was not down: ${J(race)}`);
        if (race.rows || race.bars !== race.frames) bad.push(`${at} drawn before what it waits on was in: ${J(race)}`);
        const missing = [...SYNCED, "GPU box", "Working", "Settled outcomes", ...(features[0] === "-" ? ["Appearance"] : []), "Snooze intervals"].filter((n) => !g.first.includes(n));
        if (features[0] !== "-" && g.first.includes("Appearance")) bad.push(`${at} the mode's row is drawn beside its area: ${J(g.first)}`);
        if (missing.length) bad.push(`${at} the first frame of rows lacks ${J(missing)}: ${J(g.first)}`);
        if (g.drift.length) bad.push(`${at} rows moved after the first frame (${g.frames} frames): ${J(g.drift)}; ${J(g.moved)}`);
      };
      for (const stage of ["disk", "core", "drop", "workspace"]) await check(1440, stage);
      await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const stage of ["disk", "core", "drop", "workspace"]) await check(390, stage);
      assert.deepEqual(bad, [], bad.join("\n"));
    } finally {
      await app.close();
    }
  });

/** Put in the open page: every ask of the worker to watch Resources' list or a resource's row held 400 ms (the rest
 *  sent at once), and a sampler from now to 1500 ms after General's first frame: whether its flat bars are ever on a
 *  frame, and each frame's rows. Then the address moves back to General. */
const WARM = `(() => {
  const post = Worker.prototype.postMessage;
  window.__warmPost = post;
  const got = (window.__warm = { held: 0, frames: [], waits: 0, first: null, done: false });
  const ours = (w) => (w && w.list && w.list.kind === 'resource') || (w && w.row && w.row.kind === 'resource');
  const later = (w, m) => (got.held++, setTimeout(() => post.call(w, m), 400));
  Worker.prototype.postMessage = function (m, ...rest) {
    if (m && m.op === 'sub' && ours(m.what)) return void later(this, m);
    if (m && m.op === 'subs' && m.subs.some((s) => ours(s.what))) {
      const held = m.subs.filter((s) => ours(s.what));
      later(this, { op: 'subs', subs: held, unsubs: [] });
      return post.call(this, { ...m, subs: m.subs.filter((s) => !ours(s.what)) }, ...rest);
    }
    return post.call(this, m, ...rest);
  };
  const tick = () => {
    const now = performance.now();
    const general = document.querySelector('.us-page #us-t')?.textContent.trim() === 'General';
    if (general) {
      if (got.first === null) got.first = now;
      if (document.querySelector('.main .us-page .us-gen-wait')) got.waits++;
      const seen = {};
      const rows = [...document.querySelectorAll('.main .us-page .us-rows > li > .us-row')].filter((e) => e.getClientRects().length);
      got.frames.push(rows.map((r) => { const n = (r.querySelector('.us-row-n')?.textContent ?? '').trim(); seen[n] = (seen[n] ?? 0) + 1; return [n + '#' + seen[n], Math.round(r.getBoundingClientRect().top * 10) / 10]; }));
    }
    if (got.first === null || now - got.first < 1500) requestAnimationFrame(tick);
    else got.done = true;
  };
  requestAnimationFrame(tick);
  location.hash = '#/settings/general';
  return true;
})()`;

test("General opened again (Back from Snooze intervals, a resource on the hub): drawn whole on its first frame, never its flat bars, nothing waiting on the worker", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
    const added = cmd(app.hub, "resource.add", { name: "GPU box", at_once: 2 });
    assert.ok(added?.result?.output?.row?.id ?? added?.output?.row?.id ?? added?.result?.row?.id ?? added?.row?.id, `the resource: ${J(added)}`);
    await open(app, "ink", "#/settings/general", `${usTitle} === 'General' && [...document.querySelectorAll('.main .us-page .us-row-n')].some((e) => e.textContent.trim() === 'GPU box')`);
    await app.run(`(location.hash = '#/settings/general/snooze', true)`);
    await app.until(`${usTitle} === 'Snooze intervals'`, 10_000);
    // Long enough for what General watched alone to be let go (the client's unsubscriptions go on the next microtask).
    await wait(600);
    let got;
    try {
      await app.run(WARM);
      await app.until(`window.__warm?.done === true`, 20_000);
      got = await app.run(`window.__warm`);
    } finally {
      await app.run(`(window.__warmPost && (Worker.prototype.postMessage = window.__warmPost), true)`);
    }
    assert.ok(got.frames.length, "General's frames read");
    const first = got.frames[0].map(([k]) => k.replace(/#\d+$/, ""));
    const tops = new Map();
    for (const f of got.frames) for (const [k, top] of f) tops.set(k, [...(tops.get(k) ?? []), top]);
    const drift = [...tops].map(([k, t]) => [k, Math.round((Math.max(...t) - Math.min(...t)) * 10) / 10]).filter(([, d]) => d > 1);
    const at = `(${got.frames.length} frames, ${got.held} resource watches asked of the worker)`;
    assert.equal(got.waits, 0, `General's flat bars on ${got.waits} frames opened again ${at}`);
    const missing = [...SYNCED, "GPU box"].filter((n) => !first.includes(n));
    assert.deepEqual(missing, [], `the first frame lacks ${J(missing)}: ${J(first)} ${at}`);
    assert.deepEqual(drift, [], `rows moved after the first frame ${at}`);
  } finally {
    await app.close();
  }
});

/** Run in a new document before the app: the worker's messages to the page go on as they are until `__line.core()` says
 *  the line dropped and is back in a catch-up's first part, which every status then says until `__line.back()`. With
 *  `resent`, the copy was emptied to be sent again: the status says so, then Resources' list is empty, as the worker
 *  tells them; `back()` tells the list, then the status. */
const LINE = `(() => {
  const line = (window.__line = {});
  const lists = new Set(), kept = new Map();
  let rev = 0, status = null, hear = null, as = null, empty = false;
  const give = (data) => hear(new MessageEvent('message', { data }));
  const say = () => give({ op: 'status', status: as ? as(status) : status });
  const at = (line, phase, resent) => (s) => ({ ...s, line, caughtUp: false, first: false, ...(resent ? { resent: true, core: false } : {}), sync: { ...s.sync, phase } });
  line.core = (resent) => {
    as = at('dialling', 'reconnecting', resent);
    say();
    as = at('open', 'core', resent);
    say();
    empty = resent;
    if (resent) give({ op: 'values', values: [...kept.values()].map((v) => ({ ...v, value: [] })), rev });
    return __pill.the().status.sync.phase;
  };
  line.back = () => {
    if (empty) give({ op: 'values', values: [...kept.values()], rev });
    as = null;
    empty = false;
    say();
  };
  const take = (m) => {
    if (m.op === 'status') return (status = m.status), say();
    if (m.op !== 'values') return give(m);
    rev = m.rev;
    for (const v of m.values) if (lists.has(v.sub)) kept.set(v.sub, v);
    give(empty ? { ...m, values: m.values.map((v) => (lists.has(v.sub) ? { ...v, value: [] } : v)) } : m);
  };
  const post = Worker.prototype.postMessage;
  Worker.prototype.postMessage = function (m, ...rest) {
    for (const s of m?.op === 'sub' ? [m] : m?.op === 'subs' ? m.subs : []) if (s.what.list?.kind === 'resource') lists.add(s.sub);
    for (const u of m?.op === 'unsub' ? [m.sub] : m?.op === 'subs' ? m.unsubs : []) lists.delete(u), kept.delete(u);
    return post.call(this, m, ...rest);
  };
  const on = EventTarget.prototype.addEventListener;
  Worker.prototype.addEventListener = function (type, fn, ...rest) {
    if (type !== 'message' || hear) return on.call(this, type, fn, ...rest);
    hear = fn;
    return on.call(this, type, (e) => take(e.data), ...rest);
  };
})();`;

/** Put in the open page: General opened, and every frame of it read to 1500 ms after its first frame of rows. After 12
 *  frames of its flat bars the line is `back()`. */
const RESENT = `(() => {
  const got = (window.__resent = { bars: 0, early: 0, back: false, frames: [], first: null, done: false });
  const tick = () => {
    const now = performance.now();
    if (document.querySelector('.us-page #us-t')?.textContent.trim() === 'General') {
      const rows = [...document.querySelectorAll('.main .us-page .us-rows > li > .us-row')].filter((e) => e.getClientRects().length);
      if (document.querySelector('.main .us-page .us-gen-wait')) got.bars++;
      if (rows.length) {
        if (!got.back) got.early++;
        if (got.first === null) got.first = now;
        const seen = {};
        got.frames.push(rows.map((r) => { const n = (r.querySelector('.us-row-n')?.textContent ?? '').trim(); seen[n] = (seen[n] ?? 0) + 1; return [n + '#' + seen[n], Math.round(r.getBoundingClientRect().top * 10) / 10]; }));
      }
      if (!got.back && got.bars + got.early >= 12) (got.back = true), __line.back();
    }
    if (got.first === null || now - got.first < 1500) requestAnimationFrame(tick);
    else got.done = true;
  };
  requestAnimationFrame(tick);
  location.hash = '#/settings/general';
  return true;
})()`;

test("General opened again while the line is back from a drop, its catch-up in the first part: whole on its first frame over a copy that holds its rows; over a copy emptied to be sent again, its flat bars until Resources are in", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
    const added = cmd(app.hub, "resource.add", { name: "GPU box", at_once: 2 });
    assert.ok(added?.result?.output?.row?.id ?? added?.output?.row?.id ?? added?.result?.row?.id ?? added?.row?.id, `the resource: ${J(added)}`);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `${NO_LIMIT}\n${LINE}` });
    const read = (frames) => {
      const tops = new Map();
      for (const f of frames) for (const [k, top] of f) tops.set(k, [...(tops.get(k) ?? []), top]);
      return {
        missing: [...SYNCED, "GPU box"].filter((n) => !frames[0].some(([k]) => k.replace(/#\d+$/, "") === n)),
        drift: [...tops].map(([k, v]) => [k, Math.round((Math.max(...v) - Math.min(...v)) * 10) / 10]).filter(([, d]) => d > 1),
      };
    };
    /** General opened in a new document, then left for Snooze intervals on a line caught up. */
    const visited = async (n) => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink&line=${n}#/settings/general` });
      await app.until(`!!window.__line && ${usTitle} === 'General' && [...document.querySelectorAll('.main .us-page .us-row-n')].some((e) => e.textContent.trim() === 'GPU box') && __pill.the().status.sync?.phase === 'ready'`, 30_000);
      await app.run(`(location.hash = '#/settings/general/snooze', true)`);
      await app.until(`${usTitle} === 'Snooze intervals'`, 10_000);
      await wait(600);
    };

    await visited(1);
    assert.equal(await app.run(`__line.core(false)`), "core");
    await app.run(WARM);
    await app.until(`window.__warm?.done === true`, 20_000);
    const warm = await app.run(`({ ...window.__warm, phase: __pill.the().status.sync.phase })`);
    assert.equal(warm.phase, "core", "still in the catch-up's first part at the end");
    assert.equal(warm.waits, 0, `General's flat bars on ${warm.waits} of ${warm.frames.length} frames`);
    assert.deepEqual(read(warm.frames), { missing: [], drift: [] });

    await visited(2);
    assert.equal(await app.run(`__line.core(true)`), "core");
    await app.run(RESENT);
    await app.until(`window.__resent?.done === true`, 20_000);
    const { frames, ...resent } = await app.run(`({ ...window.__resent, limits: window.__limits })`);
    assert.ok(resent.limits, `General's own limit held: ${J(resent)}`);
    assert.ok(resent.bars >= 12 && resent.early === 0, `rows drawn before Resources were in: ${J(resent)}`);
    assert.deepEqual(read(frames), { missing: [], drift: [] });
  } finally {
    await app.close();
  }
});

test("General waits whole: its list asked again the moment a line opens, its defaults beside it, its flat bars until both are in", () => {
  const settings = source("settings/Settings.tsx");
  // The record's list and its watch, a module of their own (the first screen reads it without the pages).
  const state = source("settings/state.ts");
  const css = source("design/settings2.css");
  // A line that opens asks for a list still unread at once, never after the retry's timer (it was 500 ms idle).
  assert.match(state, /createRoot\(\(\) => \{\s*createEffect\(link, \(\) => ask\(\)\);/);
  assert.match(state, /clearTimeout\(again\);/);
  const page = settings.slice(settings.indexOf("function GeneralPage("), settings.indexOf("\n}\n", settings.indexOf("function GeneralPage(")));
  assert.match(page, /createEffect\(link, \(\) => void \(untrack\(defaultsSettled\) \|\| readDefaults\(\)\)\);/);
  assert.match(page, /setTimeout\(\(\) => setLate\(true\), GENERAL_WAIT_MS\);\s*onCleanup\(\(\) => clearTimeout\(waited\)\);/);
  assert.match(page, /<Show\s+when=\{ready\(\)\}\s+fallback=\{\s*<div class="us-gen-wait" aria-busy="true">\s*<Skeleton lines=\{8\} \/>/);
  assert.match(settings, /const GENERAL_WAIT_MS = 2500;/);
  // An older hub's refusal settles the defaults; a line that is down never does.
  assert.match(source("settings/workspaceDefaults.ts"), /\.catch\(\(e\) => \{\s*if \(!lineDown\(e\)\) setDefaultsSettled\(true\);/);
  // Resources' list and rows are waited on too, from a copy that holds the core rows and came past a catch-up's first
  // part once (never `caughtUp`, which a slow copy holds back), unless they were let go since to be sent again.
  assert.match(state, /new Set\(\["first", "history", "ready"\]\)/);
  assert.match(state, /coreRows = createMemo\(\(was\?: boolean\) => \{\s*const s = status\(\);\s*return copyWhole\(s\) && \(!!was \|\| PAST_CORE\.has\(s\?\.sync\?\.phase\)\);/);
  // Resources' session watch (Settings search's) held from the page, so it is warm when the page is opened again.
  assert.match(page, /\n  resourceNames\(\);\n  const resourceKeys = useListLoaded/);
  assert.match(page, /const resourceKeys = useListLoaded\(\(\) => \(\{ kind: "resource", order: \[\{ field: "name" \}\] \}\)\);/);
  assert.match(page, /const k = resourceKeys\(\);\s*return coreIn\(\) && k !== undefined && resourceRows\(\)\.length >= k\.length;/);
  // The workspace's row too: its rows' values, one of which takes a second line on a phone.
  assert.match(page, /props\.settings\.length > 0\) && !!ws\(\) && /);
  assert.match(page, /defaultsSettled\(\)\) && resourcesReady\(\)\)\)\);/);
  assert.doesNotMatch(page, /\?\.caughtUp|useRowsLoaded\(/);
  // The bars on the column's start edge.
  assert.match(css, /\.us-gen-wait > \.u-sk \{\s*padding-inline: 0;\s*\}/);
});

test("the desktop (1440x900, a mouse), Ink and Paper: no lines, an eyebrow at 4.5:1, 36 between sections, nothing sideways; the hover fill reaches past the row and a Help tip stays on top", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const bad = [];
    for (const mode of ["ink", "paper"]) {
      for (const [name, hash, ready] of PAGES(project)) {
        await open(app, mode, hash, ready);
        const m = await app.run(MEASURE);
        assert.ok(m, `${name}: the page is drawn`);
        const at = `[${name} ${mode}]`;
        if (m.uAt !== "desk" || !m.hover) bad.push(`${at} not the desktop with a mouse: ${m.uAt} ${m.hover}`);
        if (!m.heads.length || !m.names.length) bad.push(`${at} no section heads to measure`);
        for (const l of m.heads) if (l !== "0px 0px") bad.push(`${at} a head's line: ${l}`);
        for (const l of m.rows) if (l !== "0px 0px") bad.push(`${at} a row's line: ${l}`);
        for (const n of m.names) {
          if (n.transform !== "uppercase" || n.size !== "11.5px" || n.weight !== "600") bad.push(`${at} "${n.text}" is not the eyebrow: ${J(n)}`);
          if (n.contrast == null || n.contrast < 4.5) bad.push(`${at} "${n.text}" contrast ${n.contrast} < 4.5`);
        }
        for (const g of m.gaps) if (Math.abs(g - 36) > 1.5) bad.push(`${at} ${g}px between sections, want 36: ${J(m.gaps)}`);
        if (m.rowStart.some((x) => Math.abs(x) > 0.5)) bad.push(`${at} a row off the column's start edge: ${J(m.rowStart)}`);
        if (m.before.some((c) => c !== '""')) bad.push(`${at} a row without its hover surface: ${J(m.before)}`);
        if (m.hScroll > 1 || m.scrollerH > 1) bad.push(`${at} runs sideways: page ${m.hScroll}, scroller ${m.scrollerH}`);
      }
    }
    assert.deepEqual(bad, [], bad.join("\n"));

    // The pointer on a General row: its ::before fills and reaches 8 past each side; the row itself is not moved. The
    // row is picked once General's rows stand still (`open` waits for them: the rows the hub's answers bring in come
    // after its title), and the pointer goes where the row is at that moment, read again on every try.
    await open(app, "ink", "#/settings/general", `${usTitle} === 'General'`);
    const picked = await app.run(`(() => {
      const r = [...document.querySelectorAll('.us-page .us-rows > li > .us-row')].find((e) => e.getClientRects().length && e.getBoundingClientRect().top > 80 && e.getBoundingClientRect().bottom < innerHeight - 20);
      if (!r) return null;
      r.setAttribute('data-lineless-probe', '');
      return true;
    })()`);
    assert.ok(picked, "a General row in the window");
    const probe = `(() => { const b = document.querySelector('[data-lineless-probe]').getBoundingClientRect(); return { x: b.left + b.width / 3, y: b.top + b.height / 2, left: b.left, width: b.width }; })()`;
    const fill = `getComputedStyle(document.querySelector('[data-lineless-probe]'), '::before')`;
    assert.equal(await app.run(`${fill}.backgroundColor`), "rgba(0, 0, 0, 0)", "no fill at rest");
    // The pointer brought in from off the row, as a hand moves it, until the row reads as hovered with the row itself
    // under the pointer (what is under the pointer is said if it never does); the fill read with transitions off, so
    // it is the rule's, not a frame's.
    let row = await app.run(probe);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: row.x, y: 4 });
    await wait(100);
    let over = null;
    for (let i = 0; i < 10 && !(over?.hover && over?.inRow); i++) {
      row = await app.run(probe);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: row.x + i, y: row.y });
      await wait(150);
      over = await app.run(`(() => { const r = document.querySelector('[data-lineless-probe]'); const at = document.elementFromPoint(${row.x + i}, ${row.y}); const path = []; for (let e = at; e && path.length < 6; e = e.parentElement) path.push(e.tagName.toLowerCase() + (e.className && typeof e.className === 'string' ? '.' + e.className.trim().split(/\\s+/).join('.') : '')); return { hover: r.matches(':hover'), inRow: !!at && r.contains(at), path, try: ${i}, at: ${J(row)} }; })()`);
    }
    assert.ok(over?.hover, `the row under the pointer reads as hovered: ${J(over)}`);
    assert.ok(over?.inRow, `the pointer is on the row itself: ${J(over)}`);
    await app.run(`(() => { const st = document.createElement('style'); st.id = 'lineless-no-motion'; st.textContent = '*, *::before { transition: none !important; }'; document.head.append(st); return true; })()`);
    await wait(100);
    const hovered = await app.run(`(() => { const s = ${fill}; const r = document.querySelector('[data-lineless-probe]').getBoundingClientRect(); return { bg: s.backgroundColor, left: s.left, right: s.right, top: s.top, radius: s.borderTopLeftRadius, rowLeft: r.left, rowWidth: r.width }; })()`);
    await app.run(`(document.getElementById('lineless-no-motion')?.remove(), true)`);
    assert.notEqual(hovered.bg, "rgba(0, 0, 0, 0)", `the fill under the pointer: ${J(hovered)}`);
    assert.equal(hovered.left, "-8px", J(hovered));
    assert.equal(hovered.right, "-8px", J(hovered));
    assert.equal(hovered.radius, "10px", J(hovered));
    // Against where the row stood the moment the pointer came onto it.
    assert.equal(hovered.rowLeft, row.left, `the row itself does not move: ${J({ before: row, hovered })}`);
    assert.equal(hovered.rowWidth, row.width, `nor grow: ${J({ before: row, hovered })}`);

    // A Help tip opened from a row stays on top of the rows under it, inside the window: General has help marks.
    const tip = await app.run(`(() => {
      const h = [...document.querySelectorAll('.us-page .us-row-nb > .inf.us-help')].find((e) => e.getClientRects().length);
      if (!h) return null;
      h.scrollIntoView({ block: 'center' });
      h.click();
      return true;
    })()`);
    assert.ok(tip, "a Help mark on General to open");
    const box = await app.until(`(() => { const t = [...document.querySelectorAll('.us-tip')].find((e) => e.getClientRects().length); if (!t) return null; const b = t.getBoundingClientRect(); const hit = document.elementFromPoint(b.left + b.width / 2, b.top + Math.min(b.height - 4, 14)); return { left: b.left, right: b.right, top: b.top, bottom: b.bottom, onTop: !!hit && t.contains(hit) }; })()`, 5_000);
    assert.ok(box.onTop, `the tip is on top where it is drawn: ${J(box)}`);
    assert.ok(box.left >= 0 && box.right <= 1440 && box.bottom <= 900, `the tip inside the window: ${J(box)}`);
  } finally {
    await app.close();
  }
});

test("What's new's folded parts (1440x900, a mouse): the row's own fill under the pointer and the keyboard, as the rows under them; an update's progress draws no line", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .app.r27')`, 30_000);
      assert.equal(await app.run(`matchMedia('(hover: hover)').matches`), true, "no mouse");
      await app.run(`__pill.fleet.fixture({ state: "rolling", nodes: 12, away: false, progress: true })`);
      await app.run(`(location.hash = '#/settings/updates', true)`);
      await app.until(`!!document.querySelector('.us-page .upu .upg [role=progressbar]')`, 15_000);
      assert.equal(await app.run(`getComputedStyle(document.querySelector('.us-page .upu .upg')).borderBottomWidth`), "0px", `${mode}: a line under the update's progress`);
      await app.run(`(location.hash = '#/settings/updates/whats-new', true)`);
      const parts = `document.querySelectorAll('.us-page .upr details.pfn-g > summary')`;
      await app.until(`${parts}.length === 2`, 15_000);
      const fill = (i) => `(() => { const s = getComputedStyle(${parts}[${i}], '::before'); return { bg: s.backgroundColor, left: s.left, right: s.right, radius: s.borderTopLeftRadius }; })()`;
      const NONE = "rgba(0, 0, 0, 0)";
      // A part's fill once its rule holds, its 120ms fade ended here rather than waited out: a busy machine may draw no
      // frame for seconds, and a fade moves by frames.
      const filled = (i) => `(${parts}[${i}].getAnimations({ subtree: true }).forEach((a) => a.finish()), getComputedStyle(${parts}[${i}], '::before').backgroundColor !== ${J(NONE)})`;
      assert.equal((await app.run(fill(0))).bg, NONE, `${mode}: a fill at rest`);
      const at = await app.run(`(() => { const r = ${parts}[0].getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y - 200 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
      await app.until(`${parts}[0].matches(':hover') && ${filled(0)}`, 20_000);
      const hovered = await app.run(fill(0));
      assert.deepEqual([hovered.left, hovered.right, hovered.radius], ["-8px", "-8px", "10px"], `${mode}: ${J(hovered)}`);
      assert.equal((await app.run(fill(1))).bg, NONE, `${mode}: the other part filled too`);
      if (process.env.PILL_SHOTS) await app.shot(`${process.env.PILL_SHOTS}/whats-new-fold-hover-1440-${mode}.png`);
      // The keyboard's part: reached by Tab from the one before it, the same fill, as the app draws no ring.
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
      await app.run(`(${parts}[0].focus(), true)`);
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
      await app.until(`document.activeElement === ${parts}[1] && ${filled(1)}`, 20_000);
      assert.equal((await app.run(fill(1))).bg, hovered.bg, `${mode}: the keyboard's part not filled as the pointer's`);
      await app.run(`__pill.fleet.clear()`);
    }
  } finally {
    await app.close();
  }
});

/** The phone's two edges: its panels and where their rows' words start, the names and the words that stand outside them,
 *  and what a name's line ends with. */
const EDGES = `(() => {
  const shown = (e) => e.getClientRects().length > 0 && !e.closest('.sr, .u-sr');
  const words = (e) => { const r = document.createRange(); r.selectNodeContents(e); const b = r.getBoundingClientRect(); return { text: e.textContent.trim().slice(0, 24), left: b.left, right: b.right }; };
  const all = (q) => [...document.querySelectorAll('.us-page ' + q + ', .pjp ' + q)].filter(shown);
  const panels = [...all('.us-rows'), ...all('.u-list'), ...all('.pjs2 > .pjr')].filter((e) => getComputedStyle(e).backgroundColor !== 'rgba(0, 0, 0, 0)').map((e) => { const b = e.getBoundingClientRect(); return { left: b.left, right: b.right, row: b.left + parseFloat(getComputedStyle(e).paddingLeft) }; });
  const inside = (e) => e.closest('.us-rows, .u-list, .pjr');
  return {
    panels,
    words: [...all('h2'), ...all('.pjnote'), ...all('.us-lead'), ...all('.us-none')].filter((e) => !inside(e) && !e.closest('.u-bar')).map(words),
    ends: [...all('.us-sec-note'), ...all('.u-set-note')].filter((e) => !inside(e)).map(words),
  };
})()`;

test("a finger: the tablet (834x1194) is lineless with its 44 targets and no hover fill; the phone (390x844) has no lines either, its lists on a surface of their own and the words outside them on its edges", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const bad = [];
    for (const [w, h] of [
      [834, 1194],
      [390, 844],
    ]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const mode of ["ink", "paper"]) {
        for (const [name, hash, ready] of PAGES(project)) {
          await open(app, mode, hash, ready);
          const m = await app.run(MEASURE);
          assert.ok(m, `${name} ${w}: the page is drawn`);
          const at = `[${name} ${w} ${mode}]`;
          if (m.hover) bad.push(`${at} a finger reads (hover: hover)`);
          if (m.before.some((c) => c !== "none" && c !== "normal")) bad.push(`${at} a hover surface under a finger: ${J(m.before)}`);
          if (m.hScroll > 1 || m.scrollerH > 1) bad.push(`${at} runs sideways: page ${m.hScroll}, scroller ${m.scrollerH}`);
          if (w > 600) {
            if (m.uAt !== "desk") bad.push(`${at} not the desktop frame: ${m.uAt}`);
            for (const l of [...m.heads, ...m.rows]) if (l !== "0px 0px") bad.push(`${at} a line: ${l}`);
            for (const n of m.names) if (n.transform !== "uppercase" || n.contrast == null || n.contrast < 4.5) bad.push(`${at} "${n.text}": ${J(n)}`);
            if (m.minRow < 44 - 0.5) bad.push(`${at} a row ${m.minRow}px tall under a finger, want >= 44`);
          } else {
            if (m.uAt !== "phone") bad.push(`${at} not the phone's frame: ${m.uAt}`);
            // The phone's own look (settings-surfaces.css): no line under a name nor between rows, names in their own case.
            for (const l of [...m.heads, ...m.rows]) if (l !== "0px 0px") bad.push(`${at} a line on the phone: ${l}`);
            for (const n of m.names) if (n.transform === "uppercase") bad.push(`${at} "${n.text}" in the desktop's eyebrow on the phone`);
            // One edge outside a panel, one inside it: a name and the words under it on the panel's own edges, a row 16 in.
            const e = await app.run(EDGES);
            if (!e.panels.length || !e.words.length) bad.push(`${at} no panel or no words measured: ${J(e)}`);
            for (const x of e.words) if (Math.abs(x.left - e.panels[0].left) > 0.5) bad.push(`${at} "${x.text}" starts ${x.left}, its panel ${e.panels[0].left}`);
            for (const x of e.ends) if (Math.abs(x.right - e.panels[0].right) > 0.5) bad.push(`${at} "${x.text}" ends ${x.right}, its panel ${e.panels[0].right}`);
            for (const x of e.panels) if (x.left !== e.panels[0].left || x.right !== e.panels[0].right || Math.abs(x.row - x.left - 16) > 0.5) bad.push(`${at} a panel or its row off the edges: ${J(e.panels)}`);
          }
        }
      }
    }
    assert.deepEqual(bad, [], bad.join("\n"));
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------ the inventory, swept

/** Every drawn element of the Settings page's column that has a line or a box of its own (a non-zero border on any
 *  side in a colour that shows, or a ring its shadow draws inside its edge), a form control, code, a sheet, a tip, the
 *  danger zone and the ring of an update's step mark (a number in a ring, a mark and no separator) aside: what this
 *  sheet missed, wherever it is, not only what it names. */
const SWEEP = `(() => {
  const roots = [...document.querySelectorAll('.main .us-page :is(.us-col, .u-set-col), .main .pjp .pjc')];
  const skip = 'input, select, textarea, button, a.btn, [role=switch], [role=radio], [role=checkbox], [role=tab], [role=tablist], [role=dialog], [role=menu], .u-btn, .btn, .sel, .u-switch, .chip, .u-input, .fld, .u-seg, [data-slot=segmented-control], code, pre, kbd, .dz, .us-danger, .tipp, .u-sheet, .u-kit-sheet, .upst-m, img, svg, canvas, video';
  const shown = (c) => c !== 'transparent' && !/^rgba\\(.*,\\s*0\\)$/.test(c) && !/\\/\\s*0\\)$/.test(c);
  const out = [];
  for (const root of roots) for (const e of [root, ...root.querySelectorAll('*')]) {
    if (!e.getClientRects().length || e.closest(skip)) continue;
    const s = getComputedStyle(e);
    if (s.visibility === 'hidden') continue;
    const sides = ['Top', 'Right', 'Bottom', 'Left'].filter((k) => parseFloat(s['border' + k + 'Width']) > 0 && s['border' + k + 'Style'] !== 'none' && shown(s['border' + k + 'Color']));
    if (/(^|\\s)0px 0px 0px [\\d.]*[1-9][\\d.]*px inset/.test(s.boxShadow)) sides.push('Ring');
    if (!sides.length) continue;
    const cls = typeof e.className === 'string' ? e.className.trim().split(/\\s+/).filter(Boolean).slice(0, 3).join('.') : '';
    out.push(e.tagName.toLowerCase() + (cls ? '.' + cls : '') + ' [' + sides.join(',') + ']');
  }
  return { roots: roots.length, lines: [...new Set(out)] };
})()`;

test("the Settings inventory on the desktop (1440x900, Ink and Paper): no line and no box left in any page's column", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
    // From the hub, not the page: the page lists only what something on screen watches, keyed by that watch's exact spec.
    const harness = rows(app.hub, "harness").map((h) => h.name).find(Boolean);
    assert.ok(harness, "a harness to open under Models");
    // A skill of the hub's own, so its list has a first page to open; what the hub answers is kept and said if the list
    // still stands empty. (MCP servers have no area of their own: Integrations is the one place for them.)
    const seeded = await app.run(`(async () => {
      const p = __pill.the();
      const said = (a) => (a && a.ok !== false ? "ok" : String(a?.reason ?? "refused"));
      const out = {};
      out.skill = said(await p.send("skill.create", { slug: "lineless-probe", name: "Lineless probe", description: "A skill to open", files: [{ path: "SKILL.md", utf8: "---\\nname: lineless-probe\\ndescription: A skill to open\\n---\\nOpen me.\\n" }] }).answer.catch((e) => ({ ok: false, reason: String(e) })));
      return out;
    })()`);
    const routes = [
      ["General", "general"],
      ["Notifications", "notifications"],
      ["Agents", "agents"],
      ["Models", "models"],
      [`Models > ${harness}`, `models/${harness}`],
      ["Skills", "skills", ".us-col .us-rows :is(button.us-row, .us-row-go)"],
      ["Integrations", "integrations", ".us-col [data-detail-key]"],
      ["Memory", "memory"],
      ["Voice", "voice"],
      ["Places", "places"],
      ["Places > Hub", "places/hub"],
      ["Places > Sandboxes", "places/sandboxes"],
      ["Devices", "devices", ".u-set-col .u-list button.u-row"],
      ["Updates", "updates"],
      ["Project", `projects/${project}`],
    ];
    const ready = `(() => { const r = document.querySelector('.main :is(.us-page :is(.us-col, .u-set-col), .pjp .pjc)'); return !!r && r.getClientRects().length > 0; })()`;
    const bad = [];
    const details = new Set();
    const empty = new Set();
    for (const mode of ["ink", "paper"]) {
      for (const [name, path, detail] of routes) {
        const at = `[${name} ${mode}]`;
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/settings/${path}` });
        if (!(await app.until(`document.documentElement.dataset.mode === ${J(mode)} && location.hash === ${J(`#/settings/${path}`)} && ${ready}`, 15_000).then(() => true, () => false))) {
          bad.push(`${at} the page never drew its column`);
          continue;
        }
        await wait(900);
        const m = await app.run(SWEEP);
        for (const l of m.lines) bad.push(`${at} ${l}`);
        if (!detail) continue;
        // The first thing the list opens, swept as well (a skill's, a server's, an integration's, a device's page): a
        // list with nothing to open, or a row that opens no page, fails as a page that never drew does.
        const opened = await app.run(`(() => { const r = document.querySelector(${J(`.main .us-page ${detail}`)}); if (!r) return null; const h = location.hash; r.click(); return h; })()`);
        if (!opened) {
          // A list with nothing in it shows its empty line: said, with what the hub answered when it was given one;
          // a list with rows that offers none to open fails.
          const none = await app.run(`!!document.querySelector('.main .us-page .us-col .us-none')`);
          if (none) empty.add(`${name}: empty in this demo (seeding: ${J(seeded)})`);
          else bad.push(`[${name} ${mode}] no first row to open (${detail})`);
          continue;
        }
        if (!(await app.until(`location.hash !== ${J(opened)} && ${ready}`, 10_000).then(() => true, () => false))) {
          bad.push(`[${name} ${mode}] its first row opened no page of its own (still ${opened})`);
          continue;
        }
        await wait(900);
        const d = await app.run(SWEEP);
        for (const l of d.lines) bad.push(`[${name} > first, ${mode}] ${l}`);
        details.add(name);
      }
    }
    assert.deepEqual(bad, [], bad.join("\n"));
    // Every one of the three lists had its first page swept (the skill seeded above gives the one the demo leaves empty
    // a row); a list still empty is named with the hub's answer in the failure.
    console.log(`settings-lineless sweep: details swept ${J([...details].sort())}; empty ${J([...empty])}`);
    assert.deepEqual([...details].sort(), ["Devices", "Integrations", "Skills"], `a first page swept under each of the three lists (empty: ${J([...empty])})`);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------ the phone, and the states a page draws only sometimes

test("a long choice that cannot be pressed keeps its tone under the pointer; a project's row on a phone-wide window answers it", () => {
  const ends = code(source("design/settings-ends.css"));
  assert.match(ends, /\.us-row\.us-long:not\(:disabled, \[aria-disabled="true"\]\):hover > \.us-row-e \{\s*background: var\(--u-control\);/);
  assert.doesNotMatch(ends, /\.us-long:hover/);
  const phone = code(source("design/settings-surfaces.css"));
  assert.match(phone, /@media \(hover: hover\) \{\s*html\[data-u-at="phone"\] \.pjp :is\(\.pjs2, \.adv\) > button\.pjr:not\(:disabled\):hover \{\s*background: color-mix\(in srgb, var\(--u-text\) 4%, var\(--u-panel\)\);/);
});

/** Every surface of the phone's Settings that stands on another one, and the outermost ones' edges. */
const SURFACES = `(() => {
  const q = '.us-rows, .u-list, .nds, .ppu, .pcn, .pcn > li, .acx-banked, .slink-acct, .slink-pm, .upg, .pfn-g, .mmbad, .apc';
  const filled = (e) => !/^rgba\\(.*,\\s*0\\)$/.test(getComputedStyle(e).backgroundColor) && getComputedStyle(e).backgroundColor !== 'transparent';
  const name = (e) => e.tagName.toLowerCase() + '.' + String(e.className).trim().split(/\\s+/).join('.');
  const all = [...document.querySelectorAll('.main .us-page :is(' + q + ')')].filter((e) => e.getClientRects().length && filled(e));
  const outer = all.filter((e) => !e.parentElement.closest(q) || !all.some((o) => o !== e && o.contains(e)));
  // The page's own scroller, as MEASURE finds it: .main clips what runs past it (app.css), so the document never tells.
  let sc = document.querySelector('.main .us-page :is(.us-col, .u-set-col)')?.parentElement;
  while (sc && sc !== document.body && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  return {
    nested: all.filter((e) => !outer.includes(e)).map(name),
    outer: outer.map((e) => { const b = e.getBoundingClientRect(); return { name: name(e), left: b.left, right: b.right }; }),
    hScroll: document.documentElement.scrollWidth - innerWidth,
    scrollerH: sc && sc !== document.body ? sc.scrollWidth - sc.clientWidth : null,
  };
})()`;

/** A token's colour as the page draws it. */
const TONE = (token) => `(() => { const e = document.querySelector('.main .us-page').appendChild(document.createElement('i')); e.style.background = 'var(${token})'; const c = getComputedStyle(e).backgroundColor; e.remove(); return c; })()`;

/** Link's wallet as the page reads it (`integration.wallet_list`), stood in on the sync worker's line as
 *  stripe-link-shots.mjs does: a real hub reads it from `link-cli`, and no Link account is ever reached. */
const WALLET = (wallet) => `(() => {
  const wallet = ${J(wallet)};
  const reqs = new Set();
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener('message', (ev) => {
        const d = ev.data;
        if (!d || d.op !== 'reply' || !reqs.delete(d.req)) return;
        delete d.failed;
        d.value = wallet;
      });
    }
    postMessage(m, ...rest) {
      if (m?.op === 'get' && m.ask?.what === 'read' && m.ask.name === 'integration.wallet_list') reqs.add(m.req);
      return super.postMessage(m, ...rest);
    }
  };
})();`;

const idIn = (v, prefix) => J(v).match(new RegExp(`"(${prefix}_[0-9A-HJKMNP-TV-Z]{26})"`))?.[1] ?? null;
const hubRows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

/** Two servers attached as an agent attaches them (asked by a thread, the member's yes, joined by a stand-in node with
 *  its token). Returns the integration's id. */
async function attachServers(app, kids) {
  const as = (name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", app.hub]).toString());
  const output = (o) => o?.result?.output ?? o?.output ?? null;
  const thread = idIn(as("thread.create", { title: "Provision the storefront servers", project: app.world.projects[0], harness: "claude-code" }), "thr");
  as("integration.connect", { integration_id: "hetzner-cloud" });
  as("integration.profile_add", { integration_id: "hetzner-cloud", name: "Work" });
  for (const [i, label] of ["web-prod-1", "ci-runner-2"].entries()) {
    const asked = output(as("agent_node.attach", { integration_id: "hetzner-cloud", profile: "work", label, purpose: "Serve the storefront", transport: "outbound_join", host_display: `203.0.113.${i + 7}`, external_id: `471${i}`, persistent: true }, thread));
    const token = asked?.token ?? output(as("ask.answer", { ask: asked.ask.id, part: asked.ask.parts[0].id, value: { kind: "yes" } }))?.token;
    assert.ok(token, `${label}: a token to join with: ${J(asked)}`);
    const id = `nod_01JD${Array.from({ length: 22 }, () => "0123456789ABCDEFGHJKMNPQRSTVWXYZ"[Math.floor(Math.random() * 32)]).join("")}`;
    kids.push(spawn(NODE, ["--hub", readFileSync(join(app.hub, "nodes.addr"), "utf8").trim(), "--node", id, "--key", `${"k".repeat(24)}${id.slice(-16)}`, "--join", token, "--machine", "cx32", "--os", "Ubuntu 24.04"], { stdio: ["pipe", "ignore", "ignore"] }));
    for (let n = 0; !hubRows(app.hub, "node").some((x) => x.agent_managed?.label === label); n++) {
      assert.ok(n < 100, `${label} never joined`);
      await wait(200);
    }
  }
  return hubRows(app.hub, "node").find((n) => n.agent_managed?.label === "web-prod-1").agent_managed.integration_id ?? "hetzner-cloud";
}

/** A folder to keep a picture of each of those states in, for the visual audit (left out: none is taken). */
const SHOTS = process.env.SETTINGS_LINELESS_SHOTS;

test("the states a page draws only sometimes, on the desktop (1440x900), a tablet (834x1194) and the phone (390x844), Ink and Paper: no line and no box in any, and on the phone one surface deep, on one pair of edges", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, plugins: true, signal: t.signal });
  const kids = [];
  const files = mkdtempSync(join(tmpdir(), "pill-lineless-"));
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
    const project = app.world.projects[0];
    // GitHub connected: Link has no triggers, so this is the page whose Triggers are swept.
    cmd(app.hub, "integration.connect", { integration_id: "github" });
    cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Work" });
    cmd(app.hub, "integration.connect", { integration_id: "stripe-link" });
    for (const name of ["Personal", "Business"]) cmd(app.hub, "integration.profile_add", { integration_id: "stripe-link", name, capability_tier: "standard", provider: "payments" });
    const profile = (name) => hubRows(app.hub, "integration_profile").find((p) => p.integration_id === "stripe-link" && p.name === name)?.id;
    const [personal, business] = [profile("Personal"), profile("Business")];
    assert.ok(personal && business, J({ personal, business }));
    for (const place of [{ kind: "project", project }, { kind: "home" }]) cmd(app.hub, "integration.set_access", { place, integration_id: "stripe-link", all_profiles: true, max_capability_tier: "standard", profiles: [] });
    const card = (id, last4, is_default) => ({ id, kind: "card", brand: "visa", last4, exp_month: 4, exp_year: 2029, is_default });
    const account = (profile_id, name) => ({ profile_id, slug: name.toLowerCase(), name, account_label: "sam@northfield.example", auth_state: "ok", provider: "payments", status: "ok", wallet_url: "https://app.link.com", payment_methods: [card(`${name}-1`, "4242", true), card(`${name}-2`, "1881", false)] });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WALLET({ profiles: [account(personal, "Personal"), account(business, "Business")] }) });
    const managed = await attachServers(app, kids);

    // Two files Memory's upload can't read (nothing is sent), so there is a file after a file: the first wrong twice.
    const refused = ["one", "two"].map((n) => join(files, `${n}.session.jsonl`));
    refused.forEach((f, i) => writeFileSync(f, `{"pill_session": 1, "id": "lineless"}\n{"from": "robot", "text": "Hello"}\n${i ? "" : "Hello\n"}`));
    const pickRefused = async () => {
      await app.until(`!!document.querySelector('.mmy input[data-pick=files]')`, 15_000);
      const { result } = await app.send("Runtime.evaluate", { expression: `document.querySelector('.mmy input[data-pick=files]')` });
      await app.send("DOM.setFileInputFiles", { files: refused, objectId: result.objectId });
    };
    // A program that says nothing of itself: the hub finds it and can run it, then fails it, one check after another.
    const plugin = join(files, "says-nothing");
    writeFileSync(plugin, "#!/bin/sh\nexit 0\n", { mode: 0o755 });
    const validate = async () => {
      const field = `[...document.querySelectorAll('.us-page form.apf .stfr')].find((r) => r.querySelector('.kl')?.textContent.trim() === 'Folder or program')?.querySelector('input')`;
      const press = `[...document.querySelectorAll('.us-page form.apf button')].find((b) => b.textContent.trim() === 'Validate')`;
      await app.until(`!!${field}`, 15_000);
      await app.run(`(() => { const i = ${field}; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(plugin)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      await app.until(`${press}?.disabled === false`, 15_000);
      await app.run(`(${press}.click(), true)`);
    };
    // One choice of this device's own, so no preset is what it has: Custom.
    const device = await app.run(`__pill.the().status.device`);
    const own = await app.run(`__pill.the().send("member.set_notification_prefs", ${J({ device_overrides: { [device]: { categories: { thread_done: false } } } })}).answer.then((a) => ({ ok: a.ok, reason: a.reason }), (e) => ({ ok: false, reason: String(e) }))`);
    assert.ok(own.ok, `a choice of the device's own kept: ${J(own)}`);

    /** Each state: its page, what is put in the page before it opens, what it must draw (and how many) to count, and what
     *  is done on the page to have it drawn. */
    const states = [
      ["Banked resets", "models/claude-code", `${LAYER} && ${FOUR("Claude Max")}`, ".acx-banked > .kv", 4],
      // What's new leads with the release on offer: its facts, its notes and their folded parts.
      ["What's new, a release on offer", "updates/whats-new", `(__pill.fleet.fixture({ state: "available", nodes: 24 }), true)`, ".pfn-g", 2],
      ["Update in progress", "updates", `(__pill.fleet.fixture({ state: "rolling", nodes: 24, progress: true }), true)`, ".upu .upg", 1],
      ["Agent-managed servers", `places/sandboxes/managed/${managed}`, null, ".amn-srv-h", 2],
      // Its five listed triggers, on the connected page alone (Access is drawn only there; the page before connecting lists them too).
      ["GitHub's triggers", "integrations/github", null, ".us-col:has(#int-access) .us-sec[aria-labelledby=int-triggers] .us-rows > li", 5],
      ["Stripe Link", "integrations/stripe-link", null, ".slink-bar, .slink-acct, .slink-pm-r", 1 + 2 + 4],
      ["Places > Connection", "places/connection", null, ".pcn > li", 4],
      ["Memory's refused files", "memory/upload", null, ".mmbad > li", 2, pickRefused],
      ["A plugin's checks", "places/sandboxes/add/attach/folder", null, ".apc > li", 3, validate],
      ["Notifications, a device's Custom", `notifications/devices/${device}`, null, ".nt-custom", 1],
    ];
    const bad = [];
    if (SHOTS) mkdirSync(SHOTS, { recursive: true });
    for (const [w, h] of [
      [1440, 900],
      [834, 1194],
      [390, 844],
    ]) {
      const phone = w < 600;
      if (w < 1440) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      }
      for (const mode of ["ink", "paper"]) {
        for (const [name, path, before, drawn, count, act] of states) {
          const at = `[${name} ${w} ${mode}]`;
          await app.send("Page.navigate", { url: "about:blank" });
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
          await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
          if (before) await app.run(before);
          await app.run(`(location.hash = ${J(`#/settings/${path}`)}, true)`);
          if (act && !(await act().then(() => true, (e) => (bad.push(`${at} ${e.message}`), false)))) continue;
          const found = `[...document.querySelectorAll('.main .us-page :is(${drawn})')].filter((e) => e.getClientRects().length).length`;
          if (!(await app.until(`${found} >= ${count}`, 20_000).then(() => true, () => false))) {
            bad.push(`${at} drew ${await app.run(found)} of ${drawn}, want ${count}, at ${await app.run("location.hash")}`);
            continue;
          }
          // What folds is swept open too.
          await app.run(`(document.querySelectorAll('.us-page details.pfn-g').forEach((d) => d.setAttribute('open', '')), true)`);
          await wait(600);
          const m = await app.run(SWEEP);
          if (!m.roots) bad.push(`${at} no column to sweep`);
          for (const l of m.lines) bad.push(`${at} ${l}`);
          if ((await app.run(`document.documentElement.dataset.uAt`)) !== (phone ? "phone" : "desk")) bad.push(`${at} not the ${phone ? "phone's" : "desktop's"} frame`);
          if (SHOTS) {
            await app.run(`(document.querySelector('.main .us-page :is(${drawn})').scrollIntoView({ block: 'center' }), true)`);
            await wait(200);
            await app.shot(join(SHOTS, `${name.toLowerCase().replace(/[^a-z]+/g, "-")}-${w}-${mode === "ink" ? "dark" : "light"}.png`));
          }
          // The page above is one that is there, by its name: never the page itself again ("Page"), nor a part of the address.
          const above = { "Agent-managed servers": "Cloud sandboxes", "A plugin's checks": "Add cloud sandboxes" }[name];
          if (above) {
            const crumb = await app.run(`document.querySelector('.us-page .u-cr-it[data-parent]>.u-cr-a')?.textContent.trim() ?? null`);
            if (crumb !== above) bad.push(`${at} stands under ${J(crumb)}, want ${J(above)}`);
          }
          // The panels the kit's list reset (.u-page ul) would leave with no inset: a row stands 12 in from both edges,
          // 16 on the phone as every panel's there, and never on the panel's top or foot (a check's row has 8 of its own);
          // the corner is a panel's, and so is the tone, never a control's.
          const panel = { "Memory's refused files": [".mmbad", 12], "A plugin's checks": [".apc", 4] }[name];
          if (panel) {
            const [sel, block] = panel;
            const want = [...(phone ? [16, 16, block, block, "16px"] : [12, 12, block, block, "12px"]), await app.run(TONE("--u-panel"))];
            const got = await app.run(`(() => { const p = document.querySelector('.us-page ${sel}'); const b = p.getBoundingClientRect(); const a = p.firstElementChild.getBoundingClientRect(); const z = p.lastElementChild.getBoundingClientRect(); return [a.left - b.left, b.right - a.right, a.top - b.top, b.bottom - z.bottom, getComputedStyle(p).borderRadius, getComputedStyle(p).backgroundColor]; })()`);
            if (got.some((v, i) => (typeof v === "number" ? Math.abs(v - want[i]) > 0.5 : v !== want[i]))) bad.push(`${at} rows stand ${J(got)} inside ${sel}, want ${J(want)}`);
          }
          if (name === "Memory's refused files") {
            // Several problems under one file are told apart by a bullet each, inside the panel; one alone has none.
            const marks = await app.run(`[...document.querySelectorAll('.us-page .mmbad .mmpr')].map((u) => [u.children.length, getComputedStyle(u).listStyleType, getComputedStyle(u).paddingInlineStart])`);
            if (J(marks) !== J([[2, "disc", "16px"], [1, "none", "0px"]])) bad.push(`${at} the problems are listed ${J(marks)}`);
          }
          if (name === "A plugin's checks") {
            // What failed is said once on the screen, in its own row; the hub's line on the whole is a screen reader's alone.
            const said = await app.run(`(() => { const s = document.querySelector('.us-page .apv .aps'); const b = s.getBoundingClientRect(); return [document.querySelector('.us-page .apc li.bad .apcd').textContent, s.textContent, s.getAttribute('role'), b.width <= 1 && b.height <= 1]; })()`);
            if (J(said) !== J(["The plugin did not answer in JSON", "Describe: the plugin did not answer in JSON", "status", true])) bad.push(`${at} the failed check reads ${J(said)}`);
          }
          if (!phone) continue;
          const s = await app.run(SURFACES);
          if (!s.outer.length) bad.push(`${at} no surface measured`);
          for (const n of s.nested) bad.push(`${at} a surface on a surface: ${n}`);
          for (const o of s.outer) if (Math.abs(o.left - s.outer[0].left) > 0.5 || Math.abs(o.right - s.outer[0].right) > 0.5) bad.push(`${at} ${o.name} off the page's edges: ${J(s.outer)}`);
          if (s.scrollerH === null) bad.push(`${at} no scroller to measure`);
          if (s.hScroll > 1 || s.scrollerH > 1) bad.push(`${at} runs sideways: page ${s.hScroll}, scroller ${s.scrollerH}`);
          if (name !== "Places > Connection") continue;
          // Each way in is a row of the one panel: its words 16 in from the panel's edge, as every row's are.
          const inset = await app.run(`(() => { const p = document.querySelector('.us-page .pcn').getBoundingClientRect(); return [...document.querySelectorAll('.us-page .pcn > li')].map((li) => { const b = li.firstElementChild.getBoundingClientRect(); return [b.left - p.left, p.right - b.right]; }); })()`);
          for (const [l, r] of inset) if (Math.abs(l - 16) > 0.5 || Math.abs(r - 16) > 0.5) bad.push(`${at} a way in stands ${l} and ${r} inside its panel, want 16`);
          // The measure itself, tried: a panel made wider than the phone shows in the page's scroller, never in the document.
          const ways = `document.querySelector('.us-page .pcn').style`;
          await app.run(`(${ways}.setProperty('min-width', '600px', 'important'), true)`);
          const wide = await app.run(SURFACES);
          await app.run(`(${ways}.removeProperty('min-width'), true)`);
          if (!(wide.scrollerH > 1) || wide.hScroll > 1) bad.push(`${at} a 600px panel was not told by the scroller alone: page ${wide.hScroll}, scroller ${wide.scrollerH}`);
        }
      }
    }
    assert.deepEqual(bad, [], bad.join("\n"));
  } finally {
    for (const k of kids) k.kill();
    rmSync(files, { recursive: true, force: true });
    await app.close();
  }
});

test("the Settings inventory on the phone (390x844, Ink and Paper): no line and no box left in any page's column", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
    const ready = `(() => { const r = document.querySelector('.main :is(.us-page :is(.us-col, .u-set-col), .pjp .pjc)'); return !!r && r.getClientRects().length > 0; })()`;
    const bad = [];
    for (const mode of ["ink", "paper"]) {
      for (const path of ["general", "notifications", "models", "models/claude-code", "skills", "integrations", "memory", "vault", "voice", "places", "places/hub", "places/sandboxes", "places/connection", "devices", "updates", "updates/whats-new", `projects/${app.world.projects[0]}`]) {
        const at = `[${path} 390 ${mode}]`;
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/settings/${path}` });
        if (!(await app.until(`document.documentElement.dataset.mode === ${J(mode)} && document.documentElement.dataset.uAt === 'phone' && location.hash === ${J(`#/settings/${path}`)} && ${ready}`, 15_000).then(() => true, () => false))) {
          bad.push(`${at} the page never drew its column`);
          continue;
        }
        await wait(900);
        for (const l of (await app.run(SWEEP)).lines) bad.push(`${at} ${l}`);
      }
    }
    assert.deepEqual(bad, [], bad.join("\n"));
  } finally {
    await app.close();
  }
});

test("Vault: every kind of secret says its Kind on its own page, the list all but a plain Secret's; with no word of password manager sync from the hub, nothing of it; a project's Cards 8 under their name; the pointer's tone", async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "-vault_sync_ui" }, () => openApp({ width: 1440, height: 900, hover: true, signal: t.signal }));
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 30_000);
    const secrets = [
      ["TRAVEL_CARD", "card", "Card", J({ v: 1, kind: "card", cardholder: "Alex Member", number: "4242424242424242", exp_month: 12, exp_year: 2030, cvv: "123" })],
      ["STRIPE_KEY", "api_key", "API key", "sk_test_lineless"],
      ["GITHUB_LOGIN", "password", "Password", J({ v: 1, kind: "password", username: "sam", password: "not-a-real-one", url: "https://github.com" })],
      ["DEPLOY_NOTE", "generic", "Secret", "a plain secret"],
    ];
    for (const [name, kind, , value] of secrets) {
      const a = await app.run(`__pill.the().send("secret.save", ${J({ name, kind, value })}).answer.then((a) => ({ ok: a.ok, reason: a.reason }), (e) => ({ ok: false, reason: String(e) }))`);
      assert.ok(a.ok, `${name} kept: ${J(a)}`);
    }
    // In the head of what is open: under its name beside the table, and on a phone under whose or which it is, or alone.
    const headOf = `document.querySelector('.us-page [data-vault="entry-head"]')`;
    for (const phone of [false, true]) {
      if (phone) await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: false });
      await app.run(`(location.hash = '#/settings/vault', true)`);
      await app.until(`document.documentElement.dataset.uAt === ${J(phone ? "phone" : "desk")} && !!document.querySelector('.us-page [data-secret="DEPLOY_NOTE"]')`, 15_000);
      // By name: the demo's channels keep secrets of their own here. A fact in its column (a phone's line under the name),
      // never a chip: a login says whose it is; on a phone, where no group's column stands over it, a key says its kind.
      const listed = await app.run(`Object.fromEntries(${J(secrets.slice(1).map(([name]) => name))}.map((n) => [n, [...document.querySelectorAll('.us-page [data-secret="' + n + '"] :is(.vt-c-acc, .vi-s > *)')].map((e) => e.textContent.trim()).filter(Boolean)]))`);
      assert.deepEqual(listed, phone ? { STRIPE_KEY: ["API key"], GITHUB_LOGIN: ["sam", "github.com"], DEPLOY_NOTE: ["Secret"] } : { STRIPE_KEY: [], GITHUB_LOGIN: ["sam"], DEPLOY_NOTE: [] }, `the list's facts (phone ${phone})`);
      // This hub says nothing of password manager sync (`feat:vault_sync_ui`): it was told to leave that out.
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.vt-tab .um-int-tab-t')].map((t) => t.textContent)`), ["All", "Passwords", "Keys", "Cards"]);
      assert.equal(await app.run(`document.querySelectorAll('.vt-strip, .vt-c-src').length`), 0, "no source, and nothing that offers one");
      for (const [name, , word] of secrets) {
        await app.run(`(location.hash = ${J(`#/settings/vault/${name}`)}, true)`);
        await app.until(`document.querySelector(${J(phone ? ".us-page #us-t" : ".us-page .vt-head-n")})?.textContent.trim() === ${J(name)} && !!document.querySelector('.us-page [data-vault="facts"] > div')`, 15_000);
        assert.equal(await app.run(`[...${headOf}.querySelectorAll(".vt-head-n, .vt-head-s")].filter((e) => e.getClientRects().length).at(-1)?.textContent.trim()`), word, `${name}'s Kind (phone ${phone})`);
      }
    }

    // The project's page, still a phone-wide window with a mouse: Cards' panel right under its name's own 8.
    await app.run(`(location.hash = ${J(`#/settings/projects/${app.world.projects[0]}`)}, true)`);
    await app.until(`!!document.querySelector('.pjp .vt-pj .vt-set > li') && !!document.querySelector('.pjp .pjs2 > button.pjr')`, 15_000);
    await wait(800);
    const cards = await app.run(`(() => { const h = document.querySelector('.pjp .vt-pj > h2'); return { pad: getComputedStyle(h).paddingBottom, gap: document.querySelector('.pjp .vt-pj > .vt-set').getBoundingClientRect().top - h.getBoundingClientRect().bottom }; })()`);
    assert.deepEqual(cards, { pad: "8px", gap: 0 }, "Cards' name to its panel");

    /** The tone of `of` at rest and with the pointer on `on`, transitions off. */
    await app.run(`(() => { const st = document.createElement('style'); st.textContent = '*, *::before { transition: none !important; }'; document.head.append(st); return true; })()`);
    const tones = async (on, of) => {
      const at = await app.run(`(() => { const e = ${on}; e.scrollIntoView({ block: 'center' }); const b = e.getBoundingClientRect(); return { x: b.left + b.width / 3, y: b.top + b.height / 2 }; })()`);
      const tone = `getComputedStyle(${of}).backgroundColor`;
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });
      await wait(150);
      const rest = await app.run(tone);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
      await wait(150);
      return { rest, over: await app.run(tone), hovered: await app.run(`${on}.matches(':hover')`) };
    };
    const row = `document.querySelector('.pjp .pjs2 > button.pjr:not(:disabled)')`;
    const r = await tones(row, row);
    assert.ok(r.hovered && r.rest !== r.over, `a project's row under the pointer: ${J(r)}`);

    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.run(`(location.hash = '#/settings/general', true)`);
    const long = `document.querySelector('.us-page button.us-row.us-long')`;
    await app.until(`document.documentElement.dataset.uAt === 'desk' && !!${long}`, 15_000);
    await rowsSettled(app);
    const on = await tones(long, `${long}.querySelector('.us-row-e')`);
    assert.ok(on.hovered && on.rest !== on.over, `a long choice under the pointer: ${J(on)}`);
    for (const [set, clear] of [
      [`.disabled = true`, `.disabled = false`],
      [`.setAttribute('aria-disabled', 'true')`, `.removeAttribute('aria-disabled')`],
    ]) {
      await app.run(`(${long}${set}, true)`);
      const off = await tones(long, `${long}.querySelector('.us-row-e')`);
      await app.run(`(${long}${clear}, true)`);
      assert.ok(off.hovered && off.rest === off.over, `one that cannot be pressed (${set}): ${J(off)}`);
    }
  } finally {
    await app.close();
  }
});
