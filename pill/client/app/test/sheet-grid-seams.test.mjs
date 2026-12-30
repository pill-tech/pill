// A spreadsheet's grid as it is drawn, in Chromium and in WebKit (Safari's engine), read from real screenshots of the
// app on a real hub (itm_01MAGGFCAS2CD8W81GS95VKJB1, itm_01MAGNSMXJ8AE0S5ZNSQAWXFN4, itm_01MARZY8E424PRS6WJM9ZA6KB3):
//
//   heads    scrolled down, across and both ways, nothing under the sticky heads ever shows over them or beside them (no
//            strip of cells above A, B, C, none at the far left of 1, 2, 3, no file border or fill handle over a head),
//            and each keeps its own lines on every side; with panes frozen too.
//   rings    what is picked has one ring round all of it, 2px of accent with a 1px white line inside, whole from corner to
//            corner over borders, fills (Office's own blue too), merges, rows a filter hides and frozen panes at rest and
//            scrolled; nothing round a cell inside it but the active one's; the file's own borders round it in sight; the
//            white line whole past the active cell too, right to left and at 90% and 125%; white under a Copy's dashes
//            alone, and 1px inside them on a strong fill, picked still or not; in High Contrast the text's own colour on every side. A
//            noted cell's ring stands inside its borders, thin or medium; an open one keeps its frame; a note's marker
//            stands 1px or more inside the ring, with borders or without; a range is tinted on a filled cell as on a plain.
//   handle   whole in a frozen cell, its list button free; by touch a noted cell's marker answers all over its face, the
//            handle past the cell's foot and end, and the cell below on the rest of its height.
//   edges    the first row's and first column's own borders are in sight beside the heads.
//   notes    a noted cell's Notes are up and drawn, their rise over: a phone's in Dark and in Light.
//   thumb    the paper's scrollbar is drawn in the paper's ink in Dark and in Light, white paper and Dim.
//
// Desktop 1440x900 (at 1x and 2x, and at 125%), iPad 834x1194 (a finger, 2x) and phone 390x844 (a finger, 3x).
//
//   PLAYWRIGHT_DIR=<folder with node_modules/playwright> node --test test/sheet-grid-seams.test.mjs
//     PILL_SHOTS=<folder>    a picture of each state, Dark and Light, and of the heads' corner close up
//     GRID_DIST=<folder>     another build of the app than dist/
//     GRID_ENGINES, GRID_VIEWS   some of chromium,webkit and desktop,desktop1x,tablet,phone
//
// Needs a built app and the hub and stand-in node in pill/target/release, and Playwright's browsers (as
// test/webkit-qa/boat.sh installs them); skipped without PLAYWRIGHT_DIR.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { cmd, hubRead, registerKept, seedDeliverables } from "./deliverables-seed.mjs";
import { apart, pngPixels } from "./docs-paper-selection-probe.mjs";
import { zipEntries, zipOf } from "./zip.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const PW_DIR = process.env.PLAYWRIGHT_DIR;
const SHOTS = process.env.PILL_SHOTS ? resolve(process.env.PILL_SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const among = (env, all) => all.filter((x) => !process.env[env] || process.env[env].split(",").includes(x.id ?? x));

const IPAD_UA = "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const IPHONE_UA = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const VIEWS = among("GRID_VIEWS", [
  { id: "desktop", width: 1440, height: 900, coarse: false, dsf: 2 },
  { id: "desktop1x", width: 1440, height: 900, coarse: false, dsf: 1 },
  { id: "tablet", width: 834, height: 1194, coarse: true, dsf: 2, ua: IPAD_UA },
  { id: "phone", width: 390, height: 844, coarse: true, dsf: 3, ua: IPHONE_UA },
]);
const ENGINES = among("GRID_ENGINES", ["chromium", "webkit"]);

const SEAM = [0xd6, 0xd6, 0xcf]; // a head's lines
const ACCENT = [0x3a, 0x6d, 0xb8]; // a picked cell's ring
const INK = [0x12, 0x13, 0x11]; // a noted cell's ring
const RULED = "44546A"; // the workbook's own borders: neither ring's colour
const RULE = [0x44, 0x54, 0x6a];
const FILL = "E3F1E4";
const STRONG = "4472C4"; // Office's own blue: the accent on it is 1.08:1
const WHITE = [0xff, 0xff, 0xff];

// ------------------------------------------------------------------------------------------------------ the workbooks

const REGIONS = ["Gulf", "Levant", "Maghreb", "Europe", "Egypt", "Jordan", "Iraq", "Yemen"];
/** 60 rows by 16 columns of figures under a header, dressed by `ops`, written by the app's own engine. */
async function book(name, style) {
  const office = join(APP, "src/deliverables/office/wasm");
  const glue = await import(pathToFileURL(join(office, "pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(join(office, "pill_office_wasm_bg.wasm")) });
  const sheet = { name };
  const ops = [{ op: "xlsx_rename_sheet", sheet: { index: 0 }, new_name: name }];
  for (let r = 0; r < 60; r++)
    for (let c = 0; c < 16; c++) {
      const v = r === 0 ? (c === 0 ? "Region" : `Week ${c}`) : c === 0 ? REGIONS[r % REGIONS.length] : 8000 + ((r * 37 + c * 101) % 900);
      ops.push({ op: "xlsx_set_cell_value", sheet, cell: `${String.fromCharCode(65 + c)}${r + 1}`, value: typeof v === "number" ? { type: "number", value: v } : { type: "text", value: v } });
    }
  ops.push(...style(sheet));
  let bytes = glue.create_blank("xlsx");
  for (let i = 0; i < ops.length; i += 1000) bytes = glue.apply_operations(bytes, J(ops.slice(i, i + 1000)));
  return Buffer.from(bytes);
}
const look = (sheet, range, style) => ({ op: "xlsx_set_cell_style", sheet, range, style });
/** Thin borders round every cell, a filled header, a block of medium ones (D6:F8) and a filled block (F10:H13). */
const bordered = (sheet) => [
  look(sheet, "A1:P60", { border: { style: "thin", color: RULED } }),
  look(sheet, "A1:P1", { bold: true, fill_color: "E8EEF7" }),
  look(sheet, "D6:F8", { border: { style: "medium", color: RULED } }),
  look(sheet, "F10:H13", { fill_color: FILL }),
  look(sheet, "B16:D19", { fill_color: STRONG }),
  // A word among the medium-bordered figures: its marker rides the other corner.
  { op: "xlsx_set_cell_value", sheet, cell: "F8", value: { type: "text", value: "Review" } },
];
/** The same workbook with `xml` in its sheet, after its cells. */
const withXml = (bytes, xml) =>
  zipOf(zipEntries(bytes).map((e) => (e.name === "xl/worksheets/sheet1.xml" ? { name: e.name, data: Buffer.from(e.data.toString("utf8").replace("<pageMargins", `${xml}<pageMargins`), "utf8") } : e)));
/** With a filter over its table, so its column heads carry filter buttons. */
const filtered = (bytes) => withXml(bytes, '<autoFilter ref="A1:P60"/>');

// ------------------------------------------------------------------------------------------------------------ the demo

const live = { dir: "", demo: null, base: "", files: {}, project: "", pw: null };
const signal = (sig) => {
  try {
    process.kill(-live.demo.pid, sig);
    return true;
  } catch {
    return false;
  }
};

async function startDemo() {
  live.dir = mkdtempSync(join(tmpdir(), "pill-grid-seams-"));
  const args = [join(APP, "demo/run.mjs"), "--port", "0", "--dir", live.dir, "--threads", "0", "--realistic", ...(process.env.GRID_DIST ? ["--dist", resolve(process.env.GRID_DIST)] : [])];
  // A group of its own, with the hub and the node it starts: all of it goes at the end.
  live.demo = spawn(process.execPath, args, { stdio: ["ignore", "pipe", "pipe"], detached: true });
  let log = "";
  live.demo.stderr.on("data", (d) => (log += d));
  live.base = await new Promise((res, rej) => {
    const late = setTimeout(() => rej(new Error(`the demo did not start in 300s: ${log.slice(-2000)}`)), 300_000);
    live.demo.stdout.on("data", (d) => {
      log += d;
      const at = /app: (http:\/\/127\.0\.0\.1:\d+)/.exec(log)?.[1];
      if (at) clearTimeout(late), res(at);
    });
    live.demo.on("exit", (c) => (clearTimeout(late), rej(new Error(`the demo stopped (${c}): ${log.slice(-2000)}`))));
  });
  const hub = join(live.dir, "hub");
  const { project, thread } = seedDeliverables(hub, { plain: true });
  live.project = project;
  const mime = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
  const keep = (id, name, bytes, notes = []) => {
    const deliverable = registerKept(hub, { project, thread, name, mime, bytes });
    live.files[id] = deliverable;
    const d = hubRead(hub, "deliverables.get", { deliverable });
    const revision = d.head?.id ?? d.deliverable?.head_revision;
    for (const range of notes) cmd(hub, "deliverable.note_add", { deliverable, revision, selector: { kind: "cells", sheet_name: "Regions", range }, body: `Check ${range} against the October actuals.`, send: true }, thread);
  };
  // Notes on a figure and a word without borders; on a thin-bordered figure and word, and a medium-bordered figure and word.
  keep("plain", "Weekly figures.xlsx", await book("Regions", () => []), ["C4", "A5"]);
  // B10:C11 and C14:C16 merged among plain cells, B20:D23 filled, two rows and two columns frozen.
  const merges = (s) => [...["B10:C11", "C14:C16"].map((range) => ({ op: "xlsx_merge_cells", sheet: s, range })), look(s, "B20:D23", { fill_color: STRONG }), look(s, "B2:C2", { border: { style: "medium", color: RULED } })];
  keep("merged", "Weekly groups.xlsx", await book("Regions", merges));
  keep("held", "Weekly groups, frozen.xlsx", await book("Regions", (s) => [...merges(s), { op: "xlsx_set_freeze_panes", sheet: s, rows: 2, cols: 2 }]));
  // One row and one column frozen, no border; and a frozen header row with thin borders over a plain sheet.
  keep("corner", "Weekly groups, first row and column.xlsx", await book("Regions", (s) => [look(s, "B20:D23", { fill_color: STRONG }), { op: "xlsx_set_freeze_panes", sheet: s, rows: 1, cols: 1 }]));
  keep("headed", "Weekly groups, header.xlsx", await book("Regions", (s) => [look(s, "A1:P1", { border: { style: "thin", color: RULED } }), { op: "xlsx_set_freeze_panes", sheet: s, rows: 1, cols: 0 }]));
  // A line under the first row, frozen; and one down the first column, frozen, a merge lying over its edge (A4:B6).
  const edge = (s, range, side, style = "thin") => look(s, range, { border: { [side]: true, style, color: RULED } });
  keep("underlined", "Weekly groups, underlined header.xlsx", await book("Regions", (s) => [edge(s, "A1:G1", "bottom"), { op: "xlsx_set_freeze_panes", sheet: s, rows: 1, cols: 0 }]));
  keep("ruled", "Weekly groups, ruled names.xlsx", await book("Regions", (s) => [edge(s, "A8:A14", "right"), { op: "xlsx_merge_cells", sheet: s, range: "A4:B6" }, { op: "xlsx_set_freeze_panes", sheet: s, rows: 0, cols: 1 }]));
  keep("titled", "Weekly groups, two header rows.xlsx", await book("Regions", (s) => [{ op: "xlsx_merge_cells", sheet: s, range: "B2:C4" }, { op: "xlsx_set_freeze_panes", sheet: s, rows: 2, cols: 0 }]));
  // A list in each of the first cells, under a frozen row, a frozen column, and two of each.
  const choices = async (rows, cols) => withXml(await book("Regions", (s) => [{ op: "xlsx_set_freeze_panes", sheet: s, rows, cols }]), '<dataValidations count="1"><dataValidation type="list" allowBlank="1" sqref="A1:D8"><formula1>"Open,Held,Closed"</formula1></dataValidation></dataValidations>');
  keep("choice-row", "Weekly choices, first row.xlsx", await choices(1, 0));
  keep("choice-column", "Weekly choices, first column.xlsx", await choices(0, 1));
  keep("choice-both", "Weekly choices, two of each.xlsx", await choices(2, 2));
  // A number at the end of a cell in the frozen row, and of one in the frozen column.
  const year = (s, cell) => ({ op: "xlsx_set_cell_value", sheet: s, cell, value: { type: "number", value: 1052 } });
  keep("years", "Weekly figures by year.xlsx", await book("Regions", (s) => [year(s, "B1"), year(s, "A5"), { op: "xlsx_set_freeze_panes", sheet: s, rows: 1, cols: 1 }]));
  // Notes on words, numbers and cells with a list, in a plain sheet and with the first row and column frozen; no two side by
  // side in the panes, where a marker's area reaches 5px into the cell beside it.
  const noted = async (panes) =>
    withXml(await book("Regions", (s) => [...["F1", "A7"].map((cell) => year(s, cell)), { op: "xlsx_set_cell_value", sheet: s, cell: "C6", value: { type: "text", value: "Review" } }, { op: "xlsx_set_cell_value", sheet: s, cell: "B6", value: { type: "text", value: "Open" } }, ...(panes ? [{ op: "xlsx_set_freeze_panes", sheet: s, rows: 1, cols: 1 }] : [])]),
      '<dataValidations count="1"><dataValidation type="list" allowBlank="1" sqref="B6 C8 D1 A10"><formula1>"Open,Held,Closed"</formula1></dataValidation></dataValidations>');
  const told = ["A1", "B1", "D1", "F1", "A5", "A7", "A10", "C4", "C6", "B6", "C8"];
  keep("noted", "Weekly notes.xlsx", await noted(false), told);
  keep("noted-held", "Weekly notes, frozen.xlsx", await noted(true), told);
  keep("bordered", "Weekly regions.xlsx", filtered(await book("Regions", bordered)), ["C4", "A5", "E7", "F8"]);
  keep("frozen", "Weekly regions, frozen.xlsx", await book("Regions", (s) => [...bordered(s), { op: "xlsx_set_freeze_panes", sheet: s, rows: 1, cols: 1 }]));
}

async function stopDemo() {
  if (live.demo?.pid) {
    signal("SIGTERM");
    for (let i = 0; i < 50 && signal(0); i++) await sleep(100);
    signal("SIGKILL");
  }
  if (live.dir) rmSync(live.dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}

// ------------------------------------------------------------------------------------------------------------ the page

const SEC = "section.dlv:not([data-placement=inline])";
const WRAP = `document.querySelector(${J(`${SEC} .dlv-grid-wrap`)})`;
const TD = (rc) => `${WRAP}.querySelector('td[data-cell="${rc}"]')`;
const STILL = `(async () => { let last = '', same = 0; for (let n = 0; n < 240 && same < 3; n++) { await new Promise(requestAnimationFrame); const now = document.getElementsByTagName('*').length + ''; same = now === last ? same + 1 : 0; last = now; } return true; })()`;

async function openPage(browser, view, scheme) {
  const ctx = await browser.newContext({ viewport: { width: view.width, height: view.height }, deviceScaleFactor: view.dsf, hasTouch: view.coarse, isMobile: view.coarse, ...(view.ua ? { userAgent: view.ua } : {}), colorScheme: scheme });
  // The app's own handle for tests (`__pill`), there only when asked for before it starts.
  await ctx.addInitScript("globalThis.__PILL_TEST__ = true");
  const page = await ctx.newPage();
  const errors = [];
  // WebKit's ResizeObserver loop notice is no error: the late callbacks run on the next frame (sheet-select-fill-e2e.mjs).
  page.on("pageerror", (e) => /ResizeObserver loop completed with undelivered notifications/.test(e?.message ?? e) || errors.push(String(e?.message ?? e).slice(0, 300)));
  const run = (expr) => page.evaluate(expr);
  const until = async (expr, ms = 30_000) => {
    for (const end = Date.now() + ms; ; await sleep(80)) {
      const v = await page.evaluate(expr).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expr.slice(0, 200)}`);
    }
  };
  const p = { ctx, page, run, until, errors, view };
  p.open = async (id) => {
    await page.goto(`${live.base}/?mode=${scheme === "light" ? "paper" : "ink"}`, { timeout: 120_000 });
    await until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 60_000);
    await run(`(__pill.go({ project: ${J(live.project)}, screen: { kind: "deliverable", id: ${J(live.files[id])} } }), true)`);
    await until(`!!document.querySelector(${J(`${SEC} .dlv-grid tr[data-r="3"]>td`)})`, 90_000);
    await until(`(() => { const b = document.querySelector(${J(`${SEC} .dlv-formula input.dlv-input`)}); return !!b && !b.readOnly; })()`, 45_000);
    if (["frozen", "held", "corner", "headed", "underlined", "ruled", "titled", "choice-row", "choice-column", "choice-both", "years", "noted-held"].includes(id)) await until(`[...${WRAP}.querySelectorAll('style')].some((s) => /position:sticky;(?:top|left):/.test(s.textContent))`);
    await run(STILL);
    await sleep(500);
  };
  return p;
}

const settle = (p) => p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(d, 40))))`);
const scrollTo = async (p, x, y) => {
  await p.run(`(${WRAP}.scrollTo({ left: ${x}, top: ${y}, behavior: 'instant' }), true)`);
  await settle(p);
};
/** The scroller's own box and where its heads end; with panes frozen, where those do. */
const FRAME = `(() => {
  const w = ${WRAP}, r = w.getBoundingClientRect(), b = (e) => e.getBoundingClientRect();
  const c = b(w.querySelector('.dlv-corner')), x = r.left + w.clientLeft, y = r.top + w.clientTop;
  const pane = [...w.querySelectorAll('style')].some((s) => s.textContent.includes('position:sticky;top:')) ? b(w.querySelector('td[data-cell="0:0"]')) : null;
  return { x, y, right: Math.min(x + w.clientWidth, innerWidth), bottom: Math.min(y + w.clientHeight, innerHeight), headRight: c.right, headBottom: c.bottom, paneRight: pane?.right ?? c.right, paneBottom: pane?.bottom ?? c.bottom };
})()`;
/** The scroller's picture, read by the page's own px; its first pixel is the scroller's own first one. */
async function picture(p, f) {
  const clip = { x: Math.floor(f.x + 0.01), y: Math.floor(f.y + 0.01) };
  Object.assign(clip, { width: Math.floor(f.right) - clip.x, height: Math.floor(f.bottom) - clip.y });
  const img = pngPixels(await p.page.screenshot({ clip }));
  const k = img.w / clip.width;
  return { ...img, k, px: (x, y) => [Math.round((x - clip.x) * k), Math.round((y - clip.y) * k)] };
}
const hex = (c) => c.map((v) => v.toString(16).padStart(2, "0")).join("");

/**
 * The heads (and the frozen panes) with the grid scrolled under them, held to themselves at another scroll: down, their
 * whole width; across, their whole height. A cell, a border or a handle that shows over or beside them is a difference.
 */
async function headsHold(p, at, moves = {}) {
  // A scrollbar drawn over the page (a finger's) crosses the heads' ends as it moves: out of these pictures, never a
  // mouse's, which has room of its own.
  await p.run(`(() => { const w = ${WRAP}; if (w.offsetWidth === w.clientWidth) w.style.scrollbarWidth = 'none'; return true; })()`);
  await scrollTo(p, 3, 3);
  const f = await p.run(FRAME);
  const still = await picture(p, f);
  const bad = [];
  // Up to the line the last pane's cells end on, which is the next cells' to draw.
  const [right, bottom] = still.px(f.paneRight - (f.paneRight > f.headRight ? 1.5 : 0), f.paneBottom - (f.paneBottom > f.headBottom ? 1.5 : 0));
  for (const [way, by] of [["down", moves.down ?? [7, 12.5, 24, 37, 53.5, 100.5, 311]], ["across", moves.across ?? [7, 13, 40.5, 72, 73, 74, 190]]])
    for (const n of by) {
      await scrollTo(p, way === "down" ? 3 : n, way === "down" ? n : 3);
      const now = await picture(p, f);
      let off = 0, first = null;
      const [w, h] = way === "down" ? [still.w, bottom] : [right, still.h];
      for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) if (apart(now.rgb(x, y), still.rgb(x, y)) > 12 && ++off === 1) first = `${x},${y} ${hex(still.rgb(x, y))}>${hex(now.rgb(x, y))}`;
      if (off) bad.push(`${way} ${n}: ${off}px, first ${first}`);
    }
  await p.run(`(${WRAP}.style.removeProperty('scrollbar-width'), true)`);
  assert.deepEqual(bad, [], `${at}: something shows over the heads as the grid scrolls (picture px)`);
}

/** Scrolled both ways, each head has its line on every side: the scroller's very first pixel, and where the cells begin. */
async function headLines(p, at) {
  await scrollTo(p, 31, 47);
  const f = await p.run(FRAME);
  const img = await picture(p, f);
  const spots = await p.run(`(() => { const w = ${WRAP}, b = (e) => e.getBoundingClientRect(), c = b(w.querySelector('.dlv-corner'));
    const cols = [...w.querySelectorAll('thead th[data-col]')].map(b).filter((r) => r.left > c.right + 2 && r.right < ${f.right} - 2), rows = [...w.querySelectorAll('tbody th')].map(b).filter((r) => r.top > c.bottom + 2 && r.bottom < ${f.bottom} - 2);
    return { x: [(c.left + c.right) / 2, ...cols.slice(0, 3).map((r) => r.left + 3)], y: [(c.top + c.bottom) / 2, ...rows.slice(0, 3).map((r) => r.top + 3)] }; })()`);
  assert.ok(spots.x.length >= 2 && spots.y.length >= 3, `${at}: heads in view: ${J(spots)}`);
  const is = (x, y) => apart(img.rgb(x, y), SEAM) <= 6;
  const [headX, headY] = img.px(f.headRight, f.headBottom);
  // Whole px at the scroller's edge (a zoomed line is cut down to whole device pixels, never up).
  const whole = Math.abs(f.x - Math.round(f.x)) < 0.02 && Math.abs(f.y - Math.round(f.y)) < 0.02;
  const strip = (n, of) => Array.from({ length: n }, (_, i) => hex(of(i))).join(" ");
  const bad = [];
  for (const x of spots.x) {
    const [i] = img.px(x, f.y);
    if (whole && !is(i, 0)) bad.push(`top at x ${x}: ${strip(4, (j) => img.rgb(i, j))}`);
    if (!is(i, headY - 1) && !is(i, headY - 2)) bad.push(`bottom at x ${x}: ${strip(6, (j) => img.rgb(i, headY - 4 + j))}`);
  }
  for (const y of spots.y) {
    const [, j] = img.px(f.x, y);
    if (whole && !is(0, j)) bad.push(`left at y ${y}: ${strip(4, (i) => img.rgb(i, j))}`);
    if (!is(headX - 1, j) && !is(headX - 2, j)) bad.push(`right at y ${y}: ${strip(6, (i) => img.rgb(headX - 4 + i, j))}`);
  }
  assert.deepEqual(bad, [], `${at}: each head's own lines (#d6d6cf)`);
}

const cellBox = (p, rc) => p.run(`(() => { const e = ${TD(rc)}, b = e.getBoundingClientRect(), c = getComputedStyle(e); return { x: b.left, y: b.top, right: b.right, bottom: b.bottom, w: b.width, h: b.height, offset: parseFloat(c.outlineOffset), width: parseFloat(c.outlineWidth), colour: c.outlineColor, bg: c.backgroundColor, borders: (e.getAttribute('style') ?? '').includes('--cb-') }; })()`);
async function press(p, rc, shift = false) {
  await p.run(`(${TD(rc)}.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }), true)`);
  await settle(p);
  const b = await cellBox(p, rc);
  if (shift) await p.page.keyboard.down("Shift");
  await p.page.mouse.click(b.x + b.w * 0.55, b.y + b.h / 2);
  if (shift) await p.page.keyboard.up("Shift");
  await p.until(`${TD(rc)}.getAttribute('aria-selected') === 'true'`, 8000);
  await p.page.mouse.move(2, 2);
  await settle(p);
}
/** Device pixels of `ink` met in the first 4px in from each side of a cell, half way along it. */
async function ringSides(p, rc, ink) {
  const b = await cellBox(p, rc);
  const clip = { x: Math.floor(b.x) - 4, y: Math.floor(b.y) - 4, width: Math.ceil(b.w) + 8, height: Math.ceil(b.h) + 8 };
  const img = pngPixels(await p.page.screenshot({ clip }));
  const k = img.w / clip.width;
  const [l, t, r, d] = [b.x - clip.x, b.y - clip.y, b.right - clip.x, b.bottom - clip.y].map((v) => Math.round(v * k));
  const [cx, cy, deep] = [Math.round((l + r) / 2), Math.round((t + d) / 2), Math.round(4 * k)];
  const n = (of) => Array.from({ length: deep }, (_, i) => of(i)).filter((c) => apart(c, ink) <= 16).length;
  return { k, left: n((i) => img.rgb(l + i, cy)), right: n((i) => img.rgb(r - 1 - i, cy)), top: n((i) => img.rgb(cx, t + i)), bottom: n((i) => img.rgb(cx, d - 1 - i)) };
}
/** The whole of a ring `px` wide in sight on every side: a picked cell's 1px, a noted one's 2px. */
const allSides = (s, px, at) => {
  for (const side of ["left", "right", "top", "bottom"]) assert.ok(s[side] >= s.k * px * 0.99, `${at}: the ring's ${side}, all ${px}px of it in sight: ${J(s)}`);
};
/**
 * The ring round the cells from `a` to `b` (each its first cell, a merge's too), read along each side from corner to corner:
 * its accent and the white line inside it, a pixel missing by name. A side lies on the gridline, or wholly inside it where
 * the file has a border or the heads stand (`data-ring`), or 1px further in: 2px either way. The fill handle's corner is left
 * out; both run on whole where the active cell's own ring meets them.
 */
async function wholeRing(p, a, b, at, sides = ["top", "right", "bottom", "left"]) {
  const { A, B, port, rings, rtl } = await p.run(`(() => { const box = (e) => { const b = e.getBoundingClientRect(); return { l: b.left, t: b.top, r: b.right, b: b.bottom }; }; const w = ${WRAP}, W = box(w); return { A: box(${TD(a)}), B: box(${TD(b)}), port: { ...W, r: W.l + w.clientWidth, b: W.t + w.clientHeight }, rings: [${TD(a)}, ${TD(b)}].map((e) => e.querySelector('.dlv-sel')?.dataset.ring ?? ''), rtl: getComputedStyle(w).direction === 'rtl' }; })()`);
  const f = await p.run(FRAME);
  const img = await picture(p, f);
  // Right to left the range starts at its right, and ends, with the fill handle, at its left.
  const [west, east] = rtl ? [B, A] : [A, B], start = rtl ? "right" : "left";
  const inside = (side, how = "i") => rings[side === "top" || side === start ? 0 : 1].split(" ").includes(`${how}${rtl && side !== "top" && side !== "bottom" ? (side === "left" ? "r" : "l") : side[0]}`);
  // A cell's box ends past the line it draws at its right and its foot: the line's inner side.
  const edge = { top: A.t, left: west.l, right: east.r - 1, bottom: B.b - 1 };
  const bad = [];
  // The picture's pixel a page px falls in (`picture`'s own clip).
  const [x0, y0] = [Math.floor(f.x + 0.01), Math.floor(f.y + 0.01)];
  const at1 = (x, y) => img.rgb(Math.floor((x - x0) * img.k + 1e-6), Math.floor((y - y0) * img.k + 1e-6));
  for (const side of sides) {
    const down = side === "left" || side === "right", sign = side === "top" || side === "left" ? 1 : -1;
    const seen = down ? edge[side] > port.l && edge[side] < port.r - 4 : edge[side] > port.t && edge[side] < port.b - 4;
    if (!seen) continue;
    const [from, to] = down ? [A.t + 4, Math.min(B.b - 12, port.b - 4)] : [Math.max(west.l + (rtl ? 12 : 4), port.l + 4), Math.min(east.r - (rtl ? 4 : 12), port.r - 4)];
    assert.ok(to > from, `${at}: some of the ring's ${side} to read: ${from} to ${to}`);
    const off = inside(side, "m") ? 1 : inside(side) ? 0 : -1;
    for (const [what, ink, depths] of [["accent", ACCENT, [off + 0.5, off + 1.5]], ["white", WHITE, [off + 2.5]]])
      for (const d of depths) {
        const gone = [];
        // Counted, never added up: thirds of a px (a phone's) fall short of `to`, and one more is read.
        for (let i = 0, n = Math.ceil((to - from) * img.k - 1e-6); i < n; i++) {
          const v = from + i / img.k;
          const c = down ? at1(edge[side] + sign * d, v) : at1(v, edge[side] + sign * d);
          if (apart(c, ink) > 16) gone.push(`${Math.round(v)}:${hex(c)}`);
        }
        if (gone.length) bad.push(`${side} ${what} ${d}px in: ${gone.length} missing, ${gone.slice(0, 4).join(" ")}`);
      }
  }
  assert.deepEqual(bad, [], `${at}: one ring from ${a} to ${b} (${rings.join(" | ")})`);
}
/**
 * The white line of the ring round a range, told by its order alone, so at any zoom and right to left: along each side in
 * sight, clear of the corners (the fill handle's), in from outside: accent, then white, wherever the active cell's own line
 * meets it. Cells on a strong fill, whose ground is far from white. `slack`: how many page px of a side may go without.
 */
async function whiteLine(p, a, b, at, z = 1, slack = 0) {
  const r = await p.run(`(() => { const [A, B] = [${TD(a)}, ${TD(b)}].map((e) => e.getBoundingClientRect()); return { l: Math.min(A.left, B.left), r: Math.max(A.right, B.right), t: A.top, b: B.bottom }; })()`);
  const f = await p.run(FRAME);
  // Between the heads and the scroller's far side: right to left, the row heads stand at the right.
  const [west, east] = await p.run(`(() => { const c = ${WRAP}.querySelector('.dlv-corner').getBoundingClientRect(); return c.left > ${(f.x + f.right) / 2} ? [${f.x}, c.left] : [c.right, ${f.right}]; })()`);
  const img = await picture(p, f);
  const bad = [];
  let read = 0;
  for (const [side, edge, from, to, sign] of [["top", r.t, r.l, r.r, 1], ["bottom", r.b, r.l, r.r, -1], ["left", r.l, r.t, r.b, 1], ["right", r.r, r.t, r.b, -1]]) {
    const down = side === "left" || side === "right";
    const [low, high] = down ? [west, east] : [f.headBottom, f.bottom];
    if (edge < low + 6 || edge > high - 6) continue;
    const gone = [];
    for (let v = Math.max(from + 14 * z, (down ? f.headBottom : west) + 2); v < Math.min(to - 14 * z, (down ? f.bottom : east) - 2); v += 1 / img.k, read++) {
      const strip = Array.from({ length: Math.round(10 * z * img.k) }, (_, i) => { const d = edge + sign * (i / img.k - 4 * z); return img.rgb(...(down ? img.px(d, v) : img.px(v, d))); });
      let i = strip.findIndex((c) => apart(c, ACCENT) <= 24);
      while (i >= 0 && i < strip.length && apart(strip[i], ACCENT) <= 24) i++;
      // The first pixel past the accent, or the next where a zoom has the two share one.
      if (i < 0 || ![strip[i], strip[i + 1]].some((c) => c && apart(c, WHITE) <= (z === 1 ? 16 : 70))) gone.push(`${Math.round(v)}:${strip.map(hex).join(" ")}`);
    }
    if (gone.length > slack * img.k) bad.push(`${side}: ${gone.length} missing, ${gone.slice(0, 2).join(" | ")}`);
  }
  assert.ok(read > 60, `${at}: the ring from ${a} to ${b} in sight (${read})`);
  assert.deepEqual(bad, [], `${at}: the white line inside the ring from ${a} to ${b}`);
}
/** How much of a dashed line is its two colours alone, and its gaps the least: at 1x, and there alone, a dash's ends are a blend of both. */
const dashed = (p) => (p.view.dsf > 1 ? { all: 0.9, gaps: 0.2 } : { all: 0.8, gaps: 0.15 });
/**
 * The mark of a Cut or Copy along each side of the cells from `a` to `b` in sight, read across it: how much of its 2px is
 * accent and how much white, and whether the px inside them is white all along. Clear of the corners, and of a fill handle there.
 */
async function dashes(p, a, b) {
  const r = await p.run(`(() => { const [A, B] = [${TD(a)}, ${TD(b)}].map((e) => e.getBoundingClientRect()); return { l: Math.min(A.left, B.left), r: Math.max(A.right, B.right) - 1, t: A.top, b: B.bottom - 1 }; })()`);
  const f = await p.run(FRAME), img = await picture(p, f), out = {};
  // Between the row heads and the scroller's far side: right to left, those stand at the right.
  const [west, east] = f.headRight > (f.x + f.right) / 2 ? [f.x, await p.run(`${WRAP}.querySelector('.dlv-corner').getBoundingClientRect().left`)] : [f.headRight, f.right];
  for (const [side, edge, lo, hi, sign] of [["top", r.t, r.l, r.r, 1], ["bottom", r.b, r.l, r.r, -1], ["left", r.l, r.t, r.b, 1], ["right", r.r, r.t, r.b, -1]]) {
    const down = side === "left" || side === "right", [from, to] = down ? [Math.max(lo, f.headBottom), Math.min(hi, f.bottom)] : [Math.max(lo, west), Math.min(hi, east)];
    if (down ? edge < west + 4 || edge > east - 4 : edge < f.headBottom + 4 || edge > f.bottom - 4) continue;
    const line = (d) => { const px = []; for (let v = from + 10; v < to - 10; v += 1 / img.k) { const e = edge + sign * d; px.push(img.rgb(...(down ? [Math.floor((e - Math.floor(f.x + 0.01)) * img.k + 1e-6), img.px(0, v)[1]] : [img.px(v, 0)[0], Math.floor((e - Math.floor(f.y + 0.01)) * img.k + 1e-6)]))); } return px; };
    const of = (px, ink) => px.filter((c) => apart(c, ink) <= 40).length / px.length;
    const [on, rim] = [[...line(0.5), ...line(1.5)], line(2.5)];
    out[side] = { accent: of(on, ACCENT), white: of(on, WHITE), rim: of(rim, WHITE), on, rims: rim };
  }
  return out;
}
/** The colours across a cell's side half way along it, from 1px outside its box to 3px in, a page px each (or at `depths`). */
async function across(p, rc, side, depths = [-0.5, 0.5, 1.5, 2.5]) {
  const b = await cellBox(p, rc);
  const clip = { x: Math.floor(b.x) - 4, y: Math.floor(b.y) - 4, width: Math.ceil(b.w) + 8, height: Math.ceil(b.h) + 8 };
  const img = pngPixels(await p.page.screenshot({ clip }));
  const k = img.w / clip.width, down = side === "left" || side === "right";
  // The line a cell ends on is in its own box at its right and its foot.
  const edge = { left: b.x, top: b.y, right: b.right - 1, bottom: b.bottom - 1 }[side], sign = side === "left" || side === "top" ? 1 : -1;
  const mid = down ? (b.y + b.bottom) / 2 : (b.x + b.right) / 2;
  return depths.map((d) => { const v = edge + sign * d, [x, y] = down ? [v, mid] : [mid, v]; return img.rgb(Math.floor((x - clip.x) * k), Math.floor((y - clip.y) * k)); });
}
/** View › `words`, from the menu bar or, where the menus are folded, from Menus. */
async function fromView(p, words) {
  const item = (words) => `[...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((x) => x.getClientRects().length > 0 && x.textContent.trim() === ${J(words)})`;
  const go = async (expr) => (await p.until(`!!(${expr})`, 8000), await sleep(250), await p.run(`((${expr})?.click(), true)`));
  const bar = `[...document.querySelectorAll(${J(`${SEC} .dlv-sheet-menubar .dlv-mb-t`)})].find((b) => b.getClientRects().length > 0 && b.textContent.trim() === 'View')`;
  if (await p.run(`!!(${bar})`)) await go(bar);
  else {
    await go(`document.querySelector(${J(`${SEC} .dlv-mb-compact`)})`);
    await go(item("View"));
  }
  await go(item(words));
}
async function zoomTo(p, pct) {
  await fromView(p, `${pct}%`);
  await p.until(`Math.abs(Number(getComputedStyle(${WRAP}.querySelector('table.dlv-grid')).zoom) - ${pct / 100}) < 0.001`, 8000);
  await p.run(STILL);
  await sleep(300);
}
/** The cells carrying a part of the ring, and which: `r:c` to its sides. */
const ringMap = (p) => p.run(`Object.fromEntries([...${WRAP}.querySelectorAll('td>.dlv-sel')].map((e) => [e.parentElement.dataset.cell, e.dataset.ring]))`);
/** How wide (page px) the file's border is drawn on each side of a cell, both cells' halves of it, half way along. */
async function borderWidths(p, rc) {
  const b = await cellBox(p, rc);
  const clip = { x: Math.floor(b.x) - 4, y: Math.floor(b.y) - 4, width: Math.ceil(b.w) + 8, height: Math.ceil(b.h) + 8 };
  const img = pngPixels(await p.page.screenshot({ clip }));
  const k = img.w / clip.width;
  const [l, t, r, d] = [b.x - clip.x, b.y - clip.y, b.right - clip.x, b.bottom - clip.y].map((v) => Math.round(v * k));
  const [cx, cy, deep] = [Math.round((l + r) / 2), Math.round((t + d) / 2), Math.round(4 * k)];
  const n = (of) => Array.from({ length: 2 * deep }, (_, i) => of(i - deep)).filter((c) => apart(c, RULE) <= 16).length / k;
  return { left: n((i) => img.rgb(l + i, cy)), right: n((i) => img.rgb(r + i, cy)), top: n((i) => img.rgb(cx, t + i)), bottom: n((i) => img.rgb(cx, d + i)) };
}
/** The colour of a cell's ground, in from its top left corner, clear of its ring and of a figure's digits. */
async function ground(p, rc) {
  const b = await cellBox(p, rc);
  return pngPixels(await p.page.screenshot({ clip: { x: Math.round(b.x) + 5, y: Math.round(b.y) + 4, width: 2, height: 2 } })).rgb(1, 1);
}
/**
 * Where Notes stand, and all that says why: `bad` is null once the panel is up with its motion over and a note's card in
 * sight, else what is still wrong. A phone's sheet rises from under the foot (`u-up`), so one held at its first frame is
 * there in the page and nowhere in the picture.
 */
const NOTES = `(() => {
  const e = document.querySelector(${J(`${SEC} .dlv-notes`)});
  if (!e) return { bad: 'no Notes panel' };
  const round = (r) => ({ top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), height: Math.round(r.height) });
  const box = e.getBoundingClientRect(), scroll = e.querySelector('.dlv-notes-scroll')?.getBoundingClientRect();
  const motion = e.getAnimations().map((a) => ({ name: a.animationName ?? a.transitionProperty ?? null, playState: a.playState, pending: a.pending, currentTime: a.currentTime, startTime: a.startTime }));
  const transform = getComputedStyle(e).transform;
  // The part of each card inside the list, the panel and the window.
  const cards = [...e.querySelectorAll('.dlv-notes-scroll .dlv-note')].map((c) => c.getBoundingClientRect()).map((r) => ({
    x: Math.max(r.left, scroll.left, box.left, 0), y: Math.max(r.top, scroll.top, box.top, 0),
    right: Math.min(r.right, scroll.right, box.right, innerWidth), bottom: Math.min(r.bottom, scroll.bottom, box.bottom, innerHeight) }));
  const card = cards.find((c) => c.right - c.x >= 80 && c.bottom - c.y >= 40) ?? null;
  const bad = motion.some((a) => a.pending || a.playState !== 'finished') ? 'its motion is not over'
    : box.height < 120 || box.top >= innerHeight - 80 ? 'it is not on screen'
    : transform !== 'none' && !new DOMMatrix(transform).isIdentity ? 'it is not at rest'
    : !card ? "no note's card in sight" : null;
  return { bad, motion, box: round(box), transform, detent: e.dataset.detent ?? null, settled: e.hasAttribute('data-settled'), rising: e.hasAttribute('data-rising'), sheet: e.parentElement?.closest('[data-sheet]')?.dataset.sheet ?? null, cards: cards.length, card, window: [innerWidth, innerHeight] };
})()`;
/** Waits for Notes to be up, and for them to be in the picture too; else fails with the state they were left in. */
async function notesReady(p, at, ms = 5000) {
  let now;
  for (const end = Date.now() + ms; ; await sleep(50)) {
    now = await p.run(NOTES);
    if (!now.bad || Date.now() > end) break;
  }
  assert.equal(now.bad, null, `${at}: Notes not up in ${ms}ms: ${J(now)}`);
  // Two frames drawn since, or a browser that draws none would hand back a picture from before.
  const drew = await p.run(`Promise.race([new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(() => d(true)))), new Promise((d) => setTimeout(d, ${ms}, false))])`);
  assert.ok(drew, `${at}: no frame drawn in ${ms}ms with Notes up: ${J(now)}`);
  const { x, y, right, bottom } = now.card;
  const img = pngPixels(await p.page.screenshot({ clip: { x: Math.ceil(x), y: Math.ceil(y), width: Math.floor(right) - Math.ceil(x), height: Math.floor(bottom) - Math.ceil(y) } }));
  let [dark, light] = [1, 0];
  for (let j = 0; j < img.h; j++) for (let i = 0; i < img.w; i++) { const l = lum(img.rgb(i, j)); dark = Math.min(dark, l); light = Math.max(light, l); }
  const contrast = (light + 0.05) / (dark + 0.05);
  assert.ok(contrast >= 4.5, `${at}: a note's card is in place and nothing of it is drawn, ${contrast.toFixed(2)}:1: ${J(now)}`);
}
/** A colour's luminance, and the contrast of two (WCAG). */
const lum = (c) => c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0);
const ratio = (a, b) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);
const shot = async (p, name) => {
  if (SHOTS) await p.page.screenshot({ path: join(SHOTS, `${name}.png`) });
};
/** The cells from `a` to `b` alone, close up. */
const near = async (p, name, a, b) => {
  const [A, B, f] = [await cellBox(p, a), await cellBox(p, b), await p.run(FRAME)];
  const [x, y] = [Math.max(Math.floor(f.x), Math.floor(A.x)), Math.max(Math.floor(f.y), Math.floor(A.y))];
  await p.page.screenshot({ path: join(SHOTS, `${name}-close.png`), clip: { x, y, width: Math.min(f.right, B.right) - x, height: Math.min(f.bottom, B.bottom) - y } });
};
/** The heads' corner alone, to be looked at pixel by pixel. */
const closeUp = async (p, name) => {
  if (!SHOTS) return;
  const f = await p.run(FRAME);
  await p.page.screenshot({ path: join(SHOTS, `${name}-corner.png`), clip: { x: Math.floor(f.x), y: Math.floor(f.y), width: 120, height: 72 } });
};

/** The noted cells: in the first row and column (frozen in `noted-held`), and past them. */
const NOTED = [["0:0", "word"], ["0:1", "word"], ["0:3", "word, list"], ["0:5", "number"], ["4:0", "word"], ["6:0", "number"], ["9:0", "word, list"], ["3:2", "number"], ["5:2", "word"], ["5:1", "word, list"], ["7:2", "number, list"]];
/** Picks a noted cell by its words' side: past its marker's touch area, where a press selects the cell. */
async function pickNoted(p, rc) {
  await scrollTo(p, 0, 0);
  // With the row below it in sight too.
  if (!rc.startsWith("0:")) await p.run(`(${TD(rc)}.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' }), true)`);
  else await p.run(`(${TD(rc)}.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }), true)`);
  await settle(p);
  const at = await p.run(`(() => { const td = ${TD(rc)}, b = td.getBoundingClientRect(); for (const j of [0.5, 0.3, 0.7]) for (let x = b.left + 3; x < b.right - 3; x += 2) { const y = b.top + b.height * j, e = document.elementFromPoint(x, y); if (e?.closest('td') === td && !e.closest('.dlv-marker,.dlv-list-btn,.dlv-fill-handle')) return [x, y]; } return null; })()`);
  assert.ok(at, `${rc}: somewhere to press it`);
  await p.page.mouse.click(...at);
  await p.until(`${TD(rc)}.getAttribute('aria-selected') === 'true' && !!${TD(rc)}.querySelector('.dlv-fill-handle') && !!${TD(rc)}.querySelector('.dlv-marker')`, 8000);
  await settle(p);
}
/** Whose a tap is about a picked noted cell's corner: over its marker's round face, the handle's area, the cell below, the list button. */
const TOUCHED = `(td, wrap) => {
  const m = td.querySelector('.dlv-marker'), f = td.querySelector('.dlv-fill-handle'), btn = td.querySelector('.dlv-list-btn'), w = wrap.getBoundingClientRect(), rtl = getComputedStyle(td).direction === 'rtl';
  const [mb, fb, cb, bb] = [m, f, td, btn].map((e) => e?.getBoundingClientRect()), out = rtl ? -1 : 1, end = rtl ? cb.left : cb.right, [cx, cy] = [(fb.left + fb.right) / 2, (fb.top + fb.bottom) / 2];
  const whose = (x, y) => { const e = document.elementFromPoint(x, y); return !e ? 'none' : m.contains(e) ? 'marker' : f.contains(e) ? 'handle' : btn?.contains(e) ? 'button' : e.closest('td')?.dataset.cell ?? e.tagName + '.' + e.className; };
  // Its box is on part px: the px beside it may be either's.
  const onHandle = (x, y) => x >= fb.left - 1 && x <= fb.right + 1 && y >= fb.top - 1 && y <= fb.bottom + 1;
  const r = mb.height / 2, taken = [];
  let face = 0, answers = 0;
  for (let y = mb.top + 0.5; y < mb.bottom; y++) for (let x = mb.left + 0.5; x < mb.right; x++) {
    const dx = Math.max(mb.left + r - x, x - (mb.right - r), 0);
    if (Math.hypot(dx, y - (mb.top + r)) > r - 0.5) continue;
    face++;
    const by = whose(x, y);
    if (by === 'marker') answers++;
    else if (!onHandle(x, y)) taken.push([Math.round(x - mb.left), Math.round(y - mb.top), by].join(' '));
  }
  const nb = wrap.querySelector('td[data-cell="' + (Number(td.dataset.cell.split(':')[0]) + 1) + ':' + td.dataset.cell.split(':')[1] + '"]').getBoundingClientRect();
  const inside = (x) => x > Math.max(w.left, 0) + 1 && x < Math.min(w.right, innerWidth) - 1;
  return {
    face, answers, taken: taken.slice(0, 6), middle: whose((mb.left + mb.right) / 2, (mb.top + mb.bottom) / 2), own: whose(cx, cy),
    foot: [-16, -8, 0].map((d) => whose(cx + out * d, cb.bottom + 8)), end: inside(end + out * 8) ? [-12, 0, 12].map((d) => whose(end + out * 8, cy + d)) : [],
    below: [-20, -12, -8].map((d) => whose(cx + out * d, nb.bottom - 6)), quarter: whose(cx - out * 14, cy - 10),
    button: bb ? [[0.5, 0.5], [0.5, 0.15], [0.5, 0.85], [0.15, 0.5], [0.85, 0.5]].map(([i, j]) => whose(bb.left + bb.width * i, bb.top + bb.height * j)) : null,
  };
}`;

// ------------------------------------------------------------------------------------------------------------ the tests

describe("a spreadsheet's grid, drawn", { skip: !PW_DIR && "PLAYWRIGHT_DIR is not set" }, () => {
  const browsers = {};
  before(async () => {
    live.pw = createRequire(join(resolve(PW_DIR), "package.json"))("playwright");
    await startDemo();
    // The scrollbars drawn, as a mouse's are: Playwright hides them.
    for (const e of ENGINES) browsers[e] = await live.pw[e].launch(e === "chromium" ? { ignoreDefaultArgs: ["--hide-scrollbars"] } : {});
    // Once, that a sheet opens at all: else every test under would wait a minute to say the same.
    const p = await openPage(browsers[ENGINES[0]], VIEWS[0], "dark");
    await p.open("plain").catch((e) => { throw new Error(`the sheet did not open: ${e.message}; page errors ${J(p.errors.slice(0, 3))}`); });
    await p.ctx.close();
  }, { timeout: 600_000 });
  after(async () => {
    for (const b of Object.values(browsers)) await b.close().catch(() => {});
    await stopDemo();
  });
  const on = (name, fn, views = VIEWS, scheme = "dark", engines = ENGINES) => {
    for (const engine of engines)
      for (const view of views)
        test(`${engine} ${view.id}: ${name}`, { timeout: 420_000 }, async () => {
          const p = await openPage(browsers[engine], view, scheme);
          try {
            await fn(p, `${engine} ${view.id}`, engine, view);
            assert.deepEqual(p.errors, [], "no page error");
          } finally {
            await p.ctx.close();
          }
        });
  };

  on("the heads hold as a plain sheet scrolls under them, at 100% and 125%", async (p, at) => {
    await p.open("plain");
    for (const zoom of p.view.coarse ? [100] : [100, 125]) {
      if (zoom !== 100) await p.run(`(${WRAP}.querySelector('table.dlv-grid').style.zoom = '${zoom / 100}', true)`);
      await settle(p);
      await headsHold(p, `${at} ${zoom}%`);
      await headLines(p, `${at} ${zoom}%`);
    }
  });

  on("no border, marker or fill handle over the heads of a bordered sheet; its first row's and column's own borders in sight", async (p, at) => {
    await p.open("bordered");
    // The row's and the column's pitch, and a finger's filtered heads: 44px whole for the button over their line.
    const sizes = await p.run(`(() => { const w = ${WRAP}, h = (s) => w.querySelector(s).getBoundingClientRect().height; return { row: h('tbody tr[data-r="3"]'), head: h('thead tr'), button: h('.dlv-filter-btn'), filters: w.querySelectorAll('.dlv-filter-btn').length }; })()`);
    assert.equal(sizes.filters, 16, J(sizes));
    assert.ok(Math.abs(sizes.row - (p.view.coarse ? 36 : 24)) < 0.1, `${at}: one line a row: ${J(sizes)}`);
    if (p.view.coarse) assert.ok(sizes.button >= 44 - 0.01, `${at}: a finger's filter button is 44 whole: ${J(sizes)}`);
    // A2 (its left edge) and B1 (its top one), unscrolled.
    await scrollTo(p, 0, 0);
    for (const [rc, side] of [["1:0", "left"], ["0:1", "top"]]) {
      const s = await ringSides(p, rc, RULE);
      assert.ok(s[side] >= s.k * 0.99, `${at}: ${rc}'s own ${side} border beside the head: ${J(s)}`);
    }
    // C6 picked: its fill handle carried across the edge of the heads, both ways.
    await press(p, "5:2");
    await scrollTo(p, 0, 0);
    const [b, f] = [await cellBox(p, "5:2"), await p.run(FRAME)];
    const near = (d) => [-6, -3, -1, 0, 2, 5].map((n) => Math.round(d) + n).filter((n) => n > 3);
    await headsHold(p, at, { down: [...near(b.bottom - f.headBottom), 7, 12.5, 37, 190.5], across: [...near(b.right - f.headRight), 7, 40.5, 73] });
    await headLines(p, at);
  });

  on("frozen panes hold, and keep their heads' lines", async (p, at) => {
    await p.open("frozen");
    await headsHold(p, at);
    await headLines(p, at);
  });

  on("a bordered cell's ring stands inside its borders: picked, open, noted and in a range", async (p, at) => {
    await p.open("bordered");
    // E7 among its medium-bordered neighbours: one 2px line shared with each, never 3px.
    await p.run(`(${TD("6:4")}.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }), true)`);
    await settle(p);
    const shared = await borderWidths(p, "6:4");
    for (const [side, v] of Object.entries(shared)) assert.ok(Math.abs(v - 2) < 0.02, `${at}: E7's medium ${side} border is ${v}px: ${J(shared)}`);
    for (const rc of ["4:2", "6:4"]) {
      await press(p, rc);
      assert.deepEqual(await ringMap(p), { [rc]: "t it r ir b ib l il at one" }, `${at} ${rc} picked`);
      allSides(await ringSides(p, rc, ACCENT), 2, `${at} ${rc} picked`);
      await wholeRing(p, rc, rc, `${at} ${rc} picked`);
      // The thin border round it still there, outside the ring.
      if (rc === "4:2") for (const [side, v] of Object.entries(await borderWidths(p, rc))) assert.ok(v >= 1 - 0.02, `${at} ${rc}: its own ${side} border in sight, ${v}px`);
    }
    await p.page.keyboard.press("F2");
    await p.until(`!!${TD("6:4")}.querySelector('input.dlv-cell-input')`, 8000);
    const open = await cellBox(p, "6:4");
    assert.deepEqual([open.offset, open.width], [-2, 2], `${at}: an open cell keeps its own frame: ${J(open)}`);
    await p.page.keyboard.press("Escape");
    await p.until(`!${TD("6:4")}.querySelector('input.dlv-cell-input')`, 8000);

    // C5:G12: thin, medium and filled cells. Each has its ring and its tint, a filled one's over its fill.
    const range = [];
    for (let r = 4; r <= 11; r++) for (let c = 2; c <= (p.view.width < 600 ? 4 : 6); c++) range.push(`${r}:${c}`);
    await press(p, "14:1");
    await p.run(`(${WRAP}.scrollTo(0, 0), true)`);
    const look = p.view.width < 600 ? ["4:2", "6:4", "9:3"] : ["4:2", "6:4", "10:5", "11:6"];
    const rest = {};
    for (const rc of look) rest[rc] = await ground(p, rc);
    await press(p, range[0]);
    await press(p, range.at(-1), true);
    assert.equal(await p.run(`${J(range)}.every((rc) => ${WRAP}.querySelector('td[data-cell="' + rc + '"]').getAttribute('aria-selected') === 'true')`), true, `${at}: the range picked`);
    await wholeRing(p, range[0], range.at(-1), `${at} the range`);
    const [first, last] = [range[0], range.at(-1)].map((rc) => rc.split(":").map(Number));
    const edges = range.filter((rc) => ((r, c) => r === first[0] || r === last[0] || c === first[1] || c === last[1])(...rc.split(":").map(Number)));
    assert.deepEqual(Object.keys(await ringMap(p)).sort(), edges.sort(), `${at}: a ring round the range, none in it`);
    for (const rc of look) {
      const now = await ground(p, rc);
      assert.ok(apart(now, rest[rc]) >= 16, `${at} ${rc}: tinted in a range: ${hex(rest[rc])} > ${hex(now)}`);
    }
  });

  on("the ring reads on a strong fill: a white line inside it, round one cell and round a range, the active cell ringed too", async (p, at) => {
    await p.open("bordered");
    for (const rc of ["16:2", "15:1"]) {
      await press(p, rc);
      await wholeRing(p, rc, rc, `${at} ${rc} on ${STRONG}`);
      const white = await ringSides(p, rc, WHITE);
      allSides(white, 1, `${at} ${rc}: white inside the accent on ${STRONG}`);
    }
    await press(p, "18:3", true);
    await wholeRing(p, "15:1", "18:3", `${at} B16:D19`);
    // The active cell's own thinner ring, on the sides the range goes on past.
    const map = await ringMap(p);
    assert.equal(map["15:1"], "t it l il at", J(map));
    assert.equal(map["16:2"], undefined, "a cell inside has none");
    const at1 = await ringSides(p, "15:1", WHITE);
    for (const side of ["right", "bottom"]) assert.ok(at1[side] >= at1.k * 0.99, `${at}: the active cell's ${side}, white on ${STRONG}: ${J(at1)}`);
  });

  on("the ring goes round merged cells and frozen panes whole, at rest and scrolled, and round a Cut or Copy its dashes show", async (p, at) => {
    await p.open("merged");
    await press(p, "9:1");
    assert.deepEqual(await ringMap(p), { "9:1": "t r b l at one" }, "a merge picked is one cell");
    await wholeRing(p, "9:1", "9:1", `${at} a merge`);
    // B9:C16: C14:C16 reaches its foot from three rows up.
    await press(p, "8:1");
    await press(p, "15:1", true);
    await p.until(`!!${TD("13:2")} && ${TD("13:2")}.getAttribute('aria-selected') === 'true'`, 8000);
    await settle(p);
    const map = await ringMap(p);
    assert.equal(map["13:2"], "r b", `${at}: the merge carries the range's foot and side: ${J(map)}`);
    assert.equal(map["15:1"], "b l", J(map));
    await wholeRing(p, "8:1", "13:2", `${at} B9:C16`);

    await p.open("held");
    await press(p, "0:0");
    await press(p, "4:3", true);
    await wholeRing(p, "0:0", "4:3", `${at} across the panes`);
    // Scrolled, the panes keep their part of it: A1's own corner, and rows 1 and 2 down column A.
    await scrollTo(p, 37, 31);
    await wholeRing(p, "0:0", "1:0", `${at} across the panes, scrolled`, ["top", "left"]);
    // The medium border B2 shares with C2 across the panes' edge: one 2px line.
    await scrollTo(p, 0, 0);
    await press(p, "8:3");
    await scrollTo(p, 0, 0);
    const shared = await borderWidths(p, "1:1");
    assert.ok(Math.abs(shared.right - 2) < 0.02, `${at}: B2's medium border, shared with C2: ${J(shared)}`);

    // Copied: white under the dashes on every side, the accent in them.
    await press(p, "20:2");
    await p.page.keyboard.press("ControlOrMeta+c");
    await p.until(`!!${TD("20:2")}.dataset.clip`, 8000);
    await settle(p);
    for (const ink of [WHITE, ACCENT]) {
      const f = await p.run(FRAME), b = await cellBox(p, "20:2"), img = await picture(p, f);
      let n = 0;
      for (let x = b.x + 6; x < b.right - 12; x += 1 / img.k) if (apart(img.rgb(...img.px(x, b.y + 0.5)), ink) <= 40) n++;
      assert.ok(n >= 6, `${at}: ${hex(ink)} along the top of a copied cell on ${STRONG}: ${n}px`);
    }
  });

  on("the white line of a range's ring runs on past the active cell, first or last in it: panes frozen, right to left, at 90% and 125%", async (p, at) => {
    // B16:D19 and B20:D23, filled; by its first cell, by its last, and by a cell at another corner.
    const picks = (r0, r1) => [[`${r0}:1`, `${r1}:3`], [`${r1}:3`, `${r0}:1`], [`${r1}:1`, `${r0}:3`]];
    // With nothing frozen the lines are the table's: zoomed, the one px where the active cell's own line meets the side may be its.
    const slack = (file, pct) => (file !== "corner" && pct !== 100 ? 1 : 0);
    for (const [file, r0, r1] of [["bordered", 15, 18], ["merged", 19, 22], ["corner", 19, 22]]) {
      await p.open(file);
      // Nothing frozen in the merged one: its white line was a part of a device pixel zoomed out at 1x, and WebKit drew none.
      const zooms = p.view.coarse ? [100] : { corner: [100, 90, 125], merged: [100, 90, 75] }[file] ?? [100];
      for (const pct of zooms) {
        if (pct !== 100) await zoomTo(p, pct);
        for (const [a, b] of picks(r0, r1)) {
          await press(p, a);
          await press(p, b, true);
          if (pct === 100) await wholeRing(p, `${r0}:1`, `${r1}:3`, `${at} ${file}, active ${a}`);
          await whiteLine(p, `${r0}:1`, `${r1}:3`, `${at} ${file} ${pct}%, active ${a}`, pct / 100, slack(file, pct));
        }
      }
      if (file === "corner") continue;
      await p.run(`(${WRAP}.setAttribute('dir', 'rtl'), true)`);
      await settle(p);
      for (const pct of zooms.toReversed()) {
        if (zooms.length > 1) await zoomTo(p, pct);
        for (const [a, b] of picks(r0, r1)) {
          await press(p, a);
          await press(p, b, true);
          await whiteLine(p, `${r0}:1`, `${r1}:3`, `${at} ${file} ${pct}% right to left, active ${a}`, pct / 100, slack(file, pct));
        }
      }
    }
  });

  on("past frozen rows and columns the ring is an even 2px: from the first row or column past them, one cell or a range over the panes' edge", async (p, at) => {
    for (const [file, ranges] of [
      // Over B2:C2's medium borders too, drawn over the next pane's cells, by either end.
      ["held", [["2:0", "2:0"], ["0:2", "0:2"], ["2:0", "2:3"], ["0:2", "4:2"], ["1:2", "4:2"], ["1:2", "4:2", "4:2"], ["1:0", "1:3"], ["1:1", "1:3"], ["1:1", "1:3", "1:3"]]],
      ["corner", [["1:0", "1:0"], ["0:1", "0:1"], ["1:0", "1:3"], ["0:1", "4:1"]]],
      ["headed", [["1:0", "1:0"], ["1:1", "3:2"], ["0:1", "3:2"], ["0:1", "3:2", "3:2"]]],
    ]) {
      await p.open(file);
      for (const [a, b, first = a] of ranges) {
        await press(p, first);
        if (b !== a) await press(p, first === a ? b : a, true);
        await scrollTo(p, 0, 0);
        await wholeRing(p, a, b, `${at} ${file}, active ${first}`);
      }
      // The active cell the first past the panes, the range going on back over them: its own thinner line there too.
      if (file === "corner")
        for (const [a, b, side] of [["1:0", "0:2", "top"], ["0:1", "2:0", "left"]]) {
          await press(p, a);
          await press(p, b, true);
          await scrollTo(p, 0, 0);
          const seen = await across(p, a, side);
          assert.ok(seen.some((c) => apart(c, ACCENT) <= 16), `${at}: the active cell ${a}'s own ${side} line: ${seen.map(hex)}`);
        }
    }
    // In the main pane alone, touching neither: on its gridlines, as with no panes.
    await p.open("corner");
    await press(p, "2:2");
    await press(p, "3:3", true);
    assert.deepEqual(await ringMap(p), { "2:2": "t l at", "2:3": "t r", "3:2": "b l", "3:3": "r b" }, `${at}: C3:D4`);
    await wholeRing(p, "2:2", "3:3", `${at} C3:D4`);
  });

  on("round a Copy the ring is white under the dashes alone: the active cell's own lines and every side with none stay accent", async (p, at) => {
    const is = (c, ink) => apart(c, ink) <= 16;
    const accent = async (rc, side, px, why) => {
      const seen = await across(p, rc, side);
      assert.equal(seen.filter((c) => is(c, ACCENT)).length, px, `${at} ${why}: ${rc}'s ${side}, ${px}px of accent: ${seen.map(hex)}`);
    };
    await p.open("plain");
    // B2:D4 copied: B2, the active cell, keeps its line at its right and its foot.
    await press(p, "1:1");
    await press(p, "3:3", true);
    await p.page.keyboard.press("ControlOrMeta+c");
    await p.until(`${TD("1:1")}.dataset.clip === 't l' && ${TD("2:2")}.dataset.clip === 'in'`, 8000);
    await scrollTo(p, 0, 0);
    for (const side of ["right", "bottom"]) await accent("1:1", side, 1, "B2:D4 copied");
    assert.ok(is((await across(p, "1:2", "top"))[0], WHITE), `${at}: white under the dashes over C2`);
    // Then C2 picked: dashes along its top alone.
    await press(p, "1:2");
    await scrollTo(p, 0, 0);
    assert.equal(await p.run(`${TD("1:2")}.dataset.clip`), "t", "the copied range is marked still");
    for (const side of ["right", "bottom", "left"]) await accent("1:2", side, 2, "C2 picked");
    assert.ok(is((await across(p, "1:2", "top"))[0], WHITE), `${at}: C2 picked, white under its dashes`);
    // Then A2:F2, across it.
    await press(p, "1:0");
    await press(p, "1:5", true);
    await scrollTo(p, 0, 0);
    for (const rc of ["1:0", "1:1", "1:2", "1:3"]) await accent(rc, "bottom", 2, "A2:F2 picked");
    await accent("1:0", "top", 2, "A2:F2 picked");
  });

  // On Office's own blue the accent alone was 1.1:1: just copied and picked still, one of its cells picked, and left behind.
  on("a Cut or Copy on a strong fill reads, picked still or left behind: white under its dashes and 1px inside them, on its own sides alone, right to left too", async (p, at) => {
    await p.open("merged");
    for (const [key, dir] of [["c", "ltr"], ["x", "rtl"]]) {
      await p.run(`(${WRAP}.setAttribute('dir', ${J(dir)}), true)`);
      await settle(p);
      await press(p, "19:1");
      await press(p, "22:3", true);
      await p.page.keyboard.press(`ControlOrMeta+${key}`);
      await p.until(`${TD("19:1")}.dataset.clip === 't l' && ${TD("20:2")}.dataset.clip === 'in'`, 8000);
      for (const [state, pick] of [["picked still", null], ["C20 picked in it", "19:2"], ["B22 picked in it", "21:1"], ["left behind", "24:2"]]) {
        if (pick) await press(p, pick);
        await p.run(`(${TD("21:2")}.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }), true)`);
        await settle(p);
        assert.equal(await p.run(`${TD("22:3")}.dataset.clip`), "r b", "marked still");
        assert.equal(await p.run(`${WRAP}.querySelectorAll('td[aria-selected=true]').length`), pick ? 1 : 12, `${at} ${dir}: ${state}`);
        const seen = await dashes(p, "19:1", "22:3"), { all, gaps } = dashed(p);
        assert.ok(Object.keys(seen).length >= 3, `${at} ${dir}, ${state}: its sides in sight: ${Object.keys(seen)}`);
        for (const [side, { accent, white, rim }] of Object.entries(seen)) {
          assert.ok(accent >= 0.3 && white >= gaps && accent + white >= all, `${at} ${dir}, ${state}: its ${side}, accent and white by turns: ${J({ accent, white })}`);
          assert.ok(rim >= 0.95, `${at} ${dir}, ${state}: its ${side}, white 1px inside: ${rim}`);
        }
      }
      // Nothing of it inside the range, nor on a corner cell's other sides: read past the gridline, itself near white.
      for (const side of ["bottom", "right"]) assert.ok((await across(p, "20:2", side)).slice(1).every((c) => apart(c, WHITE) > 40), `${at} ${dir}: C21's ${side} has no white`);
      assert.ok((await across(p, "19:1", "bottom")).slice(1).every((c) => apart(c, WHITE) > 40), `${at} ${dir}: B20's bottom has no white`);
      if (SHOTS && dir === "ltr") await near(p, `${at.replace(" ", "-")}-copied-on-strong`, "18:0", "23:4");
      await p.page.keyboard.press("Escape");
      await p.until(`${TD("19:1")}.dataset.clip === undefined`, 8000);
    }
  });

  on("in High Contrast a Cut or Copy left behind is its dashes alone, nothing laid under them", async (p, at, engine) => {
    await p.open("merged");
    await press(p, "19:1");
    await press(p, "22:3", true);
    await p.page.keyboard.press("ControlOrMeta+c");
    await p.until(`${TD("19:1")}.dataset.clip === 't l'`, 8000);
    await press(p, "24:2");
    const laid = () => p.run(`['19:1', '19:2', '22:3', '20:1'].map((k) => getComputedStyle(${WRAP}.querySelector('td[data-cell="' + k + '"]'), '::after').backgroundImage)`);
    assert.ok((await laid()).every((v) => v.includes("gradient")), `${at}: white under them in the app's own colours: ${await laid()}`);
    await p.page.emulateMedia({ forcedColors: "active" });
    assert.equal(await p.run(`matchMedia('(forced-colors: active)').matches`), true, `${at}: forced colours on`);
    await settle(p);
    assert.deepEqual([...new Set(await laid())], ["none"], `${at}: nothing under the dashes`);
    const got = await p.run(`(() => { const c = getComputedStyle(${TD("19:1")}, '::after'), s = document.createElement('i'); s.style.color = 'CanvasText'; ${WRAP}.append(s); const ink = getComputedStyle(s).color; s.remove(); return { style: c.borderTopStyle, width: c.borderTopWidth, hue: c.borderTopColor, ink }; })()`);
    assert.deepEqual([got.style, got.width], ["dashed", "2px"], `${at}: ${J(got)}`);
    // WebKit answers the media query and forces no colour.
    if (engine !== "chromium") return;
    assert.equal(got.hue, got.ink, `${at}: the text's own colour`);
    await p.run(`(${TD("21:2")}.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }), true)`);
    await settle(p);
    const ink = got.ink.match(/\d+/g).slice(0, 3).map(Number), under = await ground(p, "20:2"), { all, gaps } = dashed(p);
    for (const [side, { on: px, rims }] of Object.entries(await dashes(p, "19:1", "22:3"))) {
      const of = (list, c) => list.filter((v) => apart(v, c) <= 40).length / list.length;
      assert.ok(of(px, ink) >= 0.3 && of(px, under) >= gaps && of(px, ink) + of(px, under) >= all, `${at}: its ${side}, dashes on the cell's own ground ${hex(under)}: ${of(px, ink)}, ${of(px, under)}`);
      assert.ok(of(rims, under) >= 0.95, `${at}: its ${side}, the ground inside them: ${of(rims, under)}`);
    }
    if (SHOTS) await near(p, `${at.replace(" ", "-")}-copied-high-contrast`, "18:0", "23:4");
  });

  // itm_01MB0HXFVNMW06C47J5V9A7MDT: a px of the ring was missing at each crossing, or a whole side of it 1px.
  on("the ring is whole where a frozen cell's border runs into it, round a merge over the panes' edge, and in a frozen row right to left", async (p, at) => {
    for (const [file, ranges] of [
      ["underlined", [["0:1", "6:2"], ["0:0", "4:1"], ["0:2", "0:2"], ["0:1", "6:2", "6:2"]]],
      ["ruled", [["3:0", "3:0"], ["7:0", "13:2"], ["7:0", "13:2", "13:2"], ["2:0", "6:1"], ["9:0", "9:0"]]],
      ["titled", [["1:1", "1:1"], ["0:0", "4:3"], ["1:3", "1:3"]]],
    ]) {
      await p.open(file);
      for (const [a, b, first = a] of ranges) {
        await press(p, first);
        if (b !== a) await press(p, first === a ? b : a, true);
        await scrollTo(p, 0, 0);
        await wholeRing(p, a, b, `${at} ${file}, active ${first}`);
      }
    }
    // Zoomed, a line is drawn narrower than its 1px: the active cell's own, that far past the cell, went under the next one.
    if (!p.view.coarse) {
      await p.open("corner");
      for (const pct of [90, 125]) {
        await zoomTo(p, pct);
        await press(p, "1:0");
        await press(p, "4:1", true);
        await scrollTo(p, 0, 0);
        // Every device pixel there: at 90% and 2x the line is one of them.
        const seen = await across(p, "1:0", "bottom", [-1.75, -1.25, -0.75, -0.25, 0.25, 0.75, 1.25, 1.75]);
        assert.ok(seen.some((c) => apart(c, ACCENT) <= 24), `${at} at ${pct}%: the active cell A2's own bottom line: ${seen.map(hex)}`);
      }
    }
    await p.open("underlined");
    await p.run(`(${WRAP}.setAttribute('dir', 'rtl'), true)`);
    await settle(p);
    for (const [a, b, first = a] of [["0:1", "0:2"], ["0:1", "0:1"], ["0:1", "3:2"], ["0:1", "0:2", "0:2"], ["1:1", "3:2"]]) {
      await press(p, first);
      if (b !== a) await press(p, first === a ? b : a, true);
      await scrollTo(p, 0, 0);
      await wholeRing(p, a, b, `${at} right to left, active ${first}`);
      // The active cell's own line inside the range, at its left.
      if (first === a && b !== a) {
        const seen = await across(p, a, "left");
        assert.ok(seen.some((c) => apart(c, ACCENT) <= 16), `${at} right to left: the active cell ${a}'s own left line: ${seen.map(hex)}`);
      }
    }
  });

  // Over the cell's corner, the next cell of the panes covered up to half of it. In them it stands whole inside the corner,
  // 6px at any pointer, clear of the cell's list button there.
  on("the fill handle of a cell in the frozen panes is whole, and leaves its list button free, right to left too", async (p, at) => {
    for (const [file, rc] of [["choice-row", "0:1"], ["choice-column", "4:0"], ["choice-both", "0:0"], ["corner", "0:1"], ["corner", "4:0"], ["corner", "0:0"]]) {
      await p.open(file);
      for (const dir of ["ltr", "rtl"]) {
        await p.run(`(${WRAP}.setAttribute('dir', ${J(dir)}), true)`);
        await settle(p);
        await press(p, rc);
        await scrollTo(p, 0, 0);
        const why = `${at} ${file} ${rc} ${dir}`, list = file.startsWith("choice");
        const got = await p.run(`(() => { const td = ${TD(rc)}, f = td.querySelector('.dlv-fill-handle'), b = f.getBoundingClientRect(), l = f.clientLeft, btn = td.querySelector('.dlv-list-btn'), q = btn?.getBoundingClientRect();
          return { x: b.left + l, y: b.top + l, w: f.clientWidth, h: f.clientHeight, own: f.contains(document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2)),
            btn: q ? [[0.5, 0.5], [0.5, 0.15], [0.5, 0.85], [0.15, 0.5], [0.85, 0.5]].map(([i, j]) => document.elementFromPoint(q.left + q.width * i, q.top + q.height * j)).map((e) => btn.contains(e) || String(e?.className)) : null }; })()`);
        assert.deepEqual([got.w, got.h], [6, 6], `${why}: its size`);
        assert.ok(got.own, `${why}: it takes a press at its middle`);
        assert.deepEqual(got.btn, list ? Array(5).fill(true) : null, `${why}: the list button at its middle and near each side`);
        // Every device pixel of its accent square.
        const clip = { x: Math.floor(got.x) - 2, y: Math.floor(got.y) - 2, width: got.w + 5, height: got.h + 5 };
        const img = pngPixels(await p.page.screenshot({ clip })), k = img.w / clip.width, [i0, j0, n] = [Math.round((got.x - clip.x) * k), Math.round((got.y - clip.y) * k), Math.round(got.w * k)];
        let gone = 0;
        for (let j = 0; j < n; j++) for (let i = 0; i < n; i++) if (apart(img.rgb(i0 + i, j0 + j), ACCENT) > 16) gone++;
        assert.ok(gone <= n, `${why}: its square whole, save a row its box's part px rounds away: ${gone} of ${n * n} missing`);
      }
    }
  });

  // Inside the corner it stands where a number ends: at 7px it cut the last digit's foot, at a finger's 11px more. At 6px its
  // white rim still meets the very tip of a 2's foot, one device pixel in by 1px along: that much, at any scale, and no more.
  on("the fill handle of a cell in the frozen panes leaves the number at that cell's end its last digit", async (p, at) => {
    await p.open("years");
    for (const rc of ["0:1", "4:0"]) {
      await press(p, rc);
      await scrollTo(p, 0, 0);
      const b = await cellBox(p, rc), clip = { x: Math.floor(b.x), y: Math.floor(b.y), width: Math.ceil(b.w), height: Math.ceil(b.h) };
      const seen = async (handle, words) => {
        await p.run(`(() => { const td = ${TD(rc)}; for (const [e, on] of [['.dlv-fill-handle', ${handle}], ['.dlv-cell-v', ${words}]]) td.querySelector(e).style.visibility = on ? '' : 'hidden'; return true; })()`);
        await settle(p);
        return pngPixels(await p.page.screenshot({ clip }));
      };
      const [bare, number, both] = [await seen(false, false), await seen(false, true), await seen(true, true)];
      let ink = 0, gone = 0, square = 0;
      for (let y = 0; y < bare.h; y++)
        for (let x = 0; x < bare.w; x++) {
          const [own, over] = [apart(number.rgb(x, y), bare.rgb(x, y)) > 40, apart(both.rgb(x, y), number.rgb(x, y)) > 16];
          if (own) ink++;
          if (over) square++;
          if (own && over) gone++;
        }
      const k = bare.w / clip.width;
      assert.ok(ink > 40 * k && square > 20 * k * k, `${at} ${rc}: the number and the handle read: ${ink} and ${square} device px`);
      assert.ok(gone <= Math.round(k), `${at} ${rc}: ${gone} of the number's ${ink} device px under the handle`);
    }
  });

  // itm_01MB1SQFMAQ77FATQ3BAJVNHS5: the handle's 44px area lay over the marker in the same corner, its middle too: a tap there
  // took hold of the handle. In the panes the next frozen cell lies over one way out of the cell; the other stays the handle's.
  on("by touch a noted cell's marker answers all over its face, its fill handle past the cell, and the cell below it, frozen or not, right to left too", async (p, at) => {
    const seen = [];
    for (const file of ["noted", "noted-held"]) {
      await p.open(file);
      await p.until(`${WRAP}.querySelectorAll('td.has-note>.dlv-marker').length >= 11`, 30_000);
      for (const dir of ["ltr", "rtl"]) {
        await p.run(`(${WRAP}.setAttribute('dir', ${J(dir)}), true)`);
        await settle(p);
        for (const [rc, what] of NOTED) {
          await pickNoted(p, rc);
          const [r, c] = rc.split(":").map(Number), held = file === "noted-held", why = `${at} ${file} ${rc} (${what}) ${dir}`;
          const got = await p.run(`(${TOUCHED})(${TD(rc)}, ${WRAP})`);
          seen.push(`${file} ${rc} ${dir} ${got.answers}/${got.face}`);
          assert.equal(got.middle, "marker", `${why}: a tap on the marker's middle`);
          assert.deepEqual(got.taken, [], `${why}: its face, but where the handle is drawn over it: ${got.answers} of ${got.face} px answer`);
          assert.ok(got.answers >= got.face * 0.95, `${why}: ${got.answers} of the face's ${got.face} px answer`);
          assert.equal(got.own, "handle", `${why}: the handle's own middle`);
          // Down out of the cell, unless a frozen cell stands under it; past its end, unless one stands beside it.
          if (!held || r === 0) assert.deepEqual(got.foot, Array(3).fill("handle"), `${why}: under the cell's foot`);
          if (!held || c === 0) assert.deepEqual(got.end, Array(got.end.length).fill("handle"), `${why}: past the cell's end`);
          assert.deepEqual(got.below, Array(3).fill(`${r + 1}:${c}`), `${why}: the cell below, on the rest of its height`);
          assert.deepEqual(got.button, what.includes("list") ? Array(5).fill("button") : null, `${why}: the list button`);
          // A number's marker is at the cell's left: left to right, the handle keeps its whole area.
          if (what === "number" && dir === "ltr") assert.equal(got.quarter, "handle", `${why}: the handle's area inside the cell`);
        }
      }
    }
    console.log(`  ${at}, the marker's face that answers: ${seen.join(", ")}`);
    // A finger's own tap on the marker opens its note; and the handle, held under the cell, fills down.
    for (const [file, rc, dir] of [["noted-held", "0:1", "ltr"], ["noted-held", "0:5", "rtl"], ["noted", "5:2", "rtl"], ["noted", "5:1", "ltr"]]) {
      await p.open(file);
      await p.run(`(${WRAP}.setAttribute('dir', ${J(dir)}), true)`);
      await settle(p);
      await pickNoted(p, rc);
      const [x, y] = await p.run(`(() => { const b = ${TD(rc)}.querySelector('.dlv-marker').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
      await p.page.touchscreen.tap(x, y);
      await p.until(`${TD(rc)}.classList.contains('is-noted')`, 8000).catch(() => assert.fail(`${at} ${file} ${rc} ${dir}: a tap on the marker did not open its note`));
    }
    await p.open("noted");
    await pickNoted(p, "5:2");
    const [x, y, foot] = await p.run(`(() => { const f = ${TD("5:2")}.querySelector('.dlv-fill-handle').getBoundingClientRect(), b = ${TD("7:2")}.getBoundingClientRect(); return [(f.left + f.right) / 2, ${TD("5:2")}.getBoundingClientRect().bottom + 10, b.top + b.height / 2]; })()`);
    await p.page.mouse.move(x, y);
    await p.page.mouse.down();
    await p.page.mouse.move(x - 4, y + 12, { steps: 3 });
    await p.page.mouse.move(x - 8, foot, { steps: 6 });
    await settle(p);
    const filling = await p.run(`[...${WRAP}.querySelectorAll('td.is-fill-preview')].map((e) => e.dataset.cell)`);
    await p.page.mouse.up();
    assert.ok(filling.includes("6:2") && filling.includes("7:2"), `${at}: the handle held under the cell and drawn down two rows: ${J(filling)}`);
  }, VIEWS.filter((v) => v.coarse));

  // The active cell of a range has its own thinner lines, and the range's in its ::after.
  on("in High Contrast every side of the ring is drawn in the text's own colour, a copied cell's too", async (p, at) => {
    await p.open("plain");
    await p.page.emulateMedia({ forcedColors: "active" });
    const sides = () => p.run(`(() => { const s = document.createElement('i'); s.style.color = 'CanvasText'; ${WRAP}.append(s); const ink = getComputedStyle(s).color; s.remove();
      return [...${WRAP}.querySelectorAll('td>.dlv-sel')].flatMap((e) => { const at = e.dataset.ring.split(' '), split = at.includes('at') && !at.includes('one'), own = getComputedStyle(e), over = getComputedStyle(e, '::after');
        return ['top', 'right', 'bottom', 'left'].flatMap((k) => { const on = at.includes(k[0]), c = on && split ? over : own, w = parseFloat(c['border-' + k + '-width']), hue = c['border-' + k + '-color'];
          const once = !split || parseFloat((on ? own : over)['border-' + k + '-width']) === 0;
          return once && w === (on ? 2 : at.includes('at') ? 1 : 0) && (!w || (hue === ink && c['border-' + k + '-style'] === 'solid')) ? [] : [[e.parentElement.dataset.cell, e.dataset.ring, k, w, hue, ink].join(' ')]; }); }); })()`);
    await press(p, "1:1");
    await press(p, "3:3", true);
    assert.deepEqual(await sides(), [], `${at}: B2:D4`);
    await p.page.keyboard.press("ControlOrMeta+c");
    await p.until(`${TD("1:1")}.dataset.clip === 't l'`, 8000);
    assert.deepEqual(await sides(), [], `${at}: B2:D4 copied`);
    await press(p, "1:2");
    assert.deepEqual(await sides(), [], `${at}: C2 picked beside its dashes`);
  }, VIEWS, "dark", ENGINES.filter((e) => e === "chromium"));

  // Dark on every screen, and Light on a phone, where Notes are a sheet over the file.
  for (const [scheme, views] of [["dark", VIEWS], ["light", VIEWS.filter((v) => v.id === "phone")]])
    on(`a note's marker stands 1px or more inside its cell's ring, with borders and without, its Notes up (${scheme})`, async (p, at) => {
      for (const [file, cells] of [["plain", ["3:2", "4:0"]], ["bordered", ["3:2", "4:0", "6:4", "7:5"]]]) {
        await p.open(file);
        for (const rc of cells) {
          await p.until(`!!${TD(rc)}.querySelector('.dlv-marker')`, 20_000);
          await p.run(`(${TD(rc)}.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }), ${TD(rc)}.querySelector('.dlv-marker').click(), true)`);
          await p.until(`${TD(rc)}.classList.contains('is-noted')`, 8000);
          await p.run(STILL);
          await notesReady(p, `${at} ${scheme} ${file} ${rc}`);
          const b = await cellBox(p, rc);
          const m = await p.run(`(() => { const r = ${TD(rc)}.querySelector('.dlv-marker').getBoundingClientRect(); return { x: r.left, y: r.top, right: r.right, bottom: r.bottom, w: r.width, h: r.height }; })()`);
          // An outline's inner edge is its offset in from the cell's box.
          const clear = { left: m.x - b.x + b.offset, right: b.right - m.right + b.offset, top: m.y - b.y + b.offset, bottom: b.bottom - m.bottom + b.offset };
          console.log(`  ${at} ${file} ${rc} ring ${b.width}px at ${b.offset}px, marker ${m.w}x${m.h}, clear ${J(clear)}`);
          assert.deepEqual([b.borders, b.offset, b.width], [file === "bordered", file === "bordered" ? -3 : -2, 2], `${at} ${file} ${rc}: ${J(b)}`);
          for (const [side, v] of Object.entries(clear)) assert.ok(v >= 1 - 0.01, `${at} ${file} ${rc}: the marker ${v}px from the ring at its ${side}: ${J({ b, m })}`);
          assert.equal(m.w, m.h, `${at} ${file} ${rc}: a one-digit marker is a circle`);
          // A narrow screen's Notes sheet may lie over the cell: its picture is read only where the cell itself is on top.
          const seen = await p.run(`(() => { const e = ${TD(rc)}, b = e.getBoundingClientRect(); return [[b.left + 2, b.top + b.height / 2], [b.right - 2, b.top + b.height / 2], [b.left + b.width / 2, b.bottom - 2]].every(([x, y]) => e.contains(document.elementFromPoint(x, y))); })()`);
          if (seen) allSides(await ringSides(p, rc, INK), 2, `${at} ${file} ${rc} noted`);
          else assert.ok(p.view.coarse, `${at} ${file} ${rc}: in sight beside Notes`);
        }
      }
    }, views, scheme);

  for (const scheme of ["dark", "light"])
    on(`the paper's scrollbar is drawn in its ink, white and Dim paper (${scheme})`, async (p, at) => {
      await p.open("plain");
      for (const paper of ["white", "dim"]) {
        await p.run(`(${WRAP}.dataset.paper = ${J(paper)}, true)`);
        await settle(p);
        const got = await p.run(`(() => { const c = getComputedStyle(${WRAP}); const s = document.createElement('i'); s.style.color = 'color-mix(in srgb,#121311 36%,transparent)'; ${WRAP}.append(s); const want = getComputedStyle(s).color; s.remove();
          return { colour: c.scrollbarColor ?? null, width: c.scrollbarWidth ?? null, want, supports: CSS.supports('scrollbar-color', 'red blue'), bar: ${WRAP}.offsetWidth - ${WRAP}.clientWidth }; })()`);
        console.log(`  ${at} ${scheme} ${paper} scrollbar ${J(got)}`);
        if (got.supports) assert.ok(got.colour.startsWith(got.want), `${at} ${scheme}: the paper's ink, never the mode's: ${J(got)}`);
        if (!got.bar) continue; // drawn over the page (a finger's, WebKit's): nothing at rest to read
        const b = await p.run(`(() => { const r = ${WRAP}.getBoundingClientRect(); return { x: r.right - ${got.bar}, y: r.top + 2, width: ${got.bar}, height: ${WRAP}.clientHeight - 4 }; })()`);
        const img = pngPixels(await p.page.screenshot({ clip: b }));
        const column = Array.from({ length: img.h }, (_, y) => lum(img.rgb(Math.floor(img.w / 2), y)));
        const contrast = (Math.max(...column) + 0.05) / (Math.min(...column) + 0.05);
        console.log(`  ${at} ${scheme} ${paper} thumb ${contrast.toFixed(2)}:1`);
        assert.ok(contrast >= 2, `${at} ${scheme} ${paper}: the thumb stands off its track, ${contrast.toFixed(2)}:1`);
      }
    }, VIEWS.filter((v) => v.id !== "desktop1x"), scheme);

  on("a cell's function hint keeps the app's own scrollbar inside the paper, in Dark", async (p, at) => {
    await p.open("plain");
    await press(p, "3:3");
    await p.page.keyboard.press("F2");
    const input = `${TD("3:3")}.querySelector('input.dlv-cell-input')`;
    await p.until(`!!${input}`, 8000);
    await p.run(`(${input}.select(), true)`);
    await p.page.keyboard.type("=S");
    const hint = `document.querySelector(${J(`${SEC} .dlv-paper .dlv-ss-hint`)})`;
    await p.until(`!!${hint}`, 8000);
    // In less room than its list takes, as on a short sheet.
    const got = await p.run(`(() => { const h = ${hint}; h.style.maxBlockSize = '40px'; const c = getComputedStyle(h), s = document.createElement('i'); s.style.color = 'color-mix(in srgb,var(--u-text) 22%,transparent)'; h.append(s); const want = getComputedStyle(s).color; s.remove();
      const rgba = (v) => { const g = new OffscreenCanvas(1, 1).getContext('2d'); g.fillStyle = c.backgroundColor; g.fillRect(0, 0, 1, 1); if (v) { g.fillStyle = v; g.fillRect(0, 0, 1, 1); } return [...g.getImageData(0, 0, 1, 1).data].slice(0, 3); };
      return { colour: c.scrollbarColor, want, panel: rgba(), thumb: rgba(want), scrolls: h.scrollHeight > h.clientHeight }; })()`);
    const contrast = ratio(got.thumb, got.panel);
    console.log(`  ${at} hint ${contrast.toFixed(2)}:1 ${J(got)}`);
    assert.ok(got.scrolls && got.colour.startsWith(got.want), `${at}: the app's own thumb: ${J(got)}`);
    assert.ok(contrast >= 1.8, `${at}: it stands off the panel, ${contrast.toFixed(2)}:1`);
  });

  // Noted cells picked, frozen and not, both ways; and with nothing frozen, right to left at 90%, the ring's white line.
  for (const scheme of SHOTS ? ["dark", "light"] : [])
    on(`noted pictures (${scheme})`, async (p, at, engine, view) => {
      const name = (what) => `${engine}-${view.id}-${scheme}-${what}`;
      const about = async (what, a, b = a, pad = 40) => {
        const [A, B, f] = [await cellBox(p, a), await cellBox(p, b), await p.run(FRAME)];
        const [x, y] = [Math.max(f.x, Math.min(A.x, B.x) - pad), Math.max(f.y, Math.min(A.y, B.y) - pad)].map(Math.floor);
        await p.page.screenshot({ path: join(SHOTS, `${name(what)}-close.png`), clip: { x, y, width: Math.min(f.right, Math.max(A.right, B.right) + pad) - x, height: Math.min(f.bottom, Math.max(A.bottom, B.bottom) + pad) - y } });
      };
      if (view.id !== "desktop1x")
        for (const [file, cells] of [["noted", [["5:2", "word"], ["3:2", "number"], ["5:1", "list"]]], ["noted-held", [["0:1", "word"], ["0:5", "number"], ["0:3", "list"], ["4:0", "word-column"]]]]) {
          await p.open(file);
          await p.until(`${WRAP}.querySelectorAll('td.has-note>.dlv-marker').length >= 11`, 30_000);
          for (const dir of ["ltr", "rtl"]) {
            await p.run(`(${WRAP}.setAttribute('dir', ${J(dir)}), true)`);
            await settle(p);
            for (const [rc, what] of cells) {
              await pickNoted(p, rc);
              await shot(p, name(`${file}-${what}-${dir}`));
              await about(`${file}-${what}-${dir}`, rc);
            }
          }
        }
      if (view.coarse) return;
      await p.open("plain");
      await zoomTo(p, 90);
      for (const dir of ["ltr", "rtl"]) {
        await p.run(`(${WRAP}.setAttribute('dir', ${J(dir)}), true)`);
        await settle(p);
        await press(p, "1:1");
        await press(p, "3:3", true);
        await scrollTo(p, 0, 0);
        await shot(p, name(`rim-90-${dir}`));
        await about(`rim-90-${dir}`, "1:1", "3:3", 16);
      }
    }, VIEWS, scheme);

  // The pictures (PILL_SHOTS), Dark and Light.
  for (const scheme of SHOTS ? ["dark", "light"] : [])
    on(`pictures (${scheme})`, async (p, at, engine, view) => {
      const name = (what) => `${engine}-${view.id}-${scheme}-${what}`;
      for (const id of ["plain", "frozen", "bordered"]) {
        await p.open(id);
        for (const [way, x, y] of [["down", 0, 47], ["across", 31, 0], ["both", 31, 47]]) {
          await scrollTo(p, x, y);
          await closeUp(p, name(`${id}-${way}`));
          if (way === "both") await shot(p, name(`${id}-scrolled`));
        }
      }
      await scrollTo(p, 0, 0);
      await press(p, "6:4");
      await shot(p, name("bordered-picked"));
      await press(p, "4:2");
      await press(p, view.width < 600 ? "11:4" : "11:6", true);
      await shot(p, name("bordered-range"));
      await press(p, "15:1");
      await shot(p, name("strong-one"));
      await press(p, "18:3", true);
      await shot(p, name("strong-range"));
      await near(p, name("strong-range"), "14:0", "19:4");
      await p.open("plain");
      await press(p, "1:1");
      await press(p, "3:3", true);
      await p.page.keyboard.press("ControlOrMeta+c");
      await p.until(`!!${TD("1:1")}.dataset.clip`, 8000);
      await scrollTo(p, 0, 0);
      await shot(p, name("copied-range"));
      await near(p, name("copied-range"), "0:0", "5:4");
      await press(p, "1:2");
      await scrollTo(p, 0, 0);
      await near(p, name("copied-then-c2"), "0:0", "5:4");
      for (const [file, a, b] of [["held", "2:0", "2:3"], ["held", "0:2", "4:2"], ["corner", "1:0", "1:3"], ["corner", "0:1", "4:1"]]) {
        await p.open(file);
        await press(p, a);
        await press(p, b, true);
        await scrollTo(p, 0, 0);
        await near(p, name(`${file}-${a}-${b}`.replaceAll(":", "_")), "0:0", "5:4");
      }
      // A cell picked in a frozen header row, and one in a frozen column.
      for (const [file, rc, a, b] of [["corner", "0:1", "0:0", "3:3"], ["corner", "4:0", "2:0", "6:2"], ["choice-row", "0:1", "0:0", "3:3"]]) {
        await p.open(file);
        await press(p, rc);
        await scrollTo(p, 0, 0);
        await shot(p, name(`${file}-picked-${rc.replace(":", "_")}`));
        await near(p, name(`${file}-picked-${rc.replace(":", "_")}`), a, b);
      }
      // A number at such a cell's end, close up.
      await p.open("years");
      for (const [rc, a, b] of [["0:1", "0:0", "1:2"], ["4:0", "3:0", "5:1"]]) {
        await press(p, rc);
        await scrollTo(p, 0, 0);
        await near(p, name(`years-picked-${rc.replace(":", "_")}`), a, b);
      }
      // A copy on a strong fill, picked still, then left there, in High Contrast too.
      await p.open("merged");
      await press(p, "19:1");
      await press(p, "22:3", true);
      await p.page.keyboard.press("ControlOrMeta+c");
      await p.until(`${TD("19:1")}.dataset.clip === 't l'`, 8000);
      await p.run(`(${TD("21:2")}.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }), true)`);
      await settle(p);
      await shot(p, name("copied-still-picked"));
      await near(p, name("copied-still-picked"), "18:0", "24:4");
      await press(p, "24:2");
      await p.run(`(${TD("21:2")}.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }), true)`);
      await settle(p);
      await shot(p, name("copied-on-strong"));
      await near(p, name("copied-on-strong"), "18:0", "24:4");
      if (engine === "chromium") {
        await p.page.emulateMedia({ forcedColors: "active" });
        await settle(p);
        await shot(p, name("copied-high-contrast"));
        await p.page.emulateMedia({ forcedColors: "none" });
      }
      // Rings that meet a frozen cell's border, a merge over the panes' edge and, right to left, a frozen row.
      for (const [file, a, b, dir] of [["underlined", "0:1", "6:2"], ["ruled", "3:0", "3:0"], ["ruled", "7:0", "13:2"], ["underlined", "0:1", "0:2", "rtl"]]) {
        await p.open(file);
        if (dir) await p.run(`(${WRAP}.setAttribute('dir', 'rtl'), true)`);
        await press(p, a);
        if (b !== a) await press(p, b, true);
        await scrollTo(p, 0, 0);
        const id = `ring-${file}-${a}${dir ? `-${dir}` : ""}`.replaceAll(":", "_");
        await shot(p, name(id));
        await near(p, name(id), ...(dir ? ["0:3", "4:0"] : ["0:0", file === "ruled" ? "14:3" : "7:3"]));
      }
      // Frozen panes zoomed and scrolled, with gridlines and without.
      await p.open("frozen");
      for (const pct of [75, 150]) {
        await zoomTo(p, pct);
        await scrollTo(p, 60, 50);
        await shot(p, name(`frozen-${pct}`));
      }
      await zoomTo(p, 100);
      await fromView(p, "Gridlines");
      await p.until(`${WRAP}.querySelector('table.dlv-grid').classList.contains('is-nogrid')`, 8000);
      await scrollTo(p, 60, 50);
      await shot(p, name("frozen-no-gridlines"));
      await p.open("held");
      await press(p, "0:0");
      await press(p, "4:3", true);
      await shot(p, name("panes-range"));
      await near(p, name("panes-range"), "0:0", "5:3");
      await scrollTo(p, 37, 31);
      await shot(p, name("panes-range-scrolled"));
      await p.open("bordered");
      // A figure's note and a word's, among medium borders; each cell and its neighbours close up.
      for (const [rc, what] of [["6:4", "noted"], ["7:5", "noted-word"]]) {
        await p.run(`(${TD(rc)}.querySelector('.dlv-marker').click(), true)`);
        await p.until(`${TD(rc)}.classList.contains('is-noted')`, 8000);
        await notesReady(p, `${at} ${scheme} ${rc}`);
        await shot(p, name(`bordered-${what}`));
        const b = await cellBox(p, rc);
        await p.page.screenshot({ path: join(SHOTS, `${name(`bordered-${what}`)}-cell.png`), clip: { x: Math.round(b.x) - 12, y: Math.round(b.y) - 12, width: Math.round(b.w) + 24, height: Math.round(b.h) + 24 } });
      }
    }, VIEWS, scheme);
});
