// A spreadsheet's note marker at its edges (waves/active #32060, Review 1 #32143 M1/M2, Review 2 #33968 N1/N2):
//
//   N1  A noted text cell with a list rule: the marker steps in past the list button at the end corner (1px + 20px +
//       3px), never under or over it, and the cell keeps the marker's room in from the button (51px; a finger's 67px,
//       the marker's whole touch area). A real list rule keeps that room at rest: a press that shows the button never
//       widens its column nor moves the columns beside it (#46857 Minor 1, the workbook of its own below), a number's
//       too, its digits in line with the unnoted ones under it at rest. A column with a width of its own never moves:
//       its noted list cell keeps its words whole instead (#52189).
//   M1  A number aligned left, centred or justified (an xlsx format) runs like text: its cell is not `is-num`, so its
//       marker takes the end corner and its words stand where its unnoted neighbours' do. Aligned live, from the
//       sheet's own Align left (#35138 Note 3): the format, `standsRight` and the class, end to end.
//   R1  Any cell aligned right (a header, a number stored as text) stands on the right edge as a number does: `is-num`,
//       its marker at the left corner, its words where its unnoted neighbours' are (#35138 Note 2). Aligned live too.
//       So does an Arabic or Hebrew word with no alignment of its own; right to left, a number or a word aligned left
//       keeps its marker at the right corner, its words where its unnoted neighbours' are (#46857 Minor 3); so does an
//       English word with no alignment of its own, a list rule's cell too (#52189).
//   T1  Under a finger, a marker's whole 44px touch area stays clear of its cell's words, never only its badge: a press
//       on the words selects the cell (#35138 Note 1). Column A's number with a list rule in a narrow column: the
//       marker's and the button's areas meet over the gap between their faces, the marker's on top (locked), measured
//       in a column under 77px (#46857 Minor 2).
//   M2  Column A's number under a finger: its marker's 44px touch area starts at the cell's own left edge, never under
//       the sticky row head beside it (which lies over it).
//   N2  Right to left, a number's list button and marker share the left corner; a text cell's share the end corner
//       either way. Under a finger their touch areas meet halfway across the 3px between them, never over each other.
//   V1  A cell aligned live (Align left, Align right) sits level with its unformatted neighbours: every cell's words
//       stand at its bottom unless its format says otherwise, as centred as ever at a row's own height; Top, Middle
//       and Bottom still part in a taller row (#46857 Minor 4). A short row of its own height and a wrapped cell never
//       grow for it, their words balanced (#55880 P2-2); a cell being edited keeps no padding (#55880 Minor 4).
//   S1  The list rule's room at rest on a first sheet named "Sheet1" too (the name the editor falls back to before the
//       engine is there), read again after an edit and on a sheet switch (#55880 P2-1).
//   E1  An Enter from the last row in view brings the next row whole into view, a phone's too (itm_01MAETNKQMBY4Q9CRF66W1KFQZ).
//
// Measured in a real Chromium on the real hub, at a desktop (fine pointer), a tablet and a phone (a finger). The source
// rules these come from are held in sheet-marker-edges.test.mjs, which needs no page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { crc32 } from "node:zlib";
import { HUB, cmd, hubRead, registerKept, seedDeliverables } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SHOTS = process.env.PILL_SHOTS ? resolve(process.env.PILL_SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

// ------------------------------------------------------------------ the page

const MAIN = "section.dlv:not([data-placement=inline])";
const R = `const R = (e) => { const r = e.getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, w: r.width, h: r.height }; };`;

/** In the page: the noted A2 (a word) and B3 (a number), dressed as each edge needs, measured, and put back. */
const MEASURE = `(async () => { ${R}
  const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  const s = document.querySelector(${J(MAIN)});
  const td = (a) => s.querySelector('.dlv-grid td[data-cell="' + a + '"]');
  const a2 = td('1:0'), b3 = td('2:1');
  const coarse = matchMedia('(pointer: coarse)').matches;
  const wordsOf = (cell) => { const t = [...(cell.querySelector('.dlv-cell-v') ?? cell).childNodes].find((n) => n.nodeType === 3 && n.textContent.trim()); if (!t) return null; const r = document.createRange(); r.selectNodeContents(t); return R(r); };
  const name = (e) => !e ? 'none' : e.tagName.toLowerCase() + (e.getAttribute('class') ? '.' + e.getAttribute('class').split(' ').join('.') : '') + (e.dataset?.cell ? '[' + e.dataset.cell + ']' : '');
  const afterBox = (el) => { const c = getComputedStyle(el, '::after'); if (c.content === 'none') return null; const r = R(el), m = new DOMMatrixReadOnly(c.transform === 'none' ? undefined : c.transform);
    const left = r.left + el.clientLeft + parseFloat(c.left) + m.m41, top = r.top + el.clientTop + parseFloat(c.top) + m.m42; return { left, top, right: left + parseFloat(c.width), bottom: top + parseFloat(c.height), w: parseFloat(c.width), h: parseFloat(c.height) }; };
  // A list rule on a cell: its class and a list button as the editor draws it (sheet-po2b.css), taken out by undo().
  const dress = (cell, { num, rtl, list, centred }) => {
    const had = { cls: cell.className, dir: cell.getAttribute('dir'), style: cell.getAttribute('style') };
    cell.classList.toggle('is-num', !!num);
    if (rtl) cell.setAttribute('dir', 'rtl');
    if (centred) cell.classList.remove('is-left');
    let btn = null;
    if (list) { btn = document.createElement('button'); btn.type = 'button'; btn.className = 'dlv-list-btn'; btn.tabIndex = -1; cell.classList.add('has-list'); cell.append(btn); }
    return { btn, undo: () => { btn?.remove(); cell.className = had.cls; had.dir === null ? cell.removeAttribute('dir') : cell.setAttribute('dir', had.dir); had.style === null ? cell.removeAttribute('style') : cell.setAttribute('style', had.style); } };
  };
  // A marker and a list button sharing a corner: where each stands, the cell's words, and whose a press is along the
  // row's middle line across the two, at the halfway point and either side of it.
  const pair = async (cell, opts) => {
    const d = dress(cell, { ...opts, list: true });
    try {
      await frame();
      const b = cell.querySelector('.dlv-marker'), btn = d.btn, cs = getComputedStyle(cell), rtl = cs.direction === 'rtl';
      const mk = R(b), bt = R(btn), c = R(cell);
      const whose = (x, y) => { const e = document.elementFromPoint(x, y); return e?.closest('.dlv-marker') === b ? 'marker' : e?.closest('.dlv-list-btn') === btn ? 'button' : name(e); };
      const cy = (mk.top + mk.bottom) / 2, mx = (mk.left + mk.right) / 2, bx = (bt.left + bt.right) / 2, by = (bt.top + bt.bottom) / 2;
      const mid = rtl ? (bt.right + mk.left) / 2 : (mk.right + bt.left) / 2, inward = rtl ? 1 : -1;
      const hits = coarse ? {
        markerCentre: whose(mx, cy), buttonCentre: whose(bx, by),
        markerSideOfMid: whose(mid + inward * 0.75, cy), buttonSideOfMid: whose(mid - inward * 0.75, cy),
        markerEdge: whose(rtl ? mk.left + 0.5 : mk.right - 0.5, cy), buttonEdge: whose(rtl ? bt.right - 0.5 : bt.left + 0.5, by),
        marker21In: whose(mx + inward * 21, cy), marker21Up: whose(mx, cy - 21), marker21Down: whose(mx, cy + 21),
      } : null;
      return { rtl, cell: c, marker: mk, button: bt, mid, padEnd: parseFloat(rtl ? cs.paddingLeft : cs.paddingRight), words: wordsOf(cell), markerArea: afterBox(b), buttonArea: afterBox(btn), hits };
    } finally { d.undo(); }
  };
  const out = { coarse, n1: null, n1rtl: null, n2: null, m2: null, m2list: null, plain: null };
  // N1: A2 is a word; with a list rule, left to right and right to left (there as a centred one: words at the left edge
  // have their marker at the other corner, R1).
  out.n1 = await pair(a2, {});
  out.n1rtl = await pair(a2, { rtl: true, centred: true });
  // N2: A2 as a number, right to left, with a list rule.
  out.n2 = await pair(a2, { num: true, rtl: true });
  // M2: A2 as a number (column A, beside the row head), under a finger.
  {
    const d = dress(a2, { num: true });
    try {
      await frame();
      const b = a2.querySelector('.dlv-marker'), th = a2.parentElement.querySelector('th'), area = afterBox(b), mk = R(b), cy = (mk.top + mk.bottom) / 2;
      const whose = (x) => { const e = document.elementFromPoint(x, cy); return e?.closest('.dlv-marker') === b ? 'marker' : name(e); };
      out.m2 = { th: R(th), cell: R(a2), marker: mk, area, words: wordsOf(a2), padLeft: parseFloat(getComputedStyle(a2).paddingLeft), z: { th: getComputedStyle(th).zIndex, marker: getComputedStyle(b).zIndex },
        hits: area ? { areaStart: whose(area.left + 0.5), areaEnd: whose(area.right - 0.5), centre: whose((mk.left + mk.right) / 2), rowHead: whose(R(th).right - 1) } : null };
    } finally { d.undo(); }
  }
  // T1: column A's number with a list rule, left to right: the marker at the left corner, the button at the end.
  {
    const d = dress(a2, { num: true, list: true });
    try {
      await frame();
      const b = a2.querySelector('.dlv-marker'), btn = d.btn, area = afterBox(b), mk = R(b), bt = R(btn), cy = (mk.top + mk.bottom) / 2, by = (bt.top + bt.bottom) / 2;
      const whose = (x, y) => { const e = document.elementFromPoint(x, y); return e?.closest('.dlv-marker') === b ? 'marker' : e?.closest('.dlv-list-btn') === btn ? 'button' : name(e); };
      out.m2list = { cell: R(a2), marker: mk, button: bt, area, buttonArea: afterBox(btn),
        hits: area ? { areaStart: whose(area.left + 0.5, cy), areaEnd: whose(area.right - 0.5, cy), buttonCentre: whose((bt.left + bt.right) / 2, by), buttonFaceStart: whose(bt.left + 0.5, by) } : null };
    } finally { d.undo(); }
  }
  // T1: B3, a noted number away from column A: its centred touch area and its digits.
  {
    const b = b3.querySelector('.dlv-marker');
    out.plain = { num: b3.classList.contains('is-num'), cell: R(b3), marker: R(b), area: afterBox(b), words: wordsOf(b3), padLeft: parseFloat(getComputedStyle(b3).paddingLeft) };
  }
  return out;
})()`;

for (const [width, height] of [[1440, 900], [834, 1194], [390, 844]]) {
  const touch = width < 1024;
  test(`at ${width}${touch ? " (a finger)" : ""}: a note marker at its edges: a list button, a number aligned left and a header right (live), column A, a finger's reach`, { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 300_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (touch) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      }
      const w = seedDeliverables(app.hub);
      // Notes on Summary!A2 ("Gulf", a word beside the row head), B3 (25000, a number) and C1 ("Spent", a header).
      for (const range of ["A2", "B3", "C1"]) cmd(app.hub, "deliverable.note_add", { deliverable: w.deliverable, revision: w.head, selector: { kind: "cells", sheet_name: "Summary", range }, body: `Check ${range} against the October actuals.`, send: true }, w.thread);
      await sleep(500);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.deliverable)} } })`);
      await app.until(`document.querySelectorAll(${J(`${MAIN} .dlv-grid td.has-note .dlv-marker`)}).length >= 3`, 40_000);
      await sleep(600);
      const got = await app.run(MEASURE);
      console.log(`  ${width}: ${J(got)}`);
      assert.equal(got.coarse, touch, "the pointer as the device's");

      // N1 and N2: the marker clear of the list button, the words clear of the marker, and the cell's room kept.
      for (const [k, p] of Object.entries({ n1: got.n1, n1rtl: got.n1rtl, n2: got.n2 })) {
        assert.equal(p.rtl, k !== "n1", `${k}: direction: ${J(p)}`);
        if (p.rtl) assert.ok(p.marker.left >= p.button.right + 2 && p.button.left - p.cell.left <= 2, `${k}: right to left, the button at the left, the marker past it: ${J(p)}`);
        else assert.ok(p.marker.right <= p.button.left - 2 && p.cell.right - p.button.right <= 2, `${k}: the button at the end, the marker before it: ${J(p)}`);
        assert.ok(p.padEnd >= (touch ? 67 : 51) - 0.01, `${k}: the cell keeps the marker's room in from the button: ${J(p)}`);
        if (p.words) assert.ok(p.rtl ? p.words.left >= p.marker.right - 0.5 : p.words.right <= p.marker.left + 0.5, `${k}: the words clear of the marker: ${J(p)}`);
        if (!touch) {
          assert.equal(p.markerArea, null, `${k}: no touch area without a finger`);
          continue;
        }
        const h = p.hits;
        assert.deepEqual(
          { markerCentre: h.markerCentre, buttonCentre: h.buttonCentre, markerEdge: h.markerEdge, buttonEdge: h.buttonEdge, markerSideOfMid: h.markerSideOfMid, buttonSideOfMid: h.buttonSideOfMid, marker21In: h.marker21In, marker21Up: h.marker21Up, marker21Down: h.marker21Down },
          { markerCentre: "marker", buttonCentre: "button", markerEdge: "marker", buttonEdge: "button", markerSideOfMid: "marker", buttonSideOfMid: "button", marker21In: "marker", marker21Up: "marker", marker21Down: "marker" },
          `${k}: each press is its own target's, split halfway across the gap: ${J(p)}`,
        );
        // The two areas meet at the midpoint, neither over the other; the marker's stays 44 by 44.
        const m = p.markerArea, b = p.buttonArea;
        // T1: the cell's room reaches past the marker's area: a press on the words is the cell's (#35138 Note 1).
        assert.ok(p.padEnd >= (p.rtl ? m.right - p.cell.left - 1 : p.cell.right - 1 - m.left) - 0.01, `${k}: the cell keeps the marker's whole area in from the button: ${J({ padEnd: p.padEnd, m, cell: p.cell })}`);
        if (p.words) assert.ok(p.rtl ? p.words.left >= m.right - 0.5 : p.words.right <= m.left + 0.5, `${k}: the words clear of the marker's area: ${J({ words: p.words, m })}`);
        assert.ok(Math.abs(m.w - 44) <= 0.01 && Math.abs(m.h - 44) <= 0.01, `${k}: the marker's area 44 by 44: ${J(m)}`);
        assert.ok(Math.abs(b.h - 44) <= 0.01 && b.w >= 33 - 0.01, `${k}: the button's area 44 tall, from the midpoint out: ${J(b)}`);
        if (p.rtl) assert.ok(Math.abs(m.left - p.mid) <= 0.5 && Math.abs(b.right - p.mid) <= 0.5, `${k}: the areas meet at ${p.mid}: ${J({ m, b })}`);
        else assert.ok(Math.abs(m.right - p.mid) <= 0.5 && Math.abs(b.left - p.mid) <= 0.5, `${k}: the areas meet at ${p.mid}: ${J({ m, b })}`);
      }

      // M2: column A's number under a finger: the touch area starts inside the cell, past the row head.
      const z = got.m2;
      assert.ok(z.marker.left - z.cell.left <= 4, `M2: a number's marker at the left corner: ${J(z)}`);
      if (touch) {
        assert.ok(z.area.left >= z.th.right - 0.5, `M2: the touch area never under the row head: ${J(z)}`);
        assert.ok(Math.abs(z.area.w - 44) <= 0.01 && Math.abs(z.area.h - 44) <= 0.01, `M2: still 44 by 44: ${J(z.area)}`);
        assert.deepEqual(z.hits, { areaStart: "marker", areaEnd: "marker", centre: "marker", rowHead: z.hits.rowHead }, `M2: every press across the area is the marker's: ${J(z)}`);
        assert.notEqual(z.hits.rowHead, "marker", `M2: the row head stays the row head's: ${J(z)}`);
        // T1: its digits start past the area (44px), never under it.
        assert.ok(z.padLeft >= z.area.right - z.cell.left - 1 - 0.01, `M2: the cell's room reaches past the area: ${J(z)}`);
        if (z.words) assert.ok(z.words.left >= z.area.right - 0.5, `M2: the digits clear of the area: ${J(z)}`);
        // T1: with a list rule, each face its own and the marker's whole area the marker's; the button keeps its centre.
        const l = got.m2list;
        assert.deepEqual(l.hits, { areaStart: "marker", areaEnd: "marker", buttonCentre: "button", buttonFaceStart: "button" }, `M2 with a list: each face its own: ${J(l)}`);
        assert.ok(l.button.left >= l.marker.right + 2, `M2 with a list: the faces apart: ${J(l)}`);
        // T1: a noted number elsewhere: its centred area clear of its digits (39px).
        const pl = got.plain;
        assert.ok(pl.num && pl.area, `T1: B3 a number with a touch area: ${J(pl)}`);
        assert.ok(pl.padLeft >= pl.area.right - pl.cell.left - 1 - 0.01, `T1: the cell's room reaches past the area: ${J(pl)}`);
        if (pl.words) assert.ok(pl.words.left >= pl.area.right - 0.5, `T1: the digits clear of the area: ${J(pl)}`);
      } else assert.equal(z.area, null, "M2: no touch area without a finger");

      // M1 and R1, live (#35138 Notes 2 and 3): the sheet's own Align left on B3 (noted) and B2 (not), Align right on C1
      // (a noted header) and B1 (not), through the engine's format, `standsRight` and the class the grid draws.
      const td = (rc) => `${MAIN} .dlv-grid td[data-cell="${rc}"]`;
      const pick = async (rc, side) => {
        const p = await app.run(`(() => { const e = document.querySelector(${J(td(rc))}); e.scrollIntoView({ block: "nearest", inline: "nearest" }); const r = e.getBoundingClientRect(); return { x: ${J(side)} === "left" ? r.left + 8 : ${J(side)} === "right" ? r.right - 8 : r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
        await app.until(`document.querySelector(${J(td(rc))})?.getAttribute("aria-selected") === "true"`, 15_000);
      };
      const align = async (rc, side, label) => {
        await pick(rc, side);
        const tool = `(document.querySelector(${J(`${MAIN} .dlv-sheet-tools [aria-label="${label}"]`)}) ?? document.querySelector(${J(`.dlv-sheet-tools [aria-label="${label}"]`)}))`;
        assert.equal(await app.run(`${tool}?.disabled ?? "missing"`), false, `${label} on ${rc}: the sheet's tool there and on`);
        await app.run(`(${tool}.click(), true)`);
      };
      const isNum = (rc) => `document.querySelector(${J(td(rc))})?.classList.contains("is-num")`;
      const cellNow = (rc) => app.run(`(() => { ${R} const e = document.querySelector(${J(td(rc))}); const t = [...(e.querySelector('.dlv-cell-v') ?? e).childNodes].find((n) => n.nodeType === 3 && n.textContent.trim()); let words = null; if (t) { const g = document.createRange(); g.selectNodeContents(t); words = R(g); } const b = e.querySelector('.dlv-marker'); return { num: e.classList.contains("is-num"), align: getComputedStyle(e).textAlign, cell: R(e), words, marker: b ? R(b) : null }; })()`);
      assert.equal(await app.run(isNum("2:1")), true, "M1: B3 a number on the right edge before it is aligned");
      // The noted B3 first, picked at its words' side (its marker at the left corner), then B2.
      await align("2:1", "right", "Align left");
      await app.until(`!${isNum("2:1")}`, 20_000);
      await align("1:1", "centre", "Align left");
      await app.until(`!${isNum("1:1")}`, 20_000);
      await sleep(300);
      const q = { noted: await cellNow("2:1"), unnoted: await cellNow("1:1") };
      assert.ok(q.noted.words && q.unnoted.words && q.noted.marker, `M1: both cells' words, the noted one's marker: ${J(q)}`);
      assert.ok(Math.abs(q.noted.words.left - q.unnoted.words.left) <= 0.5, `M1: a noted number aligned left never indented: ${J(q)}`);
      assert.ok(q.noted.cell.right - q.noted.marker.right <= 4 && q.noted.words.right <= q.noted.marker.left, `M1: its marker at the end corner, clear of the words: ${J(q)}`);
      // V1: aligned left by the tool (the engine's alignment: bottom), level with A3 beside it, which has no format.
      const a3 = await cellNow("2:0");
      assert.ok(Math.abs(q.noted.words.top - a3.words.top) <= 1, `V1: B3 aligned left level with A3: ${J({ b3: q.noted, a3 })}`);
      // R1: the noted header C1, picked at its words' side (its marker at the end corner), then B1.
      assert.equal(await app.run(isNum("0:2")), false, "R1: C1 a word, not on the right edge before it is aligned");
      await align("0:2", "left", "Align right");
      await app.until(isNum("0:2"), 20_000);
      await align("0:1", "centre", "Align right");
      await app.until(isNum("0:1"), 20_000);
      await sleep(300);
      const h = { noted: await cellNow("0:2"), unnoted: await cellNow("0:1") };
      assert.ok(h.noted.words && h.unnoted.words && h.noted.marker, `R1: both headers' words, the noted one's marker: ${J(h)}`);
      assert.ok(Math.abs((h.noted.cell.right - h.noted.words.right) - (h.unnoted.cell.right - h.unnoted.words.right)) <= 0.5, `R1: a noted word aligned right never indented from its unnoted neighbour: ${J(h)}`);
      assert.ok(h.noted.marker.left - h.noted.cell.left <= 4, `R1: its marker at the left corner: ${J(h)}`);
      // V1: aligned right by the tool, level with A1 beside it, which has no format.
      const a1 = await cellNow("0:0");
      assert.ok(Math.abs(h.noted.words.top - a1.words.top) <= 1, `V1: C1 aligned right level with A1: ${J({ c1: h.noted, a1 })}`);

      // Pictures (PILL_SHOTS), Ink and Paper: A2 a word with a list rule (N1), left as dressed; B2:B3 aligned left (M1)
      // and B1:C1 right (R1), live. The page closes after.
      if (SHOTS) {
        await app.run(`(() => { const s = document.querySelector(${J(MAIN)}), a2 = s.querySelector('.dlv-grid td[data-cell="1:0"]');
          const btn = document.createElement('button'); btn.type = 'button'; btn.className = 'dlv-list-btn'; btn.tabIndex = -1;
          btn.innerHTML = '<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M3 4.5 6 7.5 9 4.5" /></svg>'; a2.classList.add('has-list'); a2.append(btn);
          return true; })()`);
        for (const m of ["ink", "paper"]) {
          await app.run(`(() => { document.documentElement.dataset.mode = ${J(m)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(m)})); return true; })()`);
          await sleep(400);
          await app.shot(join(SHOTS, `${width}-${m}-sheet-marker-edges.png`));
        }
      }
    } finally {
      await app.close();
    }
  });
}

// ------------------------------------------------------------------ a workbook of its own (#46857, enter-fold)

/** A zip with its entries stored (no compression): enough for an .xlsx. */
function zip(files) {
  const locals = [], centrals = [];
  let at = 0;
  for (const [name, text] of Object.entries(files)) {
    const data = Buffer.from(text, "utf8"), nameBytes = Buffer.from(name, "utf8"), crc = crc32(data) >>> 0;
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0); local.writeUInt16LE(20, 4); local.writeUInt16LE(0x21, 12);
    local.writeUInt32LE(crc, 14); local.writeUInt32LE(data.length, 18); local.writeUInt32LE(data.length, 22); local.writeUInt16LE(nameBytes.length, 26);
    locals.push(local, nameBytes, data);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0); central.writeUInt16LE(20, 4); central.writeUInt16LE(20, 6); central.writeUInt16LE(0x21, 14);
    central.writeUInt32LE(crc, 16); central.writeUInt32LE(data.length, 20); central.writeUInt32LE(data.length, 24); central.writeUInt16LE(nameBytes.length, 28); central.writeUInt32LE(at, 42);
    centrals.push(central, nameBytes);
    at += 30 + nameBytes.length + data.length;
  }
  const dir = Buffer.concat(centrals), end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(Object.keys(files).length, 8); end.writeUInt16LE(Object.keys(files).length, 10); end.writeUInt32LE(dir.length, 12); end.writeUInt32LE(at, 16);
  return Buffer.concat([...locals, dir, end]);
}

/**
 * "Edges": column A narrow (no word past 72px; the noted A2 empty, so with a list button it stays under 77px), a real list rule on B2:B3, Arabic and Hebrew words with no alignment
 * of their own, numbers and words aligned left, and a row of Top, Middle and Bottom; numbers with a list rule (F2:F3),
 * and a list rule in a column with a width of its own (G, 104px: "On track" whole beside a marker, cut short with a list
 * button's room taken too); rows with a height of their own (8 and 9 short, 15pt and 15.75pt; 11 tall, 45pt, its B11
 * noted) and row 10's wrapped cells (C10, and D10 aligned to the bottom); 60 rows, so the grid scrolls.
 * Styles: 1 aligned left (the engine's alignment, its vertical left to the default), 2 top, 3 middle, 4 bottom, 5
 * wrapped, 6 wrapped and aligned to the bottom.
 */
const FOUR = "One\nTwo\nThree\nFour";
const EDGES = [
  ["Region", "Status", "Name", "Amount", "Words", "Forecast", "Review"],
  ["", "On track", "مرحبا بكم", [1234, 1], ["Left words", 1], 125000, "On track"],
  [3, "At risk", "שלום עולם", [5678, 1], ["More words", 1], 140000, "At risk"],
  ["plain", ["top", 2], ["middle", 3], ["bottom", 4], ["left", 1]],
  ...Array.from({ length: 56 }, (_, i) => (i === 5 ? [i + 5, `Line ${i + 5}`, [FOUR, 5], [FOUR, 6], ""] : [i + 5, `Line ${i + 5}`, "", i * 10, ""])),
];
const EDGES_SHEET = {
  name: "Edges",
  rows: EDGES,
  heights: { 8: 15, 9: 15.75, 11: 45 },
  cols: `<cols><col min="7" max="7" width="14.857" customWidth="1"/></cols>`,
  lists: [["B2:B3 G2:G3", '"On track,At risk,Over"'], ["F2:F3", '"125000,140000,98000"']],
};
/**
 * "Sheet1", Excel's own first name, and "Plan" after it, notes on B2 and C2 of both: a list rule on Sheet1's B2 and on
 * Plan's C2, and one on Sheet1's C2 that reads A5, empty (no list) until something is typed there.
 */
const NAMED_SHEETS = [
  { name: "Sheet1", rows: [["Region", "Status", "Choice", "Note"], ["Gulf", "On track", "Open", "x"], ["Levant", "At risk", "Open", "x"], ["Egypt", "Over", "Open", "x"], ["", "Over", "Open", "x"]], lists: [["B2", '"On track,At risk,Over"'], ["C2", "$A$5:$A$5"]] },
  { name: "Plan", rows: [["Region", "Status", "Choice", "Note"], ["Gulf", "On track", "Open", "x"]], lists: [["C2", '"Open,Shut"']] },
];
function workbook(sheets) {
  const esc = (v) => String(v).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const col = (i) => String.fromCharCode(65 + i);
  const cell = (v, ref) => {
    const [val, s] = Array.isArray(v) ? v : [v, 0];
    const st = s ? ` s="${s}"` : "";
    if (val === "") return "";
    return typeof val === "number" ? `<c r="${ref}"${st}><v>${val}</v></c>` : `<c r="${ref}"${st} t="inlineStr"><is><t xml:space="preserve">${esc(val)}</t></is></c>`;
  };
  const sheetXml = ({ rows, heights = {}, cols = "", lists }) => {
    const data = rows.map((row, r) => `<row r="${r + 1}"${heights[r + 1] ? ` ht="${heights[r + 1]}" customHeight="1"` : ""}>${row.map((v, c) => cell(v, `${col(c)}${r + 1}`)).join("")}</row>`).join("");
    const rules = lists.map(([at, list]) => `<dataValidation type="list" allowBlank="1" showErrorMessage="1" sqref="${at}"><formula1>${list}</formula1></dataValidation>`).join("");
    return `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">${cols}<sheetData>${data}</sheetData><dataValidations count="${lists.length}">${rules}</dataValidations></worksheet>`;
  };
  const each = (f) => sheets.map((s, i) => f(s, i + 1)).join("");
  const xf = (align) => `<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"${align ? ` applyAlignment="1"><alignment ${align}/></xf>` : "/>"}`;
  return zip({
    "[Content_Types].xml": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>${each((_, n) => `<Override PartName="/xl/worksheets/sheet${n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>`)}<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>`,
    "_rels/.rels": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>`,
    "xl/workbook.xml": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>${each((s, n) => `<sheet name="${s.name}" sheetId="${n}" r:id="rId${n}"/>`)}</sheets></workbook>`,
    "xl/_rels/workbook.xml.rels": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${each((_, n) => `<Relationship Id="rId${n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet${n}.xml"/>`)}<Relationship Id="rId${sheets.length + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>`,
    "xl/styles.xml": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="7">${xf("")}${xf('horizontal="left"')}${xf('vertical="top"')}${xf('vertical="center"')}${xf('vertical="bottom"')}${xf('wrapText="1"')}${xf('vertical="bottom" wrapText="1"')}</cellXfs></styleSheet>`,
    ...Object.fromEntries(sheets.map((s, i) => [`xl/worksheets/sheet${i + 1}.xml`, sheetXml(s)])),
  });
}

/** In the page: a cell's box, its words', its marker's and its marker's touch area. */
const CELL_READ = `${R}
  const wordsOf = (cell) => { const t = [...(cell.querySelector('.dlv-cell-v') ?? cell).childNodes].find((n) => n.nodeType === 3 && n.textContent.trim()); if (!t) return null; const r = document.createRange(); r.selectNodeContents(t); return R(r); };
  const afterBox = (el) => { const c = getComputedStyle(el, '::after'); if (c.content === 'none') return null; const r = R(el), m = new DOMMatrixReadOnly(c.transform === 'none' ? undefined : c.transform);
    const left = r.left + el.clientLeft + parseFloat(c.left) + m.m41, top = r.top + el.clientTop + parseFloat(c.top) + m.m42; return { left, top, right: left + parseFloat(c.width), bottom: top + parseFloat(c.height), w: parseFloat(c.width), h: parseFloat(c.height) }; };
  const td = (rc) => document.querySelector(${J(MAIN)} + ' .dlv-grid td[data-cell="' + rc + '"]');
  const read = (rc) => { const e = td(rc); if (!e) return null; const b = e.querySelector('.dlv-marker'), btn = e.querySelector('.dlv-list-btn'), cs = getComputedStyle(e), v = e.querySelector('.dlv-cell-v');
    return { cut: !!v && v.scrollWidth > v.clientWidth, cls: e.className, valign: cs.verticalAlign, padL: parseFloat(cs.paddingLeft), padR: parseFloat(cs.paddingRight), cell: R(e), words: wordsOf(e), marker: b ? R(b) : null, area: b ? afterBox(b) : null, button: btn ? R(btn) : null, next: e.nextElementSibling ? R(e.nextElementSibling) : null }; };`;

for (const [width, height] of [[1440, 900], [834, 1194], [390, 844]]) {
  const touch = width < 1024;
  test(`at ${width}${touch ? " (a finger)" : ""}: a real list rule's room at rest, column A under 77px, right-to-left words and left-aligned cells, Top/Middle/Bottom, and an Enter past the fold`, { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 300_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (touch) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      }
      const w = seedDeliverables(app.hub);
      const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
      const deliverable = registerKept(app.hub, { project: w.project, thread: w.thread, name: "Edges.xlsx", mime: XLSX, bytes: workbook([EDGES_SHEET]) });
      const d = hubRead(app.hub, "deliverables.get", { deliverable });
      const head = d.head?.id ?? d.deliverable?.head_revision;
      assert.ok(head, `Edges.xlsx committed: ${J(d).slice(0, 400)}`);
      for (const range of ["A2", "B2", "C2", "D2", "E2", "F2", "G2", "B11"]) cmd(app.hub, "deliverable.note_add", { deliverable, revision: head, selector: { kind: "cells", sheet_name: "Edges", range }, body: `Check ${range}.`, send: true }, w.thread);
      await sleep(500);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(deliverable)} } })`);
      await app.until(`document.querySelectorAll(${J(`${MAIN} .dlv-grid td.has-note .dlv-marker`)}).length >= 8`, 40_000);
      const sel = (rc) => `${MAIN} .dlv-grid td[data-cell="${rc}"]`;
      // Minor 1: the noted B2's list rule read at rest (a press has not shown its button yet).
      await app.until(`document.querySelector(${J(sel("1:1"))})?.classList.contains("has-list-rule")`, 20_000);
      await sleep(400);
      const look = (rcs) => app.run(`(() => { ${CELL_READ} return Object.fromEntries(${J(rcs)}.map((rc) => [rc, read(rc)])); })()`);
      // Pictures (PILL_SHOTS), Ink and Paper: at rest (the list cell's room kept, no button), pressed (its button shown),
      // right to left, and after an Enter past the fold.
      const shots = async (tag) => {
        if (!SHOTS) return;
        for (const m of ["ink", "paper"]) {
          await app.run(`(() => { document.documentElement.dataset.mode = ${J(m)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(m)})); return true; })()`);
          await sleep(400);
          await app.shot(join(SHOTS, `${width}-${m}-sheet-${tag}.png`));
        }
      };
      await shots("edges-rest");
      const at = await look(["1:1", "2:1", "0:1"]);
      const has = (x, c) => x.cls.split(/\s+/).includes(c);
      assert.ok(!has(at["1:1"], "has-list") && !at["1:1"].button, `Minor 1: no button before the press: ${J(at["1:1"])}`);
      assert.ok(!has(at["2:1"], "has-list-rule"), `Minor 1: an unnoted list cell keeps its room as before: ${J(at["2:1"])}`);
      // The press: a finger's tap where there is one, else the mouse; then the button shows.
      const p = await app.run(`(() => { const e = document.querySelector(${J(sel("1:1"))}); const r = e.getBoundingClientRect(); return { x: r.left + 10, y: r.top + r.height / 2 }; })()`);
      if (touch) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: p.x, y: p.y }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      }
      const picked = await app.until(`document.querySelector(${J(sel("1:1"))})?.getAttribute("aria-selected") === "true"`, touch ? 3_000 : 1).catch(() => false);
      if (!picked) for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
      await app.until(`!!document.querySelector(${J(sel("1:1") + " .dlv-list-btn")})`, 15_000);
      await sleep(300);
      const after = await look(["1:1", "0:1"]);
      const b0 = at["1:1"], b1 = after["1:1"];
      console.log(`  ${width} tap: ${J({ before: b0, after: b1, touch: !!picked })}`);
      assert.ok(Math.abs(b1.cell.w - b0.cell.w) <= 0.5, `Minor 1: the column keeps its width when the button shows: ${b0.cell.w} → ${b1.cell.w}`);
      assert.ok(Math.abs(b1.next.left - b0.next.left) <= 0.5 && Math.abs(after["0:1"].cell.w - at["0:1"].cell.w) <= 0.5, `Minor 1: the next column never moves: ${J({ b0: b0.next, b1: b1.next })}`);
      assert.ok(Math.abs(b1.marker.left - b0.marker.left) <= 0.5, `Minor 1: the marker never moves: ${J({ b0: b0.marker, b1: b1.marker })}`);
      assert.ok(b1.marker.right <= b1.button.left - 2 && (!b1.words || b1.words.right <= b1.marker.left + 0.5), `Minor 1: words, marker, button apart: ${J(b1)}`);
      if (touch) assert.ok(b1.words.right <= b1.area.left + 0.5 && b0.words.right <= b0.area.left + 0.5, `Minor 1: the words clear of the marker's area, before and after: ${J({ b0, b1 })}`);

      // Minor 2: column A under 77px, its noted cell dressed as a number with a list button (the empty A2: a 1-digit
      // number with a button is 77px whole): each face its own, and the marker's area over the gap between them.
      const narrow = await app.run(`(async () => { ${CELL_READ}
        const a = td('1:0'); const wasNum = a.classList.contains('is-num'); const btn = document.createElement('button'); btn.type = 'button'; btn.className = 'dlv-list-btn'; btn.tabIndex = -1; a.classList.add('has-list', 'is-num'); a.append(btn);
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        try { const x = read('1:0'), b = a.querySelector('.dlv-marker'); const mk = R(b), bt = R(btn), cy = (mk.top + mk.bottom) / 2, by = (bt.top + bt.bottom) / 2, area = afterBox(b), buttonArea = afterBox(btn);
          const whose = (px, py) => { const e = document.elementFromPoint(px, py); return e?.closest('.dlv-marker') === b ? 'marker' : e?.closest('.dlv-list-btn') === btn ? 'button' : (e ? e.tagName : 'none'); };
          return { ...x, num: a.classList.contains('is-num'), buttonArea, hits: area ? { areaStart: whose(area.left + 0.5, cy), areaEnd: whose(area.right - 0.5, cy), buttonCentre: whose((bt.left + bt.right) / 2, by), buttonFaceStart: whose(bt.left + 0.5, by) } : null };
        } finally { btn.remove(); a.classList.remove('has-list'); if (!wasNum) a.classList.remove('is-num'); } })()`);
      console.log(`  ${width} narrow: ${J(narrow)}`);
      assert.ok(narrow.num && narrow.cell.w < 77, `Minor 2: column A's noted number in a column under 77px: ${J(narrow)}`);
      if (touch) {
        assert.ok(narrow.area.right > narrow.buttonArea.left, `Minor 2: the two areas overlap over the gap (the lock exercised): ${J(narrow)}`);
        assert.deepEqual(narrow.hits, { areaStart: "marker", areaEnd: "marker", buttonCentre: "button", buttonFaceStart: "button" }, `Minor 2: each face its own, the marker's area whole: ${J(narrow)}`);
      }
      assert.ok(narrow.button.left >= narrow.marker.right + 2, `Minor 2: the faces apart: ${J(narrow)}`);

      // Minor 3, left to right: the noted Arabic C2 (no alignment of its own) stands right as the Hebrew C3 beside it.
      const ar = await look(["1:2", "2:2"]);
      assert.ok(has(ar["1:2"], "is-num") && has(ar["2:2"], "is-num"), `Minor 3: Arabic and Hebrew words stand right: ${J(ar)}`);
      assert.ok(ar["1:2"].marker.left - ar["1:2"].cell.left <= 4, `Minor 3: the Arabic cell's marker at the left corner: ${J(ar)}`);
      assert.ok(Math.abs((ar["1:2"].cell.right - ar["1:2"].words.right) - (ar["2:2"].cell.right - ar["2:2"].words.right)) <= 0.5, `Minor 3: the noted Arabic words never indented from the Hebrew beside them: ${J(ar)}`);
      assert.ok(ar["1:2"].words.left >= (touch ? ar["1:2"].area.right : ar["1:2"].marker.right) - 0.5, `Minor 3: the words clear of the marker${touch ? "'s area" : ""}: ${J(ar)}`);

      // V1: row 4, at the row's own height: the plain A4, the Bottom D4 and the left-aligned E4 level; Top above them.
      const v = await look(["3:0", "3:1", "3:2", "3:3", "3:4"]);
      console.log(`  ${width} valign: ${J(Object.fromEntries(Object.entries(v).map(([k, x]) => [k, { valign: x.valign, top: x.words?.top, cellTop: x.cell.top, h: x.cell.h }])))}`);
      assert.equal(v["3:0"].valign, "bottom", "V1: no format: the bottom, as Excel");
      assert.deepEqual([v["3:1"].valign, v["3:2"].valign, v["3:3"].valign, v["3:4"].valign], ["top", "middle", "bottom", "bottom"], "V1: Top, Middle, Bottom and Align left as the file says");
      assert.ok(Math.abs(v["3:4"].words.top - v["3:0"].words.top) <= 1 && Math.abs(v["3:3"].words.top - v["3:0"].words.top) <= 1, `V1: aligned left and Bottom level with the plain cell: ${J(v)}`);
      const mid = (x) => (x.words.top + x.words.bottom) / 2 - (x.cell.top + x.cell.bottom) / 2;
      assert.ok(Math.abs(mid(v["3:0"])) <= 1.5 && Math.abs(mid(v["3:2"])) <= 1.5, `V1: at the row's own height, the plain cell's words and Middle's as centred as ever: ${J({ plain: mid(v["3:0"]), middle: mid(v["3:2"]) })}`);
      assert.ok(v["3:1"].words.top <= v["3:0"].words.top + 0.5, `V1: Top never below the plain cell: ${J(v)}`);
      assert.ok(Math.abs(v["3:0"].words.top - v["3:2"].words.top) <= 0.1, `V1: one line at the row's own height: the plain cell's words exactly where Middle's are (#52189): ${J({ plain: v["3:0"], middle: v["3:2"] })}`);
      // A taller row: Top at its head, Middle in its middle, Bottom (and the plain cell) at its foot.
      const tall = await app.run(`(() => { ${CELL_READ} const tr = td('3:0').parentElement; tr.style.height = '96px'; const out = Object.fromEntries(['3:0', '3:1', '3:2', '3:3', '3:4'].map((rc) => [rc, read(rc)])); tr.style.height = ''; return out; })()`);
      const top = (rc) => tall[rc].words.top - tall[rc].cell.top, foot = (rc) => tall[rc].cell.bottom - tall[rc].words.bottom;
      console.log(`  ${width} tall: ${J(Object.fromEntries(Object.keys(tall).map((k) => [k, { top: top(k), foot: foot(k) }])))}`);
      assert.ok(top("3:1") < top("3:2") - 10 && top("3:2") < top("3:3") - 10, `V1: Top, Middle and Bottom part in a taller row: ${J(tall)}`);
      assert.ok(Math.abs(top("3:0") - top("3:3")) <= 1 && Math.abs(top("3:4") - top("3:3")) <= 1 && foot("3:3") <= 12, `V1: the plain and the left-aligned cells at the foot with Bottom: ${J(tall)}`);
      assert.ok(Math.abs(top("3:2") + tall["3:2"].words.h / 2 - tall["3:2"].cell.h / 2) <= 1.5, `V1: Middle in the middle: ${J(tall["3:2"])}`);

      // #55880 P2-2: a short row of its own height (15pt, 15.75pt) and a wrapped cell's four lines: the row no taller for
      // the bottom padding, the words balanced in it. The tall row (45pt): its words at its foot.
      const own = await look(["7:0", "7:1", "8:0", "8:1", "9:0", "9:2", "9:3", "10:0", "10:1"]);
      const room = (x) => ({ h: x.cell.h, above: x.words.top - x.cell.top, below: x.cell.bottom - x.words.bottom });
      console.log(`  ${width} own heights: ${J(Object.fromEntries(Object.entries(own).map(([k, x]) => [k, room(x)])))}`);
      for (const rc of ["7:0", "7:1", "8:0", "8:1"]) {
        const x = room(own[rc]);
        assert.ok(x.h <= 23.5, `P2-2: a short row keeps its height: ${rc} ${J(x)}`);
        // The plain 1px at the foot of a row the row head keeps at 23px: 1px under the centre, never the 3.75 it was.
        assert.ok(Math.abs(x.above - x.below) / 2 <= 1.01, `P2-2: its words within 1px of its centre: ${rc} ${J(x)}`);
      }
      for (const rc of ["9:2", "9:3"]) {
        const x = room(own[rc]);
        assert.ok(own[rc].words.h > 60, `P2-2: four lines: ${rc} ${J(x)}`);
        assert.ok(x.h <= 75.5, `P2-2: a wrapped cell's row no taller than its lines: ${rc} ${J(x)}`);
        assert.ok(Math.abs(x.above - x.below) <= 1, `P2-2: its lines balanced: ${rc} ${J(x)}`);
      }
      assert.ok(Math.abs(own["9:2"].words.top - own["9:3"].words.top) <= 0.1, `P2-2: a wrapped cell level with one aligned to the bottom: ${J(own)}`);
      for (const rc of ["10:0", "10:1"]) assert.ok(room(own[rc]).h >= 58 && room(own[rc]).below <= 4, `P2-2: a tall row of its own height: words at its foot: ${rc} ${J(room(own[rc]))}`);
      // One wrapped line in a row of the grid's own height, for the record: how far under its neighbours it stands.
      const oneWrapped = await app.run(`(() => { ${CELL_READ} const e = td('5:1'), was = e.getAttribute('style'); const a = read('5:1'); e.style.whiteSpace = 'pre-wrap'; e.style.setProperty('--cell-foot', '1px'); const b = read('5:1'); was === null ? e.removeAttribute('style') : e.setAttribute('style', was); return { lower: b.words.top - a.words.top, h: b.cell.h }; })()`);
      console.log(`  ${width} one wrapped line: ${J(oneWrapped)}`);

      await shots("edges-tapped");

      // A plain, a Top and a Middle cell being edited keep their padding, their size, and the line their words stood on.
      const key = (type, name, code, text) => app.send("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code, ...(text && type === "keyDown" ? { text } : {}) });
      const editing = {};
      for (const rc of ["3:0", "3:1", "3:2"]) {
        const c = await app.run(`(() => { const r = document.querySelector(${J(sel(rc))}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: c.x, y: c.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
        await app.until(`document.querySelector(${J(sel(rc))})?.getAttribute("aria-selected") === "true"`, 10_000);
        const rest = await app.run(`(() => { const e = document.querySelector(${J(sel(rc))}), r = e.getBoundingClientRect(); return { pad: getComputedStyle(e).padding, w: r.width, h: r.height }; })()`);
        for (const type of ["keyDown", "keyUp"]) await key(type, "Enter", 13, "\r");
        await app.until(`!!document.querySelector(${J(sel(rc) + " input.dlv-cell-input")})`, 10_000);
        editing[rc] = await app.run(`(() => { const e = document.querySelector(${J(sel(rc))}), i = e.querySelector('input.dlv-cell-input'), v = e.querySelector('.dlv-cell-v'), r = e.getBoundingClientRect(); return { was: ${J(rest)}, pad: getComputedStyle(e).padding, w: r.width, h: r.height, off: i.getBoundingClientRect().top - v.getBoundingClientRect().top }; })()`);
        for (const type of ["keyDown", "keyUp"]) await key(type, "Escape", 27);
        await app.until(`!document.querySelector(${J(`${MAIN} input.dlv-cell-input`)})`, 10_000);
      }
      console.log(`  ${width} editing: ${J(editing)}`);
      for (const [rc, x] of Object.entries(editing)) {
        assert.equal(x.pad, x.was.pad, `${rc} edited with the padding it had: ${J(editing)}`);
        assert.ok(Math.abs(x.w - x.was.w) <= 0.05 && Math.abs(x.h - x.was.h) <= 0.05, `${rc} edited at the size it had: ${J(editing)}`);
        assert.ok(Math.abs(x.off) <= 0.5, `${rc}'s editor on the line its words stood on: ${J(editing)}`);
      }

      // V1: a larger font (24px, a 31px line) in a row of its own height: centred still, the row no taller for the padding.
      const big = await app.run(`(() => { ${CELL_READ} const e = td('4:1'), was = e.getAttribute('style'); e.style.fontSize = '24px'; const x = read('4:1'); was === null ? e.removeAttribute('style') : e.setAttribute('style', was); return x; })()`);
      console.log(`  ${width} valign big font: ${J({ mid: mid(big), h: big.cell.h })}`);
      assert.ok(Math.abs(mid(big)) <= 1.5 && big.cell.h <= (touch ? 36 : 35), `V1: a larger font centred, its row never padded out: ${J(big)}`);

      // #52189: the noted F2, a number with a list rule, and the noted G2, a list rule in a column with a width of its own.
      const press = async (rc) => {
        const c = await app.run(`(() => { const e = document.querySelector(${J(sel(rc))}); e.scrollIntoView({ block: "nearest", inline: "center" }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: c.x, y: c.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
        await app.until(`!!document.querySelector(${J(sel(rc) + " .dlv-list-btn")})`, 15_000);
        await sleep(300);
      };
      const f0 = await look(["1:5", "2:5", "1:6", "2:6"]);
      await press("1:5");
      const f1 = await look(["1:5", "2:5", "1:6"]);
      await press("1:6");
      const g1 = await look(["1:6"]);
      console.log(`  ${width} list rooms: ${J({ f0, f1, g1 })}`);
      const endGap = (x) => x.cell.right - x.words.right;
      assert.ok(has(f0["1:5"], "has-list-rule") && has(f0["1:5"], "is-num"), `#52189: F2 a noted number with a list rule: ${J(f0["1:5"])}`);
      assert.ok(Math.abs(endGap(f0["1:5"]) - endGap(f0["2:5"])) <= 0.5, `#52189: at rest its digits in line with the unnoted F3's: ${J(f0)}`);
      assert.ok(Math.abs(f1["1:5"].cell.w - f0["1:5"].cell.w) <= 0.5, `#52189: its column keeps its width when the button shows: ${f0["1:5"].cell.w} → ${f1["1:5"].cell.w}`);
      assert.ok(Math.abs((f1["1:5"].marker.left - f1["1:5"].cell.left) - (f0["1:5"].marker.left - f0["1:5"].cell.left)) <= 0.5, `#52189: nor does its marker move: ${J({ f0: f0["1:5"], f1: f1["1:5"] })}`);
      assert.ok(f1["1:5"].words.right <= f1["1:5"].button.left + 0.5 && f1["1:5"].words.left >= (touch ? f1["1:5"].area.right : f1["1:5"].marker.right) - 0.5, `#52189: its digits clear of the button and the marker: ${J(f1["1:5"])}`);
      assert.ok(!has(f0["1:6"], "has-list-rule") && !f0["1:6"].cut, `#52189: a column with a width of its own: G2's words whole at rest: ${J(f0["1:6"])}`);
      assert.ok(Math.abs(f0["1:6"].cell.w - 104) <= 1 && Math.abs(g1["1:6"].cell.w - f0["1:6"].cell.w) <= 0.5, `#52189: that column never moves: ${f0["1:6"].cell.w} → ${g1["1:6"].cell.w}`);
      assert.ok(g1["1:6"].marker.right <= g1["1:6"].button.left - 2, `#52189: pressed, G2's marker before its button: ${J(g1["1:6"])}`);
      // Back to a plain cell and the first column, so the right-to-left pictures show every list cell at rest.
      await app.run(`(() => { document.querySelector(${J(MAIN)} + ' .dlv-grid-wrap').scrollTo(0, 0); return true; })()`);
      const plainAt = await app.run(`(() => { const r = document.querySelector(${J(sel("6:1"))}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: plainAt.x, y: plainAt.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
      await app.until(`document.querySelector(${J(sel("6:1"))})?.getAttribute("aria-selected") === "true"`, 10_000);
      await sleep(200);

      // Minor 3, right to left (the grid under a `dir=rtl` ancestor): the noted D2 (a number aligned left) and E2 (words
      // aligned left) keep their markers at the right corner, their words level with D3's and E3's; C2 keeps its left one.
      // So does the noted B2, English words with no alignment of their own and a list rule: level with B3's (#52189).
      const rtl = await app.run(`(async () => { ${CELL_READ}
        const wrap = document.querySelector(${J(MAIN)} + ' .dlv-grid-wrap'); wrap.setAttribute('dir', 'rtl');
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        const out = Object.fromEntries(['1:1', '2:1', '1:2', '1:3', '2:3', '1:4', '2:4'].map((rc) => [rc, read(rc)]));
        // E2 with a list button (dressed): the button at the left, the marker still at the right.
        const e2 = td('1:4'), btn = document.createElement('button'); btn.type = 'button'; btn.className = 'dlv-list-btn'; btn.tabIndex = -1; e2.classList.add('has-list'); e2.append(btn);
        await new Promise((r) => requestAnimationFrame(r));
        out.e2list = read('1:4'); btn.remove(); e2.classList.remove('has-list');
        return out; })()`);
      console.log(`  ${width} rtl: ${J(rtl)}`);
      for (const [noted, plain] of [["1:1", "2:1"], ["1:3", "2:3"], ["1:4", "2:4"]]) {
        const n = rtl[noted], u = rtl[plain];
        assert.ok(n.cell.right - n.marker.right <= 4, `Minor 3 rtl ${noted}: the marker at the right corner: ${J(n)}`);
        assert.ok(Math.abs(n.words.left - u.words.left - (n.cell.left - u.cell.left)) <= 0.5, `Minor 3 rtl ${noted}: words level with ${plain}'s: ${J({ n, u })}`);
        assert.ok(n.words.right <= (touch ? n.area.left : n.marker.left) + 0.5, `Minor 3 rtl ${noted}: the words clear of the marker${touch ? "'s area" : ""}: ${J(n)}`);
        if (touch) assert.ok(Math.abs(n.area.w - 44) <= 0.01, `Minor 3 rtl ${noted}: the area 44 across: ${J(n.area)}`);
      }
      const l = rtl.e2list;
      assert.ok(l.button.left - l.cell.left <= 2 && l.cell.right - l.marker.right <= 4, `Minor 3 rtl: E2's button at the left, its marker at the right: ${J(l)}`);
      assert.ok(l.words.left >= l.button.right - 0.5, `Minor 3 rtl: E2's words clear of its button: ${J(l)}`);
      assert.ok(rtl["1:2"].marker.left - rtl["1:2"].cell.left <= 4, `Minor 3 rtl: the Arabic C2's marker at the left corner: ${J(rtl["1:2"])}`);
      await app.run(`(() => { const wrap = document.querySelector(${J(MAIN)} + ' .dlv-grid-wrap'); wrap.setAttribute('dir', 'rtl'); return true; })()`);
      await shots("edges-rtl");
      // Pressed, B2's button at the left and its marker still at the right, its words between them, its column as wide.
      await press("1:1");
      const b2 = (await look(["1:1"]))["1:1"], b2Rest = rtl["1:1"];
      assert.ok(Math.abs(b2.cell.w - b2Rest.cell.w) <= 0.5, `#52189 rtl: B2's column keeps its width: ${b2Rest.cell.w} → ${b2.cell.w}`);
      assert.ok(b2.button.left - b2.cell.left <= 2 && b2.cell.right - b2.marker.right <= 4, `#52189 rtl: B2's button at the left, its marker at the right: ${J(b2)}`);
      assert.ok(b2.words.left >= b2.button.right - 0.5 && b2.words.right <= (touch ? b2.area.left : b2.marker.left) + 0.5, `#52189 rtl: B2's words clear of both: ${J(b2)}`);
      await shots("edges-rtl-tapped");
      await app.run(`(() => { document.querySelector(${J(MAIN)} + ' .dlv-grid-wrap').removeAttribute('dir'); return true; })()`);

      // E1: an Enter from the last row wholly in view (column B), scrolled so its foot meets the fold exactly: the next
      // row starts right at the fold, wholly hidden (the geometry itm_01MAETNKQMBY4Q9CRF66W1KFQZ saw). It shows whole after.
      const last = await app.run(`(async () => { const w = document.querySelector(${J(MAIN)} + ' .dlv-grid-wrap'); w.scrollTo(0, 0);
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        const port = () => { const r = w.getBoundingClientRect(); return r.top + w.clientTop + w.clientHeight; };
        const col = [...document.querySelectorAll(${J(MAIN)} + ' .dlv-grid td[data-cell$=":1"]')].map((e) => ({ r: Number(e.dataset.cell.split(':')[0]), e }));
        const past = col.find((x) => x.e.getBoundingClientRect().bottom > port() + 0.5);
        if (!past) return -1;
        w.scrollTop += past.e.getBoundingClientRect().bottom - port();
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        return past.r; })()`);
      assert.ok(last > 3, `E1: a row at the fold to start from: ${last}`);
      await sleep(200);
      const cp = await app.run(`(() => { const r = document.querySelector(${J(sel(`${last}:1`))}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      // Picked, then Enter opens its editor (as sheets-iter3b-parity does): a synthetic double-click under touch emulation
      // is not always one.
      const enter = async (type) => app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, ...(type === "keyDown" ? { text: "\r" } : {}) });
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: cp.x, y: cp.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
      await app.until(`document.querySelector(${J(sel(`${last}:1`))})?.getAttribute("aria-selected") === "true"`, 10_000);
      await enter("keyDown");
      await enter("keyUp");
      await app.until(`!!document.querySelector(${J(sel(`${last}:1`) + " input.dlv-cell-input")})`, 10_000);
      const before = await app.run(`(() => { const w = document.querySelector(${J(MAIN)} + ' .dlv-grid-wrap'); const r = w.getBoundingClientRect(); const n = document.querySelector(${J(sel(`${last + 1}:1`))}).getBoundingClientRect(); return { scrollTop: w.scrollTop, portBottom: r.top + w.clientTop + w.clientHeight, nextTop: n.top }; })()`);
      await app.send("Input.insertText", { text: " ok" });
      await enter("keyDown");
      await enter("keyUp");
      await app.until(`document.querySelector(${J(sel(`${last}:1`) + " .dlv-cell-v")})?.textContent?.includes(" ok")`, 15_000);
      // The first edit saved brings up the tray under the canvas, the grid's view that much shorter: what hid the row.
      await app.until(`(() => { const w = document.querySelector(${J(MAIN)} + ' .dlv-grid-wrap'); return !!document.querySelector(${J(`${MAIN} .dlv-foot`)}) && w.getBoundingClientRect().top + w.clientTop + w.clientHeight < ${before.portBottom} - 20; })()`, 20_000);
      await sleep(400);
      const shown = await app.run(`(() => { const w = document.querySelector(${J(MAIN)} + ' .dlv-grid-wrap'); const r = w.getBoundingClientRect(); const port = { top: r.top + w.clientTop, bottom: r.top + w.clientTop + w.clientHeight };
        const a = document.querySelector(${J(MAIN)} + ' .dlv-grid td[tabindex="0"]'); const b = a.getBoundingClientRect(); return { active: a.dataset.cell, cell: { top: b.top, bottom: b.bottom }, port, scrollTop: w.scrollTop, focus: document.activeElement?.closest?.('td')?.dataset.cell ?? null }; })()`);
      console.log(`  ${width} enter: ${J({ before, shown })}`);
      assert.equal(shown.active, `${last + 1}:1`, `E1: Enter steps down: ${J(shown)}`);
      assert.ok(shown.cell.top >= shown.port.top - 0.5 && shown.cell.bottom <= shown.port.bottom + 0.5, `E1: the next row whole in view: ${J(shown)}`);
      await shots("edges-enter");
    } finally {
      await app.close();
    }
  });
}

// ------------------------------------------------------------------ S1: a first sheet named "Sheet1" (#55880 P2-1)

for (const [width, height] of [[1440, 900], [390, 844]]) {
  const touch = width < 1024;
  test(`at ${width}${touch ? " (a finger)" : ""}: a first sheet named "Sheet1": a list rule's room at rest, after an edit and on another sheet`, { skip: !existsSync(HUB) && "needs target/release/pill-hub", timeout: 300_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (touch) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      }
      const w = seedDeliverables(app.hub);
      const deliverable = registerKept(app.hub, { project: w.project, thread: w.thread, name: "Named.xlsx", mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", bytes: workbook(NAMED_SHEETS) });
      const d = hubRead(app.hub, "deliverables.get", { deliverable });
      const head = d.head?.id ?? d.deliverable?.head_revision;
      assert.ok(head, `Named.xlsx committed: ${J(d).slice(0, 400)}`);
      for (const { name } of NAMED_SHEETS) for (const range of ["B2", "C2"]) cmd(app.hub, "deliverable.note_add", { deliverable, revision: head, selector: { kind: "cells", sheet_name: name, range }, body: `Check ${name} ${range}.`, send: true }, w.thread);
      await sleep(500);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(deliverable)} } })`);
      await app.until(`document.querySelectorAll(${J(`${MAIN} .dlv-grid td.has-note .dlv-marker`)}).length === 2`, 40_000);
      const sel = (rc) => `${MAIN} .dlv-grid td[data-cell="${rc}"]`;
      const ruled = (rc) => `!!document.querySelector(${J(sel(rc))})?.classList.contains("has-list-rule")`;
      const look = (rcs) => app.run(`(() => { ${CELL_READ} return Object.fromEntries(${J(rcs)}.map((rc) => [rc, read(rc)])); })()`);
      const press = async (css) => {
        const c = await app.run(`(() => { const e = document.querySelector(${J(css)}); e.scrollIntoView({ block: "nearest", inline: "nearest" }); const r = e.getBoundingClientRect(); return { x: r.left + 10, y: r.top + r.height / 2 }; })()`);
        if (touch) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: c.x, y: c.y }] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
          if (await app.until(`document.querySelector(${J(css)})?.getAttribute("aria-selected") === "true"`, 3_000).catch(() => false)) return;
        }
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: c.x, y: c.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
        await app.until(`document.querySelector(${J(css)})?.getAttribute("aria-selected") === "true"`, 15_000);
      };
      // The engine there: B2's rule read, C2's list still empty.
      await app.until(ruled("1:1"), 20_000);
      await sleep(400);
      assert.equal(await app.run(ruled("1:2")), false, "S1: an empty list is no list");
      const b0 = (await look(["1:1"]))["1:1"];
      await press(sel("1:1"));
      await app.until(`!!document.querySelector(${J(sel("1:1") + " .dlv-list-btn")})`, 15_000);
      await sleep(300);
      const b1 = (await look(["1:1"]))["1:1"];
      const moved = { column: b1.cell.w - b0.cell.w, next: b1.next.left - b0.next.left, marker: b1.marker.left - b0.marker.left };
      console.log(`  ${width} Sheet1 tap: ${J({ ...moved, w: b0.cell.w })}`);
      for (const [what, by] of Object.entries(moved)) assert.ok(Math.abs(by) <= 0.05, `S1: the ${what} never moves on the press: ${J(moved)}`);
      // An edit: A5 typed in, so C2's list has a value. The engine opens new bytes, and the rules are read again.
      await press(sel("4:0"));
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, text: "\r" });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
      await app.until(`!!document.querySelector(${J(sel("4:0") + " input.dlv-cell-input")})`, 10_000);
      await app.send("Input.insertText", { text: "Shut" });
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13, text: "\r" });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
      await app.until(`${ruled("1:2")} && ${ruled("1:1")}`, 20_000);
      console.log(`  ${width} Sheet1 edit: read again`);
      // The other sheet, its notes on the same cells: its own rules, C2 alone. And back.
      const tab = (name) => app.run(`(() => { const t = [...document.querySelectorAll(${J(`${MAIN} .dlv-sheet-foot [role="tab"]`)})].find((e) => e.textContent.trim() === ${J(name)}); if (!t) return false; t.click(); return true; })()`);
      assert.equal(await tab("Plan"), true, "S1: Plan's tab");
      await app.until(`${ruled("1:2")} && !${ruled("1:1")}`, 20_000);
      assert.equal(await tab("Sheet1"), true, "S1: Sheet1's tab");
      await app.until(`${ruled("1:2")} && ${ruled("1:1")}`, 20_000);
      console.log(`  ${width} Sheet1 switch: read again`);
    } finally {
      await app.close();
    }
  });
}
