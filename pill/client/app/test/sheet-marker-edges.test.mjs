// A spreadsheet's note marker at its edges (waves/active #32060, Review 1 #32143 M1/M2, Review 2 #33968 N1/N2,
// #35138 Notes 1-3, #46857 Minors 1-4):
//
//   N1  A noted text cell with a list rule: the marker steps in past the list button at the end corner (3px + 18px +
//       3px), never under or over it, and the cell keeps the marker's room in from the button (51px; a finger's 67px,
//       the marker's whole touch area). It keeps that room at rest too (`has-list-rule`), not only while selected, so
//       a press that shows the button never widens its column (#46857 Minor 1): a number, left to right, and words at
//       the left edge, right to left, keep it on their marker's side, so they never stand indented from the unnoted
//       cells under them. Not in a column with a width of its own: it never moves, and the words need the room (#52189).
//   M1  A number aligned left, centred or justified (an xlsx format) runs like text: its cell is not `is-num`, so its
//       marker takes the end corner and its words stand where its unnoted neighbours' do.
//   R1  Any cell aligned right (a header, a number stored as text) stands on the right edge as a number does: `is-num`,
//       its marker at the left corner (#35138 Note 2). So does a word with no alignment of its own whose text reads
//       right to left (Arabic, Hebrew: `dir=auto` puts it on the right); right to left, a cell aligned left has its
//       marker at the right corner, clear of its words (#46857 Minor 3), and so has an English word with no alignment
//       of its own in the editor (`is-left`: `dir=auto` puts it on the left; #52189).
//   T1  Under a finger, a marker's whole 44px touch area stays clear of its cell's words, never only its badge (#35138
//       Note 1).
//   M2  Column A's number under a finger: its marker's 44px touch area starts at the cell's own left edge, never under
//       the sticky row head beside it (which lies over it).
//   N2  Right to left, a number's list button and marker share the left corner; a text cell's share the end corner
//       either way. Under a finger their touch areas meet halfway across the 3px between them, never over each other.
//   N3  Under a finger the fill handle, in the same corner, leaves the cell's own quarter of its 44px area to the marker, as
//       to a list button: a tap on either took hold of the handle (itm_01MB1SQFMAQ77FATQ3BAJVNHS5). The real taps:
//       sheet-grid-seams.test.mjs.
//   V1  A cell's words stand at its bottom unless its format says otherwise (Excel's default, and the engine's for a
//       cell given only a horizontal alignment): an aligned cell sits level with its unformatted neighbours (#46857
//       Minor 4). A wrapped cell, and a row with a height of its own, take no more room for it (#55880).
//   E1  The first edit saved brings up the tray under the grid: the active cell an Enter had just brought to the foot
//       stays in view (itm_01MAETNKQMBY4Q9CRF66W1KFQZ).
//
// The source rules, with no page; the same edges are measured in a real Chromium on the real hub in
// sheet-marker-edges-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { splitList } from "./css-selectors.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const noComments = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
/** The declarations of the rule whose selector list holds `sel` exactly, in `css` (comments out). */
const ruleOf = (css, sel) => {
  for (const m of noComments(css).matchAll(/([^{}]+)\{([^{}]*)\}/g)) if (splitList(m[1]).includes(sel)) return m[2];
  return null;
};
/** The `@media (pointer:coarse)` block of `css` that holds `needle`. */
const coarseBlock = (css, needle) => {
  const text = noComments(css);
  for (let at = text.indexOf("@media (pointer:coarse){"); at >= 0; at = text.indexOf("@media (pointer:coarse){", at + 1)) {
    let depth = 0, i = text.indexOf("{", at);
    const start = i;
    for (; i < text.length; i++) {
      if (text[i] === "{") depth++;
      else if (text[i] === "}" && --depth === 0) break;
    }
    const block = text.slice(start + 1, i);
    if (block.includes(needle)) return block;
  }
  return "";
};
const CSS = source("deliverables/deliverables.css");

// ------------------------------------------------------------------ the sources

test("N1: a noted text cell's marker steps in past its list button; the cell keeps its room", () => {
  assert.equal(ruleOf(CSS, ".dlv-grid td:not(.is-num).has-list>.dlv-marker.dlv-marker"), "inset-inline-end:24px", "3px + 18px + 3px, as a number's right to left");
  assert.equal(ruleOf(CSS, ".dlv-grid td:not(.is-num).has-note.has-list"), "padding-inline-end:51px");
  const coarse = coarseBlock(CSS, ".dlv-marker::after{");
  // A finger's: the marker's whole touch area kept clear of the words, never only its badge (#35138 Note 1): from the
  // midpoint 22.5px in, 44 across.
  assert.match(coarse, /\n {2}\.dlv-grid td:not\(\.is-num\)\.has-note\.has-list,\.dlv-grid td:not\(\.is-num\)\.has-note\.has-list-rule\{padding-inline-end:67px\}/, "22.5 + 44, rounded up");
  assert.match(coarse, /\n {2}:where\(\[dir=rtl\]\) \.dlv-grid td\.is-num\.has-note\.has-list,\.dlv-grid td\.is-num\.has-note\.has-list\[dir=rtl\],:where\(\[dir=rtl\]\) \.dlv-grid td\.is-num\.has-note\.has-list-rule,\.dlv-grid td\.is-num\.has-note\.has-list-rule\[dir=rtl\]\{padding-left:67px\}/, "a number's right to left, the same");
  // The list button stays where sheet-po2b.css draws it: 3px in, 18px wide.
  assert.match(ruleOf(source("deliverables/office/css/sheet-po2b.css"), ".dlv-list-btn") ?? "", /inset-block:3px;inset-inline-end:3px;[\s\S]*inline-size:18px;/);
});

test("N1 (#46857 Minor 1): a noted cell with a list rule keeps the button's room and its marker's place at rest", () => {
  // Every rule a selected list cell (`has-list`) takes for its room and its marker, a noted one with a rule takes at
  // rest (`has-list-rule`): the same declarations, in the same rule, so the two never drift apart.
  const pairs = [
    [".dlv-grid td:not(.is-num).has-list>.dlv-marker.dlv-marker", ".dlv-grid td:not(.is-num).has-list-rule>.dlv-marker.dlv-marker"],
    [".dlv-grid td:not(.is-num).has-note.has-list", ".dlv-grid td:not(.is-num).has-note.has-list-rule"],
    [":where([dir=rtl]) .dlv-grid td.is-num.has-list>.dlv-marker.dlv-marker", ":where([dir=rtl]) .dlv-grid td.is-num.has-list-rule>.dlv-marker.dlv-marker"],
    [".dlv-grid td.is-num.has-list[dir=rtl]>.dlv-marker.dlv-marker", ".dlv-grid td.is-num.has-list-rule[dir=rtl]>.dlv-marker.dlv-marker"],
    [":where([dir=rtl]) .dlv-grid td.is-num.has-note.has-list", ":where([dir=rtl]) .dlv-grid td.is-num.has-note.has-list-rule"],
  ];
  for (const [sel, rest] of pairs) {
    assert.ok(ruleOf(CSS, sel) !== null, sel);
    assert.equal(ruleOf(CSS, rest), ruleOf(CSS, sel), rest);
  }
  // A number left to right keeps its digits in line with the unnoted numbers under it at rest: no end room for it. The
  // 18px its button takes there (24 less the cell's 6) stands on its marker's side until then: the same room in all.
  assert.equal(ruleOf(CSS, ".dlv-grid td.is-num.has-note.has-list-rule"), null);
  const atRest = ".has-note.has-list-rule:where(:not(.has-list))";
  assert.equal(ruleOf(CSS, `.dlv-grid td.is-num${atRest}`), "padding-left:48px", "30 + 18");
  const coarse = coarseBlock(CSS, ".dlv-marker::after{");
  const own = coarse.indexOf(`\n  .dlv-grid td.is-num${atRest}{padding-left:57px}`), colA = coarse.indexOf(`\n  .dlv-grid :where(tbody th)+td.is-num${atRest}{padding-left:62px}`);
  assert.ok(own >= 0 && colA > own, "a finger's: 39 + 18, column A's 44 + 18");
  assert.ok(coarse.indexOf(":where([dir=rtl]) .dlv-grid td.is-num.has-note.has-list-rule") > colA, "right to left, its 67 (the same weight) over them");
  assert.ok(coarse.includes(".dlv-grid td:not(.is-num).has-list-rule>.dlv-marker::after,"), "a finger's: the marker's area from the midpoint in, at rest too");
  // The editor draws it on a noted cell whose rule it read for the sheet in view, never on a sheet with no notes.
  const src = source("deliverables/office/SpreadsheetEditor.tsx");
  assert.match(src, /"has-list-rule": here\(\)\.length > 0 && notedLists\(\)\.has\(`\$\{r\}:\$\{c\}`\) && !sheetSizes\(\)\?\.cols\.has\(c\)/, "nor in a column with a width of its own");
  // Asked once the engine is there, and again for every bytes it opens (`proj.version()`), never keyed on a load that a
  // progress event's redraw can overtake: a first sheet named "Sheet1" was never asked again (#55880 P2-1).
  assert.match(src, /const keys = typable\(\) && proj\.client\(\) \? \[\.\.\.markers\(\)\.keys\(\)\]\.sort\(\)\.join\(","\) : "";\n\s+return keys \? `\$\{proj\.version\(\)\}\|\$\{active\(\)\}\|\$\{keys\}` : "";/, "no notes or no engine, no ask");
  assert.doesNotMatch(src, /sheetLoads/i);
  assert.match(src, /if \(token !== latest\.notedLists \|\| proj\.client\(\) !== cl\) return;/, "an older load's answer dropped");
  // The button itself is still drawn only on the selected cell, and not while it is typed in; its room stays then, so the
  // column does not move as the editor opens.
  assert.match(src, /const listHere = \(\) => marks\(\)\.l === c && !editingHere\(\);/);
  assert.match(src, /<Show when=\{listHere\(\)\}>/);
  assert.match(src, /"has-list": marks\(\)\.l === c,/);
});

test("R1 (#46857 Minor 3): right to left, a cell aligned left keeps its marker at the right corner, clear of its words", () => {
  const L = ':is(.is-left,[style*="text-align:left"],[style*="text-align: left"])';
  assert.equal(ruleOf(CSS, `:where([dir=rtl]) .dlv-grid td:not(.is-num)${L}>.dlv-marker.dlv-marker`), "inset-inline:auto;right:3px");
  assert.equal(ruleOf(CSS, `.dlv-grid td[dir=rtl]:not(.is-num)${L}>.dlv-marker.dlv-marker`), "inset-inline:auto;right:3px");
  assert.equal(ruleOf(CSS, `:where([dir=rtl]) .dlv-grid td:not(.is-num)${L}.has-note`), "padding-left:6px;padding-right:30px");
  assert.equal(ruleOf(CSS, `:where([dir=rtl]) .dlv-grid td:not(.is-num)${L}.has-note.has-list`), "padding-left:24px", "the list button keeps its own corner");
  // At rest, the button's 18px on the marker's side: the words level with their unnoted neighbours', the same room in all.
  const atRest = ".has-note.has-list-rule:where(:not(.has-list))";
  for (const sel of [`:where([dir=rtl]) .dlv-grid td:not(.is-num)${L}${atRest}`, `.dlv-grid td[dir=rtl]:not(.is-num)${L}${atRest}`]) assert.equal(ruleOf(CSS, sel), "padding-left:6px;padding-right:48px", sel);
  // After the list cell's rules it overrides (the same weight).
  const flat = noComments(CSS);
  assert.ok(flat.indexOf(`:where([dir=rtl]) .dlv-grid td:not(.is-num)${L}>.dlv-marker.dlv-marker`) > flat.indexOf(".dlv-grid td:not(.is-num).has-list>.dlv-marker.dlv-marker"));
  const coarse = coarseBlock(CSS, ".dlv-marker::after{");
  assert.ok(coarse.includes(`:where([dir=rtl]) .dlv-grid td:not(.is-num)${L}.has-note,.dlv-grid td[dir=rtl]:not(.is-num)${L}.has-note{padding-right:39px}`), "a finger's: 3 + 14 + 22");
  assert.ok(coarse.includes(`:where([dir=rtl]) .dlv-grid tbody th+td:not(.is-num)${L}>.dlv-marker::after{inset:50% -3px auto auto;transform:translateY(-50%)}`), "column A's: from the cell's own right edge, beside the row head");
  assert.ok(coarse.includes(`:where([dir=rtl]) .dlv-grid tbody th+td:not(.is-num)${L}.has-note{padding-right:44px}`));
  assert.ok(coarse.includes(`.dlv-grid td[dir=rtl]:not(.is-num)${L}${atRest}{padding-right:57px}`), "39 + 18");
  assert.ok(coarse.includes(`:where([dir=rtl]) .dlv-grid tbody th+td:not(.is-num)${L}${atRest}{padding-right:62px}`), "44 + 18");
});

test("R1 (#52189): a word with no alignment of its own that reads left to right stands left, whichever way the sheet runs", async () => {
  const [sheet] = await loadMany(["deliverables/office/sheetModel"]);
  for (const words of ["On track", "Dubai دبي", "2024", "\u200Eمرحبا"]) {
    for (const css of [undefined, {}, { textAlign: "" }, { textAlign: " General " }]) assert.equal(sheet.standsLeft([0, words, 0, 0], css), true, `${words} ${JSON.stringify(css)}`);
    // Its own alignment says it instead (a cell aligned left has its style's own rules).
    for (const a of ["left", "center", "right", "justify"]) assert.equal(sheet.standsLeft([0, words, 0, 0], { textAlign: a }), false, `${words} ${a}`);
  }
  for (const words of ["مرحبا", "שלום", ""]) assert.equal(sheet.standsLeft([0, words, 0, 0], undefined), false, JSON.stringify(words));
  assert.equal(sheet.standsLeft([0, "42000", 0, 1], undefined), false, "a number stands right");
  assert.equal(sheet.standsLeft(undefined, undefined), false);
  // Never both edges.
  for (const words of ["On track", "مرحبا", "42"]) assert.ok(!(sheet.standsLeft([0, words, 0, 0], undefined) && sheet.standsRight([0, words, 0, 0], undefined)), words);
  assert.match(source("deliverables/office/SpreadsheetEditor.tsx"), /"is-left": here\(\)\.length > 0 && standsLeft\(cell\(\), /);
});

test("V1 (#46857 Minor 4): a cell's words stand at its bottom unless its format says otherwise, as centred as ever at a row's own height", async () => {
  const flat = noComments(CSS);
  assert.ok(flat.includes("\n.dlv-grid td{vertical-align:bottom;padding-bottom:var(--cell-foot,clamp(1px,11.5px - .65em,2.5px))}"));
  assert.ok(coarseBlock(CSS, ".dlv-grid td{height:36px").includes("\n  .dlv-grid td{padding-bottom:var(--cell-foot,clamp(1px,17.5px - .65em,8.5px))}"));
  // Every cell takes these rules and an Enter styles them all again: nothing that reads each cell's style, no line unit.
  assert.doesNotMatch(flat, /\dlh\b/);
  assert.doesNotMatch(flat, /\[style\*="vertical-align/);
  const [sheet, model] = await loadMany(["deliverables/office/sheetModel", "deliverables/office/sheetEditorModel"]);
  // The engine's alignment as the cell takes it; what the Vertical align tool reads back, and Clear formatting writes.
  assert.equal(sheet.cellStyle({ textAlign: "left", alignItems: "flex-end" })["vertical-align"], "bottom");
  assert.equal(sheet.cellStyle({ alignItems: "flex-start" })["vertical-align"], "top");
  assert.equal(sheet.cellStyle({ alignItems: "center" })["vertical-align"], "middle");
  // Top and Middle keep the plain 1px under them; the bottom's padding is the grid's own.
  for (const [a, pad] of [["flex-start", "1px"], ["center", "1px"], ["flex-end", undefined], [undefined, undefined]]) assert.equal(sheet.cellStyle({ alignItems: a })["--cell-foot"], pad, String(a));
  // So does a wrapped cell, however it is aligned, and a row with a height of its own: neither grows for it (#55880 P2-2).
  for (const a of ["flex-end", "flex-start", undefined]) assert.equal(sheet.cellStyle({ alignItems: a, whiteSpace: "pre-wrap" })["--cell-foot"], "1px", `wrapped, ${a}`);
  assert.equal(sheet.cellStyle({ alignItems: "flex-end", whiteSpace: "nowrap" })["--cell-foot"], undefined);
  assert.ok(source("deliverables/office/SpreadsheetEditor.tsx").includes('tr[data-r="${r}"]>*{${sizeStyle(undefined, h)}--cell-foot:1px}`'));
  // Never an inline padding, which would beat a row's own height's 1px (`sizeCss`).
  for (const css of [{ alignItems: "flex-start" }, { alignItems: "center" }, { whiteSpace: "pre-wrap" }]) assert.doesNotMatch(sheet.styleText(sheet.cellStyle(css)), /padding/);
  // A cell being edited keeps the padding it has at rest, so neither its column nor its row moves; its editor lies over
  // the words, out of the flow (itm_01MAJC7TCGEV6HH7WQBFRSDVWY).
  assert.doesNotMatch(ruleOf(source("deliverables/office/css/sheet.css"), ".dlv-grid td.is-editing") ?? "padding", /padding/);
  assert.match(ruleOf(source("deliverables/office/css/sheet.css"), ".dlv-cell-input") ?? "", /^position:absolute;/);
  assert.equal(model.valignOfFile({}), "bottom");
  assert.equal(model.CLEAR_FORMAT.vertical, "bottom");
  // An alignment in the engine's own case is written as CSS matches it (the right-to-left rules read it).
  assert.equal(sheet.cellStyle({ textAlign: "Left" })["text-align"], "left");
  assert.equal(sheet.styleText(sheet.cellStyle({ textAlign: " LEFT " })), "text-align:left");
});

test("nit: alignOf reads an alignment padded or in any case, as standsRight does", async () => {
  const [model] = await loadMany(["deliverables/office/sheetEditorModel"]);
  for (const [v, want] of [[" right ", "right"], [" Left ", "left"], ["CENTER", "center"], ["general", null], ["", null]]) assert.equal(model.alignOf({ textAlign: v }), want, JSON.stringify(v));
  assert.equal(model.alignOf(undefined), null);
});

test("N1/N2: a marker and a list button sharing a corner split their touch areas halfway across the gap", () => {
  const coarse = coarseBlock(CSS, ".dlv-marker::after{");
  const at = (sel) => coarse.indexOf(sel);
  const markerSel = ".dlv-grid td:not(.is-num).has-list>.dlv-marker::after,:where([dir=rtl]) .dlv-grid td.is-num.has-list>.dlv-marker::after,.dlv-grid td.is-num.has-list[dir=rtl]>.dlv-marker::after,.dlv-grid td:not(.is-num).has-list-rule>.dlv-marker::after,:where([dir=rtl]) .dlv-grid td.is-num.has-list-rule>.dlv-marker::after,.dlv-grid td.is-num.has-list-rule[dir=rtl]>.dlv-marker::after";
  const buttonSel = ".dlv-grid td:not(.is-num).has-note.has-list .dlv-list-btn::after,:where([dir=rtl]) .dlv-grid td.is-num.has-note.has-list .dlv-list-btn::after,.dlv-grid td.is-num.has-note.has-list[dir=rtl] .dlv-list-btn::after";
  assert.ok(at(`${markerSel}{inset-inline:auto -1.5px;transform:translateY(-50%)}`) > at(".dlv-marker::after{"), "the marker's area from the midpoint inward, after the centred base");
  assert.ok(at(`${buttonSel}{inset-inline:-1.5px -14px;inline-size:auto;transform:translateY(-50%)}`) >= 0, "the button's from the midpoint (1.5px past its own edge) out to 11px past the cell");
});

/** A function of the editor's own, by its name, lifted out of the source as it stands. */
const lifted = async (name) => {
  const src = source("deliverables/office/SpreadsheetEditor.tsx"), from = src.indexOf(`\nfunction ${name}(`), to = src.indexOf("\n}\n", from);
  assert.ok(from > 0 && to > from, name);
  const ts = (await import("typescript")).default;
  return ts.transpileModule(src.slice(from, to + 3), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
};

test("N3: what a finger takes the fill handle by leaves every badge and list button in sight to itself", async () => {
  const fillReach = new Function(`const FILL_REACH = 22;${await lifted("fillReach")}\nreturn fillReach;`)();
  const box = (left, top, w, h) => ({ left, top, right: left + w, bottom: top + h });
  const [cell, room] = [box(100, 100, 80, 36), box(0, 0, 400, 400)];
  // The handle's middle at the cell's corner, its square 13px; and in the panes, 6px and its rim, inside it.
  const at = (o = {}) => fillReach({ x: 180, y: 136, z: 1, square: box(173.5, 129.5, 13, 13), cell, room, own: [], others: [], ...o });
  const area = (got) => got.rects.reduce((n, r) => n + (r.right - r.left) * (r.bottom - r.top), 0);
  const has = (got, x, y) => got.rects.some((r) => x > r.left && x < r.right && y > r.top && y < r.bottom);
  assert.equal(area(at()), 44 * 44, "nothing by it: all 44 by 44");
  // Its own cell's badge, 28px at its end: that quarter is the cell's, but for the handle's square.
  const mine = at({ own: [box(149, 104, 28, 28)] });
  assert.equal(area(mine), 44 * 44 - 22 * 22 + 6.5 * 6.5);
  assert.deepEqual([has(mine, 160, 118), has(mine, 176, 132), has(mine, 160, 150), has(mine, 195, 120)], [false, true, true, true]);
  // At the cell's other end (a number's; right to left, a word's that stands left): the handle keeps all of it (M1).
  assert.equal(area(at({ own: [box(103, 104, 28, 28)] })), 44 * 44);
  const rtl = { x: 100, square: box(93.5, 129.5, 13, 13) };
  assert.equal(area(at({ ...rtl, own: [box(149, 104, 28, 28)] })), 44 * 44);
  assert.deepEqual([has(at({ ...rtl, own: [box(103, 104, 28, 28)] }), 112, 118), has(at({ ...rtl, own: [box(103, 104, 28, 28)] }), 88, 118)], [false, true], "right to left the cell's quarter is at the handle's right");
  // Badges of the cells below, beside and across the corner (A, B and C): each its own, but where
  // the handle's square is drawn over it; the rest the handle's.
  const others = [box(149, 140, 28, 28), box(183, 104, 28, 28), box(183, 140, 28, 28)];
  for (const [name, o] of [["over the corner", {}], ["in the panes", { x: 177, y: 133, square: box(173, 129, 8, 8) }]]) {
    const got = at({ ...o, own: [box(149, 104, 28, 28)], others }), by = o.x ?? 180, sq = o.square ?? box(173.5, 129.5, 13, 13);
    for (const b of others) for (let x = b.left + 0.5; x < b.right; x++) for (let y = b.top + 0.5; y < b.bottom; y++) assert.equal(has(got, x, y), x > sq.left && x < sq.right && y > sq.top && y < sq.bottom, `${name}: ${x},${y}`);
    assert.ok(has(got, by + 0.5, (o.y ?? 136) + 0.5) && has(got, by + 1, 150) && has(got, 195, 138), `${name}: its middle, down and across between them`);
    assert.ok(area(got) > 380, `${name}: ${area(got)}px²`);
  }
  for (const got of [at({ others: [others[0], box(160, 150, 28, 28)] }), mine]) for (const r of got.rects) for (const q of got.rects) assert.ok(r === q || r.right <= q.left || q.right <= r.left || r.bottom <= q.top || q.bottom <= r.top, "never one over another");
  // Cut off at the room's edge, and none where the handle has scrolled out of it.
  assert.deepEqual(at({ room: box(0, 0, 190, 400) }).box, { left: 158, top: 114, right: 190, bottom: 158 });
  assert.equal(at({ room: box(182, 0, 200, 400) }), null);
  assert.equal(area(at({ z: 0.5 })), 22 * 22, "at the zoom the cells are drawn at");
  // A layer over the grid, by touch alone; the handle in the cell has no area of its own there.
  const css = source("deliverables/office/css/sheet-po2b.css"), coarse = coarseBlock(css, ".dlv-fill-area:not([hidden]){");
  assert.match(coarse, /\.dlv-fill-area:not\(\[hidden\]\)\{display:block;position:absolute;z-index:3;cursor:crosshair;touch-action:none;/);
  assert.match(css, /\n\.dlv-fill-area\{display:none\}/);
  assert.doesNotMatch(css, /\.dlv-fill-handle::(?:after|before)/);
  assert.match(source("deliverables/office/SpreadsheetEditor.tsx"), /class="dlv-fill-area" hidden aria-hidden="true" data-no-swipe-back/, "a drag on it is never the swipe back's (kit/pullAway.ts)");
  assert.match(source("deliverables/office/SpreadsheetEditor.tsx"), /<Show when=\{tooled\(\)\}>\s*<div class="dlv-fill-area"/, "kept through an edit's save: each time it came or went, every cell was styled and laid out again");
});

test("the panes' lines are measured again on a display of another density, each change asked for anew, until the grid goes", async () => {
  const watchDensity = new Function("window", `${await lifted("watchDensity")}\nreturn watchDensity;`);
  const asked = [], heard = new Set();
  const window = {
    devicePixelRatio: 2,
    matchMedia: (media) => {
      const q = { media, addEventListener: (_, f) => heard.add((q.f = f)), removeEventListener: (_, f) => (assert.equal(f, q.f), heard.delete(f), (q.gone = true)) };
      asked.push(q);
      return q;
    },
  };
  const seen = [];
  const end = watchDensity(window)(() => seen.push(window.devicePixelRatio));
  assert.deepEqual([asked.map((q) => q.media), seen], [["(resolution: 2dppx)"], []], "asked, and nothing measured yet");
  for (const dpr of [1, 1.5]) {
    window.devicePixelRatio = dpr;
    asked.at(-1).f();
  }
  assert.deepEqual(asked.map((q) => [q.media, !!q.gone]), [["(resolution: 2dppx)", true], ["(resolution: 1dppx)", true], ["(resolution: 1.5dppx)", false]]);
  assert.deepEqual([seen, heard.size], [[1, 1.5], 1], "measured at each, one listener at a time");
  end();
  assert.deepEqual([heard.size, asked.at(-1).gone], [0, true], "none left");
  assert.doesNotThrow(() => watchDensity({ devicePixelRatio: 1 })(() => assert.fail("never"))(), "no matchMedia");
  assert.match(source("deliverables/office/SpreadsheetEditor.tsx"), /\(\) => gridEl\(\),\s*\(el\) => \(el \? watchDensity\(measureFreeze\) : undefined\),/, "the grid's own measure, ended with it");
});

test("M2: column A's number under a finger: its marker's touch area starts at the cell's own edge", () => {
  const coarse = coarseBlock(CSS, ".dlv-marker::after{");
  const ltr = coarse.indexOf(".dlv-grid tbody th+td.is-num>.dlv-marker::after{left:-3px;transform:translateY(-50%)}");
  const rtl = coarse.indexOf(":where([dir=rtl]) .dlv-grid tbody th+td.is-num>.dlv-marker::after{left:50%;transform:translate(-50%,-50%)}");
  assert.ok(ltr > coarse.indexOf(".dlv-marker::after{content:"), "after the centred base");
  assert.ok(rtl > ltr, "right to left, the row head stands at the other side: the centred area again");
  // Its digits start past the area (44px), a centred one's past its own (39px): never a press on the words for the
  // marker (#35138 Note 1). Right to left, centred again.
  assert.match(coarse, /\n {2}\.dlv-grid td\.has-note\{padding-inline-end:39px\}/, "3 + 14 + 22");
  assert.match(coarse, /\n {2}\.dlv-grid td\.is-num\.has-note\{padding-left:39px\}/);
  const col = coarse.indexOf("\n  .dlv-grid tbody th+td.is-num.has-note{padding-left:44px}");
  const colRtl = coarse.indexOf("\n  :where([dir=rtl]) .dlv-grid tbody th+td.is-num.has-note{padding-left:39px}");
  assert.ok(col > coarse.indexOf("\n  .dlv-grid td.is-num.has-note{padding-left:39px}") && colRtl > col, "column A's 44px over a number's 39, right to left's 39 over it");
  // The row head still lies over a marker (z-index 4 over 2): the area stays clear of it instead.
  assert.match(CSS, /\.dlv-grid tbody th\{left:0;top:auto;z-index:4\}/);
});

test("M1: a number stands on the right edge only when it has no alignment of its own, or right; any cell aligned right does", async () => {
  const [sheet] = await loadMany(["deliverables/office/sheetModel"]);
  const num = [0, "42000", 0, 1], text = [0, "Gulf", 0, 0];
  assert.equal(sheet.standsRight(num, undefined), true);
  assert.equal(sheet.standsRight(num, {}), true);
  assert.equal(sheet.standsRight(num, { textAlign: "right" }), true);
  assert.equal(sheet.standsRight(num, { textAlign: "general" }), true, "an engine value CSS ignores: td.is-num's right");
  for (const a of ["left", "Left", "center", "justify", "start", " left "]) assert.equal(sheet.standsRight(num, { textAlign: a }), false, a);
  assert.equal(sheet.standsRight(text, undefined), false);
  // A word aligned right (a header, a number stored as text) stands on the right edge too: its marker rides the left
  // corner, never indenting it from the unnoted cells beside it (#35138 Note 2).
  for (const a of ["right", "Right", " right "]) assert.equal(sheet.standsRight(text, { textAlign: a }), true, a);
  for (const a of ["left", "center", "general", ""]) assert.equal(sheet.standsRight(text, { textAlign: a }), false, a);
  // A word whose text reads right to left (its first strong letter Arabic or Hebrew: `dir=auto` puts it on the right)
  // stands right when it has no alignment of its own; aligned, its format holds (#46857 Minor 3).
  for (const words of ["مرحبا", "שלום", "2024 دبي", "(דוח)", "\u200Fabc"]) {
    const w = [0, words, 0, 0];
    assert.equal(sheet.standsRight(w, undefined), true, words);
    assert.equal(sheet.standsRight(w, { textAlign: "general" }), true, words);
    assert.equal(sheet.standsRight(w, { textAlign: "" }), true, words);
    for (const a of ["left", "center", "justify"]) assert.equal(sheet.standsRight(w, { textAlign: a }), false, `${words} ${a}`);
  }
  for (const words of ["Gulf", "Dubai دبي", "2024", "", "\u200Eمرحبا", "١٢٣"]) assert.equal(sheet.standsRight([0, words, 0, 0], undefined), false, JSON.stringify(words));
  assert.equal(sheet.startsRightToLeft("  ١٢٣ שלום"), true, "digits passed over: the first strong letter decides");
  assert.equal(sheet.startsRightToLeft(undefined), false);
  assert.equal(sheet.standsRight(undefined, { textAlign: "right" }), true, "an empty cell aligned right: its marker at the left corner too");
  assert.equal(sheet.standsRight(undefined, undefined), false);
  // The sheet draws `is-num` from it, with the cell's own format.
  const src = source("deliverables/office/SpreadsheetEditor.tsx");
  assert.match(src, /"is-num": standsRight\(cell\(\), cell\(\) \? styles\(\)\[cell\(\)!\[2\]\] : undefined\)/);
  assert.doesNotMatch(src, /"is-num": cell\(\)\?\.\[3\] === 1/);
});

test("E1 (enter-fold): a scroller that grows shorter keeps the active cell it showed in view, up and down only", async () => {
  // `keepActiveShown`, lifted out of the source (its types taken off) and run on a cell at a place of our choosing.
  const src = source("deliverables/office/SpreadsheetEditor.tsx");
  const from = src.indexOf("  function keepActiveShown(");
  const to = src.indexOf("  const onGridKey = ", from);
  assert.ok(from >= 0 && to > from);
  const ts = (await import("typescript")).default;
  const code = ts.transpileModule(src.slice(from, to), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  assert.match(src, /let foot: number \| null = null;[\s\S]{0,900}if \(was !== null && foot < was - 0\.5\) keepActiveShown\(/, "the first measure has no foot to compare with: it never scrolls (#55880 Minor 2)");
  assert.doesNotMatch(code, /scrollIntoView|scrollLeft/, "never sideways: a frozen column's cell would scroll to where it sits unstuck");
  const run = ({ cell, at = { r: 28, c: 1 }, frozenRows = 0, top = 161, was = 851, foot = 802 }) => {
    let own = 0;
    // Where the scroller stands as the scroll is marked the grid's own: past it, never before it (#72595 M2).
    let marked = null;
    const wrap = { scrollTop: 100 };
    const make = new Function("untrack", "activeAt", "frozen", "cellEl", "scrollMargins", "zoom", "grid", "boxOf", "markOwnScroll", `${code}\nreturn keepActiveShown;`);
    make((f) => f(), () => at, () => ({ rows: frozenRows, cols: 0 }), () => ({ getBoundingClientRect: () => cell }), () => ({ bottom: 24 }), () => 100, {}, (el) => el.getBoundingClientRect(), () => (own++, (marked = wrap.scrollTop)))(wrap, top, was, foot);
    assert.equal(marked, own ? wrap.scrollTop : null, "marked once scrolled, where it ends");
    return { by: wrap.scrollTop - 100, own };
  };
  assert.deepEqual(run({ cell: { top: 803, bottom: 827 } }), { by: 49, own: 1 }, "the row left 1px past the new foot: back above it, its 24px margin kept");
  assert.deepEqual(run({ cell: { top: 400, bottom: 424 } }), { by: 0, own: 0 }, "well inside: nothing moves");
  assert.deepEqual(run({ cell: { top: 900, bottom: 924 } }), { by: 0, own: 0 }, "scrolled away past the old foot before: left there");
  assert.deepEqual(run({ cell: { top: 20, bottom: 44 } }), { by: 0, own: 0 }, "scrolled away past the top before: left there");
  assert.deepEqual(run({ cell: { top: 803, bottom: 827 }, frozenRows: 30 }), { by: 0, own: 0 }, "a frozen row's cell never leaves the top");
  assert.deepEqual(run({ cell: { top: 803, bottom: 827 }, at: null }), { by: 0, own: 0 }, "no active cell");
  assert.deepEqual(run({ cell: { top: 171, bottom: 851 } }), { by: 10, own: 1 }, "a row taller than the view keeps its top in it");
});
