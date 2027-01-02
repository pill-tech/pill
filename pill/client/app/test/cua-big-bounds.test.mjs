// The computer use preview's enlarged view (`.cua-big`) stays inside its pane, measured in a headless Chrome against a
// real hub and the stand-in node holding its desktop (PILL_STAND_IN_CUA=1, `POST /__demo/cua-hold`). The thread is
// opened before the hold, so the slot row is first measured while empty (`:empty` hides it, its offsetLeft 0); the hold
// then mounts the preview (on a wide desktop pane a Tile, out of flow, which resizes neither the pane nor the scroller)
// and the view is expanded: it starts at the pane's start edge (`left === -slotEl.offsetLeft`), runs past neither edge
// of the pane nor the viewport, and its head's "Stop computer use" and close are both in sight. On the desktop (1440x900
// 1680x1050 and 1920x1080, a mouse) and the tablet (834x1194, a finger), in Ink and Paper; the phone (390x844, a finger) draws its
// fold, which has no enlarged view, held to its edges. The layout linter's floors and UUX rules find nothing of computer
// use's on the page. `PILL_CUA_SHOTS=<dir>` keeps a screenshot of each.
//
// The view spans its pane, but its head keeps to the thread's 768 column: at most 768 wide, its edges within 1px of the
// column's (the composer `.th.pane > .cmp`, and the turns' content box), on every pane that is not a phone's, with the sidebar out (the desktop) and put
// away (an iPad held landscape, 1376x1032, a finger). A metered session's enlarged view (`.lsp-big`: the Android
// Emulator, and Browser Use Cloud with its Open live view) is held to the same column, and its screenshot strip's
// enlarged frame (`.ssp-big`) keeps its head to 768 and centred. With Screenshots open beside the pane (the desktop at
// 1440 and the iPad landscape), the session's enlarged view leaves the strip clear and its head keeps to the column the
// composer centres in, the pane less the side region. The thread's own head (`.thh`) spans the whole pane (the side
// region left out) on its 16px gutter, never the column.
// A finger's targets in either view are 44px tall at least.
// On the phone a session's opened fold steps aside while the phone is shorter and comes back with its room; a fold not as
// it should be fails with the room it was given, the messages' and the slot row's heights and the foot's rows.
// With Screenshots beside the pane, Ctrl+↑ / Ctrl+↓ with the focus on <body> hop the thread's landmarks; once a
// screenshot is enlarged (`.ssp-big`, `aria-modal="false"`, so nothing else holds the keys) neither lands, and the pane
// stays (2px): the enlarged frame has them (Wave N13 m3).
// On the desktop at 1680 and 1920 (the Tile, beside the 768 column: TILE_PANE 1264), a metered session in the same thread draws its bar beside the Tile: the slot row keeps
// its 8px above and below the bar, and the Tile's top is the bar's (Review 1 P2-1).
//
// The question docked over a long reply (`.rdk`, thread/ReadingDock.tsx) never covers a preview: not the Tile moved over
// it, nor the enlarged view's stop and close, from the Tile or the Wide strip, under a mouse or a finger.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { crc32, deflateSync } from "node:zlib";
import { openApp, openAppWithRoom, ownThread } from "./browser.mjs";
import { FLOORS_EXPR, UUX_EXPR } from "./layout-lint.mjs";
import { told } from "./deliverables-inline-seed.mjs";

// The stand-in node says it runs computer use: set before the demo starts, which hands its environment on.
process.env.PILL_STAND_IN_CUA = "1";

const J = JSON.stringify;
const SHOTS = process.env.PILL_CUA_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

/** A 960x600 PNG of a made-up window: a title bar, a sidebar and rows, so a screenshot shows a picture. */
function framePng(w = 960, h = 600) {
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) {
    const row = y * (w * 3 + 1);
    raw[row] = 0;
    for (let x = 0; x < w; x++) {
      let c = [236, 239, 244];
      if (y < 44) c = [214, 218, 226];
      else if (x < 220) c = [226, 230, 237];
      else if ((y - 44) % 64 < 40 && x > 260 && x < 900) c = (y - 44) % 128 < 64 ? [92, 124, 250] : [255, 255, 255];
      raw.set(c, row + 1 + x * 3);
    }
  }
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(td) >>> 0);
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]).toString("base64");
}
const FRAME = framePng();

// Three quarters' scale at quality 60 by default; `PILL_CUA_SHOTS_SCALE` and `PILL_CUA_SHOTS_QUALITY` make them smaller
// where a whole set is handed on through a job's output.
const SHOT_SCALE = Number(process.env.PILL_CUA_SHOTS_SCALE) || 0.75;
const SHOT_QUALITY = Number(process.env.PILL_CUA_SHOTS_QUALITY) || 60;

/** A screenshot of the viewport, as a scaled JPEG (small enough to hand on from a sandbox). */
async function shot(app, view, name) {
  if (!SHOTS) return;
  const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: SHOT_QUALITY, clip: { x: 0, y: 0, width: view.width, height: view.height, scale: SHOT_SCALE } });
  writeFileSync(join(SHOTS, `${name}.jpg`), Buffer.from(g.data, "base64"));
}

async function hold(app, thread) {
  const r = await fetch(`http://127.0.0.1:${app.port}/__demo/cua-hold`, { method: "POST", body: J(thread ? { thread, png_base64: FRAME, width: 960, height: 600, every_ms: 500 } : {}) });
  const out = await r.json();
  assert.ok(out.ok, `the hold: ${J(out)}`);
}

/** An enlarged view (`selector`: computer use's `.cua-big`, a metered session's `.cua-big.lsp-big`), its pane, the slot
 * row and the side region beside the pane (`side`, a panel drawn beside: Screenshots, Find's linked results, lineage),
 * measured as drawn. */
const measureBig = (selector) => `(() => {
  const big = document.querySelector(${J(selector)});
  const pane = big?.closest('.th.pane');
  const slot = big?.closest('.th-slot');
  if (!big || !pane || !slot) return null;
  const r = (el) => { const b = el?.getBoundingClientRect(); return b && b.width ? { left: b.left, right: b.right, top: b.top, bottom: b.bottom, width: b.width } : null; };
  return {
    vw: document.documentElement.clientWidth,
    big: r(big), pane: r(pane), slotLeft: slot.offsetLeft, styleLeft: parseFloat(big.style.left), styleWidth: parseFloat(big.style.width),
    stop: r(big.querySelector('.cua-hd .cua-stop')), close: r(big.querySelector('.cua-big-x')),
    hd: r(big.querySelector(':scope > .cua-hd')), thh: r(pane.querySelector(':scope > .thh')),
    cmp: r(pane.querySelector(':scope > .cmp')),
    msgs: (() => { const m = pane.querySelector(':scope > .msgs'); if (!m) return null; const b = m.getBoundingClientRect(), s = getComputedStyle(m); const left = b.left + m.clientLeft + parseFloat(s.paddingLeft); return { left, right: b.left + m.clientLeft + m.clientWidth - parseFloat(s.paddingRight), width: m.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight) }; })(),
    paneIn: (() => { const b = pane.getBoundingClientRect(), s = getComputedStyle(pane); return { left: b.left + pane.clientLeft + parseFloat(s.paddingLeft), right: b.left + pane.clientLeft + pane.clientWidth - parseFloat(s.paddingRight) }; })(),
    thhPad: (() => { const h = pane.querySelector(':scope > .thh'); if (!h) return null; const s = getComputedStyle(h); return { start: parseFloat(s.paddingInlineStart), end: parseFloat(s.paddingInlineEnd) }; })(),
    side: r([...pane.querySelectorAll('.lnp[data-mode="beside"]')].find((e) => e.getClientRects().length)),
    taps: [...big.querySelectorAll('button, a[href]')].filter((b) => b.getClientRects().length).map((b) => ({ what: (b.getAttribute('aria-label') || b.textContent.trim()).slice(0, 40), h: b.getBoundingClientRect().height })),
    coarse: matchMedia('(pointer: coarse)').matches,
    sbOff: document.querySelector('.scr.app')?.classList.contains('sb-off') ?? false,
    form: document.querySelector('.th.pane .cua-pv')?.dataset.form ?? null,
    overflow: Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth, pane.scrollWidth - pane.clientWidth),
  };
})()`;

/** What the linter finds of computer use's on the page: its floors and its UUX rules, said on a `.cua` part. */
async function lintCua(app, finger) {
  const floors = await app.run(FLOORS_EXPR(finger));
  const uux = (await app.run(UUX_EXPR)) ?? [];
  // Read once, so a target whose tap area an edge cuts is said here: no later step measures it whole.
  const cut = floors.taps.cut.map((x) => ({ rule: "touch-target-cut", detail: x.detail, within: x.within }));
  return [...floors.issues, ...cut, ...uux].filter((f) => /cua/.test(`${f.key ?? ""} ${f.detail ?? ""} ${f.within ?? ""}`) || f.rule === "horizontal-overflow");
}

const MEASURE = measureBig(".th.pane .cua-big");
/** A metered session's enlarged view (`.lsp-big`), its pane and the thread's head, measured as drawn. */
const MEASURE_LSP = measureBig(".th.pane .cua-big.lsp-big");

/** The screenshot strip's enlarged frame and its head, measured as drawn. */
const MEASURE_SSP = `(() => {
  const big = document.querySelector('.ssp-big');
  const hd = big?.querySelector(':scope > .ssp-big-hd');
  if (!big || !hd) return null;
  const r = (el) => { const b = el.getBoundingClientRect(); return { left: b.left, right: b.right, width: b.width }; };
  const cs = getComputedStyle(big);
  return {
    vw: document.documentElement.clientWidth, big: r(big), hd: r(hd), padL: parseFloat(cs.paddingLeft), padR: parseFloat(cs.paddingRight),
    taps: [...big.querySelectorAll('button, a[href]')].filter((b) => b.getClientRects().length).map((b) => ({ what: (b.getAttribute('aria-label') || b.textContent.trim()).slice(0, 40), h: b.getBoundingClientRect().height })),
    overflow: Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth),
  };
})()`;

/** The view's head in the thread's 768 column: no wider, its edges the composer's (1px), the turns' content box within
 * it; and the thread's own head across the whole pane (the side region left out), 16px in from either edge. */
function inColumn(m, at) {
  assert.ok(m.hd && m.cmp && m.msgs, `the view's head, the composer and the turns are drawn: ${at}`);
  assert.ok(m.hd.width <= 768.5, `the view's head at most 768 wide: ${at}`);
  assert.ok(m.cmp.width <= 768.5, `the composer at most 768 wide: ${at}`);
  assert.ok(m.msgs.width <= 768.5, `the turns' column at most 768 wide: ${at}`);
  assert.ok(Math.abs(m.hd.left - m.cmp.left) <= 1, `the view's head starts where the column does: ${at}`);
  assert.ok(Math.abs(m.hd.right - m.cmp.right) <= 1, `the view's head ends where the column does: ${at}`);
  assert.ok(Math.abs(m.msgs.left - m.cmp.left) <= 1, `the turns start where the composer does: ${at}`);
  assert.ok(m.msgs.right <= m.cmp.right + 1, `the turns end within the column: ${at}`);
  fullHead(m, at);
}

/** The thread's head spans its pane (the side region left out), on the 16px gutter at either end. */
function fullHead(m, at) {
  assert.ok(m.thh && m.paneIn && m.thhPad, `the thread's head is drawn: ${at}`);
  assert.ok(Math.abs(m.thh.left - m.paneIn.left) <= 1, `the thread's head starts at the pane's edge: ${at}`);
  assert.ok(Math.abs(m.thh.right - m.paneIn.right) <= 1, `the thread's head ends at the pane's end (the side region's edge): ${at}`);
  assert.ok(Math.abs(m.thhPad.start - 16) <= 0.5 && Math.abs(m.thhPad.end - 16) <= 0.5, `the thread's head 16px in from either edge: ${at}`);
}

/** A finger's targets, 44px tall at least. */
function fingerTaps(m, finger, at) {
  if (!finger) return;
  assert.equal(m.coarse, true, `a coarse pointer: ${at}`);
  for (const t of m.taps) assert.ok(t.h >= 43.5, `${t.what} ${t.h}px tall, wanted 44: ${at}`);
}

// A mouse for the desktop; a finger for the tablet, the iPad and the phone: Chrome launched as a touch screen, so
// `(pointer: coarse)` holds (touch emulation alone leaves the media query on the mouse).
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

/** A phone fold as drawn (#41005; `selector`: computer use's, or a metered session's `.lsp.cua-fold`): the gaps
 * between its line's controls, its parts and its own rule. */
const foldGaps = (selector = ".th.pane .cua-fold") => `(() => {
  const f = document.querySelector(${J(selector)});
  if (!f) return null;
  const shown = (el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const r = f.getBoundingClientRect(), cs = getComputedStyle(f);
  const top = r.top + (parseFloat(cs.borderTopWidth) || 0), floor = r.bottom - (parseFloat(cs.borderBottomWidth) || 0);
  const fh = f.querySelector(':scope > .cua-fh');
  const ctrls = fh ? [...fh.querySelectorAll('button, .cua-pill')].filter(shown).map((c) => c.getBoundingClientRect()) : [];
  if (!ctrls.length) return { open: f.hasAttribute('data-open'), controls: 0 };
  const cTop = Math.min(...ctrls.map((c) => c.top)), cBottom = Math.max(...ctrls.map((c) => c.bottom));
  const after = [...f.children].filter((c) => c !== fh && shown(c)).map((c) => c.getBoundingClientRect());
  return {
    open: f.hasAttribute('data-open'),
    controls: ctrls.length,
    parts: after.length,
    top: cTop - top,
    bottom: floor - Math.max(cBottom, ...after.map((c) => c.bottom)),
    under: after.length ? after[0].top - cBottom : null,
  };
})()`;

/** Closed, the line sits 8px inside the rule above and below, centred; opened, 8px under the line and 12px over the rule. */
function assertFoldGaps(g, open, at) {
  assert.ok(g && g.controls > 0, `the fold's line has its controls: ${at}`);
  assert.equal(g.open, open, `the fold is ${open ? "open" : "closed"}: ${at}`);
  assert.ok(g.top >= 7.5, `the line 8px under the fold's top edge: ${at}`);
  if (!open) {
    assert.ok(g.bottom >= 7.5, `the line 8px over the fold's rule, never flush on it: ${at}`);
    assert.ok(Math.abs(g.top - g.bottom) <= 1.5, `the line centred between the top edge and the rule: ${at}`);
  } else {
    assert.ok(g.bottom >= 11.5, `the last part 12px over the fold's rule: ${at}`);
    if (g.parts > 0) assert.ok(g.under >= 7.5, `the first part 8px under the line: ${at}`);
  }
}

/** The room a session's fold is given, as the thread measures it (`measurePane`: the messages' height and the slot row's),
 * and what stands under the messages: said when a phone's fold is not as it should be, so the failure names its cause. */
const FOLD_ROOM = `(() => {
  const pane = document.querySelector('.th.pane'), scroller = pane?.querySelector(':scope > .msgs'), slot = pane?.querySelector(':scope > .th-slot'), fold = pane?.querySelector('.lsp.cua-fold');
  const row = (e) => ({ what: (e.id ? '#' + e.id : '') + '.' + e.className.toString().trim().split(/\\s+/).slice(0, 3).join('.'), h: Math.round(e.getBoundingClientRect().height), text: (e.innerText || '').replace(/\\s+/g, ' ').trim().slice(0, 60) });
  const drawn = (e) => e.getClientRects().length > 0;
  const foot = pane?.querySelector(':scope > .th-foot');
  return {
    room: scroller ? scroller.clientHeight + (slot?.offsetHeight ?? 0) : null, scroller: scroller?.clientHeight ?? null, slot: slot?.offsetHeight ?? null,
    foot: foot ? { h: foot.offsetHeight, rows: [...foot.children].filter(drawn).map(row) } : null,
    pane: [...(pane?.children ?? [])].filter(drawn).map(row),
    fold: fold ? { open: fold.hasAttribute('data-open'), said: fold.querySelector('.cua-fb')?.getAttribute('aria-expanded') ?? null } : null,
    window: [innerWidth, innerHeight], focus: document.activeElement?.id || document.activeElement?.className || null,
  };
})()`;
const FOLD_OPEN = `!!document.querySelector('.lsp.cua-fold[data-open]')`;

/** Waits for a session's fold to be open (or closed), and fails with the room it was given and the foot's rows. */
async function foldIs(app, open, at) {
  const ok = await app.until(open ? FOLD_OPEN : `!!document.querySelector('.lsp.cua-fold') && !${FOLD_OPEN}`, 10_000).then(() => true, () => false);
  if (!ok) assert.fail(`the session's fold is not ${open ? "open" : "closed"}: ${at}: ${J(await app.run(FOLD_ROOM))}`);
}

/** The phone made shorter, as its keyboard makes it, then tall again: an opened fold steps aside and comes back by itself
 * (never closed for good, #57710 m3); a tap while it is short opens it all the same, and it stays open as the room returns. */
async function foldDips(app, view, at) {
  const tall = (height) => app.send("Emulation.setDeviceMetricsOverride", { width: view.width, height, deviceScaleFactor: 0, mobile: true });
  const still = () => new Promise((r) => setTimeout(r, 400));
  await tall(view.height);
  await foldIs(app, true, `${at}, at its full height`);
  await tall(500);
  await foldIs(app, false, `${at}, the phone 500px tall`);
  assert.equal(await app.run(`document.querySelector('.lsp .cua-fb').getAttribute('aria-expanded')`), "false", `the fold aside says so: ${at}`);
  await tall(view.height);
  await foldIs(app, true, `${at}, its room back`);
  await tall(500);
  await foldIs(app, false, `${at}, the phone 500px tall again`);
  await app.run(clickShown(".lsp .cua-fb"));
  await foldIs(app, true, `${at}, tapped at 500px`);
  await still();
  await foldIs(app, true, `${at}, tapped at 500px, still`);
  await tall(view.height);
  await still();
  await foldIs(app, true, `${at}, at its full height again`);
  // Tapped open in room it does not fit (closed by hand first), then shorter yet, then back to that room: it returns
  // there, though it never fitted. 740 leaves it more than its own height, so the pane's room is what it says.
  await app.run(clickShown(".lsp .cua-fb"));
  await foldIs(app, false, `${at}, closed by hand`);
  await tall(500);
  await still();
  await tall(740);
  await still();
  await foldIs(app, false, `${at}, closed by hand, through a dip`);
  await app.run(clickShown(".lsp .cua-fb"));
  await foldIs(app, true, `${at}, tapped at 740px`);
  await tall(500);
  await foldIs(app, false, `${at}, 500px tall after a tap at 740px`);
  await tall(740);
  await foldIs(app, true, `${at}, back at 740px`);
  await tall(view.height);
  await still();
  await foldIs(app, true, `${at}, at its full height at last`);
}

const VIEWS = [
  { name: "desktop-1440", width: 1440, height: 900, finger: false, beside: true },
  // 1680 and Full HD: the column capped at 768 while the head spans the pane; the pane wide enough for the Tile.
  { name: "desktop-1680", width: 1680, height: 1050, finger: false, tileBar: true },
  { name: "desktop-1920", width: 1920, height: 1080, finger: false, tileBar: true },
  { name: "ipad-landscape-1376", width: 1376, height: 1032, finger: true, sidebarOff: true, beside: true },
  { name: "tablet-834", width: 834, height: 1194, finger: true },
  { name: "phone-390", width: 390, height: 844, finger: true },
];

/** Puts the sidebar away (or brings it out) with its shortcut, and says whether it took. */
async function setSidebar(app, off) {
  const now = () => app.run(`document.querySelector('.scr.app')?.classList.contains('sb-off') ?? false`);
  for (const mods of [{ ctrlKey: true }, { metaKey: true }]) {
    if ((await now()) === off) return true;
    await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent("keydown", { key: "\\\\", code: "Backslash", bubbles: true, ...${J(mods)} })), true)`);
    await new Promise((r) => setTimeout(r, 450));
  }
  return (await now()) === off;
}

/** Ctrl+↑ (`dir` -1) or Ctrl+↓ (1), pressed as a keyboard does: this browser runs on Linux, so Ctrl, not ⌘. */
async function hop(app, dir) {
  const key = dir < 0 ? "ArrowUp" : "ArrowDown";
  const code = dir < 0 ? 38 : 40;
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code: key, windowsVirtualKeyCode: code, modifiers: 2 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code: key, windowsVirtualKeyCode: code, modifiers: 2 });
}

const LANDED = `!!document.querySelector('.th.pane .msgs [data-te-landed]')`;
const unland = `(document.querySelectorAll('.th.pane .msgs [data-te-landed]').forEach((e) => e.removeAttribute('data-te-landed')), document.activeElement?.blur?.(), true)`;
const paneTop = `Math.round(document.querySelector('.th.pane .msgs').scrollTop)`;

/** The pane's landmarks and where it is, said when a hop lands where it should not, or nowhere when it should. */
const HOP_STATE = `(() => {
  const p = document.querySelector('.th.pane'), m = p?.querySelector('.msgs');
  return { place: p?.querySelector('.te-rail .te-trg')?.getAttribute('aria-label') ?? null, top: m && Math.round(m.scrollTop), end: m && Math.round(m.scrollHeight - m.clientHeight), focus: document.activeElement === document.body ? 'body' : (document.activeElement?.className || document.activeElement?.tagName), ssp: p?.querySelector('.ssp')?.dataset.mode ?? null, big: !!document.querySelector('.ssp-big') };
})()`;

/** With Screenshots beside the pane and nothing enlarged, Ctrl+↑ (or, at the first landmark, Ctrl+↓) with the focus on
 * <body> hops: a landing in the pane (the guard below is what holds the keys, nothing else in this place). */
async function hopsBeside(app, view, mode) {
  await app.run(unland);
  assert.equal(await app.run(`document.activeElement === document.body`), true, `${view.name} ${mode}: the focus on <body> beside Screenshots`);
  assert.equal(await app.run(`!!document.querySelector('.ssp-big')`), false, `${view.name} ${mode}: no screenshot enlarged yet`);
  let landed = false;
  for (const dir of [-1, 1]) {
    await hop(app, dir);
    landed = await app.until(LANDED, 6_000).then(() => true, () => false);
    if (landed) break;
  }
  assert.ok(landed, `${view.name} ${mode}: Ctrl+↑ / Ctrl+↓ hop with Screenshots beside, nothing enlarged: ${J(await app.run(HOP_STATE))}`);
  await new Promise((r) => setTimeout(r, 600));
  await app.run(unland);
}

/** A screenshot enlarged (`.ssp-big`) beside the pane: Ctrl+↑ and Ctrl+↓ with the focus on <body> land nowhere, and the
 * pane stays (2px). */
async function heldBehindBig(app, view, mode) {
  await app.run(unland);
  assert.equal(await app.run(`document.activeElement === document.body`), true, `${view.name} ${mode}: the focus on <body>, a screenshot enlarged`);
  assert.equal(await app.run(`!!document.querySelector('.th.pane .ssp[data-mode="beside"]') && !!document.querySelector('.ssp-big')`), true, `${view.name} ${mode}: a screenshot enlarged, its strip beside`);
  const top = await app.run(paneTop);
  for (const dir of [-1, 1]) {
    await hop(app, dir);
    await new Promise((r) => setTimeout(r, 900));
    const keys = dir < 0 ? "Ctrl+↑" : "Ctrl+↓";
    assert.equal(await app.run(LANDED), false, `${view.name} ${mode}: no landing behind the enlarged screenshot (${keys}): ${J(await app.run(HOP_STATE))}`);
    const now = await app.run(paneTop);
    assert.ok(Math.abs(now - top) <= 2, `${view.name} ${mode}: the pane stayed behind the enlarged screenshot (${keys}): ${J({ top, now })}`);
  }
}

/** Clicks the first drawn match; says whether there was one. */
const clickShown = (sel) => `(() => { const el = [...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length); if (!el) return false; el.click(); return true; })()`;

/** A metered session in the thread (`android`: the Android Emulator; `browser`: Browser Use Cloud, its Open live view in
 * the head): its enlarged view in the column, or on a phone its fold; then (the emulator's) its screenshot strip's
 * enlarged frame. */
async function session(app, view, mode, thread, kind) {
  await app.run(`__pill.sessions.clear().then(() => __pill.sessions.fixture(${J(kind)}, { thread: ${J(thread)}, other: ${J(thread)}, frames: 8 })).then(() => true)`);
  await app.until(`!!document.querySelector('.th.pane .lsp')`, 15_000);
  if (view.name.startsWith("phone")) {
    if (!(await app.run(FOLD_OPEN))) await app.run(clickShown(".lsp .cua-fb"));
    await foldIs(app, true, `${view.name} ${mode} ${kind}, tapped`);
    await new Promise((r) => setTimeout(r, 300));
    // Opened on a finger: 8px under its line, its last part (Open live view, for the browser) 12px over its rule.
    const g = await app.run(foldGaps(".th.pane .lsp.cua-fold"));
    assertFoldGaps(g, true, `${view.name} ${mode} ${kind} session fold: ${J(g)} ${J(await app.run(FOLD_ROOM))}`);
    if (kind === "browser") assert.ok(await app.run(`!!document.querySelector('.lsp.cua-fold[data-open] .lsp-acts .lsp-live')`), `${view.name} ${mode}: Open live view in the opened fold`);
    await shot(app, view, `${view.name}-${mode}-${kind}-fold`);
    await foldDips(app, view, `${view.name} ${mode} ${kind}`);
  } else {
    await app.until(`!!document.querySelector('.th.pane .lsp .cua-open')`, 15_000);
    await app.run(clickShown(".th.pane .lsp .cua-open"));
    await app.until(`!!document.querySelector('.th.pane .lsp-big[style]')`, 10_000);
    await new Promise((r) => setTimeout(r, 300));
    const m = await app.run(MEASURE_LSP);
    assert.ok(m, `${mode}: the session's enlarged view is drawn`);
    const at = `${view.name} ${mode} ${kind}: ${J(m)}`;
    assert.ok(Math.abs(m.big.left - m.pane.left) <= 1 && m.big.right <= m.pane.right + 0.5, `the session's view spans its pane: ${at}`);
    inColumn(m, at);
    fingerTaps(m, view.finger, at);
    assert.equal(m.overflow, 0, `nothing scrolls sideways: ${at}`);
    if (kind === "browser") {
      const live = await app.run(`(() => { const a = document.querySelector('.th.pane .lsp-big > .cua-hd .lsp-live'); if (!a) return null; const b = a.getBoundingClientRect(); return { left: b.left, right: b.right }; })()`);
      assert.ok(live && live.left >= m.hd.left - 0.5 && live.right <= m.hd.right + 0.5, `Open live view in the head, in the column: ${J(live)} ${at}`);
    }
    await shot(app, view, `${view.name}-${mode}-${kind}-expanded`);
    await app.run(`(document.querySelector('.th.pane .lsp-big .cua-big-x').click(), true)`);
    await app.until(`!document.querySelector('.th.pane .lsp-big')`, 5_000);
  }
  if (kind !== "android") return app.run(`__pill.sessions.clear().then(() => true)`);
  // Its screenshots, then one enlarged.
  assert.ok(await app.run(clickShown(".lsp .lsp-shots")), `${view.name} ${mode}: the session's Screenshots button`);
  await app.until(`document.querySelectorAll('.ssp-f').length > 0`, 10_000);
  if (view.beside) {
    await besideExpanded(app, view, mode, kind);
    await hopsBeside(app, view, mode);
  }
  assert.ok(await app.run(clickShown('.ssp button[aria-haspopup="dialog"]')), `${view.name} ${mode}: the strip's Expand`);
  await app.until(`!!document.querySelector('.ssp-big > .ssp-big-hd')`, 10_000);
  await new Promise((r) => setTimeout(r, 300));
  const s = await app.run(MEASURE_SSP);
  const at = `${view.name} ${mode} strip: ${J(s)}`;
  assert.ok(s, `the strip's enlarged frame is drawn: ${at}`);
  assert.ok(s.hd.width <= 768.5, `its head at most 768 wide: ${at}`);
  const room = s.big.width - s.padL - s.padR;
  if (room <= 768) assert.ok(Math.abs(s.hd.left - (s.big.left + s.padL)) <= 1 && Math.abs(s.hd.right - (s.big.right - s.padR)) <= 1, `its head fills a narrow frame: ${at}`);
  else assert.ok(Math.abs((s.hd.left + s.hd.right) / 2 - (s.big.left + s.big.right) / 2) <= 1, `its head centred in a wide frame: ${at}`);
  assert.ok(s.hd.left >= -0.5 && s.hd.right <= s.vw + 0.5 && s.overflow === 0, `within the viewport, nothing scrolls sideways: ${at}`);
  if (view.finger) for (const t of s.taps) assert.ok(t.h >= 43.5, `${t.what} ${t.h}px tall, wanted 44: ${at}`);
  await shot(app, view, `${view.name}-${mode}-${kind}-strip-expanded`);
  if (view.beside) await heldBehindBig(app, view, mode);
  await app.run(`(document.querySelector('.ssp-big-x')?.click(), true)`);
  await app.run(`__pill.sessions.clear().then(() => true)`);
}

/** With Screenshots open beside the pane, the session's view enlarged: it keeps to the pane (the side region left
 * clear) and its head to the column the thread's head centres in, the pane's width less the side region's (P2-1). */
async function besideExpanded(app, view, mode, kind) {
  await app.until(`!!document.querySelector('.th.pane .ssp[data-mode="beside"]')`, 10_000);
  assert.ok(await app.run(clickShown(".th.pane .lsp .cua-open")), `${view.name} ${mode}: the session's picture beside Screenshots`);
  await app.until(`!!document.querySelector('.th.pane .lsp-big[style]')`, 10_000);
  await new Promise((r) => setTimeout(r, 300));
  const m = await app.run(MEASURE_LSP);
  assert.ok(m, `${view.name} ${mode}: the session's enlarged view is drawn beside Screenshots`);
  const at = `${view.name} ${mode} ${kind} beside: ${J(m)}`;
  assert.ok(m.side, `Screenshots drawn beside: ${at}`);
  assert.ok(Math.abs(m.big.left - m.pane.left) <= 1, `the view starts at the pane's start edge: ${at}`);
  assert.ok(m.big.right <= m.side.left + 0.5, `the view leaves Screenshots clear: ${at}`);
  inColumn(m, at);
  fingerTaps(m, view.finger, at);
  assert.equal(m.overflow, 0, `nothing scrolls sideways: ${at}`);
  await shot(app, view, `${view.name}-${mode}-${kind}-beside-expanded`);
  await app.run(`(document.querySelector('.th.pane .lsp-big .cua-big-x').click(), true)`);
  await app.until(`!document.querySelector('.th.pane .lsp-big')`, 5_000);
  assert.equal(await app.run(`!!document.querySelector('.th.pane .ssp[data-mode="beside"]')`), true, `Screenshots still open beside: ${at}`);
}

/** The Tile and a session's bar in its slot row, as drawn: the row's padding, the bar's box, the Tile's. */
const MEASURE_TILE_BAR = `(() => {
  const slot = document.querySelector('.th.pane > .th-slot');
  const tile = slot?.querySelector(':scope > .cua-pv[data-form="tile"]');
  const bar = slot?.querySelector(':scope > .cua-bar.lsp');
  if (!slot || !tile || !bar) return { slot: !!slot, tile: !!tile, bar: !!bar };
  const r = (el) => { const b = el.getBoundingClientRect(); return { left: b.left, right: b.right, top: b.top, bottom: b.bottom }; };
  const cs = getComputedStyle(slot);
  return {
    slot: r(slot), tile: r(tile), bar: r(bar), padTop: parseFloat(cs.paddingTop), padBottom: parseFloat(cs.paddingBottom),
    rtl: cs.direction === 'rtl', tilePos: getComputedStyle(tile).position, vw: document.documentElement.clientWidth,
    overflow: Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth),
  };
})()`;

/** Computer use's Tile with a metered session in the same thread (Review 1 P2-1, #42152): the session draws as its bar
 * in the slot row, in flow, beside the Tile; the row keeps its 8px above and below the bar (never collapsed, as it is
 * for the Tile alone), and the Tile's top is the bar's, out of flow beside it, never over it. */
async function tileBeside(app, view, mode, thread) {
  await app.run(`__pill.sessions.clear().then(() => __pill.sessions.fixture("ios", { thread: ${J(thread)}, other: ${J(thread)}, frames: 8 })).then(() => true)`);
  await app.until(`!!document.querySelector('.th.pane > .th-slot > .cua-bar.lsp') && !!document.querySelector('.th.pane > .th-slot > .cua-pv[data-form="tile"]')`, 15_000);
  await new Promise((r) => setTimeout(r, 300));
  const m = await app.run(MEASURE_TILE_BAR);
  const at = `${view.name} ${mode} Tile + bar: ${J(m)}`;
  assert.ok(m.tile && m.bar && m.slot?.top !== undefined, `the Tile and the session's bar both drawn in the slot row: ${at}`);
  assert.equal(m.tilePos, "absolute", `the Tile out of flow: ${at}`);
  assert.equal(m.padTop, 8, `the slot row keeps 8px above the bar: ${at}`);
  assert.equal(m.padBottom, 8, `the slot row keeps 8px below the bar: ${at}`);
  assert.ok(Math.abs(m.bar.top - m.slot.top - 8) <= 0.5, `the bar 8px under the slot row's top: ${at}`);
  assert.ok(Math.abs(m.slot.bottom - m.bar.bottom - 8) <= 0.5, `the bar 8px over the slot row's bottom: ${at}`);
  assert.ok(Math.abs(m.tile.top - m.bar.top) <= 0.5, `the Tile's top is the bar's: ${at}`);
  assert.ok(m.rtl ? m.tile.right <= m.bar.left + 0.5 : m.tile.left >= m.bar.right - 0.5, `the Tile beside the bar, never over it: ${at}`);
  assert.ok(m.tile.right <= m.vw + 0.5 && m.overflow === 0, `within the viewport, nothing scrolls sideways: ${at}`);
  assert.deepEqual(await lintCua(app, view.finger), [], `${mode}: the linter finds nothing of computer use's beside a session's bar`);
  await shot(app, view, `${view.name}-${mode}-tile-bar`);
  await app.run(`__pill.sessions.clear().then(() => true)`);
}

for (const view of VIEWS) {
  test(`the enlarged view stays inside its pane, opened after the slot row was measured empty (${view.name})`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ width: view.width, height: view.height, hover: !view.finger, chrome: view.finger ? FINGER : [], signal: t.signal });
    try {
      if (view.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const thread = app.world.threads[0];
      assert.ok(thread, "a seeded thread");
      // Beside Screenshots the hop is tried: a second prompt, so a landmark is always there to hop to (the seed's one
      // prompt is the active landmark at the thread's end, with nothing above or below it).
      if (view.beside) await told(app.hub, thread, "And after that, what is left to check?");
      for (const mode of ["ink", "paper"]) {
        await hold(app, null);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
        await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(thread)})?.project ?? null, screen: { kind: "thread", id: ${J(thread)} } }), true)`);
        await app.until(`!!document.querySelector('.th.pane .msgs') && location.hash.includes(${J(thread)})`, 30_000);
        if (!view.name.startsWith("phone")) assert.equal(await setSidebar(app, !!view.sidebarOff), true, `${mode}: the sidebar ${view.sidebarOff ? "put away" : "out"}`);
        // Measured while nothing is in the slot row.
        // (The page just loaded may still draw a session of the round before for a moment.)
        await app.until(`!!document.querySelector('.th.pane .th-slot:empty')`, 15_000);
        await new Promise((r) => setTimeout(r, 400));
        await hold(app, thread);
        if (view.name.startsWith("phone")) {
          await app.until(`!!document.querySelector('.th.pane .cua-fold')`, 30_000);
          const fold = await app.run(`(() => { const f = document.querySelector('.th.pane .cua-fold').getBoundingClientRect(); return { left: f.left, right: f.right, vw: document.documentElement.clientWidth, over: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`);
          assert.ok(fold.left >= -0.5 && fold.right <= fold.vw + 0.5 && fold.over <= 0, `${mode}: the fold within the phone: ${J(fold)}`);
          const closed = await app.run(foldGaps());
          assertFoldGaps(closed, false, `${view.name} ${mode} closed: ${J(closed)}`);
          await shot(app, view, `${view.name}-${mode}-fold-closed`);
          await app.run(`(document.querySelector('.th.pane .cua-fb')?.click(), true)`);
          await app.until(`!!document.querySelector('.th.pane .cua-fold[data-open] img')`, 15_000).catch(() => {});
          await app.until(`!!document.querySelector('.th.pane .cua-fold[data-open]')`, 5_000);
          const opened = await app.run(foldGaps());
          assertFoldGaps(opened, true, `${view.name} ${mode} open: ${J(opened)}`);
          assert.deepEqual(await lintCua(app, true), [], `${mode}: the linter finds nothing of computer use's`);
          await shot(app, view, `${view.name}-${mode}-fold`);
          await hold(app, null);
          // Computer use's fold gone first: while it stands, a session draws as its bar under it, with no fold to open.
          await app.until(`!document.querySelector('.th.pane .cua:not(.lsp)')`, 15_000);
          for (const kind of ["android", "browser"]) await session(app, view, mode, thread, kind);
          continue;
        }
        await app.until(`!!document.querySelector('.th.pane .cua-pv .cua-open')`, 30_000);
        await app.until(`!!document.querySelector('.th.pane .cua-pv img')`, 15_000).catch(() => {});
        await shot(app, view, `${view.name}-${mode}-preview`);
        await app.run(`(document.querySelector('.th.pane .cua-pv .cua-open').click(), true)`);
        await app.until(`!!document.querySelector('.th.pane .cua-big[style]')`, 10_000);
        await new Promise((r) => setTimeout(r, 200));
        const m = await app.run(MEASURE);
        assert.ok(m, `${mode}: the enlarged view is drawn`);
        const at = `${view.name} ${mode} (${m.form}): ${J(m)}`;
        assert.ok(Math.abs(m.styleLeft + m.slotLeft) < 0.5, `the view starts at the pane's start edge: ${at}`);
        assert.ok(Math.abs(m.big.left - m.pane.left) <= 1, `its left is the pane's: ${at}`);
        assert.ok(m.big.right <= m.pane.right + 0.5 && m.big.right <= m.vw + 0.5, `never past the pane's end edge or the viewport's: ${at}`);
        assert.equal(m.overflow, 0, `nothing scrolls sideways: ${at}`);
        for (const [what, b] of [["Stop computer use", m.stop], ["close", m.close]]) {
          assert.ok(b && b.left >= m.big.left - 0.5 && b.right <= m.big.right + 0.5 && b.right <= m.vw + 0.5, `${what} in sight: ${at}`);
        }
        inColumn(m, at);
        fingerTaps(m, view.finger, at);
        assert.deepEqual(await lintCua(app, view.finger), [], `${mode}: the linter finds nothing of computer use's`);
        await shot(app, view, `${view.name}-${mode}-expanded`);
        await app.run(`(document.querySelector('.th.pane .cua-big-x').click(), true)`);
        await app.until(`!document.querySelector('.th.pane .cua-big')`, 5_000);
        if (view.tileBar) await tileBeside(app, view, mode, thread);
        await hold(app, null);
        await app.until(`!document.querySelector('.th.pane .cua:not(.lsp)')`, 15_000).catch(() => {});
        for (const kind of ["android", "browser"]) await session(app, view, mode, thread, kind);
      }
    } finally {
      await hold(app, null).catch(() => {});
      await app.close();
    }
  });
}

/** Five points across a control, and at each what a press there meets when it is not the control. */
const REACH = (sel) => `(() => {
  const el = document.querySelector(${J(sel)});
  if (!el) return ['not drawn'];
  const r = el.getBoundingClientRect();
  return [0.1, 0.3, 0.5, 0.7, 0.9].map((x) => document.elementFromPoint(r.left + r.width * x, r.top + r.height / 2)).filter((h) => !h || !(h === el || el.contains(h))).map((h) => (h ? h.tagName + '.' + String(h.className?.baseVal ?? h.className) : 'nothing'));
})()`;
const DOCKED = `document.querySelector('.th.pane .rdk-q')`;

for (const [name, form] of [
  ["desktop-1680", "tile"],
  ["desktop-1440", "wide"],
  ["tablet-834", null],
]) {
  const view = VIEWS.find((v) => v.name === name);
  test(`a docked question never covers a preview's stop or close (${name})`, { timeout: 240_000 }, async (t) => {
    const app = await openAppWithRoom({ width: view.width, height: view.height, hover: !view.finger, chrome: view.finger ? FINGER : [], quiet: true, signal: t.signal });
    try {
      if (view.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const { id } = await ownThread(app, "Checking the payout screens");
      const asked = "Walk through the payout screens and say what is off.";
      assert.equal((await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(asked)} }).answer`)).ok, true);
      await app.until(`document.querySelectorAll('.th article.ag:not([data-ahead])').length >= 1 && (() => { const r = __pill.the().row('thread', ${J(id)}); return !!r && !r.turn && r.state !== 'running' && r.state !== 'queued'; })()`, 60_000);
      const long = Array.from({ length: 40 }, (_, n) => `Screen ${n + 1}: the totals line up with the ledger.`).join("\n\n");
      const told = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread: id, entries: [{ kind: "text", text: long }] }) }).then((r) => r.json());
      assert.equal(told.ok, true, J(told));
      await hold(app, id);
      await app.until(`!!document.querySelector('.th.pane .cua-pv .cua-open')`, 30_000);
      await app.until(`${DOCKED}?.textContent === ${J(asked)}`, 20_000);
      await new Promise((r) => setTimeout(r, 500));
      if (form) assert.equal(await app.run(`document.querySelector('.th.pane .cua-pv').dataset.form`), form, name);
      if (!view.finger) assert.deepEqual(await app.run(REACH(".th.pane .rdk-q")), [], "over the messages the question takes its own press");

      if (form === "tile") {
        // Moved over the question by its head, as a person moves it out of the way: the Tile is what is seen and pressed.
        const from = await app.run(`(() => { const h = document.querySelector('.th.pane .cua-pv > .cua-hd').getBoundingClientRect(), q = ${DOCKED}.getBoundingClientRect(); return { x: Math.round(h.left + 24), y: Math.round(h.top + h.height / 2), by: Math.round(q.right - h.right - 8) }; })()`);
        const mouse = (type, x) => app.send("Input.dispatchMouseEvent", { type, x, y: from.y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
        await mouse("mousePressed", from.x);
        for (let i = 1; i <= 8; i++) await mouse("mouseMoved", from.x + Math.round((from.by * i) / 8));
        await mouse("mouseReleased", from.x + from.by);
        await app.until(`!!document.querySelector('.th.pane .cua-pv[data-moved]')`, 5_000);
        const met = await app.run(`(() => { const a = document.querySelector('.th.pane .cua-pv').getBoundingClientRect(), b = ${DOCKED}.getBoundingClientRect(); return { x: Math.min(a.right, b.right) - Math.max(a.left, b.left), y: Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) }; })()`);
        assert.ok(met.x > 20 && met.y > 8, `the Tile lies over the question: ${J(met)}`);
        assert.deepEqual(await app.run(REACH(".th.pane .cua-pv > .cua-hd")), [], "the Tile's head, over the question");
        assert.deepEqual(await app.run(REACH(".th.pane .cua-pv .cua-stop")), [], "and its stop");
      }

      await app.run(`(document.querySelector('.th.pane .cua-pv .cua-open').click(), true)`);
      await app.until(`!!document.querySelector('.th.pane .cua-big[style]')`, 10_000);
      await new Promise((r) => setTimeout(r, 300));
      assert.equal(await app.run(`!!(${DOCKED})`), true, "the question is still the one being answered");
      assert.deepEqual(await app.run(REACH(".th.pane .cua-big > .cua-hd .cua-stop")), [], "Stop computer use, all of it");
      assert.deepEqual(await app.run(REACH(".th.pane .cua-big .cua-big-x")), [], "Close, all of it");
      assert.equal(await app.run(`getComputedStyle(${DOCKED}).visibility`), "hidden", "under the enlarged view it is out of the Tab order");
      assert.deepEqual(await lintCua(app, view.finger), [], "the linter finds nothing of computer use's");
      await shot(app, view, `${view.name}-docked-expanded`);

      await app.run(`(document.querySelector('.th.pane .cua-big-x').click(), true)`);
      await app.until(`!document.querySelector('.th.pane .cua-big') && getComputedStyle(${DOCKED}).visibility === 'visible'`, 5_000);
    } finally {
      await hold(app, null).catch(() => {});
      await app.close();
    }
  });
}
