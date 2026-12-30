// Sheets parity (Track 1B) for the built-in spreadsheet editor, with no page: the number formats and decimal steps, the
// quick functions (`∑`), the status bar's five figures, the clipboard as tab-separated text, sorting by a column, column
// and row sizes, the keyboard shortcuts and the menus as data; then the view's contract (the menu bar, the toolbar's
// direct icons, the right-click menu, the resize edges, the clipboard events, the status bar) and its stylesheet.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const [M, SM, OF] = await loadMany(["deliverables/office/sheetEditorModel", "deliverables/office/sheetModel", "deliverables/office/officeFonts"]);
const HERE = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(HERE, "../src/deliverables/office");
const src = asEnglish(readFileSync(resolve(OFFICE, "SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
const css = readFileSync(resolve(OFFICE, "sheets-parity.css"), "utf8");
const sel = (r0, c0, r1 = r0, c1 = c0) => ({ r0, c0, r1, c1 });

describe("number formats: the Format menu's list, `$`, `%` and the decimal steps", () => {
  test("the formats are Google Sheets' (Automatic, Plain text, Number, Percent, Currency, Accounting, Date)", () => {
    assert.deepEqual(
      M.FORMAT_CHOICES.map((f) => f.label),
      ["Automatic", "Plain text", "Number", "Percent", "Currency", "Accounting", "Date"],
    );
    assert.equal(M.formatChoice("auto"), "General");
    assert.equal(M.formatChoice("text"), "@");
    assert.equal(M.formatChoice("currency"), M.CURRENCY_FORMAT);
    assert.equal(M.CURRENCY_FORMAT, '"$"#,##0.00');
    assert.equal(M.PERCENT_FORMAT, "0.00%");
    assert.equal(M.formatChoice("nope"), null);
    // Each code fits what crates/office takes (non-empty, at most 255 characters).
    for (const f of M.FORMAT_CHOICES) assert.ok(f.code.length > 0 && f.code.length <= 255, f.id);
  });

  test("a cell's shown number is read back as a number: currency, grouping, brackets, percent, exponent", () => {
    assert.equal(M.shownNumber("1,234.50"), 1234.5);
    assert.equal(M.shownNumber("$1,200.00"), 1200);
    assert.equal(M.shownNumber("(1,200)"), -1200);
    assert.equal(M.shownNumber("-$5"), -5);
    assert.equal(M.shownNumber("12.5%"), 0.125);
    assert.equal(M.shownNumber("1.2E+03"), 1200);
    assert.equal(M.shownNumber("€ 7"), 7);
    for (const t of ["", "abc", "1,23", "12-3", "$", "1.2.3"]) assert.equal(M.shownNumber(t), null, t);
  });

  test(".0← and .0→ step every section of a format, never inside quotes or brackets; codes come from shown numbers", () => {
    assert.equal(M.formatFromShown("1,234.5"), "#,##0.0");
    assert.equal(M.formatFromShown("12"), "0");
    assert.equal(M.formatFromShown("12.50%"), "0.00%");
    assert.equal(M.formatFromShown("$1,200.00"), '"$"#,##0.00');
    assert.equal(M.formatFromShown("Total"), null);
    assert.equal(M.stepDecimals(null, "1,234.5", 1), "#,##0.00");
    assert.equal(M.stepDecimals(null, "1,234.5", -1), "#,##0");
    assert.equal(M.stepDecimals(null, "12", 1), "0.0");
    assert.equal(M.stepDecimals(null, "12", -1), null, "no decimals left to take");
    assert.equal(M.stepDecimals("General", "3.25", -1), "0.0");
    assert.equal(M.stepDecimals("0.00%", "", -1), "0.0%");
    assert.equal(M.stepDecimals('"Q0 "0.0', "", 1), '"Q0 "0.00', "the 0 in quotes is text");
    assert.equal(M.stepDecimals("[Red]0.0;[Blue]-0.0", "", 1), "[Red]0.00;[Blue]-0.00");
    const acc = M.formatChoice("accounting");
    assert.equal(M.stepDecimals(acc, "", -1), '_("$"* #,##0.0_);_("$"* \\(#,##0.0\\);_("$"* "-"??_);_(@_)');
    assert.equal(M.stepDecimals("@", "x", 1), null, "plain text has no figure");
  });
});

describe("∑ quick functions", () => {
  const nums = new Set(["1:1", "2:1", "3:1", "5:0", "5:1", "5:2"]);
  const isNumber = (r, c) => nums.has(`${r}:${c}`);

  test("one cell: the run of numbers above it, else to its left, else `=SUM(` to finish by hand", () => {
    assert.deepEqual(M.quickFunctionPlan("SUM", sel(4, 1), isNumber), { writes: [{ r: 4, c: 1, input: "=SUM(B2:B4)" }], edit: null });
    assert.deepEqual(M.quickFunctionPlan("MAX", sel(5, 3), isNumber), { writes: [{ r: 5, c: 3, input: "=MAX(A6:C6)" }], edit: null });
    assert.deepEqual(M.quickFunctionPlan("AVERAGE", sel(9, 9), isNumber), { writes: [], edit: { r: 9, c: 9, text: "=AVERAGE(" } });
  });

  test("a range of rows: each column's function in the row under it; one row: in the cell to its right", () => {
    assert.deepEqual(M.quickFunctionPlan("SUM", sel(3, 2, 1, 1), isNumber).writes, [
      { r: 4, c: 1, input: "=SUM(B2:B4)" },
      { r: 4, c: 2, input: "=SUM(C2:C4)" },
    ]);
    assert.deepEqual(M.quickFunctionPlan("COUNT", sel(5, 0, 5, 2), isNumber).writes, [{ r: 5, c: 3, input: "=COUNT(A6:C6)" }]);
    assert.deepEqual(M.QUICK_FUNCTIONS, ["SUM", "AVERAGE", "COUNT", "MIN", "MAX"]);
  });
});

describe("the status bar: Sum · Avg · Count · Min · Max", () => {
  test("five figures in Sheets' order, numbers without float tails; Count alone with no number", () => {
    const s = { count: 4, sum: 0.1 + 0.2 + 1200, numericCount: 3 };
    const mm = M.minMax([0.1, 0.2, 1200, Number.NaN]);
    assert.deepEqual(mm, { min: 0.1, max: 1200 });
    assert.deepEqual(M.statsFull(s, mm), [
      { id: "sum", name: "Sum", value: "1,200.3" },
      { id: "avg", name: "Avg", value: "400.1" },
      { id: "count", name: "Count", value: "4" },
      { id: "min", name: "Min", value: "0.1" },
      { id: "max", name: "Max", value: "1,200" },
    ]);
    assert.deepEqual(M.statsFull({ count: 3, sum: 0, numericCount: 0 }, null), [{ id: "count", name: "Count", value: "3" }]);
    // Past the rows read, Min and Max are left out rather than guessed.
    assert.deepEqual(M.statsFull(s, null).map((p) => p.id), ["sum", "avg", "count"]);
    assert.equal(M.minMax([]), null);
  });

  test("the lead figure is the one picked when it can show, else Sum, else Count; two filled cells show the bar", () => {
    const parts = M.statsFull({ count: 3, sum: 6, numericCount: 3 }, { min: 1, max: 3 });
    assert.equal(M.primaryStat(parts, "max"), "max");
    assert.equal(M.primaryStat(M.statsFull({ count: 3, sum: 6, numericCount: 3 }, null), "max"), "sum");
    assert.equal(M.primaryStat(M.statsFull({ count: 2, sum: 0, numericCount: 0 }, null), "avg"), "count");
    assert.equal(M.STATS_FROM, 2);
    assert.deepEqual(M.STAT_KINDS.map((k) => k.name), ["Sum", "Avg", "Count", "Min", "Max"]);
  });
});

describe("the clipboard: tab-separated text", () => {
  test("cells are written as a spreadsheet copies them and read back the same, quotes, tabs and line breaks included", () => {
    const rows = [
      ["Region", "Q4", "Note"],
      ["Gulf", "1200", 'He said "ok"'],
      ["Levant", "", "two\nlines"],
      ["a\tb", "=SUM(B2:B3)", ""],
    ];
    const tsv = M.toTsv(rows);
    assert.equal(tsv.split("\n")[0], "Region\tQ4\tNote");
    assert.match(tsv, /"He said ""ok"""/);
    assert.deepEqual(M.parseTsv(tsv), rows);
    assert.deepEqual(M.parseTsv("1\t2\r\n3\t4\r\n"), [["1", "2"], ["3", "4"]], "Excel's CRLF and last line break");
    assert.deepEqual(M.parseTsv('5" screen\tx'), [['5" screen', "x"]], "a quote inside a cell, unquoted");
    assert.deepEqual(M.parseTsv(""), []);
  });

  test("a paste writes from the selection's corner; one value fills it; formulas copied here move with the paste", () => {
    assert.deepEqual(M.pastePlan(sel(2, 1), [["a", "b"], ["c", "d"]]), [
      { r: 2, c: 1, input: "a" },
      { r: 2, c: 2, input: "b" },
      { r: 3, c: 1, input: "c" },
      { r: 3, c: 2, input: "d" },
    ]);
    assert.deepEqual(M.pastePlan(sel(0, 0, 1, 1), [["7"]]).map((p) => p.input), ["7", "7", "7", "7"]);
    // Copied from B2:B3 (from: r1 c1) to D5: relative references move two columns and three rows.
    assert.deepEqual(M.pastePlan(sel(4, 3), [["=A2*2"], ["=$A$3+A3"]], { r: 1, c: 1 }).map((p) => p.input), ["=C5*2", "=$A$3+C6"]);
    // Text from elsewhere is taken as typed, never moved.
    assert.deepEqual(M.pastePlan(sel(4, 3), [["=A2*2"]]).map((p) => p.input), ["=A2*2"]);
  });
});

describe("sorting by a column", () => {
  test("Sheets' order: numbers, then text by its letters (digits as numbers), blanks last either way", () => {
    const keys = [10, "banana", null, 2, "Apple", "item 10", "item 9", ""];
    const asc = [...keys].sort((a, b) => M.compareSortKeys(a, b, "asc"));
    assert.deepEqual(asc, [2, 10, "Apple", "banana", "item 9", "item 10", null, ""]);
    const desc = [...keys].sort((a, b) => M.compareSortKeys(a, b, "desc"));
    assert.deepEqual(desc.slice(0, 6), ["item 10", "item 9", "banana", "Apple", 10, 2]);
    assert.ok(desc.slice(6).every((k) => k === null || k === ""));
  });

  test("rows move whole, stably; a formula follows its row; only changed cells are written", () => {
    const inputs = [
      ["Gulf", "300", "=B2*2"],
      ["Levant", "100", "=B3*2"],
      ["Maghreb", "200", "=B4*2"],
      ["Anon", "100", ""],
    ];
    const plan = M.sortPlan(1, 0, inputs, [300, 100, 200, 100], "asc");
    const grid = inputs.map((r) => [...r]);
    for (const p of plan) grid[p.r - 1][p.c] = p.input;
    assert.deepEqual(grid, [
      ["Levant", "100", "=B2*2"],
      ["Anon", "100", ""],
      ["Maghreb", "200", "=B4*2"],
      ["Gulf", "300", "=B5*2"],
    ]);
    assert.ok(!plan.some((p) => p.r === 3), "Maghreb stays where it was: nothing written there");
    assert.deepEqual(M.sortPlan(1, 0, [["a"], ["b"]], ["a", "b"], "asc"), [], "already sorted");
  });

  test("the block around a cell, and whether its first row is a header", () => {
    const filled = new Set(["0:0", "2:0", "2:1", "2:2", "3:0", "3:1", "3:2", "4:0", "4:1", "4:2", "6:5"]);
    const has = (r, c) => filled.has(`${r}:${c}`);
    assert.deepEqual(M.currentRegion(3, 1, has, { rows: 30, cols: 8 }), sel(2, 0, 4, 2), "a title two rows up is not joined");
    assert.equal(M.currentRegion(10, 7, has, { rows: 30, cols: 8 }), null);
    const kind = (r, c) => (r === 2 ? "text" : c === 0 ? "text" : "number");
    assert.equal(M.hasHeaderRow(sel(2, 0, 4, 2), kind, () => false), true, "text over numbers");
    assert.equal(M.hasHeaderRow(sel(2, 0, 4, 2), () => "text", (r) => r === 2), true, "a bold first row");
    assert.equal(M.hasHeaderRow(sel(2, 0, 4, 2), () => "text", () => false), false, "text over text, not bold");
    assert.equal(M.hasHeaderRow(sel(2, 0, 4, 2), (r, c) => (c === 1 ? "number" : "text"), () => true), false, "a number in row one");
  });
});

describe("column widths, row heights and zoom", () => {
  test("a drag is held between a floor and a ceiling; a double-click fits the widest text with the cell's padding", () => {
    assert.equal(M.clampSize(3, "col"), M.COL_SIZE.min);
    assert.equal(M.clampSize(5000, "col"), M.COL_SIZE.max);
    assert.equal(M.clampSize(120.4, "col"), 120);
    assert.equal(M.clampSize(2, "row"), M.ROW_SIZE.min);
    assert.equal(M.autoFitWidth([20, 132.2, 64]), 146);
    assert.equal(M.autoFitWidth([]), M.COL_SIZE.autoMin);
    assert.equal(M.autoFitWidth([4000]), M.COL_SIZE.autoMax);
    assert.equal(M.sizeStyle(120, undefined), "width:120px;min-width:120px;max-width:120px;");
    assert.equal(M.sizeStyle(undefined, 40), "height:40px;");
    assert.equal(M.sizeStyle(undefined, undefined), "");
    assert.deepEqual([...M.ZOOM_LEVELS], [75, 90, 100, 125, 150]);
  });
});

describe("keyboard shortcuts", () => {
  test("Cmd or Ctrl with B, I, U, Shift+X, Z, Shift+Z, Y, F and \\; the clipboard keys are left to their events", () => {
    const k = (key, mods = {}) => M.sheetKeyAction({ key, ...mods });
    for (const mod of [{ metaKey: true }, { ctrlKey: true }]) {
      assert.equal(k("b", mod), "bold");
      assert.equal(k("i", mod), "italic");
      assert.equal(k("u", mod), "underline");
      assert.equal(k("X", { ...mod, shiftKey: true }), "strike");
      assert.equal(k("z", mod), "undo");
      assert.equal(k("Z", { ...mod, shiftKey: true }), "redo");
      assert.equal(k("y", mod), "redo");
      assert.equal(k("f", mod), "find");
      assert.equal(k("\\", mod), "clear-format");
      for (const key of ["c", "x", "v", "d", "r", "s"]) assert.equal(k(key, mod), null, key);
    }
    assert.equal(k("%", { altKey: true, shiftKey: true }), "strike", "Sheets' Alt+Shift+5");
    assert.equal(k("b"), null, "a plain letter types");
    assert.equal(k("b", { metaKey: true, altKey: true }), null);
  });

  test("menus show the platform's keys", () => {
    assert.equal(M.keyLabel("Mod+Shift+Z", true), "⌘⇧Z");
    assert.equal(M.keyLabel("Mod+Shift+Z", false), "Ctrl+Shift+Z");
    assert.equal(M.keyLabel("Mod+\\", false), "Ctrl+\\");
    assert.equal(M.keyLabel("Delete", true), "⌫");
  });
});

describe("the menus as data", () => {
  const ids = (menu) => M.SHEET_MENUS.find((m) => m.id === menu).items.filter((i) => "id" in i).map((i) => i.id);

  test("File · Edit · View · Insert · Format · Data, each with what the owner's brief lists", () => {
    assert.deepEqual(M.SHEET_MENUS.map((m) => m.label), ["File", "Edit", "View", "Insert", "Format", "Data"]);
    // Every edit saves itself: File has no Save revision or Discard edits.
    assert.deepEqual(ids("file"), ["download", "sheet-add", "sheet-rename", "sheet-delete"]);
    assert.deepEqual(ids("edit"), ["undo", "redo", "cut", "copy", "paste", "clear-values", "clear-format", "find", "find-replace"]);
    assert.deepEqual(ids("view"), ["toggle-grid", "toggle-formula", "zoom-75", "zoom-90", "zoom-100", "zoom-125", "zoom-150", "freeze-none", "freeze-row", "freeze-col", "freeze-cell"]);
    assert.deepEqual(ids("insert"), ["row-above", "row-below", "col-left", "col-right", "fn-SUM", "fn-AVERAGE", "fn-COUNT", "fn-MIN", "fn-MAX", "sheet-add"]);
    for (const id of ["dec-less", "dec-more", "fmt-auto", "fmt-text", "fmt-number", "fmt-currency", "fmt-percent", "fmt-date", "fmt-accounting", "bold", "italic", "underline", "strike", "h-left", "h-center", "h-right", "v-top", "v-center", "v-bottom", "wrap-overflow", "wrap-wrap", "clear-format"]) {
      assert.ok(ids("format").includes(id), id);
    }
    assert.deepEqual(ids("data"), ["sort-asc", "sort-desc", "filter-clear"]);
    const edit = M.SHEET_MENUS.find((m) => m.id === "edit").items;
    assert.equal(edit.find((i) => i.id === "undo").keys, "Mod+Z");
    assert.equal(edit.find((i) => i.id === "redo").keys, "Mod+Shift+Z");
    assert.equal(edit.find((i) => i.id === "find").keys, "Mod+F");
  });

  test("lines fall into sections at each rule, a group line naming its section", () => {
    const view = M.menuSections(M.SHEET_MENUS.find((m) => m.id === "view").items);
    assert.deepEqual(view.map((s) => s.label), [null, "Zoom", "Freeze"]);
    assert.deepEqual(view[1].items.map((i) => i.label), ["75%", "90%", "100%", "125%", "150%"]);
    const format = M.menuSections(M.SHEET_MENUS.find((m) => m.id === "format").items);
    assert.deepEqual(format.map((s) => s.label), ["Number", "Text", "Alignment", "Wrapping", "Cells", null]);
  });

  test("the right-click menu: clipboard, clearing, rows and columns, sorting; a head offers its own axis only", () => {
    const line = (on) => M.contextMenu(on).filter((i) => "id" in i).map((i) => i.id);
    assert.deepEqual(line("cell"), ["cut", "copy", "paste", "clear-values", "clear-format", "row-above", "row-below", "row-delete", "col-left", "col-right", "col-delete", "sort-asc", "sort-desc"]);
    // A whole column selected never offers Delete row (every row drawn would go), nor a whole row Delete column.
    assert.deepEqual(line("col"), ["cut", "copy", "paste", "clear-values", "clear-format", "col-left", "col-right", "col-delete", "sort-asc", "sort-desc"]);
    assert.deepEqual(line("row"), ["cut", "copy", "paste", "clear-values", "clear-format", "row-above", "row-below", "row-delete"]);
    assert.ok(M.menuSections(M.contextMenu("row")).every((s) => s.items.length > 0), "no empty section, no doubled rule");
  });

  test("every command a menu offers is one the editor runs", () => {
    const all = new Set([...M.SHEET_MENUS.flatMap((m) => m.items), ...M.contextMenu("cell")].filter((i) => "id" in i).map((i) => i.id));
    const body = src.slice(src.indexOf("function run(id: SheetCommand | string)"), src.indexOf("const runFromMenu"));
    for (const id of all) {
      const handled =
        body.includes(`case "${id}":`) ||
        body.includes(`cmd === "${id}"`) ||
        (id.startsWith("zoom-") && body.includes('cmd.startsWith("zoom-")')) ||
        (id.startsWith("fmt-") && body.includes('cmd.startsWith("fmt-")')) ||
        (id.startsWith("fn-") && body.includes('cmd.startsWith("fn-")')) ||
        (id.startsWith("border-") && body.includes('cmd.startsWith("border-")'));
      assert.ok(handled, `run() handles ${id}`);
    }
  });

  test("Clear formatting sets every property back: no fill, black text, General, no wrapping", () => {
    assert.deepEqual(M.CLEAR_FORMAT, { bold: false, italic: false, underline: false, strike: false, font_color: "000000", fill_color: "none", horizontal: "general", vertical: "bottom", wrap_text: false, number_format: "General" });
    assert.equal(M.valignOf({ verticalAlign: "middle" }), "center");
    assert.equal(M.valignOf(undefined), "bottom");
    assert.equal(M.wrapOf({ whiteSpace: "pre-wrap" }), true);
    assert.equal(M.wrapOf({ whiteSpace: "nowrap" }), false);
    assert.equal(M.strikeOf({ textDecoration: "underline line-through" }), true);
  });
});

describe("the view's contract", () => {
  test("a menu bar of ui-sdk menus over the toolbar, folding into a Menus button with submenus", () => {
    assert.match(src, /import \{ Menubar \} from "@ui-sdk\/solid\/menubar";/);
    assert.match(src, /<Menubar class="dlv-sheet-menubar" aria-label="Sheet menus">\s*<For each=\{SHEET_MENUS\}>/);
    assert.match(src, /<MenuTrigger class="dlv-mb-t">\{m\.label\}<\/MenuTrigger>/);
    // Narrow: one column drilled in place with a way back, never a submenu hung past the screen's edge (Step 3 V1): the
    // suite's one Menus button (FoldedMenus.tsx, held in office-menu-bars.test.mjs), in Sheets' own classes.
    assert.match(src, /<FoldedMenus\s+menus=\{SHEET_MENUS\}\s+label="Menus"\s+triggerClass="dlv-tool is-icon dlv-mb-compact"/);
    assert.doesNotMatch(src, /MenuSub(Trigger|Content)?\b/);
    // Exclusive groups are radio lines (Review 1 M5).
    assert.match(src, /<MenuRadioGroup value=\{radioValue\(run\.radio\)\} onValueChange=/);
    // Check lines show their state; shortcuts are drawn by `MenuShortcut`, the platform's keys.
    assert.match(src, /<MenuCheckboxItem class="mi dlv-mi" value=\{it\.id\} checked=\{checkedOf\(it\.id\)\}/);
    assert.match(src, /<MenuShortcut class="dlv-mi-keys">\{tail\}<\/MenuShortcut>/);
    assert.match(src, /import "\.\/sheets-parity\.css";/);
    assert.match(src, /class="dlv-office-tools dlv-sheet-tools"[^>]*\bdata-scroll-x\b/, "the toolbar stays a sideways strip layout-lint knows");
  });

  test("the toolbar's direct icons, in Sheets' order: history, number, text, colour, alignment and wrapping, data", () => {
    // No Undo and Redo of its own (Step 3 V3): the surface's bar has them, wired to its busy state, and Edit has them.
    assert.doesNotMatch(src.slice(src.indexOf('aria-label="Sheet tools"'), src.indexOf('<div class="dlv-sheet-find"')), /label="(Undo|Redo)"/);
    const labels = ["Format as currency", "Format as percent", "Decrease decimal places", "Increase decimal places", "Number format", "Bold", "Italic", "Underline", "Strikethrough", "Text colour", "Fill colour", "Align left", "Center", "Align right", "Vertical align", "Wrap text", "Sort A to Z", "Sort Z to A", "Functions"];
    let at = src.indexOf('aria-label="Sheet tools"');
    for (const l of labels) {
      const i = Math.min(...[`label="${l}"`, `aria-label="${l}"`, `label: "${l}"`].map((n) => src.indexOf(n, at)).filter((i) => i >= 0));
      assert.ok(Number.isFinite(i) && i > at, `${l} follows the tool before it`);
      at = i;
    }
    assert.match(src, /format\(\{ strike: on \}, "Strikethrough"\)/);
    assert.match(src, /format\(\{ wrap_text: on \}, "Wrapping"\)/);
    assert.match(src, /format\(\{ number_format: CURRENCY_FORMAT \}, "Currency"\)/);
    assert.match(src, /format\(\{ number_format: PERCENT_FORMAT \}, "Percent"\)/);
    assert.match(src, /quickFunctionPlan\(fn, s, \(r, c\) => cellAt\(r, c\)\?\.\[3\] === 1\)/);
    // Every glyph is the sprite's: none drawn here, never a character standing in for one.
    assert.doesNotMatch(src, /<svg\b/);
  });

  test("a right-click menu on cells and heads; heads select their row or column and drag their size", () => {
    assert.match(src, /<MenuContextTrigger\s+class="dlv-paper dlv-grid-wrap"/);
    assert.match(src, /if \(o\) aimContext\(\);/);
    assert.match(src, /data-col=\{c\}/);
    assert.match(src, /data-row=\{r\}/);
    // Native presses that stop at the edge, so a finger's long press there never opens the right-click menu (P2-5).
    assert.match(src, /ref=\{\(el: HTMLElement\) => nativePress\(el, \(e\) => startResize\("col", c, e\)\)\} onDblClick=\{\(\) => autoFit\(c\)\}/);
    assert.match(src, /ref=\{\(el: HTMLElement\) => nativePress\(el, \(e\) => startResize\("row", r, e\)\)\}/);
    assert.match(src, /class="dlv-fill-handle"[^>]*ref=\{\(el: HTMLElement\) => nativePress\(el, startFill\)\}/);
    assert.match(src, /const nativePress = \(el: HTMLElement, fn: \(e: PointerEvent\) => void\) => el\.addEventListener\("pointerdown", fn\);/);
    assert.doesNotMatch(src, /onPointerDown=\{(startFill|\(e: PointerEvent\) => startResize)/);
    // Sizes are one scoped stylesheet, never a style on every cell (Review 1 M11).
    assert.match(src, /<style>\{sizeCss\(\)\}<\/style>/);
    assert.match(src, /data-sizes=\{sizeId\}/);
    assert.doesNotMatch(src, /sizeStyle\(colW|colW\(c\)/);
    // The right-click menu follows the selection's shape, never the cell pressed (P1-1).
    assert.match(src, /\{menuBody\(contextMenu\(shape\(\), range\(\)\)\)\}/);
    assert.match(src, /STRUCTURE_ACTIONS\.filter\(\(a\) => structureAllowed\(a\.id, shape\(\)\)\)/);
    assert.match(src, /if \(!structureAllowed\(action, selShape\(s, extent\(\)\)\)\) return;/);
    assert.match(src, /r\.selectNodeContents\(el\);/, "fit measures the text itself, not its cell");
  });

  test("keys and the clipboard: shared actions, clipboard events with a Safari fallback, every edit one staged step", () => {
    assert.match(src, /const act = sheetKeyAction\(e, MAC\);/);
    // A key the grid acts on is consumed (P1-4): never also the Sidebar's ⌘\\, the surface's Find or Full screen's Esc.
    assert.match(src, /const consume = \(\) => \{\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*\};/);
    assert.match(src, /if \(act && \(act !== "find" \|\| findInput\?\.isConnected\)\) \{\s*consume\(\);\s*run\(act\);/);
    assert.match(src, /if \(e\.key === "Escape" && clip\(\)\) \{\s*\/\/[^\n]*\n\s*consume\(\);\s*setClip\(null\);/);
    assert.match(src, /onCleanup\(\(\) => \(findInput = undefined\)\);/);
    assert.match(src, /onCopy=\{\(e: ClipboardEvent\) => onClipCopy\(e, false\)\}/);
    assert.match(src, /onCut=\{\(e: ClipboardEvent\) => onClipCopy\(e, true\)\}/);
    assert.match(src, /onPaste=\{onClipPaste\}/);
    assert.match(src, /e\.clipboardData\?\.setData\("text\/plain", c\.text\)/);
    assert.match(src, /const ck = clipboardKey\(e\);\s*if \(ck\) \{\s*armClipboardKey\(ck\);/);
    // A cut or copy is stamped with the edit generation and goes stale on any edit (P1-2); a move re-points only its
    // own block's references (P1-3); a paste never lands on hidden rows (P2-2).
    assert.match(src, /cut: cut && whole, gen: editGen \}/);
    assert.match(src, /const mine = c && c\.gen === editGen && norm\(c\.text\) === norm\(text\) \? c : null;/);
    assert.match(src, /editGen\+\+;/);
    assert.match(src, /moveFormula\(v\.slice\(1\), mine\.from, dr, dc[,)]/);
    assert.match(src, /if \(plan\.some\(\(p\) => skipRow\(p\.r\)\)\) \{\s*props\.api\.say\(SHEET_WORDS\.hiddenTarget\);/);
    assert.match(src, /if \(plan\.writes\.some\(\(w\) => skipRow\(w\.r\)\)\) \{/);
    // Sort refuses rows formatted differently (P2-4), keys raw values (P2-1), keeps text as text (P2-7).
    assert.match(src, /props\.api\.say\(SHEET_WORDS\.sortFormats\)/);
    assert.match(src, /const n = Number\(k\.value\);/);
    assert.match(src, /reentryInput\(cellInput\(d\), !!d && !d\.formula && d\.type === "string"\)/);
    assert.match(src, /stage\(mine\?\.cut \? `Move to \$\{at\}` : `Paste \$\{at\}`, ops\)/);
    assert.match(src, /stage\(`Sort \$\{a1Of\(body\.r0, body\.c0, body\.r1, body\.c1\)\}`/);
    // A whole column's sort starts at its first filled cell and goes through the block (its header kept).
    assert.match(src, /if \(whole\) while \(at <= o\.r1 && kindAt\(at, col\) === "empty"\) at\+\+;/);
    // Still staged through the session only, never the engine's own writes.
    assert.doesNotMatch(src, /call\("xlsx\.(set|format|sheetOp|bookOp|undo|redo)"/);
    // The text boxes' IME guards are the four they were: the new chrome adds no text box of its own.
    // Iter 3B: Find and replace's two fields keep the guard too (Find, Replace with), and its panel's Escape (Review 2 R3).
    assert.equal(src.split("if (e.isComposing || e.keyCode === 229) return;").length - 1, 7);
  });

  test("the status bar: five figures beside the one line a screen reader hears, and the lead figure's menu", () => {
    assert.match(src, /const shownStats = \(\) => \{\s*const st = stats\(\);\s*return st && st\.count >= STATS_FROM \? st : null;/);
    assert.match(src, /statsFull\(st\(\), mm\(\)\)/);
    // Min and Max from raw values, shown only when every number came back (P2-1).
    assert.match(src, /setMm\(values\.length === st\.numericCount && values\.every\(Number\.isFinite\) \? minMax\(values\) : null\);/);
    assert.match(src, /<MenuTrigger class="dlv-sheet-stat-pick"/);
    assert.match(src, /aria-label="Selection figures"/);
  });

  test("File has no Save or Discard (every edit saves itself); Download writes the bytes as they stand", () => {
    assert.doesNotMatch(src, /new KeyboardEvent\("keydown", \{ key: "s"/);
    assert.doesNotMatch(src, /saveRevision|discardEdits|confirmDiscard\(/);
    assert.match(src, /saveFileData\(\{ data: new Blob\(\[v\.bytes/);
  });
});

describe("the stylesheet", () => {
  test("at 1024px or less and under a finger the menu bar folds into Menus; under 600px the tools a menu holds are left to it; one strip at every width", () => {
    // Iter 1.6: an iPad across (1180 or 1366px, a finger) folds it too; a mouse over a wider surface keeps the bar.
    assert.match(css, /@container dlv \(max-width:1024px\)\{\s*\.dlv-sheet-menubar\{display:none\}\s*\.dlv-sheet-tools>\.dlv-mb-compact\{display:inline-flex\}\s*\}/);
    assert.match(css, /@media \(pointer:coarse\)\{\s*\.dlv-sheet-menubar\{display:none\}\s*\.dlv-sheet-tools>\.dlv-mb-compact\{display:inline-flex\}\s*\}/);
    const narrow = css.slice(css.indexOf("@container dlv (max-width:599px){"));
    assert.match(narrow, /\.dlv-sheet-tools \.dlv-wide-only\{display:none\}/);
    // Iter 1.5: one strip that never wraps (Google Sheets' own), scrolled sideways with its ends faded (deliverables.css
    // `[data-strip]`); Number format stays at every width, outside the group a narrow strip leaves to the menus.
    assert.match(src, /class="dlv-office-tools dlv-sheet-tools" role="toolbar" aria-label="Sheet tools" data-scroll-x data-strip=""/);
    assert.doesNotMatch(src.match(/<ToolGroup label="Number" class="dlv-wide-only">[\s\S]*?<\/ToolGroup>/)[0], /dlv-sheet-numfmt/);
    // What the narrow row leaves out, a menu still runs: decimals in Format, `∑` in Insert, sorting in Data; the font
    // size's A− and A+ (Iter 2C) give way to its own list of sizes, which stays at every width.
    const wideOnly = [...src.matchAll(/<\w+\s[^>]*?dlv-wide-only[^>]*>/g)].map((m) => /\blabel="([^"]+)"/.exec(m[0])?.[1]);
    assert.deepEqual(wideOnly.sort(), ["Data", "Decrease font size", "Increase font size", "Number", "Rows and columns", "Vertical align", "Wrap text"]);
    assert.doesNotMatch(src.match(/<ToolGroup label="Font" class="dlv-sheet-fontgroup">[\s\S]*?<\/ToolGroup>/)[0], /<Menu>\s*<MenuTrigger class="dlv-tool dlv-sheet-size[^"]*dlv-wide-only/);
    const menuIds = new Set(M.SHEET_MENUS.flatMap((m) => m.items).filter((i) => "id" in i).map((i) => i.id));
    for (const id of ["fmt-currency", "fmt-percent", "dec-less", "dec-more", "v-top", "v-center", "v-bottom", "wrap-wrap", "sort-asc", "sort-desc", "fn-SUM", "row-above", "col-left"]) assert.ok(menuIds.has(id), id);
    const coarse = css.slice(css.indexOf("@media (pointer:coarse){"));
    // Under a finger the menu bar is folded into Menus: nothing sizes its words (office-menu-bars.test.mjs).
    assert.doesNotMatch(coarse, /\.dlv-mb-t\{/);
    assert.match(coarse, /\.dlv-sheet-stat-pick\{min-height:44px;min-width:44px\}/);
    // A finger's 44px filter area is the button's alone: a filtered column offers no resize edge under it.
    assert.match(coarse, /\.dlv-grid th\.has-filter \.dlv-col-rs\{display:none\}/);
    assert.match(css, /@media not \(pointer:coarse\)\{\.dlv-grid th\.has-filter \.dlv-filter-btn\{inset-inline-end:8px\}\}/);
  });

  test("gridlines off, the dashed cut mark on the range's edges, tabular figures in the menus", () => {
    assert.match(css, /\.dlv-grid\.is-nogrid td\{border-color:transparent\}/);
    for (const e of ["t", "r", "b", "l"]) assert.match(css, new RegExp(`td\\[data-clip~=${e}\\]::after`));
    assert.match(css, /\.dlv-mi-keys\{[^}]*font-variant-numeric:tabular-nums/);
    assert.doesNotMatch(css, /#[0-9a-f]{3,6}[^;}]*!important/i);
  });
});

describe("Step 4 fix round (Review 1 #31508 · Step 3 audit #31549)", () => {
  const ext = { rows: 30, cols: 8 };

  test("P1-1 · the menus follow the selection's shape; deletes say their extent; whole lines never delete the other axis", () => {
    assert.equal(M.selShape(sel(2, 1), ext), "cell");
    assert.equal(M.selShape(sel(0, 1, 29, 1), ext), "col");
    assert.equal(M.selShape(sel(0, 1, 40, 3), ext), "col", "past the rows drawn is still the whole column");
    assert.equal(M.selShape(sel(4, 0, 6, 7), ext), "row");
    assert.equal(M.selShape(sel(0, 0, 29, 7), ext), "all");
    assert.equal(M.selShape(null, ext), "cell");
    const ids = (on, s) => M.contextMenu(on, s).filter((i) => "id" in i).map((i) => i.id);
    // A cell pressed inside a whole column selected: the column's menu (no Delete row, the review's repro).
    assert.ok(!ids("col", sel(0, 1, 29, 1)).includes("row-delete"));
    assert.ok(!ids("row", sel(4, 0, 6, 7)).includes("col-delete"));
    assert.deepEqual(ids("all", sel(0, 0, 29, 7)), ["cut", "copy", "paste", "clear-values", "clear-format"]);
    const label = (on, s, id) => M.contextMenu(on, s).find((i) => i.id === id)?.label;
    assert.equal(label("cell", sel(1, 1, 9, 1), "row-delete"), "Delete rows 2 – 10");
    assert.equal(label("cell", sel(2, 1), "row-delete"), "Delete row 3");
    assert.equal(label("col", sel(0, 1, 29, 3), "col-delete"), "Delete columns B – D");
    assert.equal(label("cell", sel(2, 1), "col-delete"), "Delete column B");
    for (const [a, shape, ok] of [["row-delete", "col", false], ["col-delete", "row", false], ["row-delete", "all", false], ["col-delete", "all", false], ["row-delete", "row", true], ["col-delete", "col", true], ["row-above", "all", true], ["col-delete", "cell", true]]) {
      assert.equal(M.structureAllowed(a, shape), ok, `${a} on ${shape}`);
    }
  });

  test("P1-3 · a moved formula keeps pointing where it did; only references into the moved block follow it", () => {
    const block = sel(9, 1, 9, 1); // B10 moved
    // C2 =A2*B2 moved to D2 (the review's case): nothing it points at moved, so it is unchanged.
    assert.equal(M.moveFormula("A2*B2", sel(1, 2), 0, 1), "A2*B2");
    // A total =SUM(B2:B9) moved from B10 to B12: its range is outside the block, so it is unchanged.
    assert.equal(M.moveFormula("SUM(B2:B9)", block, 2, 0), "SUM(B2:B9)");
    // A block A1:B2 moved 3 rows down: references inside it follow ($ ones too); outside ones and other sheets stay.
    const ab = sel(0, 0, 1, 1);
    assert.equal(M.moveFormula("A1+$B$2+C1+Sheet2!A1+'My sheet'!B2", ab, 3, 0), "A4+$B$5+C1+Sheet2!A1+'My sheet'!B2");
    assert.equal(M.moveFormula("SUM(A1:B2)*2", ab, 3, 0), "SUM(A4:B5)*2", "a range wholly inside moves");
    assert.equal(M.moveFormula("SUM(A1:C3)", ab, 3, 0), "SUM(A1:C3)", "a range reaching past the block stays");
    assert.equal(M.moveFormula('"A1"&A1&LOG10(A1)', ab, 0, 2), '"A1"&C1&LOG10(C1)', "strings and function names are left alone");
    assert.equal(M.moveFormula("A1", ab, 0, 0), "A1");
  });

  test("P2-2 · a copy under a view filter shifts each formula from the row it came from", () => {
    // Copied B2, B5 (B3:B4 hidden) to D10: grid row 1 came from row index 4, not 2.
    assert.deepEqual(M.pastePlan(sel(9, 3), [["=A2"], ["=A5"]], { r: 1, c: 1, rows: [1, 4] }).map((p) => p.input), ["=C10", "=C11"]);
    assert.deepEqual(M.pastePlan(sel(9, 3), [["=A2"], ["=A5"]], { r: 1, c: 1 }).map((p) => p.input), ["=C10", "=C13"], "without the rows the shift was off");
  });

  test("P2-3 · a decimal step only where its format draws the shown text again; €, £, brackets and the like are kept", () => {
    for (const t of ["12.50 €", "€12.50", "£5.00", "(1,200)", "$1234", "12 kg", "1.5x", "$12%"]) assert.equal(M.formatFromShown(t), null, t);
    assert.equal(M.stepDecimals(null, "€12.50", 1), null);
    assert.equal(M.stepDecimals(null, "(1,200)", -1), null);
    assert.equal(M.formatFromShown("-$5"), '"$"#,##0');
    assert.equal(M.formatFromShown("$500.5"), '"$"#,##0.0');
    assert.equal(M.formatFromShown("1234"), "0");
    assert.equal(M.formatFromShown("1.23E+04"), "0.00E+00");
    assert.equal(M.stepDecimals(null, "$1,200.00", 1), '"$"#,##0.000');
    // Leading zeros are a code's, not a figure's (Review 2 minor): `007` and `00.5` have no format to step.
    for (const t of ["007", "00.5", "$012"]) assert.equal(M.formatFromShown(t), null, t);
    assert.equal(M.formatFromShown("0.5"), "0.0", "one zero before the point is a figure");
  });

  test("P2-7 · a text that would read as something else keeps being text when written back", () => {
    for (const t of ["007", "TRUE", "false", "1e5", "-5", "=x", ".5"]) assert.equal(M.reentryInput(t, true), `'${t}`, t);
    assert.equal(M.reentryInput("Gulf", true), "Gulf");
    // A text that starts with `'` keeps it (the input reader takes one `'` as "text"): it is written with two.
    assert.equal(M.reentryInput("'007", true), "''007");
    assert.equal(M.reentryInput("'quoted", true), "''quoted");
    assert.equal(M.reentryInput("'quoted", false), "'quoted", "never for a number or a formula");
    assert.equal(M.reentryInput("007", false), "007", "a number stays a number");
    assert.equal(M.reentryInput("=SUM(A1:A3)", false), "=SUM(A1:A3)", "a formula stays a formula");
    assert.equal(M.reentryInput("", true), "");
  });

  test("M3 · shortcuts by physical key on other layouts; Alt+Shift+5 strikes only off a Mac", () => {
    assert.equal(M.sheetKeyAction({ key: "и", code: "KeyB", ctrlKey: true }), "bold", "Cyrillic layout");
    assert.equal(M.sheetKeyAction({ key: "ζ", code: "KeyZ", metaKey: true }), "undo", "Greek layout");
    assert.equal(M.sheetKeyAction({ key: "ё", code: "Backslash", ctrlKey: true }), "clear-format");
    assert.equal(M.sheetKeyAction({ key: "[", code: "Digit5", altKey: true, shiftKey: true }, true), null, "⌥⇧5 types on a Mac");
    assert.equal(M.sheetKeyAction({ key: "%", code: "Digit5", altKey: true, shiftKey: true }, false), "strike");
    assert.equal(M.clipboardKey({ key: "с", code: "KeyC", ctrlKey: true }), "c");
    assert.equal(M.clipboardKey({ key: "v", metaKey: true }), "v");
    assert.equal(M.clipboardKey({ key: "v", metaKey: true, shiftKey: true }), null);
    assert.equal(M.clipboardKey({ key: "v" }), null);
  });

  test("M5 · exclusive groups are radio runs: Zoom, horizontal and vertical alignment, wrapping", () => {
    const view = M.menuSections(M.SHEET_MENUS.find((m) => m.id === "view").items);
    assert.deepEqual(M.radioRuns(view[1].items).map((r) => [r.radio, r.items.length]), [["zoom", 5]]);
    assert.deepEqual(M.radioRuns(view[2].items).map((r) => [r.radio, r.items.length]), [["freeze", 4]]);
    const format = M.menuSections(M.SHEET_MENUS.find((m) => m.id === "format").items);
    const align = format.find((x) => x.label === "Alignment");
    assert.deepEqual(M.radioRuns(align.items).map((r) => [r.radio, r.items.length]), [["h", 3], ["v", 3]]);
    assert.deepEqual(M.radioRuns(format.find((x) => x.label === "Wrapping").items).map((r) => r.radio), ["wrap"]);
    assert.deepEqual(M.radioRuns(format.find((x) => x.label === "Text").items).map((r) => r.radio), [null, null, null, null], "toggles stay checkboxes");
  });

  test("Step 3 V2 · every sheet menu fits the screen; Iter 1.6: the grid's paper meets the scroller's edges", () => {
    // The room its placement leaves (unified.css `--u-pop-room`: ui-sdk's `--available-height`, never past the window).
    assert.match(css, /\.dlv-mb-pop\{[^}]*max-block-size:var\(--u-pop-room,calc\(var\(--app-h,100dvh\) - 16px\)\);[^}]*overflow-y:auto;overscroll-behavior:contain\}/);
    assert.match(src, /<MenuContent class="pop upop dlv-menu dlv-mb-pop dlv-ctx-pop"/, "the right-click menu is clamped too");
    assert.match(css, /\.dlv-mb-drill\{max-inline-size:calc\(100vw - 16px\)\}/);
    assert.match(css, /\.dlv-office-sheet \.dlv-grid-wrap\.dlv-paper\{background:var\(--dlv-paper,var\(--u-panel\)\)\}/);
    assert.match(css, /\.dlv-office-sheet \.dlv-grid\{background:var\(--dlv-paper\)/);
    // M1: the grid's colours are named once; no raw hex past that line.
    const hex = css.split("\n").filter((l) => /#[0-9a-f]{3,6}\b/i.test(l));
    assert.equal(hex.length, 1, hex.join("\n"));
    assert.match(hex[0], /^\.dlv-office-sheet\{--sheet-freeze:[^;]+;--sheet-accent:/);
  });
});

describe("Extra Round 1 (Review 2 #31945)", () => {
  test("P1-R1 · a move onto another sheet keeps what it left behind pointing at the sheet it was on", () => {
    // Cut D1 (=SUM(A1:A10)) on Sheet1, pasted at D1 on Sheet2: the range was not moved, so it names Sheet1.
    assert.equal(M.moveFormula("SUM(A1:A10)", sel(0, 3), 0, 0, "Sheet1"), "SUM(Sheet1!A1:A10)");
    // A name that needs quoting: spaces and an apostrophe (doubled).
    assert.equal(M.moveFormula("A1*2", sel(0, 3), 0, 0, "Q4's Plan"), "'Q4''s Plan'!A1*2");
    // Inside and outside the block at once: B1 moved with it (unqualified, translated), A1 stayed on Sheet1.
    assert.equal(M.moveFormula("A1+B1", sel(0, 1, 0, 2), 4, 0, "Sheet1"), "Sheet1!A1+B5");
    assert.equal(M.moveFormula("SUM(B1:C1)", sel(0, 1, 0, 2), 4, 0, "Sheet1"), "SUM(B5:C5)", "a range wholly inside moves");
    assert.equal(M.moveFormula("SUM(A1:C1)", sel(0, 1, 0, 2), 4, 0, "Sheet1"), "SUM(Sheet1!A1:C1)", "a range part inside stays, on its sheet");
    // Already on a sheet: left as it is.
    assert.equal(M.moveFormula("Sheet3!A1+'My sheet'!B2", sel(0, 3), 0, 0, "Sheet1"), "Sheet3!A1+'My sheet'!B2");
    // Same sheet: unchanged behaviour (no qualifier).
    assert.equal(M.moveFormula("A1+B1", sel(0, 1, 0, 2), 4, 0), "A1+B5");
    // Names that read as a cell (Q4), a number first or R1C1 are quoted.
    assert.equal(M.sheetRef("Sheet1"), "Sheet1");
    assert.equal(M.sheetRef("Q4"), "'Q4'");
    assert.equal(M.sheetRef("2026"), "'2026'");
    assert.equal(M.sheetRef("R1C1"), "'R1C1'");
    assert.equal(M.sheetRef("O'Brien"), "'O''Brien'");
    assert.equal(M.sheetRef("الميزانية"), "'الميزانية'");
    assert.match(src, /moveFormula\(v\.slice\(1\), mine\.from, dr, dc, mine\.sheet !== name \? mine\.sheet : undefined\)/);
  });
});

describe("Extra Round 2 (Review 3 #32101)", () => {
  test("P1-R1 residual · whole columns and rows left behind name the source sheet on a cross-sheet move", () => {
    const d1 = sel(0, 3); // cut D1 on Sheet1, pasted at D1 on Sheet2
    assert.equal(M.moveFormula("SUM(A:A)", d1, 0, 0, "Sheet1"), "SUM(Sheet1!A:A)");
    assert.equal(M.moveFormula('COUNTIF($B:$B,"x")', d1, 0, 0, "Sheet1"), 'COUNTIF(Sheet1!$B:$B,"x")');
    assert.equal(M.moveFormula("SUM($2:$5)", d1, 0, 0, "Sheet1"), "SUM(Sheet1!$2:$5)");
    assert.equal(M.moveFormula("VLOOKUP(A2,A:C,2,0)", d1, 0, 0, "Sheet1"), "VLOOKUP(Sheet1!A2,Sheet1!A:C,2,0)");
    assert.equal(M.moveFormula("Sheet2!A:A+Sheet2!1:1+'My sheet'!B:B", d1, 0, 0, "Sheet1"), "Sheet2!A:A+Sheet2!1:1+'My sheet'!B:B", "already on a sheet");
    assert.equal(M.moveFormula("SUM(A:A)", d1, 0, 1), "SUM(A:A)", "same sheet: unchanged");
    assert.equal(M.moveFormula("SUM(1:1)*2", d1, 0, 0, "Q4's Plan"), "SUM('Q4''s Plan'!1:1)*2");
    assert.equal(M.moveFormula('"A:A"&LOG10(A1)', d1, 0, 0, "Sheet1"), '"A:A"&LOG10(Sheet1!A1)', "text and functions are left alone");
  });

  test("minor · R and C alone (R1C1 references) are quoted as sheet names", () => {
    for (const n of ["R", "C", "r", "RC", "R2", "C3", "R1C"]) assert.equal(M.sheetRef(n), `'${n}'`, n);
    assert.equal(M.sheetRef("Rates"), "Rates");
    assert.equal(M.sheetRef("Cash"), "Cash");
  });
});

// ------------------------------------------------------------------------------- Iter 2C · Sheets 1E ops wiring

describe("Iter 2C · the file's own look read back (the projection's keys)", () => {
  test("a cell's fill, borders and vertical alignment are drawn from the projection's own names", () => {
    const css = { background: "#FFF2CC", borderTop: "1px solid #000000", borderBottom: "2px solid #1F2937", alignItems: "center", fontFamily: '"Arial", "Liberation Sans", Arimo, sans-serif', fontSize: "14pt" };
    const out = SM.cellStyle(css);
    assert.equal(out["background-color"], "#FFF2CC", "a fill is a colour (Review 1 M3)");
    assert.equal(out.background, undefined, "never the shorthand, which takes images");
    assert.equal(out["--cb-t"], "1px solid #000000", "edges as custom properties the cell's ::before draws");
    assert.equal(out["--cb-b"], "2px solid #1F2937");
    assert.equal(out["border-top"], undefined, "never a collapsed border that a neighbour's gridline would beat");
    assert.equal(out["vertical-align"], "middle");
    assert.equal(out["font-family"], '"Arial", "Liberation Sans", Arimo, sans-serif');
    assert.equal(out["font-size"], "14pt");
    assert.equal(SM.cellStyle({ alignItems: "flex-start" })["vertical-align"], "top");
    assert.equal(SM.cellStyle({ alignItems: "flex-end" })["vertical-align"], "bottom");
    assert.equal(SM.cellStyle({ background: "url(javascript:x)" })["background-color"], undefined, "never a url()");
    for (const bad of ['image-set("x" 1x)', "linear-gradient(90deg, #000, #fff)", "red", "#12345"]) assert.equal(SM.cellStyle({ background: bad })["background-color"], undefined, bad);
    assert.equal(SM.cellStyle({ background: "rgb(255, 217, 102)" })["background-color"], "rgb(255, 217, 102)");
  });

  test("the toolbar reads the same: fill, vertical alignment, borders, the font (else the workbook's default)", () => {
    assert.equal(M.fillOf({ background: "#FFF2CC" }), "#fff2cc");
    assert.equal(M.fillOf({ backgroundColor: "#abc" }), "#aabbcc", "an older format's key still reads");
    assert.equal(M.fillOf({ background: "linear-gradient(90deg, #000, #fff)" }), null, "a gradient is no one colour");
    assert.equal(M.fillOf(undefined), null);
    assert.equal(M.valignOfFile({ alignItems: "flex-start" }), "top");
    assert.equal(M.valignOfFile({ alignItems: "center" }), "center");
    assert.equal(M.valignOfFile({ alignItems: "flex-end" }), "bottom");
    assert.equal(M.valignOfFile({ verticalAlign: "middle" }), "center");
    assert.equal(M.valignOfFile(undefined), "bottom");
    assert.deepEqual(M.bordersOf({ borderTop: "1px solid #000", borderLeft: "none" }), { top: true, right: false, bottom: false, left: false });
    assert.equal(M.fontNameOf('"Times New Roman", "Liberation Serif", Tinos, serif'), "Times New Roman");
    assert.equal(M.fontNameOf("Carlito, sans-serif"), "Carlito");
    assert.equal(M.fontNameOf(""), null);
    assert.equal(M.fontPtOf("14pt"), 14);
    assert.equal(M.fontPtOf("16px"), 12);
    assert.equal(M.fontPtOf("x"), null);
    const base = { fontFamily: '"Calibri", Carlito, sans-serif', fontSize: "11pt" };
    assert.deepEqual(M.cellFont(undefined, base), { family: "Calibri", sizePt: 11 });
    assert.deepEqual(M.cellFont({ fontFamily: '"Arial", sans-serif' }, base), { family: "Arial", sizePt: 11 });
    assert.deepEqual(M.cellFont({ fontSize: "18pt" }, base), { family: "Calibri", sizePt: 18 });
  });

  test("font sizes: the engine's 1 to 409 points to a half point; A+ and A− step the list", () => {
    assert.equal(M.sheetFontPt("12"), 12);
    assert.equal(M.sheetFontPt("10.3pt"), 10.5);
    assert.equal(M.sheetFontPt(0), null);
    assert.equal(M.sheetFontPt(410), null);
    assert.equal(M.sheetFontPt("big"), null);
    assert.equal(M.stepSheetFont(11, 1), 12);
    assert.equal(M.stepSheetFont(11, -1), 10);
    assert.equal(M.stepSheetFont(13, 1), 14);
    assert.equal(M.stepSheetFont(null, 1), 12, "a cell with no size steps from 11");
    assert.equal(M.stepSheetFont(72, 1), 73);
    assert.equal(M.stepSheetFont(8, -1), 7);
    assert.deepEqual([...OF.OFFICE_FONT_CHOICES], ["Aptos", "Aptos Display", "Arial", "Calibri", "Cambria", "Courier New", "Times New Roman"]);
    for (const f of OF.OFFICE_FONT_CHOICES) assert.ok(OF.OFFICE_FONT_FAMILIES.has(f.toLowerCase()), `${f} has a twin in the pack`);
  });
});

describe("Iter 2C · borders, sizes, merges, panes and Delete sheet as ops", () => {
  test("Borders: All and None are one op on the range; Outer its four sides; Top and Bottom one side; the weight kept", () => {
    const st = (range, border) => ({ op: "xlsx_set_cell_style", sheet: { name: "Data" }, range, style: { border } });
    assert.deepEqual(M.borderOps("Data", sel(1, 1, 3, 2), "all"), [st("B2:C4", { style: "thin" })]);
    assert.deepEqual(M.borderOps("Data", sel(3, 2, 1, 1), "none"), [st("B2:C4", { style: "none" })], "corners in any order");
    assert.deepEqual(M.borderOps("Data", sel(1, 1, 3, 2), "top", "medium"), [st("B2:C2", { top: true, style: "medium" })]);
    assert.deepEqual(M.borderOps("Data", sel(1, 1, 3, 2), "bottom"), [st("B4:C4", { bottom: true, style: "thin" })]);
    assert.deepEqual(M.borderOps("Data", sel(1, 1, 3, 2), "outer"), [st("B2:C2", { top: true, style: "thin" }), st("B4:C4", { bottom: true, style: "thin" }), st("B2:B4", { left: true, style: "thin" }), st("C2:C4", { right: true, style: "thin" })]);
    assert.deepEqual(M.borderOps("Data", sel(0, 0), "outer").map((o) => o.range), ["A1", "A1", "A1", "A1"], "one cell: its four sides");
    assert.deepEqual(M.BORDER_PRESETS.map((b) => b.id), ["all", "outer", "top", "bottom", "none"]);
  });

  test("column widths and row heights: px ↔ the file's characters and points round-trip to the pixel", () => {
    assert.equal(M.colWidthPx(9.140625), 64, "Excel's default column");
    assert.equal(M.colWidthChars(64), 9.140625);
    for (const px of [24, 48, 64, 72, 100, 137, 240, 480, 960]) assert.equal(M.colWidthPx(M.colWidthChars(px)), px, `${px}px`);
    assert.ok(M.colWidthChars(5000) <= 255, "the engine's 255");
    for (const px of [18, 20, 24, 30, 34, 61, 400]) assert.equal(M.rowHeightPx(M.rowHeightPt(px)), px, `${px}px`);
    assert.equal(M.rowHeightPt(20), 15, "Excel's default row");
    assert.ok(M.rowHeightPt(1000) <= 409, "the engine's 409");
    assert.deepEqual(M.colWidthOps("Data", 2, 100), [{ op: "xlsx_set_col_width", sheet: { name: "Data" }, col: "C", width: M.colWidthChars(100) }]);
    assert.deepEqual(M.rowHeightOps("Data", 4, 40), [{ op: "xlsx_set_row_height", sheet: { name: "Data" }, row: 5, height: 30 }]);
    assert.deepEqual(M.colWidthOps("Data", 2, Number.NaN), []);
    const sizes = M.fileSizes({ col_widths: [{ min: 2, max: 3, width: 20 }, { min: 5, max: 5, width: 9, hidden: true }, { min: 60, max: 16384, width: 12 }], row_heights: [{ row: 1, height: 30 }] }, 64);
    assert.deepEqual([...sizes.cols.keys()], [1, 2, 59, 60, 61, 62, 63], "a span widens each column up to the grid's most; a hidden one keeps the grid's");
    assert.equal(sizes.cols.get(1), M.colWidthPx(20));
    assert.deepEqual([...sizes.rows], [[0, 40]]);
    assert.equal(M.fileSizes(null, 64).cols.size, 0);
  });

  test("Merge: two cells or more merge; a selection meeting a merged range unmerges it; one cell alone does nothing", () => {
    const merges = M.mergesOf({ merged_ranges: ["B2:D3", "$F$1:$F$4", "bad", "A1"] });
    assert.deepEqual(merges, [sel(1, 1, 2, 3), sel(0, 5, 3, 5)], "unreadable and one-cell ranges left out");
    assert.deepEqual(M.mergeOps("Data", sel(0, 0, 0, 1), merges), { label: "Merge cells", ops: [{ op: "xlsx_merge_cells", sheet: { name: "Data" }, range: "A1:B1" }], unmerge: false });
    assert.deepEqual(M.mergeOps("Data", sel(2, 2), merges), { label: "Unmerge cells", ops: [{ op: "xlsx_unmerge_cells", sheet: { name: "Data" }, range: "C3" }], unmerge: true });
    assert.equal(M.mergeOps("Data", sel(7, 7), merges), null);
    assert.equal(M.mergeOps("Data", null, merges), null);
    assert.deepEqual(M.mergesMet(sel(3, 3, 0, 0), merges), [merges[0]]);
    assert.deepEqual(M.growToMerges(sel(2, 3, 2, 5), merges), sel(0, 1, 3, 5), "a press grows to every merge it meets, again and again");
    const lay = M.mergeLayout(merges, { rows: 3, cols: 10 });
    assert.deepEqual(lay.spans.get("1:1"), { rows: 2, cols: 3 });
    assert.deepEqual(lay.spans.get("0:5"), { rows: 3, cols: 1 }, "cut to the grid drawn");
    assert.ok(lay.covered.has("2:3") && lay.covered.has("2:5") && !lay.covered.has("1:1") && !lay.covered.has("3:5"));
  });

  test("Freeze: the top row, the first column, up to the active cell, or none; nothing when it would change nothing", () => {
    const fp = (rows, cols) => [{ op: "xlsx_set_freeze_panes", sheet: { name: "Data" }, rows, cols }];
    const none = { rows: 0, cols: 0 };
    assert.deepEqual(M.freezeOps("Data", "freeze-row", null, none), fp(1, 0));
    assert.deepEqual(M.freezeOps("Data", "freeze-col", null, none), fp(0, 1));
    assert.deepEqual(M.freezeOps("Data", "freeze-cell", { r: 2, c: 1 }, none), fp(2, 1));
    assert.deepEqual(M.freezeOps("Data", "freeze-cell", { r: 0, c: 0 }, none), [], "A1 freezes nothing");
    assert.deepEqual(M.freezeOps("Data", "freeze-none", null, { rows: 2, cols: 1 }), fp(0, 0));
    assert.deepEqual(M.freezeOps("Data", "freeze-row", null, { rows: 1, cols: 0 }), [], "already so");
    assert.deepEqual(M.freezeOf({ freeze_panes: { rows: 1, cols: 2 } }), { rows: 1, cols: 2 });
    assert.deepEqual(M.freezeOf({ freeze_panes: null }), none);
    assert.equal(M.freezeChoiceOf(none), "freeze-none");
    assert.equal(M.freezeChoiceOf({ rows: 1, cols: 0 }), "freeze-row");
    assert.equal(M.freezeChoiceOf({ rows: 0, cols: 1 }), "freeze-col");
    assert.equal(M.freezeChoiceOf({ rows: 3, cols: 2 }), "freeze-cell");
    assert.deepEqual(M.freezeOffsets({ rows: 2, cols: 2 }, { w: 40, h: 24 }, (r) => [24, 30][r], (c) => [72, 100][c]), { tops: [24, 48], lefts: [40, 112] });
  });

  test("Delete sheet: never the workbook's last shown sheet", () => {
    assert.deepEqual(M.deleteSheetOps("Q4", 2), [{ op: "xlsx_delete_sheet", sheet: { name: "Q4" } }]);
    assert.deepEqual(M.deleteSheetOps("Q4", 1), []);
  });
});

describe("Iter 2C · the editor's source and stylesheet", () => {
  test("the file's facts come from the session's inspection, read again after every edit", () => {
    assert.match(src, /props\.api\.view\(\)\.inspection\.workbook\?\.sheets\.find\(\(x\) => x\.name === name\)/);
    assert.match(src, /const sheetSizes = createMemo\(\(\) => \{\s*const file = fileSizes\(facts\(\), GRID_COLS_MOST\);/);
    assert.match(src, /setBaseFont\(\(info\.xlsx\.baseFont/);
    assert.match(src, /fillOf\(selCss\(\)\) \?\? "#ffffff"/, "the fill tool reads the projection's fill");
    assert.doesNotMatch(src, /selCss\(\)\?\.backgroundColor/);
    assert.match(src, /const valign = \(\) => valignOfFile\(selCss\(\)\);/);
  });

  test("a drag or a fit is staged as the file's size, and let go once staged", () => {
    assert.match(src, /function commitSize\(kind: "col" \| "row", i: number\)/);
    assert.match(src, /const ops = kind === "col" \? colWidthOps\(name, i, px\) : rowHeightOps\(name, i, px\);/);
    assert.match(src, /if \(ok\) setSize\(kind, i, null, name\);/);
    assert.match(src, /setSize\("col", c, autoFitWidth\(widths\)\);\s*commitSize\("col", c\);/);
    assert.match(src, /td\[data-cell\$=":\$\{c\}"\]:not\(\[colspan\]\)/, "a merged cell spanning columns is never held to one column's width");
  });

  test("merged cells span; the cells they cover are not drawn; a press selects the whole merge", () => {
    assert.match(src, /<Show when=\{!mergeGrid\(\)\.covered\.has\(`\$\{r\}:\$\{c\}`\)\}>/);
    assert.match(src, /rowspan=\{span\(\) && span\(\)!\.rows > 1 \? span\(\)!\.rows : undefined\}/);
    assert.match(src, /colspan=\{span\(\) && span\(\)!\.cols > 1 \? span\(\)!\.cols : undefined\}/);
    assert.match(src, /void pick\(grown\(\{ r0: r, c0: c, r1: r, c1: c \}\)\);/);
  });

  test("frozen panes stick at their measured offsets, a rule where they meet; the toolbar's new tools", () => {
    assert.match(src, /setFreezeAt\(\{\s*\.\.\.freezeOffsets\(f, head,/);
    assert.match(src, /position:sticky;top:\$\{y\}px/);
    assert.match(src, /position:sticky;left:\$\{x\}px/);
    assert.match(src, /const rule = "linear-gradient\(var\(--sheet-freeze\),var\(--sheet-freeze\)\)";/);
    assert.match(src, /background-image:var\(--_x,none\),var\(--_y,none\),none;background-position:100% 0,0 100%,0 0;background-size:\$\{deep\}px 100%,100% \$\{deep\}px,auto;background-repeat:no-repeat;background-origin:border-box/);
    // The rule is one line, not a stitch a cell: it runs on over the line each cell ends on, under that cell's outline and
    // the file's borders, down the last frozen column, along the last frozen row, by the cell on both and by the merges
    // that end on either.
    assert.match(src, /\$\{cells\}\{overflow:visible\}\$\{cells\}:not\(\[data-clip\]\)::after\{content:"";position:absolute;z-index:-1;display:var\(--_on,block\);/);
    assert.equal(src.match(/out \+= onward\(/g)?.length, 4);
    // Each line is a cell's own, in its own box (itm_01MAFXBAX1QYATACXENWGC5BV2, Review 1 P1-2): collapsed, the table's
    // lines stay behind as its cells stick, and one drawn past a cell's box is lost at some zooms.
    assert.match(src, /\$\{at\}\{isolation:isolate;border-collapse:separate;border-spacing:0\}\$\{at\} :is\(th,td\)\{border-width:0 1px 1px 0\}/);
    // Iter 3B (Iter 2C R3): one rule a merge, from freezeMergeRules (the panes' merges as freezeMerges reads them).
    assert.match(src, /of freezeMergeRules\(merges, \{ rows: lastRow \+ 1, cols: lefts\.length \}\)\)/, "merges against the panes (Review 1 P2-3), to the last row a filter leaves drawn");
    // Where a frozen row and column meet: the cell's own rule names its row too, as the row's (`tr[data-r]>td`) does, or
    // it weighs less and never applies. Those cells are over every other cell, a merge of any height too (P1-1).
    assert.match(src, /\$\{at\} tr\[data-r="\$\{r\}"\]>td\[data-cell="\$\{r\}:\$\{c\}"\]\{z-index:\$\{Z\.both\}\}/);
    // What lies over what among merges that cross the panes' edges: "frozen panes under every merge and border", below.
    // The cells before a merge leave its own left border in sight in every row they are over it (Review 2 P2-1): each row
    // it spans where they are frozen columns' cells, the frozen rows elsewhere. With Gridlines off a filled one's fill
    // ends there too (Review 2 M1).
    assert.match(src, /if \(own\["--cb-l"\] && c0 > 0\) for \(let r = r0; r <= Math\.min\(m\.r1, c0 <= lastCol \? extent\(\)\.rows - 1 : lastRow\); r\+\+\) if \(!off\.has\(r\)\) clear\(r, c0 - 1, "right", m\);/);
    // A merge leaves its side clear only where it would cover that border (Review 3 P2-1: the line went from the whole side).
    assert.match(src, /if \(by && \(n\.r0 !== n\.r1 \|\| n\.c0 !== n\.c1\) && !over\(n, by\)\) return;/);
    assert.match(src, /\.is-nogrid tr\[data-r="\$\{r\}"\]>td\[data-cell="\$\{r\}:\$\{c\}"\]\[data-cell\]\$\{fill \? "" : '\[aria-selected="true"\]'\}\{border-image:\$\{one \? `linear-gradient\(\$\{fill\},\$\{fill\}\) \$\{open\.right \? "0 0 1 0" : "0 1 0 0"\}` : "none"\};background-clip:padding-box\}/);
    // The line's width is read with the padding as a browser lays it out (cut to 1/64px), or it is short at 90%.
    assert.match(src, /const pad = \(px: number\) => Math\.floor\(px \* z \* 64 \+ 1e-6\) \/ 64;/);
    // A formula's references are drawn with the panes' rule, never in its place or under it (P2-1).
    assert.match(src, /\{--_on:none;--_ref:\$\{l\.join\(","\)\};box-shadow:var\(--_ref\),var\(--_lx,0 0 transparent\),var\(--_ly,0 0 transparent\)\}/);
    assert.match(css, /\.dlv-office-sheet \.dlv-grid td\{line-height:max\(18px,1\.3em\)\}/, "a larger font is never clipped");
    assert.match(css, /\.dlv-office-sheet\{--sheet-freeze:#A9AFA6;--sheet-accent:/);
    assert.match(css, /\.dlv-office-sheet \.dlv-grid td\[style\*="--cb-"\]::before\{content:"";position:absolute;inset:-1px;[^}]*border-top:var\(--cb-t,0 none\)/);
    for (const l of ["Font size", "Decrease font size", "Increase font size", "Borders"]) assert.match(src, new RegExp(`aria-label="${l}"`), l);
    assert.match(src, /aria-label=\{selFont\(\)\.family \? `Font, \$\{selFont\(\)\.family!\}` : "Font"\}/);
    assert.match(src, /aria-label=\{mergedHere\(\) \? "Unmerge cells" : "Merge cells"\}/);
    assert.match(src, /<MenuItem class="mi dlv-mi" value="sheet-delete" disabled=\{!enabledOf\("sheet-delete"\)\}>/);
    assert.match(src, /case "sheet-delete":\s*return editable\(\) && sheets\(\)\.length > 1;/);
  });

  test("hygiene: no boolean draggable or spellcheck, :hover behind (hover:hover), focus rings only on :focus-visible", () => {
    assert.doesNotMatch(src, /(draggable|spellcheck)=\{(true|false)\}/);
    for (const line of css.split("\n")) if (line.includes(":hover")) assert.match(line, /@media \(hover:hover\)/, line);
    for (const m of css.matchAll(/([^{}]*):focus(?!-visible)[^{]*\{/g)) assert.fail(`a focus ring off :focus-visible: ${m[0]}`);
    assert.doesNotMatch(css, /\.is-primary[^{]*\{[^}]*color:(?!var\(--u-on-button\))/);
  });
});

describe("Iter 2C Step 4 (Review 1 #37536)", () => {
  test("P2-1 · merges laid out over the rows drawn: a hidden row is left out of the span; a hidden top-left row draws no merge", () => {
    const merges = [sel(0, 0, 2, 0), sel(4, 1, 6, 2)];
    const hide = new Set([1, 4]);
    const shown = (r) => !hide.has(r);
    const lay = M.mergeLayout(merges, { rows: 10, cols: 5 }, shown);
    assert.deepEqual(lay.spans.get("0:0"), { rows: 2, cols: 1 }, "rows 1 and 3 drawn of A1:A3, row 2 hidden");
    assert.ok(lay.covered.has("2:0") && !lay.covered.has("1:0"), "a hidden row's cell is not drawn anyway, never counted");
    assert.equal(lay.spans.get("4:1"), undefined, "B5:C7 with row 5 hidden: drawn as its own cells");
    assert.ok(!lay.covered.has("5:1") && !lay.covered.has("6:2"));
    assert.deepEqual(M.drawnMerges(merges, shown), [merges[0]]);
    assert.deepEqual(M.mergeLayout(merges, { rows: 10, cols: 5 }).spans.get("4:1"), { rows: 3, cols: 2 }, "no filter: as before");
  });

  test("P2-2 · keys move off a merge from its far side and land on a merge as a whole, never on a covered cell", () => {
    const merges = [sel(2, 1, 3, 2)]; // B3:C4
    const ext = { rows: 20, cols: 10 };
    assert.deepEqual(M.stepTarget({ r: 2, c: 0 }, 0, 1, merges, ext), sel(2, 1, 3, 2), "Right from A3 lands on B3:C4");
    assert.deepEqual(M.stepTarget({ r: 2, c: 1 }, 0, 1, merges, ext), sel(2, 3), "Right from the merge leaves past C");
    assert.deepEqual(M.stepTarget({ r: 2, c: 1 }, 1, 0, merges, ext), sel(4, 1), "Down (Enter) from the merge leaves past row 4");
    assert.deepEqual(M.stepTarget({ r: 4, c: 2 }, -1, 0, merges, ext), sel(2, 1, 3, 2), "Up from C5 lands on the merge, at its top-left");
    assert.deepEqual(M.stepTarget({ r: 2, c: 3 }, 0, -1, merges, ext), sel(2, 1, 3, 2), "Left (Shift+Tab) from D3 lands on it");
    assert.deepEqual(M.stepTarget({ r: 0, c: 0 }, -1, 0, merges, ext), sel(0, 0), "held at the grid's edge");
    assert.deepEqual(M.stepTarget({ r: 0, c: 0 }, 1, 0, [], ext, (r) => r === 1 || r === 2), sel(3, 0), "hidden rows stepped over");
    assert.deepEqual(M.mergeAt(merges, 3, 2), merges[0]);
    assert.equal(M.mergeAt(merges, 4, 2), null);
    assert.match(src, /const t = stepTarget\(\{ r: s\.r0, c: s\.c0 \}, dr, dc, liveMerges\(\), extent\(\), skipRow\);/);
  });

  test("P2-3 · merges against frozen panes: past them they scroll on that axis; wholly inside, they stick and carry the rule", () => {
    const f = { rows: 2, cols: 2 };
    const title = sel(0, 0, 0, 4); // A1:E1, past the frozen columns
    const tall = sel(1, 3, 4, 3); // D2:D5, past the frozen rows
    const inside = sel(0, 0, 0, 1); // A1:B1, wholly inside both frozen columns
    const corner = sel(0, 0, 1, 0); // A1:A2, ends on the last frozen row
    const fm = M.freezeMerges([title, tall, inside, corner], f);
    assert.deepEqual(fm.looseLeft, [title]);
    assert.deepEqual(fm.looseTop, [tall]);
    assert.deepEqual(fm.ruleRight, [inside]);
    assert.deepEqual(fm.ruleBottom, [corner]);
    assert.deepEqual(M.freezeMerges([title], { rows: 0, cols: 0 }), { looseTop: [], looseLeft: [], ruleBottom: [], ruleRight: [] });
  });

  test("P2-4 · Delete sheet takes the deleted sheet's selection, view filter, Find, list rule and figures with it", () => {
    const body = src.slice(src.indexOf("const deleteSheet = () => {"), src.indexOf("// ------------------------------------------------------------------------------------------------- sheets"));
    for (const reset of ["setSel(null);", "setFound(null);", "setViewFilter([]);", "setScan({ rows: [], to: 0 });", "setRule(null);", "setStats(null);"]) assert.ok(body.includes(reset), reset);
    assert.ok(body.indexOf("setViewFilter([]);") < body.indexOf("void stage("), "reset before the redraw the stage brings");
  });

  test("P2-5 · a tap's jitter on an edge writes nothing; a drag writes once its rounded size changes", () => {
    assert.equal(M.resizeCommits(72, 72.4, 1), false, "under the slop");
    assert.equal(M.resizeCommits(72, 72.4, 4), false, "past the slop, the same rounded size");
    assert.equal(M.resizeCommits(72, 80, 8), true);
    assert.equal(M.resizeCommits(72, 64, -8), true);
    assert.match(src, /if \(Math\.abs\(travel\) < RESIZE_SLOP_PX\) return;/);
    assert.match(src, /if \(resizeCommits\(base, now, travel\)\) commitSize\(kind, i\);\s*else setSize\(kind, i, had \?\? null\);/);
  });

  test("M2 · Freeze › Up to active cell uses the anchor, as the menu line's enabled state does", () => {
    // The active cell: a Shift stretch's anchor where a merge pushed the range's first corner aside (#42862 Review 2 P2-2).
    assert.match(src, /const ops = freezeOps\(sheet\(\)\.name, choice, activeAt\(\), frozen\(\)\);/);
    assert.match(src, /case "freeze-cell":\s*return editable\(\) && \(\(a\) => !!a && \(a\.r > 0 \|\| a\.c > 0\)\)\(activeAt\(\)\);/);
  });

  test("P1-1 · a bordered cell lets its edges out of its box; its text stays clipped by its own", () => {
    assert.match(css, /\.dlv-office-sheet \.dlv-grid td\[style\*="--cb-"\]\{overflow:visible\}/);
  });
});

// The panes' stylesheet itself, made by the source's own `freezeCss` on sheets described here (itm_01MAQE606A8R6FQHBPFWZ2W6EN,
// waves/active #73303). What it draws is read off pictures by webkit-qa/freeze-layouts.mjs, on hundreds more.
describe("frozen panes under every merge and border", async () => {
  const { liftFreeze } = await import("./freeze-css-lib.mjs");
  const { css: make } = await liftFreeze();
  const LINE = "1px solid #000000";
  const all = (line) => ({ "--cb-t": line, "--cb-r": line, "--cb-b": line, "--cb-l": line });
  const at = (name) => {
    const [a, b = a] = name.split(":").map((k) => [k.charCodeAt(0) - 65, Number(k.slice(1)) - 1]);
    return { r0: a[1], c0: a[0], r1: b[1], c1: b[0] };
  };
  const panes = (rows, cols, plain, lined, line = LINE, more = {}) => {
    const merges = [...plain, ...lined].map(at).filter((m) => m.r0 !== m.r1 || m.c0 !== m.c1);
    const measured = { tops: Array.from({ length: rows }, (_, r) => 24 * (r + 1)), lefts: Array.from({ length: cols }, (_, c) => 40 + 72 * c), line: 1, rule: 2, medium: 2 };
    return make({ merges, styles: [{}, all(line)], at: new Map(lined.map(at).map((m) => [`${m.r0}:${m.c0}`, 1])), frozen: { rows, cols }, measured, ...more });
  };
  const cell = (key) => `tr[data-r="${key.split(":")[0]}"]>td[data-cell="${key}"]`;
  /** Whether a cell leaves its line on that side clear for the border of the cell past it. */
  const clear = (css, key, side) => css.includes(`${cell(key)}:not([style*="--cb-${side[0]}"]){border-${side}-color:transparent}`);
  /** The level a rule of the sheet gives, the last to give one. */
  const z = (css, sel) => Number([...css.matchAll(new RegExp(`${sel.replace(/[$[\]():.*+>"=^]/g, "\\$&")}\\{[^}]*?z-index:(\\d+)`, "g"))].at(-1)?.[1]);
  const column = (c) => `td[data-cell$=":${c}"]`;
  const row = (r) => `tr[data-r="${r}"]>td`;

  test("a border below or beside a raised cell stays in sight with nothing scrolled (Review 4's three)", () => {
    const below = panes(3, 2, ["A2:A7", "A9:B9"], ["B10"]);
    assert.ok(clear(below, "8:0", "bottom"), "A9:B9 leaves its foot clear for B10's top border");
    const over = panes(4, 3, ["A2:A7"], ["B1:E4", "A9:B9"]);
    assert.ok(clear(over, "7:0", "bottom"), "A8 leaves its foot clear for A9:B9's top border");
    // B2:B6 is over what stands beside it in the frozen rows, whose gridline lay on its right border.
    const shared = panes(3, 2, ["B1:F1", "A1:A8"], ["B2:B6"]);
    assert.ok(z(shared, cell("1:1")) > z(shared, row(1)) && z(shared, cell("1:1")) > z(shared, row(2)));
    // Row 1 leaves its foot clear for B2:B9's top border and row 2 leads with the gridline: never over A1's own border.
    const under = panes(3, 2, ["B1:F1"], ["A1", "B2:B9"]);
    assert.ok(under.includes(`${row(0)}:not([rowspan]):not([style*="--cb-b"]){border-bottom-color:transparent}`));
    assert.ok(under.includes(`${cell("1:0")}{--_ly:0 0 transparent}`), "A2 draws no gridline over A1's bottom border");
  });

  test("one order for titles and tall merges: a title over the columns under it, under those before it, its row with it", () => {
    const shared = panes(3, 2, ["B1:F1", "A1:A8"], ["B2:B6"]);
    const [a, title, b, rest, both] = [z(shared, column(0)), z(shared, row(0)), z(shared, column(1)), z(shared, row(1)), z(shared, cell("1:0"))];
    assert.ok(a > title && title > b && b > rest, `column A ${a}, row 1 ${title}, column B ${b}, row 2 ${rest}`);
    const over = panes(3, 2, ["A1:F1", "A2:A9"], []);
    assert.ok(z(over, row(0)) > z(over, column(0)) && z(over, column(0)) > z(over, row(1)), "a title over a tall merge");
    // D1:G2 is in the title's row and in the one under it: over column A's cells (their values showed in row 1), under A2:A9.
    const partly = panes(3, 2, ["A1:C1", "A2:A9", "D1:G2"], []);
    const [t, half, cells] = [z(partly, cell("1:0")), z(partly, cell("0:3")), z(partly, column(0))];
    assert.ok(t > half && half > cells, `A2:A9 ${t}, D1:G2 ${half}, column A's cells ${cells}`);
    assert.ok(Number.isNaN(both) || both > a);
  });

  test("every level stays over a fill handle (3) and under a function's hint (20), however many titles there are", () => {
    const many = panes(9, 9, [...Array.from({ length: 8 }, (_, i) => `${String.fromCharCode(65 + i)}${i + 1}:K${i + 1}`), ...Array.from({ length: 8 }, (_, i) => `${String.fromCharCode(65 + i)}${i + 2}:${String.fromCharCode(65 + i)}14`)], []);
    for (const css of [many, panes(1, 1, [], []), panes(3, 2, ["A1:F1", "A2:A9"], [])]) {
      const levels = [...css.matchAll(/z-index:(\d+)/g)].map((m) => Number(m[1])).filter((n) => n > 1);
      assert.ok(Math.min(...levels) > 3 && Math.max(...levels) < 20, levels.join());
      const heads = ["thead th.dlv-corner", "thead th", "tbody th"].map((s) => Number(new RegExp(`${s}\\{z-index:(\\d+)`).exec(css)[1]));
      assert.ok(heads[0] > heads[1] && heads[1] > heads[2] && levels.filter((n) => n >= heads[2]).length >= 3, "the corner, the column heads, the row heads");
    }
  });

  test("a title's left border holds as other rows come up beside it; the lines left clear close once the grid has scrolled", () => {
    const css = panes(4, 2, ["A4:A7"], ["B1:E4"]);
    const A = `${column(0)}:not([colspan])`;
    assert.ok(css.includes(`${A}:not([style*="--cb-r"]){border-right-color:transparent}`), "every cell of column A, not rows 1 to 4 alone");
    assert.ok(css.includes(`[data-scrolled-x] ${cell("0:0")}:not([style*="--cb-r"]){border-right-color:var(--sheet-seam)}`), "closed in its own rows as it scrolls across from under them");
    assert.ok(!css.includes(`[data-scrolled-x] ${A}:not`), "never down the column: column B's own borders stay beside it");
    const edge = panes(1, 1, [], []);
    assert.ok(edge.includes(`[data-scrolled-x] ${column(0)}:not([style*="--cb-r"]){border-right-color:var(--sheet-seam)}`));
    assert.ok(edge.includes(`[data-scrolled-y] ${row(0)}:not([style*="--cb-b"]){border-bottom-color:var(--sheet-seam)}`));
    assert.match(src, /wrap\.addEventListener\("scroll", mark, \{ passive: true \}\);\s*return \(\) => wrap\.removeEventListener\("scroll", mark\);/);
    // A1, with no border past it, draws its own lines: row 1's borders scrolled past under them.
    assert.ok(edge.includes(`${cell("0:0")}:not([style*="--cb-b"]){border-bottom-color:var(--sheet-seam)}`));
  });

  test("D2 · a medium border lies half in the next cell here too, whole in its own where the next one's ground would hide it", () => {
    const css = panes(2, 2, [], ["A1", "B1"], "2px solid #000000");
    for (const [k, side] of [["r", "right"], ["b", "bottom"]]) assert.ok(css.includes(`td:is([style*="--cb-${k}:2px"],[style*="--cb-${k}: 2px"])::before{${side}:-2.002px}`), side);
    assert.ok(css.includes(`${cell("0:0")}::before{bottom:-1.002px}`), "A1: 2px shared with B1, whole over A2, which has none");
    assert.ok(css.includes(`${cell("0:1")}::before{bottom:-1.002px}`), "B1, on the panes' edge: over C1 as it scrolls under");
    assert.ok(css.includes('td[data-cell^="0:"]::before{top:0}') && css.includes('td[data-cell$=":0"]::before{left:0}'), "row 1's top and column A's left inside the cell");
    // Its width as drawn: 1.5px at 75% and 2x is cut to whole device pixels.
    const small = panes(2, 2, [], ["A1", "B1"], "2px solid #000000", { measured: { tops: [24, 48], lefts: [40, 112], line: 0.6667, rule: 2, medium: 2 } });
    assert.ok(small.includes("::before{right:-2.002px}"));
    assert.match(src, /medium: Math\.max\(1, Math\.floor\(2 \* unit \+ 1e-6\)\) \/ unit,/);
  });

  // itm_01MAZZRMCXVZ6Y13MQJJX8HHS1: the paper's own colour, painted over half of each corner, broke the border beside it.
  test("gridlines off, a cell with no fill keeps its lines off the corner a border goes through; a fill takes its one side there as an image", () => {
    const styles = [{}, { "--cb-l": LINE }, { "background-color": "#E8EEF7" }];
    const css = panes(1, 1, [], [], LINE, { styles, at: new Map([["1:1", 1], ["2:1", 1], ["2:0", 2]]), gridlines: false });
    const off = (key, more = "") => `.is-nogrid ${cell(key)}[data-cell]${more}{`;
    assert.ok(!css.includes(off("1:0")) && css.includes(`${off("1:0", '[aria-selected="true"]')}border-image:none;background-clip:padding-box}`), "A2: only as it is picked, for its tint");
    assert.ok(css.includes(`${off("2:0")}border-image:linear-gradient(#E8EEF7,#E8EEF7) 0 0 1 0;background-clip:padding-box}`), "A3, filled: its foot in its fill, its right clear for B3's border");
  });

  test("the ring's white line is as wide as a zoom draws a line, never under 1px; a frozen cell's fill handle ends on its own line", () => {
    const at = (line, rows = 1, cols = 1) => panes(rows, cols, [], [], LINE, { measured: { tops: [24].slice(0, rows), lefts: [40].slice(0, cols), line, rule: 2, medium: 2 } });
    assert.ok(at(1.3333).includes("{--_ln:-1.3353px;--_md:-2.002px;--_rm:1.3353px;--_rx:1.3353}"), "75% at 1x: a whole device pixel");
    assert.ok(at(0.6667).includes("{--_ln:-0.6687px;--_md:-2.002px;--_rm:1.002px;--_rx:1.002}"), "75% at 2x");
    const own = /\{position:sticky;(?:top|left):[\d.]+px;z-index:\d+;--_fh:var\(--_ln\);--_fs:6px\}/g;
    assert.deepEqual([at(1), at(1, 1, 0), at(1, 0, 1)].map((css) => css.match(own)?.length), [2, 1, 1], "frozen rows' cells and frozen columns'");
  });

  test("with nothing frozen the panes' order is not worked out: no merge is read; and it is worked out anew with the file's styles", () => {
    const unread = new Proxy([], { get: () => assert.fail("a merge read") });
    assert.equal(make({ merges: unread, frozen: { rows: 0, cols: 0 }, measured: { tops: [], lefts: [], line: 1, rule: 2, medium: 2 } }), "");
    assert.equal(make({ merges: unread, frozen: { rows: 0, cols: 0 }, measured: { tops: [], lefts: [], line: 1 / 0.9, rule: 2, medium: 2 }, sizeId: "s1" }), '.dlv-grid[data-sizes="s1"]{--_rm:1.1131px;--_rx:1.1131}', "zoomed out at 1x, the ring's white line alone: a whole device pixel");
    // By a style's number, which an edit may give another.
    assert.match(src, /const \[book, looks\] = \[styles\(\), new Map<number, Record<string, string>>\(\)\];/);
  });

  test("a sheet with no merge keeps to a rule a pane, a row or a column, whatever its size", () => {
    const at = new Map(Array.from({ length: 400 * 12 }, (_, i) => [`${Math.floor(i / 12)}:${i % 12}`, 1]));
    const t = performance.now();
    const css = panes(1, 1, [], [], LINE, { at, extent: { rows: 400, cols: 18 } });
    assert.ok(css.length < 8000, `${css.length} characters`);
    assert.ok(performance.now() - t < 400);
  });
});

// The ring's sides as the source's own `ringAt` gives them (itm_01MB0HXFVNMW06C47J5V9A7MDT): a side stands 1px in from its line
// where a frozen cell lies over it and draws there. webkit-qa/freeze-layouts.mjs --rings reads the ring itself off pictures.
describe("the selection's ring beside the frozen panes", async () => {
  const { liftFreeze } = await import("./freeze-css-lib.mjs");
  const { ring } = await liftFreeze();
  const LINE = "1px solid #000000";
  const at = (name) => {
    const [a, b = a] = name.split(":").map((k) => [k.charCodeAt(0) - 65, Number(k.slice(1)) - 1]);
    return { r0: a[1], c0: a[0], r1: b[1], c1: b[0] };
  };
  /** The sides (`t r b l`) that stand in from their line. */
  const inside = (rows, cols, pick, { merges = [], edges = [], line = LINE, ...more } = {}) => {
    const cells = new Map(), styles = [{}];
    for (const [range, side] of edges) {
      const m = at(range), i = styles.push({ [`--cb-${side}`]: line }) - 1;
      for (let r = m.r0; r <= m.r1; r++) for (let c = m.c0; c <= m.c1; c++) cells.set(`${r}:${c}`, i);
    }
    const measured = { tops: Array.from({ length: rows }, (_, r) => 24 * (r + 1)), lefts: Array.from({ length: cols }, (_, c) => 40 + 72 * c), line: 1, rule: 2, medium: 2 };
    const got = ring({ merges: merges.map(at), styles, at: cells, frozen: { rows, cols }, measured, sel: at(pick), ...more });
    return ["t", "r", "b", "l"].filter((k) => [...got.values()].some((v) => v?.split(" ").includes(`i${k}`) && v.split(" ").includes(k))).join("");
  };

  test("beside a border that ends on it, in a frozen row or column lying over it; on its gridline past one that does not", () => {
    const header = { edges: [["A1:G1", "b"]] };
    assert.equal(inside(1, 0, "B1:C7", header), "tr", "D1's line ends on the ring's right; A1, before B1, lies under it");
    assert.equal(inside(1, 0, "B3:C7", header), "", "clear of the header");
    assert.equal(inside(0, 1, "A2:F8", { edges: [["A1:A9", "r"]] }), "bl", "A9's line ends on its foot; A1's, on its top, lies under A2's piece of the ring");
    assert.equal(inside(0, 0, "B1:C7", header), "t", "no panes: the ring is over every border");
  });

  test("round a merge over the panes' edge, whose frozen neighbour above or before it draws the line between them", () => {
    assert.equal(inside(0, 1, "A4:B6", { merges: ["A4:B6"] }), "tl");
    assert.equal(inside(2, 0, "B2:C4", { merges: ["B2:C4"] }), "tl");
    assert.equal(inside(0, 1, "B4:C6", { merges: ["B4:C6"] }), "", "wholly past the panes");
  });

  test("where two sides meet across from a cell in both panes, which draws both its lines over them: the top stands in", () => {
    assert.equal(inside(1, 1, "B2"), "t");
    assert.equal(inside(2, 2, "C3:D5"), "t");
    assert.equal(inside(1, 1, "C3:D4"), "", "in the main pane alone");
    assert.equal(inside(1, 0, "B2:C3"), "", "A1 leaves its foot clear, its corner with it");
  });

  test("right to left, in a frozen row, at its left end, whose line is the next cell's; the borders are on their own sides still", () => {
    assert.equal(inside(1, 0, "B1:D1", { rtl: true }), "tr");
    assert.equal(inside(1, 0, "B1:D1"), "t");
    assert.equal(inside(1, 0, "B3:D4", { rtl: true }), "", "past the panes");
    assert.equal(inside(0, 0, "B2:D4", { rtl: true, edges: [["B2:D4", "l"]] }), "r", "a left border is at the range's end");
    assert.equal(ring({ frozen: { rows: 1, cols: 0 }, measured: { tops: [24], lefts: [], line: 1, rule: 2, medium: 2 }, sel: at("B1:D1"), active: { r: 0, c: 2 }, rtl: true }).get("0:2"), "t it ir b at", "the active cell's own left line too");
  });
});
