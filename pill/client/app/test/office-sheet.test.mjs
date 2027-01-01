// The built-in spreadsheet editor's logic, with no page: what its row and column actions stage (1-based rows, column
// letters, counts from the selection), the find words, the keys that start typing, and colours for the colour inputs.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { zipOf } from "./docx-fixture.mjs";

const [M] = await loadMany(["deliverables/office/sheetEditorModel"]);
const HERE = dirname(fileURLToPath(import.meta.url));

test("row and column actions stage the engine's operations for the selection", () => {
  const sel = { r0: 4, c0: 3, r1: 2, c1: 1 }; // B3:D5, picked bottom-right first
  assert.deepEqual(M.ordered(sel), { r0: 2, c0: 1, r1: 4, c1: 3 });
  assert.deepEqual(M.structureOps("row-above", "Q3", sel).ops, [{ op: "xlsx_insert_rows", sheet: { name: "Q3" }, row: 3, count: 1 }]);
  assert.deepEqual(M.structureOps("row-below", "Q3", sel).ops, [{ op: "xlsx_insert_rows", sheet: { name: "Q3" }, row: 6, count: 1 }]);
  assert.deepEqual(M.structureOps("row-delete", "Q3", sel), { label: "Delete rows", ops: [{ op: "xlsx_delete_rows", sheet: { name: "Q3" }, row: 3, count: 3 }] });
  assert.deepEqual(M.structureOps("col-left", "Q3", sel).ops, [{ op: "xlsx_insert_cols", sheet: { name: "Q3" }, col: "B", count: 1 }]);
  assert.deepEqual(M.structureOps("col-right", "Q3", sel).ops, [{ op: "xlsx_insert_cols", sheet: { name: "Q3" }, col: "E", count: 1 }]);
  assert.deepEqual(M.structureOps("col-delete", "Q3", sel), { label: "Delete columns", ops: [{ op: "xlsx_delete_cols", sheet: { name: "Q3" }, col: "B", count: 3 }] });
  assert.equal(M.structureOps("row-delete", "Q3", { r0: 0, c0: 0, r1: 0, c1: 0 }).label, "Delete row");
  for (const a of M.STRUCTURE_ACTIONS) assert.ok(M.structureOps(a.id, "S", { r0: 0, c0: 0, r1: 0, c1: 0 }).ops.length === 1, a.id);
});

test("find words, typing keys, alignment and colours", () => {
  assert.equal(M.findWords(0, null), "");
  assert.equal(M.findWords(0, 0), "No matches");
  assert.equal(M.findWords(1, 7), "2 of 7");
  assert.equal(M.startsTyping({ key: "a" }), true);
  assert.equal(M.startsTyping({ key: "=" }), true);
  assert.equal(M.startsTyping({ key: "a", metaKey: true }), false);
  assert.equal(M.startsTyping({ key: "ArrowUp" }), false);
  assert.equal(M.alignOf({ textAlign: "center" }), "center");
  assert.equal(M.alignOf({ textAlign: "justify" }), null);
  assert.equal(M.alignOf(undefined), null);
  assert.equal(M.colorInput("#ABCDEF", "#000000"), "#abcdef");
  assert.equal(M.colorInput("#abc", "#000000"), "#aabbcc");
  assert.equal(M.colorInput("rgb(255, 0, 16)", "#000000"), "#ff0010");
  assert.equal(M.colorInput("url(x)", "#ffffff"), "#ffffff");
  assert.deepEqual(M.NUMBER_FORMATS.map((f) => f.code), ["General", "0", "0.00", "#,##0", "0%", "yyyy-mm-dd"]);
});

test("the editor stages through the session only, deletes a sheet only by the engine's op (never the last), no full-editing hand-off", () => {
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  assert.match(src, /props\.api\.stage\(/);
  assert.doesNotMatch(src, /call\("xlsx\.(set|format|sheetOp|bookOp|undo|redo)"/);
  // Iter 2C: Delete sheet is `xlsx_delete_sheet`, staged like any edit, and never offered for the last sheet shown.
  assert.match(src, /const ops = deleteSheetOps\(name, list\.length\);/);
  assert.match(src, /case "sheet-delete":\s*return editable\(\) && sheets\(\)\.length > 1;/);
  assert.match(src, /class="dlv-sheet dlv-office-sheet" data-kind="xlsx"/);
  assert.match(src, /aria-label="Sheet tools"/);
  assert.match(src, /props\.api\.locked\(\)\.has\(`sheet:\$\{sheet\(\)\.name\}`\)/);
});

test("an Enter that commits and moves stages one step, from plain fields (#18966 P2-4)", () => {
  const d = new M.CellDraft();
  d.loaded("12");
  d.start(1, 1, "4");
  d.text = "42";
  // Enter: the editor closes once; `pick` (the move) and the blur after it find nothing open.
  assert.deepEqual(d.close(), { r: 1, c: 1, text: "42" });
  assert.equal(d.close(), null);
  assert.equal(d.close(), null);
  assert.equal(d.take("42"), true);
  assert.equal(d.take("42"), false, "the same text twice stages once");
  // Escape puts the cell's own text back.
  d.start(2, 2, "x");
  assert.deepEqual(d.cancel(), { r: 2, c: 2 });
  assert.equal(d.text, "42");
  assert.equal(d.open, null);
});

test("the sheet commits through plain fields, types while an edit applies and flushes before Save (#18966 P1-2, P2-4, P2-5)", () => {
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  // No editor state is read back from a signal right after it was written.
  assert.doesNotMatch(src, /untrack\(inline\)|untrack\(draft\)|untrack\(held\)|setHeld/);
  assert.match(src, /if \(cd\.open\) void commitInline\(\);/);
  // Typing and commits are open while busy; structure is not.
  assert.match(src, /const typable = \(\) => tooled\(\) && !sheetLocked\(\);/);
  assert.match(src, /const editable = \(\) => typable\(\) && !props\.api\.busy\(\);/);
  assert.match(src, /if \(!typable\(\)\) return Promise\.resolve\(false\);\s*const taken = cd\.take\(text\);[\s\S]{0,300}?if \(!taken\) return Promise\.resolve\(false\);/);
  // Save, Cmd/Ctrl+S and close commit what is being typed; Cmd/Ctrl keys pass the inline editor.
  assert.match(src, /const commitDraft = \(\) => \(cd\.open \? commitInline\(\) : cd\.dirty \? commitBar\(\) : undefined\);\s*const offFlush = props\.api\.onFlush\(commitDraft\);/);
  assert.match(src, /onCleanup\(offFlush\)/);
  assert.match(src, /if \(e\.metaKey \|\| e\.ctrlKey\) return;\s*e\.stopPropagation\(\);/);
});

// ------------------------------------------------------------------------------------------------- PO-2B

test("the foot's figures: Sum · Avg · Count without float tails, Count alone with no number", () => {
  assert.equal(M.statsWords({ count: 3, sum: 0.1 + 0.2, numericCount: 2 }), "Sum 0.3 · Avg 0.15 · Count 3");
  assert.equal(M.statsWords({ count: 4, sum: 1234567.5, numericCount: 3 }), "Sum 1,234,567.5 · Avg 411,522.5 · Count 4");
  assert.equal(M.statsWords({ count: 2, sum: 0, numericCount: 0 }), "Count 2");
  assert.equal(M.statNumber(1 / 3), "0.3333");
  assert.equal(M.statNumber(572000 / 21), "27,238.1");
  assert.equal(M.statNumber(1e21), "1.00E+21");
  assert.equal(M.statNumber(0.00001234), "1.23E-5");
  assert.equal(M.statsWords({ count: 9, sum: 10, numericCount: 4, partial: true }), "Sum 10 · Avg 2.5 · Count 9 · Partial");
});

test("the foot draws its figures as a name and a value each, in columns: the same numbers its one line says", () => {
  assert.deepEqual(M.statsParts({ count: 3, sum: 0.1 + 0.2, numericCount: 2 }), [{ name: "Sum", value: "0.3" }, { name: "Avg", value: "0.15" }, { name: "Count", value: "3" }]);
  // With no number in the range there is nothing to sum: Count alone.
  assert.deepEqual(M.statsParts({ count: 2, sum: 0, numericCount: 0 }), [{ name: "Count", value: "2" }]);
  // Partial is said last, a name with no value of its own.
  assert.deepEqual(M.statsParts({ count: 9, sum: 10, numericCount: 4, partial: true }).at(-1), { name: "Partial", value: "" });
  // Every part of the drawn strip is in the line a screen reader hears, in the same order.
  for (const s of [{ count: 4, sum: 1234567.5, numericCount: 3 }, { count: 9, sum: 10, numericCount: 4, partial: true }, { count: 1, sum: 0, numericCount: 0 }]) {
    assert.equal(M.statsParts(s).map((p) => (p.value ? `${p.name} ${p.value}` : p.name)).join(" · "), M.statsWords(s));
  }
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  assert.match(src, /<span class="dlv-vh">\{statsWords\(st\(\)\)\}<\/span>\s*<For each=\{statsParts\(st\(\)\)\}>/, "one line for a screen reader, columns for the eye");
});

test("formulas move with a fill: relative references only, never strings, sheet names or functions", () => {
  assert.equal(M.shiftFormula("B2*C$2+$D3+$E$4", 1, 0), "B3*C$2+$D4+$E$4");
  assert.equal(M.shiftFormula("SUM(B2:B7)/LOG10(A1)", 0, 1), "SUM(C2:C7)/LOG10(B1)");
  assert.equal(M.shiftFormula('"A1"&\'Q1 2026\'!B2&Sheet2!C3', 2, 0), '"A1"&\'Q1 2026\'!B4&Sheet2!C5');
  assert.equal(M.shiftFormula("A1-1", -1, 0), "#REF!-1");
  assert.equal(M.shiftFormula("ZZ9", 0, 0), "ZZ9");
  // Structured references and unquoted sheet names never move (Step 4 P2-8, M1).
  assert.equal(M.shiftFormula("Sales[@Q1]*2+B2", 1, 0), "Sales[@Q1]*2+B3");
  assert.equal(M.shiftFormula("SUM(Sales[[#Data],[Q1]])", 0, 1), "SUM(Sales[[#Data],[Q1]])");
  assert.equal(M.shiftFormula("FY2024!B2+A1", 1, 0), "FY2024!B3+A2");
});

test("a fill extends a run of numbers, moves formulas, copies the rest, and skips hidden rows", () => {
  const src = { "1:1": "1", "2:1": "2", "1:2": "=B2*2", "2:2": "x" };
  const input = (r, c) => src[`${r}:${c}`] ?? "";
  const plan = M.fillPlan({ r0: 1, c0: 1, r1: 2, c1: 2 }, { r0: 1, c0: 1, r1: 5, c1: 2 }, input, new Set([4]));
  assert.deepEqual(plan, [
    { r: 3, c: 1, input: "3" },
    { r: 5, c: 1, input: "5" },
    { r: 3, c: 2, input: "=B4*2" },
    { r: 5, c: 2, input: "=B6*2" },
  ]);
  // Up, and one number copied as it is.
  assert.deepEqual(M.fillPlan({ r0: 3, c0: 0, r1: 3, c1: 0 }, { r0: 1, c0: 0, r1: 3, c1: 0 }, () => "7"), [
    { r: 1, c: 0, input: "7" },
    { r: 2, c: 0, input: "7" },
  ]);
  // Right, a formula moving its columns.
  assert.deepEqual(M.fillPlan({ r0: 0, c0: 0, r1: 0, c1: 0 }, { r0: 0, c0: 0, r1: 0, c1: 2 }, () => "=A2"), [
    { r: 0, c: 1, input: "=B2" },
    { r: 0, c: 2, input: "=C2" },
  ]);
  assert.deepEqual(M.fillTarget({ r0: 1, c0: 1, r1: 2, c1: 1 }, 6, 2), { r0: 1, c0: 1, r1: 6, c1: 1 });
  assert.deepEqual(M.fillTarget({ r0: 1, c0: 1, r1: 2, c1: 1 }, 2, 4), { r0: 1, c0: 1, r1: 2, c1: 4 });
  assert.equal(M.fillTarget({ r0: 1, c0: 1, r1: 2, c1: 1 }, 2, 1), null);
  assert.deepEqual(M.keyFill({ r0: 1, c0: 0, r1: 4, c1: 1 }, "down"), { source: { r0: 1, c0: 0, r1: 1, c1: 1 }, target: { r0: 1, c0: 0, r1: 4, c1: 1 } });
  assert.deepEqual(M.keyFill({ r0: 3, c0: 2, r1: 3, c1: 2 }, "down"), { source: { r0: 2, c0: 2, r1: 2, c1: 2 }, target: { r0: 2, c0: 2, r1: 3, c1: 2 } });
  assert.deepEqual(M.keyFill({ r0: 3, c0: 2, r1: 3, c1: 2 }, "right"), { source: { r0: 3, c0: 1, r1: 3, c1: 1 }, target: { r0: 3, c0: 1, r1: 3, c1: 2 } });
  assert.equal(M.keyFill({ r0: 0, c0: 0, r1: 0, c1: 0 }, "down"), null);
  assert.equal(M.MAX_FILL_CELLS, 1000);
});

test("the fill handle's axis is the pointer's longer pull in pixels: sideways with a row of drift still fills sideways", () => {
  // B2:B3 drawn at 100..180 × 50..98 (80px columns, 24px rows); the handle hangs below its corner.
  const src = { r0: 1, c0: 1, r1: 2, c1: 1 };
  const box = { left: 100, top: 50, right: 180, bottom: 98 };
  // The owner's iPad: dragged right from the corner, 6px of drift puts the pointer over the next row. Counting cells
  // (the old fillTarget) that read as a pull down; in pixels it is 40 right against 6 down.
  assert.deepEqual(M.fillTarget(src, 3, 2), { r0: 1, c0: 1, r1: 3, c1: 1 }, "cells: the old axis");
  assert.deepEqual(M.fillTargetAt(src, 3, 2, box, 220, 104), { r0: 1, c0: 1, r1: 2, c1: 2 }, "right");
  assert.deepEqual(M.fillTargetAt(src, 3, 3, box, 300, 110), { r0: 1, c0: 1, r1: 2, c1: 3 }, "right, two columns");
  assert.deepEqual(M.fillTargetAt(src, 3, 0, box, 60, 104), { r0: 1, c0: 0, r1: 2, c1: 1 }, "left");
  assert.deepEqual(M.fillTargetAt(src, 4, 2, box, 185, 150), { r0: 1, c0: 1, r1: 4, c1: 1 }, "down, a little right");
  assert.deepEqual(M.fillTargetAt(src, 0, 1, box, 140, 20), { r0: 0, c0: 1, r1: 2, c1: 1 }, "up");
  assert.equal(M.fillTargetAt(src, 2, 1, box, 140, 70), null, "over the source");
  assert.equal(M.fillTargetAt(src, 2, 1, box, 185, 70), null, "past the edge but the cell is the source's own");
  // A tie goes down, as the handle sits on the bottom edge.
  assert.deepEqual(M.fillTargetAt(src, 3, 2, box, 190, 108), { r0: 1, c0: 1, r1: 3, c1: 1 });
  // Ordered whichever way the source was picked.
  assert.deepEqual(M.fillTargetAt({ r0: 2, c0: 1, r1: 1, c1: 1 }, 3, 0, box, 60, 104), { r0: 1, c0: 0, r1: 2, c1: 1 });
});

test("a fill left or right: copies, number and named series, formulas and every row of the source", () => {
  // One number copied left.
  assert.deepEqual(M.fillPlan({ r0: 0, c0: 3, r1: 0, c1: 3 }, { r0: 0, c0: 1, r1: 0, c1: 3 }, () => "5"), [
    { r: 0, c: 1, input: "5" },
    { r: 0, c: 2, input: "5" },
  ]);
  // A run of numbers goes on both ways.
  const run = { "0:2": "1", "0:3": "2" };
  const runIn = (r, c) => run[`${r}:${c}`] ?? "";
  assert.deepEqual(M.fillPlan({ r0: 0, c0: 2, r1: 0, c1: 3 }, { r0: 0, c0: 0, r1: 0, c1: 3 }, runIn), [
    { r: 0, c: 0, input: "-1" },
    { r: 0, c: 1, input: "0" },
  ]);
  assert.deepEqual(M.fillPlan({ r0: 0, c0: 2, r1: 0, c1: 3 }, { r0: 0, c0: 2, r1: 0, c1: 5 }, runIn), [
    { r: 0, c: 4, input: "3" },
    { r: 0, c: 5, input: "4" },
  ]);
  // Weekdays go on backwards to the left.
  const days = { "0:2": "Tue", "0:3": "Wed" };
  assert.deepEqual(M.fillPlan({ r0: 0, c0: 2, r1: 0, c1: 3 }, { r0: 0, c0: 0, r1: 0, c1: 3 }, (r, c) => days[`${r}:${c}`] ?? ""), [
    { r: 0, c: 0, input: "Sun" },
    { r: 0, c: 1, input: "Mon" },
  ]);
  assert.deepEqual(M.fillPlan({ r0: 0, c0: 2, r1: 0, c1: 3 }, { r0: 0, c0: 2, r1: 0, c1: 4 }, (r, c) => days[`${r}:${c}`] ?? ""), [{ r: 0, c: 4, input: "Thu" }]);
  // A formula moves its columns left; two rows filled right, each from its own row.
  assert.deepEqual(M.fillPlan({ r0: 1, c0: 2, r1: 1, c1: 2 }, { r0: 1, c0: 0, r1: 1, c1: 2 }, () => "=C1*2"), [
    { r: 1, c: 0, input: "=A1*2" },
    { r: 1, c: 1, input: "=B1*2" },
  ]);
  const two = { "0:0": "a", "1:0": "=A1" };
  assert.deepEqual(M.fillPlan({ r0: 0, c0: 0, r1: 1, c1: 0 }, { r0: 0, c0: 0, r1: 1, c1: 2 }, (r, c) => two[`${r}:${c}`] ?? ""), [
    { r: 0, c: 1, input: "a" },
    { r: 0, c: 2, input: "a" },
    { r: 1, c: 1, input: "=B1" },
    { r: 1, c: 2, input: "=C1" },
  ]);
});

test("Shift+click and Shift+Arrow stretch the selection from its anchor, which stays, over merges and hidden rows", () => {
  const a = { r: 2, c: 2 };
  assert.deepEqual(M.extendSel(a, 4, 5, []), { r0: 2, c0: 2, r1: 4, c1: 5 }, "down-right");
  assert.deepEqual(M.extendSel(a, 0, 0, []), { r0: 2, c0: 2, r1: 0, c1: 0 }, "up-left: the anchor still first");
  assert.deepEqual(M.extendSel(a, 0, 4, []), { r0: 2, c0: 2, r1: 0, c1: 4 }, "up-right");
  assert.deepEqual(M.extendSel(a, 2, 2, []), { r0: 2, c0: 2, r1: 2, c1: 2 }, "back to the anchor");
  // A merge met is taken in whole; the anchor stays the first corner.
  const merge = { r0: 4, c0: 0, r1: 5, c1: 1 };
  assert.deepEqual(M.extendSel(a, 4, 1, [merge]), { r0: 2, c0: 2, r1: 5, c1: 0 });
  const beside = { r0: 3, c0: 1, r1: 4, c1: 2 };
  assert.deepEqual(M.extendSel(a, 3, 2, [beside]), { r0: 2, c0: 2, r1: 4, c1: 1 }, "a merge reaching past the anchor's column keeps the anchor");

  const ext = { rows: 10, cols: 6 };
  let s = { r0: 2, c0: 2, r1: 2, c1: 2 };
  s = M.extendStep(a, s, 1, 0, [], ext);
  assert.deepEqual(s, { r0: 2, c0: 2, r1: 3, c1: 2 });
  s = M.extendStep(a, s, 0, 1, [], ext);
  assert.deepEqual(s, { r0: 2, c0: 2, r1: 3, c1: 3 });
  s = M.extendStep(a, s, -1, 0, [], ext);
  s = M.extendStep(a, s, -1, 0, [], ext);
  assert.deepEqual(s, { r0: 2, c0: 2, r1: 1, c1: 3 }, "through the anchor's row and on up");
  // Rows a view filter hides are stepped over.
  assert.deepEqual(M.extendStep(a, { r0: 2, c0: 2, r1: 2, c1: 2 }, 1, 0, [], ext, (r) => r === 3), { r0: 2, c0: 2, r1: 4, c1: 2 });
  // At the grid's edge it stays as it is (the same selection back).
  const edge = { r0: 0, c0: 0, r1: 0, c1: 0 };
  assert.equal(M.extendStep({ r: 0, c: 0 }, edge, -1, 0, [], ext), edge);
  assert.equal(M.extendStep({ r: 0, c: 0 }, { r0: 0, c0: 0, r1: 9, c1: 5 }, 1, 1, [], ext).r1, 9);
  // Into a merge and back out: a step the merge swallows goes on to the next, never sticking.
  let m = M.extendStep(a, { r0: 2, c0: 2, r1: 2, c1: 2 }, 1, 0, [beside], ext);
  assert.deepEqual(m, { r0: 2, c0: 2, r1: 4, c1: 1 });
  m = M.extendStep(a, m, -1, 0, [beside], ext);
  assert.deepEqual(m, { r0: 2, c0: 2, r1: 2, c1: 1 });
});

test("a merge reaching past the anchor both ways: the anchor stays the active cell (Review 1 P2-2)", () => {
  // A header merged over B1:D1; the anchor C2; Shift+Up (or Shift+click B1) takes the merge in whole.
  const anchor = { r: 1, c: 2 };
  const header = [{ r0: 0, c0: 1, r1: 0, c1: 3 }];
  const made = M.extendSel(anchor, 0, 1, header);
  assert.deepEqual(M.ordered(made), { r0: 0, c0: 1, r1: 1, c1: 3 }, "B1:D2, the merge whole");
  // The range's first corner is not C2 (it is pushed to a side of the merge): the active cell is kept apart.
  assert.notDeepEqual({ r: made.r0, c: made.c0 }, anchor);
  assert.deepEqual(M.stretchActive(made, { anchor, made }), { r: 1, c: 2 }, "the formula bar, Enter, F2 and typing stay on C2");
  assert.deepEqual(M.stretchActive({ ...made }, { anchor, made }), { r: 1, c: 2 }, "the same range, a copy of it");
  // Shift+Up from C2 makes the same range.
  const up = M.extendStep(anchor, { r0: 1, c0: 2, r1: 1, c1: 2 }, -1, 0, header, { rows: 10, cols: 6 });
  assert.deepEqual(M.ordered(up), { r0: 0, c0: 1, r1: 1, c1: 3 });
  assert.deepEqual(M.stretchActive(up, { anchor, made: up }), anchor);
  // Any other selection (a plain click, a fill, Find) is its own first corner.
  assert.deepEqual(M.stretchActive({ r0: 4, c0: 1, r1: 5, c1: 2 }, { anchor, made }), { r: 4, c: 1 });
  assert.deepEqual(M.stretchActive({ r0: 4, c0: 1, r1: 5, c1: 2 }, null), { r: 4, c: 1 });
});

test("a merged anchor stretched up or left stays the active cell (Review 2 M1)", () => {
  const ext = { rows: 10, cols: 6 };
  // B3:C4 merged, the merge picked (its top-left B3 the anchor): Shift+Up, or Shift+click above, reaches row 2.
  const block = [{ r0: 2, c0: 1, r1: 3, c1: 2 }];
  const b3 = { r: 2, c: 1 };
  const up = M.extendStep(b3, { r0: 2, c0: 1, r1: 3, c1: 2 }, -1, 0, block, ext);
  assert.deepEqual(M.ordered(up), { r0: 1, c0: 1, r1: 3, c1: 2 }, "B2:C4");
  assert.notDeepEqual({ r: up.r0, c: up.c0 }, b3, "the range's first corner is pushed off B3");
  assert.deepEqual(M.stretchActive(up, { anchor: b3, made: up }), b3, "Shift+Up: B3 stays active");
  const above = M.extendSel(b3, 0, 1, block);
  assert.deepEqual(M.ordered(above), { r0: 0, c0: 1, r1: 3, c1: 2 }, "B1:C4");
  assert.deepEqual(M.stretchActive(above, { anchor: b3, made: above }), b3, "Shift+click above: B3 stays active");
  // B1:D1 merged, anchor B1: Shift+Left, or Shift+click to its left, reaches column A.
  const header = [{ r0: 0, c0: 1, r1: 0, c1: 3 }];
  const b1 = { r: 0, c: 1 };
  const left = M.extendStep(b1, { r0: 0, c0: 1, r1: 0, c1: 3 }, 0, -1, header, ext);
  assert.deepEqual(M.ordered(left), { r0: 0, c0: 0, r1: 0, c1: 3 }, "A1:D1");
  assert.notDeepEqual({ r: left.r0, c: left.c0 }, b1);
  assert.deepEqual(M.stretchActive(left, { anchor: b1, made: left }), b1, "Shift+Left: B1 stays active");
  const leftClick = M.extendSel(b1, 1, 0, header);
  assert.deepEqual(M.ordered(leftClick), { r0: 0, c0: 0, r1: 1, c1: 3 }, "A1:D2");
  assert.deepEqual(M.stretchActive(leftClick, { anchor: b1, made: leftClick }), b1, "Shift+click left: B1 stays active");
});

test("cells: Shift+click, no stray selection, a drag's end heard anywhere, the fill aimed past its own handle", () => {
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  const td = src.slice(src.indexOf('role="gridcell"'), src.indexOf("onDblClick={() => startInline(r, c)}"));
  assert.match(td, /onMouseDown=\{\(e\) => \{\s*\/\/[^\n]*\n\s*if \(fillDrag\) return;/, "a cell press waits out a fill drag");
  assert.match(td, /e\.preventDefault\(\);\s*window\.getSelection\?\.\(\)\?\.removeAllRanges\?\.\(\);\s*const s = sel\(\);/, "no native text selection");
  assert.match(td, /if \(e\.shiftKey && s\) \{[\s\S]*?const anchor = shiftAnchor\(s\);\s*dragFrom = anchor;\s*stretchTo\(extendSel\(anchor, r, c, liveMerges\(\)\), anchor, true\);/);
  assert.match(td, /focus\.focus\(\{ preventScroll: true \}\);/);
  assert.match(td, /onMouseEnter=\{\(e\) => \{\s*if \(fillDrag\) return;/);
  // A drag stretches from where it began as Shift does (its anchor kept over a merge), never re-picked top-left first.
  // Only with a drag under way and its button down; the cell reached is the one pressed (`press`), before the stretch.
  assert.match(td, /if \(!dragFrom \|\| !\(e\.buttons & 1\)\) return;\s*stretchTo\(extendSel\(dragFrom, r, c, liveMerges\(\)\), dragFrom, true\);\s*\}\}/);
  assert.doesNotMatch(td, /void pick\(grown\(\{ r0: dragFrom\.r/);
  // The active cell is the stretch's anchor (Review 1 P2-2): the focus, the bar's text, its commit, Enter/F2/typing.
  assert.match(src, /const shiftAnchor = \(s: Sel\) => stretchActive\(s, shiftFrom\);/);
  assert.match(src, /const focusCell = \(\): Sel => \{[\s\S]*?const a = shiftAnchor\(s\);/);
  assert.match(src, /const a = shiftAnchor\(next\);\s*await loadDraft\(a\.r, a\.c\);/);
  assert.match(src, /const commitBar = \(\) => \{\s*(?:\/\/[^\n]*\n\s*)*const typed = cd\.dirty;\s*(?:\/\/[^\n]*\n\s*)*draftStage\.cancel\(\);\s*cd\.barDone\(\);\s*const a = activeAt\(\);\s*return a && typed \? commitAt\(a\.r, a\.c, cd\.text\)/);
  assert.match(src, /if \(e\.key === "Enter" \|\| e\.key === "F2"\) \{\s*e\.preventDefault\(\);\s*startInline\(s\.r0, s\.c0\);/, "s is focusCell(): the active cell first");
  // A stretch is forgotten as the sheet, a note's jump or Compare's step picks afresh; a head's Shift goes from the anchor.
  assert.match(src, /if \(index !== untrack\(active\)\) \{\s*shiftFrom = null;/);
  // Compare's step onto a sheet this side has not picks nothing: the stretch goes with the mark.
  assert.equal((src.match(/void commitDraft\(\);\s*(?:\/\/[^\n]*\n\s*if \(!s\) \{\s*shiftFrom = null;\s*return void setSel\(null\);\s*\}\s*)?const go = \(\) => \{\s*shiftFrom = null;\s*setSel\(/g) ?? []).length, 2);
  assert.match(src, /const a = s \? shiftAnchor\(s\) : null;\s*const last = /);
  // The formula bar's address and Freeze Panes take the active cell too (Review 2 P2-2), never the range's first corner.
  assert.match(src, /<span class="dlv-formula-at">\{activeAt\(\) \? a1Of\(activeAt\(\)!\.r, activeAt\(\)!\.c\) : ""\}<\/span>/);
  assert.match(src, /const ops = freezeOps\(sheet\(\)\.name, choice, activeAt\(\), frozen\(\)\);/);
  assert.match(src, /case "freeze-cell":\s*return editable\(\) && \(\(a\) => !!a && \(a\.r > 0 \|\| a\.c > 0\)\)\(activeAt\(\)\);/);
  assert.doesNotMatch(src, /a1Of\(sel\(\)!\.r0, sel\(\)!\.c0\)/);
  // A press clears any text selection left from before (Review 2 P2-1: Chromium pasted into a stale one), both grids.
  assert.match(td, /e\.preventDefault\(\);\s*window\.getSelection\?\.\(\)\?\.removeAllRanges\?\.\(\);\s*const s = sel\(\);/);
  // Shift+Arrow stretches; Arrow alone still steps.
  assert.match(src, /if \(e\.shiftKey && !mod && !e\.altKey && cur\) \{[\s\S]*?extendStep\(anchor, cur, d\[0\], d\[1\], liveMerges\(\), extent\(\), skipRow\)/);
  // A drag released outside the grid ends all the same.
  assert.match(src, /const CELL_DRAG_ENDS = \["mouseup", "pointerup", "pointercancel", "blur"\] as const;/);
  // The fill: the window hears the drag's own pointer, the handle never answers for a cell, the axis in pixels.
  const fill = src.slice(src.indexOf("function startFill(e: PointerEvent) {"), src.indexOf("/** A double-click on the fill handle"));
  // What the browser selected goes at once; under a finger, once its press is a drag.
  assert.match(fill, /dragFrom = null;\s*refDrag = null;[\s\S]*?let going = !finger;\s*const unselect = \(\) => \{\s*if \(going\) window\.getSelection\?\.\(\)\?\.removeAllRanges\?\.\(\);\s*\};\s*unselect\(\);/);
  assert.match(fill, /if \(!going\) \{\s*going = true;\s*unselect\(\);/);
  assert.match(fill, /document\.elementsFromPoint/);
  assert.match(fill, /if \(!el \|\| el\.closest\("\.dlv-fill-handle"\)\) continue;/);
  assert.match(fill, /live = fillTargetAt\(from, at\[0\]!, at\[1\]!, box, x, y\);/);
  assert.match(fill, /window\.addEventListener\("pointermove", move\);\s*window\.addEventListener\("pointerup", up\);\s*window\.addEventListener\("pointercancel", drop\);/);
  assert.match(fill, /if \(ev\.pointerId !== id\) return;/);
  // The capture lost ends the drag only once the handle has left the page (WebKit drops it mid-drag from a handle still there).
  assert.match(fill, /const lost = \(\) => \{\s*if \(!handle\.isConnected\) abort\(\);\s*\};/);
  assert.equal((fill.match(/lostpointercapture/g) ?? []).length, 2, "added and removed, nowhere else");
  assert.match(fill, /handle\.addEventListener\("lostpointercapture", lost\);/);
  // One drag at a time; a window losing focus, a hidden page or a mouse whose button is up drops it unfilled.
  assert.match(fill, /e\.stopPropagation\(\);\s*\/\/[^\n]*\n\s*\/\/[^\n]*\n\s*fillDrag\?\.\(\);/);
  assert.match(fill, /window\.addEventListener\("blur", abort\);\s*document\.addEventListener\("visibilitychange", abort\);/);
  assert.match(fill, /window\.removeEventListener\("blur", abort\);\s*document\.removeEventListener\("visibilitychange", abort\);\s*handle\.removeEventListener\("lostpointercapture", lost\);/);
  assert.match(fill, /if \(ev\.pointerType === "mouse" && !\(ev\.buttons & 1\)\) return abort\(\);/);
  assert.match(fill, /const abort = \(\) => \{\s*live = null;\s*stop\(\);/);
  // The source's box survives the handle's own redraw: the corner cell found again by its address.
  assert.match(fill, /const cornerCell = \(\) => \(handle\.isConnected \?[\s\S]*?grid\?\.querySelector\(`\[data-cell="\$\{cornerAt\}"\]`\)/);
  assert.match(fill, /const \[a, z\] = \[[^;]*, cornerCell\(\)\];\s*if \(!z\) return null;\s*const end = boxOf\(z, grid\);/);
  assert.match(src, /class="dlv-fill-handle"[^>]*ref=\{\(el: HTMLElement\) => nativePress\(el, startFill\)\} onMouseDown=\{\(e: MouseEvent\) => \{\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);/);
  // No browser selection across cells; a cell typed in still selects its text.
  const css = readFileSync(resolve(HERE, "../src/deliverables/deliverables.css"), "utf8");
  assert.match(css, /\n\.dlv-grid td\{-webkit-user-select:none;user-select:none;-webkit-touch-callout:none\}/);
  assert.match(css, /\n\.dlv-grid td\.is-editing,\.dlv-grid \.dlv-cell-input\{-webkit-user-select:text;user-select:text;/);
  // The tray's Send: the notice's pill, 44px in the phone's frame (a mouse too), its press the pill's (no eased scale).
  assert.match(css, /\nhtml\[data-u-at="phone"\] \.dlv-tray-foot \.dlv-btn\.is-primary\{height:auto;min-height:44px;padding:0 12px\}/);
  assert.match(css, /\n\.dlv-tray-foot \.dlv-btn\.is-primary\.is-primary:active:not\(:disabled\)\{transform:translateY\(1px\);transition:none\}/);
  assert.match(css, /\n\.dlv-host-foot\.has-tray \.akn-actions \.btn\.pri\{background:var\(--u-step\);color:var\(--u-text\);--u-wash:inherit\}/);
  // Dismiss steps back wherever the tray waits in the notice (the column, the phone's): never only the phone's.
  const ask = readFileSync(resolve(HERE, "../src/asks/ask-view.css"), "utf8");
  assert.match(ask, /\n\.akn-focus:has\(\.dlv-tray-foot \.dlv-btn\.is-primary\) \.akn-actions \.btn\.pri\{background:var\(--u-step\);color:var\(--u-text\);--u-wash:inherit\}/);
  assert.doesNotMatch(ask, /\.akn-foot:has\(>\.akn-tray/);
  assert.match(ask, /\nhtml\[data-u-at="phone"\] \.akn-actions \.btn\{min-height:44px\}/);
  // "Send updates to thread": its words one flex item (no gap inside), " to thread" still its own span to fold away.
  const tray = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/notes/PendingTray.tsx"), "utf8"), { tr: "" });
  assert.match(tray, /<span>\s*Send updates<span class="dlv-send-to"> to thread<\/span>\s*<\/span>/);
});

test("the view filter hides rows under the header whose value is not kept; the list searches and names blanks", () => {
  const shown = (r, c) => ({ "1:0": "Gulf", "2:0": "Levant", "3:0": "", "1:1": "On track", "2:1": "Over", "3:1": "Over" })[`${r}:${c}`] ?? "";
  const range = { r0: 0, r1: 3 };
  assert.deepEqual([...M.hiddenRows(range, [], shown)], []);
  assert.deepEqual([...M.hiddenRows(range, [{ col: 1, keep: new Set(["Over"]) }], shown)], [1]);
  assert.deepEqual([...M.hiddenRows(range, [{ col: 1, keep: new Set(["Over"]) }, { col: 0, keep: new Set(["Levant", "Gulf"]) }], shown)], [1, 3]);
  assert.equal(M.filterWords(4, 12), "Filtered · 4 / 12 rows");
  assert.equal(M.filterLabel(""), "(Blanks)");
  assert.deepEqual(M.filterMatches(["Gulf", "Café", "", "Levant"], "cafe"), ["Café"]);
  assert.deepEqual(M.filterMatches(["Gulf", ""], "blank"), [""]);
  assert.equal(M.FILTER_SEARCH_FROM, 12);
});

test("PO-2B controls: list dropdown and refusal, the filter popover, the fill handle and its keys", () => {
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  assert.match(src, /cl!\.call\("xlsx\.refused", index, \[\{ r, c, input: text \}\]\)/);
  assert.match(src, /aria-invalid=\{badHere\(\) \? "true" : undefined\}/);
  assert.match(src, /call\("xlsx\.listValues"/);
  assert.match(src, /e\.altKey && e\.key === "ArrowDown"/);
  assert.match(src, /call\("xlsx\.filterValues"/);
  assert.match(src, /aria-label=\{`Filter column \$\{colName\(c\)\}`\}/);
  assert.match(src, /class="dlv-fill-handle"/);
  assert.match(src, /"is-fill-preview": previewHere\(\)/);
  assert.match(src, /call\("xlsx\.fillTarget"/);
  assert.match(src, /stage\(`Fill \$\{a1Of\(t\.r0, t\.c0, t\.r1, t\.c1\)\}`, ops\)/);
  assert.match(src, /call\("xlsx\.stats"/);
  assert.match(src, /statsWords\(st\(\)\)/);
  // Read-only placements draw no editing chrome: the fill handle needs an editable sheet, the filter a full view.
  assert.match(src, /return r && editable\(\) && !inline\(\) \? \{ r: r\.r1, c: r\.c1 \} : null;/);
  assert.match(src, /return !props\.compact && !!f && c >= f\.range\.c0 && c <= f\.range\.c1;/);
  // Read-only and held sheets (canEdit() off): no fill keys, no list commit.
  assert.match(src, /if \(mod && !e\.altKey && !e\.shiftKey && \/\^\[dr\]\$\/i\.test\(e\.key\) && typable\(\)\) \{\s*\/\/[^\n]*\n[^\n]*\n\s*e\.preventDefault\(\);\s*if \(!editable\(\)\) \{/);
  assert.match(src, /if \(!l \|\| input === undefined \|\| !typable\(\)\) return;/);
  // PO-2B styles live in their own sheet: sheet.css is another wave's.
  assert.match(src, /import "\.\/css\/sheet-po2b\.css";/);
  const base = readFileSync(resolve(HERE, "../src/deliverables/office/css/sheet.css"), "utf8");
  assert.match(base, /\.dlv-sheet-stats\{[^}]*font-variant-numeric:tabular-nums/);
  assert.doesNotMatch(base, /dlv-fill-handle|dlv-filter-|dlv-list-btn/);
  const css = readFileSync(resolve(HERE, "../src/deliverables/office/css/sheet-po2b.css"), "utf8");
  assert.match(css, /\.dlv-grid td\.is-fill-preview\{[^}]*dashed/);
  assert.match(css, /@media \(pointer:coarse\)\{[\s\S]*inline-size:44px;block-size:44px/);
  // Every IME guard the editor had is still there.
  assert.ok((src.match(/e\.isComposing \|\| e\.keyCode === 229/g) ?? []).length >= 4);
});

test("formats and refusals skip filtered rows; the fill keys hold back the browser's while busy (Step 4)", () => {
  assert.deepEqual(M.visibleRuns(1, 7, (r) => r === 3 || r === 4), [
    [1, 2],
    [5, 7],
  ]);
  assert.deepEqual(M.visibleRuns(2, 3, () => true), []);
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  // P1-2: clear, format, fill and row delete never touch rows the view filter hides (or has not read).
  assert.match(src, /if \(skipRow\(row\)\) continue;/);
  assert.match(src, /visibleRuns\(r\.r0, r\.r1, skipRow\)\.flatMap/);
  assert.match(src, /props\.api\.say\(SHEET_WORDS\.hiddenRows\)/);
  assert.match(src, /for \(let r = t\.r0; r <= t\.r1; r\+\+\) if \(skipRow\(r\)\) skip\.add\(r\);/);
  // P2-4: a structural edit clears the view filter.
  assert.match(src, /if \(ok\) \{\s*setViewFilter\(\[\]\);/);
  // P1-5: the drag target is a plain variable; P1-6: the grid scrolls at its edges during a drag.
  assert.match(src, /const t = live;/);
  assert.match(src, /wrap\.scrollBy\(dx \* 16, dy \* 16\)/);
  assert.match(src, /"lostpointercapture"/);
  // P2-5: commits run in order.
  assert.match(src, /const run = commits\.then\(/);
  // The sheet's lock is the capability map's own again (list rules no longer lock it there).
  assert.match(src, /const sheetLocked = \(\) => props\.api\.locked\(\)\.has\(`sheet:\$\{sheet\(\)\.name\}`\);/);
});

test("Step 4b: filtered stats count shown rows only; Arabic text starts right; refused stays red while focused", () => {
  // xlsx-filtered: B2:C6 with Sahel (row 5) hidden → the shown runs B2:C4 and B6:C6 summed.
  assert.deepEqual(M.sumStats([{ count: 6, sum: 149680, numericCount: 6 }, { count: 2, sum: 22600, numericCount: 2 }]), { count: 8, sum: 172280, numericCount: 8, partial: false });
  assert.equal(M.statsWords(M.sumStats([{ count: 6, sum: 149680, numericCount: 6 }, { count: 2, sum: 22600, numericCount: 2 }])), "Sum 172,280 · Avg 21,535 · Count 8");
  assert.deepEqual(M.sumStats([{ count: 1, sum: 2, numericCount: 1 }, null]), { count: 1, sum: 2, numericCount: 1, partial: true });
  assert.equal(M.sumStats([null]), null);
  assert.equal(M.sumStats([{ count: 1, sum: 2, numericCount: 1 }], true).partial, true);
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  assert.match(src, /visibleRuns\(r\.r0, r\.r1, skipRow\) : \[\[r\.r0, r\.r1\]/);
  assert.match(src, /if \(next && picked\) scrollToCell\(next\.r, next\.c\);/);
  const css = readFileSync(resolve(HERE, "../src/deliverables/office/css/sheet-po2b.css"), "utf8");
  assert.match(css, /\.dlv-cell-v\[dir=auto\]:not\(\.is-aligned\)\{text-align:start\}/);
  assert.match(css, /\.dlv-grid td\{scroll-margin-inline:48px 24px;scroll-margin-block-end:24px\}/);
  assert.doesNotMatch(css, /scroll-margin-top|scroll-margin-block:/, "sheet.css owns scroll-margin-top");
  const focus = readFileSync(resolve(HERE, "../src/design/no-focus-outline.css"), "utf8");
  const noted = focus.indexOf(".dlv-grid td.is-noted:is(:focus,:focus-visible)");
  const refused = focus.indexOf(".dlv-grid td.is-invalid:is(:focus,:focus-visible){outline:2px solid #B42318 !important");
  assert.ok(noted >= 0 && refused > noted, "the refused cell's rule follows the noted one's, at the same weight");
});

test("Extra Round 1: hidden rows are not drawn; filter rows are read apart; wrapped text wraps; IronCalc warms", () => {
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  assert.match(src, /<For each=\{drawnRows\(\)\}>/);
  assert.doesNotMatch(src, /<tr hidden=/);
  assert.doesNotMatch(src, /setRowsMost\(Math\.ceil\(want/);
  assert.match(src, /cl\.call\("xlsx\.block", index, from, to - 1\)/);
  assert.match(src, /bridge\.warm\(view\)/);
  const css = readFileSync(resolve(HERE, "../src/deliverables/office/css/sheet-po2b.css"), "utf8");
  assert.match(css, /\.dlv-cell-v\{[^}]*white-space:inherit\}/);
});

test("Step 4b P2-C (#43660): Escape after the pause saved puts back what the cell held before editing began", () => {
  const d = new M.CellDraft();
  d.loaded("Budget");
  d.start(3, 1, "B");
  d.text = "Bud";
  // The pause's own save wrote "Bud" (`take` moves `held`), the editor still open.
  assert.equal(d.take("Bud"), true);
  assert.equal(d.opened, "Budget", "what it held when editing began is kept apart from what was last saved");
  d.text = "Budg";
  // Escape: the cell's own text before editing, and the editor told to write it back over the pause's save.
  assert.deepEqual(d.cancel(), { r: 3, c: 1, restore: "Budget" });
  assert.equal(d.text, "Budget");
  assert.equal(d.take("Budget"), true, "written back once");
  // With nothing saved by a pause, Escape is as it always was: nothing to write.
  d.start(3, 1, "x");
  assert.deepEqual(d.cancel(), { r: 3, c: 1 });
});

test("Step 4b P2-D: a list-validated cell is never staged mid-word by the pause; Escape writes back the cell's own text", () => {
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  assert.match(src, /const l = untrack\(rule\);\s*if \(l && l\.r === at\.r && l\.c === at\.c\) return null;/);
  assert.match(src, /if \(at\?\.restore !== undefined && stagedWhileOpen\) \{\s*const mine = untrack\(kept\);\s*void commitAt\(at\.r, at\.c, at\.restore\)\.then\(/);
  assert.match(src, /if \(cd\.open\) stagedWhileOpen = true;/);
  assert.match(src, /function cancelInline\(\) \{\s*draftStage\.cancel\(\);/);
});

describe("#48240 P2-1: Escape in the formula bar after the pause saved puts back what the cell held", () => {
  test("the bar's edit keeps what the cell held before its first key; Escape writes it back only when a pause saved", () => {
    const d = new M.CellDraft();
    d.loaded("Budget", { r: 2, c: 1 });
    // Keys in the bar (`typeDraft` with no inline editor open): its edit begins with what the cell holds now.
    d.barTyped(2, 1);
    d.text = "Bud";
    // The pause's own save wrote "Bud" into the cell (`commitAt` → `take`), the bar still focused.
    assert.equal(d.take("Bud"), true);
    d.barStaged(2, 1);
    // The redraw after that save reads the same cell again: the bar's edit goes on.
    d.loaded("Bud", { r: 2, c: 1 });
    d.barTyped(2, 1);
    d.text = "Budg";
    assert.deepEqual(d.barCancel(), { r: 2, c: 1, restore: "Budget" }, "the cell's own text before the bar's edit, to write back");
    assert.equal(d.text, "Budget", "the bar shows it again, never the pause's half-typed words");
    assert.equal(d.bar, null, "the bar's edit is over");
    assert.equal(d.take("Budget"), true, "written back once");
    assert.equal(d.barCancel(), null, "a second Escape writes nothing");
  });

  test("with nothing saved by a pause, Escape only puts back the bar's text: nothing is written", () => {
    const d = new M.CellDraft();
    d.loaded("12", { r: 0, c: 0 });
    d.barTyped(0, 0);
    d.text = "123";
    assert.equal(d.barCancel(), null);
    assert.equal(d.text, "12");
  });

  test("a formula (`=…`) is never saved by the pause: Escape writes nothing back", () => {
    const d = new M.CellDraft();
    d.loaded("7", { r: 1, c: 1 });
    d.barTyped(1, 1);
    d.text = "=SUM(";
    // `draftStage` returns null for `=…`: neither `take` nor `barStaged` runs.
    assert.equal(d.barCancel(), null);
    assert.equal(d.text, "7");
    assert.equal(d.held, "7");
  });

  test("another cell, another sheet, an inline editor or a commit ends the bar's edit: a later Escape never reverts", () => {
    const staged = (d) => {
      d.loaded("A", { r: 0, c: 0 });
      d.barTyped(0, 0);
      d.text = "AB";
      d.take("AB");
      d.barStaged(0, 0);
      return d;
    };
    // Another cell read into the bar.
    let d = staged(new M.CellDraft());
    d.loaded("other", { r: 5, c: 5 });
    assert.equal(d.bar, null);
    assert.equal(d.barCancel(), null, "never writes cell A's old text over another");
    // A read naming no cell (a note's jump clears the bar first).
    d = staged(new M.CellDraft());
    d.loaded("");
    assert.equal(d.bar, null);
    // An inline editor opened.
    d = staged(new M.CellDraft());
    d.start(0, 0);
    assert.equal(d.bar, null);
    // Committed from the bar (Enter, a flush) or another sheet picked: `barDone`.
    d = staged(new M.CellDraft());
    d.barDone();
    assert.equal(d.barCancel(), null);
    assert.equal(d.text, "AB", "after a commit, Escape keeps what the cell holds now");
    // The pause's save marks only the bar's own cell.
    d = new M.CellDraft();
    d.loaded("x", { r: 0, c: 0 });
    d.barTyped(0, 0);
    d.barStaged(3, 3);
    assert.equal(d.bar.staged, false);
    // A key for another cell starts a new edit from what that cell holds.
    d.barTyped(0, 1);
    assert.deepEqual(d.bar, { r: 0, c: 1, opened: "x", staged: false });
  });

  test("the editor: bar Escape cancels the pause and never types (no new pause); commits, sheets and reads end the bar's edit", () => {
    const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
    assert.match(src, /\} else if \(e\.key === "Escape"\) \{\s*e\.preventDefault\(\);\s*cancelBar\(\);\s*\}/);
    assert.doesNotMatch(src, /typeDraft\(cd\.held\)/, "Escape never re-arms the pause");
    assert.match(src, /function cancelBar\(\) \{\s*draftStage\.cancel\(\);\s*const back = cd\.barCancel\(\);\s*drawDraft\(\);\s*if \(back\) void commitAt\(back\.r, back\.c, back\.restore\);\s*\}/);
    assert.match(src, /const typeDraft = \(text: string\) => \{[\s\S]*?if \(!cd\.open\) \{\s*const a = untrack\(activeAt\);\s*if \(a\) cd\.barTyped\(a\.r, a\.c\);\s*opening = null;\s*\}\s*askAgain\(\);\s*cd\.text = text;/);
    assert.match(src, /if \(cd\.open\) stagedWhileOpen = true;\s*else cd\.barStaged\(at\.r, at\.c\);/);
    assert.match(src, /const at = cd\.open \?\? untrack\(activeAt\);/, "the pause saves the bar's words into the cell its commit and Escape use");
    assert.match(src, /cd\.loaded\(got\.input, \{ r, c \}\);/);
    assert.match(src, /setSel\(null\);\s*\/\/[^\n]*\n\s*cd\.barDone\(\);/, "another sheet ends it");
  });
});

// ---- `#52765` m2 and m3: a pick ends the formula bar's edit (the same cell picked again too) and drops its armed pause;
// a key in the bar while the picked cell's text is still on its way never keeps the cell before it as what Escape puts
// back.

describe("#52765 m2/m3: a pick ends the bar's edit and its pause; a read landing before any save sets what Escape puts back", () => {
  test("m2: the same cell picked again ends the bar's edit: a later Escape never writes back the text from before it", () => {
    const d = new M.CellDraft();
    d.loaded("Budget", { r: 2, c: 1 });
    d.barTyped(2, 1);
    d.text = "Bud";
    // The pause saved "Bud" into the cell.
    d.take("Bud");
    d.barStaged(2, 1);
    // The same cell picked again: `pick` ends the bar's edit (`barDone`), then reads the cell (`loadDraft`).
    d.barDone();
    d.loaded("Bud", { r: 2, c: 1 });
    assert.equal(d.bar, null, "the bar's edit is over");
    // New keys in the bar start a new edit from what the cell holds now.
    d.barTyped(2, 1);
    d.text = "Bu";
    assert.equal(d.barCancel(), null, "Escape writes nothing back: \"Budget\" was left behind by the pick");
    assert.equal(d.text, "Bud");
  });

  test("m3: a key in the bar before the picked cell's text lands takes that text as what Escape puts back", () => {
    const d = new M.CellDraft();
    // The cell before, then a pick of (2, 1): its text is still on its way (`loadDraft`), and a key goes into the bar.
    d.loaded("Old", { r: 0, c: 0 });
    d.barDone();
    d.barTyped(2, 1);
    assert.equal(d.bar.opened, "Old", "(taken from the cell before: the read has not landed)");
    // The read lands: nothing saved by the pause yet, so the cell's own text is what Escape puts back.
    d.loaded("Budget", { r: 2, c: 1 });
    assert.deepEqual(d.bar, { r: 2, c: 1, opened: "Budget", staged: false });
    d.text = "Bud";
    d.take("Bud");
    d.barStaged(2, 1);
    assert.deepEqual(d.barCancel(), { r: 2, c: 1, restore: "Budget" }, "never the cell before's \"Old\"");
  });

  test("m3: once the pause has saved, a read of the same cell keeps what the cell held before the bar's edit", () => {
    const d = new M.CellDraft();
    d.loaded("Budget", { r: 2, c: 1 });
    d.barTyped(2, 1);
    d.text = "Bud";
    d.take("Bud");
    d.barStaged(2, 1);
    d.loaded("Bud", { r: 2, c: 1 });
    assert.equal(d.bar.opened, "Budget");
  });

  test("m3: driven, a pick cancels the bar's armed pause: nothing is staged into the cell just picked", async () => {
    const R = await import("./office-commit-race.mjs");
    const d = new M.CellDraft();
    let active = { r: 2, c: 1 };
    const staged = [];
    const { out: pause, dispose } = R.rooted(() =>
      R.S.idleStage({
        busy: () => false,
        ms: 5,
        // As the editor's: the bar's words into its active cell.
        stage: () => {
          if (d.text === d.held) return null;
          d.barStaged(active.r, active.c);
          staged.push({ ...active, text: d.text });
          return Promise.resolve(true);
        },
      }),
    );
    d.loaded("Budget", { r: 2, c: 1 });
    d.barTyped(2, 1);
    d.text = "Bud";
    pause.poke();
    // Another cell picked, its text still on its way: as `pick` does with no inline editor open.
    pause.cancel();
    d.barDone();
    active = { r: 7, c: 7 };
    await new Promise((r) => setTimeout(r, 30));
    assert.deepEqual(staged, [], "the bar's words are never staged into the cell just picked");
    d.loaded("Other", { r: 7, c: 7 });
    assert.equal(d.text, "Other");
    dispose();
  });

  test("the editor: pick commits the bar's words into the cell left, else cancels the pause and ends the bar's edit, before the selection moves", () => {
    const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
    const C = "(?:\\/\\/[^\\n]*\\n\\s*)*";
    assert.match(
      src,
      new RegExp(
        String.raw`async function pick\([^)]*\) \{[\s\S]*?const next = anchorToMerge\(picked, liveMerges\(\)\);\s*opening = null;\s*dropJumpScroll\(\);\s*if \(cd\.open\) void commitInline\(\);\s*else if \(cd\.dirty\) \{\s*` +
          C +
          String.raw`void commitBar\(\);\s*` +
          C +
          String.raw`if \(cd\.text !== cd\.held\) \{\s*cd\.text = cd\.held;\s*drawDraft\(\);\s*\}\s*\} else \{\s*` +
          C +
          String.raw`draftStage\.cancel\(\);\s*cd\.barDone\(\);\s*\}\s*setSel\(next\);`,
      ),
    );
    // `commitBar` ends the bar's edit and its pause, and reads the active cell (the one left: before `setSel`).
    assert.match(src, /const commitBar = \(\) => \{\s*(?:\/\/[^\n]*\n\s*)*const typed = cd\.dirty;\s*(?:\/\/[^\n]*\n\s*)*draftStage\.cancel\(\);\s*cd\.barDone\(\);\s*const a = activeAt\(\);/);
    // A refusal, of the stage or of a list rule, puts back what the cell held only while still on that cell and sheet.
    assert.match(src, /const sameCell = \(\) => \{\s*const a = untrack\(activeAt\);\s*return untrack\(active\) === index && !!a && a\.r === r && a\.c === c;\s*\};/);
    // Of the stage, the words typed in the bar stay to be tried again; a value not typed there goes from the bar too.
    assert.match(
      src,
      /if \(!ok && cd\.held === text && sameCell\(\)\) \{\s*cd\.held = was;\s*(?:\/\/[^\n]*\n\s*)*if \(syncBar && !cd\.open && cd\.text === text\) \{\s*cd\.text = was;\s*drawDraft\(\);\s*\}\s*reread\(\);\s*\}\s*return ok;/,
    );
    // Delete and a value chosen from the cell's list, and only they, end the bar's edit and put the bar on the new value.
    assert.match(
      src,
      /function commitAt\(r: number, c: number, text: string, syncBar = false\): Promise<boolean> \{\s*const was = cd\.held;\s*const known = cd\.heldKnown;\s*if \(!typable\(\)\) return Promise\.resolve\(false\);\s*const taken = cd\.take\(text\);\s*(?:\/\/[^\n]*\n\s*)*if \(syncBar && !cd\.open\) \{\s*draftStage\.cancel\(\);\s*cd\.barDone\(\);\s*cd\.text = cd\.held;\s*drawDraft\(\);\s*\}\s*if \(!taken\) return Promise\.resolve\(false\);/,
    );
    assert.match(src, /function clearValues\(\) \{[\s\S]{0,200}?if \(r\.r0 === r\.r1 && r\.c0 === r\.c1\) \{\s*void commitAt\(r\.r0, r\.c0, "", true\);\s*return;/);
    assert.match(src, /function chooseFromList\(i: number\) \{[\s\S]{0,250}?void commitAt\(l\.r, l\.c, input, true\)\.then\(/);
    assert.equal(src.match(/commitAt\([^)]*, true\)/g).length, 2);
    assert.match(
      src,
      /if \(ref\) \{\s*(?:\/\/[^\n]*\n\s*)*if \(sameCell\(\)\) \{\s*const mine = cd\.held === text;\s*if \(mine\) cd\.held = was;\s*if \(!cd\.open && cd\.text === text\) \{\s*cd\.text = was;\s*drawDraft\(\);\s*\}\s*if \(mine\) reread\(\);\s*\}\s*(?:\/\/[^\n]*\n\s*)*if \(untrack\(active\) === index\) setInvalid\(\{ r, c \}\);/,
    );
    assert.equal(src.match(/cd\.held = was/g).length, 2, "no other revert");
    // A press in a formula being typed puts a reference in, never picks.
    assert.match(src, /if \(e\.button === 0 && !editingHere\(\) && pickRef\(r, c, e\)\) return;/);
    // The redraw after a save reads the cell through `loadDraft` alone: the bar's edit goes on.
    assert.match(src, /if \(a && \(!cd\.heldKnown \|\| \(!cd\.open && \(cd\.text === cd\.held \|\| cd\.isAt\(untrack\(sheet\)\.name, a\.r, a\.c\)\)\)\)\) void loadDraft\(a\.r, a\.c, true\);/);
    assert.match(src, /await loadDraft\(a\.r, a\.c\);/);
    assert.match(src, /void loadDraft\(at\.r, at\.c\);/);
    assert.match(
      src,
      /async function loadDraft\(r: number, c: number, keepTyping = false\): Promise<void> \{\s*const moved = cd\.move\(untrack\(sheet\)\.name, r, c\);\s*if \(moved\) drawDraft\(\);\s*const cl = proj\.client\(\);\s*if \(!cl \|\| !tooled\(\)\) \{\s*(?:\/\/[^\n]*\n\s*)*if \(moved \|\| !keepTyping\) \{\s*latest\.cell\+\+;\s*reading = null;\s*\}\s*return;\s*\}\s*const token = \+\+latest\.cell;\s*(?:\/\/[^\n]*\n\s*)*const upToDate = !landing\.active\(\) && latest\.drawn === latest\.view;\s*const written = commits;\s*const sheetIdx = untrack\(active\);\s*const asked = cl\.call\("xlsx\.cell", sheetIdx, r, c\)\.then\([\s\S]*?\(\) => null,\s*\);\s*reading = asked;\s*const got = await asked;\s*if \(reading === asked\) reading = null;\s*if \(token !== latest\.cell \|\| proj\.client\(\) !== cl \|\| untrack\(active\) !== sheetIdx \|\| \(cd\.open && cd\.heldKnown\)\) return;\s*(?:\/\/[^\n]*\n\s*)*if \(!got\) \{\s*opening = null;\s*return;\s*\}\s*if \(keepTyping && cd\.heldKnown && cd\.text !== cd\.held\) \{\s*(?:\/\/[^\n]*\n\s*)*if \(upToDate && commits === written\) \{\s*cd\.reread\(got\.input, r, c\);\s*syncDraft\(\);\s*\}\s*return;\s*\}\s*cd\.loaded\(/,
    );
    const model = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/sheetEditorModel.ts"), "utf8"), { tr: "" });
    assert.match(model, /else if \(b && !b\.staged\) b\.opened = text;/);
  });
});

// ---- `#52765` Step 4 P2-1 and m-1, driven: a pick with the bar's words not yet staged commits them into the cell left;
// a flush or the page hidden before the picked cell's text lands writes nothing into the cell picked.

const R = await import("./office-commit-race.mjs");

/**
 * `SpreadsheetEditor`'s formula bar, its pause, `commitAt`, `commitBar`, `pick`, `loadDraft`, its redraw, its flush, and
 * Delete and a list's value on one cell (`clearValues`, `chooseFromList`), as its source has them. `cells` by `row:col` (`1!row:col` on the second sheet). `tooled` off: no tools, so nothing is
 * read; `rules` on: every entry waits on its list rule first (`ruled`). `ms`: the pause's length. The inline editor too
 * (`startInline`, its commit and Escape): `enter`, `key`, `typeIn`, `commit`, `cancel`.
 */
function sheetBar(cells, { typable = () => true, tooled = () => true, rules = false, ms = 5 } = {}) {
  const d = new M.CellDraft();
  let sel = null;
  let active = 0;
  let token = 0;
  let reading = null;
  let opening = null;
  let heldOff = false;
  let stagedWhileOpen = false;
  const drawn = { text: "", unsaved: false };
  const writes = [];
  const gates = [];
  const asks = [];
  const loads = [];
  const ok = () => tooled() && typable();
  const syncDraft = () => (drawn.unsaved = d.dirty || d.text !== d.held);
  /** Where the focus is: "grid", "body" (nothing) or another field. */
  let focus = "grid";
  const drawDraft = () => {
    drawn.text = d.text;
    syncDraft();
  };
  /** Commits made, and those not answered yet. */
  let commits = 0;
  let applying = 0;
  const answered = (run) => {
    commits++;
    applying++;
    return run.finally(() => applying--);
  };
  function commitAt(r, c, text, syncBar = false) {
    const was = d.held;
    const known = d.heldKnown;
    if (!ok()) return Promise.resolve(false);
    const taken = d.take(text);
    if (syncBar && !d.open) {
      pause.cancel();
      d.barDone();
      d.text = d.held;
      drawDraft();
    }
    if (!taken) return Promise.resolve(false);
    if (!known) {
      token++;
      reading = null;
      opening = null;
    }
    const reread = () => {
      if (known) return;
      d.untake(r, c);
      void loadDraft(r, c, true);
    };
    const index = active;
    const sameCell = () => active === index && !!sel && sel.r === r && sel.c === c;
    const stage = () => {
      writes.push({ ...(index ? { sheet: index } : {}), r, c, text });
      return new Promise((res) => gates.push(res)).then((landed) => {
        if (!landed && d.held === text && sameCell()) {
          d.held = was;
          if (syncBar && !d.open && d.text === text) {
            d.text = was;
            drawDraft();
          }
          reread();
        }
        return landed;
      });
    };
    if (!rules) return answered(stage());
    return answered(new Promise((res) => asks.push(res)).then((refused) => {
      if (!refused) return stage();
      if (sameCell()) {
        const mine = d.held === text;
        if (mine) d.held = was;
        if (!d.open && d.text === text) {
          d.text = was;
          drawDraft();
        }
        if (mine) reread();
      }
      return false;
    }));
  }
  let pause;
  const commitBar = () => {
    const typed = d.dirty;
    pause.cancel();
    d.barDone();
    const a = sel;
    return a && typed ? commitAt(a.r, a.c, d.text) : Promise.resolve(false);
  };
  function commitInline() {
    pause.cancel();
    const done = d.close();
    drawDraft();
    return done ? commitAt(done.r, done.c, done.text) : Promise.resolve(false);
  }
  const commitDraft = () => (d.open ? commitInline() : d.dirty ? commitBar() : undefined);
  function startInline(r, c, first) {
    if (!ok()) return;
    if (!d.isAt(`${active}`, r, c)) void pick(r, c);
    if (first === undefined && !d.heldKnown) {
      opening = { r, c };
      if (!reading) void loadDraft(r, c, true);
      return;
    }
    opening = null;
    stagedWhileOpen = false;
    d.start(r, c, first);
    askAgain();
    drawDraft();
  }
  function askAgain() {
    const a = d.open ?? sel;
    if (a && !d.heldKnown && !reading) void loadDraft(a.r, a.c, true);
  }
  function pick(r, c) {
    opening = null;
    if (d.open) void commitInline();
    else if (d.dirty) {
      void commitBar();
      if (d.text !== d.held) {
        d.text = d.held;
        drawDraft();
      }
    } else {
      pause.cancel();
      d.barDone();
    }
    sel = { r, c };
    return loadDraft(r, c);
  }
  async function loadDraft(r, c, keepTyping = false) {
    const moved = d.move(`${active}`, r, c);
    if (moved) drawDraft();
    if (!tooled()) {
      if (moved || !keepTyping) {
        token++;
        reading = null;
      }
      return;
    }
    const mine = ++token;
    const upToDate = applying === 0;
    const written = commits;
    const sheetIdx = active;
    const asked = new Promise((res) => loads.push(res));
    reading = asked;
    const got = await asked;
    if (reading === asked) reading = null;
    if (mine !== token || active !== sheetIdx || (d.open && d.heldKnown)) return;
    if (!got) {
      opening = null;
      return;
    }
    const holds = cells[`${sheetIdx ? `${sheetIdx}!` : ""}${r}:${c}`] ?? "";
    if (keepTyping && d.heldKnown && d.text !== d.held) {
      if (upToDate && commits === written) {
        d.reread(holds, r, c);
        syncDraft();
      }
      return;
    }
    d.loaded(holds, { r, c });
    drawDraft();
    if (heldOff && d.dirty) pause.poke();
    heldOff = false;
    const wanted = opening;
    opening = null;
    if (wanted?.r === r && wanted.c === c && focus !== "field") startInline(r, c);
  }
  /** Another sheet in view (`loadSheet`): nothing selected there yet. */
  const toSheet = (index) => {
    sel = null;
    d.barDone();
    opening = null;
    if (!d.open) {
      d.leave();
      drawDraft();
    }
    active = index;
  };
  const { out, dispose } = R.rooted(() =>
    R.S.idleStage({
      busy: () => false,
      ms,
      stage: () => {
        if (!d.heldKnown) {
          heldOff = d.dirty;
          return null;
        }
        if (d.text.startsWith("=") || d.text === d.held) return null;
        const at = d.open ?? sel;
        if (!at) return null;
        if (d.open) stagedWhileOpen = true;
        else d.barStaged(at.r, at.c);
        return commitAt(at.r, at.c, d.text).then((landed) => (syncDraft(), landed));
      },
    }),
  );
  pause = out;
  return {
    d,
    drawn,
    writes,
    dispose,
    /** The stage oldest still waiting lands (`true`) or is refused (`false`). */
    land: async (landed = true) => (gates.shift()(landed), await R.settle()),
    /** The list rule oldest still asked answers: refused (`true`) or not. */
    ruled: async (refused) => (asks.shift()(refused), await R.settle()),
    /** The oldest `loadDraft` still on its way answers (`false`: the engine failed). */
    loaded: async (read = true) => (loads.shift()(read), await R.settle()),
    pending: () => loads.length,
    type(text) {
      d.barTyped(sel.r, sel.c);
      opening = null;
      askAgain();
      d.text = text;
      drawn.text = text;
      syncDraft();
      pause.poke();
    },
    pick,
    /** Enter, F2 or a double-click on a cell (the active one, left out). */
    enter: (r = sel.r, c = sel.c) => startInline(r, c),
    /** A printable key on the grid. */
    key: (k) => startInline(sel.r, sel.c, k),
    /** Keys in the open inline editor: its whole text now. */
    typeIn(text) {
      assert.ok(d.open, "an inline editor is open");
      askAgain();
      d.text = text;
      drawn.text = text;
      syncDraft();
      pause.poke();
    },
    commit: () => void commitInline(),
    /** Escape in the inline editor (`cancelInline`). */
    cancel() {
      pause.cancel();
      const at = d.cancel();
      drawDraft();
      if (at?.restore !== undefined && stagedWhileOpen) void commitAt(at.r, at.c, at.restore);
      stagedWhileOpen = false;
    },
    /** Escape on the grid with an editor asked for and not open yet. */
    gridEscape: () => void (opening = null),
    /** Backspace or Delete on the grid. */
    erase() {
      if (!opening) this.clear();
    },
    /** The focus goes to another field; `quietly`, with nothing said of it (no `focusout`), or to nothing. */
    focusField({ quietly = false } = {}) {
      focus = "field";
      if (!quietly) opening = null;
    },
    focusNothing: () => void (focus = "body"),
    /** A note's jump, or Compare's step, to a cell of this sheet or another. */
    jump(r, c, index = active) {
      void commitDraft();
      if (index !== active) toSheet(index);
      sel = { r, c };
      void loadDraft(r, c);
    },
    /** The tools back after a conflict. */
    toolsBack() {
      if (tooled() && !d.heldKnown && !reading && sel) void loadDraft(sel.r, sel.c, true);
    },
    /** Another sheet's tab: nothing selected there yet (`loadSheet`). */
    sheet: toSheet,
    /** The view drawn again after an edit, an undo or a save (`draw`). */
    redraw() {
      if (sel && (!d.heldKnown || (!d.open && (d.text === d.held || d.isAt(`${active}`, sel.r, sel.c))))) void loadDraft(sel.r, sel.c, true);
    },
    /** Escape in the bar (`cancelBar`). */
    escape() {
      pause.cancel();
      const back = d.barCancel();
      drawDraft();
      if (back) void commitAt(back.r, back.c, back.restore);
    },
    /** Delete on the one cell selected (`clearValues`). */
    clear() {
      opening = null;
      void commitAt(sel.r, sel.c, "", true);
    },
    /** A value chosen from the cell's list (`chooseFromList`). */
    choose: (value) => void commitAt(sel.r, sel.c, value, true),
    flush: commitDraft,
    async hidden() {
      while (d.dirty && !d.heldKnown && reading) await reading;
      await pause.now();
    },
  };
}

describe("#52765 P2-1/m-1: a pick commits the bar's words into the cell left; nothing reaches the cell picked meanwhile", () => {
  for (const words of ["Apple", "=1+1"]) {
    test(`P2-1: ${words.startsWith("=") ? "a formula" : "a value"} typed in the bar for A1, then B2 picked: A1 takes it, and a flush or the page hidden before B2's text lands writes nothing into B2`, async () => {
      const ed = sheetBar({ "0:0": "A", "1:1": "B" });
      ed.pick(0, 0);
      await ed.loaded();
      ed.type(words);
      ed.pick(1, 1);
      assert.deepEqual(ed.writes, [{ r: 0, c: 0, text: words }], "the bar's words go into A1, the cell they were typed for");
      assert.equal(ed.d.dirty, false, "nothing left to flush");
      assert.deepEqual(ed.drawn, { text: "", unsaved: false }, "and A1's words never show under B2's address");
      assert.equal(ed.d.bar, null, "the bar's edit is over");
      // B2's text is still on its way: a flush and the page hidden.
      assert.equal(ed.pending(), 1);
      await ed.flush();
      void ed.hidden();
      await new Promise((r) => setTimeout(r, 20));
      assert.deepEqual(ed.writes, [{ r: 0, c: 0, text: words }], "B2 receives nothing");
      await ed.land();
      await ed.loaded();
      assert.equal(ed.d.text, "B", "B2's own text in the bar");
      await ed.flush();
      await ed.hidden();
      assert.equal(ed.writes.length, 1);
      ed.dispose();
    });
  }

  test("P2-1: the sheet view-only by the pick: nothing written anywhere, and the words never reach B2", async () => {
    let on = true;
    const ed = sheetBar({ "0:0": "A", "1:1": "B" }, { typable: () => on });
    ed.pick(0, 0);
    await ed.loaded();
    ed.type("Apple");
    on = false;
    ed.pick(1, 1);
    assert.equal(ed.d.text, ed.d.held, "the words go with the edit");
    on = true;
    await ed.flush();
    void ed.hidden();
    await new Promise((r) => setTimeout(r, 20));
    assert.deepEqual(ed.writes, [], "nothing written into A1 or B2");
    ed.dispose();
  });

  test("P2-1: A1's stage refused while B2's text is on its way: nothing is flushed into B2, and A1's old value never shows under it", async () => {
    const ed = sheetBar({ "0:0": "A", "1:1": "B" });
    ed.pick(0, 0);
    await ed.loaded();
    ed.type("Apple");
    ed.pick(1, 1);
    await ed.land(false);
    assert.equal(ed.d.held, ed.d.text, "the bar holds nothing unsaved: nothing left to flush");
    assert.notEqual(ed.drawn.text, "A", "A1's old value is never drawn under B2's address");
    await ed.flush();
    void ed.hidden();
    await new Promise((r) => setTimeout(r, 20));
    assert.deepEqual(ed.writes, [{ r: 0, c: 0, text: "Apple" }], "B2 receives nothing");
    await ed.loaded();
    assert.equal(ed.d.text, "B");
    ed.dispose();
  });

  test("P2-1: refused on the same cell (Enter, no pick), the words stay in the bar to be tried again", async () => {
    const ed = sheetBar({ "0:0": "A" });
    ed.pick(0, 0);
    await ed.loaded();
    ed.type("Apple");
    void ed.flush();
    await ed.land(false);
    assert.equal(ed.d.held, "A");
    assert.equal(ed.d.text, "Apple");
    ed.dispose();
  });
});

describe("#53224: a refusal, a dropped draft and a redraw's read each keep to their own cell", () => {
  /** The bar with a pause long enough never to fire by itself here: `hidden` is what saves. */
  const bar = (cells, opts) => sheetBar(cells, { ms: 60_000, ...opts });
  /** A1 typed and left for B2, whose own text (the same words) has landed before A1's answer comes. */
  const movedOn = async (opts) => {
    const ed = bar({ "0:0": "A", "1:1": "Apple", "1!0:0": "Apple" }, opts);
    ed.pick(0, 0);
    await ed.loaded();
    ed.type("Apple");
    ed.pick(1, 1);
    await ed.loaded();
    assert.equal(ed.d.held, "Apple");
    return ed;
  };
  /** Then B2 edited, saved by the pause, and Escape: B2 is written back to its own text. */
  const editThenEscape = async (ed, { rules = false } = {}) => {
    const from = ed.writes.length;
    ed.type("Apples");
    void ed.hidden();
    await R.settle();
    if (rules) await ed.ruled(false);
    await ed.land();
    ed.escape();
    await R.settle();
    if (rules) await ed.ruled(false);
    assert.deepEqual(ed.writes.slice(from), [
      { r: 1, c: 1, text: "Apples" },
      { r: 1, c: 1, text: "Apple" },
    ], "Escape writes back B2's own text, never A1's old value");
    assert.equal(ed.d.text, "Apple");
  };

  test("m-a: A1's stage refused once B2, holding the same text, is in the bar: B2's text stays, and its Escape writes it back", async () => {
    const ed = await movedOn();
    await ed.land(false);
    assert.equal(ed.d.held, "Apple");
    assert.equal(ed.d.text, "Apple");
    await editThenEscape(ed);
    ed.dispose();
  });

  test("m-a: A1's entry refused late by its list rule once B2, holding the same text, is in the bar: the same", async () => {
    const ed = await movedOn({ rules: true });
    await ed.ruled(true);
    assert.equal(ed.d.held, "Apple");
    assert.equal(ed.d.text, "Apple");
    assert.equal(ed.drawn.text, "Apple");
    assert.deepEqual(ed.writes, [], "the refused entry is never staged");
    await editThenEscape(ed, { rules: true });
    ed.dispose();
  });

  for (const rules of [false, true]) {
    test(`m-a: refused by ${rules ? "its list rule" : "the stage"} once the same cell of another sheet is in the bar: that sheet's text stays`, async () => {
      const ed = bar({ "0:0": "A", "1!0:0": "Apple" }, { rules });
      ed.pick(0, 0);
      await ed.loaded();
      ed.type("Apple");
      void ed.flush();
      ed.sheet(1);
      ed.pick(0, 0);
      await ed.loaded();
      await (rules ? ed.ruled(true) : ed.land(false));
      assert.equal(ed.d.held, "Apple");
      assert.equal(ed.d.text, "Apple");
      ed.dispose();
    });
  }

  test("m-a: refused by its list rule on the same cell, the bar shows what the cell holds again", async () => {
    const ed = bar({ "0:0": "A" }, { rules: true });
    ed.pick(0, 0);
    await ed.loaded();
    ed.type("Apple");
    void ed.flush();
    await ed.ruled(true);
    assert.equal(ed.d.held, "A");
    assert.equal(ed.drawn.text, "A");
    assert.equal(ed.drawn.unsaved, false);
    ed.dispose();
  });

  test("m-b: the tools away by the pick (a conflict): no read comes, and the dropped words and the unsaved mark go at once", async () => {
    let on = true;
    const ed = bar({ "0:0": "A", "1:1": "B" }, { tooled: () => on });
    ed.pick(0, 0);
    await ed.loaded();
    ed.type("Apple");
    assert.deepEqual(ed.drawn, { text: "Apple", unsaved: true });
    on = false;
    ed.pick(1, 1);
    assert.equal(ed.pending(), 0, "nothing is read with the tools away");
    assert.deepEqual(ed.drawn, { text: "", unsaved: false }, "nor does A1's text show under B2");
    assert.deepEqual(ed.writes, []);
    // The conflict over: B2's own text is read.
    on = true;
    ed.toolsBack();
    await ed.loaded();
    assert.deepEqual(ed.drawn, { text: "B", unsaved: false });
    ed.dispose();
  });

  test("a redraw's read lands after keys typed meanwhile: they stay, and are saved into their cell", async () => {
    const ed = bar({ "0:0": "A" });
    ed.pick(0, 0);
    await ed.loaded();
    ed.redraw();
    ed.type("Ap");
    await ed.loaded();
    assert.equal(ed.d.text, "Ap");
    assert.deepEqual(ed.drawn, { text: "Ap", unsaved: true });
    void ed.hidden();
    await R.settle();
    assert.deepEqual(ed.writes, [{ r: 0, c: 0, text: "Ap" }]);
    ed.dispose();
  });

  test("a redraw's read with nothing typed meanwhile brings the cell's new value", async () => {
    const cells = { "0:0": "A" };
    const ed = bar(cells);
    ed.pick(0, 0);
    await ed.loaded();
    cells["0:0"] = "Z";
    ed.redraw();
    await ed.loaded();
    assert.deepEqual(ed.drawn, { text: "Z", unsaved: false });
    ed.dispose();
  });

  // These two once had the read clobber the keys, since they went onto A1's text, still in the bar (`#53224`). The bar is
  // now empty from the pick on (`#55923`): the keys are B2's own, and stay.
  test("keys typed in the bar before the picked cell's read lands start from an empty bar and stay; Escape puts back the cell's own text", async () => {
    const ed = bar({ "0:0": "A", "1:1": "B" });
    ed.pick(0, 0);
    await ed.loaded();
    ed.pick(1, 1);
    assert.equal(ed.drawn.text, "", "never A1's text to type onto");
    ed.type("x");
    await ed.loaded();
    assert.deepEqual(ed.drawn, { text: "x", unsaved: true });
    assert.deepEqual(ed.d.bar, { r: 1, c: 1, opened: "B", staged: false });
    ed.escape();
    assert.deepEqual(ed.drawn, { text: "B", unsaved: false });
    assert.deepEqual(ed.writes, []);
    ed.dispose();
  });

  test("a redraw's read that overtakes the pick's own does the same: A1's words never reach B2", async () => {
    const ed = bar({ "0:0": "A", "1:1": "B" });
    ed.pick(0, 0);
    await ed.loaded();
    ed.type("Apple");
    ed.pick(1, 1);
    // A1's save lands and the sheet is drawn again while B2's text is still on its way: the pick's answer is dropped.
    await ed.land();
    ed.redraw();
    await ed.loaded();
    assert.equal(ed.drawn.text, "");
    ed.type("x");
    await ed.loaded();
    assert.deepEqual(ed.drawn, { text: "x", unsaved: true });
    ed.escape();
    assert.deepEqual(ed.drawn, { text: "B", unsaved: false });
    assert.deepEqual(ed.writes, [{ r: 0, c: 0, text: "Apple" }], "B2 receives nothing");
    // B2's text is in the bar now: a later redraw's read gives way to keys again.
    ed.redraw();
    ed.type("Bx");
    await ed.loaded();
    assert.equal(ed.d.text, "Bx");
    ed.dispose();
  });

  test("a read answered after another sheet was opened is dropped", async () => {
    const ed = bar({ "0:0": "A", "1:1": "B" });
    ed.pick(0, 0);
    await ed.loaded();
    ed.pick(1, 1);
    ed.sheet(1);
    await ed.loaded();
    assert.equal(ed.d.text, "", "the other sheet's bar never takes it, nor keeps A1's");
    ed.dispose();
  });
});

describe("#53387 P1: Delete, or a value chosen from the cell's list, is never undone by what comes next", () => {
  const SETS = [
    { what: "Delete", from: "Blue", to: "", act: (ed) => ed.clear() },
    { what: "a list's value", from: "Blue", to: "Red", act: (ed) => ed.choose("Red") },
  ];
  /** A1 picked and read, holding `from`; B2 holds "B". */
  const onA1 = async (from, opts) => {
    const cells = { "0:0": from, "1:1": "B" };
    const ed = sheetBar(cells, { ms: 60_000, ...opts });
    ed.pick(0, 0);
    await ed.loaded();
    return { ed, cells };
  };

  for (const { what, from, to, act } of SETS) {
    const once = [{ r: 0, c: 0, text: to }];

    for (const landed of [true, false]) {
      test(`${what}, then a move ${landed ? "after" : "before"} it lands: written once, the old value never back`, async () => {
        const { ed } = await onA1(from);
        act(ed);
        assert.deepEqual(ed.drawn, { text: to, unsaved: false }, "the bar shows the new value at once, nothing unsaved");
        if (landed) await ed.land();
        ed.pick(1, 1);
        if (!landed) await ed.land();
        await ed.loaded();
        assert.deepEqual(ed.writes, once);
        assert.deepEqual(ed.drawn, { text: "B", unsaved: false });
        ed.dispose();
      });
    }

    test(`${what}, then a flush (Save) and the page hidden: the old value never back`, async () => {
      const { ed } = await onA1(from);
      act(ed);
      await ed.land();
      assert.equal(ed.flush(), undefined, "nothing left to flush");
      await ed.hidden();
      await R.settle();
      assert.deepEqual(ed.writes, once);
      ed.dispose();
    });

    test(`${what} while a redraw's read is on its way, then a move: the old value never back`, async () => {
      const { ed, cells } = await onA1(from);
      ed.redraw();
      act(ed);
      // The read was asked before the edit: it answers with the old value.
      await ed.loaded();
      cells["0:0"] = to;
      await ed.land();
      ed.redraw();
      await ed.loaded();
      assert.deepEqual(ed.drawn, { text: to, unsaved: false });
      ed.pick(1, 1);
      await ed.loaded();
      assert.deepEqual(ed.writes, once);
      ed.dispose();
    });

    test(`${what} while a redraw's read is on its way, then a move before anything else: the same`, async () => {
      const { ed } = await onA1(from);
      ed.redraw();
      act(ed);
      await ed.loaded();
      ed.pick(1, 1);
      await ed.land();
      assert.deepEqual(ed.writes, once);
      ed.dispose();
    });

    test(`${what} refused by the stage, then a move: the bar shows what the cell holds, and nothing is sent again`, async () => {
      const { ed } = await onA1(from);
      act(ed);
      await ed.land(false);
      assert.equal(ed.d.held, from);
      assert.deepEqual(ed.drawn, { text: from, unsaved: false });
      ed.pick(1, 1);
      await ed.loaded();
      assert.deepEqual(ed.writes, once);
      ed.dispose();
    });

    test(`${what} refused by the stage once new words are typed in the bar: the words stay`, async () => {
      const { ed } = await onA1(from);
      act(ed);
      ed.type("Green");
      await ed.land(false);
      assert.equal(ed.d.held, from);
      assert.equal(ed.d.text, "Green");
      ed.dispose();
    });

    test(`${what} over words typed in the bar and not yet staged: they go, and neither the pause nor Escape brings anything back`, async () => {
      const { ed } = await onA1(from, { ms: 5 });
      ed.type("Bl");
      act(ed);
      assert.equal(ed.d.bar, null, "the bar's edit is over");
      await new Promise((r) => setTimeout(r, 20));
      ed.escape();
      ed.pick(1, 1);
      assert.deepEqual(ed.writes, once);
      ed.dispose();
    });

    test(`${what} of what the cell holds already, over words typed in the bar: nothing is written, and the words go`, async () => {
      const { ed } = await onA1(to);
      ed.type("Bl");
      act(ed);
      assert.deepEqual(ed.drawn, { text: to, unsaved: false });
      ed.pick(1, 1);
      await ed.loaded();
      assert.deepEqual(ed.writes, []);
      ed.dispose();
    });
  }

  test("a list's value refused by its list rule, then a move: the old value shown, nothing staged", async () => {
    const { ed } = await onA1("Blue", { rules: true });
    ed.choose("Red");
    await ed.ruled(true);
    assert.deepEqual(ed.drawn, { text: "Blue", unsaved: false });
    ed.pick(1, 1);
    assert.deepEqual(ed.writes, []);
    ed.dispose();
  });

  test("an inline editor open: its own words stay for its commit", async () => {
    const { ed } = await onA1("Blue");
    ed.d.start(0, 0, "Gr");
    ed.clear();
    assert.equal(ed.d.text, "Gr");
    assert.deepEqual(ed.d.close(), { r: 0, c: 0, text: "Gr" });
    ed.dispose();
  });
});

test("#53387 Minor 1: A1's read landing with the tools away, B2 picked: a key typed as a redraw reads B2 is B2's own, A1's text never under it", async () => {
  let on = true;
  const ed = sheetBar({ "0:0": "A", "1:1": "B" }, { tooled: () => on, ms: 60_000 });
  ed.pick(0, 0);
  on = false;
  ed.pick(1, 1);
  await ed.loaded();
  assert.notEqual(ed.d.text, "A", "A1's answer is dropped: B2 is the cell picked");
  on = true;
  ed.redraw();
  assert.equal(ed.drawn.text, "");
  ed.type("x");
  await ed.loaded();
  assert.deepEqual(ed.drawn, { text: "x", unsaved: true });
  ed.escape();
  assert.deepEqual(ed.drawn, { text: "B", unsaved: false });
  await ed.flush();
  assert.deepEqual(ed.writes, []);
  ed.dispose();
});

// ---- The sheet refilled while the engine still parses it: a block read early comes back short, and each `xlsx:progress`
// reads it again. `refreshSheet` and its listener are taken out of `SpreadsheetEditor.tsx` and compiled alone, so what
// runs here is the editor's own code.

/** The editor's own source from `from` to the first `end` after it. */
const cut = (() => {
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  return (from, end = "\n  }\n") => {
    const a = src.indexOf(from);
    const b = src.indexOf(end, a);
    assert.ok(a >= 0 && b > a, `${from} is found in SpreadsheetEditor.tsx`);
    return src.slice(a, b + end.length);
  };
})();
/** `editor`, as a module's TypeScript exports it. */
async function editorOf(source) {
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  return (await import(`data:text/javascript,${encodeURIComponent(js)}`)).editor;
}

const refillOf = await editorOf(
  `export function editor({ proj, active, rowsMost, setRows, sheetFilters, setSheetFilters, latest, ordered }) {
    const untrack = (f) => f();
    // A note's jump waiting for its row (#55923): not what is tested here.
    const rowsDrawn = () => {};
    // Nor the cell kept as it was drawn while it is typed in (inline-edit-no-jump.test.mjs).
    const rowsLanded = () => {};
    let listening = false;
    ${cut("async function refreshSheet(", "\n  }\n")}
    return () => {
      const c = proj.client();
      ${cut("if (c && !listening) {", "\n    }\n")}
    };
  }`,
);

describe("a sheet still being parsed when first read fills in as the engine reports progress", () => {
  const settle = () => new Promise((r) => setTimeout(r, 0));
  /** The editor on sheet 0, first read short (one row); every `xlsx.block` waits in `reads` until the test answers it. */
  function sheet() {
    const reads = [];
    const heard = [];
    const client = {
      on: (event, fn) => heard.push([event, fn]),
      call: (method, ...args) => new Promise((ok, no) => reads.push({ method, args, rows: (rows) => ok({ rows }), fail: no })),
    };
    const s = { active: 0, client, rows: ["r1"], filters: new Map(), latest: { sheet: 1 }, reads, heard };
    const listen = refillOf({
      proj: { client: () => s.client, opened: () => null },
      active: () => s.active,
      rowsMost: () => 200,
      setRows: (rows) => (s.rows = rows),
      sheetFilters: () => s.filters,
      setSheetFilters: (m) => (s.filters = m),
      latest: s.latest,
      ordered: M.ordered,
    });
    listen();
    return Object.assign(s, { listen, progress: (p) => heard.forEach(([, fn]) => fn(p)) });
  }

  test("each report reads the rows in view again, until the whole sheet is drawn", async () => {
    const s = sheet();
    s.progress({ sheet: 0, done: false });
    assert.deepEqual(s.reads.map((r) => [r.method, ...r.args]), [["xlsx.block", 0, 0, 199]]);
    s.reads[0].rows(["r1", "r2"]);
    await settle();
    assert.deepEqual(s.rows, ["r1", "r2"]);
    s.progress({ sheet: 0, done: true });
    s.reads[1].rows(["r1", "r2", "r3"]);
    await settle();
    assert.deepEqual(s.rows, ["r1", "r2", "r3"]);
  });

  test("the engine is listened to once, however often the workbook is drawn again", () => {
    const s = sheet();
    s.listen();
    s.listen();
    assert.deepEqual(s.heard.map(([event]) => event), ["xlsx:progress"]);
  });

  test("another sheet's progress, or one that names no sheet, reads nothing", () => {
    const s = sheet();
    s.progress({ sheet: 1, done: true });
    s.progress({ done: true });
    assert.equal(s.reads.length, 0);
    assert.deepEqual(s.rows, ["r1"]);
  });

  test("an early read answered after a later one never shortens the sheet again", async () => {
    const s = sheet();
    s.progress({ sheet: 0, done: false });
    s.progress({ sheet: 0, done: true });
    s.reads[1].rows(["r1", "r2", "r3"]);
    await settle();
    s.reads[0].rows(["r1", "r2"]);
    await settle();
    assert.deepEqual(s.rows, ["r1", "r2", "r3"]);
  });

  test("a read answered after another sheet was opened, or the engine replaced, is dropped", async () => {
    const other = sheet();
    other.progress({ sheet: 0, done: true });
    // As `loadSheet` does on the way to another sheet.
    other.latest.sheet++;
    other.active = 1;
    other.rows = ["other"];
    other.reads[0].rows(["r1", "r2"]);
    await settle();
    assert.deepEqual(other.rows, ["other"]);

    const replaced = sheet();
    replaced.progress({ sheet: 0, done: true });
    replaced.client = { on() {}, call: () => Promise.resolve({ rows: [] }) };
    replaced.reads[0].rows(["r1", "r2"]);
    await settle();
    assert.deepEqual(replaced.rows, ["r1"]);
  });

  test("a read the engine fails keeps the rows drawn; the next report still fills the sheet", async () => {
    const s = sheet();
    s.progress({ sheet: 0, done: false });
    s.reads[0].fail(new Error("the worker stopped"));
    await settle();
    assert.deepEqual(s.rows, ["r1"]);
    s.progress({ sheet: 0, done: true });
    s.reads[1].rows(["r1", "r2"]);
    await settle();
    assert.deepEqual(s.rows, ["r1", "r2"]);
  });

  test("the last report brings the sheet's own filter, or none; one still parsing says nothing of it", () => {
    const s = sheet();
    s.progress({ sheet: 0, done: false, filter: { range: { r0: 0, c0: 0, r1: 1, c1: 1 }, cols: [0] } });
    assert.equal(s.filters.size, 0);
    s.progress({ sheet: 0, done: true, filter: { range: { r0: 6, c0: 3, r1: 0, c1: 0 }, cols: [1] } });
    assert.deepEqual(s.filters.get(0), { range: { r0: 0, c0: 0, r1: 6, c1: 3 }, cols: [1] });
    s.progress({ sheet: 1, done: true, filter: null });
    assert.equal(s.filters.get(1), null);
    assert.ok(s.filters.has(1) && s.filters.has(0));
  });
});

// ---- `#55923`: a cell picked and edited before its own text is read. The cell before's text never opens in its editor
// ("Gulf=SUM("), a cell that holds something never opens empty, and keys typed meanwhile are never lost.

describe("#55923: a cell edited before its text is read", () => {
  /** A1 (or `from`) read, then `to` picked and not read yet. */
  const picked = async (cells, to, opts) => {
    const ed = sheetBar(cells, { ms: 60_000, ...opts });
    ed.pick(0, 0);
    await ed.loaded();
    assert.equal(ed.d.text, cells["0:0"]);
    ed.pick(...to);
    assert.equal(ed.pending(), 1);
    return ed;
  };
  const GULF = { "0:0": "Gulf", "1:1": "West", "1:4": "=SUM(B2:D2)" };

  test("the pick itself takes the cell before's text away, the read still on its way", async () => {
    const ed = await picked(GULF, [6, 4]);
    assert.deepEqual(ed.drawn, { text: "", unsaved: false });
    assert.equal(ed.d.heldKnown, false);
    assert.equal(ed.d.dirty, false, "nothing typed: nothing for a flush or the next pick to write");
    await ed.flush();
    ed.pick(1, 1);
    assert.deepEqual(ed.writes, []);
    ed.dispose();
  });

  for (const [what, at, holds] of [["an empty cell", [6, 4], ""], ["a value", [1, 1], "West"], ["a formula", [1, 4], "=SUM(B2:D2)"]]) {
    test(`Enter on ${what}: the editor opens as the read lands, on the cell's own text`, async () => {
      const ed = await picked(GULF, at);
      ed.enter();
      assert.equal(ed.d.open, null, "never opened on a guess");
      await ed.loaded();
      assert.deepEqual(ed.d.open, { r: at[0], c: at[1] });
      assert.equal(ed.drawn.text, holds);
      assert.equal(ed.d.opened, holds);
      ed.typeIn(`${holds}+1`);
      ed.cancel();
      assert.deepEqual(ed.drawn, { text: holds, unsaved: false });
      assert.deepEqual(ed.writes, []);
      ed.dispose();
    });
  }

  test("Enter then =SUM( on an empty cell after \"Gulf\" writes =SUM(…), never Gulf=SUM(…)", async () => {
    const ed = await picked(GULF, [6, 4]);
    ed.enter();
    await ed.loaded();
    ed.typeIn(`${ed.d.text}=SUM(B5:D5)`);
    ed.commit();
    assert.deepEqual(ed.writes, [{ r: 6, c: 4, text: "=SUM(B5:D5)" }]);
    ed.dispose();
  });

  test("the same cell pressed again (a double-click) once read opens at once, with nothing cleared", async () => {
    const ed = await picked(GULF, [1, 1]);
    await ed.loaded();
    ed.pick(1, 1);
    assert.equal(ed.drawn.text, "West");
    ed.enter();
    assert.deepEqual(ed.d.open, { r: 1, c: 1 }, "in the press itself: a touch keyboard comes up only for that");
    await ed.loaded();
    assert.equal(ed.drawn.text, "West");
    ed.dispose();
  });

  test("the editor asked for never opens once superseded: another pick, Escape, another sheet, a key in the bar, Clear values, the focus gone", async () => {
    for (const [why, act] of [
      ["another pick", (ed) => ed.pick(6, 4)],
      ["the same cell picked again", (ed) => ed.pick(1, 1)],
      ["a note's jump", (ed) => ed.jump(6, 4)],
      ["Escape", (ed) => ed.gridEscape()],
      ["another sheet", (ed) => ed.sheet(1)],
      ["a key in the bar", (ed) => ed.type("x")],
      ["Clear values", (ed) => ed.clear()],
      ["the focus gone to another field", (ed) => ed.focusField()],
      ["the focus found in another field as the read lands", (ed) => ed.focusField({ quietly: true })],
    ]) {
      const ed = await picked(GULF, [1, 1]);
      ed.enter();
      act(ed);
      while (ed.pending()) await ed.loaded();
      assert.equal(ed.d.open, null, why);
      ed.redraw();
      while (ed.pending()) await ed.loaded();
      assert.equal(ed.d.open, null, `${why}, then a redraw`);
      ed.dispose();
    }
  });

  test("Enter superseded by a printable key: the key opens it at once, and the read never touches the words", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.enter();
    ed.key("N");
    assert.deepEqual(ed.d.open, { r: 1, c: 1 });
    ed.typeIn("North");
    await ed.loaded();
    assert.deepEqual(ed.drawn, { text: "North", unsaved: true });
    ed.dispose();
  });

  test("Enter as a redraw overtakes the pick's read: the redraw's read opens it", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.enter();
    ed.redraw();
    await ed.loaded();
    assert.equal(ed.d.open, null, "the pick's answer is dropped");
    await ed.loaded();
    assert.deepEqual(ed.d.open, { r: 1, c: 1 });
    assert.equal(ed.drawn.text, "West");
    ed.dispose();
  });

  test("a read that fails opens nothing and never passes for an empty cell; the next Enter asks again", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.enter();
    await ed.loaded(false);
    assert.equal(ed.d.open, null);
    assert.equal(ed.d.heldKnown, false);
    assert.equal(ed.pending(), 0);
    ed.enter();
    await ed.loaded();
    assert.equal(ed.drawn.text, "West");
    assert.deepEqual(ed.d.open, { r: 1, c: 1 });
    ed.dispose();
  });

  test("the sheet view-only by the time the read lands: the editor stays closed", async () => {
    let on = true;
    const ed = await picked(GULF, [1, 1], { typable: () => on });
    ed.enter();
    on = false;
    await ed.loaded();
    assert.equal(ed.d.open, null);
    assert.equal(ed.drawn.text, "West");
    ed.dispose();
  });

  test("a double-click on a cell that is not the active one (a stretch's far corner) opens it on its own text", async () => {
    const ed = await picked(GULF, [6, 4]);
    await ed.loaded();
    ed.enter(1, 1);
    await ed.loaded();
    assert.deepEqual(ed.d.open, { r: 1, c: 1 });
    assert.equal(ed.drawn.text, "West");
    ed.dispose();
  });

  test("a printable key, the read, then Escape: the cell's own text comes back, nothing written", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.key("N");
    await ed.loaded();
    assert.equal(ed.drawn.text, "N");
    ed.cancel();
    assert.deepEqual(ed.drawn, { text: "West", unsaved: false });
    assert.deepEqual(ed.writes, []);
    ed.dispose();
  });

  test("a printable key, then Escape before the read: closed, nothing written, and the read fills the bar", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.key("N");
    ed.cancel();
    assert.equal(ed.d.open, null);
    assert.deepEqual(ed.drawn, { text: "", unsaved: false });
    await ed.loaded();
    assert.deepEqual(ed.drawn, { text: "West", unsaved: false });
    assert.deepEqual(ed.writes, []);
    ed.dispose();
  });

  for (const [text, why] of [["North", "new words"], ["Gulf", "the cell before's very text"], ["", "nothing, the placeholder's own text"]]) {
    test(`committed before the read (${why}): written, and the late read never shows over it`, async () => {
      const cells = { ...GULF };
      const ed = await picked(cells, [1, 1]);
      ed.key("N");
      ed.typeIn(text);
      ed.commit();
      assert.deepEqual(ed.writes, [{ r: 1, c: 1, text }]);
      await ed.loaded();
      assert.equal(ed.drawn.text, text, "\"West\" is what it held before");
      assert.equal(ed.d.dirty, false, "written: nothing left to flush");
      await ed.flush();
      assert.equal(ed.writes.length, 1, "once");
      // The write lands and the sheet is drawn again: the unsaved mark goes with that read, as after any commit.
      cells["1:1"] = text;
      await ed.land();
      ed.redraw();
      await ed.loaded();
      assert.deepEqual(ed.drawn, { text, unsaved: false });
      assert.equal(ed.writes.length, 1);
      ed.dispose();
    });
  }

  test("committed before the read, then refused: the cell is read again, the words kept to be tried again", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.key("N");
    ed.commit();
    await ed.loaded();
    await ed.land(false);
    await ed.loaded();
    assert.equal(ed.d.held, "West");
    assert.deepEqual(ed.drawn, { text: "N", unsaved: true });
    ed.escape();
    assert.deepEqual(ed.drawn, { text: "West", unsaved: false });
    assert.equal(ed.writes.length, 1);
    ed.dispose();
  });

  test("committed before the read, then refused by its list rule: the bar shows what the cell holds", async () => {
    const ed = await picked(GULF, [1, 1], { rules: true });
    ed.key("N");
    ed.commit();
    await ed.loaded();
    await ed.ruled(true);
    await ed.loaded();
    assert.deepEqual(ed.drawn, { text: "West", unsaved: false });
    assert.deepEqual(ed.writes, []);
    ed.dispose();
  });

  for (const where of ["inline editor", "bar"]) {
    test(`the pause waits for the read (${where}): then it saves, and Escape writes back the cell's own text`, async () => {
      const ed = await picked(GULF, [1, 1], { ms: 5 });
      if (where === "bar") ed.type("No");
      else {
        ed.key("N");
        ed.typeIn("No");
      }
      await new Promise((r) => setTimeout(r, 30));
      assert.deepEqual(ed.writes, [], "nothing saved with nothing to put back");
      await ed.loaded();
      await new Promise((r) => setTimeout(r, 30));
      assert.deepEqual(ed.writes, [{ r: 1, c: 1, text: "No" }]);
      await ed.land();
      if (where === "bar") ed.escape();
      else ed.cancel();
      assert.deepEqual(ed.writes[1], { r: 1, c: 1, text: "West" });
      ed.dispose();
    });
  }

  test("the page hidden before the read: the words are saved as it lands", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.key("N");
    ed.typeIn("No");
    void ed.hidden();
    await R.settle();
    assert.deepEqual(ed.writes, []);
    await ed.loaded();
    assert.deepEqual(ed.writes, [{ r: 1, c: 1, text: "No" }]);
    ed.dispose();
  });

  test("Enter in the bar with nothing typed before the read writes nothing over the cell", async () => {
    const ed = await picked(GULF, [1, 1]);
    await ed.flush();
    assert.deepEqual(ed.writes, []);
    ed.dispose();
    const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
    assert.match(src, /const typed = cd\.dirty;[\s\S]{0,400}?return a && typed \? commitAt/);
  });

  test("words typed in the bar, then a note's jump or Compare's step: they go into their own cell", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.type("North");
    ed.jump(6, 4);
    assert.deepEqual(ed.writes, [{ r: 1, c: 1, text: "North" }]);
    assert.equal(ed.drawn.text, "");
    ed.dispose();
  });

  test("the model: another cell or sheet starts unknown; the same one keeps what is known; an open editor is never moved", () => {
    const d = new M.CellDraft();
    assert.equal(d.move("Budget", 1, 1), true);
    d.loaded("West", { r: 1, c: 1 });
    assert.equal(d.move("Budget", 1, 1), false);
    assert.equal(d.text, "West");
    assert.equal(d.move("Notes", 1, 1), true, "the same address on another sheet is another cell");
    assert.deepEqual([d.text, d.held, d.opened, d.heldKnown], ["", "", "", false]);
    d.start(1, 1, "x");
    assert.equal(d.move("Notes", 2, 2), false);
    // A read for another cell never lands in the open editor.
    d.loaded("other", { r: 2, c: 2 });
    assert.deepEqual([d.text, d.opened, d.heldKnown], ["x", "", false]);
    d.loaded("own", { r: 1, c: 1 });
    assert.deepEqual([d.text, d.opened, d.held, d.heldKnown], ["x", "own", "own", true]);
    // Known now: a later read changes nothing under it.
    d.loaded("later", { r: 1, c: 1 });
    assert.equal(d.opened, "own");
  });

  test("the editor: Enter waits only for an unread cell, a key never does, and every way out clears what waits", () => {
    const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
    assert.match(src, /if \(first === undefined && !cd\.heldKnown\) \{\s*opening = \{ r, c \};\s*if \(!reading\) void loadDraft\(r, c, true\);\s*return;\s*\}\s*opening = null;/);
    assert.match(src, /const wanted = opening;\s*opening = null;\s*if \(wanted\?\.r === r && wanted\.c === c && gridKeepsFocus\(\)\) startInline\(r, c\);/);
    assert.match(src, /return !el \|\| el === document\.body \|\| !!grid\?\.contains\(el\);/);
    assert.match(src, /if \(e\.relatedTarget instanceof Node && !e\.currentTarget\.contains\(e\.relatedTarget\)\) opening = null;/);
    assert.match(src, /if \(e\.key === "Escape" && opening\) \{\s*(?:\/\/[^\n]*\n\s*)*consume\(\);\s*opening = null;\s*return;\s*\}/);
    assert.match(src, /if \(!cd\.heldKnown\) \{\s*heldOff = cd\.dirty;\s*return null;\s*\}\s*if \(text\.startsWith\("="\) \|\| text === cd\.held\) return null;/);
    assert.match(src, /void loadDraft\(range\.r0, range\.c0\);/, "Compare's step reads its cell too");
  });

  // ---- Review 1 (`#56686`)

  test("P1: words typed on one sheet, then a jump to a note on another: they go into the sheet they were typed on", async () => {
    for (const type of [(ed) => ed.type("=B2*2"), (ed) => (ed.key("="), ed.typeIn("=B2*2"))]) {
      const ed = await picked({ ...GULF, "1!0:0": "Levant office" }, [2, 6]);
      await ed.loaded();
      type(ed);
      ed.jump(0, 0, 1);
      assert.deepEqual(ed.writes, [{ r: 2, c: 6, text: "=B2*2" }], "no `sheet`: the first one");
      await ed.loaded();
      assert.deepEqual(ed.drawn, { text: "Levant office", unsaved: false });
      ed.dispose();
    }
  });

  test("P1: a jump commits before it opens the other sheet, and only another note selected, or another change, jumps", () => {
    const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
    // The commit reads the sheet in view: before `loadSheet`, in both jumps, and never again once it has switched.
    const jumps = src.match(/void commitDraft\(\);\s*(?:\/\/[^\n]*\n\s*if \(!s\) \{\s*shiftFrom = null;\s*return void setSel\(null\);\s*\}\s*)?const go = \(\) => \{(?:(?!commitDraft|loadSheet)[\s\S])*?\n      \};(?:(?!commitDraft|loadSheet)[\s\S])*?void loadSheet\(s\.index\)\.then\(\(\) => untrack\(active\) === s\.index && [^\n]*? && go\(\)\)/g) ?? [];
    assert.equal(jumps.length, 2);
    // Compare's: before the mark goes for a sheet this side has not, and before more rows are asked for, on this sheet too.
    assert.match(jumps[1], /^void commitDraft\(\);[^\n]*\n[^\n]*\n\s*if \(!s\) \{[\s\S]*?if \(grow !== null\) setRowsMost\(grow\);[\s\S]*?if \(s\.index !== untrack\(active\) \|\| grow !== null\) void loadSheet\(/);
    // And as Compare steps onto a change with no cells: before the mark goes. Nowhere else.
    assert.match(src, /if \(!key\) \{\s*(?:\/\/[^\n]*\n\s*)*if \(was && untrack\(\(\) => props\.placement\) === "compare"\) \{\s*void commitDraft\(\);\s*shiftFrom = null;\s*setSel\(null\);\s*\}\s*return;\s*\}/);
    assert.equal((src.match(/void commitDraft\(\)/g) ?? []).length, 3);
    // Nothing in either effect picks, loads or grows the sheet ahead of its commit.
    for (const [from, to] of [["const jump = (wentTo = { id, place });", jumps[0]], ["const target = JSON.parse(key)", jumps[1]]]) {
      const at = src.indexOf(from);
      assert.ok(at > 0 && src.indexOf(to) > at, from);
      assert.doesNotMatch(src.slice(at, src.indexOf(to)), /setSel\(|loadSheet\(|setRowsMost\(|shiftFrom = /, from);
    }
    // Effects never compare: the note is told by its id, Compare's change by a memo of its words.
    assert.match(src, /if \(wentTo\?\.id === id\) return;/);
    // A draft named by the hub is the same jump: renamed in place, so one still waiting on its sheet goes on.
    assert.match(src, /if \(was && isOptimisticNote\(was\.id\) && was\.place === place && !untrack\(\(\) => props\.notes\)\.some\(\(n\) => n\.id === was\.id\)\) \{\s*(?:\/\/[^\n]*\n\s*)*was\.id = id;\s*return;\s*\}\s*const jump = \(wentTo = \{ id, place \}\);/);
    // Review 2 (`#57262`): `loadSheet` answers false when the sheet's own progress read overtook it, the sheet in view all
    // the same: that never decides the jump. A late load gives way to another note, a cell picked there, another change.
    assert.doesNotMatch(src, /loadSheet\([^)]*\)\.then\(\(ok\)/);
    assert.match(src, /\.then\(\(\) => untrack\(active\) === s\.index && wentTo === jump && !untrack\(sel\) && go\(\)\)/);
    assert.match(src, /\.then\(\(\) => untrack\(active\) === s\.index && untrack\(compareKey\) === key && go\(\)\)/);
    assert.match(src, /const compareKey = createMemo\(\(\) => \{[\s\S]{0,200}?selectorKey\(target\)[\s\S]{0,40}?\}\);\s*createEffect\(\s*compareKey,/);
  });

  test("Review 2b (`#57779`): both jumps scroll through one helper, once, when the row is drawn; whatever comes next forgets it", () => {
    const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
    // The note's and Compare's, and neither scrolls by itself.
    assert.match(src, /void loadDraft\(at\.r, at\.c\);\s*scrollJumpTo\(at\.r, at\.c\);/);
    assert.match(src, /void loadDraft\(range\.r0, range\.c0\);\s*scrollJumpTo\(range\.r0, range\.c0\);/);
    assert.doesNotMatch(src, /scrollToCell\((?:at\.r|range\.r0)/);
    // Every place that sets rows says so, with the sheet they are of.
    assert.equal((src.match(/\bsetRows\(/g) ?? []).length, 4);
    // An edit's rows drawn alone, and the rows read again once edits rest.
    assert.equal((src.match(/setRows\((?:got\.rows|next) as EngineRow\[\]\);\s*rowsDrawn\(index\);/g) ?? []).length, 2);
    assert.equal((src.match(/setRows\(block\.rows as unknown as EngineRow\[\]\);\s*rowsDrawn\(index\);/g) ?? []).length, 2);
    // Drawn, of its own sheet and still the active cell: forgotten first, then scrolled to.
    assert.match(src, /if \(untrack\(active\) !== due\.sheet \|\| a\?\.r !== due\.r \|\| a\.c !== due\.c\) return dropJumpScroll\(\);\s*const el = rowsOf === due\.sheet \? cellEl\(due\.r, due\.c\) : null;\s*if \(!el\) return;\s*dropJumpScroll\(\);\s*revealNow\(el, "nearest"\);/);
    // Another pick, another sheet (never the same one read again, which may bring the row), another jump, a hand in the
    // grid, and the editor's end.
    assert.match(src, /async function pick\([\s\S]{0,600}?dropJumpScroll\(\);\s*if \(cd\.open\) void commitInline\(\);/);
    assert.match(src, /if \(index !== untrack\(active\)\) \{(?:(?!\n    \})[\s\S])*?dropJumpScroll\(\);/);
    assert.match(src, /function scrollJumpTo\(r: number, c: number\) \{\s*dropJumpScroll\(\);/);
    assert.match(src, /GRID_HANDLED = \["wheel", "touchmove", "pointerdown", "keydown"\]/);
    assert.match(src, /if \(e\.target instanceof Node && grid\?\.parentElement\?\.contains\(e\.target\)\) dropJumpScroll\(\);/);
    assert.match(src, /onCleanup\(dropJumpScroll\);/);
  });

  test("P2: the focus on nothing (a redraw took the cell) still opens the editor asked for", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.enter();
    ed.focusNothing();
    await ed.loaded();
    assert.deepEqual(ed.d.open, { r: 1, c: 1 });
    ed.dispose();
  });

  test("M1: Enter, then Backspace before the read: the cell is never wiped, and its editor opens on its own text", async () => {
    const ed = await picked(GULF, [1, 1]);
    ed.enter();
    ed.erase();
    assert.deepEqual(ed.writes, []);
    await ed.loaded();
    assert.deepEqual(ed.d.open, { r: 1, c: 1 });
    assert.equal(ed.drawn.text, "West");
    ed.dispose();
    // With no editor asked for, it clears the cell as ever, read or not.
    const plain = await picked(GULF, [1, 1]);
    plain.erase();
    assert.deepEqual(plain.writes, [{ r: 1, c: 1, text: "" }]);
    plain.dispose();
    const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
    assert.match(src, /if \(!opening\) clearValues\(\);/);
    assert.match(src, /function clearValues\(\) \{\s*const s = sel\(\);\s*if \(!s \|\| !typable\(\)\) return;\s*opening = null;/, "a range's too");
  });

  test("M2: a key on a cell whose read failed asks again: Escape has its text to put back, and the pause saves", async () => {
    const ed = await picked(GULF, [1, 1], { ms: 5 });
    await ed.loaded(false);
    ed.key("N");
    assert.equal(ed.pending(), 1, "asked again");
    // Fails again: the next key asks once more.
    await ed.loaded(false);
    ed.typeIn("No");
    await new Promise((r) => setTimeout(r, 30));
    assert.deepEqual(ed.writes, []);
    await ed.loaded();
    await new Promise((r) => setTimeout(r, 30));
    assert.deepEqual(ed.writes, [{ r: 1, c: 1, text: "No" }]);
    await ed.land();
    ed.cancel();
    assert.deepEqual(ed.writes[1], { r: 1, c: 1, text: "West" });
    ed.dispose();
  });

  for (const where of ["inline editor", "bar"]) {
    test(`M3: typed and emptied over a cell not read yet (${where}): unsaved, and saved once it is read`, async () => {
      const ed = await picked(GULF, [1, 1], { ms: 5 });
      if (where === "bar") {
        ed.type("x");
        ed.type("");
      } else {
        ed.key("x");
        ed.typeIn("");
      }
      assert.deepEqual(ed.drawn, { text: "", unsaved: true });
      await new Promise((r) => setTimeout(r, 30));
      assert.deepEqual(ed.writes, []);
      await ed.loaded();
      await new Promise((r) => setTimeout(r, 30));
      assert.deepEqual(ed.writes, [{ r: 1, c: 1, text: "" }]);
      ed.dispose();
    });
  }

  test("M4: the page hidden with nothing typed never waits for a read", async () => {
    const ed = await picked(GULF, [1, 1]);
    let done = false;
    void ed.hidden().then(() => (done = true));
    await R.settle();
    assert.equal(done, true);
    assert.equal(ed.pending(), 1);
    ed.dispose();
    const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
    assert.match(src, /while \(cd\.dirty && !cd\.heldKnown && reading\) await reading;\s*await draftStage\.now\(\);/);
    // `deliverables-uux-wiring` pins the line after it.
    assert.match(src, /if \(cd\.dirty && cd\.text === cd\.held\) return void props\.api\.draft\?\.\(true\);\s*props\.api\.draft\?\.\(cd\.text !== cd\.held\);/);
  });

  test("M5: a cell picked while the tools were away never waits on the cell before's read: Enter asks for its own", async () => {
    let on = true;
    const ed = await picked(GULF, [6, 4], { tooled: () => on });
    on = false;
    ed.pick(1, 1);
    on = true;
    ed.enter();
    assert.equal(ed.pending(), 2, "its own read, beside E7's");
    await ed.loaded();
    assert.equal(ed.d.open, null, "E7's answer is dropped");
    await ed.loaded();
    assert.deepEqual(ed.d.open, { r: 1, c: 1 });
    assert.equal(ed.drawn.text, "West");
    ed.dispose();
  });
});

// ------------------------------------------------------------------------------- an edit drawn alone (`sheetDelta.ts`)
//
// The engines themselves, in Node: `crates/office` writing the file, IronCalc its results, and the drawing engine twice:
// one held open and typed into (`patchSheet`), one opened afresh on the file each time, as every edit was drawn before.

const OFFICE_DIR = resolve(HERE, "../src/deliverables/office");
const [D, B, S, J, E, SM, OPS] = await loadMany([
  "deliverables/office/sheetDelta",
  "deliverables/office/ironcalcBridge",
  "deliverables/office/editSession",
  "deliverables/office/opJournal",
  "deliverables/office/engineClient",
  "deliverables/office/sheetModel",
  "deliverables/office/officeOps",
]);
const wasm = await import(pathToFileURL(resolve(OFFICE_DIR, "wasm/pill_office_wasm.js")).href);
wasm.initSync({ module: readFileSync(resolve(OFFICE_DIR, "wasm/pill_office_wasm_bg.wasm")) });
const icDir = dirname(createRequire(import.meta.url).resolve("@ironcalc/wasm-xlsx/package.json"));
const ironcalc = await import(pathToFileURL(resolve(icDir, "wasm.js")).href);
ironcalc.initSync({ module: readFileSync(resolve(icDir, "wasm_bg.wasm")) });
const { Engine } = await import("@p10node/office-engine/core");

const sheetOf = (name) => ({ name });
const typed = (cell, input, sheet = "Sheet1") => OPS.cellInputOps(sheet, cell, input);
const applyOps = (bytes, ops) => wasm.apply_operations(bytes, JSON.stringify(ops));
const officeEngine = {
  inspectDocument: async (bytes) => wasm.inspect_document(bytes),
  applyOperationsDetailed: async (bytes, batch) => ({ bytes: wasm.apply_operations(bytes, JSON.stringify(batch)) }),
};
const calcClient = () => {
  const core = new B.CalcCore((b) => ironcalc.Model.fromXlsx(b, "Workbook", "en", "UTC", "en"));
  return { recalc: async (req) => core.recalc(req), commit: (...a) => core.commit(...a), dispose: () => core.dispose() };
};
/** The engine itself as its worker answers; `sent`: every method that reached it, `say`: how an answer is handed over. */
function workerOver(sent = [], say = (tell) => tell()) {
  const worker = { onmessage: null, onerror: null, terminate() {} };
  const tell = (data) => say(() => worker.onmessage?.({ data }), data);
  const engine = new Engine((event, data) => queueMicrotask(() => tell({ event, data })));
  worker.postMessage = ({ id, method, args }) => {
    sent.push(method);
    engine.call(method, args).then(
      (result) => tell({ id, ok: true, result: structuredClone(result) }),
      (e) => tell({ id, ok: false, error: e.message }),
    );
  };
  return worker;
}
/** The engine's client over it. */
const engineOver = (sent = []) => new E.OfficeEngineClient(() => workerOver(sent));
/** A workbook opened, a sheet of it read and calculated: its rows, and the formats of its styles. */
async function openedIn(cl, bytes, index = 0, to = 199) {
  const done = new Promise((r) => {
    const off = cl.on("xlsx:progress", (p) => p.sheet === index && p.done && (off(), r()));
  });
  const info = await cl.open(bytes.slice().buffer, { name: "a.xlsx" });
  await cl.call("xlsx.load", index);
  await done;
  await cl.call("xlsx.stats", index, { r0: 0, c0: 0, r1: 0, c1: 0 });
  return { rows: (await cl.call("xlsx.block", index, 0, to)).rows, formats: info.xlsx.formats };
}
async function sessionOn(bytes) {
  const { session } = await S.OfficeEditSession.open(bytes, officeEngine, new J.OpJournal({ deliverableId: "", baseRevisionId: null, baseSha256: null }, null));
  session.setPostApply(new B.IronCalcBridge(officeEngine, calcClient).postApply);
  return session;
}
/** The grid as `drawDelta` keeps it: an edit typed into the engine where it can be, else the file opened again. */
async function gridOn(session) {
  const sent = [];
  const cl = engineOver(sent);
  const g = { cl, sent, at: null, rows: [], formats: [], alone: 0, whole: 0, refused: [] };
  g.draw = async (view) => {
    const d = view.delta;
    const inputs = d && d.from === g.at && d.sheet === "Sheet1" ? D.deltaInputs(d, g.rows, g.formats, 199) : null;
    const got = inputs && (await D.patchSheet(cl, 0, d, inputs, () => g.rows, g.formats, 199));
    g.at = view.inspection.base_hash;
    if (got) {
      g.alone++;
      g.rows = got.rows;
      return true;
    }
    g.whole++;
    // Typed in and found otherwise than the file has it (never sent at all: no delta, or no input).
    if (inputs) g.refused.push(d);
    Object.assign(g, await openedIn(cl, view.bytes));
    return false;
  };
  await g.draw(session.view);
  return g;
}
/** What is drawn, and what the engine answers of it, is what the file opened afresh gives. */
async function sameAsOpened(g, view, said) {
  const cl = engineOver();
  const fresh = await openedIn(cl, view.bytes);
  assert.deepEqual(g.rows, fresh.rows, `${said}: the rows drawn`);
  const all = { r0: 0, c0: 0, r1: 60, c1: 12 };
  assert.deepEqual(await g.cl.call("xlsx.stats", 0, all), await cl.call("xlsx.stats", 0, all), `${said}: the figures`);
  for (const row of fresh.rows) for (const c of row.cells) assert.deepEqual(await g.cl.call("xlsx.cell", 0, row.r, c[0]), await cl.call("xlsx.cell", 0, row.r, c[0]), `${said}: the cell ${row.r}:${c[0]}`);
  cl.destroy();
}
/** A budget with a currency, a percentage, a date, an accounting and a text column, totals and a second sheet. */
function books() {
  let b = wasm.create_blank("xlsx");
  const ops = [typed("A1", "Item"), typed("B1", "Q1"), typed("C1", "Q2"), typed("D1", "Total"), typed("E1", "Share")].flat();
  for (let r = 2; r <= 9; r++) ops.push(...typed(`A${r}`, `Line ${r}`), ...typed(`B${r}`, String(r * 100)), ...typed(`C${r}`, String(r * 10.5)), ...typed(`D${r}`, `=B${r}+C${r}`), ...typed(`E${r}`, `=D${r}/D10`));
  ops.push(...typed("B10", "=SUM(B2:B9)"), ...typed("C10", "=SUM(C2:C9)"), ...typed("D10", "=SUM(D2:D9)"), ...typed("G2", "0.25"), ...typed("H2", "45000"), ...typed("I2", "12"), ...typed("J2", "12"));
  b = applyOps(b, ops);
  b = applyOps(b, [
    { op: "xlsx_set_number_format", sheet: sheetOf("Sheet1"), range: "D2:D10", format_code: "\"$\"#,##0.00" },
    { op: "xlsx_set_number_format", sheet: sheetOf("Sheet1"), range: "E2:E9", format_code: "0.0%" },
    { op: "xlsx_set_number_format", sheet: sheetOf("Sheet1"), range: "G2:G4", format_code: "0%" },
    { op: "xlsx_set_number_format", sheet: sheetOf("Sheet1"), range: "H2:H4", format_code: "yyyy-mm-dd" },
    { op: "xlsx_set_number_format", sheet: sheetOf("Sheet1"), range: "I2:I4", format_code: "_(* #,##0.00_);_(* \\(#,##0.00\\);_(* \"-\"??_);_(@_)" },
    { op: "xlsx_set_number_format", sheet: sheetOf("Sheet1"), range: "J2:J4", format_code: "@" },
    { op: "xlsx_set_cell_style", sheet: sheetOf("Sheet1"), range: "A1:E1", style: { bold: true } },
    { op: "xlsx_add_sheet", name: "Other" },
  ]);
  return b;
}

test("an edit drawn alone draws what the file opened again would: values, text, formulas and what they feed, clears", async () => {
  const session = await sessionOn(books());
  const g = await gridOn(session);
  const edit = async (cell, input, alone) => {
    assert.equal((await session.stage({ label: "Edit", ops: typed(cell, input) })).ok, true, `${cell} ${input}`);
    const did = await g.draw(session.view);
    if (alone !== undefined) assert.equal(did, alone, `${cell} "${input}" ${alone ? "drawn alone" : "opened again"}`);
    await sameAsOpened(g, session.view, `${cell} "${input}"`);
  };
  // The first settles the file's results (the engine opened it before it asked to be calculated, or as it was).
  await edit("B2", "250");
  await edit("B3", "1234.5", true);
  await edit("A4", "Travel", true);
  await edit("A5", "Line 5 (revised)", true);
  await edit("C6", "", true);
  await edit("F2", "Note", true);
  await edit("F3", "=B3*2", true);
  await edit("F4", "=ROUND(SUM(B2:B9)/3,2)", true);
  await edit("F3", "7", true);
  await edit("G2", "0.5", true);
  await edit("H2", "45100", true);
  await edit("I2", "1500", true);
  await edit("I3", "none", true);
  await edit("J2", "'007", true);
  await edit("B4", "true", true);
  // Results no cell shows in full, one typed where a format was waiting for it, TRUE and FALSE.
  await edit("F10", "=B3/7", true);
  await edit("F11", "=B3/90000000", true);
  await edit("F12", "=B3*1000000000", true);
  await edit("G4", "=C3/B3", true);
  await edit("F13", "=B3>C3", true);
  // Below zero the minus sign takes a digit's place: held by how it shows once B3 changes.
  await edit("F14", "=B3/-7", true);
  await edit("B3", "8.25", true);
  // Read otherwise by the engine than the file holds it, or not told by its cells: opened again, the same all the same.
  await edit("G2", "50", false);
  await edit("J3", "12", false);
  await edit("F5", "2026-01-15", false);
  await edit("F6", "1,234", false);
  await edit("F7", "50%", false);
  await edit("F8", "+A1", false);
  await edit("F9", "=B2:B4", false);
  await edit("F9", "=Other!A1", false);
  await edit("I4", "''note", false);
  await edit("B5", "77", true);
  assert.ok(g.alone >= 14, `${g.alone} drawn alone, ${g.whole} opened`);
});

test("an edit drawn alone opens nothing, reads only the rows it changed, and keeps every other row the object it was", async () => {
  const session = await sessionOn(books());
  const g = await gridOn(session);
  for (const [cell, input] of [["B2", "1"], ["B3", "2"]]) {
    await session.stage({ label: "Edit", ops: typed(cell, input) });
    await g.draw(session.view);
  }
  const was = g.rows;
  const index = SM.cellIndex(was);
  g.sent.length = 0;
  await session.stage({ label: "Edit", ops: typed("A7", "Rent") });
  assert.equal(await g.draw(session.view), true);
  assert.deepEqual(g.sent, ["xlsx.set", "xlsx.block"]);
  assert.deepEqual(g.rows.filter((x, i) => x !== was[i]).map((x) => x.r), [6]);
  const now = SM.cellIndex(g.rows);
  for (const [r, m] of index) assert.equal(now.get(r) === m, r !== 6, `row ${r}'s cells`);
});

test("Undo and Redo after edits drawn alone open the file again, and the next edit is drawn alone once more", async () => {
  const session = await sessionOn(books());
  const g = await gridOn(session);
  for (const [cell, input] of [["B2", "1"], ["B3", "2"], ["B4", "3"]]) {
    await session.stage({ label: "Edit", ops: typed(cell, input) });
    await g.draw(session.view);
  }
  for (const way of ["undo", "undo", "redo"]) {
    await session[way]();
    assert.equal(session.view.delta, undefined, `${way}: nothing said of cells alone`);
    assert.equal(await g.draw(session.view), false);
    await sameAsOpened(g, session.view, way);
  }
  await session.stage({ label: "Edit", ops: typed("B5", "9") });
  assert.equal(await g.draw(session.view), true);
  await sameAsOpened(g, session.view, "after Redo");
  await session.discard();
  assert.equal(session.view.delta, undefined);
});

test("Replace all and a sort (many cells, one step) are drawn alone when all are plain; a format, rows or a sheet never", async () => {
  const session = await sessionOn(books());
  const g = await gridOn(session);
  await session.stage({ label: "Edit", ops: typed("B2", "1") });
  await g.draw(session.view);
  await session.stage({ label: "Replace all", ops: [2, 3, 4, 5, 8].flatMap((r) => typed(`A${r}`, `Cost ${r}`)) });
  assert.equal(await g.draw(session.view), true);
  await sameAsOpened(g, session.view, "Replace all");
  await session.stage({ label: "Sort", ops: [2, 3, 4, 5].flatMap((r) => [...typed(`B${r}`, String(900 - r)), ...typed(`C${r}`, String(r))]) });
  assert.equal(await g.draw(session.view), true);
  await sameAsOpened(g, session.view, "Sort");
  for (const [said, ops] of [
    ["a format", [{ op: "xlsx_set_number_format", sheet: sheetOf("Sheet1"), range: "B2", format_code: "0.00" }]],
    ["a look and a value", [...typed("B3", "4"), { op: "xlsx_set_cell_style", sheet: sheetOf("Sheet1"), range: "B3", style: { bold: true } }]],
    ["rows", [{ op: "xlsx_insert_rows", sheet: sheetOf("Sheet1"), row: 3, count: 1 }]],
    ["two sheets", [...typed("A2", "x"), ...typed("A1", "y", "Other")]],
    ["a new sheet", [{ op: "xlsx_add_sheet", name: "Third" }]],
  ]) {
    assert.equal((await session.stage({ label: said, ops })).ok, true, said);
    assert.equal(session.view.delta, undefined, said);
    assert.equal(await g.draw(session.view), false, said);
    await sameAsOpened(g, session.view, said);
  }
});

test("edits made one on another before any is drawn are each typed in, in order", async () => {
  const session = await sessionOn(books());
  const g = await gridOn(session);
  await session.stage({ label: "Edit", ops: typed("B2", "1") });
  await g.draw(session.view);
  const views = [];
  for (const [cell, input] of [["B2", "10"], ["B2", "20"], ["B3", "=B2*2"], ["B2", "30"], ["A2", "last"]]) {
    await session.stage({ label: "Edit", ops: typed(cell, input) });
    views.push(session.view);
  }
  // All asked at once: each patch reads the rows as they are when it lands, never as they were when it was asked.
  const got = views.map((v) => D.patchSheet(g.cl, 0, v.delta, D.deltaInputs(v.delta, g.rows, g.formats, 199), () => g.rows, g.formats, 199).then((x) => ((g.rows = x?.rows ?? g.rows), !!x)));
  assert.deepEqual(await Promise.all(got), [true, true, true, true, true]);
  await sameAsOpened(g, session.view, "five edits in flight");
});

test("a circular formula: opened again while it is there, drawn alone once it is gone", async () => {
  const session = await sessionOn(books());
  const g = await gridOn(session);
  const edit = async (cell, input) => {
    await session.stage({ label: "Edit", ops: typed(cell, input) });
    const alone = await g.draw(session.view);
    await sameAsOpened(g, session.view, `${cell} "${input}"`);
    return alone;
  };
  await edit("B2", "1");
  assert.equal(await edit("F2", "=SUM(F1:F3)"), false);
  assert.equal(await edit("A2", "Rent"), false);
  await edit("F2", "3");
  assert.equal(await edit("A2", "Travel"), true);
});

test("a run of random edits: the grid is the file's at every step", async () => {
  let seed = 20261231;
  const rnd = (n) => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) >> 8) % n;
  const session = await sessionOn(books());
  const g = await gridOn(session);
  // The first edit writes results the file was made without: the engine had them already.
  await session.stage({ label: "Edit", ops: typed("B2", "1") });
  await g.draw(session.view);
  g.refused.length = 0;
  let opened = 0;
  const inputs = [() => String(rnd(5000)), () => String(rnd(1000) / 100), () => `Word ${rnd(50)}`, () => "", () => `=B${2 + rnd(8)}+${rnd(9)}`, () => `=SUM(B${2 + rnd(3)}:C${6 + rnd(3)})`, () => `=IF(B${2 + rnd(8)}>300,"high","low")`, () => String(-rnd(300)), () => "TRUE", () => "x\ny", () => "3/4/2026"];
  for (let i = 0; i < 80; i++) {
    const cell = `${"ABCFGHIJ"[rnd(8)]}${2 + rnd(12)}`;
    const input = inputs[rnd(inputs.length)]();
    const r = await session.stage({ label: "Edit", ops: typed(cell, input) });
    if (!r.ok) continue;
    // Opened again only for what is never sent: a circular formula in the workbook, a text read as a date or of two lines,
    // a number in a percentage or text cell.
    if (!(await g.draw(session.view)) && session.view.calc?.whole !== false) {
      opened++;
      assert.ok(/[\n/]/.test(input) || /^[GJ]/.test(cell), `step ${i}: ${cell} "${input}" opened again`);
    }
    await sameAsOpened(g, session.view, `step ${i}: ${cell} "${input}"`);
  }
  assert.deepEqual(g.refused, [], "nothing typed in was found otherwise than the file has it");
  assert.ok(g.alone >= 30 && opened > 0, `${g.alone} drawn alone, ${opened} opened for what was typed`);
});

test("what is read otherwise typed than kept, and formulas that may fill cells, are never typed into the engine", () => {
  const text = (value) => ({ r: 0, c: 0, value: { type: "text", value } });
  const num = (value) => ({ r: 0, c: 0, value: { type: "number", value } });
  for (const v of ["1,234", "$50", "50 ₫", "12%", "2024-01-15", "15/01/2024 10:30", "2024-01-15T10:00", "1e5", "+A1", "-A1", "@SUM(A1)", "=1", "#N/A", "TRUE", " false ", "a\nb", "", "  ", "'quoted", "'"]) assert.equal(D.engineInput(text(v), ""), null, JSON.stringify(v));
  for (const v of ["Rent", "Line 5", "5 apples", "Q1 2026", "a = b", "it's"]) assert.equal(D.engineInput(text(v), ""), v);
  assert.equal(D.engineInput(text("007"), "@"), "007");
  // An apostrophe in front, in any format: text's own, or one that words it its own way.
  for (const format of ["@", "_(@_)", "_(* #,##0.00_);_(* \\(#,##0.00\\);_(* \"-\"??_);_(@_)"]) {
    assert.equal(D.engineInput(text("'note"), format), null, format);
    assert.equal(D.engineInput(text("note"), format), "note", format);
  }
  assert.equal(D.engineInput(num(50), "0%"), null);
  assert.equal(D.engineInput(num(0.5), "0%"), "0.5");
  assert.equal(D.engineInput(num(5), "@"), null);
  assert.equal(D.engineInput(num(12345678901234567000), ""), null);
  assert.equal(D.engineInput({ r: 0, c: 0, formula: "A1" }, "@"), null);
  for (const f of ["A1", "$B$2*-3", "SUM(A1:A3,C1:C3)", "IF(A1>=2,\"a:b\",LOWER(B1))&\"x\"", "(A1+B1)/2%", "sum(a1:a3)", "ROUND(SUM(A1:B2)/3,2)"]) assert.equal(D.plainFormula(f), true, f);
  for (const f of ["A1:A3", "A1:A3*2", "SUM(A1:A3*2)", "SUM((A1:A3))", "ROUND(A1:A3,2)", "Rate*2", "Other!A1", "'My sheet'!A1", "{1,2}", "Sales[Q1]", "A1#", "SUM(A1:A3", "A1 A2", "1+", "NOW()", "SEQUENCE(3)", "SUMIF(A1:A3,B1:B3)", "SUM(A:A)", "LOG10(5)", "A1,B1", ""]) assert.equal(D.plainFormula(f), false, f);
});

test("a result kept back, one on another sheet and a workbook just asked to calculate say nothing of cells alone", async () => {
  const wb = (flag, formulas = 1) => ({ base_hash: "h", kind: "xlsx", capabilities: { features: [] }, workbook: { sheets: [], full_calc_on_load: flag, total_formula_count: formulas } });
  const view = (flag, calc, formulas) => ({ bytes: new Uint8Array(), inspection: wb(flag, formulas), calc });
  const ops = typed("A1", "5");
  const ok = { entries: [{ sheet: "Sheet1", cell: "B1", value: { type: "number", value: 5 } }], whole: true };
  assert.deepEqual(D.deltaOf(view(true), view(true, ok), ops)?.results, [{ r: 0, c: 1, value: { type: "number", value: 5 } }]);
  assert.equal(D.deltaOf(view(true), view(true, { ...ok, whole: false }), ops), null, "kept back");
  assert.equal(D.deltaOf(view(true), view(true), ops), null, "no results known");
  assert.equal(D.deltaOf(view(false), view(true, ok), ops), null, "just asked to calculate");
  assert.equal(D.deltaOf(view(true), view(true, { entries: [{ ...ok.entries[0], sheet: "Other" }], whole: true }), ops), null, "another sheet's");
  assert.equal(D.deltaOf(view(true), view(true, { entries: [{ ...ok.entries[0], value: { type: "error", value: "#SPILL!" } }], whole: true }), ops), null, "a spill");
  assert.ok(D.deltaOf(view(false, undefined, 0), view(false, undefined, 0), ops), "no formula at all");
  const arrays = { ...view(true, ok), inspection: { ...wb(true), capabilities: { features: [{ feature: "array_formulas" }] } } };
  assert.equal(D.deltaOf(arrays, arrays, ops), null, "array formulas");
  // The bridge says so itself: an Excel-only formula keeps the file's result.
  let b = applyOps(wasm.create_blank("xlsx"), [...typed("A1", "1"), { op: "xlsx_set_cell_formula", sheet: sheetOf("Sheet1"), cell: "B1", formula: "_xlfn.FOOBAR(A1)", cached_value: { type: "number", value: 7 } }]);
  const session = await sessionOn(b);
  await session.stage({ label: "Edit", ops: typed("A1", "2") });
  await session.stage({ label: "Edit", ops: typed("A1", "3") });
  assert.equal(session.view.calc?.whole, false);
  assert.equal(session.view.delta, undefined);
});

test("a read asked while an edit is typed into the engine waits for it, in the order asked; a failed edit lets them go", async () => {
  const sent = [];
  const worker = { onmessage: null, onerror: null, terminate() {}, postMessage: (m) => sent.push(m) };
  const cl = new E.OfficeEngineClient(() => worker);
  const answer = (method, ok = true) => {
    const m = sent.find((x) => x.method === method && !x.done);
    m.done = true;
    worker.onmessage({ data: { id: m.id, ok, result: {}, error: "no" } });
    return new Promise((r) => setTimeout(r));
  };
  const said = () => sent.map((m) => m.method).join(" ");
  const ask = (...a) => void cl.call(...a).catch(() => undefined);
  ask("xlsx.cell", 0, 0, 0);
  const first = cl.call("xlsx.set", 0, []);
  ask("xlsx.cell", 0, 0, 0);
  const second = cl.call("xlsx.set", 0, []);
  ask("xlsx.stats", 0, {});
  void cl.open(new ArrayBuffer(1)).catch(() => undefined);
  assert.equal(said(), "xlsx.cell xlsx.set");
  await answer("xlsx.set");
  await first;
  assert.equal(said(), "xlsx.cell xlsx.set xlsx.cell xlsx.set");
  const failed = assert.rejects(second);
  await answer("xlsx.set", false);
  await failed;
  assert.equal(said(), "xlsx.cell xlsx.set xlsx.cell xlsx.set xlsx.stats open");
  ask("xlsx.find", 0, "x");
  assert.equal(sent.at(-1).method, "xlsx.find", "nothing under way: sent at once");
  cl.destroy();
});

test("the engine refusing an edit, or holding something else than the file, gives nothing to draw", async () => {
  const rows = [{ r: 0, cells: [[0, "1", 0, 1], [1, "2", 0, 1]] }];
  const delta = { from: "h", sheet: "Sheet1", cells: [{ r: 0, c: 0, value: { type: "number", value: 5 } }], results: [{ r: 0, c: 1, value: { type: "number", value: 6 } }] };
  const run = (set, block) => D.patchSheet({ call: async (m) => (m === "xlsx.set" ? set() : { rows: block, complete: true }) }, 0, delta, [{ r: 0, c: 0, input: "5" }], () => rows, ["General"], 199);
  const good = [{ r: 0, cells: [[0, "5", 0, 1], [1, "6", 0, 1]] }];
  assert.deepEqual((await run(() => ({}), good))?.rows, good);
  assert.equal(await run(() => Promise.reject(new Error("protected")), good), null, "refused");
  assert.equal(await run(() => ({ styles: [{}] }), good), null, "a format of its own");
  assert.equal(await run(() => ({}), [{ r: 0, cells: [[0, "5", 0, 0], [1, "6", 0, 1]] }]), null, "held as text");
  assert.equal(await run(() => ({}), [{ r: 0, cells: [[0, "5", 3, 1], [1, "6", 0, 1]] }]), null, "another look");
  assert.equal(await run(() => ({}), [{ r: 0, cells: [[0, "5", 0, 1], [1, "2", 0, 1]] }]), null, "a result it did not calculate");
  // In a format, by its own value: one rounded to what it said before is drawn, one the engine holds otherwise never.
  const share = [{ r: 0, cells: [[0, "1", 0, 1], [1, "20%", 1, 1]] }];
  const now = [{ r: 0, cells: [[0, "5", 0, 1], [1, "20%", 1, 1]] }];
  const d = { ...delta, results: [{ r: 0, c: 1, value: { type: "number", value: 0.2011 } }] };
  const held = (value) => D.patchSheet({ call: async (m) => (m === "xlsx.set" ? {} : m === "xlsx.cell" ? { value } : { rows: now, complete: true }) }, 0, d, [{ r: 0, c: 0, input: "5" }], () => share, ["General", "0%"], 199);
  assert.deepEqual((await held("0.2011"))?.rows, now);
  assert.equal(await held("0.1999"), null);
  assert.equal(await held(""), null);
});

/**
 * `patchSheet` over an engine that answers a row `now` (`[text, style, kind]` a cell) where `was` was drawn, and `held` of
 * the cells asked for: whether the edit is drawn. Styles: 0 no format, 1 a percentage.
 */
async function drawnAlone({ cells = [], results = [], was, now, held = {} }) {
  const row = (cs) => [{ r: 0, cells: cs.flatMap((c, i) => (c ? [[i, ...c]] : [])) }];
  const delta = { from: "h", sheet: "Sheet1", cells, results };
  const formats = ["General", "0%"];
  const inputs = cells.map((c) => ({ r: c.r, c: c.c, input: D.engineInput(c, "") }));
  const engine = { call: async (m, _sheet, _r, c) => (m === "xlsx.set" ? {} : m === "xlsx.cell" ? { value: held[c] ?? "" } : { rows: row(now), complete: true }) };
  return (await D.patchSheet(engine, 0, delta, inputs, () => row(was), formats, 199)) !== null;
}

test("TRUE and FALSE are held against what the engine draws: an error and the other one are of the same kind", async () => {
  for (const value of [true, false]) {
    const cell = { r: 0, c: 0, value: { type: "bool", value } };
    const [right, other] = value ? ["TRUE", "FALSE"] : ["FALSE", "TRUE"];
    for (const [text, drawn] of [[right, true], [other, false], ["#N/A", false], ["#VALUE!", false]]) {
      assert.equal(await drawnAlone({ cells: [cell], was: [["1", 0, 1]], now: [[text, 0, 2]] }), drawn, `${right} typed, ${text} drawn`);
      assert.equal(await drawnAlone({ results: [cell], was: [["1", 0, 1]], now: [[text, 0, 2]] }), drawn, `${right} calculated, ${text} drawn`);
      assert.equal(await drawnAlone({ cells: [{ r: 0, c: 0, formula: "B1>1" }], results: [cell], was: [], now: [[text, 0, 2]] }), drawn, `${right} of a formula typed, ${text} drawn`);
    }
  }
});

test("a number calculated in a cell of no format is held against how it shows, rounded as the engine rounds it", async () => {
  for (const [value, text, drawn] of [
    [6, "6", true], [6, "7", false], [6, "", false], [-2.5, "-2.5", true], [-2.5, "2.5", false],
    [1 / 3, "0.333333333", true], [1 / 3, "0.333333334", false], [0.0123456789012, "0.012345679", true], [1234567.891234, "1234567.891", true], [1234567.891234, "1234567.9", false],
    [1.23456789e-7, "1.23457E-07", true], [1.23456789e-7, "1.23467E-07", false], [123456789012345, "1.23457E+14", true], [123456789012345, "1.23458E+14", false], [1.23456789e120, "1.2346E+120", true],
    [-1 / 3, "-0.33333333", true], [-1 / 3, "-0.33333334", false], [-4 / 3, "-1.33333333", true], [-4 / 3, "-1.33333334", false],
    [-27888073000, "-2.7888E+10", true], [-27888073000, "-2.7889E+10", false],
    [3e-10, "0", false], [0, "0", true],
  ]) {
    const result = { r: 0, c: 0, value: { type: "number", value } };
    assert.equal(await drawnAlone({ results: [result], was: [["1", 0, 1]], now: [[text, 0, 1]] }), drawn, `${value} calculated, "${text}" drawn`);
    // Typed just now, drawn already or not: its own number is asked for where no cell was drawn.
    const typedIn = { cells: [{ r: 0, c: 0, formula: "B1/3" }], results: [result], now: [[text, 0, 1]] };
    assert.equal(await drawnAlone({ ...typedIn, was: [["1", 0, 1]] }), drawn, `${value} of a formula typed, "${text}" drawn`);
  }
});

test("a formula typed into a cell of a format not drawn yet is held against its own number", async () => {
  const edit = { cells: [{ r: 0, c: 1, formula: "A1/3" }], results: [{ r: 0, c: 1, value: { type: "number", value: 0.2011 } }], was: [["1", 0, 1]], now: [["1", 0, 1], ["20%", 1, 1]] };
  assert.equal(await drawnAlone({ ...edit, held: { 1: "0.2011" } }), true);
  assert.equal(await drawnAlone({ ...edit, held: { 1: "0.1999" } }), false);
  assert.equal(await drawnAlone(edit), false, "nothing held");
  // One in no format when it was asked, and in one now, so never asked for: not taken on trust.
  const fed = { ...edit, cells: [{ r: 0, c: 0, value: { type: "number", value: 1 } }], held: { 1: "0.2011" } };
  assert.equal(await drawnAlone({ ...fed, was: [["2", 0, 1], ["0.4", 1, 1]] }), true);
  assert.equal(await drawnAlone({ ...fed, was: [["2", 0, 1], ["0.4", 0, 1]] }), false);
});

test("more results in a format than are asked for: the workbook is opened again, nothing typed in", async () => {
  const sheet = (n) => {
    const rows = (say) => Array.from({ length: n + 1 }, (_, r) => ({ r, cells: [[0, r ? say : "1", r ? 1 : 0, 1]] }));
    const results = Array.from({ length: n }, (_, i) => ({ r: i + 1, c: 0, value: { type: "number", value: 0.5 } }));
    return { delta: { from: "h", sheet: "Sheet1", cells: [{ r: 0, c: 0, value: { type: "number", value: 1 } }], results }, was: rows("10%"), now: rows("50%") };
  };
  const formats = ["General", "0%"];
  const input = [{ r: 0, c: 0, input: "1" }];
  for (const [n, alone] of [[D.DELTA_MOST_ASKED, true], [D.DELTA_MOST_ASKED + 1, false]]) {
    const { delta, was, now } = sheet(n);
    assert.deepEqual(D.deltaInputs(delta, was, formats, 999), alone ? input : null, `${n} results`);
    let asked = 0;
    const engine = { call: async (m) => (m === "xlsx.set" ? {} : m === "xlsx.cell" ? (asked++, { value: "0.5" }) : { rows: now, complete: true }) };
    const got = await D.patchSheet(engine, 0, delta, input, () => was, formats, 999);
    assert.equal(got !== null, alone, `${n} results, typed in all the same: those past the most are not taken on trust`);
    assert.equal(asked, D.DELTA_MOST_ASKED);
  }
  // Those in no format are told by how they show, however many.
  const { delta, was } = sheet(D.DELTA_MOST_ASKED + 1);
  assert.deepEqual(D.deltaInputs(delta, was, ["General", "General"], 999), input);
});

// The editor's own drawing (`draw`, `drawView`, `drawDelta` and what they set), taken out of `SpreadsheetEditor.tsx` and
// compiled alone, over the engine and its projection: what an edit made while another is on its way leaves drawn.

const [P] = await loadMany(["deliverables/office/engineProjection"], {
  "solid-js": "const createSignal = (v) => [() => v, (n) => (v = typeof n === 'function' ? n(v) : n)], onCleanup = () => {};",
});
const drawingOf = await editorOf(
  `export function editor({ proj, wantsProjection, deltaInputs, patchSheet, mergeRows, ordered, viewNow }) {
    const untrack = (f) => f();
    const signal = (v) => [() => v, (n) => (v = typeof n === "function" ? n(v) : n)];
    const nothing = () => {};
    const props = { compact: false, deliverable: { name: "a.xlsx" }, api: { canEdit: () => true } };
    const bridge = { warm: nothing };
    const [phase, setPhase] = signal("opening"), [sheets, setSheets] = signal([]), [activeName, setActiveName] = signal(null), [active, setActive] = signal(0);
    const [rows, setRows] = signal([]), [rowsMost] = signal(200), [formats, setFormats] = signal([]), [viewFilter, setViewFilter] = signal([]);
    const [sheetFilters, setSheetFilters] = signal(new Map());
    const setStyles = nothing, setBaseFont = nothing, setAllNames = nothing, setFound = nothing, setScan = nothing, setRule = nothing, setStats = nothing;
    // No cell is picked: nothing follows a redraw but the rows.
    const sel = () => null, activeAt = () => null, setSel = nothing, hasListRules = () => false, scanFilter = nothing, loadStats = nothing, loadList = nothing, loadDraft = nothing;
    const cd = { open: null, heldKnown: true, text: "", held: "", barDone: nothing, leave: nothing }, drawDraft = nothing, dropJumpScroll = nothing, sheetOutline = () => [];
    const latest = { sheet: 0, view: 0 }, SETTLE_AFTER = 600;
    let listening = false, firstOpen = true, finding = false, shiftFrom = null, opening = null, rowsOf = -1, openedView = null, gone = nothing;
    const onCleanup = (f) => (gone = f), rowsDrawn = (index) => void (rowsOf = index), letKeptGo = nothing;
    const fail = (e) => { throw e; };
    ${cut("const sheet = () =>", ";\n")}
    ${cut("let rowsFrom: Uint8Array | null = null;", "\n")}
    ${["async function loadSheet(", "async function refreshSheet(", "async function drawView(", "function drawDelta(", "function followDelta(", "async function settleRows(", "function viewOpened(", "function rowsLanded("].map((f) => cut(f)).join("\n")}
    ${cut("let engineAt: string | null = null;", "\n    return true;\n  }\n")}
    return {
      rows,
      /** The rows drawn are all of their workbook's. */
      whole: () => rowsFrom !== null,
      dispose: () => gone(),
      /** What the view's effect does. */
      show(view) {
        ${cut("const turn = ++latest.view;", ".catch(fail);").replace("void (drawDelta", "return (drawDelta")}
      },
    };
  }`,
);

/** The editor drawing a session's views; `hold()`: the engine's answers wait, in order, until `release()`. */
async function drawingOn(session) {
  const sent = [];
  let held = null;
  const proj = P.createEngineProjection(() => workerOver(sent, (tell, data) => (held ? void held.push({ tell, data }) : tell())));
  const ed = drawingOf({ proj, wantsProjection: B.wantsProjection, deltaInputs: D.deltaInputs, patchSheet: D.patchSheet, mergeRows: D.mergeRows, ordered: M.ordered, viewNow: () => session.view });
  const tick = () => new Promise((r) => setTimeout(r));
  const shown = [];
  const g = {
    sent,
    hold: () => void (held = []),
    /** The engine has done what it was asked: its answer is among those held. */
    async answered() {
      const has = () => held.some((x) => x.data.ok);
      for (let i = 0; i < 500 && !has(); i++) await tick();
      assert.ok(has(), "the engine has answered");
    },
    async release() {
      for (let next; (next = held.shift()); await tick()) next.tell();
      held = null;
    },
    async edit(ops) {
      const r = await session.stage({ label: "Edit", ops });
      assert.equal(r.ok, true, r.message);
      shown.push(ed.show(session.view));
    },
    /** Every view asked to be drawn is, its rows all in. */
    async drawn() {
      await Promise.all(shown.splice(0));
      for (let i = 0; i < 500 && !ed.whole(); i++) await tick();
      assert.ok(ed.whole(), "the rows drawn are all in");
    },
    text: (r, c) => ed.rows().find((x) => x.r === r)?.cells.find((x) => x[0] === c)?.[1],
    /** Each row's texts, by its number in the grid. */
    words: () => ed.rows().filter((x) => x.cells.some((c) => c[1] !== "")).map((x) => `${x.r + 1}:${x.cells.map((c) => c[1]).filter(Boolean).join(",")}`).join(" "),
    async sameAsFile(said) {
      const cl = engineOver();
      assert.deepEqual(ed.rows(), (await openedIn(cl, session.view.bytes)).rows, said);
      cl.destroy();
    },
    dispose: () => ed.dispose(),
  };
  shown.push(ed.show(session.view));
  await g.drawn();
  return g;
}
const list = () => applyOps(wasm.create_blank("xlsx"), [...typed("A1", "Item"), ...typed("A2", "Rent"), ...typed("A3", "Food")]);

describe("an edit made while the workbook is being opened for the one before it", () => {
  const rowIn = [{ op: "xlsx_insert_rows", sheet: sheetOf("Sheet1"), row: 2, count: 1 }];
  for (const [said, first, cell, words] of [
    ["a row inserted", rowIn, "B6", "1:Item 3:Rent 4:Food 6:5"],
    ["a date typed", typed("A3", "2026-01-15"), "B5", "1:Item 2:Rent 3:2026-01-15 5:5"],
  ]) {
    for (const opened of [true, false]) {
      test(`${said}, ${opened ? "opened by the engine, its answer on its way" : "not opened yet"}: both are drawn, and so is an edit drawn alone after them`, async () => {
        const g = await drawingOn(await sessionOn(list()));
        g.sent.length = 0;
        g.hold();
        await g.edit(first);
        if (opened) await g.answered();
        assert.deepEqual(g.sent, ["open"], "the first is opened whole");
        await g.edit(typed(cell, "5"));
        await g.release();
        await g.drawn();
        assert.equal(g.words(), words);
        await g.sameAsFile("both edits");
        g.sent.length = 0;
        await g.edit(typed("B1", "Cost"));
        await g.drawn();
        assert.deepEqual(g.sent, ["xlsx.set", "xlsx.block"], "the next is drawn alone");
        assert.equal(g.words(), words.replace("1:Item", "1:Item,Cost"));
        await g.sameAsFile("the edit after them");
        g.dispose();
      });
    }
  }

  test("a third edit made before either is drawn", async () => {
    const g = await drawingOn(await sessionOn(list()));
    g.sent.length = 0;
    g.hold();
    await g.edit(typed("A3", "2026-01-15"));
    await g.answered();
    await g.edit(typed("B5", "5"));
    await g.edit(typed("B1", "Cost"));
    await g.release();
    await g.drawn();
    assert.equal(g.words(), "1:Item,Cost 2:Rent 3:2026-01-15 5:5");
    assert.equal(g.sent.filter((m) => m === "open").length, 2, "the second, overtaken as it waited, is never opened");
    await g.sameAsFile("three edits");
    g.dispose();
  });
});

test("one open is asked of the engine at a time: bytes overtaken as they wait are never opened, a failed one lets the next go", async () => {
  const sent = [];
  const worker = { onmessage: null, onerror: null, terminate() {}, postMessage: (m) => sent.push(m) };
  const proj = P.createEngineProjection(() => worker);
  const answer = (i, ok = true) => worker.onmessage({ data: { id: sent[i].id, ok, result: { n: i }, error: "no" } });
  const tick = () => new Promise((r) => setTimeout(r));
  const bytes = [1, 2, 3, 4].map((n) => new Uint8Array([n]));
  const held = () => sent.map((m) => new Uint8Array(m.args[0])[0]);
  const [a, b, c] = bytes.slice(0, 3).map((x) => proj.open(x, "a.xlsx"));
  await tick();
  assert.deepEqual(held(), [1]);
  answer(0);
  assert.deepEqual([await a, await b], [null, null]);
  await tick();
  assert.deepEqual(held(), [1, 3]);
  const d = proj.open(bytes[3], "a.xlsx");
  answer(1, false);
  assert.equal(await c, null);
  await tick();
  assert.deepEqual(held(), [1, 3, 4]);
  answer(2);
  assert.deepEqual(await d, { n: 2 });
  assert.equal(proj.opened(), bytes[3]);
  assert.equal(proj.error(), null);
});

/** "Item" and "Rent" down column A, and column C formatted 0% whole: no cell of it is in the file. */
const percentColumn = () => {
  const [main, rel, pkg] = ["spreadsheetml/2006/main", "officeDocument/2006/relationships", "package/2006"].map((x) => `http://schemas.openxmlformats.org/${x}`);
  const type = "application/vnd.openxmlformats-officedocument.spreadsheetml";
  const text = (cell, words) => `<c r="${cell}" t="inlineStr"><is><t>${words}</t></is></c>`;
  return zipOf({
    "[Content_Types].xml": `<Types xmlns="${pkg}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="${type}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="${type}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="${type}.styles+xml"/></Types>`,
    "_rels/.rels": `<Relationships xmlns="${pkg}/relationships"><Relationship Id="rId1" Type="${rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>`,
    "xl/workbook.xml": `<workbook xmlns="${main}" xmlns:r="${rel}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>`,
    "xl/_rels/workbook.xml.rels": `<Relationships xmlns="${pkg}/relationships"><Relationship Id="rId1" Type="${rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="${rel}/styles" Target="styles.xml"/></Relationships>`,
    "xl/styles.xml": `<styleSheet xmlns="${main}"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="9" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs></styleSheet>`,
    "xl/worksheets/sheet1.xml": `<worksheet xmlns="${main}"><cols><col min="3" max="3" width="12" style="1" customWidth="1"/></cols><sheetData><row r="1">${text("A1", "Item")}</row><row r="2">${text("A2", "Rent")}</row></sheetData></worksheet>`,
  });
};

for (const first of ["n/a", "0"]) {
  test(`"${first}", then 50, typed into an empty cell of a percentage column before the first is drawn: 5000%, as the file has it`, async () => {
    const g = await drawingOn(await sessionOn(percentColumn()));
    assert.equal(g.text(1, 2), undefined, "C2 is not there yet");
    g.sent.length = 0;
    g.hold();
    await g.edit(typed("C2", first));
    await g.edit(typed("C2", "50"));
    await g.release();
    await g.drawn();
    assert.equal(g.sent.filter((m) => m === "xlsx.set").length, 2, "both were typed in");
    assert.equal(g.text(1, 2), "5000%");
    await g.sameAsFile("the cell typed twice");
    g.dispose();
  });
}

test("an edit made while the rows are read again after the last: that read is dropped, and they are read after it", async () => {
  const session = await sessionOn(books());
  // The first settles the file's results, so the next are drawn alone.
  for (const input of ["1", "2"]) assert.equal((await session.stage({ label: "Edit", ops: typed("B2", input) })).ok, true);
  const g = await drawingOn(session);
  const settled = () => new Promise((r) => setTimeout(r, 700));
  await g.edit(typed("B2", "3"));
  await g.drawn();
  g.sent.length = 0;
  g.hold();
  await settled();
  assert.deepEqual(g.sent, ["xlsx.block"], "the rows are read again");
  // No formula runs for this one: nothing but the edit before it asks for the rows.
  await g.edit(typed("A2", "Travel"));
  await g.release();
  await g.drawn();
  await settled();
  assert.deepEqual(g.sent, ["xlsx.block", "xlsx.set", "xlsx.block", "xlsx.block"], "the edit, its row, then every row once more");
  await g.sameAsFile("both edits");
  await settled();
  assert.equal(g.sent.length, 4, "read once");
  g.dispose();
});

test("an edit whose change can't be told is made all the same, and drawn whole", async () => {
  const { session } = await S.OfficeEditSession.open(list(), { ...officeEngine, applyOperationsDetailed: async (bytes) => ({ bytes }) }, new J.OpJournal({ deliverableId: "", baseRevisionId: null, baseSha256: null }, null));
  assert.equal((await session.stage({ label: "Edit", ops: [{ op: "xlsx_clear_cell", cell: "A1" }] })).ok, true);
  assert.equal(session.state.staged, 1);
  assert.equal(session.view.delta, undefined);
});

// ---- The editor's own code, driven: `pick`, `loadSheet`, `clearValues` and everything from `loadDraft` to the flush
// (`commitAt`, the inline editor, the bar, the pause) are taken out of `SpreadsheetEditor.tsx` as they are and compiled
// alone, so a change there is what these run. The engine answers a read with what the cell held when it was asked, and
// only when the test says; the session applies a stage the same way.

const sheetEditorOf = await (async () => {
  const src = readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8");
  const cut = (from, end) => {
    const a = src.indexOf(from);
    const b = src.indexOf(end, a);
    assert.ok(a >= 0 && b > a, `${from} is found in SpreadsheetEditor.tsx`);
    return src.slice(a, b + end.length);
  };
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(
    `export function editor(env) {
      const { cd, proj, props, latest, active, setActive, sel, setSel, activeAt, sheet, sheets, tooled, typable, editable, rule, invalid, setInvalid, deleteSheetOps, idleStage, commitChain, cellInput, cellInputOps, a1Of, createEffect, drawn } = env;
      const untrack = (f) => f();
      const nothing = () => {};
      const [setRuleOpen, setRule, setStats, setMm, setFound, setViewFilter, setScan, setActiveName, setRows, rowsDrawn, dropJumpScroll, endCellFx, focusGridCell, scrollToCell, onCleanup, setKept, keepDrawn, letKeptGo, rowsLanded, setListWide, dropCaret, refocusCell] = Array(22).fill(nothing);
      const kept = () => null;
      const [found, scan, stats, activeName] = Array(4).fill(() => null);
      const ruleOpen = () => false;
      const viewFilter = () => [];
      const rowsMost = () => 100;
      const sheetOutline = nothing;
      const liveMerges = () => [];
      const anchorToMerge = (s) => s;
      const shiftAnchor = (s) => ({ r: s.r0, c: s.c0 });
      const ordered = (s) => s;
      const cellAt = nothing;
      const anchorFromCells = nothing;
      const document = { activeElement: null };
      const grid = null;
      let shiftFrom = null;
      let finding = false;
      let keptDue = false;
      ${cut("  const landing = commitChain(", "\n")}
      const drawDraft = () => {
        drawn.text = cd.text;
        syncDraft();
      };
      ${cut("  async function loadSheet(", "\n  }\n")}
      ${cut("  async function pick(", "\n  }\n")}
      ${cut("  let reading: Promise<unknown> | null = null;", "const offFlush = props.api.onFlush(commitDraft);\n")}
      ${cut("  function clearValues(", "\n  }\n")}
      ${cut("  const deleteSheet = ", "\n  };\n")}
      ${cut("  const typeDraft = ", "\n  };\n").replace("setDraft(text)", "drawn.text = text")}
      const redraw = () => {
        const a = activeAt();
        ${cut("    if (a && (!cd.heldKnown", "\n")}
      };
      ${cut("  const unfollowed:", "\n")}
      ${cut("  function followDelta(", "\n  }\n")}
      const redrawAlone = (delta, turn) => {
        ${cut("      unfollowed.push(", "      followDelta();\n")}
      };
      return { loadSheet, pick, startInline, commitInline, clearValues, deleteSheet, typeDraft, cancelBar, commitDraft, stageOpen, redraw, redrawAlone };
    }`,
    { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } },
  ).outputText;
  return (await import(`data:text/javascript,${encodeURIComponent(js)}`)).editor;
})();

/** `cells` by `sheet!row:col`, as the engine holds them. `on.tools`: the tools are there; `rules`: a list rule is asked first. */
function realSheet(cells, { rules = false } = {}) {
  const cd = new M.CellDraft();
  const on = { tools: true };
  const drawn = { text: "", unsaved: false };
  const latest = { sheet: 0, cell: 0, stats: 0, list: 0, view: 0, drawn: 0, notedLists: 0, filter: 0 };
  const names = ["Budget", "Notes"];
  let active = 0;
  let sel = null;
  let invalid = null;
  let toolsEffect = null;
  const reads = [];
  const asks = [];
  const stages = [];
  const writes = [];
  const client = {
    call(name, ...args) {
      if (name === "xlsx.cell") {
        const holds = cells[`${args[0]}!${args[1]}:${args[2]}`] ?? "";
        return new Promise((res) => reads.push(() => res(holds)));
      }
      if (name === "xlsx.refused") return new Promise((res) => asks.push((no) => res(no ? { message: "Not in the list" } : null)));
      return Promise.resolve(name === "xlsx.block" ? { rows: [] } : null);
    },
  };
  const { out: ed, dispose } = R.rooted(() =>
    sheetEditorOf({
      cd,
      drawn,
      latest,
      proj: { client: () => client, opened: () => null },
      props: {
        compact: false,
        onSelectAnchor() {},
        api: {
          busy: () => false,
          say() {},
          draft: (unsaved) => (drawn.unsaved = unsaved),
          onFlush: () => () => {},
          onStageOpen: () => () => {},
          view: () => ({ inspection: { capabilities: { features: rules ? [{ feature: "data_validation" }] : [] } } }),
          stage(_label, op) {
            writes.push(op);
            return new Promise((res) =>
              stages.push((ok) => {
                if (ok) {
                  cells[`${op.sheet}!${op.at}`] = op.text;
                  latest.view++;
                }
                res(ok);
              }),
            );
          },
        },
      },
      active: () => active,
      setActive: (i) => (active = i),
      sel: () => sel,
      setSel: (s) => (sel = s),
      activeAt: () => (sel ? { r: sel.r0, c: sel.c0 } : null),
      sheet: () => ({ index: active, name: names[active] }),
      sheets: () => names.map((name, index) => ({ name, index })),
      tooled: () => on.tools,
      typable: () => on.tools,
      editable: () => on.tools,
      rule: () => null,
      invalid: () => invalid,
      setInvalid: (v) => (invalid = v),
      deleteSheetOps: M.deleteSheetOps,
      idleStage: (o) => R.S.idleStage({ ...o, ms: 60_000 }),
      commitChain: R.S.commitChain,
      cellInput: (held) => held,
      cellInputOps: (name, at, text) => ({ sheet: names.indexOf(name), at, text }),
      a1Of: (r, c) => `${r}:${c}`,
      createEffect: (_when, run) => (toolsEffect = run),
    }),
  );
  const next = async (list, answer) => {
    assert.ok(list.length > 0, "something is waiting");
    list.shift()(answer);
    await R.settle();
  };
  return {
    cd,
    drawn,
    writes,
    on,
    dispose,
    reads,
    invalid: () => invalid,
    pick: (r, c) => void ed.pick({ r0: r, c0: c, r1: r, c1: c }),
    /** Keys typed on the grid and Enter: the entry committed, the cell below picked. */
    enter(text) {
      const { r0, c0 } = sel;
      ed.startInline(r0, c0, text);
      void ed.commitInline();
      void ed.pick({ r0: r0 + 1, c0, r1: r0 + 1, c1: c0 });
    },
    erase: () => ed.clearValues(),
    type: (text) => ed.typeDraft(text),
    escape: () => ed.cancelBar(),
    flush: () => void ed.commitDraft(),
    hidden: () => void ed.stageOpen(),
    toSheet: (i) => ed.loadSheet(i),
    deleteSheet: () => ed.deleteSheet(),
    /** The sheet in view renamed, and the engine opened on that. */
    renameTo(name) {
      names[active] = name;
      latest.drawn = ++latest.view;
      ed.redraw();
    },
    /** The engine opened on the newest bytes, and the cell read again. */
    redraw() {
      latest.drawn = latest.view;
      ed.redraw();
    },
    /** An edit of (r, c) drawn alone: typed into the workbook the engine holds (`drawDelta`), never opened again. */
    redrawAlone: (r, c) => ed.redrawAlone({ cells: [{ r, c }], results: [] }, ++latest.view),
    /** The end of an older redraw, a newer view not opened yet. */
    redrawBehind: () => ed.redraw(),
    toolsBack() {
      on.tools = true;
      toolsEffect(true);
    },
    read: () => next(reads),
    /** Every read asked for, answered. */
    async readAll() {
      while (reads.length > 0) await next(reads);
    },
    land: (ok = true) => next(stages, ok),
    ruled: async (refused) => (await R.settle(), await next(asks, refused)),
  };
}

describe("#53387 follow-ups: what a cell holds is never the cell before's, nor an older answer", () => {
  const at = (r, c, text, sheet = 0) => ({ sheet, at: `${r}:${c}`, text });
  /** `cells` with (r, c) picked and read. */
  const on = async (cells, r = 0, c = 0, opts) => {
    const ed = realSheet(cells, opts);
    ed.pick(r, c);
    await ed.read();
    return ed;
  };

  test("1: 5 Enter 5 Enter 5 Enter, no read landed in between: each cell is written", async () => {
    const ed = await on({});
    ed.enter("5");
    ed.enter("5");
    ed.enter("5");
    for (let i = 0; i < 3; i++) {
      await R.settle();
      await ed.land();
    }
    assert.deepEqual(ed.writes, [at(0, 0, "5"), at(1, 0, "5"), at(2, 0, "5")]);
    ed.dispose();
  });

  test("1: Delete on a cell just picked from an empty one, before its read: it is cleared, and the late read never brings it back", async () => {
    const ed = await on({ "0!1:1": "West" });
    ed.pick(1, 1);
    ed.erase();
    await R.settle();
    assert.deepEqual(ed.writes, [at(1, 1, "")]);
    await ed.land();
    await ed.read();
    assert.deepEqual(ed.drawn, { text: "", unsaved: false });
    ed.dispose();
  });

  test("1: the cell before's very text typed in the bar before the read: written", async () => {
    const ed = await on({ "0!0:0": "Gulf", "0!1:1": "West" });
    ed.pick(1, 1);
    ed.type("Gulf");
    ed.flush();
    await R.settle();
    assert.deepEqual(ed.writes, [at(1, 1, "Gulf")]);
    ed.dispose();
  });

  test("2: a redraw with the tools away leaves the pick's read to land", async () => {
    const ed = await on({ "0!0:0": "Gulf", "0!1:1": "West" });
    ed.pick(1, 1);
    ed.on.tools = false;
    ed.redraw();
    await ed.read();
    assert.deepEqual(ed.drawn, { text: "West", unsaved: false });
    assert.equal(ed.cd.heldKnown, true);
    ed.toolsBack();
    assert.equal(ed.reads.length, 0, "nothing left to ask for");
    ed.dispose();
  });

  test("2: a pick with the tools away still drops the read for the cell before, a redraw after it or not", async () => {
    const ed = realSheet({ "0!0:0": "Gulf", "0!1:1": "West" });
    ed.pick(0, 0);
    ed.on.tools = false;
    ed.pick(1, 1);
    ed.redraw();
    await ed.read();
    assert.equal(ed.drawn.text, "", "never Gulf under B2");
    ed.toolsBack();
    await ed.read();
    assert.equal(ed.drawn.text, "West");
    ed.dispose();
  });

  test("3: refused late, the cell left on the same sheet is marked; once another sheet is in view, nothing is", async () => {
    for (const [moves, marked] of [[(ed) => ed.pick(1, 1), { r: 0, c: 0 }], [(ed) => ed.toSheet(1), null]]) {
      const ed = await on({ "0!0:0": "A" }, 0, 0, { rules: true });
      ed.type("Apple");
      ed.flush();
      await moves(ed);
      await ed.ruled(true);
      assert.deepEqual(ed.invalid(), marked);
      assert.deepEqual(ed.writes, []);
      ed.dispose();
    }
  });

  test("3: another sheet opened takes the mark away; the same sheet drawn again keeps it", async () => {
    const ed = await on({ "0!0:0": "A" }, 0, 0, { rules: true });
    ed.type("Apple");
    ed.flush();
    await ed.ruled(true);
    assert.deepEqual(ed.invalid(), { r: 0, c: 0 });
    await ed.toSheet(0);
    assert.deepEqual(ed.invalid(), { r: 0, c: 0 });
    await ed.toSheet(1);
    assert.equal(ed.invalid(), null);
    ed.dispose();
  });

  for (const typed of ["before the redraw", "while its read is on its way"]) {
    test(`4: the cell changed under words typed in the bar ${typed}: they stay, and Escape shows what it holds now`, async () => {
      const cells = { "0!0:0": "A" };
      const ed = await on(cells);
      if (typed === "before the redraw") ed.type("Ap");
      cells["0!0:0"] = "Z";
      ed.redraw();
      if (typed !== "before the redraw") ed.type("Ap");
      await ed.readAll();
      assert.deepEqual(ed.drawn, { text: "Ap", unsaved: true });
      ed.escape();
      assert.deepEqual(ed.drawn, { text: "Z", unsaved: false });
      assert.deepEqual(ed.writes, []);
      ed.dispose();
    });
  }

  test("4: the cell changed under them, its old text typed back: written, never taken for no change", async () => {
    const cells = { "0!0:0": "A" };
    const ed = await on(cells);
    ed.type("Ap");
    cells["0!0:0"] = "Z";
    ed.redraw();
    await ed.readAll();
    ed.type("A");
    ed.flush();
    await R.settle();
    assert.deepEqual(ed.writes, [at(0, 0, "A")]);
    ed.dispose();
  });

  test("4: the cell changed under them by an edit drawn alone, its old text typed back: written, never taken for no change", async () => {
    const cells = { "0!0:0": "A" };
    const ed = await on(cells);
    ed.type("=A");
    cells["0!0:0"] = "Z";
    ed.redrawAlone(0, 0);
    await ed.readAll();
    ed.type("A");
    ed.flush();
    await R.settle();
    assert.deepEqual(ed.writes, [at(0, 0, "A")]);
    ed.dispose();
  });

  test("4: the cell changed under them by an edit drawn alone: they stay, and Escape shows what it holds now", async () => {
    const cells = { "0!0:0": "A" };
    const ed = await on(cells);
    ed.type("=A");
    cells["0!0:0"] = "Z";
    ed.redrawAlone(0, 0);
    await ed.readAll();
    assert.deepEqual(ed.drawn, { text: "=A", unsaved: true });
    ed.escape();
    assert.deepEqual(ed.drawn, { text: "Z", unsaved: false });
    assert.deepEqual(ed.writes, []);
    ed.dispose();
  });

  test("4: once the pause has saved, Escape writes back what the cell held before that save", async () => {
    const ed = await on({ "0!0:0": "A" });
    ed.type("Ap");
    ed.hidden();
    await R.settle();
    await ed.land();
    ed.type("App");
    ed.redraw();
    await ed.readAll();
    assert.equal(ed.drawn.text, "App");
    ed.escape();
    await R.settle();
    assert.equal(ed.drawn.text, "A");
    assert.deepEqual(ed.writes, [at(0, 0, "Ap"), at(0, 0, "A")]);
    ed.dispose();
  });

  test("4: words a refusal left in the bar outlast a redraw's read, and Escape shows what the cell holds now", async () => {
    const cells = { "0!0:0": "A" };
    const ed = await on(cells);
    ed.type("Ap");
    ed.flush();
    await R.settle();
    await ed.land(false);
    cells["0!0:0"] = "Z";
    ed.redraw();
    await ed.readAll();
    assert.deepEqual(ed.drawn, { text: "Ap", unsaved: true });
    ed.escape();
    assert.deepEqual(ed.drawn, { text: "Z", unsaved: false });
    ed.dispose();
  });

  for (const asked of ["before the entry", "while the entry is applied"]) {
    test(`4: a read asked ${asked} never says what the cell holds: its old text typed again is written`, async () => {
      const ed = await on({ "0!0:0": "A" });
      if (asked === "before the entry") ed.redraw();
      ed.type("5");
      ed.flush();
      await R.settle();
      if (asked !== "before the entry") ed.redraw();
      ed.type("57");
      await ed.readAll();
      ed.type("A");
      ed.flush();
      await ed.land();
      await ed.land();
      assert.deepEqual(ed.writes, [at(0, 0, "5"), at(0, 0, "A")]);
      ed.dispose();
    });
  }

  test("4: nor does one asked once it is applied, the engine not yet opened on it; its own redraw does", async () => {
    const cells = { "0!0:0": "A" };
    const ed = await on(cells);
    ed.type("5");
    ed.flush();
    await R.settle();
    await ed.land();
    // An older redraw asks now, the engine still on the bytes from before the entry.
    cells["0!0:0"] = "A";
    ed.redrawBehind();
    ed.type("57");
    await ed.readAll();
    assert.equal(ed.cd.held, "5");
    cells["0!0:0"] = "5";
    ed.redraw();
    await ed.readAll();
    assert.deepEqual(ed.cd.bar, { r: 0, c: 0, opened: "5", staged: false });
    assert.equal(ed.drawn.text, "57");
    ed.dispose();
  });

  test("3: the sheet deleted takes its mark with it, never onto the next one at its index; the delete refused, it is back", async () => {
    const ed = await on({ "0!0:0": "A" }, 0, 0, { rules: true });
    ed.type("Apple");
    ed.flush();
    await ed.ruled(true);
    assert.deepEqual(ed.invalid(), { r: 0, c: 0 });
    ed.deleteSheet();
    assert.equal(ed.invalid(), null);
    await ed.land(false);
    assert.deepEqual(ed.invalid(), { r: 0, c: 0 });
    ed.dispose();
  });

  test("4: the sheet renamed under words typed in the bar: they stay, and are written to it under its new name", async () => {
    const ed = await on({ "0!0:0": "A" });
    ed.type("=SUM(B1:B9)");
    ed.renameTo("Plan");
    await ed.readAll();
    assert.deepEqual(ed.drawn, { text: "=SUM(B1:B9)", unsaved: true });
    ed.flush();
    await R.settle();
    assert.deepEqual(ed.writes, [at(0, 0, "=SUM(B1:B9)")]);
    ed.dispose();
  });

  test("4: the sheet renamed under words typed in the bar: Escape still shows what the cell holds", async () => {
    const ed = await on({ "0!0:0": "A" });
    ed.type("Ap");
    ed.renameTo("Plan");
    await ed.readAll();
    ed.escape();
    assert.deepEqual(ed.drawn, { text: "A", unsaved: false });
    assert.deepEqual(ed.writes, []);
    ed.dispose();
  });

  test("4: the sheet renamed with nothing typed: the cell is read again under its new name", async () => {
    const cells = { "0!0:0": "A" };
    const ed = await on(cells);
    cells["0!0:0"] = "Z";
    ed.renameTo("Plan");
    await ed.readAll();
    assert.deepEqual(ed.drawn, { text: "Z", unsaved: false });
    assert.equal(ed.cd.isAt("Plan", 0, 0), true);
    ed.dispose();
  });
});
