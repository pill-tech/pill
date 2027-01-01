// PO-1B's built-in document editor, with no page: the engine's drawn blocks matched to the blocks `crates/office`
// numbers (only where the text reads the same, so the runs cover exactly the text edits count in), runs as checked
// styles, a selection's formatting, a table's previewed cells, the outline, kept places, paragraph splits; and the
// view read as source for what it must (and must never) hold.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const [M, SF, RL] = await loadMany(["deliverables/office/docModel", "deliverables/office/symbolFonts", "deliverables/office/redlineModel"]);

const HERE = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(HERE, "../src/deliverables/office");
const code = (name) =>
  asEnglish(readFileSync(resolve(OFFICE, name), "utf8"), { tr: "" })
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

const para = (i, text, style_id = null) => ({ block_index: i, kind: "paragraph", style_id, text });
const tbl = (i) => ({ block_index: i, kind: "table", style_id: null, text: "a\tb" });
const ep = (text, s = {}, extra = {}) => ({ t: "p", runs: [{ t: "text", text, s }], ...extra });

test("engine blocks are taken only where their text reads the same, and the lists stay in step", () => {
  const blocks = [para(0, "Title"), tbl(1), para(2, "Body"), para(3, "Changed"), para(4, "End")];
  const engine = [ep("Title"), { t: "tbl", rows: [] }, ep("Body"), ep("Different"), { t: "sect" }, ep("End")];
  const out = M.alignBlocks(blocks, engine);
  assert.equal(out.length, 5);
  assert.equal(out[0], engine[0]);
  assert.equal(out[1], engine[1]);
  assert.equal(out[2], engine[2]);
  assert.equal(out[3], null, "a paragraph that reads differently draws its plain text");
  assert.equal(out[4], engine[5], "section breaks are skipped; the mismatch consumed one paragraph only");
});

test("an extra engine paragraph is looked past; a missing one leaves the rest matched", () => {
  const blocks = [para(0, "A"), para(1, "B"), para(2, "C")];
  const extra = [ep("A"), ep("(split)"), ep("B"), ep("C")];
  assert.deepEqual(M.alignBlocks(blocks, extra).map((b) => b && b.runs[0].text), ["A", "B", "C"]);
  const short = [ep("A"), ep("C")];
  assert.deepEqual(M.alignBlocks(blocks, short).map((b) => b && b.runs[0].text), ["A", null, "C"]);
  assert.deepEqual(M.alignBlocks(blocks, []), [null, null, null]);
});

test("a tracked deletion is not the paragraph's text: matching and drawing leave it out", () => {
  const block = { t: "p", runs: [{ t: "text", text: "Keep " }, { t: "text", text: "gone", tc: { k: "del" } }, { t: "text", text: "this", s: { b: true } }] };
  assert.equal(M.alignBlocks([para(0, "Keep this")], [block])[0], block);
  assert.deepEqual(M.shownRuns(block), [
    { text: "Keep ", css: "" },
    { text: "this", css: "font-weight:700" },
  ]);
  assert.deepEqual(M.shownRuns(null), []);
});

test("run styles: weight, slant, lines and a checked colour only", () => {
  assert.equal(M.runCss({ b: true, i: true, u: "single", strike: true, color: "1F4E79" }), "font-weight:700;font-style:italic;text-decoration:underline line-through;color:#1F4E79");
  assert.equal(M.runCss({ u: "none" }), "");
  assert.equal(M.runCss({ color: "#abcdef" }), "color:#abcdef");
  for (const bad of ["red;background:url(x)", "auto", "12345", "expression(1)"]) assert.equal(M.runCss({ color: bad }), "", bad);
  assert.equal(M.runCss(undefined), "");
});

test("a selection shows a format pressed only when all of it has it", () => {
  const b = { t: "p", runs: [{ t: "text", text: "Bold", s: { b: true } }, { t: "text", text: " plain", s: {} }] };
  assert.equal(M.selectionFormat(b, 0, 4).bold, true);
  assert.equal(M.selectionFormat(b, 2, 6).bold, false);
  assert.equal(M.selectionFormat(b, 6, 2).bold, false, "either direction");
  assert.equal(M.selectionFormat(b, 0, 0).bold, false, "an empty range is the whole paragraph");
  assert.equal(M.selectionFormat({ t: "p", runs: [{ t: "text", text: "x", s: { u: "double", dstrike: true } }] }, 0, 0).underline, true);
  assert.equal(M.selectionFormat({ t: "p", runs: [{ t: "text", text: "x", s: { u: "double", dstrike: true } }] }, 0, 0).strike, true);
  assert.equal(M.selectionFormat(null, 0, 1), null);
  assert.equal(M.selectionFormat({ t: "p", runs: [] }, 0, 1), null);
});

test("table cells past the engine's preview are shown empty and not editable", () => {
  const grid = M.tableGrid({ block_index: 1, rows: 3, cols: 2, preview: [["a", "b"], ["c"]] });
  assert.deepEqual(grid, [
    ["a", "b"],
    ["c", null],
    [null, null],
  ]);
  assert.deepEqual(M.tableGrid(undefined), []);
});

test("the outline: Title and headings, by block, at most 120 characters", () => {
  const items = M.docOutline([para(0, "Report", "Title"), para(1, "Body"), para(2, "Results", "Heading2"), para(3, "   ", "Heading1"), tbl(4), para(5, "x".repeat(200), "Heading1")]);
  assert.deepEqual(
    items.map((o) => [o.id, o.depth]),
    [
      ["b0", 0],
      ["b2", 1],
      ["b5", 0],
    ],
  );
  assert.equal(items[2].title.length, 120);
});

test("kept places: the capability map's blocks and the engine's read-only paragraphs", () => {
  const locked = new Set(["block:3", "slide:0/shape:2"]);
  assert.equal(M.blockLocked(locked, 3), true);
  assert.equal(M.blockLocked(locked, 2), false);
  assert.equal(M.blockLocked(locked, 2, { t: "p", ro: true }), true);
});

test("splits and new paragraphs: never inside a surrogate pair; plain text after a heading", () => {
  assert.deepEqual(M.splitAt("Hello world", 5), { head: "Hello", tail: " world" });
  assert.deepEqual(M.splitAt("a😀b", 2), { head: "a", tail: "😀b" });
  assert.deepEqual(M.splitAt("ab", 9), { head: "ab", tail: "" });
  assert.equal(M.nextParagraphStyle("Heading2"), undefined);
  assert.equal(M.nextParagraphStyle("Title"), undefined);
  assert.equal(M.nextParagraphStyle("Quote"), "Quote");
  assert.equal(M.nextParagraphStyle(null), undefined);
  assert.equal(M.styleLabel("Heading3"), "Heading 3");
  assert.equal(M.styleLabel("Title"), "Title");
  assert.equal(M.styleLabel(undefined), "Text");
});

test("the view stages typed operations only and keeps RTL text's direction", () => {
  const src = code("DocumentEditor.tsx");
  for (const used of ["paragraphTextOps(", "runFormatOps(", "paragraphStyleOps(", "alignmentOps(", "insertParagraphOps(", "deleteParagraphOps(", "planCellEdit(", "anchorFromText(", "alignBlocks("]) assert.ok(src.includes(used), used);
  assert.match(src, /props\.api\.stage\(/);
  assert.match(src, /dir="auto"/);
  assert.match(src, /class="dlv-paper dlv-doc dlv-office-doc"/);
  assert.match(src, /role="toolbar" aria-label="Document tools"/);
  assert.match(src, /import "\.\/css\/document\.css";/);
  // Never the drawing engine's own edits, never the old tiers.
  assert.doesNotMatch(src, /"docx\.edit"|"docx\.table"|onUpgrade/);
  // Edits read the session's current document, never a signal just written.
  assert.match(src, /const liveDoc = \(\) => props\.api\.session\.view\.inspection\.document;/);
});

test("a new paragraph takes the direction of the one it follows (#18966 P2-6)", () => {
  const ar = [para(0, "التقرير السنوي"), para(1, "نظرة عامة"), para(2, "")];
  const en = [para(0, "Annual report"), para(1, "Overview")];
  assert.equal(M.documentRtl(ar), true);
  assert.equal(M.documentRtl(en), false);
  assert.equal(M.documentRtl([]), false);
  // The engine's own word wins, even over the text.
  assert.equal(M.paragraphBidi({ t: "p", ps: { bidi: true } }, "Latin first", false), true);
  assert.equal(M.paragraphBidi({ t: "p", ps: { bidi: false } }, "عربي", true), false);
  // Else the text's first letter; an empty or letterless paragraph follows the document.
  assert.equal(M.paragraphBidi(null, "مرحبا — hello", false), true);
  assert.equal(M.paragraphBidi(null, "Hello مرحبا", true), false);
  assert.equal(M.paragraphBidi(null, "", true), true);
  assert.equal(M.paragraphBidi(null, "١٢٣ — 45", false), false);
  assert.equal(M.paragraphBidi(undefined, undefined, true), true);
  const src = code("DocumentEditor.tsx");
  assert.equal((src.match(/insertParagraphOps\([^;]*bidiAfter\(/g) ?? []).length, 2, "the split and Add paragraph both pass a direction");
});

test("open drafts are flushed before a save or close; a refused edit keeps its words; IME Enter never splits (#18966)", () => {
  const src = code("DocumentEditor.tsx");
  // P1-2: the box or table cell being typed in is committed, and staged, before Save or close decides.
  assert.match(src, /props\.api\.onFlush\(async \(\) => \{\s*if \(cellNow\) commitCell\(\);\s*await commitEdit\(\);\s*await pendingCommit;/);
  assert.match(src, /onCleanup\(\s*props\.api\.onFlush\(/);
  // M5: a refused edit puts the typed text back in its box.
  assert.match(src, /\.then\(\(ok\) => \{\s*if \(!ok\) keepDraft\(at, after\);/);
  // M6 (and #21955 residual 1): the composition check comes first in the paragraph box, before Escape or Enter is read.
  const box = src.slice(src.indexOf("const onEditKey = (e: KeyboardEvent) => {"));
  const guard = box.indexOf("if (e.isComposing || e.keyCode === 229) return;");
  assert.ok(guard >= 0);
  assert.ok(guard < box.indexOf('if (e.key === "Escape") {'), "an IME's Escape never closes the box");
  assert.ok(guard < box.indexOf('if (e.key === "Enter") {'), "an IME's Enter never splits");
  assert.ok(guard < box.indexOf("e.preventDefault()"));
});

test("a paragraph's alignment tool is on for what the engine says, and for none where it is not known", () => {
  const p = (ps) => ({ t: "p", runs: [], ...(ps ? { ps } : {}) });
  assert.equal(M.alignmentShown(p()), "left", "none said is left");
  assert.equal(M.alignmentShown(p({ align: "left" })), "left");
  assert.equal(M.alignmentShown(p({ align: "center" })), "center");
  assert.equal(M.alignmentShown(p({ align: "right" })), "right");
  assert.equal(M.alignmentShown(p({ align: "justify" })), "justify");
  assert.equal(M.alignmentShown(p({ align: "distribute" })), "justify");
  assert.equal(M.alignmentShown(p({ align: "both" })), "justify");
  // Right to left: left is the paragraph's start, drawn at the right, so neither side's tool is pressed.
  assert.equal(M.alignmentShown(p({ bidi: true })), null);
  assert.equal(M.alignmentShown(p({ bidi: true, align: "right" })), null);
  assert.equal(M.alignmentShown(p({ bidi: true, align: "center" })), "center");
  assert.equal(M.alignmentShown(p({ align: "start" })), null, "a word the tools do not set presses none");
  assert.equal(M.alignmentShown(null), null, "no engine block, no tool on");
  // Drawn at the right with neither a direction nor an alignment of its own (Arabic or Hebrew words, a number alone in
  // an Arabic document): no side is pressed until one is set, and then that one.
  assert.equal(M.alignmentShown(p(), "rtl"), null);
  assert.equal(M.alignmentShown(p({ align: "left" }), "rtl"), "left");
  assert.equal(M.alignmentShown(p({ align: "center" }), "rtl"), "center");
  assert.equal(M.alignmentShown(p({ align: "right" }), "rtl"), "right");
  assert.equal(M.alignmentShown(p({ bidi: false }), "ltr"), "left", "said to run left to right");
  assert.equal(M.alignmentShown(p(), "ltr"), "left");
  const src = code("DocumentEditor.tsx");
  assert.match(src, /pressed=\{toolAlign\(\) === a\.id\}/, "each alignment tool says whether it is on");
});

test("a paragraph set to the left stands at the left, its words Arabic or not; a right-to-left one's left is its start", () => {
  const css = (ps) => M.paragraphCss({ t: "p", ps });
  assert.equal(css({ align: "left" }), "text-align:left");
  assert.equal(css({ align: "left", bidi: false }), "text-align:left");
  assert.equal(css({ align: "left", bidi: true }), "", "Word's left of a right-to-left paragraph is its start, the right");
  assert.equal(css({}), "", "none said: the page's own start, by its words");
  assert.equal(css({ align: "right", bidi: true }), "text-align:right");
  assert.equal(M.paragraphCss({ t: "p", lst: "bullet", ps: { indL: 36 } }), "--_ind:36pt", "a list item's indent, for the stylesheet to set its marker within");
  assert.equal(M.paragraphCss({ t: "p", ps: { indL: 36 } }), "margin-inline-start:36pt");
});

test("a paragraph's or a cell's direction: the file's word, else its letters, else what it stands in; a figure still reads left to right", () => {
  const d = (...a) => { const r = M.textDirection(...a); return `${r.dir}${r.isolate ? "+ltr" : ""}`; };
  assert.equal(d(true, "Latin first", false), "rtl");
  assert.equal(d(false, "عربي", true), "ltr");
  assert.equal(d(undefined, "عربي", false), "rtl");
  assert.equal(d(undefined, "Gulf", true), "ltr", "Latin letters stay left under Arabic headers");
  assert.equal(d(undefined, "3 عقود", false), "rtl");
  for (const n of ["42", "1,250.00", "-42", "12%", "—"]) {
    assert.equal(d(undefined, n, true), "rtl+ltr", n);
    assert.equal(d(undefined, n, false), "ltr", n);
    assert.equal(d(true, n, false), "rtl+ltr", n);
  }
  assert.equal(M.leansRtl(["البند", "42", "Total", "السفر"]), true);
  assert.equal(M.leansRtl(["Total", "7"]), false);
  assert.equal(M.leansRtl(["البند", "Total", "7"]), null, "as many of each: neither");
  assert.equal(M.leansRtl(["7", ""]), null);
  const src = code("DocumentEditor.tsx");
  assert.match(src, /data-block=\{String\(b\.block_index\)\}\s*dir=\{look\(\)\.dir\}/, "never `auto`: a picked picture's tools are not its words");
  // One rule for paragraphs and cells: the file's own word, `false` too.
  assert.match(src, /const directionOf = \(b: DocBlock\) => textDirection\(shownOf\(\)\.get\(b\.block_index\)\?\.ps\?\.bidi, /);
  assert.match(src, /alignmentShown\(engineOf\(\)\.get\(b\.block_index\), directionOf\(b\)\.dir\)/);
  assert.equal(d(undefined, "", true), "rtl", "nothing yet: nothing to isolate");
  assert.equal(d(undefined, "  ", true), "rtl");
});

test("a number alone stands under its column's header; a merged row is not read, nor an engine row of another length", () => {
  const none = () => undefined;
  assert.deepEqual(M.columnsRtl([["Region", "المنطقة", "", "7"], ["Gulf", "Gulf", "אזור", "8"]], none), [false, true, true, undefined]);
  assert.deepEqual(M.columnsRtl([["ملخص"], ["Region", "المنطقة"], ["1", "2"]], none), [false, true], "a merged title row stands over no one column");
  assert.deepEqual(M.columnsRtl([["Q3 ملخص", "Total"]], (r, c) => (c === 0 ? true : undefined)), [true, false], "by the header as drawn");
  assert.deepEqual(M.columnsRtl([], none), []);
  const cell = (bidi) => ({ blocks: [{ t: "p", ps: bidi === undefined ? {} : { bidi }, runs: [{ t: "text", text: "other words by now" }] }] });
  const table = { t: "tbl", rows: [{ cells: [cell(true), cell(false), cell()] }, { cells: [cell(true)] }] };
  assert.deepEqual([0, 1, 2].map((c) => M.cellBidi(table, 0, c, 3)), [true, false, undefined], "by its place, whatever it reads");
  assert.equal(M.cellBidi(table, 1, 0, 3), undefined, "a merged row's cells stand elsewhere");
  assert.equal(M.cellBidi(null, 0, 0, 1), undefined);
  assert.equal(M.cellBidi(table, 5, 0, 3), undefined);
});

test("the edge a paragraph's words are set against: its end, the middle, or (none said) its start", () => {
  const at = (ps, rtl) => M.setAside({ t: "p", ps }, rtl);
  assert.equal(at({ align: "right" }, false), "end");
  assert.equal(at({ align: "left" }, true), "end", "Arabic words with no direction of their own");
  assert.equal(at({ align: "left", bidi: true }, true), null, "Word's left of a right-to-left paragraph is its start");
  for (const [ps, rtl] of [[{ align: "left" }, false], [{ align: "right" }, true], [{ align: "justify" }, true], [{}, false]]) assert.equal(at(ps, rtl), null);
  assert.equal(at({ align: "center" }, true), "center");
  assert.equal(M.setAside(null, true), null);
  assert.match(code("DocumentEditor.tsx"), /"is-set-end": aside\(\) === "end", "is-set-center": aside\(\) === "center"/);
});

test("a list marker: the engine's own, a symbol font's glyph as a bullet, none for a level numbered none", () => {
  const of = (text, s = {}, lst = "number") => M.listMarker({ t: "p", lst, ilvl: 0, marker: { text, s } });
  assert.equal(of("IV.").text, "IV.");
  assert.equal(of("4.a ").text, "4.a");
  assert.equal(of("\uF0B7", {}, "bullet").text, "•");
  assert.equal(of(""), null);
  assert.equal(M.listMarker({ t: "p", marker: { text: "1." } }), null, "no list item");
  assert.equal(M.listMarker(null), null);
  // A long one is told from what its gutter and indent hold.
  assert.deepEqual(["1.", "xviii.", "10.12.", "Article IV."].map((t) => of(t).long), [false, false, false, true]);
  // Its look: weight, slant, colour, size and font, a symbol font's left out; never a line or a ground.
  assert.equal(of("1.", { b: true, color: "C00000", sz: 14, u: "single", hl: "#ffff00" }).css, "font-weight:700;color:#C00000;font-size:14pt");
  assert.doesNotMatch(of("1.", { font: "Wingdings" }).css, /font-family/);
  assert.match(of("1.", { font: "Courier New" }).css, /font-family/);
  // Drawn apart from the words, with no text of its own.
  const src = code("DocumentEditor.tsx");
  assert.match(src, /<span class="dlv-list-marker" aria-hidden="true" data-find-skip>\s*<span data-marker=\{m\(\)\.text\} style=\{m\(\)\.css\} \/>\s*<\/span>/);
  assert.ok(src.indexOf('class="dlv-list-marker"') < src.indexOf("<span data-text"), "before the words, never among them");
});

test("an open box keeps its marker, indent and side as its words are staged: matched to the words now, held while the engine draws", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /const live = allBlocks\(\)\.slice\(0, DOC_BLOCKS_MOST\);\s*const aligned = alignBlocks\(live, engineBlocks\(\)\);/, "never matched to the block held as it was drawn");
  assert.match(src, /const was = open !== null \? shownEngine\.get\(open\) : undefined;\s*if \(open !== null && was && m\.has\(open\) && !aligned\[[^\n]*\]\) m\.set\(open, was\);/);
  // A table held under an open cell keeps its rows: made anew, they would take the box away as it saves itself.
  assert.match(src, /const shown = createMemo\(\(\) => tables\(\)\.get\(b\.block_index\)\);\s*const grid = createMemo\(\(\) => tableView\(shown\(\)\)\);/);
  // What goes wrong without it: the words staged read as no paragraph the box was drawn from.
  const held = [para(0, "First item")];
  const staged = [{ ...ep("First item more"), lst: "bullet", ilvl: 0, marker: { text: "•", s: {} } }];
  assert.equal(M.alignBlocks(held, staged)[0], null);
  assert.equal(M.alignBlocks([para(0, "First item more")], staged)[0], staged[0]);
});

test("Insert column left and right are the sides as drawn: a table set right to left has its next column on the left", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /const asDrawn = \(id: TableTool, block: number\): TableTool => \(!rtlTables\(\)\.has\(block\) \? id : id === "col-left" \? "col-right" : id === "col-right" \? "col-left" : id\);/);
  assert.match(src, /const ops = tableToolOps\(drawn, at, rows, cols\);[\s\S]{0,240}TABLE_TOOLS\.find\(\(x\) => x\.id === id\)!\.label/, "said as pressed, done as drawn");
});

test("a table's column order is the file's (`w:bidiVisual`): body tables in order, never a nested one's, nor what a tracked change keeps", () => {
  const t = (pr, cell = "<w:p/>") => `<w:tbl><w:tblPr>${pr}<w:tblW w:w="0"/></w:tblPr><w:tr><w:tc>${cell}</w:tc></w:tr></w:tbl>`;
  const of = (body) => M.parseTableDirections(`<w:document><w:body>${body}<w:sectPr/></w:body></w:document>`);
  const on = "<w:bidiVisual/>";
  assert.deepEqual(of(t(on) + t("") + t('<w:bidiVisual w:val="1"/>') + t('<w:bidiVisual w:val="true"/>') + t('<w:bidiVisual w:val="on"></w:bidiVisual>')), [true, false, true, true, true]);
  assert.deepEqual(of(["0", "false", "off"].map((v) => t(`<w:bidiVisual w:val="${v}"/>`)).join("") + t(on)), [false, false, false, true]);
  assert.deepEqual(of(t("", t(on)) + t(on, t('<w:bidiVisual w:val="0"/>')) + t("")), [false, true, false], "a nested table is its cell's");
  assert.deepEqual(of(`<w:sdt><w:sdtContent>${t(on)}</w:sdtContent></w:sdt><w:p><w:r><w:txbxContent>${t(on)}</w:txbxContent></w:r></w:p>${t("")}`), [true, false], "through a content control, never a text box");
  assert.deepEqual(of(t(`<w:tblPrChange><w:tblPr>${on}</w:tblPr></w:tblPrChange>`) + t(on)), [false, true]);
  assert.deepEqual(of(t("")), [], "none says so: nothing read");
});

test("the real drawing engine: no alignment said is none, a list item brings its marker and its level's indent, a cell its direction", async () => {
  const { Engine } = await import("@p10node/office-engine/core");
  const { zipEntries, zipOf } = await import("./zip.mjs");
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const p = (text, pr = "") => `<w:p><w:pPr>${pr}</w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;
  const li = (text, num, lvl, more = "") => p(text, `<w:numPr><w:ilvl w:val="${lvl}"/><w:numId w:val="${num}"/></w:numPr>${more}`);
  const table = (pr) => `<w:tbl><w:tblPr>${pr}<w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr/>${p("42", "<w:bidi/>")}</w:tc></w:tr></w:tbl>`;
  const body = p("ملخص") + p("ملخص", '<w:jc w:val="left"/>') + li("one", 2, 0) + li("in", 2, 1) + li("in two", 2, 1) + li("بند", 2, 0, "<w:bidi/>") + p("apart") + li("on", 2, 0) + li("dot", 1, 0) + table("") + table("<w:bidiVisual/>");
  const bytes = new Uint8Array(zipOf(zipEntries(glue.create_blank("docx")).map((e) => (e.name === "word/document.xml" ? { name: e.name, data: Buffer.from(e.data.toString("utf8").replace("<w:body><w:p/>", `<w:body>${body}`), "utf8") } : e))));
  const drawn = [];
  const engine = new Engine((event, data) => event === "docx:blocks" && drawn.push(...data));
  try {
    await engine.open(bytes.slice().buffer, { name: "lists.docx" });
    await engine.call("docx.start");
  } finally {
    engine.dispose();
  }
  const blocks = glue.inspect_document(bytes).document.blocks;
  const aligned = M.alignBlocks(blocks, drawn);
  assert.equal("align" in aligned[0].ps, false, "no `w:jc`, no alignment");
  assert.equal(M.alignmentShown(aligned[0], "rtl"), null);
  assert.equal(M.paragraphCss(aligned[1]).split(";")[0], "text-align:left");
  assert.equal(M.alignmentShown(aligned[1], "rtl"), "left");
  assert.deepEqual(aligned.map((e) => M.listMarker(e)?.text ?? ""), ["", "", "1.", "1.", "2.", "2.", "", "3.", "•", "", ""]);
  assert.deepEqual([2, 3].map((i) => M.indentOf(aligned[i])), [36, 72], "a level further in");
  assert.equal(M.cellBidi(aligned[9], 0, 0, 1), true);
  // Every item it reads as one of a list has a marker: none is counted here.
  assert.ok(drawn.every((e) => !e.lst || typeof e.marker?.text === "string"));
  const facts = await M.docxFacts(bytes);
  assert.deepEqual(facts.rtlTables, [false, true]);
  // An edit to the document alone: the styles and lists as read, the tables' directions read again.
  const edited = await M.docxFacts(new Uint8Array(zipOf(zipEntries(bytes).map((e) => (e.name === "word/document.xml" ? { name: e.name, data: Buffer.from(e.data.toString("utf8").replace("<w:bidiVisual/>", ""), "utf8") } : e)))));
  assert.deepEqual(edited.rtlTables, []);
  assert.equal(edited.styles, facts.styles);
});

test("the real engines: a Word symbol (`w:sym`) is a mark of its own, never a letter of the words; an edit beside it keeps it", async () => {
  const { Engine } = await import("@p10node/office-engine/core");
  const { docxOf, para: p, section, symbol, words } = await import("./docx-fixture.mjs");
  const { zipEntries } = await import("./zip.mjs");
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const TICK = symbol("Wingdings", "F0FC", '<w:color w:val="1F7A3D"/>');
  const bytes = docxOf(p(words("Shipped ") + TICK + words(" on Friday")) + p(symbol("Symbol", "F0B7")) + p(words("After")) + section(11906, 16838), Buffer.alloc(0));
  const drawn = [];
  const engine = new Engine((event, data) => event === "docx:blocks" && drawn.push(...data));
  try {
    await engine.open(bytes.slice().buffer, { name: "symbols.docx" });
    await engine.call("docx.start");
  } finally {
    engine.dispose();
  }
  const blocks = glue.inspect_document(bytes).document.blocks;
  const aligned = M.alignBlocks(blocks, drawn);
  // Every paragraph is matched, the one after a symbol and one that is nothing else too, and draws its words' own runs.
  assert.deepEqual(blocks.map((b) => b.text), ["Shipped  on Friday", "", "After"]);
  assert.ok(aligned.every(Boolean), JSON.stringify(aligned));
  // The symbol: its font, its code and its colour, apart from the words. Read as text ("\u00FC"), it would be a stray
  // letter in them, and its paragraph matched to nothing.
  const marks = aligned.map((b) => b.runs.filter((r) => r.t !== "text"));
  assert.deepEqual(marks.map((m) => m.map((r) => [r.t, r.sym])), [[["ref", { font: "Wingdings", char: "F0FC" }]], [["ref", { font: "Symbol", char: "F0B7" }]], []]);
  assert.equal(marks[0][0].s.color, "#1f7a3d");
  // Edit draws it where it stands, in its own colour and never its font, and it adds nothing to the words.
  const tick = { text: "", css: "color:#1f7a3d", sym: { char: "\u2713" } };
  const shown = aligned.map((b) => M.shownRuns(b));
  assert.deepEqual(shown, [[{ text: "Shipped ", css: "" }, tick, { text: " on Friday", css: "" }], [{ text: "", css: "", sym: { char: "\u2022" } }], [{ text: "After", css: "" }]]);
  assert.deepEqual(shown.map((r) => r.map((x) => x.text).join("")), blocks.map((b) => b.text));
  // Typed on either side of it, or formatted across it: still there, as written. Never deleted along with words.
  const xml = (b) => zipEntries(b).find((e) => e.name === "word/document.xml").data.toString("utf8");
  const range = (start, end, expect_text, new_text) => ({ op: "docx_replace_text_range", block_index: 0, start, end, expect_text, new_text });
  for (const op of [range(0, 7, "Shipped", "Sent"), range(8, 8, "", "it"), range(18, 18, "", " noon"), { op: "docx_set_run_format", block_index: 0, expect_text: "Shipped  on Friday", format: { italic: true } }])
    assert.ok(xml(glue.apply_operations(bytes, JSON.stringify([op]))).includes('<w:sym w:font="Wingdings" w:char="F0FC"/>'), JSON.stringify(op));
  assert.throws(() => glue.apply_operations(bytes, JSON.stringify([range(4, 12, "ped  on ", "")])), (e) => e.code === "unsupported");
});

test("a symbol's character: a symbol font's by its code, any other font's as it is, none for a code nothing knows", () => {
  assert.equal(SF.symbolChar("Wingdings", "F0FC"), "\u2713");
  assert.equal(SF.symbolChar("wingdings ", "00fc"), "\u2713", "a code some writers leave without its F000");
  assert.equal(SF.symbolChar("Wingdings", "F0FE"), "\u{1F5F9}");
  assert.equal(SF.symbolChar("Wingdings 2", "F052"), "\u2611");
  assert.equal(SF.symbolChar("Wingdings 3", "F022"), "\u2B62");
  assert.equal(SF.symbolChar("Webdings", "F061"), "\u2714");
  assert.equal(SF.symbolChar("Symbol", "F061"), "\u03B1");
  assert.equal(SF.symbolChar("Symbol", "F0E1"), "\u27E8", "the angle bracket Noto Symbols CF draws");
  assert.equal(SF.symbolChar("Wingdings", "F020"), " ");
  assert.equal(SF.symbolChar("Segoe UI Symbol", "2611"), "\u2611");
  for (const [font, char] of [["Wingdings", "F0FF"], ["Symbol", "F0F0"], ["Symbol", "F080"], ["Wingdings", "2713"], ["Marlett", "F061"], ["Arial", "D800"], ["Arial", "0007"], ["Wingdings", "zz"], ["Wingdings", undefined], [undefined, "F0FC"]])
    assert.equal(SF.symbolChar(font, char), null, `${font} ${char}`);
});

test("symbols among links, tracked changes and a cell's words: each where it stands, the words' text whole", () => {
  const sym = (char = "F0FC", more = {}) => ({ t: "ref", text: "\u00FC", s: { font: '"Wingdings", serif' }, sym: { font: "Wingdings", char }, ...more });
  const t = (text) => ({ t: "text", text, s: {} });
  const TICK = { text: "", css: "", sym: { char: "\u2713" } };
  // One struck is not the document's; one no table knows keeps its place.
  assert.deepEqual(M.shownRuns({ t: "p", runs: [sym("F0FC", { tc: { k: "del" } }), sym("F0FF"), t("a")] }), [{ text: "", css: "", sym: { char: null } }, { text: "a", css: "" }]);
  const runs = M.shownRuns({ t: "p", runs: [t("see "), t("our"), sym("F0FC", { tc: { k: "ins" } }), t(" site"), sym()] });
  const link = [{ from: 4, to: 12, safe: "https://example.com/" }];
  const linked = M.linkedPieces(runs, "see our site", link);
  assert.deepEqual(linked.map((p) => [p.text, p.sym?.char, !!p.link]), [["see ", undefined, false], ["our", undefined, true], ["", "\u2713", true], [" site", undefined, true], ["", "\u2713", false]]);
  assert.deepEqual(M.linkedPieces([TICK], "", link), [TICK], "a paragraph that is nothing else");
  const mark = (what, from, to, key, text = "") => ({ what, from, to, key, text, colour: 0 });
  const pieces = RL.redlinePieces(linked, "see our site", [mark("ins", 4, 12, "i"), mark("comment", 0, 7, "c"), mark("del", 7, 7, "d", "old")]);
  assert.equal(pieces.filter((p) => !p.struck).map((p) => p.text).join(""), "see our site");
  assert.deepEqual(pieces.filter((p) => p.sym).map((p) => [p.added?.key, p.comments]), [["i", []], [undefined, []]]);
  assert.equal(pieces.filter((p) => p.struck).length, 1, "words struck beside a symbol are drawn once");
  // The box their paragraph or cell opens in shows them till something is typed: as text, one no table knows left out.
  assert.equal(M.keptSymbols(M.shownRuns({ t: "p", runs: [sym(), sym("F0FF"), t("a"), sym("F04A")] })), "\u2713\uFE0E\u263A\uFE0E");
  assert.deepEqual([M.keptSymbols([]), M.keptSymbols([{ text: "a", css: "" }]), M.keptSymbols(M.shownRuns({ t: "p", runs: [sym("F0FF")] }))], [undefined, undefined, undefined]);
  // Alone over a bottom border it is no horizontal line, whichever engine says so; one struck leaves the line.
  const bordered = (...runs) => ({ t: "p", ps: { bBottom: { style: "single" } }, runs });
  const empty = { block_index: 0, kind: "paragraph", text: "" };
  assert.deepEqual([bordered(sym()), bordered(sym("F0FF")), bordered(sym("F0FC", { tc: { k: "del" } })), bordered()].map((e) => M.isRule(empty, e)), [false, false, true, true]);
  assert.equal(M.isRule({ ...empty, format: { horizontal_rule: true } }, bordered(sym())), false);
  // Its paragraph's mark struck, a symbol kept in it stays in Clean and Simple.
  const gone = (text, ...runs) => RL.goesWithMark(text, { t: "p", runs }, { struck: true });
  assert.deepEqual([gone(""), gone("", sym()), gone("", sym("F0FC", { tc: { k: "del" } })), gone("a", t("a"))], [true, false, true, false]);
  assert.deepEqual([RL.goesWithMark("", null, { struck: false }), RL.goesWithMark("", null, null)], [false, false]);
  // A cell: its paragraphs' words and symbols, only where they read as the cell does.
  const cell = (...paras) => ({ blocks: paras.map((runs) => ({ t: "p", runs })) });
  const table = { t: "tbl", rows: [{ cells: [cell([sym()]), cell([t("Done "), sym()], [t("next")]), cell([t("plain")])] }] };
  assert.deepEqual(M.cellSymbols(table, 0, 0, 3, ""), [TICK]);
  assert.deepEqual(M.cellSymbols(table, 0, 1, 3, "Done \nnext").map((p) => p.sym?.char ?? p.text), ["Done ", "\u2713", "\n", "next"]);
  assert.deepEqual(M.cellSymbols(table, 0, 1, 3, "Done it\nnext"), [], "ahead of the engine: its words alone");
  assert.deepEqual(M.cellSymbols(table, 0, 1, 2, "Done \nnext"), [], "a merged row's cells stand at other places");
  assert.deepEqual([M.cellSymbols(table, 0, 2, 3, "plain"), M.cellSymbols(null, 0, 0, 1, "")], [[], []]);
});

test("the real engines: words typed in a cell that holds a symbol are written round it, line by line, and the symbol stays", async () => {
  const [O] = await loadMany(["deliverables/office/officeOps"]);
  const { Engine } = await import("@p10node/office-engine/core");
  const { docxOf, para: p, section, symbol, words } = await import("./docx-fixture.mjs");
  const { zipEntries } = await import("./zip.mjs");
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const TICK = symbol("Wingdings", "F0FC");
  const STAR = symbol("Wingdings", "F0AB");
  const BR = "<w:r><w:br/></w:r>";
  const tc = (inner, props = "") => `<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/>${props}</w:tcPr>${inner}</w:tc>`;
  const tr = (...cells) => `<w:tr>${cells.join("")}</w:tr>`;
  const file = docxOf(
    `<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/><w:gridCol/><w:gridCol/></w:tblGrid>${[
      tr(tc(p(words("Yes ") + TICK + words(" No"))), tc(p(TICK)), tc(p(TICK + words(" Done")))),
      tr(tc(p(words("One ") + TICK) + p(words("two") + BR + words("three ") + STAR + words(" four"))), tc(p(words("plain"))), tc(p(words("a") + TICK + words("b") + STAR + words("c")))),
      tr(tc(p(words("Wide ") + TICK), '<w:gridSpan w:val="2"/>'), tc(p(words("end")))),
      tr(tc(p(words("top")), '<w:vMerge w:val="restart"/>'), tc(p(words("Up ") + TICK)), tc(p(words("x")))),
      tr(tc(p(""), "<w:vMerge/>"), tc(p(words("Low ") + TICK)), tc(p(words("y")))),
    ].join("")}</w:tbl>${p(words("After"))}${section(11906, 16838)}`,
    Buffer.alloc(0),
  );
  const draw = async (bytes) => {
    const drawn = [];
    const engine = new Engine((event, data) => event === "docx:blocks" && drawn.push(...data));
    try {
      await engine.open(bytes.slice().buffer, { name: "cells.docx" });
      await engine.call("docx.start");
    } finally {
      engine.dispose();
    }
    return drawn.find((b) => b.t === "tbl");
  };
  const tableOf = (bytes) => glue.inspect_document(bytes).document.tables[0];
  const cellsOf = (bytes) => M.tableCells(tableOf(bytes));
  const xml = (bytes) => zipEntries(bytes).find((e) => e.name === "word/document.xml").data.toString("utf8");
  /** A cell as the file has it: its words, `*` for each symbol, `|` a line break, `/` between paragraphs. */
  const reads = (bytes, r, c) => {
    const cell = xml(bytes).split("<w:tr>")[r + 1].split("<w:tc>")[c + 1].split("</w:tc>")[0];
    return cell.split("</w:p>").slice(0, -1).map((q) => [...q.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>|<w:sym |<w:br\/>/g)].map((m) => m[1] ?? (m[0] === "<w:br/>" ? "|" : "*")).join("")).join("/");
  };
  const table = await draw(file);
  /** `after` left in a cell's box, over the drawing `drawn`: what is staged, and the file then. */
  const type = (bytes, r, c, after, drawn = table) => {
    const cells = cellsOf(bytes);
    const spans = M.cellSpans(drawn, r, c, cells[r].length, cells[r][c]);
    assert.ok(spans, `${r}:${c} is written in place`);
    const ops = O.cellSpanOps(O.cellWrite(0, r, c, spans, after));
    return ops.length ? glue.apply_operations(bytes, JSON.stringify(ops)) : bytes;
  };

  // Why it is: the engine writes no whole cell that holds one, nor a range across it.
  const refused = (ops) => assert.throws(() => glue.apply_operations(file, JSON.stringify(ops)), (e) => e.code === "unsupported");
  assert.equal(cellsOf(file)[0][0], "Yes  No");
  refused(O.tableCellOps(0, 0, 0, "Yes  No", "Yes  Now"));
  refused(O.tableCellRangeOps(0, 0, 0, 0, "Yes  No", 0, 7, "Maybe"));

  for (const [r, c, after, want] of [
    [0, 0, "Yes  Now", "Yes * Now"],
    [0, 0, "Yes, it  No", "Yes, it * No"],
    [0, 0, "Maybe", "Maybe*"],
    [0, 0, "Maybe so", "Maybe so*"],
    // Put right on both sides of it before the box saved itself: it stays between the same words.
    [0, 0, "Yes!  No way", "Yes! * No way"],
    [0, 0, "Yess  Go", "Yess * Go"],
    // Changed right up to it on one side and further on on the other: a new word stays whole on the side it was put.
    [0, 0, "Yes!  So No", "Yes! * So No"],
    [0, 0, "Yes ok  No no", "Yes ok * No no"],
    [0, 0, "Yes  So Now", "Yes * So Now"],
    [0, 0, "Yep  No", "Yep * No"],
    [0, 0, "", "*"],
    [0, 1, "Passed", "*Passed"],
    [0, 2, "It is Done", "*It is Done"],
    [1, 0, "One twothree  fours", "One */two|three * fours"],
    [1, 0, "One 2three  four", "One */2|three * four"],
    [1, 0, "New", "New*/|*"],
    [1, 0, "Ones two!three  4", "Ones */two!|three * 4"],
    [1, 2, "", "**"],
    [1, 2, "aXc", "a*X*c"],
    [2, 0, "Wide open", "Wide open*"],
    [3, 1, "Up on", "Up on*"],
    [4, 1, "Low on", "Low on*"],
  ])
    assert.equal(reads(type(file, r, c, after), r, c), want, `${r}:${c} ${JSON.stringify(after)}`);

  // An edit up to a symbol or a line's end stays on the side it was typed, whatever letters it has in common with the other
  // (`*` and `|` stand in the cell as they are read back).
  const one = (cell) => {
    const inner = cell.split(/([*|])/).map((x) => (x === "*" ? TICK : x === "|" ? BR : x && words(x))).join("");
    return docxOf(`<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/></w:tblGrid>${tr(tc(p(inner)))}</w:tbl>${p(words("After"))}${section(11906, 16838)}`, Buffer.alloc(0));
  };
  for (const [cell, want] of [
    ["57*44", "57*74"],
    ["12*50", "25*50"],
    ["Yes *50", "Yes *1.5"],
    ["10*20|5*50", "10*59|5*50"],
    ["two*|two three", "not*|two three"],
    // One word written over by two, the last of them starting (or the first ending) as the old one did.
    ["Yes *no", "Yes *ok not"],
    ["Yes *50", "Yes *1 5"],
    ["55* 15", "65 17* 15"],
    // Changed on both sides, with no space on one of them.
    ["Yes *no", "Yes, *no not"],
  ]) {
    const was = one(cell);
    assert.equal(reads(was, 0, 0), cell);
    assert.equal(reads(type(was, 0, 0, want.replace(/[*|]/g, ""), await draw(was)), 0, 0), want, `${cell} typed over`);
  }

  // The box holds no line breaks, so a cell of more than one line that nobody typed in, or one already saved, is no edit.
  const lines = cellsOf(file)[1][0];
  assert.deepEqual(O.cellSpanOps(O.cellWrite(0, 1, 0, M.cellSpans(table, 1, 0, 3, lines), lines.replaceAll("\n", ""))), []);
  // A cell without one is written whole, as ever; so is one the drawing says nothing of.
  assert.equal(M.cellSpans(table, 1, 1, 3, "plain"), null);
  assert.deepEqual([M.cellSpans(null, 0, 0, 3, "Yes  No"), M.cellSpans(undefined, 0, 0, 3, "Yes  No"), M.cellSpans(table, 9, 0, 3, "")], [null, null, null]);

  // Typed on while the page still draws what was there before (the box saves itself at each pause).
  let bytes = file;
  for (const [after, want] of [["Yes!  No", "Yes! * No"], ["Yes!!  No", "Yes!! * No"], ["Yes!!  No way", "Yes!! * No way"], ["Gone", "Gone*"], ["Gone home", "Gone home*"]]) {
    bytes = type(bytes, 0, 0, after);
    assert.equal(reads(bytes, 0, 0), want, "over the first drawing");
  }
  for (const [r, c, first, then, want] of [[0, 1, "Pas", "Passed", "*Passed"], [0, 2, "It is Done", "It is all Done", "*It is all Done"], [1, 0, "One twothree  fours", "One and twothree  fours", "One and */two|three * fours"], [1, 2, "aXc", "aXYc", "a*XY*c"]])
    assert.equal(reads(type(type(file, r, c, first), r, c, then), r, c), want, `${r}:${c} typed on`);

  const edit = (r, c, before, after, tracking) => M.planCellEdit({ block: 0, row: r, col: c }, table, 3, before, after, tracking);
  // The drawing never catching up: where the symbols stand is known from what was last written, however many saves ago it was drawn.
  for (const [r, c, ...typed] of [
    [0, 0, "Yes No", "YesNo", "Yes so No", "No", "So no", "Yes, so no"],
    [1, 0, "One two", "Onetwo three", "two", "two four", "One two four", "four"],
    [1, 2, "abXc", "aXc", "Xc", "Xbc", "c", "abc"],
  ]) {
    let [b, left] = [file, null];
    for (const after of typed) {
      const { ops, left: now } = M.planCellEdit({ block: 0, row: r, col: c }, table, cellsOf(b)[r].length, cellsOf(b)[r][c], after, false, left);
      b = glue.apply_operations(b, JSON.stringify(ops));
      left = now;
      assert.equal(cellsOf(b)[r][c].replaceAll("\n", ""), after, JSON.stringify(typed));
      const cells = cellsOf(b);
      assert.deepEqual(left, M.cellSpans(await draw(b), r, c, cells[r].length, cells[r][c]), `${JSON.stringify(typed)}: ${after}, as drawn anew`);
    }
  }
  // Asked at every key whether the box holds anything new: by its words alone, never lining them up.
  const asked = [];
  const edited = (before, after) => M.cellEdited(before, after, () => (asked.push(after), edit(1, 0, before, after, false)));
  const long = "word ".repeat(400);
  assert.deepEqual([edited(long, `${long}x`), edited("Yes  No", "Yes  Now"), edited("Yes  No", "Yes  No"), edited(lines, lines), asked.length], [true, true, false, false, 0]);
  assert.deepEqual([edited(lines, lines.replaceAll("\n", "")), asked.length], [false, 1], "only the line breaks the box drops");

  // While changes are tracked a cell of one line is written whole (docs-redline-ui.test.mjs types on in one), with the same
  // edit in place at hand should that be refused; one of more lines is written in place there too: whole, the engine
  // strikes every line of it and puts the words back as one.
  const inPlace = O.cellWrite(0, 0, 0, M.cellSpans(table, 0, 0, 3, "Yes  No"), "Maybe");
  assert.deepEqual(edit(0, 0, "Yes  No", "Maybe", true), { ops: O.tableCellOps(0, 0, 0, "Yes  No", "Maybe"), inPlace, left: null });
  assert.deepEqual(edit(1, 1, "plain", "words", true), { ops: O.tableCellOps(0, 1, 1, "plain", "words"), inPlace: null, left: null });
  assert.deepEqual(edit(0, 0, "Yes  No", "Maybe", false), { ops: O.cellSpanOps(inPlace), inPlace, left: [{ para: 0, start: 0, text: "Maybe" }, { para: 0, start: 5, text: "" }] });
  assert.deepEqual([true, false].map((t) => edit(0, 0, "Yes  No", "Yes  No", t).ops), [[], []]);
  const who = { author: "Me", date: "2026-12-30T00:00:00Z" };
  const doc = { ...glue.inspect_document(file).document, tables: [tableOf(file)], tracked_changes: { track_revisions_enabled: true, revisions: [] } };
  const tracked = RL.redlineOps(edit(1, 0, lines, "Ones two!three  4", true).ops, doc, who);
  assert.ok(tracked.length > 1 && tracked.every((o) => o.track_changes));
  const redlined = glue.apply_operations(file, JSON.stringify(tracked));
  assert.equal(cellsOf(redlined)[1][0].replaceAll("\n", ""), "Ones two!three  4");
  assert.equal(xml(redlined).split("<w:sym ").length, xml(file).split("<w:sym ").length);
  assert.match(xml(redlined), /<w:del /);
});

test("the real engines: words typed in a cell that holds a link, a picture, a note's mark or a comment are written round it, a link's own in it", async () => {
  const [O] = await loadMany(["deliverables/office/officeOps"]);
  const { Engine } = await import("@p10node/office-engine/core");
  const { commented, docxOf, drawing, endnote, footnote, link, para: p, section, words } = await import("./docx-fixture.mjs");
  const { zipEntries } = await import("./zip.mjs");
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
  const photo = (id) => drawing(id, "rId1", 95250, 95250);
  const BR = "<w:r><w:br/></w:r>";
  const PAGE = '<w:r><w:br w:type="page"/></w:r>';
  const field = `<w:fldSimple w:instr=" AUTHOR ">${words("Ana")}</w:fldSimple>`;
  const cells = {
    link: p(words("See ") + link("our site") + words(" now")),
    linkAlone: p(link("our site")),
    links: p(link("one") + link("two", "<w:b/>")),
    terms: p(words("See ") + link("terms") + words(" now")),
    theTerms: p(words("See the ") + link("terms") + words(" now")),
    aboutAlone: p(link("about us")),
    allAbout: p(words("all ") + link("about us") + words(" now")),
    picture: p(words("Logo ") + photo(1) + words(" here")),
    pictureAlone: p(photo(2)),
    linkedPicture: p(words("A ") + link("cap").replace("<w:r>", `${photo(3)}<w:r>`) + words(" z")),
    footnote: p(words("Price") + footnote + words(" net")),
    endnote: p(words("Cost ") + endnote),
    comment: p(words("Ask ") + commented(words("Ana")) + words(" soon")),
    lines: p(words("Top ") + link("map") + BR + words("two")) + p(words("three") + footnote + words(" four")),
    paged: p(words("a") + footnote + PAGE + words("b")) + p(words("b")),
    field: p(words("By ") + field + footnote + words(" now")),
    plain: p(words("plain")),
  };
  const names = Object.keys(cells);
  const at = (name) => names.indexOf(name);
  const tc = (inner, props = "") => `<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/>${props}</w:tcPr>${inner}</w:tc>`;
  const grid = (cols, rows) => `<w:tbl><w:tblPr/><w:tblGrid>${"<w:gridCol/>".repeat(cols)}</w:tblGrid>${rows.map((r) => `<w:tr>${r.join("")}</w:tr>`).join("")}</w:tbl>${p(words("After"))}`;
  const merged = grid(2, [
    [tc(p(words("top")), '<w:vMerge w:val="restart"/>'), tc(p(words("x")))],
    [tc(p(""), "<w:vMerge/>"), tc(cells.link)],
  ]);
  const file = docxOf(grid(1, names.map((n) => [tc(cells[n])])) + merged + section(11906, 16838), png, true);
  const draw = async (bytes) => {
    const drawn = [];
    const engine = new Engine((event, data) => event === "docx:blocks" && drawn.push(...data));
    try {
      await engine.open(bytes.slice().buffer, { name: "cells.docx" });
      await engine.call("docx.start");
    } finally {
      engine.dispose();
    }
    return drawn.filter((b) => b.t === "tbl");
  };
  const xml = (bytes) => zipEntries(bytes).find((e) => e.name === "word/document.xml").data.toString("utf8");
  const cellsOf = (bytes, k = 0) => M.tableCells(glue.inspect_document(bytes).document.tables[k]);
  /** A cell as the file has it: `[…]` a link, `#` a picture, `^` a note's mark, `{…}` what a comment is on, `|` a line break, `/` between paragraphs. */
  const AS = { "w:hyperlink": "[", "/w:hyperlink": "]", "w:drawing": "#", "w:footnoteReference": "^", "w:endnoteReference": "^", "w:commentRangeStart": "{", "w:commentRangeEnd": "}", "w:br": "|", "/w:p": "/" };
  const reads = (bytes, r, c = 0, k = 0) => {
    const cell = xml(bytes).split("<w:tbl>")[k + 1].split("<w:tr>")[r + 1].split("<w:tc>")[c + 1].split("</w:tc>")[0];
    return [...cell.matchAll(/<(\/?[\w:]+)[^>]*>([^<]*)/g)].map(([, tag, t]) => AS[tag] ?? (tag === "w:t" ? t : "")).join("").slice(0, -1);
  };
  const [table, beside] = await draw(file);
  /** The cell last written, its stretches as they were left: what the editor keeps while its page is still drawn as it was. */
  let left = null;
  const edit = (bytes, r, after, drawn = table, c = 0, k = 0) => {
    if (bytes === file) left = null;
    const cs = cellsOf(bytes, k);
    const block = k ? 2 : 0;
    const { comments } = glue.inspect_document(bytes).document;
    const { ops, left: now } = M.planCellEdit({ block, row: r, col: c }, drawn, cs[r].length, cs[r][c], after, false, left, comments);
    left = now;
    return ops.length ? glue.apply_operations(bytes, JSON.stringify(ops)) : bytes;
  };

  // Why it is: none of them is written whole.
  for (const n of names.slice(0, at("plain"))) {
    const was = cellsOf(file)[at(n)][0];
    assert.throws(() => glue.apply_operations(file, JSON.stringify(O.tableCellOps(0, at(n), 0, was, `${was}!`))), (e) => e.code === "unsupported", n);
  }

  for (const [n, after, want] of [
    ["link", "Go see our site now", "Go see [our site] now"],
    ["link", "See our new site now", "See [our new site] now"],
    ["link", "See our page now", "See [our page] now"],
    ["link", "See our sites now", "See [our sites] now"],
    ["link", "See our site, now", "See [our site], now"],
    ["link", "See our sites, now", "See [our sites], now"],
    ["link", "See allour site now", "See all[our site] now"],
    ["link", "See our site right now", "See [our site] right now"],
    // Put right on both sides of an edge before the box saved itself: each side keeps its own.
    ["link", "Seen our sites today", "Seen [our sites] today"],
    ["link", "See the plan now", "See [the plan] now"],
    ["link", "Seen our site right now", "Seen [our site] right now"],
    ["link", "Look at our site later", "Look at [our site] later"],
    ["link", "Maybe", "Maybe"],
    ["link", "", ""],
    ["linkAlone", "our site!", "[our site]!"],
    ["linkAlone", "our site, or call", "[our site], or call"],
    ["linkAlone", "On our site", "On [our site]"],
    ["linkAlone", "our sites and more", "[our sites] and more"],
    ["linkAlone", "the plan", "[the plan]"],
    ["links", "one, two", "[one], [two]"],
    ["links", "onetwos", "[one][twos]"],
    // Words that start as the link does: beside it all the same, put in or taken out.
    ["terms", "See the terms now", "See the [terms] now"],
    ["terms", "See tterms now", "See t[terms] now"],
    ["terms", "See terrms now", "See [terrms] now"],
    ["theTerms", "See terms now", "See [terms] now"],
    ["theTerms", "See the terms, the terms now", "See the [terms], the terms now"],
    ["aboutAlone", "all about us", "all [about us]"],
    ["aboutAlone", "about all us", "[about all us]"],
    ["terms", "See termsheet terms now", "See termsheet [terms] now"],
    ["terms", "See terms terms now", "See [terms] terms now"],
    ["terms", "See termsheet now", "See [termsheet] now"],
    ["allAbout", "about us now", "[about us] now"],
    ["links", "onetotwo", "[oneto][two]"],
    ["picture", "Logo  there", "Logo # there"],
    ["picture", "The logo  here!", "The logo # here!"],
    ["picture", "Gone", "Gone#"],
    ["picture", "", "#"],
    ["pictureAlone", "A photo", "#A photo"],
    ["linkedPicture", "A cape z", "A [#cape] z"],
    ["linkedPicture", "A  z", "A [#] z"],
    ["footnote", "Prices net", "Prices^ net"],
    ["footnote", "Price is net of tax", "Price^ is net of tax"],
    ["footnote", "Free", "Free^"],
    ["endnote", "Costs ", "Costs ^"],
    ["comment", "Ask Anna soon", "Ask {Anna} soon"],
    ["comment", "Asks Ana very soon", "Asks {Ana} very soon"],
    ["comment", "Ask Al and Ana soon", "Ask Al and {Ana} soon"],
    ["lines", "Top maptwothree four five", "Top [map]|two/three^ four five"],
    ["lines", "On top mapstwothree 4", "On top [maps]|two/three^ 4"],
    ["plain", "plainer", "plainer"],
  ])
    assert.equal(reads(edit(file, at(n), after), at(n)), want, `${n} ${JSON.stringify(after)}`);

  // A row beside a merge from above: the drawing says which cell is which.
  for (const [after, want] of [["See our sites now", "See [our sites] now"], ["Maybe", "Maybe"]]) assert.equal(reads(edit(file, 1, after, beside, 1, 1), 1, 1, 1), want);

  // Where it cannot be told, it is left for the engine to refuse, never written somewhere else: a paragraph a page ends
  // in, drawn as two. So are words of a field's result, which the field writes; those beside it are not.
  assert.equal(M.cellSpans(table, at("paged"), 0, 1, cellsOf(file)[at("paged")][0]), null);
  for (const [n, after] of [["paged", "a\nb\nbb"], ["field", "By Anna now"]]) assert.throws(() => edit(file, at(n), after), (e) => e.code === "unsupported", n);
  assert.equal(reads(edit(file, at("field"), "By Ana now, too"), at("field")), "By Ana^ now, too");

  // Typed on, the page drawn again after each save, as it is: every word kept, a word finished in the next pause its own link's.
  for (const [n, ...steps] of [
    ["link", ["See our sit now", "See [our sit] now"], ["See our site now", "See [our site] now"], ["See our site. now", "See [our site]. now"], ["See our site. It is new now", "See [our site]. It is new now"]],
    ["linkAlone", ["our site and", "[our site] and"], ["our site and more", "[our site] and more"], ["our page and more", "[our page] and more"]],
    ["footnote", ["Pric net", "Pric^ net"], ["Price net", "Price^ net"], ["Gone", "Gone^"], ["Gone home", "Gone home^"]],
    ["pictureAlone", ["Pho", "#Pho"], ["Photo", "#Photo"], ["", "#"]],
    // A comment left on no words, which the page then draws nothing of.
    ["comment", ["New", "New{}"], ["Newer", "Newer{}"], ["", "{}"], ["Back again", "{}Back again"], ["Back at it again", "{}Back at it again"]],
    ["comment", ["Ask  soon", "Ask {} soon"], ["Asks so", "Asks{} so"], ["Ask them so", "Ask them{} so"]],
  ]) {
    let bytes = file;
    for (const [after, want] of steps) {
      bytes = edit(bytes, at(n), after, (await draw(bytes))[0]);
      assert.equal(reads(bytes, at(n)), want, `${n}: ${JSON.stringify(after)}`);
    }
  }
  // Typed on while the page still draws what was there first: each word on the side of the link it was written on, so
  // that deleting back over it is never refused.
  for (const [n, ...steps] of [
    ["link", ["See our site. now", "See [our site]. now"], ["See our sit now", "See [our sit] now"]],
    ["link", ["See our sites. now", "See [our sites]. now"], ["See our si now", "See [our si] now"]],
    ["link", ["See all our site now", "See all [our site] now"], ["See our site now", "See [our site] now"]],
    ["linkAlone", ["our site.", "[our site]."], ["our sit", "[our sit]"]],
    ["linkAlone", ["our sites, ok", "[our sites], ok"], ["our si", "[our si]"]],
    ["linkAlone", ["Go", "[Go]"], ["Go on", "[Go] on"]],
    ["linkAlone", ["Goour site", "Go[our site]"], ["Go toour site", "Go to[our site]"], ["Go to our site", "Go to [our site]"], ["Go to site", "Go to [site]"]],
    ["links", ["one, two", "[one], [two]"], ["one, to", "[one], [to]"], ["oneto", "[one][to]"]],
    ["terms", ["See tterms now", "See t[terms] now"], ["See the terms now", "See the [terms] now"], ["See terms now", "See [terms] now"]],
    ["aboutAlone", ["allabout us", "all[about us]"], ["all about us", "all [about us]"], ["about us", "[about us]"]],
    ["linkedPicture", ["A caps, ok z", "A [#caps], ok z"], ["A cap z", "A [#cap] z"], ["A my cap z", "A my [#cap] z"]],
    ["lines", ["Top maps!twothree four", "Top [maps]!|two/three^ four"], ["Top matwothree four", "Top [ma]|two/three^ four"]],
  ])
    // By what was last written, as the editor keeps it, and by the words alone.
    for (const known of [true, false]) {
      let bytes = file;
      for (const [after, want] of steps) {
        if (!known) left = null;
        bytes = edit(bytes, at(n), after);
        const said = `${n}, over the first drawing${known ? "" : ", nothing kept"}: ${JSON.stringify(after)}`;
        assert.equal(reads(bytes, at(n)), want, said);
        if (known) assert.deepEqual(left, M.cellSpans((await draw(bytes))[0], at(n), 0, 1, cellsOf(bytes)[at(n)][0]), `${said}, as drawn anew`);
      }
    }

  // An address goes with the last words of its last link, never before.
  const rels = (bytes) => zipEntries(bytes).find((e) => e.name === "word/_rels/document.xml.rels").data.toString("utf8");
  assert.ok(rels(edit(file, at("link"), "Maybe")).includes("https://pill.dev/plan"));
});

test("a cell's box: its commit, its pause, its draft flag and Undo all go by what would be written over the cell", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /const \{ ops, inPlace, left \} = writeCell\(e, before, after\);\s*if \(!ops\.length\) return;\s*return props\.api\.stage\("Edit cell", ops, entered, inPlace\)/);
  assert.match(src, /return stageCell\(at!, before, after, entered\)\?\.then\(\(ok\) => \{\s*if \(!ok\) keepCellDraft\(at!, after\);/);
  assert.match(src, /before === null \? undefined : stageCell\(at!, before, words, entered\);/);
  assert.match(src, /if \(was === null \|\| !cellUnsaved\(e, was, words\)\) return null;/);
  assert.match(src, /before !== null && cellUnsaved\(c, before, cellDraftNow\)/);
  assert.match(src, /held === null \|\| !cellUnsaved\(c, held, cellDraftNow\)/);
  // Written as `OfficeView` stages it: tracked only where the hub offers the review and the file tracks.
  assert.match(src, /const tracking = untrack\(\(\) => props\.api\.redline\?\.\(\) === true\) && liveDoc\(\)\?\.tracked_changes\?\.track_revisions_enabled === true;[^}]*return planCellEdit\(at, [^\n]+, before, after, tracking, left, liveDoc\(\)\?\.comments\);/);
  assert.match(code("OfficeView.tsx"), /const who = untrack\(redline\) \? stamp\(\) : null;/);
});

test("a symbol as drawn: its font on the glyph alone, an unknown one said to be so, and symbols alone still seen in the open box", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /placeholder=\{keptSymbols\(runs\(\)\)\}\s*value=\{draft\(\)\}/);
  assert.match(src, /placeholder=\{keptSymbols\(symbols\(\)\)\}\s*value=\{cellDraft\(\)\}/);
  const view = readFileSync(resolve(OFFICE, "DocumentEditor.tsx"), "utf8");
  assert.match(view, /aria-label=\{s\.char === null \? t\("deliverables\.doc\.symbolUnknown"\) : s\.char\.trim\(\) \|\| t\("deliverables\.doc\.symbol"\)\}/, "a known space is a symbol, never an unknown one");
  assert.match(view, /title=\{s\.char === null \? t\("deliverables\.doc\.symbolUnknown"\)/);
  const css = readFileSync(resolve(OFFICE, "css/document.css"), "utf8");
  // A highlight is painted on the mark's own box, so that box is the words' font's, never the taller symbol font's.
  assert.match(css, /\n\.dlv-doc-sym\{line-height:1\}/);
  assert.match(css, /\.dlv-doc-sym::before\{content:attr\(data-sym\) "\\FE0E";font-family:"Pill Office Symbols"/);
  assert.match(css, /@media \(forced-colors:active\)\{\.dlv-doc-sym\.is-unknown::before\{background:CanvasText\}\}/);
});

test("the real engines: a symbol is marked as put in only where its own run was, beside whichever words", async () => {
  const { Engine } = await import("@p10node/office-engine/core");
  const { docxOf, para: p, section, symbol, words } = await import("./docx-fixture.mjs");
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const TICK = symbol("Wingdings", "F0FC");
  let id = 0;
  const ins = (inner) => `<w:ins w:id="${++id}" w:author="Maya Haddad" w:date="2026-12-14T10:00:00Z">${inner}</w:ins>`;
  const cell = (inner) => `<w:tbl><w:tblPr><w:tblW w:w="4000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>${p(inner)}</w:tc></w:tr></w:tbl>`;
  const bytes = docxOf(
    [
      p(words("Done ") + ins(TICK + words(" yes"))),
      p(words("Done ") + ins(words("yes ") + TICK) + words(" end")),
      p(words("Done ") + ins(words("a ")) + TICK + ins(words(" yes"))),
      p(words("Done ") + ins(words("a ") + TICK + words(" yes"))),
      p(words("Done ") + ins(TICK)),
      cell(ins(TICK + words(" yes"))),
    ].join("") + section(11906, 16838),
    Buffer.alloc(0),
  );
  const drawn = [];
  const engine = new Engine((event, data) => event === "docx:blocks" && drawn.push(...data));
  try {
    await engine.open(bytes.slice().buffer, { name: "tracked.docx" });
    await engine.call("docx.start");
  } finally {
    engine.dispose();
  }
  const doc = glue.inspect_document(bytes).document;
  const aligned = M.alignBlocks(doc.blocks, drawn);
  const marks = RL.redlineMarks(doc, RL.changeCards(doc.tracked_changes), [], new Map(), (k) => aligned[k]);
  const said = (pieces) => pieces.map((x) => (x.added ? `[${x.sym?.char ?? x.text}]` : x.sym?.char ?? x.text)).join("");
  const at = (k) => said(RL.redlinePieces(M.shownRuns(aligned[k]), doc.blocks[k].text, marks.paragraphs.get(k)?.marks ?? []));
  assert.deepEqual([0, 1, 2, 3].map(at), ["Done [\u2713][ yes]", "Done [yes ][\u2713] end", "Done [a ]\u2713[ yes]", "Done [a ][\u2713][ yes]"]);
  // Put in alone it is marked as words are: no change bar has to say it.
  assert.equal(at(4), "Done [\u2713]");
  assert.equal(marks.paragraphs.get(4).cards.length, 1);
  assert.equal(marks.paragraphs.get(4).wordless, false);
  assert.equal(said(RL.redlinePieces(M.cellSymbols(aligned[5], 0, 0, 1, " yes"), " yes", marks.tables.get(5).cells.get("0:0").marks)), "[\u2713][ yes]");
});

test("the real engines: a symbol is its own author's change beside anyone's words, and one struck is drawn struck where it stood", async () => {
  const { Engine } = await import("@p10node/office-engine/core");
  const { docxOf, para: p, section, symbol, words } = await import("./docx-fixture.mjs");
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const TICK = symbol("Wingdings", "F0FC", '<w:color w:val="1F7A3D"/><w:sz w:val="36"/>');
  const LARGE = symbol("Wingdings", "F0FC", '<w:sz w:val="52"/>');
  const CROSS = symbol("Wingdings", "F0FB");
  let id = 0;
  const change = (tag) => (who, inner, own = ++id) => `<w:${tag} w:id="${own}"${who ? ` w:author="${who}"` : ""} w:date="2026-12-14T10:00:00Z">${inner}</w:${tag}>`;
  const [ins, del, from, to] = ["ins", "del", "moveFrom", "moveTo"].map(change);
  const gone = (t) => `<w:r><w:delText xml:space="preserve">${t}</w:delText></w:r>`;
  const calibri = (t) => `<w:r><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri"/></w:rPr><w:delText xml:space="preserve">${t}</w:delText></w:r>`;
  const A = "Ann Lee";
  const B = "Bob Roy";
  const cell = (...paras) => `<w:tbl><w:tblPr><w:tblW w:w="4000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>${paras.map((x) => p(x)).join("")}</w:tc></w:tr></w:tbl>`;
  // Each paragraph, and what All markup draws: `A+[…]` put in by Ann, `B-[…]` struck by Bob, `>` moved.
  const cases = [
    [ins(A, words("a ")) + ins(B, TICK + words(" yes")), "A+[a ]B+[\u2713]B+[ yes]"],
    [ins(A, words("a ")) + ins(B, TICK) + ins(A, words(" yes")), "A+[a ]B+[\u2713]A+[ yes]"],
    [words("Done ") + del(A, TICK + gone(" yes")) + words(" end"), "Done A-[\u2713 yes] end"],
    [words("Done ") + del(A, gone("a ") + TICK + gone(" b ") + CROSS), "Done A-[a \u2713 b \u{1F5F6}]"],
    [words("Done ") + del(A, TICK) + words(" end"), "Done A-[\u2713] end"],
    [del(A, TICK), "A-[\u2713]"],
    // One written over another: the old one first, as the file has them, and never in the middle of the new words.
    [words("Done ") + del(A, TICK + gone(" yes")) + ins(B, CROSS + words(" no")), "Done A-[\u2713 yes]B+[\u{1F5F6}]B+[ no]"],
    [TICK + del(A, gone("old")) + CROSS + words("new"), "\u2713A-[old]\u{1F5F6}new"],
    [words("x") + del(B, TICK) + del(A, gone("yes")), "xB-[\u2713]A-[yes]"],
    [words("q") + ins(A, words("k") + del(B, TICK)), "qA+[k]B-[\u2713]"],
    [words("q") + from(A, TICK + words("mv")) + words("r"), "qA->[\u2713mv]r"],
    [words("q") + to(A, TICK + words("mv")) + words("r"), "qA+>[\u2713]A+>[mv]r"],
    // An id the file gives twice, and a change that names nobody.
    [del(A, gone("a") + TICK, 900) + words("m") + del(A, CROSS + gone("b"), 900), "A-[a\u2713]mA-[\u{1F5F6}b]"],
    [words("q") + del("", TICK + gone("z")), "q?-[\u2713z]"],
    // One deletion that came as two is one strike, with no gap in a word; a symbol kept between parts it.
    [words("q") + del(A, gone("wo") + TICK + gone("n")) + del(A, gone("rd")), "qA-[wo\u2713nrd]"],
    [words("q") + del(A, gone("a") + CROSS) + TICK + del(A, gone("b")), "qA-[a\u{1F5F6}]\u2713A-[b]"],
    // No symbol in it: drawn as it always was.
    [words("q") + del(A, gone("old")) + ins(B, words("new")), "qA-[old]B+[new]"],
    // A line of its own size, struck whole.
    [del(A, LARGE + `<w:r><w:rPr><w:sz w:val="52"/></w:rPr><w:delText xml:space="preserve"> Pilot</w:delText></w:r>`), "A-[\u2713 Pilot]"],
    // Its words in a font of their own, with no others in the line.
    [del(A, LARGE + calibri("a") + TICK + CROSS), "A-[\u2713a\u2713\u{1F5F6}]"],
  ];
  const cells = cell(words("one"), words("Done ") + del(B, TICK + gone(" yes")) + ins(A, CROSS), del(B, LARGE));
  const bytes = docxOf(cases.map(([x]) => p(x)).join("") + cells + section(11906, 16838), Buffer.alloc(0));
  const drawn = [];
  const engine = new Engine((event, data) => event === "docx:blocks" && drawn.push(...data));
  try {
    await engine.open(bytes.slice().buffer, { name: "authors.docx" });
    await engine.call("docx.start");
  } finally {
    engine.dispose();
  }
  const doc = glue.inspect_document(bytes).document;
  const aligned = M.alignBlocks(doc.blocks, drawn);
  const cards = RL.changeCards(doc.tracked_changes);
  const colours = new Map([[A, 1], [B, 2]]);
  const marksOf = (d) => RL.redlineMarks(d, cards, [], colours, (k) => aligned[k]);
  const marks = marksOf(doc);
  const drawnOf = (x) => x.sym?.char ?? x.text;
  const who = (m) => {
    const card = cards.find((c) => c.key === m.key);
    assert.equal(m.colour, colours.get(card.author) ?? 0, "its author's colour, and their card");
    return card.by ? card.by[0] : "?";
  };
  const said = (pieces) =>
    pieces.map((x) => (x.struck ? `${who(x.struck)}-${x.struck.what === "del" ? "" : ">"}[${x.struck.parts?.map(drawnOf).join("") ?? x.struck.text}]` : x.added ? `${who(x.added)}+${x.added.what === "ins" ? "" : ">"}[${drawnOf(x)}]` : drawnOf(x))).join("");
  const pieces = (k) => RL.redlinePieces(M.shownRuns(aligned[k]), doc.blocks[k].text, marks.paragraphs.get(k)?.marks ?? []);
  assert.deepEqual(cases.map((_, k) => said(pieces(k))), cases.map(([, want]) => want));
  // What is struck is no part of the text, nor of what the paragraph holds; it has its size, never its colour.
  assert.deepEqual(cases.map((_, k) => pieces(k).map((x) => x.text).join("")), cases.map((_, k) => doc.blocks[k].text));
  assert.deepEqual(M.shownRuns(aligned[2]).filter((r) => r.sym), []);
  assert.deepEqual(marks.paragraphs.get(2).marks[0].parts.map((x) => x.css), ["font-size:18pt", ""]);
  // Words struck beside a symbol have theirs too, or the one line through both would step from one to the other.
  assert.deepEqual(marks.paragraphs.get(17).marks[0].parts.map((x) => x.css), ["font-size:26pt", "font-size:26pt"]);
  // And a symbol has the font of the words by it, which its line is set by: a font of another height would set it higher or lower.
  const [family] = marks.paragraphs.get(18).marks[0].parts[1].css.split(";").filter((d) => d.startsWith("font-family:"));
  assert.match(family, /Calibri/);
  assert.deepEqual(marks.paragraphs.get(18).marks[0].parts.map((x) => x.css), [`font-size:26pt;${family}`, family, `font-size:18pt;${family}`, family]);
  assert.deepEqual(marks.paragraphs.get(16).marks.map((m) => [m.parts, m.after]), [[undefined, undefined], [undefined, undefined]]);
  // Marked in the words, a change of symbols alone needs no bar beside it.
  assert.deepEqual([1, 4, 5].map((k) => marks.paragraphs.get(k).wordless), [false, false, false]);
  // A cell's second paragraph: its own runs, at its own place in the cell's words.
  const at = cases.length;
  const inCell = marks.tables.get(at).cells.get("0:0").marks;
  assert.equal(said(RL.redlinePieces(M.cellSymbols(aligned[at], 0, 0, 1, "one\nDone \n"), "one\nDone \n", inCell)), "one\nDone B-[\u2713 yes]A+[\u{1F5F6}]\nB-[\u2713]");
  // A cell's words are all of the table's size, so a symbol struck among them is; one struck alone has its own.
  assert.deepEqual(inCell.filter((m) => m.parts).map((m) => m.parts.map((x) => x.css)), [["", ""], ["font-size:26pt"]]);
  // An edit ahead of the engine: the words struck alone, as the file's list has them, and no symbol guessed at.
  const ahead = marksOf({ ...doc, blocks: doc.blocks.map((b, k) => (k === 2 ? { ...b, text: "Done  end." } : b)) }).paragraphs.get(2);
  assert.deepEqual(ahead.marks.map((m) => [m.what, m.text, m.parts]), [["del", " yes", undefined]]);
});

test("the real engines: every paragraph of a cell, and a cell beside a merge from above, has its own symbols marked", async () => {
  const { Engine } = await import("@p10node/office-engine/core");
  const { docxOf, para: p, section, symbol, words } = await import("./docx-fixture.mjs");
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const TICK = symbol("Wingdings", "F0FC");
  const CROSS = symbol("Wingdings", "F0FB");
  let id = 0;
  const change = (tag) => (who, inner) => `<w:${tag} w:id="${++id}" w:author="${who}" w:date="2026-12-14T10:00:00Z">${inner}</w:${tag}>`;
  const [ins, del] = ["ins", "del"].map(change);
  const gone = (t) => `<w:r><w:delText xml:space="preserve">${t}</w:delText></w:r>`;
  const A = "Ann Lee";
  const B = "Bob Roy";
  const FROM = '<w:vMerge w:val="restart"/>';
  const ON = "<w:vMerge/>";
  const tc = (inner, merge = "") => `<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/>${merge}</w:tcPr>${[inner].flat().map((x) => p(x)).join("")}</w:tc>`;
  const table = (cols, ...rows) => `<w:tbl><w:tblPr><w:tblW w:w="6000" w:type="dxa"/></w:tblPr><w:tblGrid>${'<w:gridCol w:w="2000"/>'.repeat(cols)}</w:tblGrid>${rows.map((r) => `<w:tr>${r.join("")}</w:tr>`).join("")}</w:tbl>`;
  const own = (cell) => `<w:sdt><w:sdtContent>${cell}</w:sdtContent></w:sdt>`;
  const tables = [
    // Each paragraph of the cell reads by its own runs, not the first one's.
    table(1, [tc([ins(A, words("x")), words("Done ") + del(B, TICK + gone(" yes")), words("Also ") + ins(A, CROSS), words("Was ") + del(A, TICK)])]),
    // A merge that goes on at its right, then at its left: the engine leaves that cell out, `crates/office` counts it.
    table(3, [tc(words("a")), tc(words("b")), tc(words("m"), FROM)], [tc(words("c")), tc(ins(A, TICK)), tc("", ON)]),
    table(3, [tc(words("m"), FROM), tc(words("a")), tc(words("b"))], [tc("", ON), tc(ins(A, TICK)), tc(del(B, CROSS))]),
    // A cell in a content control, which `crates/office` does not count: which is which is not guessed.
    table(2, [tc(ins(A, TICK)), own(tc(words("z")))]),
    // Beside one, words are marked in every paragraph all the same.
    table(2, [tc([words("Scope"), words("Done ") + del(B, gone("old")) + ins(A, words("new")), words("Was ") + del(B, TICK + gone(" yes")), ins(A, CROSS)]), own(tc(words("z")))]),
  ];
  const bytes = docxOf(tables.join(p(words("-"))) + p("") + section(11906, 16838), Buffer.alloc(0));
  const drawn = [];
  const engine = new Engine((event, data) => event === "docx:blocks" && drawn.push(...data));
  try {
    await engine.open(bytes.slice().buffer, { name: "cells.docx" });
    await engine.call("docx.start");
  } finally {
    engine.dispose();
  }
  const doc = glue.inspect_document(bytes).document;
  const aligned = M.alignBlocks(doc.blocks, drawn);
  const note = RL.commentThreads([{ id: "7", author: B, text: "Which?", anchor: { block_index: doc.tables[4].block_index, row: 0, col: 0, para_index: 1, start: 0, end: 4 } }]);
  const marks = RL.redlineMarks(doc, RL.changeCards(doc.tracked_changes), note, new Map([[A, 1], [B, 2]]), (k) => aligned[k]);
  const char = (x) => x.sym?.char ?? x.text;
  const who = (m) => "?AB"[m.colour];
  /** What the page draws of a cell in All, and whether a change bar has to say it. */
  const cell = (k, row, col) => {
    const { cells } = doc.tables[k];
    const at = marks.tables.get(doc.tables[k].block_index)?.cells.get(`${row}:${col}`);
    const symbols = M.cellSymbols(aligned[doc.tables[k].block_index], row, col, cells[row].length, cells[row][col]);
    const said = RL.redlinePieces(symbols, cells[row][col], at?.marks ?? []).map((x) => (x.struck ? `${who(x.struck)}-[${x.struck.parts?.map(char).join("") ?? x.struck.text}]` : x.added ? `${who(x.added)}+[${char(x)}]` : char(x)));
    return [said.join(""), at?.wordless ?? null];
  };
  assert.deepEqual(cell(0, 0, 0), ["A+[x]\nDone B-[\u2713 yes]\nAlso A+[\u{1F5F6}]\nWas A-[\u2713]", false]);
  assert.deepEqual([doc.tables[1].cells[1].length, aligned[doc.tables[1].block_index].rows[1].cells.length], [3, 2], "the two count the merged row's cells otherwise");
  assert.deepEqual([0, 1, 2].map((c) => cell(1, 1, c)), [["c", null], ["A+[\u2713]", false], ["", null]]);
  assert.deepEqual([0, 1, 2].map((c) => cell(2, 1, c)), [["", null], ["A+[\u2713]", false], ["B-[\u{1F5F6}]", false]]);
  assert.deepEqual([doc.tables[3].cells[0].length, aligned[doc.tables[3].block_index].rows[0].cells.length], [1, 2]);
  assert.deepEqual(cell(3, 0, 0), ["", true], "a change the words cannot show has its change bar");
  assert.deepEqual([doc.tables[4].cells[0].length, aligned[doc.tables[4].block_index].rows[0].cells.length], [1, 2]);
  assert.deepEqual(cell(4, 0, 0), ["Scope\nDone B-[old]A+[new]\nWas B-[ yes]\n", true], "its words are marked, and no symbol is guessed at");
  const [noted] = marks.tables.get(doc.tables[4].block_index).cells.get("0:0").marks.filter((m) => m.what === "comment");
  assert.equal(doc.tables[4].cells[0][0].slice(noted?.from, noted?.to), "Done", "a comment's words are lit there too");
});

test("a struck symbol is drawn inside its strike, and holds no text of the page", () => {
  const src = readFileSync(resolve(OFFICE, "DocumentEditor.tsx"), "utf8");
  assert.match(src, /<For each=\{r\.struck\.parts\}>\{\(p\) => \(p\.sym \? symbol\(p\.sym, p\.css\) : <span style=\{p\.css \|\| undefined\} data-words=\{p\.text\} \/>\)\}<\/For><\/del>/);
  assert.match(src, /"is-rule": isRule\(b, engine\(\)\) && !inline\(\)/, "no rule is drawn through what is shown struck");
  const css = readFileSync(resolve(OFFICE, "css/redline.css"), "utf8");
  assert.match(css, /\.dlv-rl-del>\[data-words\]::before,\.dlv-rl-del::before\{content:attr\(data-words\)/);
  // In pieces, each has its own line: the change's, drawn for them all, would stand by the change's size and not theirs.
  assert.match(css, /\.dlv-rl-del:not\(\[data-words\]\)\{text-decoration-line:none\}/);
  assert.match(css, /\.dlv-rl-del>\[data-words\]\{text-decoration:inherit;text-decoration-line:line-through\}/);
  // The browser would set a line through a symbol by the symbol font, off the words' own: it has one of its own at theirs.
  assert.match(css, /:is\(\.dlv-rl-del \.dlv-doc-sym,\.dlv-rl-ins \.dlv-doc-sym\.is-unknown\)\{[^}]*display:inline-block;white-space:nowrap\}/);
  // The browser's own, as the words' is, on spaces of their font: a line drawn otherwise stands off theirs by the font and the screen.
  const shared = css.match(/:is\(\.dlv-rl-del \.dlv-doc-sym,\.dlv-rl-ins \.dlv-doc-sym\.is-unknown\)::after\{([^}]*)\}/);
  assert.ok(shared);
  assert.match(shared[1], /^content:"(?:\\a0){16}";/, "spaces, not tracking, which is none in Chinese");
  assert.match(shared[1], /inline-size:0;min-inline-size:100%;margin-inline-start:-100%;overflow-x:clip/, "laid over the symbol, and never wider");
  assert.doesNotMatch(css, /\.dlv-doc-sym[^{]*::after\{[^}]*(?:background|border|font|letter-spacing|vertical-align)/);
  assert.match(css, /\.dlv-rl-del \.dlv-doc-sym::after\{text-decoration:line-through solid var\(--rl-ink\) 1\.5px\}/);
  assert.match(css, /\.dlv-rl-ins \.dlv-doc-sym\.is-unknown::after\{text-decoration:underline solid var\(--rl-ink\) 1\.5px;text-underline-offset:2px\}/);
  // It outranks both, or a move's double line would be a single one, struck or put in.
  assert.match(css, /:is\(\.dlv-rl-del,\.dlv-rl-ins\)\.is-move \.dlv-doc-sym\.dlv-doc-sym::after\{text-decoration-style:double;text-decoration-thickness:1px\}/);
  // Lighter than its line, which a solid symbol would hide; never cut by paper, which shows on a chosen change's tint.
  assert.match(css, /\.dlv-rl-del \.dlv-doc-sym::before\{opacity:\.65\}/);
  // `opacity` lifts the symbol over all that is not placed: the line is, or it would run under the symbol.
  assert.match(shared[1], /position:relative/);
  assert.doesNotMatch(css, /\.dlv-doc-sym[^{]*\{[^}]*--dlv-paper/);
  const forced = css.match(/@media \(forced-colors:active\)\{(\.dlv-office-doc \.dlv-rl-del \.dlv-doc-sym::before\{opacity:\.5\}.*)\}\n/);
  assert.match(forced?.[1] ?? "", /::after\{forced-color-adjust:none;text-decoration-color:CanvasText\}/, "no ground is laid over the symbol there");
});

test("an edit draws again only what it changed: every block that reads as it did is the same object, in both engines' answers", async () => {
  const { Engine } = await import("@p10node/office-engine/core");
  const F = await import("./docs-rtl-fixture.mjs");
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const read = async (more) => {
    const items = Array.from({ length: 60 }, (_, i) => F.paraXml({ text: `Item ${i}${i === 5 ? more : ""}`, list: 11 })).join("");
    const bytes = new Uint8Array(await F.docWith(items + F.tableXml([["One", "Two"], [`Three${more}`, "Four"]]) + F.paraXml({ text: F.CLOSING })));
    const drawn = [];
    const engine = new Engine((event, data) => event === "docx:blocks" && drawn.push(...data));
    try {
      await engine.open(bytes.slice().buffer, { name: "list.docx" });
      await engine.call("docx.start");
    } finally {
      engine.dispose();
    }
    return { blocks: glue.inspect_document(bytes).document.blocks, drawn };
  };
  const [was, now] = [await read(""), await read(" more")];
  for (const k of ["blocks", "drawn"]) {
    const kept = M.keepSame(was[k], now[k]);
    assert.deepEqual(kept, now[k], "never other than what was read");
    assert.deepEqual(kept.flatMap((b, i) => (b === was[k][i] ? [] : [i])), [5, 60], `${k}: the item and the table typed in, and nothing else`);
  }
  // A table's block says its cells' words: the page keeps it by its place, or a word typed would make its cells anew.
  const src = code("DocumentEditor.tsx");
  assert.match(src, /b\.kind === "table" && shownBlocks\[i\]\?\.kind === "table" && shownBlocks\[i\]!\.block_index === b\.block_index \? shownBlocks\[i\]! : b/);
  assert.match(src, /<For each=\{grid\(\)\} keyed=\{false\}>[\s\S]{0,100}<For each=\{row\(\)\} keyed=\{false\}>/);
  // The last drawing stays until the next is whole; what acts on the document never reads it meanwhile.
  assert.doesNotMatch(src, /setEngineBlocks\(\[\]\)/);
  assert.match(src, /await c\.call\("docx\.start"\)\.catch\(\(\) => undefined\);\s*if \(t !== turn\) return;\s*finished = true;\s*setEngineBlocks\(\(prev\) => keepSame\(prev, coming\)\);/);
  assert.match(src, /if \(!redrawing\(\)\) return shown;/);
  assert.match(src, /if \(!engineBlocks\(\)\.length \|\| redrawing\(\)\) return \(\) => undefined;/);
  assert.match(src, /const drawn = untrack\(redrawing\) \? \[\] : untrack\(engineBlocks\);/);
});

test("a paragraph whose words changed keeps its marker, indent and side until it is drawn; one put in never takes its neighbour's", () => {
  const at = (block_index, text, kind = "paragraph") => ({ block_index, kind, text });
  assert.equal(M.sameParagraph(at(3, "First"), at(3, "Another"), false), true, "in its own place");
  assert.equal(M.sameParagraph(at(3, "First more"), at(3, "First"), true), true, "split by Enter");
  assert.equal(M.sameParagraph(at(3, "First"), at(3, "First more"), true), true, "typed at its end, then Enter");
  assert.equal(M.sameParagraph(at(3, "First"), at(3, ""), true), false, "a new one above a list");
  assert.equal(M.sameParagraph(at(3, "First"), at(3, "Else"), true), false);
  assert.equal(M.sameParagraph(at(3, "a\tb", "table"), at(3, "a"), false), false);
  assert.equal(M.sameParagraph(undefined, at(3, "a"), false), false);
  const item = { t: "p", lst: "bullet", ps: { indL: 36, bidi: true }, marker: { text: "•" }, runs: [{ t: "text", text: "First", s: { b: true } }] };
  const left = M.unworded(item);
  assert.deepEqual([M.listMarker(left)?.text, M.indentOf(left), left.ps.bidi, M.shownRuns(left)], ["•", 36, true, []]);
  assert.equal(item.runs.length, 1, "the drawing itself is left as it is");
  assert.equal(M.unworded(null), null);
});

test("the tool row keeps the height its lines take: never squeezed to one line, its second drawn over the page", () => {
  // The scroller is a column of fixed height; a floor alone (`min-height`) let the row shrink back to it once the page
  // overflowed, so a phone's second line of tools stood over the paper.
  const css = readFileSync(resolve(OFFICE, "css/document.css"), "utf8");
  assert.match(css, /\.dlv-office-docwrap\{[^}]*display:flex;flex-direction:column;height:100%/);
  assert.match(css, /\.dlv-office-tools\{[^}]*display:flex;flex:none;flex-wrap:wrap;/);
});

// ---- `#48240` m-a and Step 4b P1-A, driven: a box closed while its pause-save is still applying waits for it, reads
// the view that save left, writes its words once, and keeps the draft flag up until its own stage has landed.

const R = await import("./office-commit-race.mjs");

/** The document's paragraphs and one table's cells, and the engine's four ops on them (`locked`: text edits refused). */
function docSession(blocks = ["Hello"]) {
  const doc = { blocks: [...blocks], cells: { "0:0": "Q1" }, locked: false };
  const s = R.deferredSession((op) => {
    if (op.op === "docx_delete_paragraph") {
      if (doc.blocks[op.block_index] !== op.expect_text) return false;
      doc.blocks.splice(op.block_index, 1);
      return true;
    }
    if (op.op === "docx_replace_text_range") {
      if (doc.locked) return false;
      const cps = [...doc.blocks[op.block_index]];
      if (cps.slice(op.start, op.end).join("") !== op.expect_text) return false;
      cps.splice(op.start, op.end - op.start, ...op.new_text);
      doc.blocks[op.block_index] = cps.join("");
      return true;
    }
    if (op.op === "docx_insert_paragraph_after") {
      doc.blocks.splice(op.block_index + 1, 0, op.text);
      return true;
    }
    if (op.op === "docx_set_table_cell_text") {
      const k = `${op.row}:${op.col}`;
      if (doc.cells[k] !== op.expect_text) return false;
      doc.cells[k] = op.new_text;
      return true;
    }
    throw new Error(`no such op here: ${op.op}`);
  });
  s.doc = doc;
  return s;
}

/** `DocumentEditor`'s paragraph and table-cell boxes, their pause-saves and commits, as its source has them. */
function docBoxes(s) {
  const flags = [];
  let pendingCommit = Promise.resolve();
  let editNow = null;
  let draftNow = "";
  let cellNow = null;
  let cellDraftNow = "";
  let refusedDraft = null;
  const blockAt = (i) => (i < s.doc.blocks.length ? { block_index: i, text: s.doc.blocks[i] } : null);
  const cellText = (c) => s.doc.cells[`${c.row}:${c.col}`] ?? null;
  const commits = R.S.commitChain(() => syncDraft());
  function syncDraft() {
    const e = editNow;
    const c = cellNow;
    const para = !!e && draftNow !== (blockAt(e.block)?.text ?? draftNow);
    const before = c ? cellText(c) : null;
    flags.push(commits.active() || para || (!!c && before !== null && before !== cellDraftNow));
  }
  const { out, dispose } = R.rooted(() => ({
    boxStage: R.S.idleStage({
      busy: () => false,
      stage: () => {
        const e = editNow;
        const b = e ? blockAt(e.block) : null;
        if (!e || !b) return null;
        const words = draftNow;
        if (!R.O.paragraphTextOps(b.block_index, b.text, words).length) return null;
        pendingCommit = commits.after(pendingCommit, () => {
          const now = blockAt(e.block);
          const ops = now ? R.O.paragraphTextOps(now.block_index, now.text, words) : [];
          if (ops.length) return s.stage("Edit text", ops);
        });
        syncDraft();
        return pendingCommit;
      },
    }),
    cellStage: R.S.idleStage({
      busy: () => false,
      stage: () => {
        const e = cellNow;
        if (!e) return null;
        const words = cellDraftNow;
        const opsNow = () => (cellText(e) === null ? [] : R.O.tableCellOps(0, e.row, e.col, cellText(e), words));
        if (!opsNow().length) return null;
        pendingCommit = commits.after(pendingCommit, () => {
          const ops = opsNow();
          if (ops.length) return s.stage("Edit cell", ops);
        });
        syncDraft();
        return pendingCommit;
      },
    }),
  }));
  const { boxStage, cellStage } = out;
  return {
    flag: () => flags.at(-1),
    dispose,
    type(block, text) {
      editNow = { block };
      draftNow = text;
      syncDraft();
      boxStage.poke();
    },
    typeCell(row, col, text) {
      cellNow = { block: 0, row, col };
      cellDraftNow = text;
      syncDraft();
      cellStage.poke();
    },
    pause: async () => (boxStage.now(), cellStage.now(), await R.settle()),
    commitEdit(split) {
      const e = editNow;
      if (!e) return pendingCommit;
      boxStage.cancel();
      const after = draftNow;
      editNow = null;
      pendingCommit = commits.after(pendingCommit, () => {
        const b = blockAt(e.block);
        if (!b) return;
        if (split) {
          const { head, tail } = M.splitAt(after, split.caret);
          return s.stage("New paragraph", [...R.O.paragraphTextOps(b.block_index, b.text, head), ...R.O.insertParagraphOps(b.block_index, tail)]);
        }
        const ops = R.O.paragraphTextOps(b.block_index, b.text, after);
        if (ops.length)
          return s.stage("Edit text", ops).then((ok) => {
            // `keepDraft`: a refused edit's words back in their box.
            if (!ok && !editNow && !cellNow) {
              refusedDraft = { block: b.block_index, text: after };
              editNow = { block: b.block_index };
              draftNow = after;
            }
          });
      });
      syncDraft();
      return pendingCommit;
    },
    /** Escape in the paragraph box (`onEditKey`): a refused draft unchanged goes; any other is committed. */
    escape() {
      const at = editNow;
      const refused = refusedDraft;
      refusedDraft = null;
      if (refused && refused.block === at.block && refused.text === draftNow) {
        editNow = null;
        draftNow = "";
        syncDraft();
      } else void this.commitEdit();
    },
    /** Backspace in an empty paragraph box (`onEditKey`, `#52765` m4): the paragraph deleted behind its pause-save. */
    backspaceEmpty() {
      const at = editNow;
      boxStage.cancel();
      editNow = null;
      draftNow = "";
      pendingCommit = commits.after(pendingCommit, () => {
        const b = blockAt(at.block);
        if (b) return s.stage("Delete paragraph", R.O.deleteParagraphOps(b.block_index, b.text));
      });
      syncDraft();
      return pendingCommit;
    },
    boxOpen: () => editNow !== null,
    commitCell() {
      const e = cellNow;
      if (!e) return;
      cellStage.cancel();
      const after = cellDraftNow;
      cellNow = null;
      pendingCommit = commits.after(pendingCommit, () => {
        const before = cellText(e);
        if (before === null) return;
        const ops = R.O.tableCellOps(0, e.row, e.col, before, after);
        if (ops.length) return s.stage("Edit cell", ops);
      });
      syncDraft();
    },
  };
}

for (const enter of [false, true]) {
  test(`P1-A + m-a: a paragraph's ${enter ? "Enter (split)" : "commit"} while its pause-save applies waits, writes once, and stays a draft until it lands`, async () => {
    const s = docSession();
    const ed = docBoxes(s);
    ed.type(0, "Hello wor");
    assert.equal(ed.flag(), true, "typed, not staged: a draft");
    await ed.pause();
    assert.deepEqual(s.staged.map((x) => x.label), ["Edit text"], "the pause's own save, still applying");
    // More keys, then the box closes (a blur, or Enter) while that save is still being applied.
    ed.type(0, "Hello world");
    const done = enter ? ed.commitEdit({ caret: 11 }) : ed.commitEdit();
    await R.settle();
    assert.equal(s.staged.length, 1, "the commit waits for the save before it reads the paragraph");
    assert.equal(ed.flag(), true, "box closed, words not staged: still a draft (leaving the page asks)");
    await s.land();
    assert.equal(s.doc.blocks[0], "Hello wor");
    assert.equal(s.staged.length, 2, "then the commit stages");
    // Made against the view the pause left: only the words typed after it.
    assert.deepEqual(s.staged[1].ops[0], { op: "docx_replace_text_range", block_index: 0, start: 9, end: 9, expect_text: "", new_text: "ld" });
    assert.equal(ed.flag(), true, "its own stage still applying: still a draft");
    await s.land();
    await done;
    assert.equal(ed.flag(), false, "landed: no draft");
    assert.equal(s.refused, 0, "nothing refused");
    assert.deepEqual(s.doc.blocks, enter ? ["Hello world", ""] : ["Hello world"]);
    assert.equal(s.doc.blocks.join("\n").split("world").length - 1, 1, "written exactly once");
    ed.dispose();
  });
}

test("P1-A + m-a: a table cell's commit while its pause-save applies waits, reads the cell after it, stays a draft until it lands", async () => {
  const s = docSession();
  const ed = docBoxes(s);
  ed.typeCell(0, 0, "Q1 rev");
  await ed.pause();
  ed.typeCell(0, 0, "Q1 revenue");
  ed.commitCell();
  await R.settle();
  assert.equal(s.staged.length, 1);
  assert.equal(ed.flag(), true);
  await s.land();
  assert.deepEqual(s.staged[1].ops[0], { op: "docx_set_table_cell_text", block_index: 0, row: 0, col: 0, expect_text: "Q1 rev", new_text: "Q1 revenue" }, "its `expect_text` is the cell as the pause left it");
  assert.equal(ed.flag(), true);
  await s.land();
  assert.equal(ed.flag(), false);
  assert.equal(s.refused, 0);
  assert.equal(s.doc.cells["0:0"], "Q1 revenue");
  ed.dispose();
});

test("commitChain: counted from the call until its stage settles, refused or thrown included; its run waits for what came before", async () => {
  let syncs = 0;
  const c = R.S.commitChain(() => syncs++);
  let release;
  const before = new Promise((r) => (release = r));
  const order = [];
  const a = c.after(before, () => order.push("a"));
  // Refused: its rejection is the caller's (handled here at once), and it still stops counting once settled.
  let refused = null;
  const b = c.after(Promise.reject(new Error("an earlier stage threw")), () => Promise.reject(new Error("refused"))).catch((e) => void (refused = e.message));
  assert.equal(c.active(), true);
  await R.settle();
  assert.deepEqual(order, [], "never ahead of what it was chained behind");
  await b;
  assert.equal(refused, "refused", "the refusal reaches the caller, never swallowed");
  assert.equal(c.active(), true, "one still waiting");
  release();
  await a;
  assert.deepEqual(order, ["a"]);
  assert.equal(c.active(), false);
  assert.equal(syncs, 2, "the view told again as each settles");
});

test("m-a: the editor counts a closed box's commit until it lands, in both commits, and says so in its draft flag", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /const commits = commitChain\(\(\) => syncDraft\(\)\);/);
  assert.match(src, /props\.api\.draft\?\.\(commits\.active\(\) \|\| para \|\|/);
  assert.match(src, /edit\(null\);\s*pendingCommit = commits\.after\(pendingCommit, \(\) => \{\s*const at = whereNow\(e\);\s*const b = at && blockAt\(at\.block\);/);
  assert.match(src, /\}\);\s*syncDraft\(\);\s*return pendingCommit;\s*\}/, "told after the commit is counted");
  assert.match(src, /editCell\(null\);\s*pendingCommit = commits\.after\(pendingCommit, \(\) => \{\s*const at = whereNow\(e\);\s*const before = at && editableCellText/);
  assert.doesNotMatch(src, /edit(Cell)?\(null\);\s*syncDraft\(\);\s*pendingCommit/, "never told no draft before the commit is counted");
  assert.doesNotMatch(src, /pendingCommit = pendingCommit\s*\.catch/);
});

// ---- `#50404`: a session update that keeps the view never draws the document again nor reads its styles, lists or
// pictures again (effects never compare: `engineering/solid-2-ui-hazards` §1); Undo, Redo and the dirty mark still do.

test("#50404: the draw, styles and pictures are keyed on memos of the view; the history still reads every update", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /const viewNow = createMemo\(\(\) => props\.api\.view\(\)\);/);
  assert.match(src, /const viewBytes = createMemo\(\(\) => \(props\.compact \? null : viewNow\(\)\.bytes\)\);/);
  assert.match(src, /createEffect\(viewNow, \(view\) => void draw\(view\.bytes\)\);/);
  assert.match(src, /const factsBytes = createMemo\(\(\) => \(props\.compact && !viewNow\(\)\.inspection\.document\?\.tables\?\.length \? null : viewNow\(\)\.bytes\)\);\s*let factsTurn = 0;\s*createEffect\(\s*factsBytes,\s*\(bytes\) => \{\s*if \(!bytes\) return;\s*const t = \+\+factsTurn;/);
  assert.match(src, /createEffect\(\s*viewBytes,\s*\(bytes\) => \{\s*if \(!bytes\) return;\s*const t = \+\+picturesTurn;/);
  assert.doesNotMatch(src, /createEffect\(\s*\(\) => (\(props\.compact \? null : )?props\.api\.view\(\)/);
  assert.match(src, /const history = createMemo\(\(\) => \{\s*props\.api\.view\(\);\s*props\.api\.busy\(\);/, "Undo, Redo and dirty follow every update");
});

test("#50404: driven, an unchanged-view update runs none of the three and still updates the history; a new view runs them", () => {
  const { createEffect, createMemo, createRoot, flush } = R.solid;
  const v1 = { bytes: new Uint8Array([1]) };
  const api = R.viewSession(v1);
  const runs = { draw: 0, facts: 0, pictures: 0, unmemoized: 0 };
  const history = [];
  let dispose;
  createRoot((d) => {
    dispose = d;
    // As `DocumentEditor` has them.
    const viewNow = createMemo(() => api.view());
    const viewBytes = createMemo(() => viewNow().bytes);
    createEffect(viewNow, () => void runs.draw++);
    createEffect(viewBytes, (bytes) => void (bytes && runs.facts++));
    createEffect(viewBytes, (bytes) => void (bytes && runs.pictures++));
    const hist = createMemo(() => {
      api.view();
      return { undo: api.live.state.staged, dirty: api.live.dirty };
    });
    createEffect(hist, (h) => void history.push(h));
    // The hazard the memos remove: an effect keyed straight on `view()` runs again for an update that kept it.
    createEffect(
      () => api.view(),
      () => void runs.unmemoized++,
    );
  });
  flush();
  assert.deepEqual(runs, { draw: 1, facts: 1, pictures: 1, unmemoized: 1 });
  api.saved();
  assert.deepEqual(runs, { draw: 1, facts: 1, pictures: 1, unmemoized: 2 }, "a save landing by itself: nothing drawn or read again");
  assert.deepEqual(history.at(-1), { undo: 1, dirty: false }, "the history still follows it");
  api.changed({ bytes: new Uint8Array([2]) });
  assert.deepEqual(runs, { draw: 2, facts: 2, pictures: 2, unmemoized: 3 }, "a new view: drawn and read again");
  assert.deepEqual(history.at(-1), { undo: 2, dirty: true });
  dispose();
});

// ---- `#52765` m4: the paragraph box's other two ways out. Backspace in an empty box deletes its paragraph behind the
// box's own pause-save (read as that save left it, a draft until it lands); Escape on a refused draft tells the view.

test("m4: driven, Backspace in an emptied box while its pause-save applies waits, deletes the paragraph as left, then no draft", async () => {
  const s = docSession(["Hello", "x"]);
  const ed = docBoxes(s);
  ed.type(1, "");
  await ed.pause();
  assert.deepEqual(s.staged.map((x) => x.label), ["Edit text"], "the pause's own save of the emptied paragraph, still applying");
  const done = ed.backspaceEmpty();
  await R.settle();
  assert.equal(s.staged.length, 1, "the delete waits for the save before it reads the paragraph");
  assert.equal(ed.flag(), true, "box closed, delete not staged: still a draft (leaving the page asks)");
  await s.land();
  assert.equal(s.doc.blocks[1], "");
  assert.deepEqual(s.staged[1], { label: "Delete paragraph", ops: [{ op: "docx_delete_paragraph", block_index: 1, expect_text: "" }] }, "its `expect_text` is the paragraph as the pause left it, never \"x\"");
  assert.equal(ed.flag(), true, "its own stage still applying: still a draft");
  await s.land();
  await done;
  assert.equal(ed.flag(), false, "landed: no draft");
  assert.equal(s.refused, 0, "nothing refused");
  assert.deepEqual(s.doc.blocks, ["Hello"]);
  ed.dispose();
});

test("m4: driven, an armed pause never fires after Backspace closed the box", async () => {
  const s = docSession(["Hello", ""]);
  const ed = docBoxes(s);
  ed.type(1, "");
  const done = ed.backspaceEmpty();
  await R.settle();
  assert.deepEqual(s.staged.map((x) => x.label), ["Delete paragraph"]);
  await s.land();
  await done;
  await ed.pause();
  assert.equal(s.staged.length, 1, "no pause-save after the delete");
  assert.deepEqual(s.doc.blocks, ["Hello"]);
  assert.equal(ed.flag(), false);
  ed.dispose();
});

test("m4: driven, Escape on a refused draft closes the box and clears the draft flag", async () => {
  const s = docSession(["Hello"]);
  s.doc.locked = true;
  const ed = docBoxes(s);
  ed.type(0, "Hello there");
  const done = ed.commitEdit();
  await R.settle();
  await s.land();
  await done;
  assert.equal(s.refused, 1);
  assert.equal(ed.boxOpen(), true, "the refused words are back in their box");
  assert.equal(ed.flag(), true, "and they are a draft");
  ed.escape();
  assert.equal(ed.boxOpen(), false, "Escape on them unchanged lets them go");
  assert.equal(ed.flag(), false, "the view is told: no draft lingers");
  assert.equal(s.staged.length, 1, "nothing staged again");
  ed.dispose();
});

test("m4: the editor's Backspace delete is chained behind the pause-save, and Escape on a refused draft says so", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(
    src,
    /if \(e\.key === "Backspace" && ta\.value === "" && ta\.selectionStart === 0\) \{\s*e\.preventDefault\(\);\s*boxStage\.cancel\(\);\s*const entered = props\.api\.asked\?\.\(\);\s*edit\(null\);\s*pendingCommit = commits\.after\(pendingCommit, \(\) => \{\s*const b = blockAt\(at\.block\);\s*if \(b\) return props\.api\.stage\("Delete paragraph", deleteParagraphOps\(b\.block_index, b\.text\), entered\);\s*props\.api\.refused\?\.\(entered\);\s*\}\);\s*syncDraft\(\);\s*\}/,
  );
  assert.doesNotMatch(src, /if \(b\) pendingCommit = props\.api\.stage\("Delete paragraph"/, "never read before the pause-save lands");
  assert.match(src, /edit\(null\);\s*editCell\(null\);\s*syncDraft\(\);\s*return true;/, "words let go: the view is told");
});
