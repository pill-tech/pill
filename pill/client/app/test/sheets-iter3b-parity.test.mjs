// Spreadsheets Iter 3B (Track 3C): the fill handle's series of names, its formats and its refusal over merged cells; Find
// and replace (one cell, every cell, case, the whole cell, formulas, this sheet or all); a formula's references picked
// from the grid (a press, a drag) and outlined, and its functions hinted; Iter 2C's residuals R1-R3. With no page: the
// model's pure functions. On the real engine (the prebuilt `pill_office_wasm_bg.wasm`, through the editor's own edit
// session): a fill's formulas, series and formats and a Replace all, each one undo step. In the app (CHROME set, the hub
// built): a formula and a month series dragged with the fill handle and recalculated (IronCalc), Find and replace from
// Ctrl+Shift+H with Replace all undone in one, Match case and Entire cell, a reference picked by a press and a drag, the
// function hint taken with Tab, and Find and replace in a phone's top bar held sideways (932×430) and upright
// (390×844). With ITER3B_SHOTS=<folder> (or `1`, the system's tmp), the 4-layer gate's pictures: Desktop
// 1440×900, iPad Landscape 1180×820 and Portrait 834×1194 and Phone 390×844 (a finger), Dark and Light.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { inflateRawSync } from "node:zlib";
import { loadMany } from "./ts.mjs";
import { asEnglish, englishWords } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const WASM = resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const src = asEnglish(readFileSync(resolve(OFFICE, "SpreadsheetEditor.tsx"), "utf8"), { tr: "" });
const css = readFileSync(resolve(OFFICE, "css/sheet.css"), "utf8");

const [W, JR, S, O, M] = await loadMany([
  "deliverables/office/wasmClient",
  "deliverables/office/opJournal",
  "deliverables/office/editSession",
  "deliverables/office/officeOps",
  "deliverables/office/sheetEditorModel",
]);

const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const sel = (r0, c0, r1 = r0, c1 = c0) => ({ r0, c0, r1, c1 });
const grid = (rows) => (r, c) => rows[r]?.[c] ?? "";

// ------------------------------------------------------------------------------------------------- no page

describe("Iter 3B · the fill handle", () => {
  test("weekdays and months go on as a series, in their form and case; one name steps by one", () => {
    const at = (vals, n) => Array.from({ length: n }, (_, k) => M.namedSeries(vals).at(k + 1));
    assert.deepEqual(at(["Mon", "Tue"], 3), ["Wed", "Thu", "Fri"]);
    assert.deepEqual(at(["Jan", "Feb"], 2), ["Mar", "Apr"]);
    assert.deepEqual(at(["Friday"], 3), ["Saturday", "Sunday", "Monday"], "one name, long, wraps the week");
    assert.deepEqual(at(["MON", "WED"], 2), ["FRI", "SUN"], "its own step, its case");
    assert.deepEqual(at(["nov", "dec"], 2), ["jan", "feb"], "the year wraps");
    assert.deepEqual(at(["May"], 1), ["Jun"], "May is short and long at once: the short list");
    // Mixed forms (Review 1 M8): the form the names last say, May saying neither.
    assert.deepEqual(at(["May", "June"], 2), ["July", "August"], "May, June: long, as June says");
    assert.deepEqual(at(["June", "May"], 1), ["April"], "June, May (back one): long, as June says");
    assert.deepEqual(at(["Jan", "February"], 1), ["March"], "short then long: the last says long");
    assert.deepEqual(at(["January", "Feb"], 1), ["Mar"], "long then short: the last says short");
    assert.deepEqual(at(["Monday", "Tue"], 2), ["Wed", "Thu"]);
    assert.deepEqual(at(["Sat", "Sunday"], 2), ["Monday", "Tuesday"], "the week wraps in the long form");
    assert.deepEqual(at(["april", "MAY"], 1), ["JUNE"], "the last name's case; April's form");
    assert.deepEqual(at(["APRIL", "may"], 1), ["june"]);
    assert.equal(M.namedSeries(["Mon", "Mar"]), null, "a weekday and a month are no series");
    assert.equal(M.namedSeries(["Mon", "Wed", "Thu"]), null, "an uneven step is copied, not guessed");
    assert.equal(M.namedSeries(["Monkey"]), null);
  });

  test("fillPlan: numbers by their step, names by theirs, Alt counts one number up, formulas move their relative references", () => {
    const g = grid([
      ["1", "Jan", "=SUM(A1:B1)", "10", "=$A$1+$A1+A$1+'Q1 Data'!B2:C5", '=IF(A1="A1",B1,0)', "7"],
      ["2", "Feb", "", "20", "", "", ""],
    ]);
    const down = (c, to, rows = 2, opts) => M.fillPlan(sel(0, c, rows - 1, c), sel(0, c, to, c), g, new Set(), opts).map((p) => p.input);
    assert.deepEqual(down(0, 4), ["3", "4", "5"]);
    assert.deepEqual(down(3, 3), ["30", "40"]);
    assert.deepEqual(down(1, 3), ["Mar", "Apr"]);
    assert.deepEqual(down(2, 2, 1), ["=SUM(A2:B2)", "=SUM(A3:B3)"]);
    assert.deepEqual(down(4, 1, 1), ["=$A$1+$A2+A$1+'Q1 Data'!B3:C6"], "anchors kept; the sheet's name kept, its relative range moved (as Excel fills)");
    assert.deepEqual(down(5, 1, 1), ['=IF(A2="A1",B2,0)'], "text in quotes untouched");
    assert.deepEqual(down(6, 2, 1), ["7", "7"], "one number is copied");
    assert.deepEqual(down(6, 2, 1, { increment: true }), ["8", "9"], "with Alt (Option) it counts up");
  });

  test("a fill copies its source's look: the projection's format as a cell style; a plain source clears", () => {
    const st = M.styleFromCss({ fontWeight: 700, fontStyle: "italic", textDecoration: "underline line-through", color: "#1F2937", background: "#FFD966", textAlign: "right", alignItems: "center", whiteSpace: "pre-wrap", fontFamily: '"Arial", "Liberation Sans", Arimo, sans-serif', fontSize: "14pt", borderTop: "2px solid #000000", borderBottom: "2px solid #000000" }, '"$"#,##0.00');
    assert.deepEqual(st, {
      bold: true,
      italic: true,
      underline: true,
      strike: true,
      font_color: "1F2937",
      fill_color: "FFD966",
      horizontal: "right",
      vertical: "center",
      wrap_text: true,
      number_format: '"$"#,##0.00',
      font_family: "Arial",
      font_size: 14,
      border: { top: true, right: false, bottom: true, left: false, style: "medium", color: "000000" },
    });
    assert.deepEqual(M.styleFromCss({}, undefined), { bold: false, italic: false, underline: false, strike: false, font_color: "000000", fill_color: "none", horizontal: "general", vertical: "bottom", wrap_text: false, number_format: "General", border: { style: "none" } });
  });

  test("Review 1 M2a · a source in the workbook's default font writes that font, never leaving the target's own", () => {
    const base = { fontFamily: '"Calibri", Carlito, sans-serif', fontSize: "11pt" };
    const plain = M.styleFromCss({}, undefined, base);
    assert.equal(plain.font_family, "Calibri");
    assert.equal(plain.font_size, 11);
    const own = M.styleFromCss({ fontFamily: "Georgia", fontSize: "14pt" }, undefined, base);
    assert.equal(own.font_family, "Georgia", "its own font first");
    assert.equal(own.font_size, 14);
    const sized = M.styleFromCss({ fontSize: "18px" }, undefined, base);
    assert.deepEqual([sized.font_family, sized.font_size], ["Calibri", 13.5], "its own size, the default family");
    assert.equal(M.styleFromCss({}, undefined, {}).font_family, undefined, "no default named: none written");
    assert.match(src, /styleFromCss\(css, formats\(\)\[a\.idx\], baseFont\(\)\)/, "the fill passes the workbook's default font");
  });

  test("Review 1 M2b · dashed edges stay dashed; edges of another colour or weight keep their own, each line an op", () => {
    assert.deepEqual(M.edgeLine("1px dashed #C00000"), { style: "dashed", color: "C00000" });
    assert.deepEqual(M.edgeLine("1px dotted #000000"), { style: "dashed", color: "000000" }, "dotted reads as the engine's dashed");
    assert.deepEqual(M.edgeLine("2px solid #1F4E79"), { style: "medium", color: "1F4E79" });
    assert.deepEqual(M.edgeLine("1px solid"), { style: "thin" });
    assert.deepEqual(M.bordersFromCss({ borderTop: "1px dashed #C00000", borderBottom: "1px dashed #C00000" }), [{ style: "dashed", color: "C00000", top: true, bottom: true, right: false, left: false }]);
    assert.deepEqual(
      M.bordersFromCss({ borderTop: "2px solid #000000", borderRight: "1px dashed #C00000", borderBottom: "2px solid #000000", borderLeft: "1px solid #1F4E79" }),
      [
        { style: "medium", color: "000000", top: true, bottom: true },
        { style: "dashed", color: "C00000", right: true },
        { style: "thin", color: "1F4E79", left: true },
      ],
      "three lines: three ops, every edge named once",
    );
    assert.deepEqual(M.bordersFromCss({ borderLeft: "1px solid #000000" }), [{ style: "thin", color: "000000", left: true, top: false, right: false, bottom: false }], "the edges not drawn are cleared");
    assert.deepEqual(M.bordersFromCss({}), [{ style: "none" }]);
    assert.deepEqual(M.styleFromCss({ borderTop: "1px dashed #C00000", borderLeft: "1px solid #000000" }, undefined).border, { style: "dashed", color: "C00000", top: true, right: false, bottom: false }, "the style's own border is the first line (the left its own op)");
    assert.match(src, /for \(const border of bordersFromCss\(css\)\.slice\(1\)\) ops\.push\(\.\.\.cellStyleOps\(name, range, \{ border \}\)\);/, "the further lines go in ops of their own");
  });

  test("a fill that meets a merged range is refused; a merge inside the source is the source's own", () => {
    const merges = [sel(4, 0, 5, 1)];
    assert.deepEqual(M.fillMeetsMerges(sel(0, 0), sel(0, 0, 6, 0), merges), merges);
    assert.deepEqual(M.fillMeetsMerges(sel(0, 0), sel(0, 0, 3, 0), merges), []);
    assert.deepEqual(M.fillMeetsMerges(sel(4, 0, 5, 1), sel(4, 0, 9, 1), merges), [], "the source's own merge");
    assert.match(src, /if \(fillMeetsMerges\(s, t, merges\(\)\)\.length > 0\) \{\s*props\.api\.say\(SHEET_WORDS\.fillMerged\);/);
    assert.match(src, /const end = \(ev: PointerEvent\) => \{[\s\S]*?runFill\(from, t, \{ increment: ev\.altKey \|\| \(!MAC && ev\.ctrlKey\) \}\)/);
    assert.match(src, /const range = a1Of\(a\.r, a\.c, b\.r, b\.c\);\s*const css = styles\(\)\[a\.idx\];[\s\S]{0,400}?ops\.push\(\.\.\.cellStyleOps\(name, range, styleFromCss\(css, formats\(\)\[a\.idx\], baseFont\(\)\)\)\);/, "formats in the same stage: one undo step");
    assert.match(src, /class="dlv-fill-handle" aria-hidden="true"/, "the fill handle as drawn since PO-2B (its 44px finger target in sheet-po2b.css)");
    assert.match(src, /"dlv-ss-fill-preview": previewHere\(\)/);
  });
});

describe("Iter 3B · the fill handle · Review 1", () => {
  test("P2-1 · a text source fills as text: 007, TRUE and =A1 held as text stay text", () => {
    assert.match(src, /\.then\(\(d\) => void inputs\.set\(`\$\{r\}:\$\{c\}`, reentryInput\(cellInput\(d\), !!d && !d\.formula && d\.type === "string"\)\)\),/);
    const plan = M.fillPlan(sel(0, 0, 2, 0), sel(0, 0, 4, 0), grid([["'007"], ["'TRUE"], ["'=A1"]]), new Set());
    assert.deepEqual(plan.map((p) => p.input), ["'007", "'TRUE"], "copied as held: text");
  });

  test("M2c · a formatted fill past the edit session's cap is refused as a fill's limit; M3 · Ctrl counts up off a Mac", () => {
    assert.match(src, /if \(ops\.length > SESSION_MOST_OPS\) \{\s*props\.api\.say\(`Fill limit · \$\{MAX_FILL_CELLS\.toLocaleString\("en-US"\)\} cells`\);/);
    assert.match(src, /void runFill\(from, t, \{ increment: ev\.altKey \|\| \(!MAC && ev\.ctrlKey\) \}\)/);
  });
});

describe("Iter 3B · Find and replace", () => {
  const o = (x = {}) => ({ matchCase: false, whole: false, formulas: false, ...x });
  test("replaceInput: every occurrence, case as asked, the whole cell when asked; formulas only with Formulas on", () => {
    assert.equal(M.replaceInput("Levant office", "levant", "Levantine", o()), "Levantine office");
    assert.equal(M.replaceInput("Levant office", "levant", "X", o({ matchCase: true })), null);
    assert.equal(M.replaceInput("a-a-A", "a", "b", o()), "b-b-b");
    assert.equal(M.replaceInput("a-a-A", "a", "b", o({ matchCase: true })), "b-b-A");
    assert.equal(M.replaceInput("Gulf", "Gul", "X", o({ whole: true })), null);
    assert.equal(M.replaceInput("gulf", "GULF", "Gulf", o({ whole: true })), "Gulf");
    assert.equal(M.replaceInput("=SUM(B3:D3)", "B3", "B4", o()), null, "a formula shows its result: kept");
    assert.equal(M.replaceInput("=SUM(B3:D3)", "B3", "B4", o({ formulas: true })), "=SUM(B4:D3)");
    assert.equal(M.replaceInput("120", "12", "45", o()), "450", "typed again: a number stays one");
    assert.equal(M.replaceInput("x.y", ".", "-", o()), "x-y", "the query is text, never a pattern");
    assert.equal(M.replaceInput("$5", "$", "€", o()), "€5", "`$` in a query or its replacement is itself");
  });

  test("Ctrl/Cmd+Shift+H (Ctrl+H off a Mac) and Edit › Find and replace open it", () => {
    assert.equal(M.sheetKeyAction({ key: "H", ctrlKey: true, shiftKey: true }), "find-replace");
    assert.equal(M.sheetKeyAction({ key: "h", metaKey: true, shiftKey: true }, true), "find-replace");
    assert.equal(M.sheetKeyAction({ key: "h", ctrlKey: true }), "find-replace");
    assert.equal(M.sheetKeyAction({ key: "h", metaKey: true }, true), null, "Cmd+H hides the app on a Mac");
    const edit = M.SHEET_MENUS.find((m) => m.id === "edit").items;
    assert.deepEqual(edit.find((i) => i.id === "find-replace"), { id: "find-replace", label: "Find and replace", keys: "Mod+Shift+H" });
    assert.match(src, /case "find-replace":\s*return openFindReplace\(\);/);
  });

  test("the panel: Find with its counter, Prev and Next, Replace and Replace all, its options and scope; one undo step", () => {
    for (const l of ["Find", "Previous match", "Next match", "Close find and replace", "Replace with", "Match case", "Entire cell", "Formulas"]) assert.match(src, new RegExp(`aria-label="${l}"`), l);
    assert.match(src, /role="radiogroup" aria-label="Search in"/);
    assert.match(src, /\{ id: "sheet", label: "This sheet" \}, \{ id: "all", label: "All sheets" \}/);
    assert.match(src, /return \(await stage\(label, ops\)\) \? \{ cells, skipped \} : none;/, "every replacement staged at once");
    assert.match(src, /const n = await replaceIn\(got\.matches, "Replace all", got\.complete\);/);
    assert.match(src, /find: fo,\s*only,/, "the options and This sheet reach the engine's own find");
    assert.match(src, /const fo = untrack\(frOpen\) \? untrack\(frOpts\) : undefined;/);
    assert.match(src, /const only = untrack\(frOpen\) && untrack\(frScope\) === "sheet" \? untrack\(active\) : undefined;/);
  });

  test("Review 1 P2-1 · a text held as text stays text when replaced: never a number, a TRUE or a live formula", () => {
    assert.equal(M.replaceInput("'02134", "021", "022", o()), "'02234", "text 02134 stays text, not 2234");
    assert.equal(M.replaceInput("'000451", "45", "46", o()), "'000461");
    assert.equal(M.replaceInput("'=A1", "A1", "B1", o()), "'=B1", "literal =A1 with Formulas off: text, never a formula");
    assert.equal(M.replaceInput("'=A1", "A1", "B1", o({ formulas: true })), "'=B1", "a text is no formula with Formulas on either");
    assert.equal(M.replaceInput("''quoted", "q", "Q", o()), "''Quoted", "a text that starts with ' keeps it");
    assert.equal(M.replaceInput("'007", "007", "008", o({ whole: true })), "'008", "the whole-cell path too");
    assert.equal(M.replaceInput("'TRUE", "true", "FALSE", o({ whole: true })), "'FALSE");
    assert.equal(M.replaceInput("'007", "7", "x", o()), "00x", "a text no longer read as anything else needs no '");
    assert.equal(M.replaceInput("abc", "abc", "123", o({ whole: true })), "123", "a plain text is typed again as ever");
  });

  test("Review 1 P2-2 · a cell shown otherwise than it holds (a date, a percent) is skipped, never rewritten", () => {
    assert.equal(M.shownDiffers("45717", "2025-03-01"), true, "a date's serial is not what Find matched");
    assert.equal(M.shownDiffers("0.5", "50%"), true);
    assert.equal(M.shownDiffers("120", "120"), false, "a number shown as typed");
    assert.equal(M.shownDiffers("'02134", "02134"), false, "a text, its ' aside");
    assert.equal(M.shownDiffers("''quoted", "'quoted"), false);
    assert.equal(M.shownDiffers("=SUM(B2:D2)", "405"), false, "a formula is Replace's own call");
    assert.equal(M.shownDiffers("45717", undefined), false, "no shown text said: as typed");
    const body = src.slice(src.indexOf("async function replaceIn("), src.indexOf("/** Replace all:"));
    assert.match(body, /const kept = keptFor\(input, m\.text, inView && m\.sheet === here \? cellAt\(m\.r, m\.c\)\?\.\[1\] : undefined\);\s*if \(kept \|\| input === null\) \{\s*skip\(kept \?\? "unread"\);/);
    assert.match(body, /if \(input\.startsWith\("="\) && input\.length > 1 && !opts\.formulas\) skip\("formula"\);/);
    assert.match(body, /const said = skipped \? SHEET_WORDS\.replaceSkipped\(skipped, SKIP_ORDER\.filter\(\(w\) => why\.has\(w\)\)\) : SHEET_WORDS\.replacedNone;/);
    assert.match(src, /replaceSkipped: \(n: number, why: readonly SkipWhy\[\]\): string => `Replace · \$\{skippedWord\(n\)\} · \$\{why\.map\(\(w\) => tr\(`deliverables\.sheet\.why\.\$\{w\}`\)\)\.join\(" · "\)\}`/);
    assert.match(src, /const skippedWord = \(n: number\): string => `\$\{n\.toLocaleString\("en-US"\)\} skipped`;/);
    assert.match(src, /replaced: \(n: number, skipped = 0\): string => \[`Replaced · \$\{cellsWord\(n\)\}`, \.\.\.\(skipped \? \[skippedWord\(skipped\)\] : \[\]\)\]\.join\(" · "\)/);
    // The engine's own match text reaches Replace.
    assert.match(asEnglish(readFileSync(resolve(OFFICE, "sheetEditorModel.ts"), "utf8"), { tr: "" }), /\.\.\.\(typeof m\.text === "string" \? \{ text: m\.text \} : \{\}\)/);
  });

  test("Review 2 nit · a skipped cell is said by its cause: formatted, formula, changed since found, unreadable", () => {
    assert.equal(M.keptFor(null, "Gulf"), "unread", "another sheet's cell not read");
    assert.equal(M.keptFor("45717", "2025-03-01"), "formatted", "a date's serial");
    assert.equal(M.keptFor("0.5", "50%"), "formatted");
    assert.equal(M.keptFor("-1.5e3", "(1,500)"), "formatted");
    assert.equal(M.keptFor("Gulf West", "Gulf"), "changed", "a text edited since the search");
    assert.equal(M.keptFor("'007", "006"), "changed");
    assert.equal(M.keptFor("Gulf", "Gulf"), null);
    assert.equal(M.keptFor("'02134", "02134"), null);
    assert.equal(M.keptFor("=A1", "5"), null, "a formula is Replace's own call");
    assert.equal(M.keptFor("120", undefined), null);
    assert.deepEqual(["formatted", "formula", "changed", "unread"].map((w) => englishWords().get(`deliverables.sheet.why.${w}`)), ["formatted", "formula", "changed since found", "unreadable"]);
    assert.match(src, /const SKIP_ORDER: readonly SkipWhy\[\] = \["formatted", "formula", "changed", "unread"\];/);
    const body = src.slice(src.indexOf("async function replaceOne()"), src.indexOf("/** Replace all:"));
    assert.doesNotMatch(body, /done\.skipped/, "a single Replace has no skipped count to add (its words come from replaceIn)");
  });

  test("Review 1 M4b · a match on another sheet that cannot be read is skipped, never read from the sheet in view", () => {
    assert.match(src, /readCell\(cl, m\.sheet, m\.r, m\.c, m\.sheet === here\)/);
    assert.match(src, /if \(!drawn\) return null;/);
  });

  test("Review 1 P2-4 · a single Replace lands on the match after it, never back on the first", () => {
    const m = (r, sheet = 0) => ({ sheet, sheetName: sheet ? "Notes" : "Budget", r, c: 0 });
    const order = [0, 1];
    assert.equal(M.matchAfter([m(0), m(8)], m(4), m(8), order), 1, "A1 · A5 · A9: A5 replaced lands on A9, not A1");
    assert.equal(M.matchAfter([m(0), m(4), m(8)], m(4), m(8), order), 2, "the replaced cell still a match: on to the one after");
    assert.equal(M.matchAfter([m(0), m(11)], m(4), m(8), order), 1, "the one after gone: the first after the replaced cell");
    assert.equal(M.matchAfter([m(0), m(4), m(11)], m(4), undefined, order), 2, "never the replaced cell itself");
    assert.equal(M.matchAfter([m(0), m(2)], m(4), m(8), order), 0, "past the last: round to the first");
    assert.equal(M.matchAfter([m(2, 1), m(1, 0)], m(5, 1), undefined, [1, 0]), 1, "the next sheet in workbook order");
    assert.equal(M.matchAfter([], m(4), m(8), order), 0);
    // Review 2 R2: the next in reading order (sheet, row, column), never the smallest single difference.
    const at = (r, c, sheet = 0) => ({ sheet, sheetName: sheet ? "S2" : "S1", r, c });
    assert.equal(M.matchAfter([at(4, 3), at(5, 0)], at(4, 0), undefined, order), 0, "A5 replaced, D5 and A6 left: D5");
    assert.equal(M.matchAfter([at(5, 0), at(4, 3)], at(4, 0), at(7, 7), order), 1, "the one after gone: D5 wherever it is listed");
    assert.equal(M.matchAfter([at(9, 0), at(0, 0, 1)], at(0, 1), undefined, order), 0, "S1!B1 replaced, S1!A10 and S2!A1 left: S1!A10");
    assert.equal(M.matchAfter([at(0, 0, 1), at(9, 0)], at(0, 1), at(3, 3), order), 1);
    assert.equal(M.matchAfter([at(2, 5), at(3, 0), at(2, 9)], at(2, 4), undefined, order), 0, "the same row first, its nearest column");
    assert.equal(M.matchAfter([at(0, 0), at(1, 1)], at(1, 1, 1), undefined, order), 0, "past the last sheet's last: round to the first");
    const body = src.slice(src.indexOf("async function replaceOne()"), src.indexOf("/** Replace all:"));
    assert.match(body, /const following = f!\.matches\.length > 1 \? f!\.matches\[\(f!\.at \+ 1\) % f!\.matches\.length\] : undefined;/);
    assert.match(body, /if \(!done\.cells\) return runFind\(1\)\.catch\(fail\);/, "a match it cannot replace is stepped past");
    assert.match(body, /void runFind\(1, \(matches\) => matchAfter\(matches, m, following, order\)\)\.catch\(fail\);/);
  });

  test("Review 1 P2-3 · Cmd/Ctrl+Shift+H, Ctrl+H and Cmd/Ctrl+F are answered in the panel, the formula bar and a cell's editor", () => {
    const helper = src.slice(src.indexOf("function findKeys(e: KeyboardEvent): boolean {"), src.indexOf("/** The match counter:"));
    assert.match(helper, /const act = sheetKeyAction\(e, MAC\);/);
    assert.match(helper, /if \(act === "find" && MAC && !e\.metaKey\) return false;/, "Ctrl+F on a Mac is the field's own");
    assert.match(helper, /e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*run\(act\);/, "the browser's Home, History or find never runs");
    assert.equal(src.match(/if \(findKeys\(e\)\) return;/g)?.length, 4, "the panel, the formula bar, a cell's editor and the toolbar's Find (Review 2 R1)");
    const toolbar = src.slice(src.indexOf('aria-label="Find in sheet"'));
    assert.match(toolbar, /onKeyDown=\{\(e\) => \{\s*if \(e\.isComposing \|\| e\.keyCode === 229\) return;\s*\/\/[^\n]*\n\s*if \(findKeys\(e\)\) return;\s*if \(e\.key === "Enter"\)/, "the toolbar's Find: after its guard, before Enter");
    const inline = src.slice(src.indexOf("// Find and replace's keys are answered here, never the browser's (Review 1 P2-3)."));
    assert.ok(inline.indexOf("if (findKeys(e)) return;") < inline.indexOf("if (e.metaKey || e.ctrlKey) return;"), "before the editor lets Cmd/Ctrl through");
    assert.match(src, /if \(!untrack\(frOpen\)\) \{\s*setFrOpen\(true\);\s*refind\(\);\s*\}/, "open again: its field focused, what was found kept");
  });

  test("Review 2 R3 · an Escape that cancels an input method's word keeps the panel open", () => {
    const panel = src.slice(src.indexOf('<div class="dlv-ss-find" role="dialog" aria-label="Find and replace"'));
    assert.match(panel, /^[^\n]*onKeyDown=\{\(e: KeyboardEvent\) => \{\s*\/\/[^\n]*\n\s*if \(e\.isComposing \|\| e\.keyCode === 229\) return;\s*if \(findKeys\(e\)\) return;\s*if \(e\.key === "Escape"\)/);
  });

  test("Review 1 M4a/M4c · Replace all stays where it is, and says when the search had not read every sheet", () => {
    const body = src.slice(src.indexOf("/** Replace all:"), src.indexOf("// ---", src.indexOf("/** Replace all:")));
    assert.match(body, /const got = await searchFor\(q, cl\)/, "searched afresh, never through runFind (which moves to a match)");
    assert.doesNotMatch(body, /runFind\(|pick\(|setActiveName\(|loadSheet\(/, "nothing moves the selection or the sheet in view (M4c)");
    assert.match(body, /if \(!got\.matches\.length\) \{\s*\/\/[^\n]*\n\s*setFound\(\{ query: q, view, matches: \[\], complete: got\.complete, at: 0 \}\);\s*if \(!got\.complete\) props\.api\.say\(SHEET_WORDS\.replaceUnfinished\);/, "nothing found: the counter says 0");
    assert.match(body, /props\.api\.say\(got\.complete \? SHEET_WORDS\.replaced\(n\.cells, n\.skipped\) : SHEET_WORDS\.replacedPartial\(n\.cells, n\.skipped\)\);/, "a partial search says so (M4a)");
    assert.match(body, /if \(!got \|\| gen !== findGen \|\| query\(\)\.trim\(\) !== q \|\| latest\.view !== view\) return;/, "a newer search or edit wins");
    // The words, compact tokens: what was done, then what is left.
    const line = (start) => {
      const at = src.indexOf(`\n${start}`);
      assert.ok(at > 0, `${start}'s words`);
      return src.slice(at + 1, src.indexOf("\n", at + 1)).replace(/\((n): number(?:, (skipped) = 0)?\): string/, (_, n, s) => `(${s ? `${n}, ${s} = 0` : n})`).replace("(): string", "()");
    };
    const said = ["  replaced:", "  replacedPartial:", "  get unfinishedTail"].map(line).join("\n");
    const say = new Function(`${line("const cellsWord")}\n${line("const skippedWord")}\nconst SHEET_WORDS = {\n${said}\n};\nreturn SHEET_WORDS.replacedPartial;`)();
    assert.equal(say(12, 0), "Replaced · 12 cells · Search unfinished · Replace all again");
    assert.equal(say(1, 2), "Replaced · 1 cell · 2 skipped · Search unfinished · Replace all again");
    assert.match(src, /get replaceUnfinished\(\) \{ return "Replace · nothing found yet · Search unfinished · Try again"; \}/);
    // One search, shared with Find (the scan key carries the options and the scope).
    assert.match(src, /function searchFor\(q: string, cl: NonNullable<ReturnType<typeof proj\.client>>\) \{/);
    assert.match(src, /const got = await searchFor\(q, cl\);\s*\/\/ Typed on, the workbook drawn again/, "Find uses it too");
  });

  test("Escape while dragging the fill handle drops the fill: nothing written, the key goes no further", () => {
    const fill = src.slice(src.indexOf("function startFill(e: PointerEvent) {"), src.indexOf("/** A double-click on the fill handle"));
    // Escape drops it as a lost window or a hidden page does (`abort`, Step 4 P2-3): the target forgotten, then let go.
    assert.match(fill, /const cancel = \(ev: KeyboardEvent\) => \{\s*if \(ev\.key !== "Escape"\) return;\s*ev\.preventDefault\(\);\s*ev\.stopPropagation\(\);\s*abort\(\);/);
    assert.match(fill, /const abort = \(\) => \{\s*live = null;\s*stop\(\);/);
    assert.match(fill, /window\.addEventListener\("keydown", cancel, true\);/, "on the capture phase: before the grid's own Escape");
    assert.match(fill, /const stop = \(\) => \{[\s\S]*?window\.removeEventListener\("keydown", cancel, true\);/, "let go with the drag");
    assert.match(fill, /onCleanup\(\(\) => fillDrag\?\.\(\)\);/, "and if the editor goes mid-drag");
    assert.match(fill, /const end = \(ev: PointerEvent\) => \{\s*const t = live;\s*stop\(\);\s*if \(!t\) return;\s*const to = ordered\(t\);\s*press\(to\.r1, to\.c1\);\s*void runFill\(from, t,/, "a release after Escape finds no target: nothing pressed, nothing filled");
  });

  test("its layout: floating over the grid, a row of its own only on a narrow container (never by device)", () => {
    assert.match(css, /\.dlv-ss-find-anchor\{position:relative;z-index:9;/, "over the frozen heads (7) and corner (8), Review 1 M8");
    assert.match(css, /\.dlv-ss-find\{position:absolute;inset-block-start:8px;inset-inline-end:16px;/);
    const narrow = css.slice(css.indexOf("@container dlv (max-width:600px){", css.indexOf(".dlv-ss-find-anchor")));
    assert.match(narrow, /\.dlv-ss-find\{position:static;/);
    assert.doesNotMatch(css, /data-placement=mobile\][^{]*\.dlv-ss-find/, "never the phone's placement: a phone draws none of it, its Find the surface's top bar");
    assert.match(css, /@media \(pointer:coarse\)\{\s*\.dlv-ss-find \.dlv-input,\.dlv-ss-find \.dlv-tool,\.dlv-ss-find \.dlv-btn\{min-height:44px\}/);
  });
});

describe("Iter 3B · a formula's references and functions", () => {
  test("refSpot: at the caret after an operator, `(`, `,`, `:` or `=`; over the reference just put; never in plain words", () => {
    assert.deepEqual(M.refSpot("=SUM(", 5), { start: 5, end: 5 });
    assert.deepEqual(M.refSpot("=", 1), { start: 1, end: 1 });
    assert.deepEqual(M.refSpot("=A1+", 4), { start: 4, end: 4 });
    assert.deepEqual(M.refSpot("=SUM(B3", 7), { start: 5, end: 7 }, "a second press moves it");
    assert.deepEqual(M.refSpot("=SUM(B3:D5", 10), { start: 5, end: 10 });
    assert.deepEqual(M.refSpot("='Q1 Data'!B2", 13), { start: 1, end: 13 });
    assert.equal(M.refSpot("=SUM", 4), null, "a function's name");
    assert.equal(M.refSpot("Total", 5), null, "not a formula");
    assert.equal(M.refSpot("=SUM(B3)", 8), null, "after `)`");
    assert.deepEqual(M.putRef("=SUM(B3)", { start: 5, end: 7 }, "C4:D5"), { text: "=SUM(C4:D5)", caret: 10 });
  });

  test("formulaRefs: this sheet's references in order with their colours; text, other sheets and functions left out", () => {
    assert.deepEqual(M.formulaRefs('=SUM(B3:D3)+A1*$C$2-Notes!A1+"E5"+LOG10(4)'), [
      { sel: sel(2, 1, 2, 3), color: 0 },
      { sel: sel(0, 0), color: 1 },
      { sel: sel(1, 2), color: 2 },
    ]);
    assert.deepEqual(M.formulaRefs("Total"), []);
    assert.equal(M.REF_COLORS, 6);
    assert.match(css, /\.dlv-office-sheet\{--ss-ref-0:#[0-9A-F]{6};[^}]*--ss-ref-5:#[0-9A-F]{6}\}/i);
  });

  test("function hints: IronCalc's everyday functions by prefix; Tab or Enter puts the name and `(`", () => {
    assert.deepEqual(M.functionAt("=SU", 3), { prefix: "SU", start: 1 });
    assert.deepEqual(M.functionAt("=A1+co", 6), { prefix: "co", start: 4 });
    assert.equal(M.functionAt('="SU', 4), null, "inside quotes");
    assert.equal(M.functionAt("SU", 2), null);
    assert.deepEqual(M.functionHints("SU").map((h) => h.name), ["SUM", "SUMIF"]);
    assert.deepEqual(M.functionHints("co").map((h) => h.name), ["COUNT", "COUNTA", "COUNTIF", "CONCAT"]);
    assert.deepEqual(M.functionHints("B3"), [], "a cell reference");
    assert.deepEqual(M.functionHints("SUM"), ["SUMIF"].map((n) => M.FORMULA_FUNCTIONS.find((f) => f.name === n)), "typed in full: only the longer ones");
    for (const n of ["SUM", "AVERAGE", "COUNT", "COUNTA", "MIN", "MAX", "IF", "IFS", "SUMIF", "COUNTIF", "VLOOKUP", "INDEX", "MATCH", "ROUND", "ABS", "CONCAT", "LEFT", "RIGHT", "LEN", "TRIM", "TODAY", "NOW"]) assert.ok(M.FORMULA_FUNCTIONS.some((f) => f.name === n), n);
    assert.deepEqual(M.putFunction("=SU", { prefix: "SU", start: 1 }, "SUM"), { text: "=SUM(", caret: 5 });
    assert.deepEqual(M.putFunction("=SU(A1)", { prefix: "SU", start: 1 }, "SUM"), { text: "=SUM(A1)", caret: 5 }, "an existing bracket kept");
  });

  test("the editor: a press takes the reference before committing; a drag makes it a range; the hint's keys come first", () => {
    assert.match(src, /if \(e\.button === 0 && !editingHere\(\) && pickRef\(r, c, e\)\) return;/);
    assert.match(src, /if \(refDrag && e\.buttons & 1\) return dragRef\(r, c\);/);
    assert.equal(src.match(/if \(hintKey\(e\)\) return;/g)?.length, 2, "the formula bar and the cell's field");
    assert.match(src, /<Show when=\{refCss\(\)\}>\s*<style>\{refCss\(\)\}<\/style>/);
  });
});

describe("Iter 3B · formula editing · Review 1", () => {
  test("M6 · a press while the caret is inside a text in quotes puts no reference there", () => {
    assert.equal(M.refSpot('="Total ', 8), null);
    assert.equal(M.refSpot('=CONCAT("a, ', 12), null);
    assert.deepEqual(M.refSpot('="a"&', 5), { start: 5, end: 5 }, "after the text closes, a reference may go");
    assert.deepEqual(M.refSpot('=""&', 4), { start: 4, end: 4 }, "an empty text is closed");
  });

  test("M5 · a cell's editor closing ends its formula state; a reference drag ends wherever the button comes up", () => {
    // The open box's pause-save (`draftStage`, instant auto-save) is dropped first: the close stages the words itself.
    assert.match(src, /function commitInline\(\): Promise<boolean> \{\s*draftStage\.cancel\(\);\s*endCellFx\(\);/);
    assert.match(src, /function cancelInline\(\) \{\s*draftStage\.cancel\(\);\s*endCellFx\(\);/);
    assert.ok(src.includes("onBlur={() => void commitInline()}"), "a cell's editor blurred: commitInline ends its formula state too");
    assert.match(src, /window\.addEventListener\("pointerup", endRefDrag\);\s*onCleanup\(\(\) => window\.removeEventListener\("pointerup", endRefDrag\)\);/);
  });

  test("a save landing by itself never draws the workbook again nor turns a Find or Replace all still reading stale", () => {
    // Instant auto-save: the session tells a save that kept the view; the draw is keyed on a memo of the view (effects
    // never compare), so only a new view bumps `latest.view`, the stale mark Find and Replace all check.
    assert.match(src, /const viewNow = createMemo\(\(\) => props\.api\.view\(\)\);\s*createEffect\(\s*viewNow,\s*\(view\) => \{\s*const turn = \+\+latest\.view;/);
    assert.doesNotMatch(src, /createEffect\(\s*\(\) => props\.api\.view\(\),/);
  });

  test("M7 · hintPlace: under its field, over it near the foot of what is seen, moved in from a side, as tall as its room", () => {
    const area = { left: 0, top: 100, right: 390, bottom: 700 };
    const pop = (left, width = 250, height = 180) => ({ left, width, height });
    // Room below: under the field, where it stands.
    assert.deepEqual(M.hintPlace(pop(40), { top: 200, bottom: 222 }, area), { up: false, dx: 0, room: 466 });
    // A bottom row: over the field, the room above it.
    assert.deepEqual(M.hintPlace(pop(40), { top: 640, bottom: 662 }, area), { up: true, dx: 0, room: 528 });
    // A right column: moved in to keep 8px inside the right side (390 - 8 - (300 + 250) = -168).
    assert.deepEqual(M.hintPlace(pop(300), { top: 200, bottom: 222 }, area), { up: false, dx: -168, room: 466 });
    // Wider than the area: its start kept 8px inside, never past it.
    assert.equal(M.hintPlace(pop(20, 420), { top: 200, bottom: 222 }, area).dx, -12);
    // Too tall for either side: the side with more room, as tall as that room (then it scrolls).
    const tall = M.hintPlace(pop(40, 250, 900), { top: 300, bottom: 322 }, area);
    assert.deepEqual(tall, { up: false, dx: 0, room: 366 });
    // Just enough room below: it stays under.
    assert.equal(M.hintPlace(pop(40, 250, 466), { top: 200, bottom: 222 }, area).up, false);
    assert.equal(M.hintPlace(pop(40, 250, 467), { top: 200, bottom: 222 }, area).up, false, "more room below than above: under, clamped");
  });

  test("M7 · the hint is a combobox's list: its field says open, controls and the active option; the hint placed in rAF", () => {
    assert.match(src, /<div ref=\{\(el: HTMLDivElement\) => \(hintEl = el\)\} id=\{hintId\} class="dlv-ss-hint" role="listbox" aria-label="Functions">/);
    assert.match(src, /id=\{`\$\{hintId\}-\$\{i\(\)\}`\}\s*role="option"/);
    for (const where of ["bar", "cell"]) {
      const re = new RegExp(`role="combobox"\\s*aria-autocomplete="list"\\s*aria-expanded=\\{hintOpen\\("${where}"\\) \\? "true" : "false"\\}\\s*aria-controls=\\{hintOpen\\("${where}"\\) \\? hintId : undefined\\}\\s*aria-activedescendant=\\{hintOpen\\("${where}"\\) \\? hintOption\\(\\) : undefined\\}`);
      assert.match(src, re, `the ${where}'s field`);
    }
    assert.match(src, /const hintOption = \(\) => `\$\{hintId\}-\$\{Math\.min\(hintAt\(\), hints\(\)\.length - 1\)\}`;/, "the option Tab or Enter takes");
    assert.match(src, /const at = zoomHintPlace\(hintPlace\(box, scaledBox\(field\.getBoundingClientRect\(\), k\), area\), z\);/);
    assert.match(src, /const clip = cell \? clientBox\(grid\?\.parentElement\) : \(el\.closest\("\.dlv-canvas"\) \?\? el\.closest\("\.dlv"\)\)\?\.getBoundingClientRect\(\);/, "a cell's hint within the grid's scroller");
    assert.match(src, /const area = clipArea\(win, clip\);/, "clipped to the window as well");
    assert.match(src, /const left = r\.left \+ el\.clientLeft;\s*const top = r\.top \+ el\.clientTop;\s*return \{ left, top, right: left \+ el\.clientWidth, bottom: top \+ el\.clientHeight \};/, "what the scroller shows: its scrollbars left out, so the hint's corners never slide under one");
    assert.match(src, /if \(!key\.endsWith\("\|"\)\) requestAnimationFrame\(placeHint\);/);
    assert.match(css, /\.dlv-ss-hint\{[^}]*max-block-size:var\(--ss-hint-room,none\);overflow-y:auto;[^}]*translate:var\(--ss-hint-dx,0px\) 0;/);
    assert.match(css, /\.dlv-ss-hint\[data-up\]\{inset-block-start:auto;inset-block-end:calc\(100% \+ 4px\)\}/);
  });

  test("M7 · This sheet / All sheets is a radio group by its keys: one Tab stop, the arrows (Home, End) move it", () => {
    const group = src.slice(src.indexOf('<span class="dlv-ss-find-scope" role="radiogroup" aria-label="Search in"'));
    assert.match(group, /const to = e\.key === "Home" \? 0 : e\.key === "End" \? 1 : \/\^Arrow\(Left\|Up\)\$\/\.test\(e\.key\) \? at - 1 : \/\^Arrow\(Right\|Down\)\$\/\.test\(e\.key\) \? at \+ 1 : null;/);
    assert.match(group, /setFrScope\(ids\[next\]!\);\s*refind\(\);/);
    assert.match(group, /querySelectorAll<HTMLElement>\("\[role=radio\]"\)\[next\]\?\.focus\(\);/);
    assert.match(group, /role="radio" class="dlv-tool dlv-ss-opt" tabindex=\{frScope\(\) === o\.id \? 0 : -1\}/);
  });
});

describe("Iter 3B · the function hint's Pill geometry", () => {
  const rule = (sel) => css.match(new RegExp(`(?:^|\\n)${sel.replace(/[.[\]]/g, "\\$&")}\\{([^}]*)\\}`))?.[1] ?? "";
  test("a soft 12px menu with no outline, its shadow the only edge; rows rounded inside it, centred on every pointer", () => {
    const hint = rule(".dlv-ss-hint");
    assert.match(hint, /(?:^|;)border:0(?:;|$)/, "no border: only what floats has a shadow, nothing has a border and a shadow");
    assert.match(hint, /border-radius:var\(--u-r-panel,12px\)/, "a menu's radius, not a control's square 6px");
    assert.match(hint, /box-shadow:var\(--u-shadow-float\)/, "the float shadow: its only edge, clear of the light column heads under the formula bar");
    const row = rule(".dlv-ss-hint-i");
    assert.match(row, /(?:^|;)align-items:center(?:;|$)/, "a 44px finger row centres its name, never sits it on the top edge");
    assert.match(row, /border-radius:var\(--u-r-hover,8px\)/, "the 12px menu less its 4px padding");
    const all = [...css.matchAll(/\.dlv-ss-hint[^{]*\{([^}]*)\}/g)].map((m) => m[1]).join(";");
    assert.doesNotMatch(all, /border(?:-[a-z-]+)?:\s*1px|(?:inset )?0 0 0 1px|outline(?:-[a-z-]+)?:\s*1px|--dlv-r-ctl|--dlv-r-micro|align-items:baseline/);
  });
});

describe("Iter 2C residuals R1-R3", () => {
  test("R1 · a cell a merge covers is picked as its merge, anchored on its top-left", () => {
    const merges = [sel(2, 1, 3, 2)];
    assert.deepEqual(M.anchorToMerge(sel(3, 2), merges), sel(2, 1, 3, 2));
    assert.deepEqual(M.anchorToMerge(sel(2, 1), merges), sel(2, 1, 3, 2));
    assert.deepEqual(M.anchorToMerge(sel(5, 5), merges), sel(5, 5));
    assert.deepEqual(M.anchorToMerge(sel(0, 0, 4, 4), merges), sel(0, 0, 4, 4), "a range is the range");
    assert.match(src, /const next = anchorToMerge\(picked, liveMerges\(\)\);/);
  });

  test("R1 · Review 1 P2-5 · merges changing under the selection (Undo of an Unmerge, a filter cleared) re-anchor it", () => {
    const at = src.indexOf("const liveMerges = createMemo(");
    const effect = src.slice(at, src.indexOf("\n  );", at) + 5);
    assert.match(effect, /createEffect\(\s*\(\) => liveMerges\(\),\s*\(ms\) => \{\s*const s = untrack\(sel\);\s*if \(!s\) return;\s*const next = anchorToMerge\(s, ms\);\s*if \(next !== s\) void pick\(next, null\);/);
    // Undo of an Unmerge: the merge back, B2 (covered) is the merge A1:B2.
    const back = [sel(0, 0, 1, 1)];
    assert.deepEqual(M.anchorToMerge(sel(1, 1), back), sel(0, 0, 1, 1));
    const same = sel(4, 4);
    assert.equal(M.anchorToMerge(same, back), same, "a selection no merge covers is the same one (nothing picked again)");
  });

  test("R2 · a Delete sheet the engine refuses puts the sheet's state back", () => {
    const body = src.slice(src.indexOf("const deleteSheet = () => {"), src.indexOf("// ------------------------------------------------------------------------------------------------- sheets"));
    assert.match(body, /const kept = \{ sel: sel\(\), found: found\(\), viewFilter: viewFilter\(\), scan: scan\(\), rule: rule\(\), stats: stats\(\), invalid: invalid\(\) \};/);
    for (const back of ["setSel(kept.sel);", "setFound(kept.found);", "setViewFilter(kept.viewFilter);", "setScan(kept.scan);", "setRule(kept.rule);", "setStats(kept.stats);", "setInvalid(kept.invalid);"]) assert.ok(body.includes(back), back);
  });

  test("R3 · one freeze rule a merge, however many merges share a boundary", () => {
    const merges = [sel(0, 0, 1, 1), sel(1, 2, 1, 3), sel(0, 0, 1, 1)];
    const rules = M.freezeMergeRules(merges, { rows: 2, cols: 2 });
    assert.deepEqual([...rules.keys()], ["0:0", "1:2"], "a merge listed twice is ruled once");
    assert.deepEqual(rules.get("0:0"), { top: false, left: false, shadow: "inset -2px -2px 0 var(--sheet-freeze)" });
    assert.deepEqual(rules.get("1:2"), { top: false, left: false, shadow: "inset 0 -2px 0 var(--sheet-freeze)" });
    assert.deepEqual(M.freezeMergeRules([sel(0, 0, 0, 4)], { rows: 1, cols: 1 }).get("0:0"), { top: false, left: true, shadow: "none" });
    // Review 1 M1: freezeMerges is the one source; a one-row merge on the last frozen row carries the rule.
    assert.deepEqual(M.freezeMergeRules([sel(0, 0, 0, 2)], { rows: 1, cols: 0 }).get("0:0"), { top: false, left: false, shadow: "inset 0 -2px 0 var(--sheet-freeze)" });
    const model = asEnglish(readFileSync(resolve(OFFICE, "sheetEditorModel.ts"), "utf8"), { tr: "" });
    assert.match(model, /const bottom = fm\.ruleBottom\.includes\(m\);\s*const right = fm\.ruleRight\.includes\(m\);/);
  });
});

describe("Wave 5C · Spreadsheets 9.5/10 parity (m1–m4, Find chevrons)", () => {
  const model = asEnglish(readFileSync(resolve(OFFICE, "sheetEditorModel.ts"), "utf8"), { tr: "" });
  const docs = asEnglish(readFileSync(resolve(OFFICE, "DocumentEditor.tsx"), "utf8"), { tr: "" });
  const body = (from, to) => {
    const a = src.indexOf(from);
    assert.ok(a >= 0, from);
    const b = src.indexOf(to, a + from.length);
    assert.ok(b > a, to);
    return src.slice(a, b);
  };

  test("m1 · zoomHintPlace: a cell hint's offset and room set in its own px at 75%, 90%, 125% and 150%", () => {
    const at = { up: false, dx: -168, room: 466 };
    assert.deepEqual(M.zoomHintPlace(at, 0.75), { up: false, dx: -224, room: 621 });
    assert.deepEqual(M.zoomHintPlace(at, 0.9), { up: false, dx: -187, room: 517 });
    assert.deepEqual(M.zoomHintPlace(at, 1.25), { up: false, dx: -134, room: 372 });
    assert.deepEqual(M.zoomHintPlace(at, 1.5), { up: false, dx: -112, room: 310 });
    assert.deepEqual(M.zoomHintPlace({ up: true, dx: 0, room: 528 }, 1.25), { up: true, dx: 0, room: 422 }, "over its field: up kept");
    assert.equal(M.zoomHintPlace(at, 1), at, "100%: as measured");
    for (const z of [0, -1, Number.NaN, Number.POSITIVE_INFINITY]) assert.deepEqual(M.zoomHintPlace(at, z), at, `zoom ${z}: taken as none`);
    // The zoomed grid scales the px set back up: on screen the hint moves by what was measured (within half a
    // zoomed px, as rounding leaves it) and never past the room it has, at every zoom.
    for (const z of [0.5, 0.75, 0.9, 1.1, 1.25, 1.5, 2]) {
      for (const m of [{ up: false, dx: -168, room: 466 }, { up: true, dx: 37, room: 91 }, { up: false, dx: -1, room: 0 }]) {
        const k = M.zoomHintPlace(m, z);
        assert.ok(Math.abs(k.dx * z - m.dx) <= z / 2 + 1e-9, `dx at ${z}: ${k.dx * z} for ${m.dx}`);
        assert.ok(k.room * z <= m.room && m.room - k.room * z < z + 1e-9, `room at ${z}: ${k.room * z} for ${m.room}`);
      }
    }
  });

  test("m1 · placeHint divides a cell hint's place by the CSS zoom in force (its own, else the sheet's)", () => {
    const place = body("function placeHint() {", "createEffect(");
    assert.match(place, /const cell = untrack\(fxWhere\) === "cell";/);
    assert.match(place, /const z = cell \? Number\(\(el as HTMLElement & \{ currentCSSZoom\?: number \}\)\.currentCSSZoom\) \|\| untrack\(zoom\) \/ 100 : 1;/);
    assert.match(place, /const at = zoomHintPlace\(hintPlace\(box, scaledBox\(field\.getBoundingClientRect\(\), k\), area\), z\);/);
    assert.match(place, /el\.style\.setProperty\("--ss-hint-dx", `\$\{at\.dx\}px`\);/);
    assert.match(place, /el\.style\.setProperty\("--ss-hint-room", `\$\{at\.room\}px`\);/);
    assert.match(src, /style=\{zoom\(\) === 100 \? undefined : `zoom:\$\{zoom\(\) \/ 100\}`\}/, "the grid is what the zoom scales");
    assert.match(model, /export function zoomHintPlace\(/);
  });

  test("m2a · an arrow key through a scrolled hint list brings the option it lands on into view, the list alone scrolled", () => {
    const keys = body("function hintKey(e: KeyboardEvent): boolean {", "const hintId =");
    assert.match(keys, /setHintAt\(next\);\s*return true;/, "the key only moves the option taken; the effect below shows it");
    const show = body("function showActive() {", "function placeHint() {");
    assert.match(show, /const o = el\.querySelector<HTMLElement>\(`#\$\{CSS\.escape\(`\$\{hintId\}-\$\{Math\.min\(untrack\(hintAt\), n - 1\)\}`\)\}`\);/);
    assert.match(show, /if \(o\) el\.scrollTop = scrollToShow\(el, \{ top: o\.offsetTop, height: o\.offsetHeight \}\);/);
    assert.doesNotMatch(keys + show, /scrollIntoView/, "never an ancestor (the zoomed grid) scrolled with it (Review 1 P2-2)");
    assert.match(keys, /const next = \(Math\.min\(hintAt\(\), list\.length - 1\) \+ \(e\.key === "ArrowDown" \? 1 : -1\) \+ list\.length\) % list\.length;/, "wraps either way");
    assert.match(src, /id=\{`\$\{hintId\}-\$\{i\(\)\}`\}\s*role="option"\s*class="dlv-ss-hint-i"/, "the id scrolled to is the option's own");
  });

  test("m2a · scrollToShow: unmoved when the option is in view, else the least move, never past the list's ends", () => {
    const list = (scrollTop, clientHeight = 120, scrollHeight = 176) => ({ scrollTop, clientHeight, scrollHeight });
    assert.equal(M.scrollToShow(list(0), { top: 32, height: 28 }), 0, "in view: unmoved");
    // The sixth option (top 144, 28 tall) below a 120px view: brought up to end 4px inside it, capped at the end.
    assert.equal(M.scrollToShow(list(0), { top: 144, height: 28 }), 56);
    assert.equal(M.scrollToShow(list(0), { top: 116, height: 28 }), 28);
    // Back up to the first: the list's top, never above it.
    assert.equal(M.scrollToShow(list(56), { top: 4, height: 28 }), 0);
    assert.equal(M.scrollToShow(list(56), { top: 60, height: 28 }), 56, "in view at the bottom of the scroll");
    assert.equal(M.scrollToShow(list(40), { top: 32, height: 28 }), 28, "half hidden above: the least move");
    assert.equal(M.scrollToShow(list(0, 200, 176), { top: 144, height: 28 }), 0, "a list that does not scroll stays");
  });

  test("P2-2 · placeHint keeps where the list was scrolled: a grid scroll or a resize never loses the option keyed to", () => {
    const place = body("function placeHint() {", "createEffect(");
    assert.match(place, /const top = el\.scrollTop;\s*el\.removeAttribute\("data-up"\);/, "read before the room is taken off");
    assert.match(place, /el\.style\.setProperty\("--ss-hint-room", `\$\{at\.room\}px`\);\s*if \(top\) el\.scrollTop = top;/, "put back once it is set again");
  });

  test("Wave 5C Review 2 Minor · the option Enter takes stays in view as typing narrows or changes the list", () => {
    // Put back last in placeHint: a scroll kept from a longer list never leaves the option taken (set back to the
    // first as the text changes) above the fold of a short list (a phone with its keyboard open).
    const place = body("function placeHint() {", "createEffect(");
    assert.match(place, /if \(top\) el\.scrollTop = top;[\s\S]*?showActive\(\);\s*\}\s*$/, "the option taken shown after the scroll is put back");
    // Followed as it changes, keyed on the text too: `=C` ↓ to CONCAT then `O` keeps the same four names, so the list
    // is not placed again, yet the option taken goes back to COUNT.
    const fx = body("The option taken followed into view as it changes", "While the hint is open it follows what moves its field");
    assert.match(fx, /\(\) => \(hints\(\)\.length > 0 \? `\$\{Math\.min\(hintAt\(\), hints\(\)\.length - 1\)\}\|\$\{draft\(\)\}` : null\),/);
    assert.match(fx, /if \(key !== null\) queueMicrotask\(showActive\);/, "once the list has drawn");
    assert.deepEqual(M.functionHints("C").map((h) => h.name), M.functionHints("CO").map((h) => h.name), "typing O after C keeps the names");
    // The scroll the narrowed list needs: kept at 56 from the four-function list, the first option (top 4) brought back.
    const list = (scrollTop, clientHeight, scrollHeight) => ({ scrollTop, clientHeight, scrollHeight });
    assert.equal(M.scrollToShow(list(56, 60, 92), { top: 4, height: 28 }), 0, "narrowed to three: back to its top");
    assert.equal(M.scrollToShow(list(56, 60, 120), { top: 4, height: 28 }), 0, "same names, first taken: back to its top");
    assert.equal(M.scrollToShow(list(56, 60, 120), { top: 60, height: 28 }), 56, "still in view: the kept scroll stays");
  });

  test("m2b · clipArea: the window cut to the file's canvas; a formula bar's hint kept inside a narrow pane", () => {
    const win = { left: 0, top: 0, right: 1440, bottom: 900 };
    const pane = { left: 1040, top: 56, right: 1440, bottom: 900 };
    assert.deepEqual(M.clipArea(win, pane), pane, "a Side Panel's canvas");
    assert.deepEqual(M.clipArea(win, { left: -40, top: -10, right: 1600, bottom: 1200 }), win, "a canvas past the window: the window");
    assert.deepEqual(M.clipArea(win, { left: 720, top: 100, right: 1480, bottom: 940 }), { left: 720, top: 100, right: 1440, bottom: 900 }, "a Compare side");
    assert.deepEqual(M.clipArea(win, null), win);
    assert.deepEqual(M.clipArea(win, undefined), win);
    assert.deepEqual(M.clipArea(win, { left: 1500, top: 0, right: 1700, bottom: 900 }), win, "a clip that leaves nothing seen: the window");
    // A formula bar's hint in that pane, drawn from x 1180, 250 wide: moved in to end 8px inside the pane, not the window.
    const at = M.hintPlace({ left: 1180, width: 250, height: 180 }, { top: 120, bottom: 142 }, M.clipArea(win, { left: 1040, top: 56, right: 1400, bottom: 900 }));
    assert.deepEqual(at, { up: false, dx: -38, room: 746 });
    const place = body("function placeHint() {", "createEffect(");
    assert.match(place, /const clip = cell \? clientBox\(grid\?\.parentElement\) : \(el\.closest\("\.dlv-canvas"\) \?\? el\.closest\("\.dlv"\)\)\?\.getBoundingClientRect\(\);/);
    assert.match(place, /const area = clipArea\(win, clip\);/);
  });

  test("m2c · an open hint follows the grid's scroll, the window's resize and the visual viewport; every listener goes", () => {
    const fx = body("While the hint is open it follows what moves its field", "/** The hint, under the field it belongs to");
    assert.match(fx, /\(\) => \(hints\(\)\.length > 0 \? fxWhere\(\) : null\),/, "only while the hint is open");
    assert.match(fx, /if \(!where\) return;/);
    assert.match(fx, /const scroller = where === "cell" \? grid\?\.parentElement : null;/, "the grid's scroll only under a cell's hint");
    assert.match(fx, /raf = requestAnimationFrame\(placeHint\);/, "one frame per move");
    const pairs = [
      ['scroller?.addEventListener("scroll", again, { passive: true });', 'scroller?.removeEventListener("scroll", again);'],
      ['window.addEventListener("resize", again);', 'window.removeEventListener("resize", again);'],
      ['vv?.addEventListener("resize", again);', 'vv?.removeEventListener("resize", again);'],
      ['vv?.addEventListener("scroll", again);', 'vv?.removeEventListener("scroll", again);'],
    ];
    const cleanup = fx.slice(fx.indexOf("return () => {"));
    for (const [on, off] of pairs) {
      assert.ok(fx.includes(on), on);
      assert.ok(cleanup.includes(off), off);
    }
    assert.equal(fx.match(/addEventListener\(/g)?.length, 4);
    assert.equal(cleanup.match(/removeEventListener\(/g)?.length, 4, "as many taken off as put on");
    assert.match(cleanup, /cancelAnimationFrame\(raf\);/, "a frame still to come is dropped");
    assert.match(fx, /const vv = window\.visualViewport;/);
  });

  test("m3 · Replace all over an unfinished search that changes no cell still says the search is unfinished", () => {
    const rin = body("async function replaceIn(", "/**\n   * Replace: the match in view");
    assert.match(rin, /async function replaceIn\(matches: readonly SheetMatch\[\], label: string, complete = true\): Promise<\{ cells: number; skipped: number \}>/);
    assert.match(rin, /if \(!ops\.length\) \{\s*const said = skipped \? SHEET_WORDS\.replaceSkipped\(skipped, SKIP_ORDER\.filter\(\(w\) => why\.has\(w\)\)\) : SHEET_WORDS\.replacedNone;\s*props\.api\.say\(complete \? said : `\$\{said\}\$\{SHEET_WORDS\.unfinishedTail\}`\);/);
    assert.match(src, /get unfinishedTail\(\): string \{ return ` · \$\{"Search unfinished · Replace all again"\}`; \}/);
    const all = body("async function replaceAll() {", "// -----------------------------------------------------");
    assert.match(all, /const n = await replaceIn\(got\.matches, "Replace all", got\.complete\);/);
    assert.match(all, /if \(n\.cells\) props\.api\.say\(got\.complete \? SHEET_WORDS\.replaced\(n\.cells, n\.skipped\) : SHEET_WORDS\.replacedPartial\(n\.cells, n\.skipped\)\);/, "cells changed: its own words, once");
    assert.match(src, /const done = await replaceIn\(\[m\], "Replace"\);/, "a single Replace: the match in view, complete by default");
    // The tail goes after the words of the pass that changed nothing, as the partial pass ends its own (one wording).
    assert.match(src, /replacedPartial: [^\n]*\$\{SHEET_WORDS\.unfinishedTail\}`,/);
    assert.match(src, /get replacedNone\(\) \{ return "Replace · nothing to change"; \}/);
  });

  test("m4 · keptFor: changed only on evidence (the sheet in view draws it otherwise now); a format is formatted (Review 1 P2-1)", () => {
    // Formats that draw a held number as another bare number, with no edit: formatted, never changed since found.
    assert.equal(M.keptFor("45717", "2025"), "formatted", "a date as yyyy");
    assert.equal(M.keptFor("45717", "1"), "formatted", "a date as d");
    assert.equal(M.keptFor("45717", "03"), "formatted", "a date as mm");
    assert.equal(M.keptFor("250000", "250"), "formatted", "#,##0, thousands scaled");
    assert.equal(M.keptFor("-5", "5.00"), "formatted", "0.00;[Red]0.00: a negative drawn red, no sign");
    assert.equal(M.keptFor("-42", "42"), "formatted");
    // The same, the sheet in view drawing the cell as Find matched it: still formatted.
    assert.equal(M.keptFor("45717", "2025", "2025"), "formatted");
    assert.equal(M.keptFor("250000", "250", "250"), "formatted");
    assert.equal(M.keptFor("-5", "5.00", "5.00"), "formatted");
    assert.equal(M.keptFor("1200", "$1,200", " $1,200 "), "formatted", "padding is no change");
    // Evidence: the sheet in view draws it otherwise than Find matched it, so it was edited since.
    assert.equal(M.keptFor("99", "42", "99"), "changed", "42 found, 99 typed since");
    assert.equal(M.keptFor("46082", "2025", "2026"), "changed", "a yyyy date moved on a year");
    assert.equal(M.keptFor("251000", "250", "251"), "changed");
    // No drawn text (a cell not drawn, another sheet's): a number is formatted, as before Wave 5C.
    assert.equal(M.keptFor("99", "42"), "formatted");
    assert.equal(M.keptFor("99", "42", undefined), "formatted");
    // Rounding, affixes, dates, percents: formatted.
    for (const [held, shown] of [["1.6", "2"], ["1200", "1200.00"], ["1500", "1.5E+03"], ["42", "42 units"], ["0.5", "50%"], ["45717", "2025-03-01"], ["-1.5e3", "(1,500)"]])
      assert.equal(M.keptFor(held, shown, shown), "formatted", `${held} as ${shown}`);
    // As before: a text edited, a cell shown as held, one not read.
    assert.equal(M.keptFor("Gulf West", "Gulf"), "changed");
    assert.equal(M.keptFor("Gulf West", "Gulf", "Gulf West"), "changed");
    assert.equal(M.keptFor("42 units", "42"), "changed", "a text that holds a number is a text");
    assert.equal(M.keptFor("99", "99", "100"), null, "shown as held: Replace's own, whatever is drawn");
    assert.equal(M.keptFor("99", undefined), null);
    assert.equal(M.keptFor(null, "99"), "unread");
    assert.match(model, /return now !== undefined && now\.trim\(\) !== shown!\.trim\(\) \? "changed" : "formatted";/);
    assert.doesNotMatch(model, /roundsTo|NUMBER_SHOWN/, "never judged from the shape of the number shown");
    // The drawn text is the sheet in view's alone, and only while it is still in view after the reads.
    const rin = body("async function replaceIn(", "/**\n   * Replace: the match in view");
    assert.match(rin, /const inView = untrack\(active\) === here;/);
  });

  test("nit · caseAs says the last value's case, as namedSeries uses it", () => {
    assert.match(model, /\/\*\* A name as the last value is cased: `MON`, `mon` or `Mon`\. \*\/\nfunction caseAs\(/);
    assert.doesNotMatch(model, /A name as its first value is cased/);
    assert.match(model, /const like = values\[values\.length - 1\]!\.trim\(\);/, "the last value it is given");
  });

  test("Find chevrons · Previous and Next a matched ⌃ ⌄ pair (i-upc, i-down), as Docs draws them", () => {
    const bar = body('<span class="dlv-ss-find-n" role="status" aria-live="polite">', 'aria-label="Close find and replace"');
    assert.match(bar, /aria-label="Previous match"[\s\S]*?<Ic i="i-upc" \/>\s*<\/button>\s*<button[^\n]*aria-label="Next match"[^\n]*\n\s*<Ic i="i-down" \/>/);
    assert.doesNotMatch(src, /<Ic i="i-up" \/>/, "no arrow left beside a chevron");
    assert.match(docs, /<IconTool icon="i-upc" label=\{DOCS_WORDS\.prevMatch\}[^\n]*\n\s*<IconTool icon="i-down" label=\{DOCS_WORDS\.nextMatch\}/, "Docs' pair");
    const sprite = readFileSync(resolve(here, "../src/design/sprite.svg"), "utf8");
    assert.match(sprite, /<symbol id="i-upc" viewBox="0 0 24 24"><path d="m6\.5 14\.5 5\.5-5\.5 5\.5 5\.5"\/>/, "⌃: i-down turned over");
    assert.match(sprite, /<symbol id="i-down" viewBox="0 0 24 24"><path d="m6\.5 9\.5 5\.5 5\.5 5\.5-5\.5"\/>/);
  });
});

describe("Iter 3B · hygiene", () => {
  test("no boolean draggable or spellcheck, :hover behind (hover:hover), no focus ring off :focus-visible", () => {
    assert.doesNotMatch(src, /(draggable|spellcheck)=\{(true|false)\}/);
    for (const line of css.split("\n")) if (line.includes(":hover")) assert.match(line, /@media \(hover:hover\)/, line);
    for (const m of css.matchAll(/([^{}]*):focus(?!-visible)[^{]*\{/g)) assert.fail(`a focus ring off :focus-visible: ${m[0]}`);
    const find = css.slice(css.indexOf("Iter 3B (Track 3C)"));
    assert.match(find, /\.dlv-ss-find\{[^}]*border-radius:var\(--u-r-window\)/, "a soft panel");
    assert.match(find, /\.dlv-ss-find-row>\.dlv-input\{[^}]*border-radius:var\(--u-r-pill\)/, "with pills in it");
  });
});

// ------------------------------------------------------------------------------------------------- the real engine

function memoryStorage() {
  const m = new Map();
  return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v), removeItem: (k) => m.delete(k) };
}
const KEY = { deliverableId: "del_3b", baseRevisionId: "rev_1", baseSha256: "ab".repeat(32) };

async function engine() {
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(WASM) });
  const refusalOf = (e) => (typeof e === "object" && e && "code" in e ? new W.OfficeRefusal(e) : e);
  return {
    glue,
    engine: {
      async inspectDocument(bytes) {
        try {
          return glue.inspect_document(bytes);
        } catch (e) {
          throw refusalOf(e);
        }
      },
      async applyOperationsDetailed(bytes, batch) {
        try {
          return glue.apply_operations_detailed(bytes, J(batch));
        } catch (e) {
          throw refusalOf(e);
        }
      },
    },
  };
}

function partText(bytes, name) {
  const b = Buffer.from(bytes);
  let end = b.length - 22;
  while (end >= 0 && b.readUInt32LE(end) !== 0x06054b50) end--;
  for (let k = 0, at = b.readUInt32LE(end + 16); k < b.readUInt16LE(end + 10); k++) {
    const nameLen = b.readUInt16LE(at + 28);
    const local = b.readUInt32LE(at + 42);
    const n = b.subarray(at + 46, at + 46 + nameLen).toString("utf8");
    if (n === name) {
      const from = local + 30 + b.readUInt16LE(local + 26) + b.readUInt16LE(local + 28);
      const raw = b.subarray(from, from + b.readUInt32LE(at + 20));
      return (b.readUInt16LE(at + 10) === 8 ? inflateRawSync(raw) : Buffer.from(raw)).toString("utf8");
    }
    at += 46 + nameLen + b.readUInt16LE(at + 30) + b.readUInt16LE(at + 32);
  }
  return null;
}

const BUDGET = [
  ["Region", "Oct", "Nov", "Dec", "Total", "", "Month", "Step"],
  ["Gulf", 120, 135, 150, "=SUM(B2:D2)", "", "Jan", 1],
  ["Levant", 80, 76, 82, "", "", "Feb", 2],
  ["Maghreb", 44, 51, 60, "", "", "", ""],
  ["Europe", 210, 198, 225, "", "", "", ""],
];
const NOTES = [["Levant office opens in March"], ["Gulf and Levant teams merge"]];

/**
 * "Budget" (a table, a total formula in E2, a month and a number series) and "Notes", written by the engine itself; with
 * `long`, sheets of 150 rows after them ("Long 1" in A1 of "Long").
 */
function book(glue, long = []) {
  let b = glue.create_blank("xlsx");
  const ops = [{ op: "xlsx_rename_sheet", sheet: { index: 0 }, new_name: "Budget" }];
  const put = (sheet, rows) =>
    rows.forEach((row, r) =>
      row.forEach((v, c) => {
        if (v === "") return;
        ops.push(...O.cellInputOps(sheet, `${String.fromCharCode(65 + c)}${r + 1}`, String(v)));
      }),
    );
  put("Budget", BUDGET);
  ops.push(...O.cellStyleOps("Budget", "E2", { bold: true, fill_color: "FFF2CC", number_format: '"$"#,##0' }));
  ops.push({ op: "xlsx_add_sheet", name: "Notes" });
  b = glue.apply_operations(b, J(ops));
  b = glue.apply_operations(b, J(NOTES.flatMap((row, r) => O.cellInputOps("Notes", `A${r + 1}`, row[0]))));
  // A date (its serial, shown 2025-03-01): Find matches what it shows, Replace must not rewrite its serial (P2-2).
  b = glue.apply_operations(b, J([...O.cellInputOps("Notes", "A3", "45717"), ...O.cellStyleOps("Notes", "A3", { number_format: "yyyy-mm-dd" })]));
  for (const name of long) {
    b = glue.apply_operations(b, J([{ op: "xlsx_add_sheet", name }]));
    b = glue.apply_operations(b, J(Array.from({ length: 150 }, (_, i) => O.cellInputOps(name, `A${i + 1}`, `${name} ${i + 1}`)).flat()));
  }
  return Buffer.from(b);
}

const engineSkip = existsSync(WASM) ? false : "no prebuilt pill-office-wasm in the tree";

describe("Iter 3B · on the real engine (prebuilt pill-office-wasm)", { skip: engineSkip }, () => {
  const open = async (name) => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(book(glue), e, new JR.OpJournal({ ...KEY, deliverableId: name }, memoryStorage()));
    const stage = async (label, ops) => {
      const r = await session.stage({ label, ops });
      assert.equal(r.ok, true, `${label}: ${r.message}`);
    };
    return { session, stage, xml: () => partText(session.view.bytes, "xl/worksheets/sheet1.xml"), styles: () => partText(session.view.bytes, "xl/styles.xml") };
  };

  test("a fill's formulas, series and source format are written as one undo step", async () => {
    const t = await open("fill");
    const g = grid(BUDGET.map((r) => r.map(String)));
    const formula = M.fillPlan(sel(1, 4), sel(1, 4, 4, 4), g);
    const months = M.fillPlan(sel(1, 6, 2, 6), sel(1, 6, 4, 6), g);
    const steps = M.fillPlan(sel(1, 7, 2, 7), sel(1, 7, 4, 7), g);
    const ops = [...formula, ...months, ...steps].flatMap((p) => O.cellInputOps("Budget", `${String.fromCharCode(65 + p.c)}${p.r + 1}`, p.input));
    ops.push(...O.cellStyleOps("Budget", "E3:E5", M.styleFromCss({ fontWeight: 700, background: "#FFF2CC" }, '"$"#,##0')));
    await t.stage("Fill", ops);
    const xml = t.xml();
    for (const [cell, f] of [["E3", "SUM(B3:D3)"], ["E4", "SUM(B4:D4)"], ["E5", "SUM(B5:D5)"]]) assert.match(xml, new RegExp(`<c r="${cell}"[^>]*>\\s*<f>${f.replace(/[()]/g, "\\$&")}</f>`), cell);
    assert.deepEqual(months.map((p) => p.input), ["Mar", "Apr"]);
    assert.deepEqual(steps.map((p) => p.input), ["3", "4"]);
    const sOf = (a) => new RegExp(`<c r="${a}"[^>]*\\bs="(\\d+)"`).exec(xml)?.[1];
    assert.ok(sOf("E3") && sOf("E3") === sOf("E5"), "the filled cells take one format");
    assert.match(t.styles(), /formatCode="&quot;\$&quot;#,##0"/);
    await t.session.undo();
    assert.doesNotMatch(t.xml(), /<c r="E5"[^>]*>\s*<f>/, "undone in one");
  });

  test("Replace all: every cell rewritten as typed (a number stays one), across sheets, one undo step", async () => {
    const t = await open("replace");
    const opts = { matchCase: false, whole: false, formulas: false };
    const cells = [
      ["Budget", "A3", "Levant"],
      ["Notes", "A1", NOTES[0][0]],
      ["Notes", "A2", NOTES[1][0]],
      ["Budget", "B3", "80"],
    ];
    const ops = cells.flatMap(([sheet, at, input]) => {
      const q = sheet === "Budget" && at === "B3" ? "8" : "levant";
      const out = M.replaceInput(input, q, q === "8" ? "9" : "Levantine", opts);
      return out === null ? [] : O.cellInputOps(sheet, at, out);
    });
    await t.stage("Replace all", ops);
    const insp = t.session.view.inspection;
    assert.ok(insp.workbook.sheets.length === 2);
    const notes = partText(t.session.view.bytes, "xl/worksheets/sheet2.xml");
    const shared = partText(t.session.view.bytes, "xl/sharedStrings.xml") ?? "";
    assert.ok((notes + shared).includes("Levantine office opens in March") && (notes + shared).includes("Gulf and Levantine teams merge"));
    assert.match(t.xml(), /<c r="B3"[^>]*>\s*<v>90<\/v>/, "80 → 90, a number");
    await t.session.undo();
    assert.match(t.xml(), /<c r="B3"[^>]*>\s*<v>80<\/v>/, "undone in one");
  });

  test("Review 1 P2-2 · a formatted date matched by its shown text is skipped by Replace: its serial never moves", async () => {
    const t = await open("date");
    const notes = () => partText(t.session.view.bytes, "xl/worksheets/sheet2.xml");
    assert.match(notes(), /<c r="A3"[^>]*\bs="\d+"[^>]*>\s*<v>45717<\/v>/, "Notes A3: the serial, in a date format");
    assert.match(t.styles(), /formatCode="yyyy-mm-dd"/);
    // What Find hands Replace for it (office-engine 0.22: `{ r, c, text }`, text the formatted value), and its input.
    const match = { sheet: 1, sheetName: "Notes", r: 2, c: 0, text: "2025-03-01" };
    const input = "45717";
    const opts = { matchCase: false, whole: false, formulas: false };
    for (const [q, by] of [["1", "2"], ["2025", "2026"]]) {
      assert.equal(M.shownDiffers(input, match.text), true, `${q} → ${by}: skipped`);
      if (q === "1") assert.equal(M.replaceInput(input, q, by, opts), "45727", "unguarded, 2025-03-01 would become 2025-03-11");
    }
    // A number shown as typed in the same workbook is still replaced, as one undo step.
    assert.equal(M.shownDiffers("80", "80"), false);
    await t.stage("Replace", O.cellInputOps("Budget", "B3", M.replaceInput("80", "8", "9", opts)));
    assert.match(t.xml(), /<c r="B3"[^>]*>\s*<v>90<\/v>/);
    assert.match(notes(), /<c r="A3"[^>]*>\s*<v>45717<\/v>/, "the date kept");
  });
});

// ------------------------------------------------------------------------------------------------- in the app

const HUB_BIN = resolve(here, "../../../target/release/pill-hub");
const browserSkip = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB_BIN) ? "no release pill-hub" : !existsSync(WASM) ? "no prebuilt pill-office-wasm" : false;
const SHOTS = !process.env.ITER3B_SHOTS ? null : /^(1|true)$/i.test(process.env.ITER3B_SHOTS) ? join(tmpdir(), "pill-iter3b-shots") : resolve(process.env.ITER3B_SHOTS);
const CTRL = 2;
const SHIFT = 8;

/**
 * A sheet whose parse is still under way, for Replace all over an unfinished search (Review 1 M4a): every worker's
 * `xlsx:progress { sheet: <held>, done: true }` is held back while `__holdProgress.sheet` names it, so Find waits its
 * 8 s for that sheet (`SHEET_PARSE_WAIT_MS`) and the app's own search ends `complete: false`. And a picked cell's text
 * still on its way (`#55923`): while `__holdCells` is a list, each answer to `xlsx.cell` waits in it until
 * `__letCells()`. And a sheet's rows still being parsed (Review 2b, `#57779`): while `__holdRows` is a list, the answer to
 * each `xlsx.block` the app asks for as a progress report reaches it (`refreshSheet`, never the sheet's first load) waits
 * in it until `__letRows()`. Nothing else changes.
 */
const HOLD_PROGRESS = `(() => {
  if (window.__holdProgress) return true;
  window.__holdProgress = { sheet: null };
  window.__holdCells = null;
  window.__letCells = () => {
    const held = window.__holdCells ?? [];
    window.__holdCells = null;
    for (const answer of held) answer();
    return held.length;
  };
  window.__holdRows = null;
  window.__letRows = () => {
    const held = window.__holdRows ?? [];
    window.__holdRows = null;
    for (const answer of held) answer();
    return held.length;
  };
  const W = window.Worker;
  const on = Object.getOwnPropertyDescriptor(W.prototype, "onmessage");
  window.Worker = class extends W {
    constructor(url, opts) {
      super(url, opts);
      const cells = new Set();
      const rereads = new Set();
      let reporting = false;
      const post = this.postMessage;
      this.postMessage = (m, ...rest) => {
        if (m && m.method === "xlsx.cell") cells.add(m.id);
        if (m && m.method === "xlsx.block" && reporting) rereads.add(m.id);
        return post.call(this, m, ...rest);
      };
      Object.defineProperty(this, "onmessage", {
        configurable: true,
        get: () => on.get.call(this),
        set: (fn) => on.set.call(this, typeof fn !== "function" ? fn : (e) => {
          const d = e.data;
          const held = window.__holdProgress.sheet;
          if (held !== null && d && d.event === "xlsx:progress" && d.data && d.data.sheet === held && d.data.done === true) return;
          if (d && cells.delete(d.id) && window.__holdCells) return void window.__holdCells.push(() => fn(e));
          if (d && rereads.delete(d.id) && window.__holdRows) return void window.__holdRows.push(() => fn(e));
          reporting = !!d && d.event === "xlsx:progress";
          try {
            fn(e);
          } finally {
            reporting = false;
          }
        }),
      });
    }
  };
  return true;
})()`;

/** The drawn cell furthest down and right: picked, it scrolls to the grid's bottom-right edge. */
const edgeCellAt = (Q) =>
  `(() => { let best = null; for (const td of document.querySelectorAll(${Q("td[data-cell]")})) { const [r, c] = td.dataset.cell.split(":").map(Number); if (!best || r > best.r || (r === best.r && c > best.c)) best = { r, c }; } return best; })()`;

/** Where the function hint stands against what is seen of its area (the grid's scroller, or the window), and its field's ARIA. */
const hintFit = (Q, field) =>
  `(() => { const h = document.querySelector(${Q(".dlv-ss-hint")}); const f = document.querySelector(${Q(field)}); if (!h || !f) return null; const w = h.closest(".dlv-grid-wrap"); const a = h.getBoundingClientRect(); const wr = w ? w.getBoundingClientRect() : null; const s = w ? { left: wr.left + w.clientLeft, top: wr.top + w.clientTop, right: wr.left + w.clientLeft + w.clientWidth, bottom: wr.top + w.clientTop + w.clientHeight } : { left: 0, top: 0, right: innerWidth, bottom: innerHeight }; const b = { left: Math.max(s.left, 0), top: Math.max(s.top, 0), right: Math.min(s.right, innerWidth), bottom: Math.min(s.bottom, innerHeight) }; return { up: h.hasAttribute("data-up"), inside: a.left >= b.left - 0.5 && a.right <= b.right + 0.5 && a.top >= b.top - 0.5 && a.bottom <= b.bottom + 0.5, box: [a.left, a.top, a.right, a.bottom].map(Math.round), area: [b.left, b.top, b.right, b.bottom].map(Math.round), list: h.id, role: f.getAttribute("role"), expanded: f.getAttribute("aria-expanded"), controls: f.getAttribute("aria-controls"), active: f.getAttribute("aria-activedescendant"), selected: h.querySelector("[aria-selected=true]")?.id ?? null, options: [...h.querySelectorAll("[role=option]")].map((o) => o.id) }; })()`;

/** The function hint's drawn geometry: its edge, its corners, and each option's name centred in its row. */
const hintGeo = (Q) =>
  `(() => { const h = document.querySelector(${Q(".dlv-ss-hint")}); if (!h) return null; const cs = getComputedStyle(h); const rows = [...h.querySelectorAll(".dlv-ss-hint-i")].map((o) => { const r = o.getBoundingClientRect(); const n = o.querySelector(".dlv-ss-hint-n").getBoundingClientRect(); const os = getComputedStyle(o); return { h: Math.round(r.height), align: os.alignItems, radius: os.borderTopLeftRadius, off: Math.round(Math.abs((n.top + n.bottom) / 2 - (r.top + r.bottom) / 2) * 10) / 10 }; }); return { border: [cs.borderTopWidth, cs.borderRightWidth, cs.borderBottomWidth, cs.borderLeftWidth], radius: cs.borderTopLeftRadius, shadow: cs.boxShadow !== "none", coarse: matchMedia("(pointer: coarse)").matches, rows }; })()`;
const hintGeoFaults = (g) => {
  if (!g) return ["no hint"];
  const out = [];
  if (g.border.some((w) => w !== "0px")) out.push(`border ${g.border}`);
  if (g.radius !== "12px") out.push(`radius ${g.radius}`);
  if (!g.shadow) out.push("no shadow");
  for (const [i, r] of g.rows.entries()) {
    if (r.align !== "center") out.push(`row ${i} align ${r.align}`);
    if (r.radius !== "8px") out.push(`row ${i} radius ${r.radius}`);
    if (r.off > 1) out.push(`row ${i} name ${r.off}px off centre`);
    if (g.coarse && r.h < 44) out.push(`row ${i} ${r.h}px under a finger's 44`);
  }
  return out;
};

function pageKit(app, MAIN) {
  const Q = (s) => J(`${MAIN} ${s}`);
  const until = (expr, ms = 15_000) => app.until(expr, ms);
  const mouse = (type, x, y, extra = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, ...extra });
  const click = async (x, y, extra = {}) => {
    await mouse("mousePressed", x, y, extra);
    await mouse("mouseReleased", x, y, extra);
  };
  const key = (k, code, vk, modifiers = 0) =>
    app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
  const center = (s) => app.run(`(() => { const e = document.querySelector(${J(s)}); if (!e) return null; e.scrollIntoView({ inline: "nearest", block: "nearest" }); const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
  const td = (r, c) => `${MAIN} td[data-cell="${r}:${c}"]`;
  const text = (r, c) => app.run(`(document.querySelector(${J(td(r, c))})?.textContent ?? "").trim()`);
  const pickCell = async (r, c) => {
    // Laid out first: just after a reload the cell can be in the DOM, its text read, before it has a box.
    await until(`(document.querySelector(${J(td(r, c))})?.getBoundingClientRect().width ?? 0) > 0`).catch(async () => {
      const seen = await app.run(`(() => { const e = document.querySelector(${J(td(r, c))}); if (!e) return { found: false, mains: document.querySelectorAll(${J(MAIN)}).length }; const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); return { found: true, box: [r.left, r.top, r.width, r.height], display: cs.display, visibility: cs.visibility, hidden: !!e.closest("[hidden],[inert]"), view: [innerWidth, innerHeight] }; })()`);
      throw new Error(`cell ${r}:${c} never laid out: ${J(seen)}`);
    });
    const p = await center(td(r, c));
    assert.ok(p, `cell ${r}:${c} has a box to press`);
    await click(p.x, p.y);
    await until(`document.querySelector(${J(td(r, c))})?.getAttribute("aria-selected") === "true"`);
  };
  const pickRange = async (r0, c0, r1, c1) => {
    const a = await center(td(r0, c0));
    const b = await center(td(r1, c1));
    await mouse("mousePressed", a.x, a.y);
    for (let i = 1; i <= 4; i++) await mouse("mouseMoved", a.x + ((b.x - a.x) * i) / 4, a.y + ((b.y - a.y) * i) / 4);
    await mouse("mouseReleased", b.x, b.y);
    await until(`document.querySelector(${J(td(r1, c1))})?.getAttribute("aria-selected") === "true"`);
  };
  /** Drags the fill handle onto cell (r, c); `hold` keeps the press (the dashed preview drawn) until it is let go. */
  const dragFill = async (r, c, { hold = false, alt = false } = {}) => {
    const h = await center(`${MAIN} .dlv-fill-handle`);
    assert.ok(h, "the fill handle is drawn");
    const to = await center(td(r, c));
    await mouse("mousePressed", h.x, h.y);
    for (let i = 1; i <= 6; i++) await mouse("mouseMoved", h.x + ((to.x - h.x) * i) / 6, h.y + ((to.y - h.y) * i) / 6);
    const release = () => mouse("mouseReleased", to.x, to.y, alt ? { modifiers: 1 } : {});
    if (hold) return release;
    await release();
    return null;
  };
  const undo = async (r, c) => {
    await app.run(`(document.querySelector(${J(td(r, c))})?.focus(), true)`);
    await key("z", "KeyZ", 90, CTRL);
  };
  return { Q, until, mouse, click, key, center, td, text, pickCell, pickRange, dragFill, undo };
}

describe("Iter 3B · Spreadsheets in the app", { skip: browserSkip }, () => {
  test("fill a formula and a month series, Find and replace, a reference picked and a function hinted", { timeout: 1_500_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
    const { glue } = await engine();
    const app = await openApp({ width: 1440, height: 900, signal: t.signal });
    try {
      // Every page from here on can hold back a sheet's parse (Review 1 M4a); reloaded so the app opens under it.
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD_PROGRESS });
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && !!window.__holdProgress", 30_000);
      const project = rows(app.hub, "project")[0]?.id ?? null;
      const title = `Sheets 3B ${Date.now().toString(36)}`;
      cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
      const id = registerKept(app.hub, { project, thread, name: "Regional Budget.xlsx", mime: XLSX, bytes: book(glue) });
      const MAIN = "section.dlv:not([data-placement=inline])";
      const k = pageKit(app, MAIN);
      const { Q, until, click, key, center, td, text, pickCell, pickRange, dragFill, undo } = k;
      const open = async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
        await until(`(document.querySelector(${J(td(1, 0))})?.textContent ?? "").includes("Gulf")`, 30_000);
        await until(`!!document.querySelector(${Q(".dlv-sheet-tools")})`);
        await sleep(400);
      };
      await open();

      // A formula dragged down E2 → E5: each row's total, recalculated at once (IronCalc); one Undo takes it all back.
      await until(`${J(td(1, 4))} && (document.querySelector(${J(td(1, 4))})?.textContent ?? "").includes("405")`, 20_000);
      await pickCell(1, 4);
      await dragFill(4, 4);
      await until(`(document.querySelector(${J(td(4, 4))})?.textContent ?? "").includes("633")`, 20_000);
      assert.match(await text(2, 4), /238/);
      assert.match(await text(3, 4), /155/);
      const filledBg = await app.run(`getComputedStyle(document.querySelector(${J(td(4, 4))})).backgroundColor`);
      assert.equal(filledBg, "rgb(255, 242, 204)", "the source's fill went with the formula");
      console.log(`# fill: E2's total dragged to E5 → 238 · 155 · 633, its fill with it`);
      await undo(4, 4);
      await until(`(document.querySelector(${J(td(4, 4))})?.textContent ?? "").trim() === ""`);
      assert.equal(await text(2, 4), "", "one Undo took every filled cell");

      // Escape mid-drag drops the fill: the dashed target goes, and the release that follows writes nothing.
      await pickCell(1, 4);
      const letGo = await dragFill(4, 4, { hold: true });
      await until(`document.querySelectorAll(${Q(".dlv-ss-fill-preview")}).length >= 3`);
      await key("Escape", "Escape", 27);
      await until(`document.querySelectorAll(${Q(".dlv-ss-fill-preview")}).length === 0`);
      await letGo();
      await sleep(800);
      assert.equal(await text(4, 4), "", "Escape dropped the fill");
      assert.equal(await text(2, 4), "");
      assert.equal(await app.run(`document.querySelector(${J(td(1, 4))})?.getAttribute("aria-selected")`), "true", "the source still selected");
      console.log(`# fill: Escape mid-drag → nothing filled`);

      // Months G2:G3 → G5 (Mar, Apr); one number H2 with Alt counts up.
      await pickRange(1, 6, 2, 6);
      await dragFill(4, 6);
      await until(`(document.querySelector(${J(td(4, 6))})?.textContent ?? "").trim() === "Apr"`);
      assert.equal(await text(3, 6), "Mar");
      await pickCell(1, 7);
      await dragFill(3, 7, { alt: true });
      await until(`(document.querySelector(${J(td(3, 7))})?.textContent ?? "").trim() === "3"`);
      console.log(`# fill: Jan, Feb → Mar, Apr · 1 with Alt → 2, 3`);

      // Find and replace from Ctrl+Shift+H: Levant → Levantine in every sheet, one Undo; Match case and Entire cell.
      await pickCell(0, 0);
      await key("H", "KeyH", 72, CTRL | SHIFT);
      await until(`!!document.querySelector(${Q(".dlv-ss-find")}) && document.activeElement?.matches?.(".dlv-ss-find-q")`);
      await app.send("Input.insertText", { text: "levant" });
      await app.run(`(() => { const i = document.querySelector(${Q('input[aria-label="Replace with"]')}); i.focus(); return true; })()`);
      await app.send("Input.insertText", { text: "Levantine" });
      await app.run(`([...document.querySelectorAll(${Q(".dlv-ss-find-act")})].find((b) => b.textContent.trim() === "Replace all").click(), true)`);
      await until(`(document.querySelector(${J(td(2, 0))})?.textContent ?? "").trim() === "Levantine"`, 20_000);
      console.log(`# replace all: levant → Levantine (Budget and Notes)`);
      await undo(2, 0);
      await until(`(document.querySelector(${J(td(2, 0))})?.textContent ?? "").trim() === "Levant"`);
      const counter = () => app.run(`document.querySelector(${Q(".dlv-ss-find-n")})?.textContent.trim() ?? ""`);
      const setField = async (s, t) => {
        await app.run(`(() => { const i = document.querySelector(${Q(s)}); i.focus(); i.select(); return true; })()`);
        await app.send("Input.insertText", { text: t });
      };
      const scope = (label) => app.run(`([...document.querySelectorAll(${Q('[role=radiogroup][aria-label="Search in"] [role=radio]')})].find((b) => b.textContent.trim() === ${J(label)}).click(), true)`);
      const pressAct = (label) => app.run(`([...document.querySelectorAll(${Q(".dlv-ss-find-act")})].find((b) => b.textContent.trim() === ${J(label)}).click(), true)`);
      const selected = () => app.run(`document.querySelector(${Q('td[aria-selected="true"]')})?.dataset.cell ?? ""`);

      // Replace one (Review 1 P2-4), This sheet: "e" → "3". Next to the second match; Replace lands on the one after it,
      // never back on the first.
      await scope("This sheet");
      await setField(".dlv-ss-find-q", "e");
      await setField('input[aria-label="Replace with"]', "3");
      await app.run(`(document.querySelector(${Q(".dlv-ss-find-q")}).focus(), true)`);
      await key("Enter", "Enter", 13);
      await until(`/^1 \\/ \\d+$/.test(document.querySelector(${Q(".dlv-ss-find-n")})?.textContent.trim() ?? "")`);
      const total = Number((await counter()).split("/")[1]);
      await key("Enter", "Enter", 13);
      await until(`(document.querySelector(${Q(".dlv-ss-find-n")})?.textContent.trim() ?? "").startsWith("2 / ")`);
      const second = await selected();
      await pressAct("Replace");
      await until(`(document.querySelector(${Q(".dlv-ss-find-n")})?.textContent.trim() ?? "") === ${J(`2 / ${total - 1}`)}`, 20_000);
      const landed = await selected();
      const [sr, sc] = second.split(":").map(Number);
      assert.match(await text(sr, sc), /3/, "the second match replaced");
      assert.notEqual(landed, "0:0", "never back on the first match");
      assert.notEqual(landed, second);
      console.log(`# replace one: ${second} replaced → on to ${landed} (2 / ${total - 1}), never back on the first`);
      await undo(sr, sc);
      await until(`!(document.querySelector(${J(td(sr, sc))})?.textContent ?? "").includes("3")`);

      // A date matched by what it shows (Notes A3, 2025-03-01) is skipped by Replace all, its serial kept (Review 1 P2-2).
      // Replace all moves nothing (Review 1 M4c): the match is on Notes, the sheet in view and the selection stay put.
      const activeTab = () => app.run(`document.querySelector(${Q(".dlv-tabs .dlv-tab[role=tab][aria-selected=true]")})?.textContent.trim() ?? ""`);
      await scope("All sheets");
      await setField(".dlv-ss-find-q", "2025");
      await setField('input[aria-label="Replace with"]', "2026");
      const stoodTab = await activeTab();
      const stoodCell = await selected();
      await pressAct("Replace all");
      await until(`(document.querySelector(${Q(".dlv-notice span")})?.textContent ?? "").includes("skipped")`, 20_000);
      const said = await app.run(`document.querySelector(${Q(".dlv-notice span")})?.textContent.trim() ?? ""`);
      assert.equal(said, "Replace · 1 skipped · formatted", "said by its cause");
      assert.equal(await activeTab(), stoodTab, `the sheet in view kept (${stoodTab})`);
      assert.equal(await selected(), stoodCell, "the selection kept");
      await app.run(`([...document.querySelectorAll(${Q(".dlv-tabs .dlv-tab[role=tab]")})].find((t) => t.textContent.trim() === "Notes").click(), true)`);
      await until(`(document.querySelector(${J(td(2, 0))})?.textContent ?? "").trim() === "2025-03-01"`);
      console.log(`# replace all: the date 2025-03-01 skipped (${said}), its serial kept; stayed on ${stoodTab} ${stoodCell}`);
      await app.run(`([...document.querySelectorAll(${Q(".dlv-tabs .dlv-tab[role=tab]")})].find((t) => t.textContent.trim() === "Budget").click(), true)`);
      await until(`(document.querySelector(${J(td(1, 0))})?.textContent ?? "").trim() === "Gulf"`);

      // Replace all over a search that has not read every sheet (Review 1 M4a): Notes' parse held back, Find waits its
      // 8 s for it; what was found is replaced, and the words say the search is unfinished.
      await app.run(`(window.__holdProgress.sheet = 1, true)`);
      await setField(".dlv-ss-find-q", "Gulf");
      await setField('input[aria-label="Replace with"]', "GCC");
      await pressAct("Replace all");
      await until(`(document.querySelector(${Q(".dlv-notice span")})?.textContent ?? "").includes("Search unfinished")`, 45_000);
      const partial = await app.run(`document.querySelector(${Q(".dlv-notice span")})?.textContent.trim() ?? ""`);
      await app.run(`(window.__holdProgress.sheet = null, true)`);
      assert.match(partial, /^Replaced · \d+ cells? · Search unfinished · Replace all again$/);
      assert.equal(await activeTab(), "Budget", "still on the sheet in view");
      await until(`(document.querySelector(${J(td(1, 0))})?.textContent ?? "").trim() === "GCC"`, 20_000);
      console.log(`# replace all, Notes' parse held back: ${partial}`);
      await undo(1, 0);
      await until(`(document.querySelector(${J(td(1, 0))})?.textContent ?? "").trim() === "Gulf"`);

      // Match case: "gulf" finds nothing; Entire cell: "Gul" finds nothing; "Gulf" finds it.
      const count = () => app.run(`document.querySelector(${Q(".dlv-ss-find-n")})?.textContent.trim() ?? ""`);
      const findAgain = async (q) => {
        await app.run(`(() => { const i = document.querySelector(${Q(".dlv-ss-find-q")}); i.focus(); i.select(); return true; })()`);
        await app.send("Input.insertText", { text: q });
        await key("Enter", "Enter", 13);
        await sleep(600);
      };
      await app.run(`(document.querySelector(${Q('[aria-label="Match case"]')}).click(), true)`);
      await findAgain("gulf");
      assert.equal(await count(), "0", "Match case: gulf is not Gulf");
      await app.run(`(document.querySelector(${Q('[aria-label="Match case"]')}).click(), document.querySelector(${Q('[aria-label="Entire cell"]')}).click(), true)`);
      await findAgain("Gul");
      assert.equal(await count(), "0", "Entire cell: Gul is not Gulf");
      await findAgain("Gulf");
      assert.match(await count(), /^1 \/ [12]\+?$/, "Gulf, the whole cell");
      // This sheet / All sheets by its keys (Review 1 M7): the arrows move the choice and the focus; End the last.
      const radio = `document.activeElement?.getAttribute?.("role") === "radio" && document.activeElement.getAttribute("aria-checked") === "true" && document.activeElement.textContent.trim()`;
      await app.run(`([...document.querySelectorAll(${Q('[role=radiogroup][aria-label="Search in"] [role=radio]')})].find((b) => b.getAttribute("aria-checked") === "true").focus(), true)`);
      await key("ArrowLeft", "ArrowLeft", 37);
      await until(`${radio} === "This sheet"`);
      await key("End", "End", 35);
      await until(`${radio} === "All sheets"`);
      assert.deepEqual(await app.run(`[...document.querySelectorAll(${Q('[role=radiogroup][aria-label="Search in"] [role=radio]')})].map((b) => b.tabIndex)`), [-1, 0], "one Tab stop: the one chosen");
      console.log(`# scope: ← This sheet, End All sheets, one Tab stop`);
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-ss-find")})`);
      console.log(`# find options: Match case and Entire cell narrow the matches`);

      // A reference picked from the grid while a formula is typed: a press, then a drag to a range; then `)` and Enter.
      await pickCell(6, 4);
      await key("Enter", "Enter", 13);
      await until(`!!document.querySelector(${Q("input.dlv-cell-input")})`);
      await app.send("Input.insertText", { text: "=SUM(" });
      const b5 = await center(td(4, 1));
      const d5 = await center(td(4, 3));
      await k.mouse("mousePressed", b5.x, b5.y);
      for (let i = 1; i <= 4; i++) await k.mouse("mouseMoved", b5.x + ((d5.x - b5.x) * i) / 4, b5.y);
      await k.mouse("mouseReleased", d5.x, d5.y);
      await until(`document.querySelector(${Q("input.dlv-cell-input")})?.value === "=SUM(B5:D5"`);
      const outlined = await app.run(`[...document.querySelectorAll(${Q(".dlv-grid-wrap style")})].some((s) => s.textContent.includes('td[data-cell="4:1"]{') && s.textContent.includes("--ss-ref-0")) && getComputedStyle(document.querySelector(${J(td(4, 1))})).boxShadow.includes("inset")`);
      assert.equal(outlined, true, "the reference outlined on the grid");
      await app.send("Input.insertText", { text: ")" });
      await key("Enter", "Enter", 13);
      await until(`(document.querySelector(${J(td(6, 4))})?.textContent ?? "").includes("633")`, 20_000);
      console.log(`# click-to-ref: =SUM( + drag B5→D5 → =SUM(B5:D5) → 633`);

      // The function hint: =SU offers SUM and SUMIF; Tab takes SUM with its bracket.
      await pickCell(7, 4);
      await key("Enter", "Enter", 13);
      await until(`!!document.querySelector(${Q("input.dlv-cell-input")})`);
      await app.send("Input.insertText", { text: "=SU" });
      await until(`!!document.querySelector(${Q(".dlv-ss-hint")})`);
      assert.deepEqual(await app.run(`[...document.querySelectorAll(${Q(".dlv-ss-hint-n")})].map((e) => e.textContent)`), ["SUM", "SUMIF"]);
      await key("Tab", "Tab", 9);
      await until(`document.querySelector(${Q("input.dlv-cell-input")})?.value === "=SUM("`);
      await key("Escape", "Escape", 27);
      console.log(`# hint: =SU → SUM, SUMIF; Tab → =SUM(`);

      // A cell edited before its own text is read (`#55923`), the answer held back: Enter opens the editor on that text as it
      // lands, never on the cell before's nor empty; a key opens it at once, and Escape puts back what the read brought.
      const bar = `document.querySelector(${Q(".dlv-formula input")})?.value`;
      const editor = `document.querySelector(${Q("input.dlv-cell-input")})`;
      for (const [r, c, holds] of [[1, 4, "=SUM(B2:D2)"], [7, 4, ""]]) {
        await pickCell(1, 0);
        await until(`${bar} === "Gulf"`);
        await app.run("(window.__holdCells = [], true)");
        await pickCell(r, c);
        await key("Enter", "Enter", 13);
        await until("window.__holdCells.length > 0");
        assert.deepEqual(await app.run(`[${bar}, !!${editor}]`), ["", false], `${r}:${c}: neither "Gulf" nor an editor before its text`);
        await app.run("window.__letCells()");
        await until(`!!${editor}`);
        assert.equal(await app.run(`${editor}.value`), holds, `${r}:${c}: its own text`);
        await key("Escape", "Escape", 27);
        await until(`!${editor}`);
      }
      await pickCell(1, 0);
      await until(`${bar} === "Gulf"`);
      await app.run("(window.__holdCells = [], true)");
      await pickCell(1, 4);
      await key("x", "KeyX", 88);
      await until(`${editor}?.value === "x"`);
      await until("window.__holdCells.length > 0");
      await app.run("window.__letCells()");
      await key("Escape", "Escape", 27);
      await until(`!${editor} && ${bar} === "=SUM(B2:D2)"`);
      assert.match(await text(1, 4), /405/, "nothing written");
      console.log(`# edited before read: Enter → =SUM(B2:D2) · empty; x then Escape → =SUM(B2:D2)`);

      // Enter, then Backspace before the read (Review 1 M1): the cell keeps its text, its editor opens on it.
      const a3 = await text(2, 0);
      assert.ok(a3, "A3 holds something");
      await app.run("(window.__holdCells = [], true)");
      await pickCell(2, 0);
      await key("Enter", "Enter", 13);
      await key("Backspace", "Backspace", 8);
      await until("window.__holdCells.length > 0");
      await app.run("window.__letCells()");
      await until(`${editor}?.value === ${J(a3)}`);
      await key("Escape", "Escape", 27);
      await until(`!${editor}`);
      assert.equal(await text(2, 0), a3, "never wiped");
      // Enter, then the formula bar pressed before the read (Review 1 P2): the bar keeps the focus, no editor opens.
      await pickCell(1, 0);
      await until(`${bar} === "Gulf"`);
      await app.run("(window.__holdCells = [], true)");
      await pickCell(2, 0);
      await key("Enter", "Enter", 13);
      const inBar = `document.activeElement === document.querySelector(${Q(".dlv-formula input")})`;
      const barAt = await center(`${MAIN} .dlv-formula input`);
      await click(barAt.x, barAt.y);
      await until(inBar);
      await until("window.__holdCells.length > 0");
      await app.run("window.__letCells()");
      await until(`${bar} === ${J(a3)}`);
      assert.deepEqual(await app.run(`[${inBar}, !!${editor}]`), [true, false], "the bar keeps the focus");
      await app.send("Input.insertText", { text: "z" });
      assert.deepEqual(await app.run(`[(${bar}).includes("z"), !!${editor}]`), [true, false], "and the next key");
      await key("Escape", "Escape", 27);
      await until(`${bar} === ${J(a3)}`);
      console.log(`# edited before read: Enter, Backspace → ${a3} kept; Enter, then the bar pressed → the bar keeps the focus`);

      // The hint in the grid's bottom-right cell (Review 1 M7): over the cell and moved in, inside what is seen of the
      // grid; its field a combobox that names the list and the option Tab takes, ↓ moving it.
      const edge = await app.run(edgeCellAt(Q));
      await pickCell(edge.r, edge.c);
      await key("Enter", "Enter", 13);
      await until(`!!document.querySelector(${Q("input.dlv-cell-input")})`);
      await app.send("Input.insertText", { text: "=SU" });
      await until(`document.querySelector(${Q(".dlv-ss-hint")})?.style.getPropertyValue("--ss-hint-room") > ""`);
      const fit = await app.run(hintFit(Q, "input.dlv-cell-input"));
      assert.equal(fit.inside, true, `inside the grid (${J(fit)})`);
      // Over the cell when the room under it is short (the grid scrolled to its foot), else under it: inside either way.
      if (!fit.up) assert.ok(fit.box[3] <= fit.area[3] + 0.5, `under the cell, above the grid's foot (${J(fit)})`);
      assert.equal(fit.role, "combobox");
      assert.equal(fit.expanded, "true");
      assert.equal(fit.controls, fit.list);
      assert.equal(fit.active, fit.options[0]);
      assert.equal(fit.selected, fit.options[0]);
      const geo = await app.run(hintGeo(Q));
      assert.deepEqual(hintGeoFaults(geo), [], `the hint's Pill geometry (${J(geo)})`);
      await key("ArrowDown", "ArrowDown", 40);
      await until(`document.querySelector(${Q("input.dlv-cell-input")})?.getAttribute("aria-activedescendant") === ${J(fit.options[1])}`);
      await key("Escape", "Escape", 27);
      await until(`document.querySelector(${Q("input.dlv-cell-input")})?.getAttribute("aria-expanded") === "false"`);
      assert.equal(await app.run(`document.querySelector(${Q("input.dlv-cell-input")})?.hasAttribute("aria-activedescendant")`), false);
      await key("Escape", "Escape", 27);
      // Back to the grid's top-left: a cell scrolled to from the foot would sit under the sticky column heads.
      await app.run(`(document.querySelector(${Q(".dlv-grid-wrap")}).scrollTo(0, 0), true)`);
      await sleep(200);
      console.log(`# hint at ${edge.r}:${edge.c}: ${fit.up ? "over" : "under"} the cell, moved in ${J(fit.box)} within ${J(fit.area)}; ↓ → ${fit.options[1]}`);

      // Find and replace's keys where text is typed (Review 1 P2-3): a cell's editor, the panel's field, the formula bar;
      // each one held back from the browser (Home, History, page find).
      await app.run(`(window.__frKeys = [], addEventListener("keydown", (e) => { if (/^[hf]$/i.test(e.key) && (e.ctrlKey || e.metaKey)) setTimeout(() => window.__frKeys.push(e.defaultPrevented)); }, true), true)`);
      await pickCell(8, 4);
      await key("Enter", "Enter", 13);
      await until(`!!document.querySelector(${Q("input.dlv-cell-input")})`);
      await app.send("Input.insertText", { text: "draft" });
      await key("H", "KeyH", 72, CTRL | SHIFT);
      await until(`!!document.querySelector(${Q(".dlv-ss-find")}) && document.activeElement?.matches?.(".dlv-ss-find-q")`);
      await key("h", "KeyH", 72, CTRL);
      await sleep(200);
      assert.equal(await app.run(`!!document.querySelector(${Q(".dlv-ss-find")}) && document.activeElement?.matches?.(".dlv-ss-find-q")`), true, "Ctrl+H in the panel: still open, its field focused");
      await app.run(`(document.querySelector(${Q(".dlv-formula input")}).focus(), true)`);
      await key("f", "KeyF", 70, CTRL);
      await until(`document.activeElement?.matches?.(".dlv-ss-find-q")`);
      await sleep(100);
      const held = await app.run(`window.__frKeys`);
      assert.deepEqual(held, [true, true, true], "each key held back from the browser");
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-ss-find")})`);
      // From the toolbar's Find to Find and replace (Review 2 R1): held back from the browser there too.
      await app.run(`(document.querySelector(${Q('input[aria-label="Find in sheet"]')}).focus(), true)`);
      await key("H", "KeyH", 72, CTRL | SHIFT);
      await until(`!!document.querySelector(${Q(".dlv-ss-find")}) && document.activeElement?.matches?.(".dlv-ss-find-q")`);
      await sleep(100);
      const held4 = await app.run(`window.__frKeys`);
      assert.deepEqual(held4, [true, true, true, true], "the toolbar's Find holds it back too");
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-ss-find")})`);
      console.log(`# keys: Ctrl+Shift+H in a cell's editor, Ctrl+H in the panel, Ctrl+F in the formula bar, Ctrl+Shift+H in the toolbar's Find → Find and replace (${J(held4)})`);

      // Find and replace is a phone's top bar, held sideways (#58701) and upright.
      const layout = async (w, h) => {
        await app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await sleep(700);
        await open();
        await app.run(`(document.querySelector(${J(td(0, 0))})?.focus(), true)`);
        await key("H", "KeyH", 72, CTRL | SHIFT);
        await until(`!!document.querySelector(${Q(".dlv-ss-find")})`);
        await sleep(300);
        return app.run(`(() => { const p = document.querySelector(${Q(".dlv-ss-find")}); const r = p.getBoundingClientRect(); return { position: getComputedStyle(p).position, inBar: !!p.closest(".dlv-bar"), right: Math.round(innerWidth - r.right), width: Math.round(r.width), overflowX: document.documentElement.scrollWidth > innerWidth + 1 }; })()`);
      };
      const sideways = await layout(932, 430);
      assert.equal(sideways.inBar, true, `sideways: the top bar (${J(sideways)})`);
      assert.equal(sideways.position, "static", `sideways: never floating over the grid (${J(sideways)})`);
      assert.equal(sideways.overflowX, false);
      const upright = await layout(390, 844);
      assert.equal(upright.position, "static", `upright: its own row (${J(upright)})`);
      assert.equal(upright.overflowX, false);
      console.log(`# find layout: 932×430 ${J(sideways)} · 390×844 ${J(upright)}`);
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      await app.send("Emulation.clearDeviceMetricsOverride");

      if (SHOTS) await shots(app, { glue, registerKept, project, thread, MAIN });
    } finally {
      await app.close();
    }
  });
});

// Review 1 P1 (`#56686`): with a note selected, the notes are read again after every save and on a timer. Only another note
// selected moves the selection and commits what is being typed. Each case saves an edit, begins a formula, then has the
// hub add a note: its marker drawn says the notes were read again under the open editor.
describe("#55923 · a formula being typed while a note is selected and the notes are read again", { skip: browserSkip }, () => {
  for (const c of [
    { what: "on this sheet", sheet: "Budget", note: [1, 1], range: "B2", edit: [6, 2], next: [7, 2], formula: "=SUM(", was: "" },
    { what: "on another sheet", sheet: "Notes", note: [0, 0], range: "A1", edit: [1, 6], next: [2, 6], formula: "=B2*2", was: "Feb" },
  ]) {
    test(`the note ${c.what}: the formula stays in its editor, written nowhere`, { timeout: 600_000 }, async (t) => {
      const { openApp } = await import("./browser.mjs");
      const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
      const { glue } = await engine();
      const app = await openApp({ width: 1440, height: 900, signal: t.signal });
      try {
        const project = rows(app.hub, "project")[0]?.id ?? null;
        const title = `Sheets note ${Date.now().toString(36)}`;
        cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
        const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
        const id = registerKept(app.hub, { project, thread, name: "Regional Budget.xlsx", mime: XLSX, bytes: book(glue) });
        const addNote = (sheet_name, range, body) => cmd(app.hub, "deliverable.note_add", { deliverable: id, selector: { kind: "cells", sheet_name, range }, body, send: true }, thread);
        addNote(c.sheet, c.range, "Check this figure.");
        const MAIN = "section.dlv:not([data-placement=inline])";
        const { Q, until, click, key, center, td, text, pickCell } = pageKit(app, MAIN);
        const marker = (r, col) => `${td(r, col)} .dlv-marker`;
        const drawn = (s) => `!!document.querySelector(${J(s)})`;
        const editor = `document.querySelector(${Q("input.dlv-cell-input")})`;
        const rev = () => app.run(`Number((document.querySelector(${Q(".dlv-rev")})?.textContent ?? "").match(/Rev (\\d+)/)?.[1] ?? 0)`);
        const tab = async (name) => {
          await app.run(`([...document.querySelectorAll(${Q(".dlv-tab")})].find((b) => b.textContent.trim() === ${J(name)}).click(), true)`);
          await until(`[...document.querySelectorAll(${Q(".dlv-tab")})].find((b) => b.textContent.trim() === ${J(name)})?.getAttribute("aria-selected") === "true"`);
        };
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
        await until(`(document.querySelector(${J(td(1, 0))})?.textContent ?? "").includes("Gulf")`, 30_000);
        await until(`!!document.querySelector(${Q(".dlv-sheet-tools")})`);

        // The note selected by its marker, on its own sheet; then back on Budget.
        if (c.sheet !== "Budget") await tab(c.sheet);
        await until(drawn(marker(...c.note)), 30_000);
        const m = await center(marker(...c.note));
        await click(m.x, m.y);
        await until(`${drawn(`${marker(...c.note)}.is-selected`)}`);
        if (c.sheet !== "Budget") {
          await tab("Budget");
          await until(`(document.querySelector(${J(td(1, 0))})?.textContent ?? "").includes("Gulf")`);
        }

        // An edit, Enter, and a formula begun in the cell under it while that edit saves.
        const before = await rev();
        await pickCell(...c.edit);
        await key("7", "Digit7", 55);
        await until(`${editor}?.value === "7"`);
        await key("Enter", "Enter", 13);
        await until(`!${editor} && document.activeElement?.dataset?.cell === ${J(c.next.join(":"))}`);
        await key("=", "Equal", 187);
        await until(`${editor}?.value === "="`);
        await app.send("Input.insertText", { text: c.formula.slice(1) });
        await until(`${editor}?.value === ${J(c.formula)}`);
        await until(`Number((document.querySelector(${Q(".dlv-rev")})?.textContent ?? "").match(/Rev (\\d+)/)?.[1] ?? 0) > ${before}`, 20_000);
        const saved = await rev();
        addNote("Budget", "A5", "Read again.");
        await until(drawn(marker(4, 0)), 45_000);

        assert.deepEqual(await app.run(`[${editor}?.value ?? null, document.activeElement === ${editor}, ${editor}?.closest("td")?.dataset.cell ?? null]`), [c.formula, true, c.next.join(":")], "still open on its cell, with the focus");
        assert.equal(await rev(), saved, "nothing more saved");
        await key("Escape", "Escape", 27);
        await until(`!${editor}`);
        assert.equal(await text(...c.next), c.was, "its cell as it was");
        if (c.sheet !== "Budget") {
          await tab(c.sheet);
          await until(`(document.querySelector(${J(td(0, 0))})?.textContent ?? "").includes("Levant")`);
          assert.equal(await text(...c.next), "", "never into the note's sheet");
        }
        console.log(`# note ${c.what}, notes read again: ${c.formula} still in its editor at Rev ${saved}`);
      } finally {
        await app.close();
      }
    });
  }
});

// Review 2 P2 (`#57262`): a sheet opened for the first time reads itself again as it is parsed, and that read overtakes the
// jump's own load. The note's cell is selected all the same, at once: nothing goes there again later. And brought into
// view (Review 2b, `#57779`), though its row is drawn only once the sheet is parsed: once, never again after that.
describe("#55923 · a note on a sheet not opened yet", { skip: browserSkip }, () => {
  test("pressed in the Notes list, or opened by its link: its sheet in view, its cell selected, shown and in the formula bar", { timeout: 600_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
    const { glue } = await engine();
    const app = await openApp({ width: 1440, height: 900, signal: t.signal });
    try {
      const project = rows(app.hub, "project")[0]?.id ?? null;
      const title = `Sheets jump ${Date.now().toString(36)}`;
      cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
      const id = registerKept(app.hub, { project, thread, name: "Regional Budget.xlsx", mime: XLSX, bytes: book(glue, ["Long", "More", "Late", "Left"]) });
      const addNote = (sheet_name, range, body) => {
        const out = J(cmd(app.hub, "deliverable.note_add", { deliverable: id, selector: { kind: "cells", sheet_name, range }, body, send: true }, thread));
        const note = /"(dnt_[0-9A-Z]{26})"/.exec(out)?.[1];
        assert.ok(note, `note_add named its note: ${out.slice(0, 300)}`);
        return note;
      };
      const here = addNote("Budget", "B2", "Check this figure.");
      const there = addNote("Notes", "A2", "Which teams?");
      const deep = addNote("Long", "A120", "And this row?");
      const deeper = addNote("More", "A130", "And that one?");
      const late = addNote("Late", "A120", "Once it is drawn?");
      const left = addNote("Left", "A130", "Scrolled away first?");
      const MAIN = "section.dlv:not([data-placement=inline])";
      const { Q, until, click, center, td } = pageKit(app, MAIN);
      const at = () =>
        app.run(`(() => { const td = document.querySelector(${Q('td[data-cell][aria-selected="true"]')}); const w = document.querySelector(${Q(".dlv-grid-wrap")})?.getBoundingClientRect(); const r = td?.getBoundingClientRect(); return { tab: document.querySelector(${Q('.dlv-tab[aria-selected="true"]')})?.textContent.trim() ?? null, cell: td?.dataset.cell ?? null, bar: document.querySelector(${Q(".dlv-formula input")})?.value ?? null, shown: !!r && !!w && r.top >= w.top && r.bottom <= w.bottom }; })()`);
      // Well inside the timer's reread (15 s), which once went there by accident.
      const lands = async (want, what) => {
        const by = Date.now() + 6_000;
        let got = await at();
        while (J(got) !== J(want) && Date.now() < by) {
          await sleep(50);
          got = await at();
        }
        assert.deepEqual(got, want, what);
      };
      const press = async (note) => {
        const head = `[data-note="${note}"] .dlv-note-head`;
        await until(`!!document.querySelector(${J(head)})`);
        const p = await center(head);
        await click(p.x, p.y);
      };
      const go = (note) => app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)}, note: ${J(note)} } }), true)`);
      const BUDGET = { tab: "Budget", cell: "1:1", bar: "120", shown: true };
      const NOTES_A2 = { tab: "Notes", cell: "1:0", bar: "Gulf and Levant teams merge", shown: true };
      const LONG_A120 = { tab: "Long", cell: "119:0", bar: "Long 120", shown: true };
      const MORE_A130 = { tab: "More", cell: "129:0", bar: "More 130", shown: true };
      const top = () => app.run(`document.querySelector(${Q(".dlv-grid-wrap")}).scrollTop`);
      const fresh = async () => {
        await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "none" } }), window.__old = true)`);
        await app.send("Page.reload", { ignoreCache: false });
        await app.until("typeof __pill !== 'undefined' && !window.__old && !!document.querySelector('.col')", 30_000);
      };
      const onTab = (name) => until(`!!document.querySelector(${Q(".dlv-sheet-tools")}) && document.querySelector(${Q('.dlv-tab[aria-selected="true"]')})?.textContent.trim() === ${J(name)}`, 30_000);

      // Every page from here on can hold back a sheet's rows; reloaded so the app opens under it.
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD_PROGRESS });
      await fresh();
      await go(here);
      await until(`document.querySelector(${J(td(1, 1))})?.getAttribute("aria-selected") === "true"`, 30_000);
      await lands(BUDGET, "a note on the sheet in view");
      await press(there);
      await lands(NOTES_A2, "pressed in the list, its sheet never opened");
      await press(here);
      await lands(BUDGET, "and back");
      await press(there);
      await lands(NOTES_A2, "again, both sheets opened before");

      // Far down sheets not opened yet: the second from one already scrolled as far, its rows still drawn at the switch.
      await press(deep);
      await lands(LONG_A120, "pressed in the list, far down a sheet never opened");
      assert.ok((await top()) > 0, "scrolled to");
      await press(deeper);
      await lands(MORE_A130, "and from there, far down another");
      await press(deep);
      await lands(LONG_A120, "back, the sheet opened before");

      // Scrolled away, the note's cell still selected: an edit saved draws the sheet again and never goes back to it.
      const rev = `Number((document.querySelector(${Q(".dlv-rev")})?.textContent ?? "").match(/Rev (\\d+)/)?.[1] ?? 0)`;
      const before = await app.run(rev);
      const away = () => app.run(`(document.querySelector(${Q(".dlv-grid-wrap")}).scrollTo(0, 0), true)`);
      await away();
      await until(`document.querySelector(${Q(".dlv-grid-wrap")}).scrollTop === 0`);
      const bold = await center(`${MAIN} .dlv-tool[aria-label="Bold"]`);
      await click(bold.x, bold.y);
      await until(`Number(getComputedStyle(document.querySelector(${J(`${td(119, 0)} .dlv-cell-v`)})).fontWeight) >= 600`);
      await until(`${rev} > ${before}`, 20_000);
      await sleep(1_000);
      assert.equal(await top(), 0, "saved and drawn again: still where the person scrolled to");
      assert.equal((await at()).cell, "119:0", "the note's cell still the one selected");

      // The rows held back, as while a big sheet is parsed: the jump goes on (the cell's text is in the bar) with its row
      // not drawn. Once it is, the cell is brought into view.
      const heldBack = async (note, r, text) => {
        await press(here);
        await lands(BUDGET, "on a short sheet: no row so far down");
        await app.run("(window.__holdRows = [], true)");
        await press(note);
        await until(`window.__holdRows.length > 0 && document.querySelector(${Q(".dlv-formula input")})?.value === ${J(text)}`);
        assert.equal(await app.run(`!!document.querySelector(${J(td(r, 0))})`), false, "its row not drawn yet");
      };
      await heldBack(late, 119, "Late 120");
      await app.run("window.__letRows()");
      await lands({ tab: "Late", cell: "119:0", bar: "Late 120", shown: true }, "brought into view once its row is drawn");
      // Scrolled by hand before that: left where the person is.
      await heldBack(left, 129, "Left 130");
      const wrapAt = await center(`${MAIN} .dlv-grid-wrap`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: wrapAt.x, y: wrapAt.y, deltaX: 0, deltaY: 40 });
      await sleep(300);
      await app.run("window.__letRows()");
      await until(`(document.querySelector(${J(`${td(129, 0)} .dlv-cell-v`)})?.textContent ?? "").trim() === "Left 130"`);
      await sleep(500);
      const kept = await at();
      assert.deepEqual([kept.cell, kept.shown], ["129:0", false], "scrolled by hand first: never taken to it");
      assert.ok((await top()) < 200, "still near the top");

      // A fresh page, the note in its address: its sheet opened for it.
      await fresh();
      await go(there);
      await onTab("Notes");
      await lands(NOTES_A2, "opened by its link");
      await fresh();
      await go(deep);
      await onTab("Long");
      await lands(LONG_A120, "far down, opened by its link");
      assert.ok((await top()) > 0, "scrolled to");
      console.log("# note jump: list (sheet not opened) · back · again · link → Notes!A2; list · from a scrolled sheet · link → Long!A120, More!A130 in view, never pulled back after a save; rows held back → Late!A120 in view once drawn, Left!A130 left alone after a wheel");
    } finally {
      await app.close();
    }
  });
});

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "ipad-landscape", width: 1180, height: 820, touch: true, mobile: false },
  { name: "ipad-portrait", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];

/** The pictures: the fill handle's dashed target and its results, Find and replace with its matches, the function hint. */
async function shots(app, { glue, registerKept, project, thread, MAIN }) {
  mkdirSync(SHOTS, { recursive: true });
  const manifest = [];
  const k = pageKit(app, MAIN);
  const snap = async (name, extra = {}) => {
    await sleep(450);
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
    const facts = await app
      .run(`(() => ({ overflowX: document.documentElement.scrollWidth > innerWidth + 1, clipped: [...document.querySelectorAll('.dlv-ss-find,.dlv-ss-hint,[role=menu]')].filter((m) => m.getClientRects().length > 0).filter((m) => { const r = m.getBoundingClientRect(); return r.left < -0.5 || r.right > innerWidth + 0.5 || r.top < -0.5 || r.bottom > innerHeight + 0.5; }).length, live: !!document.querySelector(".dlv-live") }))()`)
      .catch(() => null);
    manifest.push({ name, ...facts, ...extra });
  };
  let n = 0;
  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const theme of ["dark", "light"]) {
      // Each picture on a file of its own, as it opened: no earlier picture's edits under it.
      const id = registerKept(app.hub, { project, thread, name: `Regional Budget ${++n}.xlsx`, mime: XLSX, bytes: book(glue) });
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await k.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
      await k.until(`(document.querySelector(${J(k.td(1, 4))})?.textContent ?? "").includes("405")`, 30_000);
      await sleep(400);
      const base = `sheets-3b-${device.name}-${theme}`;
      // (a) The fill handle dragged from E2 to E5: the dashed target, then the totals filled.
      await k.pickCell(1, 4);
      const release = await k.dragFill(4, 4, { hold: true });
      await k.until(`document.querySelectorAll(${k.Q(".dlv-ss-fill-preview")}).length >= 3`);
      await snap(`${base}-fill-drag`);
      await release();
      await k.until(`(document.querySelector(${J(k.td(4, 4))})?.textContent ?? "").includes("633")`, 20_000);
      await snap(`${base}-fill-done`);
      // (b) Find and replace open over its matches.
      await app.run(`(document.querySelector(${J(k.td(0, 0))})?.focus(), true)`);
      await k.key("H", "KeyH", 72, CTRL | SHIFT);
      await k.until(`!!document.querySelector(${k.Q(".dlv-ss-find")})`);
      await app.run(`(document.querySelector(${k.Q(".dlv-ss-find-q")}).focus(), true)`);
      await app.send("Input.insertText", { text: "Levant" });
      await k.key("Enter", "Enter", 13);
      await k.until(`/\\d/.test(document.querySelector(${k.Q(".dlv-ss-find-n")})?.textContent ?? "")`);
      await app.run(`(document.querySelector(${k.Q('input[aria-label="Replace with"]')}).focus(), true)`);
      await app.send("Input.insertText", { text: "Levantine" });
      await snap(`${base}-find-replace`);
      await k.key("Escape", "Escape", 27);
      await k.until(`!document.querySelector(${k.Q(".dlv-ss-find")})`);
      // (c) A formula typed in the formula bar: its reference outlined and the function hint open.
      await k.pickCell(6, 4);
      const bar = await k.center(`${MAIN} .dlv-formula input`);
      assert.ok(bar, `${base}: the formula bar has a box to press`);
      await k.click(bar.x, bar.y);
      await app.send("Input.insertText", { text: "=SUM(B2:D2)+CO" });
      // Open and placed, its options laid out: never a picture of no hint.
      await k.until(`(() => { const h = document.querySelector(${k.Q(".dlv-formula > .dlv-ss-hint")}); return !!h && h.style.getPropertyValue("--ss-hint-room") > "" && [...h.querySelectorAll("[role=option]")].some((o) => o.getBoundingClientRect().height > 0); })()`);
      await snap(`${base}-formula-hint`, { geo: await app.run(hintGeo(k.Q)) });
      await k.key("Escape", "Escape", 27);
      await k.key("Escape", "Escape", 27);
      // (d) The function hint in the grid's bottom-right cell: over the cell, moved in from the edge (Review 1 M7).
      const edge = await app.run(edgeCellAt(k.Q));
      await k.pickCell(edge.r, edge.c);
      await k.key("Enter", "Enter", 13);
      await k.until(`!!document.querySelector(${k.Q("input.dlv-cell-input")})`);
      await app.send("Input.insertText", { text: "=SU" });
      await k.until(`document.querySelector(${k.Q(".dlv-ss-hint")})?.style.getPropertyValue("--ss-hint-room") > ""`);
      await snap(`${base}-hint-edge`, { fit: await app.run(hintFit(k.Q, "input.dlv-cell-input")), geo: await app.run(hintGeo(k.Q)) });
      await k.key("Escape", "Escape", 27);
      await k.key("Escape", "Escape", 27);
      await app.run(`(document.querySelector(${k.Q(".dlv-grid-wrap")}).scrollTo(0, 0), true)`);
      await sleep(200);
      // (e) Replace all over an unfinished search (Review 1 M4a): Notes' parse held back, the toast says so.
      await k.pickCell(0, 0);
      await k.key("H", "KeyH", 72, CTRL | SHIFT);
      await k.until(`!!document.querySelector(${k.Q(".dlv-ss-find")})`);
      await app.run(`(window.__holdProgress.sheet = 1, true)`);
      // The bar drawn (a phone's is the top Find and the Replace row at its foot, portaled out of the surface since
      // Office Find routing): its fields and its Replace all, whichever bar it is.
      const shown = (sel) => `[...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length > 0)`;
      for (const [field, value] of [[".dlv-ss-find-q", "Gulf"], ['input[aria-label="Replace with"]', "GCC"]]) {
        await app.run(`(() => { const i = ${shown(field)}; i.focus(); i.select(); return true; })()`);
        await app.send("Input.insertText", { text: value });
      }
      const all = await app.run(`(() => { const acts = [...document.querySelectorAll(".dlv-ss-find-act, .dlv-mfind-act")]; const b = acts.find((b) => b.getClientRects().length > 0 && (b.getAttribute("aria-label") || b.textContent).trim() === "Replace all"); if (b) { b.click(); return null; } return { acts: acts.map((x) => (x.getAttribute("aria-label") || x.textContent).trim()), finds: document.querySelectorAll(".dlv-ss-find").length }; })()`);
      // No Replace all shown to press (by its name, the desktop panel's or the phone's Find): a failure, never a skip.
      if (all) assert.fail(`${base}: no Replace all shown in Find ${J(all)}`);
      await k.until(`(document.querySelector(${k.Q(".dlv-notice span")})?.textContent ?? "").includes("Search unfinished")`, 45_000);
      await app.run(`(window.__holdProgress.sheet = null, true)`);
      await snap(`${base}-replace-partial`, { said: await app.run(`document.querySelector(${k.Q(".dlv-notice span")})?.textContent.trim() ?? ""`) });
      await k.key("Escape", "Escape", 27);
    }
  }
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  await app.send("Emulation.clearDeviceMetricsOverride");
  writeFileSync(join(SHOTS, "manifest.json"), JSON.stringify(manifest, null, 2));
  assert.deepEqual(manifest.filter((m) => m.overflowX || m.clipped > 0 || m.live).map((m) => m.name), [], "no picture scrolls sideways, clips a panel or shows the thread line");
  assert.deepEqual(manifest.filter((m) => m.name.endsWith("-hint-edge") && !m.fit?.inside).map((m) => `${m.name} ${J(m.fit)}`), [], "the edge hint inside the grid, on every device");
  assert.deepEqual(manifest.filter((m) => m.name.endsWith("-hint-edge")).flatMap((m) => hintGeoFaults(m.geo).map((f) => `${m.name} ${f}`)), [], "the hint's Pill geometry on every device and theme");
  assert.deepEqual(manifest.filter((m) => m.name.endsWith("-formula-hint")).flatMap((m) => hintGeoFaults(m.geo).map((f) => `${m.name} ${f}`)), [], "the formula bar's hint in Pill geometry on every device and theme");
  assert.deepEqual(manifest.filter((m) => /-(?:ipad-[a-z]+|phone)-(?:dark|light)-(?:hint-edge|formula-hint)$/.test(m.name) && !m.geo?.coarse).map((m) => m.name), [], "a finger's devices match (pointer: coarse)");
  assert.deepEqual(manifest.filter((m) => m.name.endsWith("-replace-partial") && !/Search unfinished/.test(m.said ?? "")).map((m) => m.name), [], "the unfinished search said on every device");
}
