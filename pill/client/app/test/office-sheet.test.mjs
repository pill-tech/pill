// The built-in spreadsheet editor's logic, with no page: what its row and column actions stage (1-based rows, column
// letters, counts from the selection), the find words, the keys that start typing, and colours for the colour inputs.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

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
      /if \(ref\) \{\s*(?:\/\/[^\n]*\n\s*)*if \(sameCell\(\)\) \{\s*const mine = cd\.held === text;\s*if \(mine\) cd\.held = was;\s*if \(!cd\.open && cd\.text === text\) \{\s*cd\.text = was;\s*drawDraft\(\);\s*\}\s*if \(mine\) reread\(\);\s*\}\s*setInvalid/,
    );
    assert.equal(src.match(/cd\.held = was/g).length, 2, "no other revert");
    // A press in a formula being typed puts a reference in, never picks.
    assert.match(src, /if \(e\.button === 0 && !editingHere\(\) && pickRef\(r, c, e\)\) return;/);
    // The redraw after a save reads the cell through `loadDraft` alone: the bar's edit goes on.
    assert.match(src, /if \(a && \(!cd\.heldKnown \|\| \(!cd\.open && cd\.text === cd\.held\)\)\) void loadDraft\(a\.r, a\.c, true\);/);
    assert.match(src, /await loadDraft\(a\.r, a\.c\);/);
    assert.match(src, /void loadDraft\(at\.r, at\.c\);/);
    assert.match(
      src,
      /async function loadDraft\(r: number, c: number, keepTyping = false\): Promise<void> \{\s*if \(cd\.move\(untrack\(sheet\)\.name, r, c\)\) drawDraft\(\);\s*const cl = proj\.client\(\);\s*(?:\/\/[^\n]*\n\s*)*const token = \+\+latest\.cell;\s*reading = null;\s*if \(!cl \|\| !tooled\(\)\) return;\s*const sheetIdx = untrack\(active\);\s*const asked = cl\.call\("xlsx\.cell", sheetIdx, r, c\)\.then\([\s\S]*?\(\) => null,\s*\);\s*reading = asked;\s*const got = await asked;\s*if \(reading === asked\) reading = null;\s*if \(token !== latest\.cell \|\| proj\.client\(\) !== cl \|\| untrack\(active\) !== sheetIdx \|\| \(cd\.open && cd\.heldKnown\)\) return;\s*(?:\/\/[^\n]*\n\s*)*if \(!got\) \{\s*opening = null;\s*return;\s*\}\s*if \(keepTyping && cd\.heldKnown && cd\.text !== cd\.held\) return;\s*cd\.loaded\(/,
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
    if (!rules) return stage();
    return new Promise((res) => asks.push(res)).then((refused) => {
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
    });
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
    if (d.move(`${active}`, r, c)) drawDraft();
    const mine = ++token;
    reading = null;
    if (!tooled()) return;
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
    if (keepTyping && d.heldKnown && d.text !== d.held) return;
    d.loaded(cells[`${sheetIdx ? `${sheetIdx}!` : ""}${r}:${c}`] ?? "", { r, c });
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
      if (sel && (!d.heldKnown || (!d.open && d.text === d.held))) void loadDraft(sel.r, sel.c, true);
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

const refillOf = await (async () => {
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
  const cut = (from, end) => {
    const a = src.indexOf(from);
    const b = src.indexOf(end, a);
    assert.ok(a >= 0 && b > a, `${from} is found in SpreadsheetEditor.tsx`);
    return src.slice(a, b + end.length);
  };
  const ts = (await import("typescript")).default;
  const js = ts.transpileModule(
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
    { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } },
  ).outputText;
  return (await import(`data:text/javascript,${encodeURIComponent(js)}`)).editor;
})();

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
    assert.equal((src.match(/\bsetRows\(/g) ?? []).length, 2);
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
