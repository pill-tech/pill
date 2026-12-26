// A document's paragraphs and cells stand at their own direction's start edge (itm_01MAGK27FNHHKNGY983YJRSS3W): the
// app's screen is `.scr{text-align:left}` (board9c.css), which the page took over, so Arabic and Hebrew paragraphs, and
// a picture in one, stood at the left. `.dlv-office-doc` says `text-align:start` again.
//
//   - a right-to-left paragraph (`w:bidi`), with no alignment of its own or with Word's `left` (its start edge): right;
//   - one with no direction of its own (`dir="auto"`): Arabic and Hebrew right, Latin left, whichever way the app runs;
//   - center, right and justify, as the file says them, and left where a paragraph that is not right to left says it;
//   - a table's cells, each by its own words, a number alone by what it stands in (still read left to right); its
//     columns in the file's own order (`w:bidiVisual`), never the app's; the count under a cut table
//     (`.dlv-doc-table-more`), by the app;
//   - a list item's marker beside its words at their start, its wrapped lines hanging from one edge, a level further in;
//     with the words where they are centred or set against the end; a long one never off the paper;
//   - an open box's words, its paragraph's bar and pictures where they stood before it opened, and still so once what
//     was typed is staged by itself under the caret;
//   - the bar at the edge the words are set against; a note's number a little after the words, on their reading end;
//   - Insert column left puts it on the left of either table; the count under a wide one stays as it scrolls;
//   - the chrome's counts (the status bar, the word count, Find, Compare) left to right inside, placed by the app.
//
// The first test reads the stylesheet. The second opens the real app on a real hub (test/browser.mjs) and measures where
// the lines are drawn: in Edit (and an open paragraph's and cell's box, from the picture's own pixels), Text (an older
// revision), Compare and the thread's card; on a desktop (1440×900, a mouse), a tablet (834×1194, a finger) and a phone
// (390×844, a finger); Dark and Light; in a left-to-right and a right-to-left app. The documents: docs-rtl-fixture.mjs.
//
//   CHROME=… node --test test/docs-rtl-align.test.mjs
//   DOCS_RTL_ALIGN_SHOTS=<folder>       also write a picture of each, and what was measured (manifest.json)
//   DOCS_RTL_ALIGN_DIST=<a built app>   measure another build (the one before the change)
//   DOCS_RTL_ALIGN_DEVICES=desktop,phone   only these

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { AT, BUDGET, CELLS, CELL_DIRS, CLOSING, DEEP, DOCX, DRAFT, LISTS, LONG_AR, PARAS, cellDirOf, docWith, paraXml, tableXml } from "./docs-rtl-fixture.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("the page resets the screen's physical alignment to `start`, and nothing in its stylesheet puts a side back", () => {
  const css = readFileSync(join(OFFICE, "css/document.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(css, /(?:^|\n)\.dlv-office-doc\{[^}]*\btext-align:start\b[^}]*\}/);
  assert.doesNotMatch(css, /text-align:\s*(?:left|right)\b/);
  assert.doesNotMatch(css, /(?:margin|padding|border)-(?:left|right)\s*:/, "indents, bars and rules on the start side, never a physical one");
  assert.doesNotMatch(css, /[;{\s](?:left|right)\s*:/, "nor a marker's place");
  assert.match(css, /\.dlv-office-doc \.dlv-doc-table-more\{position:sticky;inset-inline:0;/, "held at both edges: the scroller runs as its table, it as the app");
  assert.doesNotMatch(css, /\.dlv-para\.is-editing\{[^}]*0 0 0 2px/, "an open paragraph is a soft tone, never a ring");
  assert.match(css, /\.dlv-office-edit\{[^}]*\btext-align:-webkit-match-parent;text-align:match-parent\b/, "an open box's words stand where the paragraph's do");
  assert.match(css, /\.dlv-office-cell-edit\{[^}]*\btext-align:-webkit-match-parent;text-align:match-parent\b/);
});

// ------------------------------------------------------------------------------------------------- the page

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
].filter((d) => !process.env.DOCS_RTL_ALIGN_DEVICES || process.env.DOCS_RTL_ALIGN_DEVICES.split(",").includes(d.name));
const MODES = ["dark", "light"];
const DIRS = ["ltr", "rtl"];
const MAIN = "section.dlv:not([data-placement=inline]):not([data-placement=compare])";

/**
 * A page expression: every page drawn under `root`, with where each paragraph's and cell's lines stand: the gap from
 * the content box's left and right edge to each line of words (or to the picture), in the box's own unzoomed pixels.
 */
const measure = (root) => `(() => {
  const shown = (e) => e.getClientRects().length > 0;
  const gaps = (box, rects) => {
    const s = getComputedStyle(box), b = box.getBoundingClientRect(), zoom = b.width / (box.offsetWidth || b.width) || 1;
    const l = b.left + (parseFloat(s.paddingLeft) + parseFloat(s.borderLeftWidth)) * zoom, r = b.right - (parseFloat(s.paddingRight) + parseFloat(s.borderRightWidth)) * zoom;
    const lines = [];
    for (const q of rects) {
      if (q.width < 0.5) continue;
      const mid = (q.top + q.bottom) / 2, line = lines.find((x) => mid > x.top && mid < x.bottom);
      if (line) { line.l = Math.min(line.l, q.left); line.r = Math.max(line.r, q.right); }
      else lines.push({ top: q.top, bottom: q.bottom, l: q.left, r: q.right });
    }
    const px = (v) => Math.round((v / zoom) * 10) / 10;
    return { dir: box.getAttribute("dir"), direction: s.direction, align: s.textAlign, padL: parseFloat(s.paddingLeft), padR: parseFloat(s.paddingRight), lines: lines.map((x) => [px(x.l - l), px(r - x.r)]) };
  };
  const words = (el) => { const r = document.createRange(); r.selectNodeContents(el); return [...r.getClientRects()]; };
  // Whether a text's first character is drawn left of its last.
  const forward = (el) => { const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT), n = w.nextNode(); if (!n) return null; const at = (i) => { const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + 1); return r.getBoundingClientRect().left; }; return at(0) < at(n.data.length - 1); };
  return {
    app: getComputedStyle(document.documentElement).direction,
    docs: [...document.querySelectorAll(${J(`${root} .dlv-office-doc`)})].filter(shown).map((doc) => ({
      editable: doc.dataset.editable === "true",
      align: getComputedStyle(doc).textAlign,
      paras: ${J(PARAS.map((p) => p.key))}.map((key, i) => {
        const p = doc.querySelector('.dlv-para[data-block="' + i + '"]');
        if (!p) return { key, missing: true };
        const pic = p.querySelector("img.dlv-doc-pic"), text = p.querySelector("[data-text]");
        return { key, marker: p.querySelector(".dlv-list-marker [data-marker]")?.dataset.marker ?? null, wordsGap: pic && text?.textContent ? gaps(p, words(text)).lines : null, ...gaps(p.classList.contains("is-list") ? p.querySelector(".dlv-para-words") : p, pic ? [pic.getBoundingClientRect()] : text ? words(text) : []) };
      }),
      cells: [...doc.querySelectorAll('[data-table="${PARAS.length}"] td')].map((td) => ({ words: td.textContent, forward: forward(td), left: Math.round(td.getBoundingClientRect().left), ...gaps(td, words(td)) })),
    })),
  };
})()`;

/**
 * A page expression: the pages under `root` are drawn with what the drawing engine says of them (directions,
 * alignments, the list's room, cells, pictures). `last`: the revision asked for, by its closing words, one for each
 * page side by side, never the one still on screen as it goes.
 */
const drawn = (root, { docs = 1, pictures = true, last = [] } = {}) => `(() => {
  const last = ${J(last)};
  const all = [...document.querySelectorAll(${J(`${root} .dlv-office-doc`)})].filter((e) => e.getClientRects().length > 0);
  return all.length >= ${docs} && (!last.length || all.length === last.length) && all.every((d, n) => {
    const p = (i) => d.querySelector('.dlv-para[data-block="' + i + '"]');
    const pics = [...d.querySelectorAll("img.dlv-doc-pic")];
    const aligned = (i, at) => !!p(i) && getComputedStyle(p(i)).textAlign === at;
    return (!last.length || p(${PARAS.length + 1})?.textContent === last[n]) && p(${AT.bidi})?.getAttribute("dir") === "rtl" && ${["center", "right", "justify"].map((k) => `aligned(${AT[k]}, ${J(k)})`).join(" && ")} && !!p(${AT["bidi-list"]})?.querySelector("[data-marker]") && d.querySelectorAll('[data-table="${PARAS.length}"] td').length === ${CELLS.length * CELLS[0].length} && ${pictures ? `pics.length === ${PARAS.filter((p) => p.picture).length} && pics.every((i) => i.complete && i.naturalWidth > 0)` : "true"};
  });
})()`;

/** Why lines `[left gap, right gap][]` do not stand at `edge`; null when they do. A lone short line must leave the other side open. */
function offEdge(lines, edge) {
  if (!lines?.length) return "nothing drawn";
  const near = (g) => g >= -1.5 && g <= 2;
  if (edge === "justify") return near(lines[0][0]) && (lines.length < 2 || lines[0][1] <= 2) && near(lines.at(-1)[0]) ? null : "not set to both edges";
  if (edge === "center") return lines.every(([l, r]) => Math.abs(l - r) <= 3) ? null : "not in the middle";
  const [at, other] = edge === "right" ? [1, 0] : [0, 1];
  if (!lines.every((g) => near(g[at]))) return `not against the ${edge}`;
  return lines.length > 1 || lines[0][other] > lines[0][at] + 2 ? null : `fills its box: the ${edge} edge is not told apart`;
}

/** What a lists' file holds: its items, and the tables after them. */
const LISTS_FILE = { items: LISTS, tables: 2 };
const DEEP_FILE = { items: DEEP, tables: 0 };

/**
 * A page expression: a lists' file as drawn under `root`: each item's marker beside its words (px, unzoomed), the
 * start its lines hang from, and where each table's columns stand.
 */
const measureLists = (root, file = LISTS_FILE) => `(() => {
  const shown = (e) => e.getClientRects().length > 0;
  return {
    app: getComputedStyle(document.documentElement).direction,
    docs: [...document.querySelectorAll(${J(`${root} .dlv-office-doc`)})].filter(shown).map((doc) => {
      const page = doc.getBoundingClientRect(), zoom = page.width / (doc.offsetWidth || page.width) || 1, px = (v) => Math.round((v / zoom) * 10) / 10;
      return {
        pad: parseFloat(getComputedStyle(doc).paddingLeft),
        items: ${J(file.items.map((_, i) => i))}.map((i) => {
          const p = doc.querySelector('.dlv-para[data-block="' + i + '"]');
          if (!p) return null;
          const rtl = getComputedStyle(p).direction === "rtl", mark = p.querySelector(".dlv-list-marker [data-marker]"), text = p.querySelector("[data-text]");
          const r = document.createRange(); r.selectNodeContents(text);
          const lines = [];
          for (const q of r.getClientRects()) { if (q.width < 0.5) continue; const mid = (q.top + q.bottom) / 2, on = lines.find((x) => mid > x.top && mid < x.bottom); if (on) { on.l = Math.min(on.l, q.left); on.r = Math.max(on.r, q.right); } else lines.push({ top: q.top, bottom: q.bottom, l: q.left, r: q.right }); }
          const start = (x) => (rtl ? page.right - x.r : x.l - page.left);
          const m = mark?.getBoundingClientRect();
          return {
            rtl, text: p.textContent, marker: mark?.dataset.marker ?? null, hidden: mark ? mark.parentElement.getAttribute("aria-hidden") === "true" && mark.parentElement.hasAttribute("data-find-skip") && !text.contains(mark) : null,
            starts: lines.map((x) => px(start(x))),
            mark: m ? { w: px(m.width), gap: px(rtl ? m.left - lines[0].r : lines[0].l - m.right), top: px(m.top - lines[0].top), bottom: px(m.bottom - lines[0].bottom), inside: px(rtl ? page.right - m.right : m.left - page.left) } : null,
          };
        }),
        tables: ${J(Array.from({ length: file.tables }, (_, k) => file.items.length + k))}.map((i) => {
          const t = doc.querySelector('[data-table="' + i + '"] table');
          return t ? { dir: t.getAttribute("dir"), figures: [...t.rows].slice(1).flatMap((r) => [...r.cells].slice(1)).map((c) => { const q = document.createRange(); q.selectNodeContents(c); return px(c.getBoundingClientRect().right - q.getBoundingClientRect().right); }), left: [...t.rows[0].cells].map((c) => px(c.getBoundingClientRect().left - page.left)) } : null;
        }),
      };
    }),
  };
})()`;

/** A page expression: a lists' file is drawn whole, its markers and the second table's direction with it. */
const listsDrawn = (root, docs, last = [], file = LISTS_FILE) => `(() => {
  const all = [...document.querySelectorAll(${J(`${root} .dlv-office-doc`)})].filter((e) => e.getClientRects().length > 0);
  const last = ${J(last)};
  return all.length >= ${docs} && (!last.length || all.length === last.length) && all.every((d, n) => (!last.length || d.querySelector('[data-block="${file.items.length + file.tables}"]')?.textContent === last[n]) && d.querySelectorAll("[data-marker]").length === ${file.items.filter((p) => p.list).length}${file.tables ? ` && d.querySelector('[data-table="${file.items.length + 1}"] table')?.dir === "rtl"` : ""});
})()`;

/** What a lists' file, as measured, gets wrong, a line each. */
function wrongLists(m, dir, docs, file = LISTS_FILE) {
  const out = [];
  if (m.app !== dir) out.push(`the app is ${m.app}`);
  if (m.docs.length < docs) out.push(`${m.docs.length} pages drawn, not ${docs}`);
  for (const doc of m.docs) {
    file.items.forEach((want, i) => {
      const p = doc.items[i];
      const say = (what) => out.push(`item ${i} (${want.marker ?? "no marker"}, ${want.dir}): ${what}`);
      if (!p) return say("not drawn");
      if (p.text !== want.text) say(`its text reads ${J(p.text)}`);
      if (p.rtl !== (want.dir === "rtl")) say(`runs ${p.rtl ? "rtl" : "ltr"}`);
      if (p.marker !== (want.marker ?? null)) return say(`its marker is ${J(p.marker)}`);
      if (!want.side && Math.max(...p.starts) - Math.min(...p.starts) > 1.5) say(`its lines do not hang from one edge: ${J(p.starts)}`);
      if (!want.marker) return;
      if (!p.hidden) say("its marker is not kept from readers, Find and the words");
      if (!(p.mark.w > 2)) say("its marker is not drawn");
      if (!(p.mark.gap >= 3 && p.mark.gap <= 28)) say(`its marker is ${p.mark.gap}px from its words`);
      if (Math.abs(p.mark.top) > 1 || Math.abs(p.mark.bottom) > 1) say(`its marker is off its first line: ${J(p.mark)}`);
      if (!want.side && !want.long && Math.abs(p.starts[0] - doc.pad - 48 * ((want.level ?? 0) + 1)) > 1.5) say(`its words are ${p.starts[0] - doc.pad}px in, not its indent's`);
      if (want.long && Math.abs(p.mark.inside - doc.pad) > 1.5) say(`its marker does not start at the page's margin: ${p.mark.inside}px in of ${doc.pad}`);
      if (p.mark.inside < doc.pad - 1) say(`its marker is out in the page's margin: ${p.mark.inside}px in of ${doc.pad}`);
    });
    if (!file.tables) continue;
    for (const [outer, inner] of [[1, 3], [4, 5], [8, 10], [11, 12]]) if (!(doc.items[inner]?.starts[0] >= doc.items[outer]?.starts[0] + 20)) out.push(`item ${inner} is not a level in from item ${outer}`);
    const [ltr, rtl] = doc.tables;
    for (const t of doc.tables) if (!t?.figures.every((g) => g >= 0 && g <= 12)) out.push(`a number is not at the right, under its Arabic header: ${J(t?.figures)}`);
    if (!ltr || ltr.dir !== "ltr" || !ltr.left.every((x, k) => k === 0 || x > ltr.left[k - 1])) out.push(`the left-to-right table's columns: ${J(ltr)}`);
    if (!rtl || rtl.dir !== "rtl" || !rtl.left.every((x, k) => k === 0 || x < rtl.left[k - 1])) out.push(`the right-to-left table's columns: ${J(rtl)}`);
  }
  return out;
}

/** A page expression: how each readout under `selectors` is laid out, its characters and itself. */
const readouts = (selectors) => `${J(selectors)}.map((s) => {
  const e = [...document.querySelectorAll(s)].find((x) => x.getClientRects().length > 0);
  const n = e && document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
  const texts = []; while (n?.nextNode()) if (n.currentNode.data.trim()) texts.push(n.currentNode);
  if (!texts.length) return { s, missing: true };
  const at = (t, i) => { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); return r.getBoundingClientRect().left; };
  const xs = texts.flatMap((t) => [...t.data].map((c, i) => (c.trim() ? at(t, i) : null))).filter((x) => x !== null);
  return { s, words: e.textContent.trim(), box: getComputedStyle(e).direction, forward: xs.every((x, i) => i === 0 || x >= xs[i - 1] - 0.5) };
})`;
const wrongReadouts = (list, dir) => list.flatMap((r) => (r.missing ? [`${r.s} is not drawn`] : [...(r.forward ? [] : [`${r.s} is scrambled: ${J(r.words)}`]), ...(r.box === dir ? [] : [`${r.s} itself is turned ${r.box}`])]));

/** What a measured view gets wrong, a line each. */
function wrongs(m, dir, { docs, pictures, editable }) {
  const out = [];
  if (m.app !== dir) out.push(`the app is ${m.app}`);
  if (m.docs.length < docs) out.push(`${m.docs.length} pages drawn, not ${docs}`);
  m.docs.forEach((doc, n) => {
    const at = m.docs.length > 1 ? `page ${n + 1} ` : "";
    if (doc.editable !== editable) out.push(`${at}${doc.editable ? "may" : "may not"} be edited`);
    if (doc.align !== "start") out.push(`${at}is text-align:${doc.align}`);
    for (const [i, want] of PARAS.entries()) {
      const p = doc.paras[i];
      if (p.missing) out.push(`${at}${want.key} is not drawn`);
      else if (!want.picture || pictures) {
        const off = offEdge(p.lines, want.edge);
        if (off) out.push(`${at}${want.key}: ${off} ${J(p.lines)}`);
        if (p.direction !== want.dir) out.push(`${at}${want.key} runs ${p.direction}`);
        const align = { center: "center", justify: "justify" }[want.edge] ?? (want.jc === "right" ? "right" : want.jc === "left" && !want.bidi ? "left" : "start");
        if (p.align !== align) out.push(`${at}${want.key} is text-align:${p.align}, not ${align}`);
        if (want.picture && want.text && offEdge(p.wordsGap, want.edge)) out.push(`${at}${want.key}: its words are ${offEdge(p.wordsGap, want.edge)} ${J(p.wordsGap)}`);
        if (want.list && p.marker !== "•") out.push(`${at}${want.key}: its marker is ${J(p.marker)}`);
      }
    }
    const row = doc.cells.slice(0, CELLS[0].length).map((c) => c.left);
    if (!row.every((x, k) => k === 0 || x > row[k - 1])) out.push(`${at}the table's columns are not in the file's order: ${J(row)}`);
    doc.cells.forEach((c, k) => {
      const cellDir = cellDirOf(Math.floor(k / CELLS[0].length), k % CELLS[0].length);
      if (/^[-\d]/.test(c.words) && !c.forward) out.push(`${at}cell ${J(c.words)} reads backwards`);
      const off = offEdge(c.lines, cellDir === "rtl" ? "right" : "left");
      if (off || c.direction !== cellDir || c.align !== "start") out.push(`${at}cell ${J(c.words)}: ${off ?? "drawn in place"}, ${c.direction}, text-align:${c.align} ${J(c.lines)}`);
    });
  });
  return out;
}

const HUB = resolve(here, "../../../target/release/pill-hub");
const canDrive =
  !!process.env.CHROME &&
  (() => {
    try {
      return statSync(HUB).isFile();
    } catch {
      return false;
    }
  })();

test("in a real app: Arabic and Hebrew stand at the right, Latin at the left, in Edit, Text, Compare and the card, on every device", { skip: canDrive ? false : "needs CHROME and a built pill-hub", timeout: 5_400_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, hubRead, registerKept, rows, uploadKept } = await import("./deliverables-seed.mjs");
  const { pngPixels } = await import("./docs-paper-selection-probe.mjs");
  const SHOTS = process.env.DOCS_RTL_ALIGN_SHOTS ? resolve(process.env.DOCS_RTL_ALIGN_SHOTS) : null;
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const DIST = process.env.DOCS_RTL_ALIGN_DIST ? resolve(process.env.DOCS_RTL_ALIGN_DIST) : "";
  const app = await openApp({ width: 1440, height: 900, signal: t.signal, ...(DIST ? { dist: DIST } : {}) });
  const manifest = [];
  const failures = [];
  try {
    // The report, twice committed (its older revision reads as Text, and is Compare's other side), and a table cut at 500 rows.
    const body = PARAS.map(paraXml).join("") + tableXml(CELLS);
    const first = await docWith(body + paraXml({ text: DRAFT }));
    const second = await docWith(body + paraXml({ text: CLOSING }));
    const project = rows(app.hub, "project")[0]?.id ?? null;
    const title = `Regional review ${Date.now().toString(36)}`;
    cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    assert.ok(thread, "the thread was made");
    const ledger = registerKept(app.hub, { project, thread, name: "Ledger.docx", mime: DOCX, bytes: await docWith(paraXml({ text: "Ledger" }) + tableXml(Array.from({ length: 503 }, (_, r) => [`Row ${r + 1}`, "الخليج"])) + paraXml({ text: CLOSING })) });
    const report = registerKept(app.hub, { project, thread, name: "Regional review.docx", mime: DOCX, bytes: first });
    const older = hubRead(app.hub, "deliverables.get", { deliverable: report }).head.id;
    const revise = (deliverable, name, bytes, head) => {
      const att = uploadKept(app.hub, name, DOCX, bytes);
      cmd(app.hub, "deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment: att }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: "Signed", expect_head: head }, thread);
    };
    revise(report, "Regional review.docx", second, older);
    const listsBody = LISTS.map(paraXml).join("") + tableXml(BUDGET) + tableXml(BUDGET, true);
    const lists = registerKept(app.hub, { project, thread, name: "Launch checklist.docx", mime: DOCX, bytes: await docWith(listsBody + paraXml({ text: DRAFT }) + paraXml({ text: "Read by legal." })) });
    const olderLists = hubRead(app.hub, "deliverables.get", { deliverable: lists }).head.id;
    revise(lists, "Launch checklist.docx", await docWith(listsBody + paraXml({ text: CLOSING }) + paraXml({ text: "Read by the board." })), olderLists);
    const own = async (name, body) => registerKept(app.hub, { project, thread, name, mime: DOCX, bytes: await docWith(body) });
    const deep = await own("Contract outline.docx", DEEP.map(paraXml).join("") + paraXml({ text: CLOSING }));
    // Two tables of 62 columns, 12 past those drawn, one set each way.
    const across = [1, 2].map((r) => Array.from({ length: 62 }, (_, c) => `${r === 1 ? "Month" : "Total"} ${c + 1}`));
    const wide = await own("Wide.docx", paraXml({ text: "Sixty-two months" }) + tableXml(across) + paraXml({ text: "The same, right to left" }) + tableXml(across, true) + paraXml({ text: CLOSING }));
    // Notes on an Arabic paragraph and on a wrapped Arabic list item.
    const NOTED = [{ text: "Regional review" }, { text: "نمت الإيرادات خلال الربع.", bidi: true }, { text: LONG_AR, bidi: true, list: 11 }, { text: CLOSING }];
    const noted = await own("Noted.docx", NOTED.map(paraXml).join(""));
    for (const [exact, body] of [["Regional review", "Which region first?"], ["نمت الإيرادات خلال الربع.", "Say by how much."], [LONG_AR.slice(0, 40), "Name the two roles."]])
      cmd(app.hub, "deliverable.note_add", { deliverable: noted, revision: hubRead(app.hub, "deliverables.get", { deliverable: noted }).head.id, selector: { kind: "text", exact }, body, send: true }, thread);
    await sleep(500);

    const go = (screen) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
    const settled = () => app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
    const picture = async (tag) => {
      if (!SHOTS) return;
      await sleep(300);
      const { data } = await app.send("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(SHOTS, `${tag}.png`), Buffer.from(data, "base64"));
    };
    const note = (tag, bad, m) => {
      if (bad.length) failures.push(`${tag}: ${bad.join("; ")}`);
      manifest.push({ tag, ok: bad.length === 0, bad, m });
      console.log(`${bad.length ? "WRONG" : "ok"} ${tag}${bad.length ? `: ${bad.join("; ")}` : ""}`);
    };
    /** One look at the page: a step that does not come is a fault of that view, and the rest are still measured. */
    const look = async (tag, f) => {
      try {
        const { bad, m } = await f();
        note(tag, bad, m);
      } catch (e) {
        note(tag, [String(e?.message ?? e).slice(0, 400)], null);
      }
      await picture(tag).catch((e) => console.log(`no picture of ${tag}: ${e.message}`));
    };
    const view = (tag, dir, screen, root, { docs = 1, pictures = true, editable = false, last = [] } = {}) =>
      look(tag, async () => {
        await go(screen);
        // Never drawn so: said, with what stands wrong in what is there.
        const late = await app.until(drawn(root, { docs, pictures, last }), 45_000).then(() => [], () => ["not drawn in 45 s"]);
        await settled();
        const m = await app.run(measure(root));
        return { m, bad: [...late, ...wrongs(m, dir, { docs, pictures, editable })] };
      });

    /** A press as a person makes it (a click, a tap) in the middle of `sel`, or on its foot (`low`: the words under a picture). */
    const tap = async (device, sel, low = false) => {
      await app.run(`(document.querySelector(${J(sel)}).scrollIntoView({ block: "center", inline: "nearest" }), true)`);
      const at = await app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: ${low} ? r.bottom - 3 : r.top + r.height / 2 }; })()`);
      if (device.touch) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
    };
    const key = async (k, code, vk, modifiers = 0) => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code, windowsVirtualKeyCode: vk, modifiers });
    };
    const CTRL = 2, SHIFT = 8;

    /** A box opened as a person opens it (a click, a tap), and which of its edges its words' ink stands against. */
    const box = (tag, device, open, sel, want) =>
      look(tag, async () => {
        await app.run(`(document.querySelector(${J(open)}).scrollIntoView({ block: "center", inline: "nearest" }), true)`);
        const markAt = await app.run(`(() => { const e = document.querySelector(${J(open)}), m = e.closest(".dlv-para")?.querySelector("[data-marker]")?.getBoundingClientRect(), t = e.getBoundingClientRect(); return m ? { x: m.left, right: m.right } : null; })()`);
        await tap(device, open, want.picture);
        await app.until(`!!document.querySelector(${J(sel)})`, 15_000);
        await sleep(300);
        await settled();
        const rest = markAt;
        const m = await app.run(`(() => {
          const e = document.querySelector(${J(sel)}), s = getComputedStyle(e), r = e.getBoundingClientRect(), p = e.closest(".dlv-para");
          const bar = p && getComputedStyle(p, "::before");
          const pic = p?.querySelector("img.dlv-doc-pic")?.getBoundingClientRect(), pb = p?.getBoundingClientRect();
          const mark = p?.querySelector("[data-marker]")?.getBoundingClientRect();
          return { pic: pic ? [Math.round(pic.left - pb.left), Math.round(pb.right - pic.right)] : null, mark: mark ? { x: mark.left, right: mark.right, y: mark.top } : null, direction: s.direction, align: s.textAlign, x: r.left, y: r.top, w: r.width, h: r.height, pad: parseFloat(s.paddingLeft), bar: bar ? { left: parseFloat(bar.left), right: parseFloat(bar.right) } : null };
        })()`);
        const { data } = await app.send("Page.captureScreenshot", { format: "png" });
        const img = pngPixels(Buffer.from(data, "base64"));
        const scale = img.w / (await app.run("innerWidth"));
        let [l, r] = [Infinity, -Infinity];
        for (let y = Math.ceil((m.y + 3) * scale); y < (m.y + m.h - 3) * scale && y < img.h; y++)
          for (let x = Math.ceil((m.x + 3) * scale); x < (m.x + m.w - 3) * scale && x < img.w; x++) if (Math.max(...img.rgb(x, y)) < 110) [l, r] = [Math.min(l, x), Math.max(r, x)];
        m.ink = [Math.round(l / scale - m.x - m.pad), Math.round(m.x + m.w - m.pad - r / scale)];
        const bad = [];
        if (m.direction !== want.dir) bad.push(`the box runs ${m.direction}`);
        const edge = want.edge ?? (want.dir === "rtl" ? "right" : "left");
        const [near, far] = edge === "right" ? [m.ink[1], m.ink[0]] : m.ink;
        if (!(near >= -2 && near <= 8 && (want.wraps || far > near + 4))) bad.push(`its words are not at its ${edge}: ink ${J(m.ink)} in ${Math.round(m.w)}px`);
        if (want.picture && !(m.pic && m.pic[1] <= 2 && m.pic[0] > 2)) bad.push(`its picture moved from the right: ${J(m.pic)}`);
        if (want.marker && !(rest && m.mark && Math.abs(want.dir === "rtl" ? m.mark.right - rest.right : m.mark.x - rest.x) <= 1.5 && m.mark.y >= m.y - 3 && m.mark.y <= m.y + 4)) bad.push(`its marker moved as the box opened: ${J(rest)}, ${J(m.mark)} beside a box at ${Math.round(m.y)}`);
        if (want.bar && !(edge === "right" ? m.bar.right < 0 && m.bar.left > 0 : m.bar.left < 0 && m.bar.right > 0)) bad.push(`the bar is not at the ${edge}, with the words: ${J(m.bar)}`);
        return { bad, m };
      });
    const shut = async () => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until(`!document.querySelector(${J(`${MAIN} .dlv-office-edit, ${MAIN} .dlv-office-cell-edit`)})`, 5_000).catch(() => {});
    };

    for (const device of DEVICES) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      for (const mode of MODES) {
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), window.__leaving = true, true)`);
        await app.send("Page.reload", { ignoreCache: false });
        await app.until("typeof __pill !== 'undefined' && !window.__leaving && !!document.querySelector('.col')", 30_000);
        for (const dir of DIRS) {
          await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
          const tag = (what) => `${what}-${device.name}-${mode}-${dir}`;
          const para = (key) => `${MAIN} [data-block="${AT[key]}"]`;
          const cell = (c) => `${MAIN} [data-table="${PARAS.length}"] td[data-cell="1:${c}"]`;

          await view(tag("edit"), dir, { kind: "deliverable", id: report }, MAIN, { editable: true, last: [CLOSING] });
          for (const [key, want] of [["bidi", { dir: "rtl", bar: true }], ["auto-arabic", { dir: "rtl", bar: true }], ["latin", { dir: "ltr", bar: true }], ["bidi-latin", { dir: "rtl", bar: true }], ["auto-left", { dir: "rtl", edge: "left", bar: true }], ["auto-picture", { dir: "rtl", bar: true, picture: true }], ["right", { dir: "ltr", edge: "right", bar: true }]]) {
            await box(tag(`edit-box-${key}`), device, `${para(key)} [data-text]`, `${para(key)} textarea.dlv-office-edit`, want);
            await shut();
          }
          // A picture picked in an Arabic paragraph stays where it stood, its tools' own Latin words notwithstanding.
          await look(tag("picture-picked"), async () => {
            const pic = `${para("auto-picture")} .dlv-doc-picframe`;
            await app.run(`(document.querySelector(${J(pic)}).click(), true)`);
            await app.until(`!!document.querySelector(${J(`${para("auto-picture")} .dlv-doc-picbar`)})`, 10_000);
            await settled();
            const m = await app.run(`(() => { const p = document.querySelector(${J(para("auto-picture"))}).getBoundingClientRect(), q = document.querySelector(${J(`${pic} img`)}).getBoundingClientRect(); return [Math.round(q.left - p.left), Math.round(p.right - q.right)]; })()`);
            return { m, bad: m[1] <= 2 && m[0] > 2 ? [] : [`the picture left the right: ${J(m)}`] };
          });
          await shut();
          for (const [c, name] of [[1, "arabic"], [0, "latin"]]) {
            await box(tag(`edit-cell-${name}`), device, cell(c), `${cell(c)} input.dlv-office-cell-edit`, { dir: CELL_DIRS[c] });
            await shut();
          }
          const figure = `${MAIN} [data-table="${PARAS.length}"] td[data-cell="2:1"]`;
          await look(tag("mixed-table"), async () => {
            await app.run(`(document.querySelector(${J(`${MAIN} [data-table="${PARAS.length}"]`)}).scrollIntoView({ block: "center" }), true)`);
            await settled();
            const m = await app.run(measure(MAIN));
            return { m: m.docs[0]?.cells, bad: wrongs(m, dir, { docs: 1, pictures: true, editable: true }) };
          });
          await box(tag("edit-cell-number"), device, figure, `${figure} input.dlv-office-cell-edit`, { dir: "ltr", edge: "right" });
          await shut();
          const under = `${MAIN} [data-table="${PARAS.length}"] td[data-cell="2:0"]`;
          await box(tag("edit-cell-number-latin"), device, under, `${under} input.dlv-office-cell-edit`, { dir: "ltr" });
          await shut();
          const FOOT = `${MAIN} .dlv-docs-status`;
          await look(tag("counts"), async () => {
            const m = await app.run(readouts([`${FOOT} .dlv-docs-status-text>.dlv-docs-num:nth-of-type(1)`, `${FOOT} .dlv-docs-status-text>.dlv-docs-num:nth-of-type(3)`, `${FOOT} .dlv-docs-status-zoom`]));
            await app.run(`(document.querySelector(${J(`${FOOT} .dlv-docs-status-counts`)}).click(), true)`);
            await app.until(`!!document.querySelector(".dlv-docs-wc dd")`, 10_000);
            await settled();
            m.push(...(await app.run(readouts([".dlv-docs-wc dd:nth-of-type(1)", ".dlv-docs-wc dd:nth-of-type(2)"]))));
            return { m, bad: wrongReadouts(m, dir) };
          });
          await app.run(`(document.querySelector(${J(`${FOOT} .dlv-docs-status-counts`)}).click(), true)`);
          await app.until(`!document.querySelector(".dlv-docs-wc dd")`, 10_000).catch(() => {});

          // The lists' file: Edit, an item's box in each script, Text, Compare and the card.
          const lview = (what, screen, root, { docs = 1, last = [] } = {}) =>
            look(tag(what), async () => {
              await go(screen);
              await app.until(`(document.querySelector(${J(`${root} .dlv-office-doc`)})?.closest(".dlv-office-docwrap")?.scrollTo(0, 0), ${listsDrawn(root, docs, last)})`, 45_000);
              await settled();
              const m = await app.run(measureLists(root));
              const bad = wrongLists(m, dir, docs);
              if (what === "lists-compare") {
                const shown = await app.run(readouts([".dlv-step-pill [role=status]", ".dlv-step-where", ".dlv-office-diff-sum", ...(device.name === "desktop" ? [".dlv-cmp-head[data-side=before] strong", ".dlv-cmp-head[data-side=after] strong"] : [])]));
                bad.push(...wrongReadouts(shown, dir));
                m.readouts = shown;
              }
              return { m, bad };
            });
          await lview("lists-edit", { kind: "deliverable", id: lists }, MAIN, { last: [CLOSING] });
          for (const [i, name] of [[2, "latin"], [6, "latin-number"], [9, "arabic"], [12, "arabic-letter"]]) {
            const item = `${MAIN} [data-block="${i}"]`;
            await box(tag(`lists-box-${name}`), device, `${item} [data-text]`, `${item} textarea.dlv-office-edit`, { dir: LISTS[i].dir, bar: true, marker: true, wraps: LISTS[i].text.length > 60 });
            await shut();
          }
          await look(tag("lists-tables"), async () => {
            await app.run(`(document.querySelector(${J(`${MAIN} [data-table="${LISTS.length}"]`)}).scrollIntoView({ block: "center" }), true)`);
            await settled();
            const m = await app.run(measureLists(MAIN));
            return { m, bad: wrongLists(m, dir, 1) };
          });
          await lview("lists-text", { kind: "deliverable", id: lists, rev: olderLists }, MAIN, { last: [DRAFT] });
          await lview("lists-compare", { kind: "deliverable", id: lists, view: "compare" }, "section.dlv[data-placement=compare]", device.name === "desktop" ? { docs: 2, last: [DRAFT, CLOSING] } : { last: [CLOSING] });
          await look(tag("compare-menu"), async () => {
            await app.run(`(document.querySelector(".dlv-step-pill").click(), true)`);
            await app.until(`document.querySelectorAll(".dlv-menu .mi").length === 2`, 10_000);
            await settled();
            const m = await app.run(readouts([".dlv-step-pill [role=status]", ".dlv-menu .mi:nth-child(1)", ".dlv-menu .mi:nth-child(2)"]));
            const turned = await app.run(`[...document.querySelectorAll(".dlv-stepper>.dlv-tool>.ic, .dlv-bar .dlv-back>.ic")].filter((e) => e.getClientRects().length > 0).map((e) => new DOMMatrix(getComputedStyle(e).transform).a)`);
            const bad = wrongReadouts(m, dir);
            if (m[0].words !== "1 of 2") bad.push(`the stepper reads ${J(m[0].words)}`);
            if (turned.length < 3 || turned.some((a) => a !== (dir === "rtl" ? -1 : 1))) bad.push(`Back, Previous and Next do not point along the app's reading: ${J(turned)}`);
            return { m: { m, turned }, bad };
          });
          await key("Escape", "Escape", 27);
          await sleep(200);

          await look(tag("lists-deep"), async () => {
            await go({ kind: "deliverable", id: deep });
            await app.until(`(document.querySelector(${J(`${MAIN} .dlv-office-doc`)})?.closest(".dlv-office-docwrap")?.scrollTo(0, 0), ${listsDrawn(MAIN, 1, [CLOSING], DEEP_FILE)})`, 45_000);
            await settled();
            const m = await app.run(measureLists(MAIN, DEEP_FILE));
            return { m, bad: wrongLists(m, dir, 1, DEEP_FILE) };
          });
          const article = `${MAIN} [data-block="${DEEP.findIndex((p) => p.long)}"]`;
          await box(tag("lists-box-long"), device, `${article} [data-text]`, `${article} textarea.dlv-office-edit`, { dir: "ltr", bar: true, marker: true });
          await shut();

          // Find's count, on the second of its matches.
          await look(tag("find"), async () => {
            await go({ kind: "deliverable", id: lists });
            await app.until(listsDrawn(MAIN, 1, [CLOSING]), 45_000);
            await key("f", "KeyF", 70, CTRL);
            await app.until(`document.activeElement?.matches?.(".dlv-docfind-input") === true`, 10_000);
            await app.send("Input.insertText", { text: "the" });
            await app.until(`/^1 /.test(document.querySelector(".dlv-docfind-count")?.textContent.trim() ?? "")`, 10_000);
            await key("g", "KeyG", 71, CTRL);
            await app.until(`/^2 /.test(document.querySelector(".dlv-docfind-count")?.textContent.trim() ?? "")`, 10_000).catch(() => {});
            await settled();
            const m = await app.run(readouts([".dlv-docfind-count"]));
            return { m, bad: wrongReadouts(m, dir) };
          });
          await key("Escape", "Escape", 27);
          await sleep(200);

          // A note's number after the words: at their reading end, a little apart.
          await look(tag("note-marker"), async () => {
            await go({ kind: "deliverable", id: noted });
            await app.until(`document.querySelectorAll(${J(`${MAIN} .dlv-para .dlv-marker`)}).length === 3 && !!document.querySelector(${J(`${MAIN} [data-marker]`)})`, 45_000);
            await settled();
            const m = await app.run(`[0, 1, 2].map((i) => {
              const p = document.querySelector(${J(MAIN)} + ' .dlv-para[data-block="' + i + '"]'), n = p.querySelector(".dlv-marker"), b = n.getBoundingClientRect();
              const r = document.createRange(); r.selectNodeContents(p.querySelector("[data-text]"));
              const rects = [...r.getClientRects()], foot = Math.max(...rects.map((q) => q.bottom)), line = rects.filter((q) => q.bottom > foot - 4), rtl = getComputedStyle(p).direction === "rtl";
              const zoom = p.getBoundingClientRect().width / p.offsetWidth || 1;
              return { rtl, gap: Math.round((rtl ? Math.min(...line.map((q) => q.left)) - b.right : b.left - Math.max(...line.map((q) => q.right))) / zoom), same: b.top < foot && b.bottom > line[0].top - 4, start: getComputedStyle(n).marginInlineStart };
            })`);
            const room = device.touch ? 16 : 6;
            const bad = m.flatMap((x, i) => (x.rtl === (i > 0) && x.same && Math.abs(x.gap - room) <= 2 ? [] : [`the number on paragraph ${i} is not ${room}px after its words: ${J(x)}`]));
            return { m, bad };
          });

          // The count under a table wider than the page, scrolled to its far end: still whole, in sight.
          for (const [name, at, to] of [["ltr", 1, "right"], ["rtl", 3, "left"]])
            await look(tag(`wide-${name}-table`), async () => {
              const wrapper = `${MAIN} .dlv-office-tablewrap[data-table="${at}"]`;
              await go({ kind: "deliverable", id: wide });
              await app.until(`document.querySelectorAll(${J(`${MAIN} .dlv-doc-table-more`)}).length === 2 && document.querySelector(${J(`${MAIN} [data-table="3"] table`)}).dir === "rtl"`, 60_000);
              const seen = `(() => { const w = document.querySelector(${J(wrapper)}), b = w.getBoundingClientRect(), f = w.querySelector("td").getBoundingClientRect(), m = w.querySelector(".dlv-doc-table-more").getBoundingClientRect(); return { box: [b.left, b.right], first: [f.left, f.right], more: [m.left, m.right], left: w.scrollLeft, over: w.scrollWidth - w.clientWidth }; })()`;
              await app.run(`(document.querySelector(${J(wrapper)}).scrollIntoView({ block: "center" }), true)`);
              await settled();
              const rest = await app.run(seen);
              await app.run(`(document.querySelector(${J(wrapper)}).scrollLeft = ${to === "right" ? 1e6 : -1e6}, true)`);
              await settled();
              const far = await app.run(seen);
              const within = (x, b) => x[0] >= b[0] - 1 && x[1] <= b[1] + 1;
              const bad = [];
              if (!(rest.over > 100)) bad.push(`the table does not scroll: ${J(rest)}`);
              if (!within(rest.first, rest.box)) bad.push(`it does not open at its first column: ${J(rest)}`);
              if (!(Math.abs(far.left) > 100)) bad.push(`it was not scrolled: ${J(far)}`);
              for (const x of [rest, far]) if (!within(x.more, x.box) || x.more[1] - x.more[0] < 200) bad.push(`its count is out of sight: ${J(x)}`);
              return { m: { rest, far }, bad: [...bad, ...wrongReadouts(await app.run(readouts([`${wrapper} .dlv-doc-table-more-n`])), dir)] };
            });

          // Typed, and staged by itself 700 ms later with the box still open: nothing about it changes under the caret.
          if (mode === MODES[0]) {
            const typing = await own(`Typing ${device.name} ${dir}.docx`, paraXml({ text: "First item", list: 11 }) + paraXml({ text: "Q3 ملخص", bidi: true }) + tableXml([[{ text: "Q3 ملخص", bidi: true }, "Gulf"]]) + paraXml({ text: CLOSING }));
            for (const [name, at, field] of [["list", '[data-block="0"] [data-text]', '[data-block="0"] textarea'], ["bidi", '[data-block="1"] [data-text]', '[data-block="1"] textarea'], ["cell", 'td[data-cell="0:0"]', 'td[data-cell="0:0"] input']])
              await look(tag(`typed-${name}`), async () => {
                await go({ kind: "deliverable", id: typing });
                await app.until(`!!document.querySelector(${J(`${MAIN} [data-block="0"] [data-marker]`)}) && document.querySelector(${J(`${MAIN} [data-block="1"]`)}).dir === "rtl"`, 45_000);
                await tap(device, `${MAIN} ${at}`);
                await app.until(`!!document.querySelector(${J(`${MAIN} ${field}`)})`, 15_000);
                await settled();
                const staged = `[...document.querySelectorAll(${J(`${MAIN} [aria-label="Undo"]`)})].some((e) => !e.disabled)`;
                const already = await app.run(staged);
                await app.run(`(() => {
                  const now = () => { const e = document.querySelector(${J(`${MAIN} ${field}`)}); if (!e) return "closed"; const p = e.closest(".dlv-para") ?? e.closest("td"), r = e.getBoundingClientRect(), m = p.querySelector("[data-marker]"); return JSON.stringify({ marker: m?.dataset.marker ?? null, at: m ? Math.round(m.getBoundingClientRect().left) : null, dir: p.dir, box: e.dir, align: getComputedStyle(e).textAlign, left: Math.round(r.left), right: Math.round(r.right) }); };
                  window.__seen = [now()];
                  window.__watch = setInterval(() => { const s = now(); if (s !== window.__seen.at(-1)) window.__seen.push(s); }, 8);
                })()`);
                await app.send("Input.insertText", { text: " more" });
                if (!already) await app.until(staged, 10_000);
                await sleep(2_500);
                const m = await app.run(`(clearInterval(window.__watch), { seen: window.__seen, words: document.querySelector(${J(`${MAIN} ${field}`)})?.value ?? null })`);
                const first = JSON.parse(m.seen[0]);
                const bad = [];
                if (m.seen.length !== 1) bad.push(`it changed under the caret: ${m.seen.join(" → ")}`);
                if (!/ more/.test(m.words ?? "")) bad.push(`the words typed are not in the box: ${J(m.words)}`);
                if (name === "list" ? first.marker !== "•" : first.dir !== "rtl") bad.push(`it opened wrong: ${m.seen[0]}`);
                return { m, bad };
              }).then(shut);
          }

          // Insert column left and right put it on the side they say, in a table set either way.
          if (mode === MODES[0] && device.name === "desktop") {
            const pair = [["One", "Two"], ["Three", "Four"]];
            const columns = await own(`Columns ${dir}.docx`, tableXml(pair) + paraXml({ text: DRAFT }) + tableXml(pair, true) + paraXml({ text: CLOSING }));
            for (const [name, at] of [["ltr", 0], ["rtl", 2]])
              await look(tag(`insert-column-${name}-table`), async () => {
                await go({ kind: "deliverable", id: columns });
                await app.until(`document.querySelector(${J(`${MAIN} [data-table="2"] table`)})?.dir === "rtl"`, 45_000);
                const row = `[...document.querySelector(${J(`${MAIN} [data-table="${at}"] tr`)}).cells].map((c) => [c.getBoundingClientRect().left, c.querySelector("input")?.value ?? c.textContent]).sort((a, b) => a[0] - b[0]).map((x) => x[1])`;
                const m = [await app.run(row)];
                await tap(device, `${MAIN} [data-table="${at}"] td[data-cell="0:0"]`);
                for (const side of ["left", "right"]) {
                  const tool = `document.querySelector(${J(`${MAIN} [data-table-tool="col-${side}"]`)})`;
                  await app.until(`${tool}?.disabled === false`, 10_000);
                  await app.run(`(${tool}.click(), true)`);
                  await app.until(`${row}.length === ${m.length + 2}`, 15_000);
                  m.push(await app.run(row));
                }
                const [, left, both] = m;
                const bad = [];
                if (left[left.indexOf("One") - 1] !== "") bad.push(`Insert column left is not on the left of One: ${J(left)}`);
                if (both[both.indexOf("One") + 1] !== "" || both[both.indexOf("One") - 1] !== "") bad.push(`Insert column right is not on its right: ${J(both)}`);
                return { m, bad };
              });
          }
          const listCard = `.dlc[data-deliverable="${lists}"]`;
          await go({ kind: "thread", id: thread });
          await app.until(`(document.querySelector(${J(listCard)})?.scrollIntoView({ block: "center" }), !!document.querySelector(${J(`${listCard} .dlv-office-doc`)}))`, 30_000).catch(() => {});
          await lview("lists-card", { kind: "thread", id: thread }, listCard);
          await view(tag("text"), dir, { kind: "deliverable", id: report, rev: older }, MAIN, { last: [DRAFT] });
          // Side by side where there is room for both; the newer side alone on a narrow surface. Told by their closing words:
          // the older revision just read as Text stays drawn on the newer side until the newer one takes its place.
          await view(tag("compare"), dir, { kind: "deliverable", id: report, view: "compare" }, "section.dlv[data-placement=compare]", device.name === "desktop" ? { docs: 2, last: [DRAFT, CLOSING] } : { last: [CLOSING] });
          const card = `.dlc[data-deliverable="${report}"]`;
          await go({ kind: "thread", id: thread });
          await app.until(`(document.querySelector(${J(card)})?.scrollIntoView({ block: "center" }), !!document.querySelector(${J(`${card} .dlv-office-doc`)}))`, 30_000).catch(() => {});
          // A card draws no pictures of its own (`compact`).
          await view(tag("card"), dir, { kind: "thread", id: thread }, card, { pictures: false });

          {
            await look(tag("more"), async () => {
              await go({ kind: "deliverable", id: ledger });
              await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-doc-table-more`)})`, 60_000);
              await app.run(`(document.querySelector(${J(`${MAIN} .dlv-doc-table-more`)}).scrollIntoView({ block: "center" }), true)`);
              await settled();
              const m = await app.run(`(() => {
                const e = document.querySelector(${J(`${MAIN} .dlv-doc-table-more`)}), s = getComputedStyle(e), b = e.getBoundingClientRect(), n = e.querySelector(".dlv-doc-table-more-n");
                const r = document.createRange(); r.selectNodeContents(n); const q = r.getBoundingClientRect();
                return { words: n.textContent, direction: s.direction, align: s.textAlign, start: Math.round(s.direction === "rtl" ? b.right - parseFloat(s.paddingRight) - q.right : q.left - b.left - parseFloat(s.paddingLeft)) };
              })()`);
              const ok = m.words === "3 more rows" && m.direction === dir && m.align === "start" && Math.abs(m.start) <= 2;
              return { m, bad: [...(ok ? [] : [`the count is not at the app's start: ${J(m)}`]), ...wrongReadouts(await app.run(readouts([`${MAIN} .dlv-doc-table-more-n`])), dir)] };
            });
          }

          // Align left on Arabic with no direction of its own: no side is pressed, then the words go to the left and stay.
          // Its own file, a new one each time: the edit is saved to it.
          {
            const summary = await own(`Summary ${device.name} ${mode} ${dir}.docx`, paraXml({ text: "ملخص الربع" }) + paraXml({ text: "بند أول", list: 11 }) + paraXml({ text: "At the right", jc: "right" }) + paraXml({ text: CLOSING }));
            const at = (i) => `${MAIN} [data-block="${i}"]`;
            const TOOLS = `[...document.querySelectorAll(${J(`${MAIN} .dlv-office-tools`)} + " [aria-label^='Align']")].filter((e) => e.getClientRects().length > 0 && e.hasAttribute("aria-pressed")).map((e) => [e.getAttribute("aria-label"), e.getAttribute("aria-pressed")])`;
            const placed = (i) => `(() => { const p = document.querySelector(${J(at(i))}), b = p.getBoundingClientRect(), r = document.createRange(); r.selectNodeContents(p.querySelector("[data-text]")); const q = r.getBoundingClientRect(), k = p.querySelector("[data-marker]")?.getBoundingClientRect(), bar = getComputedStyle(p, "::before"); return { direction: getComputedStyle(p).direction, gap: [Math.round(q.left - b.left), Math.round(b.right - q.right)], marker: k ? Math.round(k.left - q.right) : null, bar: p.classList.contains("is-current") ? { left: parseFloat(bar.left), right: parseFloat(bar.right) } : null, tools: ${TOOLS} }; })()`;
            await go({ kind: "deliverable", id: summary });
            await app.until(`!!document.querySelector(${J(`${at(0)} [data-text] span[style*="font-size"]`)}) && !!document.querySelector(${J(`${at(1)} [data-marker]`)})`, 45_000);
            await box(tag("align-left-before"), device, `${at(0)} [data-text]`, `${at(0)} textarea.dlv-office-edit`, { dir: "rtl", bar: true });
            const before = await app.run(TOOLS);
            await key("L", "KeyL", 76, CTRL | SHIFT);
            await look(tag("align-left-after"), async () => {
              await app.until(`getComputedStyle(document.querySelector(${J(at(0))})).textAlign === "left"`, 20_000);
              await shut();
              await settled();
              const m = await app.run(placed(0));
              m.before = before;
              const bad = [];
              if (!(m.gap[0] <= 2 && m.gap[1] > 20) || m.direction !== "rtl") bad.push(`the words did not go to the left: ${J(m)}`);
              if (!(m.bar?.left < 0 && m.bar.right > 0)) bad.push(`the bar did not go with them: ${J(m.bar)}`);
              if (before.some(([, on]) => on === "true")) bad.push(`a side was pressed before one was set: ${J(before)}`);
              if (m.tools.length && J(m.tools.filter(([, on]) => on === "true").map(([l]) => l)) !== J(["Align left"])) bad.push(`Align left is not the one pressed: ${J(m.tools)}`);
              return { m, bad };
            });
            await look(tag("align-left-bullet"), async () => {
              await tap(device, `${at(1)} [data-text]`);
              await app.until(`!!document.querySelector(${J(`${at(1)} textarea`)})`, 15_000);
              await key("L", "KeyL", 76, CTRL | SHIFT);
              await app.until(`getComputedStyle(document.querySelector(${J(at(1))})).textAlign === "left"`, 20_000);
              await shut();
              await settled();
              const m = await app.run(placed(1));
              const bad = [];
              if (!(m.gap[0] <= 2 && m.gap[1] > 20)) bad.push(`the words did not go to the left: ${J(m)}`);
              if (!(m.marker >= 3 && m.marker <= 28)) bad.push(`its bullet did not go with them: ${J(m)}`);
              return { m, bad };
            });
            await look(tag("right-picked"), async () => {
              await tap(device, `${at(2)} [data-text]`);
              await app.until(`!!document.querySelector(${J(`${at(2)} textarea`)})`, 15_000);
              await shut();
              await settled();
              const m = await app.run(placed(2));
              return { m, bad: m.bar?.right < 0 && m.bar.left > 0 && m.gap[1] <= 2 ? [] : [`the bar is not at the right, with the words: ${J(m)}`] };
            });
          }
          if (mode === MODES[0] && dir === "ltr") {
            // Pages, painted by its own engine: pictures for the eye, nothing measured.
            if (SHOTS && device.name === "desktop")
              for (const [name, id] of [["lists", lists], ["report", report]]) {
                await go({ kind: "deliverable", id });
                await app.until(name === "lists" ? listsDrawn(MAIN, 1, [CLOSING]) : drawn(MAIN, { last: [CLOSING] }), 45_000);
                await app.run(`(document.querySelector(${J(`${MAIN} .dlv-office-viewswitch button:last-child`)}).click(), true)`);
                await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-pages-page canvas[data-painted]`)})`, 90_000).catch((e) => console.log(`Pages not painted: ${e.message}`));
                await picture(`pages-${name}`);
                await app.run(`(document.querySelector(${J(`${MAIN} .dlv-office-viewswitch button:first-child`)})?.click(), true)`);
              }
          }
        }
      }
    }
    // Once each, in a right-to-left app: a document past the blocks drawn, and Back over a workbook, a deck and a PDF.
    if (DEVICES.some((d) => d.name === "desktop")) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
      await app.run(`(document.documentElement.dir = "rtl", true)`);
      await look("first-blocks-desktop-light-rtl", async () => {
        const many = await own("Minutes.docx", Array.from({ length: 5003 }, (_, i) => paraXml({ text: `Minute ${i + 1}` })).join(""));
        await go({ kind: "deliverable", id: many });
        await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-office-doc>.dlv-state`)})`, 180_000);
        await app.run(`(document.querySelector(${J(`${MAIN} .dlv-office-doc>.dlv-state`)}).scrollIntoView({ block: "center" }), true)`);
        await settled();
        const m = await app.run(readouts([`${MAIN} .dlv-office-doc>.dlv-state`]));
        return { m, bad: [...wrongReadouts(m, "rtl"), ...(m[0].words === "Showing the first 5,000 blocks." ? [] : [`it reads ${J(m[0].words)}`])] };
      });
      const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
      const showcase = await seedShowcase(app.hub, { log: () => {} });
      for (const kind of ["xlsx", "pptx", "pdf"])
        await look(`back-${kind}-desktop-light-rtl`, async () => {
          await app.run(`__pill.go({ project: ${J(showcase.project)}, screen: ${J({ kind: "deliverable", id: showcase.files[kind].deliverable })} })`);
          await app.until(`(document.querySelector(${J(`${MAIN} .dlv-title`)})?.textContent ?? "").length > 0 && !!document.querySelector(${J(`${MAIN} .dlv-back>.ic`)})`, 45_000);
          await sleep(4_000);
          const m = await app.run(`new DOMMatrix(getComputedStyle(document.querySelector(${J(`${MAIN} .dlv-back>.ic`)})).transform).a`);
          return { m, bad: m === -1 ? [] : [`Back does not point back along a right-to-left app: ${m}`] };
        });
    }
    assert.deepEqual(failures, [], `out of place:\n${failures.join("\n")}`);
  } finally {
    if (SHOTS) writeFileSync(join(SHOTS, "manifest.json"), J(manifest, null, 1));
    await app.close();
  }
});
