// The sidebar's header fits its column at every width the column takes near its narrowest, and on a wide window at the
// wider ones up to the widest a drag goes (the responsive defaults among them), for a mouse and a finger, in Dark and
// Light, on a desktop and a tablet, with screens behind it (no Back is drawn for them: the way up is each screen's trail):
// the lockup (or, where it does not fit, the buddy alone), Search and New thread all end inside the
// column, before a finger's strip and the main pane, each wholly its own to a pointer, and the main pane's first control
// beside them (the Board's, at the main pane's very edge) wholly its own too. The row never moves as the lockup gives
// way. There is no Back and no Forward button, and no count beside search (#45478): the header draws none even while Personal & Home
// has an open ask (the seeded "Which brunch place?").
// Widths are swept by setting the column's `--col-w` directly: layout only, measured in the page. Real drags, clicks and
// taps at the narrowest column follow.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { execFileSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, synced } from "./browser.mjs";
import { HC, near, pixels, rgb } from "./forced-colors-pixels.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Personal & Home's own open asks, read from the hub (demo/seed.mjs's "Which brunch place?" among them): the header
// once counted these beside search, and draws nothing for them now (#45478).
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const homeAsks = (hub) => {
  const threads = new Map(rows(hub, "thread").map((t) => [t.id, t]));
  return rows(hub, "ask").filter((a) => a.state === "open" && !a.project && threads.has(a.thread) && !threads.get(a.thread).project && threads.get(a.thread).origin?.kind !== "channel");
};

const SPLIT = `document.querySelector('.app.r27 > .sb-split')`;
// New thread, or New discussion in a project: the header's last button.
const NEW = `document.querySelector('.app.r27 > .sh > .tn:not([aria-label=Search])')`;
// The count beside search that the header no longer draws (#45478): never anywhere in the header.
const NP = `document.querySelector('.app.r27 > .sh .np')`;
const BOARD_BTN = `document.querySelector('.app.r27 > .main .ab-bar button')`;
const COL_W = `Math.round(document.querySelector('.app.r27 > .col')?.getBoundingClientRect().width ?? 0)`;
const RECT = (el) => `(() => { const r = (${el}).getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom }; })()`;
const mid = (r) => [(r.left + r.right) / 2, (r.top + r.bottom) / 2];

/**
 * In the page: for each column width, where the header's parts sit, whether the lockup or the buddy shows, whether any
 * count is drawn in the header, and every point of the header's controls and the main pane's first control that a
 * pointer would give to something else. Puts the width back as it was.
 */
const SWEEP = (widths, coarse) => `(async () => {
  const app = document.querySelector('.app.r27');
  const sh = app.querySelector(':scope > .sh');
  const keep = app.style.getPropertyValue('--col-w');
  const mode = document.documentElement.dataset.mode;
  const name = (el) => el ? (el.getAttribute('aria-label') || el.tagName.toLowerCase() + '.' + el.className) : null;
  const box = (el) => { const r = el.getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height }; };
  // Every point of a control's middle line, and of its top and bottom lines between its rounded ends, that reaches
  // something else.
  const lost = (el) => {
    const b = el.getBoundingClientRect();
    const r = Math.min(parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0, b.height / 2);
    const out = [];
    for (let x = Math.ceil(b.left); x < b.right; x += 1) {
      for (const y of x >= b.left + r && x <= b.right - r ? [b.top + 2, b.top + b.height / 2, b.bottom - 2] : [b.top + b.height / 2]) {
        const hit = document.elementFromPoint(x, y);
        if (!hit || !el.contains(hit)) out.push([x, Math.round(y), name(hit)]);
      }
    }
    return out;
  };
  const rows = [];
  try {
    for (const w of ${J(widths)}) {
      // The header's steps are read from its width as tokens, written before the next frame is drawn (shell/viewport.ts
      // watchPane, waves/active #30331): each width is read as it is drawn, two frames after it is set.
      app.style.setProperty('--col-w', w + 'px');
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const wmk = sh.querySelector(':scope > .wmk');
      const search = sh.querySelector(':scope > [aria-label=Search]');
      const add = sh.querySelector(':scope > .tn:not([aria-label=Search])');
      const board = app.querySelector(':scope > .main .ab-bar button');
      const svgs = [...wmk.querySelectorAll(':scope > svg')];
      const shown = svgs.map((s) => getComputedStyle(s).display !== 'none');
      const buddy = getComputedStyle(wmk, '::before');
      const cs = getComputedStyle(sh);
      rows.push({
        w,
        np: !!sh.querySelector('.np'),
        col: box(app.querySelector(':scope > .col')),
        main: box(app.querySelector(':scope > :is(.main,.th)')),
        split: box(app.querySelector(':scope > .sb-split')),
        sh: box(sh),
        room: sh.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight),
        parts: [['lockup', wmk], ['Search', search], ['New thread', add]].map(([n, el]) => [n, box(el)]),
        history: !!sh.querySelector(':scope > .sh-nav, :scope [aria-label^=Forward], :scope [aria-label^=Back]'),
        shown,
        buddy: buddy.content === 'none' ? null : { width: parseFloat(buddy.width), height: parseFloat(buddy.height), image: buddy.backgroundImage.slice(0, 22) },
        lost: { lockup: lost(wmk), Search: lost(search), 'New thread': lost(add), board: board ? lost(board) : null },
      });
    }
  } finally {
    if (keep) app.style.setProperty('--col-w', keep); else app.style.removeProperty('--col-w');
  }
  return { mode, rows };
})()`;

/** The row's width below which the buddy stands for the lockup (sidebar-ux.css): a mouse's buttons 32, a finger's 44. */
const lockupNeed = (coarse) => (coarse ? 236 : 212);

/** Asserts every row of a sweep: see the file's header. `def`: the window's default column. */
function checkSweep(sweep, { coarse, def, what }) {
  assert.equal(sweep.error, undefined, `${what}: ${sweep.error}`);
  const { mode, rows } = sweep;
  const at = (r) => `${what} ${mode}, column ${r.w}px`;
  const heights = new Set(rows.map((r) => Math.round(r.sh.height * 100)));
  const tops = new Set(rows.map((r) => Math.round(r.col.top * 100)));
  assert.equal(heights.size, 1, `${what} ${mode}: the header row keeps one height as the lockup gives way: ${J([...heights])}`);
  assert.equal(tops.size, 1, `${what} ${mode}: the column below it never moves: ${J([...tops])}`);
  for (const r of rows) {
    const where = at(r);
    // No count in the header, even with Personal & Home's open ask (#45478).
    assert.equal(r.np, false, `${where}: no count in the header`);
    assert.ok(Math.abs(r.col.width - r.w) < 0.5, `${where}: the column is drawn at its width: ${J(r.col)}`);
    // Inside the column, before the main pane, and before a finger's strip (a mouse's sits over New thread's last 6px,
    // under it: the hit test below says whose they are).
    const end = Math.min(r.col.right, r.main.left, coarse ? r.split.left : Infinity);
    let prev = r.sh.left;
    for (const [n, b] of r.parts) {
      assert.ok(b.left >= prev - 0.5, `${where}: ${n} starts after what is before it (${b.left} < ${prev}): ${J(r.parts)}`);
      assert.ok(b.right <= end + 0.5, `${where}: ${n} ends inside the column, by ${end} (${b.right}): ${J({ col: r.col, main: r.main, split: r.split })}`);
      prev = b.right;
    }
    assert.equal(r.history, false, `${where}: no Back, no Forward button`);
    // One drawing: the mode's lockup, or the buddy alone at the lockup's height, and the buddy only where the lockup
    // has no room.
    const need = lockupNeed(coarse);
    assert.equal(!!r.buddy, r.room < need, `${where}: the buddy exactly where the lockup has no room (${r.room}px of ${need})`);
    if (r.buddy) {
      assert.deepEqual(r.shown, [false, false], `${where}: with the buddy, neither lockup drawing shows`);
      assert.ok(r.buddy.width === 32 && Math.abs(r.buddy.height - LOCKUP_H) < 0.01, `${where}: the buddy is 32px wide at the lockup's height: ${J(r.buddy)}`);
      assert.match(r.buddy.image, /^url\(/, `${where}: the buddy is drawn`);
    } else {
      assert.deepEqual(r.shown, mode === "paper" ? [false, true] : [true, false], `${where}: the ${mode} lockup alone`);
    }
    for (const [n, out] of Object.entries(r.lost)) {
      if (out === null) continue;
      assert.deepEqual(out.slice(0, 12), [], `${where}: points of ${n} reached something else (${out.length} in all)`);
    }
  }
  // The full lockup wherever the row has room for it, and such widths swept.
  const most = lockupNeed(coarse);
  const wide = rows.filter((r) => r.room >= most);
  assert.ok(wide.length >= 4, `${what} ${mode}: some column wide enough for the lockup is swept`);
  assert.ok(wide.every((r) => !r.buddy), `${what} ${mode}: the lockup from ${most}px: ${J(wide.filter((r) => r.buddy).map((r) => r.w))}`);
  assert.equal(rows.filter((r) => r.w === def).length, 1, `${what} ${mode}: the default column ${def}px swept`);
  // The narrowest column a drag gives is swept (each part inside it: the loop above).
  assert.ok(rows.some((r) => r.w === 180), `${what} ${mode}: the narrowest column, 180px, swept`);
  return rows;
}

async function coarsen(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}
const touch = (app, type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
const mouse = (app, type, [x, y], buttons = 0) => app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, clickCount: type === "mouseMoved" ? 0 : 1 });

/** Keeps what each pointerdown and click reached: New thread, the board's first button, the edge, or something else. */
const LOG = `(() => {
  const names = [['.sh > .tn:not([aria-label=Search])', 'new'], ['.main .ab-bar button', 'board'], ['.sb-split', 'split']];
  const name = (t) => (t instanceof Element ? (names.find(([s]) => t.closest(s))?.[1] ?? t.tagName.toLowerCase() + '.' + t.className) : String(t));
  window.__hit = [];
  if (!window.__hitOn) for (const type of ['pointerdown', 'click']) document.addEventListener(type, (e) => window.__hit.push([type, name(e.target)]), { capture: true });
  window.__hitOn = true;
  return true;
})()`;

/** The column to `to` px by its edge: a mouse's drag, or a finger's swipe held still before it lifts. */
async function narrow(app, coarse, to) {
  const s = await app.run(RECT(SPLIT));
  const from = [(s.left + s.right) / 2, 300];
  const dx = to - (await app.run(COL_W));
  if (coarse) {
    await touch(app, "touchStart", ...from);
    for (let i = 1; i <= 10; i++) {
      await touch(app, "touchMove", from[0] + (dx * i) / 10, from[1]);
      await sleep(16);
    }
    await sleep(120);
    await touch(app, "touchEnd");
  } else {
    await mouse(app, "mouseMoved", from);
    await mouse(app, "mousePressed", from, 1);
    for (let i = 1; i <= 10; i++) await mouse(app, "mouseMoved", [from[0] + (dx * i) / 10, from[1]], 1);
    await mouse(app, "mouseReleased", [from[0] + dx, from[1]]);
  }
  await app.until(`${COL_W} === ${to}`);
  await app.until(`document.documentElement.dataset.resizing === undefined`, 5_000);
}

/** A pointer's press and release at a point: what each pointerdown and click reached. */
async function press(app, coarse, [x, y]) {
  await app.run(`(window.__hit = [], true)`);
  if (coarse) {
    await touch(app, "touchStart", x, y);
    await sleep(30);
    await touch(app, "touchEnd");
  } else {
    await mouse(app, "mouseMoved", [x, y]);
    await mouse(app, "mousePressed", [x, y], 1);
    await mouse(app, "mouseReleased", [x, y]);
  }
  await app.until(`window.__hit.some(([t]) => t === 'click')`, 3_000).catch(() => null);
  await sleep(150);
  return app.run(`window.__hit`);
}

/**
 * The middle line of every drawn control in the sidebar's header and in the first row of the board's bar beside it
 * (its buttons and the Stream/Inspect pill's segments): `[name, y]` each.
 */
const LINE = `(() => {
  const shown = (e) => e.getClientRects().length > 0 && getComputedStyle(e).display !== 'none' && getComputedStyle(e).visibility !== 'hidden';
  const mid = (e) => { const r = e.getBoundingClientRect(); return Math.round(((r.top + r.bottom) / 2) * 10) / 10; };
  const name = (e) => e.getAttribute('aria-label') || e.textContent.trim() || e.className;
  const sh = [...document.querySelectorAll('.app.r27 > .sh > button')].filter(shown);
  const bar = document.querySelector('.app.r27 > .main .ab-bar');
  const top = bar ? bar.getBoundingClientRect().top : 0;
  const ctl = bar ? [...bar.querySelectorAll('button, [data-slot=segmented-control-item]')].filter(shown).filter((e) => e.getBoundingClientRect().top < top + 46) : [];
  return { sh: sh.map((e) => [name(e), mid(e)]), bar: ctl.map((e) => [name(e), mid(e)]) };
})()`;

/** The lockup's height at its 120px width (its drawing is 1011.07 by 331.4). */
const LOCKUP_H = (120 * 331.4) / 1011.07;
const WIDTHS = Array.from({ length: 81 }, (_, i) => 180 + i);
/**
 * The wider columns a window `width` wide gives: from the 1440 window's default (288) to the widest the window lets a
 * drag go, up to `MAX_COL_W` (560; sidebarResize.ts maxSidebarWidth), every 4px and the widest itself. The responsive
 * defaults (288 to 480) are among them: 288 to 560 at 1440, 288 to 406 on the 834 tablet (its gaps keep more room).
 */
const WIDE = (width, gap) => {
  const max = Math.min(560, width - (52 + 2 * gap + 16) - 320);
  if (max < 288) return [];
  const ws = Array.from({ length: Math.floor((max - 288) / 4) + 1 }, (_, i) => 288 + 4 * i);
  return ws.at(-1) === max ? ws : [...ws, max];
};

// 1440 has no gap between the column and the main pane; 834 has the tablet's 20px one. `def`: the column's default
// there, a fifth of the window, never under 232 (sidebarResize.ts defaultSidebarWidth).
for (const [width, height, gap, def] of [[1440, 900, 0, 288], [834, 1194, 20, 232]]) {
  for (const coarse of [false, true]) {
    const pointer = coarse ? "coarse" : "fine";
    const wide = WIDE(width, gap);
    const span = wide.length ? ` and ${wide[0]} to ${wide.at(-1)}px` : "";
    test(`${pointer} pointer at ${width}x${height}: the header fits the column from 180 to 260px${span}, with no count beside search even with a Personal & Home ask open, Dark and Light`, async (t) => {
      const app = await openApp({ width, height, signal: t.signal });
      try {
        if (coarse) await coarsen(app);
        assert.equal(await app.run(`matchMedia('(pointer:coarse)').matches`), coarse);
        const project = app.world.projects[0];
        const base = (await app.run(`location.origin`)) + "/";
        let load = 0;
        // Personal & Home has an open ask (the hub holds it, and the page has it: a header that drew a count would have
        // drawn it by then), and the header draws no count for it, at Home either.
        const asks = homeAsks(app.hub);
        assert.ok(asks.length > 0, "Personal & Home has an open ask");
        const askId = asks[0].id;
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
        await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
        await app.until(`!!${NEW}`, 20_000);
        await synced(app, askId, { kind: "ask" });
        assert.equal(await app.run(`!${NP}`), true, "no count beside search with Personal & Home's ask open");
        for (const mode of ["ink", "paper"]) {
          // A fresh load each time (its own address), the board opened from Home, which leaves Home behind it.
          await app.send("Page.navigate", { url: `${base}?${mode === "paper" ? "mode=paper&" : ""}h=${++load}#/` });
          await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "board" } })`);
          await app.until(`!!${SPLIT} && !!${NEW} && !!${BOARD_BTN}`, 20_000);
          await synced(app, askId, { kind: "ask" });
          assert.equal(await app.run(`!${NP}`), true, `${mode}: no count beside search once the ask is on the page`);
          const sweep = await app.run(SWEEP([...WIDTHS, ...wide], coarse));
          const rows = checkSweep(sweep, { coarse, def, what: `${pointer} ${width}` });
          // The responsive defaults up to the widest a drag goes, every one swept.
          assert.equal(sweep.rows.filter((r) => r.w >= 288).length, wide.length, `${pointer} ${width}: every wide column swept`);
          assert.equal(await app.run(COL_W), def, "the sweep put the width back");
          // The defaults the spec names (#35548): at 1440 with a mouse and on the 834 tablet under a finger, the lockup
          // beside search.
          const named = rows.find((r) => r.w === def);
          if ((width === 1440 && !coarse) || (width === 834 && coarse)) assert.ok(!named.buddy, `${width} ${pointer} default: the lockup beside search`);

          // One line across the divider (#35548 sign-off): every drawn control of the sidebar's header and of the
          // board's bar's first row stands on the same middle line, within a pixel, at the default column.
          const line = await app.run(LINE);
          assert.ok(line.sh.length >= 2 && line.bar.length >= 1, `${pointer} ${width} ${mode}: the header's and the bar's controls measured: ${J(line)}`);
          const mids = [...line.sh, ...line.bar].map(([, y]) => y);
          assert.ok(Math.max(...mids) - Math.min(...mids) <= 1, `${pointer} ${width} ${mode}: the header's and the board bar's controls on one middle line: ${J(line)}`);

          if (process.env.SB_HEADER_SHOTS) {
            // The whole top line, the sidebar's header and the board's bar beside it, at the default column.
            const full = await app.send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width, height: 64, scale: 1 } });
            await writeFile(join(process.env.SB_HEADER_SHOTS, `fullbar-${pointer}-${width}-${mode}.png`), Buffer.from(full.data, "base64"));
            // Evidence for the eye: the header and the main pane's edge, at the narrowest and the default widths.
            for (const w of [180, 188, 216, 232, 244, 260, def]) {
              await app.run(`(document.querySelector('.app.r27').style.setProperty('--col-w', '${w}px'), true)`);
              await sleep(100);
              const g = await app.send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: 52 + gap + w + 96, height: 64, scale: 1 } });
              await writeFile(join(process.env.SB_HEADER_SHOTS, `${pointer}-${width}-${mode}-col${w}.png`), Buffer.from(g.data, "base64"));
            }
            await app.run(`(document.querySelector('.app.r27').style.removeProperty('--col-w'), true)`);
          }
        }

        // For real, in Dark: the column dragged to its narrowest, no count beside search. A press on New thread's
        // last pixels (a mouse's strip lies over them) and on its middle is New thread's; a press on the board's first
        // button's first pixels (the main pane's edge) is the board's; and no resize begins.
        await app.send("Page.navigate", { url: `${base}?h=${++load}#/` });
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === 'ink'`, 30_000);
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "board" } })`);
        await app.until(`!!${SPLIT} && !!${NEW} && !!${BOARD_BTN}`, 20_000);
        await synced(app, askId, { kind: "ask" });
        assert.equal(await app.run(`!${NP}`), true, "no count beside search once the ask is on the page");
        await app.run(LOG);
        await narrow(app, coarse, 180);
        const geo = await app.run(`({ add: ${RECT(NEW)}, board: ${RECT(BOARD_BTN)}, split: ${RECT(SPLIT)}, col: ${RECT(`document.querySelector('.app.r27 > .col')`)} })`);
        assert.ok(geo.add.right <= geo.col.right + 0.5, `New thread ends inside the column at 180: ${J(geo)}`);
        const boardHits = await press(app, coarse, [geo.board.left + 2, (geo.board.top + geo.board.bottom) / 2]);
        assert.ok(boardHits.length > 0 && boardHits.every(([, t]) => t === "board"), `a press on the board's first button's edge is the board's: ${J(boardHits)}`);
        assert.equal(await app.run(`document.documentElement.dataset.resizing ?? null`), null, "no resize began");
        assert.equal(await app.run(COL_W), 180);
        if (await app.run(`${BOARD_BTN}.getAttribute('aria-expanded') !== null`)) await app.run(`(${BOARD_BTN}.click(), true)`);
        // A loaded machine sometimes gives a touch no click: a press that reached New thread alone is pressed again, up
        // to three times, and one of them must click it.
        const at = coarse ? mid(geo.add) : [geo.add.right - 2, (geo.add.top + geo.add.bottom) / 2];
        const tries = [];
        for (let i = 0; i < 3 && !tries.at(-1)?.some(([t]) => t === "click"); i++) {
          tries.push(await press(app, coarse, at));
          assert.ok(tries.at(-1).length > 0 && tries.at(-1).every(([, t]) => t === "new"), `a press on New thread at ${J(at)} is all New thread's: ${J(tries)}`);
        }
        assert.deepEqual(tries.at(-1), [["pointerdown", "new"], ["click", "new"]], `the press on New thread at its narrowest: ${J(tries)}`);
        assert.equal(await app.run(`document.documentElement.dataset.resizing ?? null`), null, "no resize began");
        await app.until(`location.hash.includes('new')`, 5_000);
        assert.equal(await app.run(COL_W), 180, "the column stays at its narrowest");
      } finally {
        await app.close();
      }
    });
  }
}

// A phone by touch (#35548 Round 2): the board's bar is the phone's pane bar (`--u-bar` and its 1px rule, 53), every
// control of it on its middle line, Dark and Light; with SB_HEADER_SHOTS, the whole top line as evidence.
test("a phone by touch, 390x844: the board's bar is the pane's bar, its controls on its middle line, Dark and Light", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await coarsen(app);
    const project = app.world.projects[0];
    const base = (await app.run(`location.origin`)) + "/";
    let load = 0;
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: `${base}?${mode === "paper" ? "mode=paper&" : ""}h=phone${++load}#/` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "board" } })`);
      await app.until(`!!document.querySelector('.s10m .ab-bar button') && document.querySelectorAll('.s10m .ab-log .ab-row').length > 0`, 20_000);
      await sleep(300);
      const b = await app.run(`(() => {
        const bar = document.querySelector('.s10m .ab-bar'), br = bar.getBoundingClientRect();
        const ubar = parseFloat(getComputedStyle(bar).getPropertyValue('--u-bar'));
        const mid = (br.top + br.bottom) / 2;
        const kids = [...bar.querySelectorAll('button, [data-slot=segmented-control-item]')].filter((e) => e.getClientRects().length > 0);
        return { h: Math.round(br.height * 10) / 10, ubar, bottom: br.bottom, off: kids.map((e) => { const r = e.getBoundingClientRect(); return [e.getAttribute('aria-label') || e.textContent.trim(), Math.round(((r.top + r.bottom) / 2 - mid) * 10) / 10]; }) };
      })()`);
      assert.equal(b.ubar, 52, `${mode}: a phone's pane bar token: ${J(b)}`);
      assert.equal(b.h, b.ubar + 1, `${mode}: the board's bar is the pane's bar, 53: ${J(b)}`);
      assert.ok(b.off.length >= 2 && b.off.every(([, d]) => Math.abs(d) <= 1), `${mode}: every control of the bar on its middle line: ${J(b)}`);
      if (process.env.SB_HEADER_SHOTS) {
        const g = await app.send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: 390, height: Math.ceil(b.bottom) + 24, scale: 1 } });
        await writeFile(join(process.env.SB_HEADER_SHOTS, `fullbar-phone-390-${mode}.png`), Buffer.from(g.data, "base64"));
      }
    }
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ a finger's 36px circles in their 44px boxes, and
// Settings' search in the narrowest column (itm_01MAGGBYSWC69XRW15JED01DS9, waves/active #89335)

const sheet = (file) => readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/design", file), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

test("the sheets: a finger's head buttons keep a clear 4px edge, High Contrast's too, off the phone; a search's words end in an ellipsis", () => {
  const css = sheet("sidebar-ux.css");
  assert.match(css, /@media \(pointer:coarse\)\{[^@]*\.bd \.app\.r27:not\(\.phn\)>\.sh \.ib\{--u-clear:4px;box-sizing:border-box;width:44px;height:44px;border:4px solid transparent;background-clip:padding-box\}/);
  const forced = /@media \(pointer:coarse\) and \(forced-colors:active\)\{\s*\.bd \.app\.r27:not\(\.phn\)>\.sh \.ib\{([^}]*)\}/.exec(css)?.[1] ?? "";
  assert.match(forced, /forced-color-adjust:none/);
  assert.match(forced, /box-shadow:inset 0 0 0 1px ButtonBorder/);
  assert.doesNotMatch(forced, /outline|(?:^|;)border/);
  const kit = sheet("unified.css");
  for (const sel of ["\\.u-search-in", "\\.u-search-in::placeholder"]) assert.match(kit, new RegExp(`\\n${sel} \\{[^}]*text-overflow: ellipsis;`), sel);
});

test("the sheets: the board's bar draws its controls 36 in their 44 under a finger, off the phone; High Contrast keeps the edge clear and rings the keyboard's inside it", () => {
  const css = sheet("app.css"), bar = ".bd .app.r27:not(.phn) .s10m .ab-bar ";
  const has = (text, what) => assert.ok(css.includes(text), what);
  has(`${bar}.ab-ib{box-sizing:border-box;border:4px solid transparent;background-clip:padding-box}`, "an icon button");
  has(`${bar}:is(.ab-btn,.ab-seg){box-sizing:border-box;height:44px;border:0 solid transparent;border-block-width:4px;border-radius:18px/22px;background-clip:padding-box}`, "Channel, and the pill's track");
  has(`${bar}.ab-seg>[data-slot=segmented-control-item]{box-sizing:border-box;height:44px;margin-block:-4px;border:2px solid transparent;border-block-width:6px;border-radius:18px/22px;background-clip:padding-box}`, "a choice");
  // High Contrast: the track's hairline and its choice are said here, the two buttons' by the shared rule for what a later
  // screen draws (high-contrast-later.css). Neither takes a border or an outline: the clear edge and the ring are as they were.
  const track = /@media \(forced-colors: active\) \{\s*(\.s10m \.ab-seg\{[\s\S]*?)\n\}/.exec(css)?.[1] ?? "";
  assert.match(track, /^\.s10m \.ab-seg\{forced-color-adjust:none;[^}]*box-shadow:inset 0 0 0 1px ButtonBorder\}/);
  assert.match(track, /\[aria-checked=true\][^{]*\{background-color:Highlight!important;color:HighlightText!important\}/);
  const [, list, shared] = /@scope \(:is\(([^)]*)\)[^{]*\{([\s\S]*?)\n  \}\n/.exec(sheet("high-contrast-later.css")) ?? [];
  for (const one of [".ab-ib", ".ab-btn"]) assert.ok(list?.split(", ").includes(one), `${one} is in the shared rule`);
  assert.match(shared, /forced-color-adjust: none;/);
  assert.match(shared, /box-shadow: inset 0 0 0 1px var\(--_line\) !important;/);
  for (const forced of [track, shared]) assert.doesNotMatch(forced, /outline|[;{\s]border/);
});

/** The head's buttons: the box a press takes, the circle painted in it, and what the pointer has done to them. */
const CIRCLES = `(() => {
  const sh = document.querySelector('.app.r27 > .sh'), foot = sh.getBoundingClientRect().bottom;
  return [...sh.querySelectorAll(':scope > .ib')].map((e) => {
    const c = getComputedStyle(e), r = e.getBoundingClientRect(), b = ['Top', 'Right', 'Bottom', 'Left'].map((s) => parseFloat(c['border' + s + 'Width']));
    const up = c.translate === 'none' ? 0 : parseFloat(c.translate.split(' ')[1] ?? '0');
    return { name: e.getAttribute('aria-label'), w: r.width, h: r.height, left: r.left, right: r.right, border: b, clip: c.backgroundClip, bg: c.backgroundColor, shadow: c.boxShadow, up, top: r.top - up + b[0], below: foot - (r.bottom - up - b[2]) };
  });
})()`;
const isCircles = (list, what) => {
  assert.equal(list.length, 2, `${what}: Search and New: ${J(list)}`);
  for (const c of list) {
    assert.deepEqual([c.w, c.h], [44, 44], `${what}: a press has all 44: ${J(c)}`);
    assert.deepEqual(c.border, [4, 4, 4, 4], `${what}: the circle is 36: ${J(c)}`);
    assert.equal(c.clip, "padding-box", `${what}: the fill keeps off the edge: ${J(c)}`);
    assert.notEqual(c.bg, "rgba(0, 0, 0, 0)", `${what}: it is filled: ${J(c)}`);
    assert.ok(c.top >= 4 && c.below >= 4, `${what}: 4px clear of the window's top and the bar's foot: ${J(c)}`);
  }
  const [a, b] = [...list].sort((p, q) => p.left - q.left);
  assert.ok(Math.abs(b.left - a.right) < 0.5, `${what}: the boxes meet and never overlap, the circles 8px apart: ${J(list)}`);
};
/** Settings' search: its words' width against the field's room. */
const FIND = `(() => { const e = document.querySelector('.us-side .u-search-in'), c = getComputedStyle(e), w = document.createElement('span'); w.textContent = e.placeholder; w.style.cssText = 'position:fixed;visibility:hidden;white-space:pre'; for (const k of ['fontFamily', 'fontSize', 'fontWeight', 'fontStyle', 'letterSpacing']) w.style[k] = c[k]; document.body.append(w); const need = w.getBoundingClientRect().width; w.remove(); return { words: e.placeholder, need, room: e.clientWidth, field: c.textOverflow, placeholder: getComputedStyle(e, '::placeholder').textOverflow }; })()`;
const isFind = (f, cut, what) => {
  assert.equal(f.need > f.room, cut, `${what}: ${cut ? "too narrow for the words" : "the words fit whole"}: ${J(f)}`);
  assert.deepEqual([f.field, f.placeholder], ["ellipsis", "ellipsis"], `${what}: cut, they end in an ellipsis: ${J(f)}`);
};
let opened = 0;
/** The app with its column at 180, at a project's Board or at Settings. */
async function narrowAt(app, { mode, dir = "ltr", settings = false }) {
  await app.run(`(localStorage.setItem('pill.sidebar.width.v1', '180'), true)`);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&n=${++opened}#/${settings ? "settings/general" : ""}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
  if (!settings) await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "board" } })`);
  await app.until(settings ? `!!document.querySelector('.us-side .u-search-in')` : `!!${NEW} && !!${BOARD_BTN}`, 20_000);
  await app.until(`${COL_W} === 180`, 5_000);
  await sleep(300);
}
const middle = (app) => app.run(`(() => { const r = document.querySelector('.app.r27 > .sh > .ib').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);

test("an iPad on its side, the column at 180: the head's circles stand 4px clear in their 44px boxes, open and pressed too, and Settings' search ends in an ellipsis; Dark and Light, both directions, and High Contrast", async (t) => {
  const app = await openApp({ width: 1366, height: 1024, signal: t.signal });
  try {
    await coarsen(app);
    await app.send("DOM.enable");
    await app.send("CSS.enable");
    for (const mode of ["ink", "paper"]) {
      for (const dir of ["ltr", "rtl"]) {
        await narrowAt(app, { mode, dir });
        isCircles(await app.run(CIRCLES), `${mode} ${dir}`);
        await narrowAt(app, { mode, dir, settings: true });
        isCircles(await app.run(CIRCLES), `${mode} ${dir}, Settings`);
        isFind(await app.run(FIND), true, `${mode} ${dir}`);
      }
      // Open, and with each state a pointer gives it.
      await app.run(`(document.querySelectorAll('.app.r27 > .sh > .ib').forEach((e) => e.setAttribute('aria-expanded', 'true')), true)`);
      isCircles(await app.run(CIRCLES), `${mode}, open`);
      const { root } = await app.send("DOM.getDocument", { depth: 0 });
      const { nodeIds } = await app.send("DOM.querySelectorAll", { nodeId: root.nodeId, selector: ".app.r27 > .sh > .ib" });
      for (const nodeId of nodeIds) await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: ["hover", "active"] });
      const list = await app.run(CIRCLES);
      for (const c of list) assert.ok(c.clip === "padding-box" && c.border.every((b) => b === 4), `${mode}, pressed: still 36: ${J(c)}`);
    }
    // High Contrast: the clear edge is the bar's own colour, never a ring in the button's ink; a hairline tells the circle.
    for (const scheme of ["dark", "light"]) {
      const m = (name, value) => ({ name, value });
      await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse"), m("prefers-color-scheme", scheme), m("forced-colors", "active")] });
      await narrowAt(app, { mode: scheme === "dark" ? "ink" : "paper" });
      const sys = await app.run(HC);
      const on = (dy) => `(() => { const r = document.querySelector('.app.r27 > .sh > .ib').getBoundingClientRect(); return [r.left + r.width / 2, r.top + ${dy}]; })()`;
      isCircles(await app.run(CIRCLES), `High Contrast ${scheme}`);
      const { at } = await pixels(app, { at: { edge: on(2), line: on(4.25), fill: on(9), bar: `(() => { const r = document.querySelector('.app.r27 > .sh > .ib').getBoundingClientRect(); return [r.left + 1, r.top + 1]; })()` } });
      const said = `High Contrast ${scheme}: ${J({ at, sys })}`;
      assert.ok(near(at.edge, at.bar), `the clear edge shows the bar: ${said}`);
      assert.ok(near(at.fill, rgb(sys.ButtonFace)), `the circle takes the system's face: ${said}`);
      assert.ok(!near(at.line, at.edge), `a hairline tells it: ${said}`);
    }
  } finally {
    await app.close();
  }
});

/**
 * The board's bar: each control's box, and what is drawn in it (its box less its clear edge, when its fill is clipped to
 * that; a fill that is not covers the whole box).
 */
const BAR = `(() => {
  const bar = document.querySelector('.app.r27 > .main .ab-bar'), foot = bar.getBoundingClientRect().bottom;
  return [...bar.querySelectorAll('.ab-ib, .ab-btn, .ab-seg, .ab-seg > [data-slot=segmented-control-item]')].filter((e) => e.getClientRects().length > 0).map((e) => {
    const c = getComputedStyle(e), r = e.getBoundingClientRect(), held = c.backgroundClip === 'padding-box';
    const [t, i, b, s] = ['Top', 'Right', 'Bottom', 'Left'].map((k) => (held ? parseFloat(c['border' + k + 'Width']) : 0));
    return { kind: e.matches('.ab-seg') ? 'track' : e.matches('.ab-ib') ? 'icon' : e.matches('.ab-btn') ? 'channel' : 'choice', name: e.getAttribute('aria-label') || e.textContent.trim(), chosen: e.getAttribute('aria-checked') === 'true', w: r.width, h: r.height, dw: r.width - s - i, dh: r.height - t - b, left: r.left + s, right: r.right - i, top: r.top + t, below: foot - (r.bottom - b) };
  });
})()`;
const isBar = (list, kinds, what) => {
  assert.deepEqual(list.map((c) => c.kind), kinds, `${what}: ${J(list)}`);
  for (const c of list) {
    assert.ok(c.h === 44 && c.w >= 44, `${what}: a press has all 44: ${J(c)}`);
    assert.equal(c.dh, c.kind === "choice" ? 32 : 36, `${what}: drawn smaller than it is pressed: ${J(c)}`);
    if (c.kind === "icon") assert.equal(c.dw, 36, `${what}: a circle: ${J(c)}`);
    assert.ok(c.top >= 4 && c.below >= 4, `${what}: 4px clear of the window's top and the bar's foot: ${J(c)}`);
  }
  const track = list.find((c) => c.kind === "track");
  if (track) {
    const [a, b] = list.filter((c) => c.kind === "choice");
    assert.deepEqual([a.left - track.left, track.right - b.right, a.top - track.top, a.below - track.below].map(Math.round), [2, 2, 2, 2], `${what}: a choice 2px inside its track all round: ${J(list)}`);
  }
  // From Stream/Inspect to the bar's end: 8px between one fill and the next.
  const end = list.filter((c) => c.kind !== "choice").slice(kinds[0] === "icon" ? 1 : 0);
  for (let i = 1; i < end.length; i++) assert.equal(Math.round(end[i].left - end[i - 1].right), 8, `${what}: ${end[i - 1].name} and ${end[i].name} 8px apart: ${J(end)}`);
};
/** What tells the first icon button's circle in High Contrast ('none' for a clear line: nothing is seen); and that button pressed, so the channels are put away: closed and at rest, no edge. */
const EDGE = `(() => { const line = getComputedStyle(document.querySelector('.s10m .ab-bar .ab-ib')).boxShadow; return line === 'none' || line.startsWith('rgba(0, 0, 0, 0)') ? 'none' : line; })()`;
const putAway = async (app) => {
  await app.run(`(document.querySelector('.s10m .ab-bar .ab-ib[aria-expanded=true]').click(), true)`);
  await app.until(`document.querySelector('.s10m .ab-bar .ab-ib').getAttribute('aria-expanded') === 'false' && ${EDGE} === 'none'`, 5_000);
};
const choose = async (app, name) => {
  await app.run(`([...document.querySelectorAll('.s10m .ab-seg [data-slot=segmented-control-item]')].find((e) => e.textContent.trim() === ${J(name)}).click(), true)`);
  await app.until(`[...document.querySelectorAll('.s10m .ab-seg [aria-checked=true]')].some((e) => e.textContent.trim() === ${J(name)}) && !document.querySelector('.s10m .ab-seg[data-u-glide]')`, 10_000);
};

test("an iPad by touch: the board's bar is drawn as the head beside it, 36px in 44px boxes on one line, chosen, pointed at and pressed too; Dark and Light, both directions, and High Contrast", async (t) => {
  const app = await openApp({ width: 1366, height: 1024, signal: t.signal });
  try {
    await coarsen(app);
    await app.send("DOM.enable");
    await app.send("CSS.enable");
    const WIDE = ["icon", "track", "choice", "choice", "channel"];
    const force = async (selector, states) => {
      const { root } = await app.send("DOM.getDocument", { depth: 0 });
      const { nodeIds } = await app.send("DOM.querySelectorAll", { nodeId: root.nodeId, selector });
      assert.ok(nodeIds.length > 0, `${selector} is there`);
      for (const nodeId of nodeIds) await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: states });
    };
    const ONES = ".ab-bar :is(.ab-ib, .ab-btn, [data-slot=segmented-control-item])";
    for (const mode of ["ink", "paper"]) {
      for (const dir of ["ltr", "rtl"]) {
        await narrowAt(app, { mode, dir });
        const list = await app.run(BAR);
        // Right to left the same bar, read from its other end.
        isBar(dir === "rtl" ? list.map((c) => ({ ...c, left: -c.right, right: -c.left })) : list, WIDE, `${mode} ${dir}`);
        const head = await app.run(CIRCLES);
        assert.ok(Math.abs(head[0].top - list[0].top) < 0.6 && Math.abs(head[0].below - list[0].below) < 0.6, `${mode} ${dir}: the head's circles and the bar's on one line, one size: ${J({ head, list })}`);
      }
      await narrowAt(app, { mode });
      await choose(app, "Inspect");
      isBar(await app.run(BAR), ["track", "choice", "choice", "channel"], `${mode}, Inspect chosen`);
      await choose(app, "Stream");
      await force(ONES, ["hover"]);
      isBar(await app.run(BAR), WIDE, `${mode}, pointed at`);
      // Pressed, Channel gives by a hair (`scale(.97)`): what each keeps is the clear edge its fill stands in by.
      await force(ONES, ["hover", "active"]);
      for (const c of await app.run(BAR)) assert.equal(Math.round(c.h - c.dh), c.kind === "choice" ? 12 : 8, `${mode}, pressed: the clear edge holds: ${J(c)}`);
    }
    for (const scheme of ["dark", "light"]) {
      const m = (name, value) => ({ name, value });
      await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse"), m("prefers-color-scheme", scheme), m("forced-colors", "active")] });
      await narrowAt(app, { mode: scheme === "dark" ? "ink" : "paper" });
      const sys = await app.run(HC);
      isBar(await app.run(BAR), WIDE, `High Contrast ${scheme}`);
      const on = (sel, dy) => `(() => { const r = document.querySelector('.s10m .ab-bar ${sel}').getBoundingClientRect(); return [r.left + r.width / 2, r.top + ${dy}]; })()`;
      const read = async () => (await pixels(app, { at: { bar: `(() => { const r = document.querySelector('.s10m .ab-bar .ab-grow').getBoundingClientRect(); return [r.left + r.width / 2, 22]; })()`, icon: on(".ab-ib", 2), iconRing: on(".ab-ib", 1), iconLine: on(".ab-ib", 4.25), channel: on(".ab-btn", 2), channelRing: on(".ab-btn", 1), channelLine: on(".ab-btn", 4.25), track: on(".ab-seg", 2), trackLine: on(".ab-seg", 4.25), chosen: on(".ab-seg > [aria-checked=true]", 8), other: on(".ab-seg > [aria-checked=false]", 8) } })).at;
      const at = await read(), said = `High Contrast ${scheme}: ${J({ at, sys })}`;
      for (const k of ["icon", "channel", "track"]) {
        assert.ok(near(at[k], at.bar), `${k}: the clear edge shows the bar: ${said}`);
        assert.ok(!near(at[`${k}Line`], at.bar), `${k}: a hairline tells it: ${said}`);
      }
      assert.ok(near(at.chosen, rgb(sys.Highlight, sys.ButtonFace)) && !near(at.other, at.chosen), `the choice made is the system's selection: ${said}`);
      // The keyboard's ring: inside the 44, so whole at the window's top; a choice's on its own fill.
      await force(ONES, ["focus", "focus-visible"]);
      const ring = await read();
      for (const k of ["icon", "channel"]) assert.ok(near(at[`${k}Ring`], at.bar) && near(ring[`${k}Ring`], rgb(sys.CanvasText)), `${k}: the ring is drawn on the clear edge: ${J({ ring, at, sys })}`);
      const rings = await app.run(`[...document.querySelectorAll(${J(ONES)})].map((e) => { const own = getComputedStyle(e), a = getComputedStyle(e, '::after'), r = e.getBoundingClientRect(); return { name: e.getAttribute('aria-label') || e.textContent.trim(), own: own.outlineStyle, style: a.outlineStyle, width: a.outlineWidth, top: r.top + parseFloat(own.borderTopWidth) + parseFloat(a.top) - parseFloat(a.outlineOffset) - 2 }; })`);
      for (const r of rings) assert.ok(r.own === "none" && r.style === "solid" && r.width === "2px" && r.top >= 0, `${r.name}: one ring, whole inside the window: ${J(rings)}`);
      await force(ONES, []);
      // The channels put away, their button has no fill of its own: pressed, a hairline tells it.
      await putAway(app);
      await force(".s10m .ab-bar .ab-ib", ["active"]);
      await app.until(`${EDGE}.includes('inset')`, 3_000);
    }
  } finally {
    await app.close();
  }
});

test("the board's bar by touch where the inspector floats (1194) and on one pane (834): Inspector and Channel are 36px circles too; a phone's bar, upright and on its side, and a mouse's keep their own", async (t) => {
  for (const [width, height, kinds] of [[1194, 834, ["track", "choice", "choice", "channel", "icon"]], [834, 1194, ["icon", "channel"]]]) {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await coarsen(app);
      for (const mode of ["ink", "paper"]) {
        await narrowAt(app, { mode });
        if (width === 1194) {
          await choose(app, "Inspect");
          await app.until(`!!document.querySelector('.s10m .ab-bar .ab-ib[aria-controls=ab-insp]')`, 10_000);
        }
        const list = await app.run(BAR);
        isBar(list, kinds, `${width} ${mode}`);
        if (width === 834) assert.equal(list[1].dw, 36, `${width} ${mode}: Channel is a circle: ${J(list)}`);
      }
    } finally {
      await app.close();
    }
  }
  const phone = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await coarsen(phone);
    await phone.run(`__pill.go({ project: ${J(phone.world.projects[0])}, screen: { kind: "board" } })`);
    await phone.until(`!!document.querySelector('.app.r27.phn .ab-bar button')`, 20_000);
    for (const c of await phone.run(BAR)) assert.deepEqual([c.h, c.dh], [44, 44], `a phone: ${J(c)}`);
  } finally {
    await phone.close();
  }
  // A large phone on its side: a phone still, with a board wide enough for Stream/Inspect, all of it 44 to press.
  const side = await openApp({ width: 915, height: 412, signal: t.signal });
  try {
    await coarsen(side);
    await side.run(`__pill.go({ project: ${J(side.world.projects[0])}, screen: { kind: "board" } })`);
    await side.until(`!!document.querySelector('.app.r27.phn > .main .ab-bar .ab-seg [data-slot=segmented-control-item]')`, 20_000);
    await sleep(300);
    for (const name of ["Stream", "Inspect"]) {
      await choose(side, name);
      const list = await side.run(BAR);
      assert.deepEqual(list.filter((c) => c.kind !== "icon").map((c) => c.kind), ["track", "choice", "choice", "channel"], `a phone on its side, ${name}: ${J(list)}`);
      for (const c of list) assert.ok(c.h === 44 && c.w >= 44, `a phone on its side, ${name}: a press has all 44: ${J(c)}`);
    }
  } finally {
    await side.close();
  }
  const desk = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await narrowAt(desk, { mode: "ink" });
    for (const c of await desk.run(BAR)) assert.deepEqual([c.h, c.dh], c.kind === "choice" ? [26, 26] : [32, 32], `a mouse: ${J(c)}`);
  } finally {
    await desk.close();
  }
});

test("an iPad with a trackpad: the head's circle rises under the pointer and casts no shade past itself; in High Contrast a hairline tells the board's closed icon button under it", async (t) => {
  const app = await openApp({ width: 1366, height: 1024, signal: t.signal, chrome: ["--blink-settings=primaryHoverType=1,availableHoverTypes=3,primaryPointerType=2,availablePointerTypes=6"] });
  try {
    assert.equal(await app.run(`matchMedia('(pointer: coarse) and (any-hover: hover) and (any-pointer: fine)').matches`), true, "a finger first, a trackpad beside it");
    for (const mode of ["ink", "paper"]) {
      await narrowAt(app, { mode });
      await mouse(app, "mouseMoved", await middle(app));
      await sleep(350);
      const list = await app.run(CIRCLES);
      isCircles(list, `${mode}, hovered`);
      assert.deepEqual([list[0].up, list[0].shadow], [-1, "none"], `${mode}: up a pixel, no shade: ${J(list[0])}`);
      await mouse(app, "mouseMoved", [1200, 900]);
    }
    for (const scheme of ["dark", "light"]) {
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }, { name: "forced-colors", value: "active" }] });
      await narrowAt(app, { mode: scheme === "dark" ? "ink" : "paper" });
      assert.equal(await app.run(`matchMedia('(pointer: coarse) and (any-hover: hover) and (forced-colors: active)').matches`), true, "High Contrast, a finger first and a trackpad beside it");
      await putAway(app);
      await mouse(app, "mouseMoved", await app.run(`(() => { const r = document.querySelector('.s10m .ab-bar .ab-ib').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`));
      await app.until(`${EDGE}.includes('inset')`, 3_000);
      await mouse(app, "mouseMoved", [1200, 900]);
      await app.until(`${EDGE} === 'none'`, 3_000);
    }
  } finally {
    await app.close();
  }
});

test("a mouse keeps its own: 32px buttons 4px apart, lifted and shaded under the pointer; Settings' search fits its words whole at 180", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    for (const mode of ["ink", "paper"]) {
      await narrowAt(app, { mode, settings: true });
      isFind(await app.run(FIND), false, mode);
      await narrowAt(app, { mode });
      const at = await middle(app);
      await mouse(app, "mouseMoved", at);
      await sleep(350);
      const list = await app.run(CIRCLES);
      for (const c of list) assert.deepEqual([c.w, c.h, ...c.border], [32, 32, 0, 0, 0, 0], `${mode}: ${J(c)}`);
      assert.equal(Math.round(list[1].left - list[0].right), 4, `${mode}: ${J(list)}`);
      assert.equal(list[0].up, -1, `${mode}: up a pixel: ${J(list[0])}`);
      assert.match(list[0].shadow, /0px 1px 2px/, `${mode}: its shade: ${J(list[0])}`);
      assert.equal(list[1].shadow, "none", `${mode}: the other's is its own to take`);
      await mouse(app, "mousePressed", at, 1);
      await sleep(350);
      const down = (await app.run(CIRCLES))[0];
      assert.deepEqual([down.up, down.shadow], [0, "none"], `${mode}: pressed, back down: ${J(down)}`);
      await mouse(app, "mouseReleased", [1200, 880]);
      await mouse(app, "mouseMoved", [1200, 880]);
    }
  } finally {
    await app.close();
  }
});
