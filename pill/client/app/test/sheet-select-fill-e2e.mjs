// Shift+click, Shift+Arrow and the fill handle in the real app, in Chromium AND WebKit (the iPad's engine), with the
// pictures for the owner's visual sign-off (itm_01MABZPB832065HJSB62QV5HWS, the owner's iPad report: Shift+click did not
// select a range, the fill handle would not fill left or right, and filling down picked stray cells as it went), and
// the Send updates to thread button beside the notice's own footer buttons (Addendum #1).
//
//   PLAYWRIGHT_DIR=… node test/sheet-select-fill-e2e.mjs <out folder>
//
// (PLAYWRIGHT_DIR: a folder where `npm i playwright && npx playwright install --with-deps chromium webkit` ran.)
// `ENGINES=chromium,webkit` (the default) picks the engines. Each engine runs every cell below in Ink and in Paper, on a
// workbook of its own:
//   desktop        1440×900, a mouse and keys
//   ipad-trackpad  834×1194, a touch screen (coarse) driven by a trackpad's mouse and a keyboard, as the owner did
//   ipad-touch     834×1194, a finger
//   phone          390×844, a finger
// A mouse cell checks Shift+click (forward, back past the anchor, again from the same anchor), Shift+Arrow, a cell
// drag let go outside the grid, then the fill handle dragged right and left (a row of drift down on the way, as a hand
// does from the bottom-right corner), down and up. A finger cell drags the fill handle the four ways. Mid-drag: the
// dashed target only on the axis asked, the selection only the source (no stray cell), no text selected; after: the
// values filled, the selection exactly the target, no text selected, the page never scrolled. A finger in Chromium is
// the protocol's own touch input (Input.dispatchTouchEvent); Playwright's WebKit has none for a drag, so there the
// handle gets the pointer events a finger sends (`pointerType: "touch"`, the press's target holding them as a touch's
// implicit capture does) while its taps are real ones.
// Then the notice, in every cell above and a phone-sized window with a mouse (phone-frame: 390×844, no touch): Dismiss
// the one primary while nothing waits; a cell edited (unsaved) in the notice's column (Desktop, iPad: the tray under
// the file; phone: above the actions), its foot read: Send updates to thread the same height, radius, padding and type
// as Dismiss, Start new thread and Comment, its words one run (no flex gap inside "Send updates to thread"), and the
// one primary, Dismiss stepped back; then Expanded (`.dlv-expand`), the same read again in the file's own foot.
// What was read goes to <out>/notes.json; pictures to <out>/<engine>-<cell>-<theme>-<what>.png. Exits 1 on any fault.

import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { demoEnv, ephemeralTmpdir, parseAppPort } from "./browser.mjs";
import { cmd, hubRead, registerKept, rows, workbook } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const here = dirname(fileURLToPath(import.meta.url));
const out = resolve(process.argv[2] ?? "shots-sheet-select-fill");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const ENGINES = (process.env.ENGINES ?? "chromium,webkit").split(",").map((s) => s.trim()).filter(Boolean);
const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

const CELLS = [
  { name: "desktop", width: 1440, height: 900, touch: false, input: "mouse" },
  { name: "ipad-trackpad", width: 834, height: 1194, touch: true, input: "mouse" },
  { name: "ipad-touch", width: 834, height: 1194, touch: true, input: "touch" },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true, input: "touch" },
  // A phone-sized window with a mouse (a narrow desktop or PWA window): the phone's frame on a fine pointer. The notice only.
  { name: "phone-frame", width: 390, height: 844, touch: false, input: "mouse", noticeOnly: true },
];
const THEMES = [
  { mode: "ink", theme: "dark" },
  { mode: "paper", theme: "light" },
];

// The workbook: four sources with empty cells around them, one for each way the handle is dragged.
//   right: B3 = 5 → C3:D3     left: D6 = 8 → B6:C6     down: B9 = 3 → B10:B11     up: D13 = 4 → D11:D12
const BOOK = [
  ["Region", "Q1", "Q2", "Q3", "Q4"],
  ["", "", "", "", ""],
  ["", 5, "", "", ""],
  ["", "", "", "", ""],
  ["", "", "", "", ""],
  ["", "", "", 8, ""],
  ["", "", "", "", ""],
  ["", "", "", "", ""],
  ["", 3, "", "", ""],
  ["", "", "", "", ""],
  ["", "", "", "", ""],
  ["", "", "", "", ""],
  ["Drag", "", "", 4, ""],
  ["End", "", "", "", ""],
];
const cellsOf = (r0, c0, r1, c1) => {
  const list = [];
  for (let r = Math.min(r0, r1); r <= Math.max(r0, r1); r++) for (let c = Math.min(c0, c1); c <= Math.max(c0, c1); c++) list.push(`${r}:${c}`);
  return list.sort();
};

async function playwright() {
  const dir = process.env.PLAYWRIGHT_DIR;
  const require = createRequire(dir ? join(resolve(dir), "package.json") : import.meta.url);
  const mod = dir ? require("playwright") : await import("playwright");
  let version = null;
  try {
    version = require("playwright/package.json").version;
  } catch {}
  return { mod, version };
}

const MAIN = "section.dlv:not([data-placement=inline])";

/** The page's reads over the sheet in view (`scope`: the section the grid is in). */
const kit = (page, scope = MAIN) => {
  const run = (expr) => page.evaluate(expr);
  const until = (expr, ms = 20_000) => page.waitForFunction(expr, null, { timeout: ms, polling: 100 });
  const td = (r, c) => `${scope} td[data-cell="${r}:${c}"]`;
  return {
    run,
    until,
    td,
    /** A cell's centre and box, scrolled into view inside the grid first. */
    at: (r, c) =>
      run(`(() => { const e = document.querySelector(${J(td(r, c))}); if (!e) return null; e.scrollIntoView({ block: "nearest", inline: "nearest" }); const b = e.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2, left: b.left, top: b.top, right: b.right, bottom: b.bottom, w: b.width, h: b.height }; })()`),
    /** A cell's box as it is now, never scrolled. */
    box: (r, c) => run(`(() => { const e = document.querySelector(${J(td(r, c))}); if (!e) return null; const b = e.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2, left: b.left, top: b.top, right: b.right, bottom: b.bottom }; })()`),
    handle: () => run(`(() => { const e = document.querySelector(${J(`${scope} .dlv-fill-handle`)}); if (!e) return null; const b = e.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2, w: b.width, cell: e.closest("td")?.dataset.cell ?? null }; })()`),
    selected: () => run(`[...document.querySelectorAll(${J(`${scope} td[aria-selected="true"]`)})].map((e) => e.dataset.cell).sort()`),
    preview: () => run(`[...document.querySelectorAll(${J(`${scope} td.is-fill-preview`)})].map((e) => e.dataset.cell).sort()`),
    textSel: () => run(`String(window.getSelection?.() ?? "")`),
    value: (r, c) => run(`document.querySelector(${J(td(r, c))})?.querySelector(".dlv-cell-v")?.textContent ?? null`),
    scrolled: () => run(`({ doc: document.scrollingElement?.scrollTop ?? 0, docX: document.scrollingElement?.scrollLeft ?? 0, menu: [...document.querySelectorAll('[role=menu]')].some((m) => m.getClientRects().length > 0) })`),
  };
};

/** Pointer input for one cell: a mouse (and keys), Chromium's own touch, or WebKit's touch as its pointer events. */
function inputFor(page, engine, cell, cdp) {
  const lerp = (a, b, t) => a + (b - a) * t;
  const mouse = {
    async tap(x, y, { shift = false } = {}) {
      if (shift) await page.keyboard.down("Shift");
      await page.mouse.move(x, y);
      await page.mouse.down();
      await page.mouse.up();
      if (shift) await page.keyboard.up("Shift");
    },
    async drag(from, to, mid, steps = 10) {
      await page.mouse.move(from.x, from.y);
      await page.mouse.down();
      for (let i = 1; i <= steps; i++) {
        await page.mouse.move(lerp(from.x, to.x, i / steps), lerp(from.y, to.y, i / steps));
        await wait(16);
      }
      await wait(120);
      const seen = mid ? await mid() : null;
      await page.mouse.up();
      return seen;
    },
  };
  const chromiumTouch = {
    tap: (x, y) => page.touchscreen.tap(x, y),
    async drag(from, to, mid, steps = 10) {
      const point = (x, y) => [{ x: Math.round(x), y: Math.round(y), id: 1, radiusX: 4, radiusY: 4, force: 1 }];
      await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: point(from.x, from.y) });
      for (let i = 1; i <= steps; i++) {
        await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: point(lerp(from.x, to.x, i / steps), lerp(from.y, to.y, i / steps)) });
        await wait(16);
      }
      await wait(120);
      const seen = mid ? await mid() : null;
      await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      return seen;
    },
  };
  const webkitTouch = {
    tap: (x, y) => page.touchscreen.tap(x, y),
    async drag(from, to, mid, steps = 10) {
      const SYN = `window.__synEv = (type, x, y, buttons) => new PointerEvent(type, { pointerId: 41, pointerType: "touch", isPrimary: true, clientX: x, clientY: y, button: type === "pointermove" ? -1 : 0, buttons, width: 20, height: 20, pressure: buttons ? 0.5 : 0, bubbles: true, cancelable: true, composed: true });`;
      const target = await page.evaluate(`(() => { ${SYN} const el = document.elementFromPoint(${from.x}, ${from.y}); window.__synEl = el; el?.dispatchEvent(__synEv("pointerdown", ${from.x}, ${from.y}, 1)); return el ? String(el.className) : null; })()`);
      if (!/dlv-fill-(handle|area)/.test(String(target))) throw new Error(`a finger's press at the handle's centre landed on ${target}`);
      for (let i = 1; i <= steps; i++) {
        const x = lerp(from.x, to.x, i / steps);
        const y = lerp(from.y, to.y, i / steps);
        await page.evaluate(`(window.__synEl.dispatchEvent(__synEv("pointermove", ${x}, ${y}, 1)), true)`);
        await wait(16);
      }
      await wait(120);
      const seen = mid ? await mid() : null;
      await page.evaluate(`(window.__synEl.dispatchEvent(__synEv("pointerup", ${to.x}, ${to.y}, 0)), true)`);
      return seen;
    },
  };
  if (cell.input === "mouse") return mouse;
  return engine === "chromium" ? chromiumTouch : webkitTouch;
}

async function openApp(browser, port, cell, mode) {
  const ctx = await browser.newContext({ viewport: { width: cell.width, height: cell.height }, deviceScaleFactor: 2, hasTouch: cell.touch, isMobile: !!cell.mobile && browser.browserType().name() !== "firefox" });
  await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
  const page = await ctx.newPage();
  const said = [];
  page.on("console", (m) => m.type() === "error" && said.push(m.text()));
  page.on("pageerror", (e) => said.push(`pageerror: ${e.message}`));
  await page.goto(`http://127.0.0.1:${port}/?mode=${mode}#/`);
  await page.waitForFunction(() => typeof __pill !== "undefined" && __pill.the().status.caughtUp, null, { timeout: 60_000 });
  return { ctx, page, said };
}

const notes = { playwright: null, engines: {}, runs: [], notice: [], wrong: [] };

async function sheetRun({ browser, engine, port, hub, project, cell, mode, theme }) {
  const tag = `${engine}-${cell.name}-${theme}`;
  const wrong = (what) => notes.wrong.push(`${tag}: ${what}`);
  const title = `Fill ${tag} ${Date.now().toString(36)}`;
  cmd(hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === title)?.id;
  const id = registerKept(hub, { project, thread, name: `Fill ${cell.name} ${theme}.xlsx`, mime: XLSX, bytes: workbook(BOOK) });
  const { ctx, page, said } = await openApp(browser, port, cell, mode);
  const cdp = engine === "chromium" ? await ctx.newCDPSession(page) : null;
  const k = kit(page);
  const input = inputFor(page, engine, cell, cdp);
  const run = { tag, engine, cell: cell.name, theme, coarse: null, checks: [] };
  const shot = (what) => page.screenshot({ path: join(out, `${tag}-${what}.png`) });
  const check = (name, ok, got) => {
    run.checks.push({ name, ok, got });
    if (!ok) wrong(`${name}: ${J(got)}`);
  };
  try {
    await k.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
    await k.until(`(document.querySelector(${J(k.td(2, 1))})?.textContent ?? "").includes("5")`, 30_000);
    await k.run(`document.fonts.ready.then(() => true)`);
    await wait(400);
    run.coarse = await k.run(`matchMedia("(pointer: coarse)").matches`);
    const pick = async (r, c) => {
      const p = await k.at(r, c);
      await input.tap(p.x, p.y);
      await k.until(`document.querySelector(${J(k.td(r, c))})?.getAttribute("aria-selected") === "true" && !!document.querySelector(${J(`${MAIN} .dlv-fill-handle`)})`, 15_000);
      await wait(150);
    };

    if (cell.input === "mouse") {
      // Shift+click: B3, then Shift+click D5 (forward), A2 (back past the anchor), D5 again (the same anchor).
      await pick(2, 1);
      const d5 = await k.at(4, 3);
      await input.tap(d5.x, d5.y, { shift: true });
      await wait(250);
      check("shift+click forward B3:D5", J(await k.selected()) === J(cellsOf(2, 1, 4, 3)), await k.selected());
      check("no text selected after Shift+click", (await k.textSel()) === "", await k.textSel());
      await shot("shift-click");
      const a2 = await k.at(1, 0);
      await input.tap(a2.x, a2.y, { shift: true });
      await wait(250);
      check("shift+click back A2:B3 (anchor B3 kept)", J(await k.selected()) === J(cellsOf(1, 0, 2, 1)), await k.selected());
      const again = await k.at(4, 3);
      await input.tap(again.x, again.y, { shift: true });
      await wait(250);
      check("shift+click again from the same anchor B3:D5", J(await k.selected()) === J(cellsOf(2, 1, 4, 3)), await k.selected());
      check("no text selected after three Shift+clicks", (await k.textSel()) === "", await k.textSel());
      // Shift+Arrow from B3: two right, one down.
      await pick(2, 1);
      for (const key of ["Shift+ArrowRight", "Shift+ArrowRight", "Shift+ArrowDown"]) {
        await page.keyboard.press(key);
        await wait(120);
      }
      check("shift+arrow B3:D4", J(await k.selected()) === J(cellsOf(2, 1, 3, 3)), await k.selected());
      await page.keyboard.press("Shift+ArrowLeft");
      await wait(120);
      check("shift+arrow back B3:C4", J(await k.selected()) === J(cellsOf(2, 1, 3, 2)), await k.selected());
    }

    const before = await k.scrolled();
    // One fill: the source picked, the handle dragged to `aim` (from the handle and the source's cells), read mid-drag
    // and after.
    const fill = async (way, src, target, value, aim) => {
      await pick(src[0], src[1]);
      const h = await k.handle();
      if (!h) return wrong(`${way}: no fill handle`);
      const to = await aim(h);
      const source = [`${src[0]}:${src[1]}`];
      const expectPreview = cellsOf(...target).filter((x) => !source.includes(x));
      const mid = await input.drag(h, to, async () => {
        const got = { preview: await k.preview(), selected: await k.selected(), text: await k.textSel() };
        if (way === "right" || way === "down") await shot(`fill-${way}-preview`);
        return got;
      });
      check(`fill ${way}: dashed target only on its axis`, J(mid.preview) === J(expectPreview), mid.preview);
      check(`fill ${way}: mid-drag selection is the source alone (no stray cells)`, J(mid.selected) === J(source), mid.selected);
      check(`fill ${way}: no text selected mid-drag`, mid.text === "", mid.text);
      const filled = expectPreview.map((x) => x.split(":").map(Number));
      const done = await k
        .until(`${J(filled)}.every(([r, c]) => (document.querySelector(${J(MAIN)} + ' td[data-cell="' + r + ':' + c + '"] .dlv-cell-v')?.textContent ?? "") === ${J(value)})`, 15_000)
        .then(() => true, () => false);
      const values = [];
      for (const [r, c] of filled) values.push(await k.value(r, c));
      check(`fill ${way}: values filled`, done, values);
      await wait(250);
      check(`fill ${way}: selection is the target exactly`, J(await k.selected()) === J(cellsOf(...target)), await k.selected());
      check(`fill ${way}: no text selected after`, (await k.textSel()) === "", await k.textSel());
      check(`fill ${way}: no dashed target left`, (await k.preview()).length === 0, await k.preview());
      if (way === "right" || way === "down") await shot(`fill-${way}-done`);
    };
    // Right from B3 to D3, the pointer a row low (8px under the corner) all the way, as a hand drifts.
    await fill("right", [2, 1], [2, 1, 2, 3], "5", async () => {
      const d = await k.box(2, 3);
      const h = await k.handle();
      return { x: d.x, y: h.y + 8 };
    });
    // Left from D6 to B6, the same drift down.
    await fill("left", [5, 3], [5, 1, 5, 3], "8", async () => {
      const b = await k.box(5, 1);
      const h = await k.handle();
      return { x: b.x, y: h.y + 8 };
    });
    if (cell.input === "mouse") {
      // A cell drag let go outside the grid (above it, over the tools): it must not still be under way for the fill.
      const a13 = await k.at(12, 0);
      const b13 = await k.box(12, 1);
      await page.mouse.move(a13.x, a13.y);
      await page.mouse.down();
      await page.mouse.move(b13.x, b13.y, { steps: 4 });
      const wrap = await k.run(`(() => { const b = document.querySelector(${J(`${MAIN} .dlv-grid-wrap`)}).getBoundingClientRect(); return { x: b.left + 20, y: Math.max(2, b.top - 24) }; })()`);
      await page.mouse.move(wrap.x, wrap.y, { steps: 4 });
      await page.mouse.up();
      await wait(250);
      // Straight on to the fill handle, no cell tapped between (Review 2 P2-3): were that drag still under way, the
      // cells the fill passes would be picked as it goes. Mid-drag the selection is the dragged range alone; Escape then
      // drops the fill, so nothing is written.
      const dragged = await k.selected();
      // The range the drag made (its path up over the cells to the tools stretches it from A13), whatever its far corner.
      const rc = dragged.map((x) => x.split(":").map(Number));
      const box = rc.length ? { r0: Math.min(...rc.map((x) => x[0])), r1: Math.max(...rc.map((x) => x[0])), c0: Math.min(...rc.map((x) => x[1])), c1: Math.max(...rc.map((x) => x[1])) } : null;
      check("a cell drag let go outside the grid keeps the range it made from A13", !!box && box.r1 === 12 && box.c0 === 0 && J(dragged) === J(cellsOf(box.r0, box.c0, box.r1, box.c1)), dragged);
      const below = box ? await k.at(box.r1 + 1, box.c1) : null;
      const h = await k.handle();
      if (!h || !box) wrong("released outside: no fill handle");
      else {
        // Straight down from the handle into the row under the range: a fill down, one row.
        await page.mouse.move(h.x, h.y);
        await page.mouse.down();
        for (let i = 1; i <= 8; i++) {
          await page.mouse.move(h.x, h.y + ((below.y - h.y) * i) / 8);
          await wait(16);
        }
        await wait(120);
        const mid = { selected: await k.selected(), preview: await k.preview(), text: await k.textSel() };
        await page.keyboard.press("Escape");
        await page.mouse.up();
        await wait(250);
        check("released outside, then the fill handle: mid-drag selection is the dragged range alone", J(mid.selected) === J(dragged), mid);
        check("released outside, then the fill handle: dashed target the next row only", J(mid.preview) === J(cellsOf(box.r1 + 1, box.c0, box.r1 + 1, box.c1)), mid.preview);
        check("released outside, then the fill handle: no text selected", mid.text === "", mid.text);
        check("released outside, then Escape: nothing written", (await k.value(13, 0)) === "End" && (await k.value(13, 1)) === "" && (await k.preview()).length === 0, [await k.value(13, 0), await k.value(13, 1)]);
        check("released outside, then Escape: the selection kept", J(await k.selected()) === J(dragged), await k.selected());
      }
    }
    // Down from B9 to B11, a little right of the column.
    await fill("down", [8, 1], [8, 1, 10, 1], "3", async () => {
      const b = await k.box(10, 1);
      const h = await k.handle();
      return { x: h.x + 10, y: b.y };
    });
    // Up from D13 to D11, inside the column.
    await fill("up", [12, 3], [10, 3, 12, 3], "4", async () => {
      const b = await k.box(10, 3);
      const h = await k.handle();
      return { x: h.x - 6, y: b.y };
    });
    const after = await k.scrolled();
    check("the page never scrolled (a finger's drag stays the fill's)", after.doc === before.doc && after.docX === before.docX, { before, after });
    check("no menu opened by a press or a drag", !after.menu, after);
    // WebKit's ResizeObserver loop notice is no error (the observers' late callbacks run on the next frame; nothing is
    // lost). Its warning of an `interactive-widget` viewport key is one: only Android is given it (boot-guard.js).
    const errors = said.filter((s) => !/\[network\]|Failed to load resource|ResizeObserver loop completed with undelivered notifications/.test(s));
    check("no errors on the console", errors.length === 0, errors.slice(0, 5));
  } catch (e) {
    wrong(`threw: ${String(e?.stack ?? e).slice(0, 1500)}`);
    await shot("threw").catch(() => {});
  } finally {
    notes.runs.push(run);
    console.log(`${tag}: coarse ${run.coarse}; ${run.checks.filter((c) => c.ok).length}/${run.checks.length} checks`);
    await ctx.close();
  }
}

/** The notice's foot after a cell edit waits: Send updates to thread against Dismiss, Start new thread and Comment. */
const FOOT = `(() => {
  const read = (el) => { if (!el) return null; const cs = getComputedStyle(el); const r = el.getBoundingClientRect(); const items = [...el.childNodes].filter((n) => n.nodeType === 1 ? getComputedStyle(n).display !== "none" : n.nodeType === 3 && n.textContent.trim() !== "").length; return { text: (el.getAttribute("aria-label") || el.textContent).trim(), shown: el.innerText.replace(/\\s+/g, " ").trim(), items, h: Math.round(r.height * 10) / 10, mid: Math.round((r.top + r.height / 2) * 10) / 10, radius: cs.borderTopLeftRadius, pl: cs.paddingLeft, pr: cs.paddingRight, fs: cs.fontSize, fw: cs.fontWeight, ff: cs.fontFamily, bg: cs.backgroundColor, color: cs.color }; };
  const scope = document.querySelector(".akn-focus");
  const seen = (b) => !!b.offsetParent && !b.closest("[inert]");
  const send = [...scope.querySelectorAll(".dlv-tray-foot .dlv-btn.is-primary")].find(seen);
  const acts = [...scope.querySelectorAll(".akn-actions button")].filter(seen);
  return { host: !!scope.querySelector(".dlv-host-foot.has-tray"), coarse: matchMedia("(pointer: coarse)").matches, frame: document.documentElement.dataset.uAt ?? null, send: read(send), acts: acts.map(read) };
})()`;

async function noticeRun({ browser, engine, port, hub, project, cell, mode, theme }) {
  const tag = `${engine}-${cell.name}-${theme}`;
  const wrong = (what) => notes.wrong.push(`${tag} notice: ${what}`);
  const stamp = Date.now().toString(36);
  const title = `Notice ${tag} ${stamp}`;
  cmd(hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === title)?.id;
  const deliverable = registerKept(hub, { project, thread, name: `Budget ${cell.name} ${theme}.xlsx`, mime: XLSX, bytes: workbook([["Region", "Budget"], ["Gulf", 40000], ["Levant", 25000]]) });
  const got = hubRead(hub, "deliverables.get", { deliverable });
  const head = got?.head?.id ?? got?.deliverable?.head_revision;
  const key = `sf-${stamp}-${tag}`;
  const posted = cmd(hub, "notice.post", { text: `The budget for review (${tag}).`, key, project, thread }, thread);
  const notice = J(posted).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(hub, "notice").find((n) => String(n.key ?? "").endsWith(key))?.id;
  cmd(hub, "deliverable.pin", { notice, deliverables: [{ deliverable, revision: head }] });
  const { ctx, page } = await openApp(browser, port, cell, mode);
  const scope = ".akn-focus section.dlv";
  const k = kit(page, scope);
  const input = inputFor(page, engine, cell, engine === "chromium" ? await ctx.newCDPSession(page) : null);
  const row = { tag, engine, cell: cell.name, theme, expanded: false, idle: null, column: null, foot: null, faults: [] };
  const fault = (s) => row.faults.push(s);
  const sendShown = `[...document.querySelectorAll('.akn-focus .dlv-tray-foot .dlv-btn.is-primary')].some((b) => b.offsetParent)`;
  // One cell edited and left unsaved: the tray's Send waits beside the notice's actions.
  const edit = async (r, value) => {
    const p = await k.at(r, 1);
    await input.tap(p.x, p.y);
    await k.until(`document.querySelector(${J(`${scope} td[data-cell="${r}:1"]`)})?.getAttribute("aria-selected") === "true"`, 15_000);
    await page.keyboard.type(value);
    await page.keyboard.press("Enter");
  };
  // The foot read in one view: Send against the notice's actions.
  const footIn = (view, f) => {
    if (!f.send) return fault(`${view}: no Send updates to thread drawn`);
    const names = f.acts.map((a) => a.text);
    for (const want of ["Dismiss", "Start new thread"]) if (!names.includes(want)) fault(`${view}: no ${want} beside it: ${J(names)}`);
    for (const a of f.acts) {
      for (const prop of ["radius", "pl", "pr", "fs", "fw", "ff"]) if (a[prop] !== f.send[prop]) fault(`${view}: ${prop}: Send ${f.send[prop]} vs ${a.text} ${a[prop]}`);
      if (Math.abs(a.h - f.send.h) > 0.5) fault(`${view}: height: Send ${f.send.h} vs ${a.text} ${a.h}`);
      if (Math.abs(a.mid - f.send.mid) < f.send.h / 2 && Math.abs(a.mid - f.send.mid) > 1) fault(`${view}: not on one line with ${a.text}: ${f.send.mid} vs ${a.mid}`);
      if (a.bg === f.send.bg) fault(`${view}: ${a.text} also carries the primary fill (${a.bg}): Dismiss not stepped back`);
    }
    const fills = new Set(f.acts.map((a) => a.bg));
    if (fills.size > 1) fault(`${view}: the notice's actions differ in fill: ${J(f.acts.map((a) => [a.text, a.bg]))}`);
    if (f.send.radius !== "999px") fault(`${view}: Send is not a pill: ${f.send.radius}`);
    // A finger's 44px, and the phone's frame's (a narrow window with a mouse) as its footer buttons are there.
    const want = f.coarse || f.frame === "phone" ? 44 : 32;
    if (Math.abs(f.send.h - want) > 0.5) fault(`${view}: Send ${f.send.h}px tall, not ${want} (coarse ${f.coarse}, frame ${f.frame})`);
    // Its words one run: a flex gap never opens inside "Send updates to thread" (V1).
    if (f.send.items !== 1) fault(`${view}: Send's words are ${f.send.items} flex items (a gap opens between them)`);
    if (!/^(Send updates to thread|Send updates)$/.test(f.send.shown)) fault(`${view}: Send reads "${f.send.shown}"`);
  };
  try {
    await k.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(notice)} } })`);
    await k.until(`!!document.querySelector(${J(`${scope} td[data-cell="1:1"]`)})`, 30_000);
    await wait(400);
    // Nothing waits: Dismiss is the notice's one primary, filled.
    const idle = await k.run(FOOT);
    row.idle = idle;
    const dismiss = idle.acts.find((a) => a.text === "Dismiss");
    const start = idle.acts.find((a) => a.text === "Start new thread");
    if (idle.send) fault("idle: a Send drawn with nothing waiting");
    if (!dismiss || !start || dismiss.bg === start.bg) fault(`idle: Dismiss is not the filled primary: ${J(idle.acts.map((a) => [a.text, a.bg]))}`);
    // The notice's column first (the tray under the file, or above the actions on a phone).
    await edit(1, "41000");
    await k.until(sendShown, 20_000);
    await wait(500);
    row.column = await k.run(FOOT);
    if (row.column.host) fault("column: read in the Expanded foot, not the column");
    footIn("column", row.column);
    await page.screenshot({ path: join(out, `${tag}-notice-column.png`) });
    // Then Expanded where the file offers it (its own foot then carries the notice's actions).
    if (await k.run(`!!document.querySelector('.akn-focus .dlv-expand')`)) {
      await k.run(`(document.querySelector('.akn-focus .dlv-expand').click(), true)`);
      row.expanded = await k.until(`!!document.querySelector('.akn-focus .dlv-host-foot')`, 10_000).then(() => true, () => false);
      await k.until(`!!document.querySelector(${J(`${scope} td[data-cell="1:1"]`)})`, 15_000);
      // The edit still waits; should the file have been opened afresh, a second one brings the tray back.
      if (!(await k.until(sendShown, 5_000).then(() => true, () => false))) {
        await edit(2, "26000");
        await k.until(sendShown, 20_000);
      }
      await wait(500);
      row.foot = await k.run(FOOT);
      if (!row.foot.host) fault("expanded: the tray is not in the file's own foot");
      footIn("expanded", row.foot);
      await page.screenshot({ path: join(out, `${tag}-notice-expanded.png`) });
    } else if (cell.width > 600) {
      fault("no Expanded offered on a desk-sized notice");
    }
  } catch (e) {
    row.faults.push(`threw: ${String(e?.stack ?? e).slice(0, 1500)}`);
    await page.screenshot({ path: join(out, `${tag}-notice-threw.png`) }).catch(() => {});
  } finally {
    for (const f of row.faults) wrong(f);
    notes.notice.push(row);
    console.log(`${tag} notice: column + expanded ${row.expanded}; ${row.faults.length ? `FAULTS ${J(row.faults)}` : "foot matches"}`);
    await ctx.close();
  }
}

let demo, dir, tmp;
const browsers = [];
try {
  const { mod, version } = await playwright();
  notes.playwright = version;
  tmp = ephemeralTmpdir();
  dir = mkdtempSync(join(tmp, "pill-sheet-fill-"));
  demo = spawn(process.execPath, [resolve(here, "../demo/run.mjs"), "--port", "0", "--dir", dir, "--threads", "0", "--quiet"], { env: demoEnv(tmp), stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  const port = await new Promise((res, rej) => {
    let text = "";
    demo.stdout.on("data", (d) => {
      text += d;
      const p = parseAppPort(text);
      if (p) res(p);
    });
    demo.on("error", rej);
    demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-2000)}`)));
    setTimeout(() => rej(new Error(`the demo said no port in 90s: ${log.slice(-2000)}`)), 90_000);
  });
  const hub = join(dir, "hub");
  const project = JSON.parse(readFileSync(join(dir, "seeded.json"), "utf8")).projects[0];
  for (const engine of ENGINES) {
    const browser = await mod[engine].launch();
    browsers.push(browser);
    notes.engines[engine] = browser.version();
    for (const cell of CELLS.filter((c) => !c.noticeOnly)) for (const { mode, theme } of THEMES) await sheetRun({ browser, engine, port, hub, project, cell, mode, theme });
    for (const cell of CELLS) for (const { mode, theme } of THEMES) await noticeRun({ browser, engine, port, hub, project, cell, mode, theme });
  }
} catch (e) {
  notes.wrong.push(`threw: ${String(e?.stack ?? e).slice(0, 2000)}`);
} finally {
  for (const b of browsers) await b.close().catch(() => {});
  if (demo && demo.exitCode === null) {
    demo.kill("SIGTERM");
    await wait(1500);
  }
  writeFileSync(join(out, "notes.json"), J(notes, null, 2) + "\n");
  if (dir) rmSync(dir, { recursive: true, force: true });
}
const total = notes.runs.reduce((n, r) => n + r.checks.length, 0);
const passed = notes.runs.reduce((n, r) => n + r.checks.filter((c) => c.ok).length, 0);
console.log(`sheet checks ${passed}/${total}; notice runs ${notes.notice.filter((n) => !n.faults.length).length}/${notes.notice.length} clean; engines ${J(notes.engines)}`);
if (notes.wrong.length) console.log(`WRONG:\n${notes.wrong.join("\n")}`);
process.exit(notes.wrong.length ? 1 : 0);
