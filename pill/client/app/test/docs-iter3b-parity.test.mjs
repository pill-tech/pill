// Track 3B · Documents Iter 3B (Docs / Word parity, toward 9.2/10). With no page: Find across the whole document (its
// paragraphs and its tables' cells; Match case; never a cut cell or a kept block written), what Replace and Replace all
// stage (in place in a paragraph, its runs kept; a cell written once against its whole text; one step), the keys that
// open Find, a table cell's Tab, Shift+Tab and arrow moves (a row appended from the last cell), and the font a table is
// set in. On the real engine (the prebuilt `pill_office_wasm_bg.wasm`, through the editor's own `OfficeEditSession`):
// Replace all as ONE undo step across paragraphs and cells, a bold run kept round a replacement, the cut cell left as it
// is, a row appended by Tab. Read as source: the bar floating except under 600px of surface (a phone's is the
// surface's top bar, upright or on its side), the IME guard first in its fields, its own paper-coloured marks. In the app (CHROME set, the hub built):
// Ctrl+F, the count, Enter and Shift+Enter, Match case, Escape back to the match, Ctrl+H, Replace and Replace all undone
// in one; Tab, Shift+Tab, ArrowUp and ArrowDown between cells and Tab from the last cell adding a row; Ctrl+Shift+8,
// Ctrl+Alt+1 and Tab indent; the bar's layout at 932×430 and 390×844. With ITER3B_SHOTS=<folder>, the 4-layer gate's
// pictures: Desktop 1440×900, iPad Landscape 1180×820 and Portrait 834×1194 and Phone 390×844 (a finger), Dark and
// Light: Find and replace open over a document with a table, and a cell being typed in on a row Tab just added.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { crc32, deflateRawSync, deflateSync, inflateRawSync } from "node:zlib";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { saidAtOnce } from "./said-late.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const WASM = resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

const [W, JR, S, O, D] = await loadMany([
  "deliverables/office/wasmClient",
  "deliverables/office/opJournal",
  "deliverables/office/editSession",
  "deliverables/office/officeOps",
  "deliverables/office/docModel",
]);

const raw = (name) => saidAtOnce(asEnglish(readFileSync(resolve(OFFICE, name), "utf8"), { tr: "" }));
const code = (name) =>
  raw(name)
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

// ------------------------------------------------------------------------------------------------- with no page

const para = (block_index, text) => ({ block_index, kind: "paragraph", text });
const tbl = (block_index) => ({ block_index, kind: "table", text: "" });

describe("Iter 3B · Find across the document", () => {
  test("matches: case aside unless Match case, never overlapping, the query's own characters taken literally, UTF-16 offsets", () => {
    assert.deepEqual(D.matchesIn("Gulf gulf GULF", "gulf", false), [
      { from: 0, to: 4 },
      { from: 5, to: 9 },
      { from: 10, to: 14 },
    ]);
    assert.deepEqual(D.matchesIn("Gulf gulf GULF", "Gulf", true), [{ from: 0, to: 4 }]);
    assert.deepEqual(D.matchesIn("aaaa", "aa", false), [
      { from: 0, to: 2 },
      { from: 2, to: 4 },
    ]);
    assert.deepEqual(D.matchesIn("cost (net) $5.00 + 2*x", "(net) $5.00", false), [{ from: 5, to: 16 }], "a query is never a pattern");
    assert.deepEqual(D.matchesIn("a+b a.b", ".", false), [{ from: 5, to: 6 }]);
    // An astral character before the match counts two code units, as the drawn text does.
    assert.deepEqual(D.matchesIn("😀 Gulf", "gulf", false), [{ from: 3, to: 7 }]);
    assert.deepEqual(D.matchesIn("مرحبا Gulf", "GULF", false), [{ from: 6, to: 10 }]);
    assert.deepEqual(D.matchesIn("anything", "", false), []);
    assert.equal(D.matchesIn("x".repeat(20), "x", false, 5).length, 5, "at most `most`");
  });

  test("the document's paragraphs and its tables' cells, in order; a kept block or a cut or absent cell is found, never writable", () => {
    const blocks = [para(0, "Gulf report"), para(1, "the gulf grew"), tbl(2), para(3, "Close the Gulf line")];
    const t = { block_index: 2, rows: 3, cols: 3, preview: [], cells: [["Region", "Q3", "Note"], ["Gulf", "120", "Gulf lead"], ["Levant", "80", "Gulf " + "x".repeat(40)]], cut_cells: [[2, 2]] };
    const tables = new Map([[2, t]]);
    const all = D.findInDocument(blocks, tables, "gulf", { locked: (i) => i === 1 });
    assert.deepEqual(
      all.map((m) => [m.block, m.cell ? `${m.cell.row}:${m.cell.col}` : "", m.from, m.editable]),
      [
        [0, "", 0, true],
        [1, "", 4, false],
        [2, "1:0", 0, true],
        [2, "1:2", 0, true],
        [2, "2:2", 0, false],
        [3, "", 10, true],
      ],
    );
    assert.equal(D.findInDocument(blocks, tables, "Gulf", { matchCase: true }).length, 5, "Match case: the lower-case one goes");
    assert.equal(D.findInDocument(blocks, tables, "gulf", { most: 2 }).length, 2);
    // A table summarised only by its preview: its preview's cells are found; one as long as a preview cell is cut to is not writable.
    const preview = { block_index: 2, rows: 2, cols: 1, preview: [["Gulf"], ["Gulf" + "y".repeat(76)]] };
    const pm = D.findInDocument([tbl(2)], new Map([[2, preview]]), "gulf");
    assert.deepEqual(pm.map((m) => m.editable), [true, false]);
  });

  test("the count reads `n / m` (5000+ past the most), and the first match is the one at or after the caret", () => {
    assert.equal(D.findCountWord(0, 12, "gulf"), "1 / 12");
    assert.equal(D.findCountWord(11, 12, "gulf"), "12 / 12");
    assert.equal(D.findCountWord(0, 0, "gulf"), "0 / 0");
    assert.equal(D.findCountWord(0, 0, ""), "");
    assert.equal(D.findCountWord(2, D.DOC_FIND_MOST, "e"), "3 / 5,000+");
    const ms = [
      { block: 1, from: 4 },
      { block: 1, from: 20 },
      { block: 4, from: 0 },
    ];
    assert.equal(D.firstMatchFrom(ms, { block: 1, from: 5 }), 1);
    assert.equal(D.firstMatchFrom(ms, { block: 2, from: 0 }), 2);
    assert.equal(D.firstMatchFrom(ms, { block: 9, from: 0 }), 0, "round the end");
    assert.equal(D.firstMatchFrom(ms, null), 0);
    // In a table: by row, then column, then offset; a paragraph's place (no cell) comes before the table's cells.
    const cells = [
      { block: 2, cell: { row: 0, col: 0 }, from: 0 },
      { block: 2, cell: { row: 0, col: 0 }, from: 9 },
      { block: 2, cell: { row: 0, col: 1 }, from: 0 },
      { block: 2, cell: { row: 1, col: 0 }, from: 3 },
    ];
    assert.equal(D.firstMatchFrom(cells, { block: 2, from: 0 }), 0);
    assert.equal(D.firstMatchFrom(cells, { block: 2, cell: { row: 0, col: 0 }, from: 5 }), 1);
    assert.equal(D.firstMatchFrom(cells, { block: 2, cell: { row: 0, col: 0 }, from: 13 }), 2, "past the cell's last: the next cell");
    assert.equal(D.firstMatchFrom(cells, { block: 2, cell: { row: 0, col: 2 }, from: 0 }), 3, "past the row's last: the next row");
  });

  /** Replace pressed `n` times as the editor does: the current match written, Find on from just past the words written. */
  function pressReplace(text, query, replacement, n, matchCase = false) {
    let at = 0;
    for (let k = 0; k < n; k++) {
      const list = D.findInDocument([para(0, text)], new Map(), query, { matchCase });
      const m = list[Math.min(at, list.length - 1)];
      if (!m) break;
      text = text.slice(0, m.from) + replacement + text.slice(m.to);
      at = D.firstMatchFrom(D.findInDocument([para(0, text)], new Map(), query, { matchCase }), { block: 0, from: m.from + replacement.length });
    }
    return text;
  }

  test("Replace moves past what it wrote: http → https twice gives one https each (never httpss); cat → Cat moves on in one press", () => {
    assert.equal(pressReplace("see http and http", "http", "https", 2), "see https and https");
    assert.equal(pressReplace("Inc and Inc", "Inc", "Inc.", 2, true), "Inc. and Inc.");
    assert.equal(pressReplace("cat, cat, cat", "cat", "Cat", 1), "Cat, cat, cat");
    assert.equal(pressReplace("cat, cat, cat", "cat", "Cat", 2), "Cat, Cat, cat", "the second press writes the second, never steps over the first again");
    assert.equal(pressReplace("cat, cat, cat", "cat", "Cat", 3), "Cat, Cat, Cat");
  });
});

describe("Iter 3B · what the drawing says may be written", () => {
  const run = (text, more = {}) => ({ t: "text", text, s: {}, ...more });
  const p = (...runs) => ({ t: "p", runs });

  test("a paragraph range: plain runs only; a link, a field's result or a tracked insertion in it keeps it; an object or a deletion inside it too", () => {
    // "See Gulf site and Gulf data": the first Gulf a link.
    const linked = p(run("See "), run("Gulf", { lk: "_Top" }), run(" site and Gulf data"));
    assert.equal(D.rangeWritable(linked, 4, 8), false, "the linked word");
    assert.equal(D.rangeWritable(linked, 0, 3), true);
    assert.equal(D.rangeWritable(linked, 18, 22), true, "the plain one after it");
    assert.equal(D.rangeWritable(linked, 2, 5), false, "a range reaching into the link");
    assert.equal(D.rangeWritable(p(run("a "), run("Gulf", { href: "https://x" })), 2, 6), false, "an outside link");
    assert.equal(D.rangeWritable(p(run("Page "), run("3", { fld: "PAGEREF x" })), 5, 6), false, "a field's result");
    assert.equal(D.rangeWritable(p(run("Page "), run("3", { fn: 2 })), 5, 6), false);
    assert.equal(D.rangeWritable(p(run("new "), run("Gulf", { tc: { k: "ins" } })), 4, 8), false, "a tracked insertion");
    // A deletion is no text of the paragraph's: a range across where it sits is kept, one beside it is not.
    const del = p(run("Gu"), run("xx", { tc: { k: "del" } }), run("lf ok"));
    assert.equal(D.rangeWritable(del, 0, 4), false);
    assert.equal(D.rangeWritable(del, 4, 7), true);
    // An object (a note's mark, a picture) is one place: inside the range keeps it, at its edge does not.
    const note = p(run("Gulf"), { t: "ref", text: "1", s: {}, note: ["foot", "2"] }, run(" grew"));
    assert.equal(D.rangeWritable(note, 0, 4), true, "the word before a note's mark");
    assert.equal(D.rangeWritable(note, 2, 6), false, "a range across it");
    assert.equal(D.rangeWritable(p(run("a"), { t: "img", target: "x", w: 1, h: 1 }, run("b")), 0, 2), false);
    // Drawn otherwise than its text (null): kept; nothing drawn yet (undefined): the file alone decides.
    assert.equal(D.rangeWritable(null, 0, 1), false);
    assert.equal(D.rangeWritable(undefined, 0, 1), true);
  });

  test("a cell's paragraphs (Track 3B-Link): the drawing's own, reading as the cell's text; a match inside one is written in place there, a bold label kept beside it", () => {
    const tbl = (...cells) => ({ t: "tbl", rows: [{ cells: cells.map((blocks) => ({ blocks })) }] });
    // A bold label before a plain figure: one paragraph, two looks; a match in either run is its own range.
    const label = D.cellParas(tbl([p(run("Total:", { s: { b: true } }), run(" 120 Gulf"))]), 0, 0, "Total: 120 Gulf");
    assert.deepEqual(label.map((x) => [x.index, x.text]), [[0, "Total: 120 Gulf"]]);
    assert.deepEqual(D.cellMatchPara(label, 11, 15) && { ...D.cellMatchPara(label, 11, 15), para: undefined }, { para: undefined, from: 11, to: 15 });
    assert.ok(D.cellMatchPara(label, 0, 5), "inside the bold run");
    assert.ok(D.cellMatchPara(label, 3, 9), "across the two looks: one range, each run keeps its own");
    // Two paragraphs: by `para_index`, offsets in that paragraph; a match across the break is kept.
    const two = D.cellParas(tbl([p(run("Gulf one")), p(run("two Gulf"))]), 0, 0, "Gulf one\ntwo Gulf");
    assert.deepEqual(two.map((x) => [x.index, x.text]), [[0, "Gulf one"], [1, "two Gulf"]]);
    const second = D.cellMatchPara(two, 13, 17);
    assert.deepEqual([second.para.index, second.from, second.to], [1, 4, 8]);
    assert.equal(D.cellMatchPara(two, 7, 10), null, "across the paragraph break");
    // A line break inside one paragraph is that paragraph's own "\n" (the drawing says which).
    const broken = D.cellParas(tbl([p(run("Gulf\nlead"))]), 0, 0, "Gulf\nlead");
    assert.deepEqual([broken.length, D.cellMatchPara(broken, 5, 9).para.index], [1, 0]);
    // More than plain text under the match: kept; beside it: written.
    const linked = D.cellParas(tbl([p(run("Gulf", { lk: "_Top" }), run(" lead Gulf"))]), 0, 0, "Gulf lead Gulf");
    assert.equal(D.cellMatchPara(linked, 0, 4), null, "a link");
    assert.ok(D.cellMatchPara(linked, 10, 14), "the plain one beside it");
    assert.equal(D.cellMatchPara(D.cellParas(tbl([p(run("Gulf", { tc: { k: "ins" } }))]), 0, 0, "Gulf"), 0, 4), null, "a tracked change");
    assert.equal(D.cellMatchPara(D.cellParas(tbl([p(run("Gu"), { t: "img", target: "x", w: 1, h: 1 }, run("lf"))]), 0, 0, "Gulf"), 0, 4), null, "a picture inside it");
    assert.ok(D.cellMatchPara(D.cellParas(tbl([p(run("Gulf", { cm: ["c1"] }))]), 0, 0, "Gulf"), 0, 4), "a comment's range is kept by the op itself");
    // Not to be told: drawn otherwise, a nested table, a cell not drawn; with nothing drawn, one paragraph unless a \n.
    assert.equal(D.cellParas(tbl([p(run("Gulf"))]), 0, 0, "other"), null);
    assert.equal(D.cellParas(tbl([{ t: "tbl", rows: [] }]), 0, 0, ""), null);
    assert.equal(D.cellParas(tbl([p(run("Gulf"))]), 0, 3, ""), null);
    assert.deepEqual(D.cellParas(undefined, 0, 0, "Gulf"), [{ index: 0, text: "Gulf" }]);
    assert.equal(D.cellParas(undefined, 0, 0, "Gulf\ntwo"), null);
  });

  test("findInDocument reads the drawing: the linked match kept, the bold label's cell written in its own run; Replace all counts the kept one", () => {
    const blocks = [para(0, "See Gulf site and Gulf data"), tbl(1)];
    const t = { block_index: 1, rows: 1, cols: 2, preview: [], cells: [["Gulf: 120", "Gulf lead"]] };
    const tables = new Map([[1, t]]);
    const drawn = new Map([
      [0, p(run("See "), run("Gulf", { lk: "_Top" }), run(" site and Gulf data"))],
      [1, { t: "tbl", rows: [{ cells: [{ blocks: [p(run("Gulf:", { s: { b: true } }), run(" 120"))] }, { blocks: [p(run("Gulf lead"))] }] }] }],
    ]);
    const found = D.findInDocument(blocks, tables, "gulf", { drawn: (i) => drawn.get(i) });
    assert.deepEqual(found.map((m) => m.editable), [false, true, true, true]);
    const r = D.replaceOps(found, blocks, tables, "Maghreb");
    assert.deepEqual([r.replaced, r.skipped, r.left], [3, 1, 0]);
    assert.deepEqual(r.ops, [
      { op: "docx_replace_text_range", block_index: 0, start: 18, end: 22, expect_text: "Gulf", new_text: "Maghreb" },
      { op: "docx_replace_table_cell_text_range", block_index: 1, row: 0, col: 0, para_index: 0, start: 0, end: 4, expect_text: "Gulf", new_text: "Maghreb" },
      { op: "docx_replace_table_cell_text_range", block_index: 1, row: 0, col: 1, para_index: 0, start: 0, end: 4, expect_text: "Gulf", new_text: "Maghreb" },
    ]);
    // Nothing drawn: the file alone.
    assert.ok(D.findInDocument(blocks, tables, "gulf", { drawn: () => undefined }).every((m) => m.editable));
  });

  test("alignBlocks: a paragraph holding a tab or a line break is drawn as its own (both engines read them as \\t and \\n), never kept for it", () => {
    const blocks = [para(0, "Name\tGulf"), para(1, "First line\nGulf second"), para(2, "plain Gulf")];
    const engine = [p(run("Name\tGulf")), p(run("First line"), run("\nGulf second", { s: { b: true } })), p(run("plain Gulf"))];
    const aligned = D.alignBlocks(blocks, engine);
    assert.deepEqual(aligned.map((x) => x === null), [false, false, false]);
    const found = D.findInDocument(blocks, new Map(), "gulf", { drawn: (i) => aligned[i] });
    assert.deepEqual(found.map((m) => [m.block, m.from, m.editable]), [[0, 5, true], [1, 11, true], [2, 6, true]]);
  });
});

describe("Track 3B-Link · links with no page", () => {
  test("an address is followed or written only if safe: https:// or http:// with a host, mailto: with an address; never a control, space or direction mark", () => {
    for (const ok of ["https://pill.dev", "http://pill.dev/a?b=1#c", "HTTPS://Pill.dev", "mailto:ana@pill.dev", "mailto:ana@pill.dev?subject=Hi"]) assert.equal(O.safeLinkUrl(ok), ok, ok);
    assert.equal(O.safeLinkUrl("  https://pill.dev  "), "https://pill.dev", "trimmed");
    for (const bad of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,<b>", "file:///etc/passwd", "vbscript:x", "ftp://pill.dev", "https://", "http:///x", "mailto:", "mailto:ana", "https://pill .dev", "https://pill.dev/\u202Egulf", "https://pill.dev/\u200Bx", "https://pill.dev@evil.example/", "http://user:pw@pill.dev/", "https://pill.dev\\@evil.example", "https://pill.dev\nx", "//pill.dev", "pill.dev", "", null, undefined])
      assert.equal(O.safeLinkUrl(bad), null, String(bad));
  });

  test("the Link field: a full address as typed; a bare one given Docs' scheme (https://, mailto:); anything else, nothing (Apply off)", () => {
    assert.equal(O.linkFromInput("https://pill.dev/docs"), "https://pill.dev/docs");
    assert.equal(O.linkFromInput("pill.dev/docs"), "https://pill.dev/docs");
    assert.equal(O.linkFromInput("www.example.co.uk"), "https://www.example.co.uk");
    assert.equal(O.linkFromInput("ana@pill.dev"), "mailto:ana@pill.dev");
    for (const no of ["", "   ", "hello", "javascript:alert(1)", "data:x", "pill"]) assert.equal(O.linkFromInput(no), null, no);
  });

  test("the ops: a link at code points against its own words; its address changed as off-then-on in one step; taken off by its range", () => {
    const text = "😀 Gulf lead";
    assert.deepEqual(O.setLinkOps(4, text, 3, 7, "https://pill.dev"), [{ op: "docx_set_hyperlink", block_index: 4, start: 2, end: 6, expect_text: "Gulf", url: "https://pill.dev" }]);
    assert.deepEqual(O.setLinkOps(4, text, 3, 3, "https://pill.dev"), [], "no words");
    assert.deepEqual(O.setLinkOps(4, text, 3, 7, "javascript:x"), [], "never an unsafe address");
    assert.deepEqual(O.editLinkOps(4, text, 3, 7, "mailto:a@b.co").map((o) => o.op), ["docx_remove_hyperlink", "docx_set_hyperlink"]);
    assert.deepEqual(O.editLinkOps(4, text, 3, 7, "file:///x"), [], "an unsafe one removes nothing either");
    assert.deepEqual(O.removeLinkOps(4, text, 3, 7), [{ op: "docx_remove_hyperlink", block_index: 4, start: 2, end: 6, expect_text: "Gulf" }]);
    assert.deepEqual(O.tableCellRangeOps(2, 1, 0, 1, "😀 Gulf", 3, 7, "Oman"), [{ op: "docx_replace_table_cell_text_range", block_index: 2, row: 1, col: 0, para_index: 1, start: 2, end: 6, expect_text: "Gulf", new_text: "Oman" }]);
    assert.deepEqual(O.tableCellRangeOps(2, 1, 0, 0, "Gulf", 0, 4, "Gulf"), [], "the words are the replacement already");
  });

  test("a paragraph's links in UTF-16; the one a selection or caret is on; the drawn runs cut at its edges, only a safe address followable", () => {
    const b = { block_index: 0, kind: "paragraph", text: "😀 Gulf and Levant", format: { links: [{ start: 2, end: 6, url: "https://pill.dev" }, { start: 11, end: 17, url: "javascript:x" }, { start: 9, end: 9, url: "https://x.y" }] } };
    const links = D.paragraphLinks(b, O.safeLinkUrl);
    assert.deepEqual(links.map((l) => [l.from, l.to, l.safe]), [[3, 7, "https://pill.dev"], [12, 18, null]], "an empty span dropped; the unsafe one kept as a link, never followable");
    assert.equal(D.linkAt(links, 5, 5)?.from, 3, "inside");
    assert.equal(D.linkAt(links, 7, 7)?.from, 3, "at its end");
    assert.equal(D.linkAt(links, 3, 3)?.from, 3, "at its start");
    const touching = [{ from: 0, to: 4, url: "a", anchor: null, safe: "a" }, { from: 4, to: 8, url: "b", anchor: null, safe: "b" }];
    assert.equal(D.linkAt(touching, 4, 4)?.url, "a", "between two links side by side: the one ending there, always");
    assert.equal(D.linkAt(touching, 0, 0)?.url, "a");
    assert.equal(D.linkAt(links, 0, 4)?.from, 3, "a selection reaching into it");
    assert.equal(D.linkAt(links, 8, 11), null);
    const pieces = D.linkedPieces([{ text: "😀 Gu", css: "font-weight:700" }, { text: "lf and Levant", css: "" }], b.text, links);
    assert.deepEqual(pieces.map((p) => [p.text, p.css, p.link?.safe ?? (p.link ? "unsafe" : "")]), [
      ["😀 ", "font-weight:700", ""],
      ["Gu", "font-weight:700", "https://pill.dev"],
      ["lf", "", "https://pill.dev"],
      [" and ", "", ""],
      ["Levant", "", "unsafe"],
    ]);
    assert.equal(pieces.map((p) => p.text).join(""), b.text, "the text as it reads");
    assert.deepEqual(D.linkedPieces([], "plain", []), [{ text: "plain", css: "" }]);
    assert.deepEqual(D.linkedPieces([{ text: "other", css: "" }], "plain", links), [{ text: "other", css: "" }], "pieces not reading as the text: drawn as they are");
    assert.equal(D.utf16Offset("😀ab", 1), 2);
  });

  test("⌘K (Ctrl+K) links, as Docs and Word bind it; never with Shift, Alt or AltGr", () => {
    assert.equal(D.docsShortcut({ key: "k", code: "KeyK", metaKey: true }, true), "link");
    assert.equal(D.docsShortcut({ key: "K", code: "KeyK", ctrlKey: true }, false), "link");
    assert.equal(D.docsShortcut({ key: "л", code: "KeyK", ctrlKey: true }, false), "link", "Russian layout, K's place");
    assert.equal(D.docsShortcut({ key: "k", code: "KeyK", ctrlKey: true }, true), null, "Mac Ctrl+K kills to the line's end");
    assert.equal(D.docsShortcut({ key: "K", code: "KeyK", metaKey: true, shiftKey: true }, true), null);
    assert.equal(D.docsShortcut({ key: "k", code: "KeyK", ctrlKey: true, altGraph: true }, false), null);
  });
});

describe("Track 3B-Link · the Link panel, read as source", () => {
  const src = code("DocumentEditor.tsx");
  const css = raw("css/document.css");
  const parity = raw("docs-parity.css");

  test("its address field: no autocorrect, capitals or spellcheck; the input-method check before any key is taken; Enter applies once, Escape goes back", () => {
    const at = src.indexOf("aria-label={DOCS_WORDS.linkField}");
    const field = src.slice(src.lastIndexOf("<input", at), src.indexOf("/>", at));
    for (const a of ['type="url"', 'inputmode="url"', 'dir="ltr"', 'autocomplete="off"', 'autocorrect="off"', 'autocapitalize="off"', 'spellcheck="false"']) assert.ok(field.includes(a), a);
    const keys = field.slice(field.indexOf("onKeyDown"));
    assert.ok(keys.indexOf("if (e.isComposing || e.keyCode === 229) return;") < keys.indexOf("e.preventDefault()"));
    assert.match(keys, /if \(!e\.repeat\) void applyLink\(\);/);
    assert.match(keys, /e\.key === "Escape"\) \{\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*closeLink\(true\);/);
  });

  test("Link only where the engine links: a body paragraph that may be written, never a table cell, Pages, a card or Compare; ⌘K, Insert › Link and the strip's Link", () => {
    assert.match(src, /const linkOff = \(\) => !ownFind\(\) \|\| !editable\(\) \|\| props\.api\.busy\(\) \|\| pagesOn\(\) \|\| !!cellEdit\(\) \|\| !toolParagraph\(\);/);
    assert.match(src, /case "link":\s*return openLink\(\);/);
    assert.match(src, /<MenuItem class="mi dlv-docs-link-item" shortcut="mod\+k" disabled=\{linkOff\(\)\} onSelect=\{\(\) => void openLink\(\)\}>/);
    assert.match(src, /class="dlv-tool is-icon dlv-docs-linktool"[^>]*disabled=\{linkOff\(\)\} onClick=\{\(\) => void openLink\(\)\}>/);
    // A safe address only, followed in a tab of its own with no way back; the page's links say only a safe one.
    assert.match(src, /const safe = safeLinkUrl\(url\);\s*if \(safe\) window\.open\(safe, "_blank", "noopener,noreferrer"\);/);
    assert.equal((src.match(/window\.open\(/g) ?? []).length, 1, "one place opens anything");
    assert.match(src, /data-link=\{r\.link\?\.safe \?\? undefined\}/);
    assert.match(src, /<IconTool icon="i-open" label=\{DOCS_WORDS\.linkOpen\} disabled=\{!safeLinkUrl\(linkTarget\(\)\?\.url\)\}/);
  });

  test("⌘K is Link's only with words selected or the caret on a link; otherwise the app's (Search): nothing prevented", () => {
    const handler = src.slice(src.indexOf("const onShortcut = (e: KeyboardEvent) => {"));
    assert.ok(handler.indexOf('if (a === "link" && !linkKeyWanted(t)) return;') < handler.indexOf("e.preventDefault();\n    e.stopPropagation();\n    if (e.repeat"), "decided before anything is prevented");
    const wanted = src.slice(src.indexOf("const linkKeyWanted = (t: Element): boolean => {"), src.indexOf("const linkApplyOff = () => {"));
    assert.match(wanted, /if \(untrack\(linkOff\)\) return false;/);
    assert.match(wanted, /\.dlv-office-tools, \.dlv-docs-menubar, \.dlv-office-outline, \[role=menu\]/);
    assert.match(wanted, /if \(lo < Math\.max\(r\.from, r\.to\)\) return true;/);
    assert.match(wanted, /&& !!linkAt\(paragraphLinks\(b, safeLinkUrl\), lo, lo\);/);
  });

  test("the words Link works on: checked as they were before anything is written, painted while the address is typed, drawn at once after", () => {
    assert.match(src, /setLinkTarget\(\{ block, \.\.\.target, expect: b\.text\.slice\(target\.from, target\.to\) \}\);/);
    assert.equal((src.match(/if \(b\.text\.slice\(t\.from, t\.to\) !== t\.expect\) return closeLink\(false\);/g) ?? []).length, 2, "Apply and Remove");
    assert.match(src, /b\.text\.slice\(t\.from, t\.to\) === t\.expect && ownFind\(\)/, "the panel goes when its words change");
    assert.match(src, /if \(r\) linkPainted\.set\(findKey, r\);/);
    assert.match(src, /reg\.set\("dlv-doclink-target", new H\(\.\.\.all\)\)/);
    assert.match(css, /::highlight\(dlv-doclink-target\)\{background-color:rgba\(17,85,204,0\.22\)\}/);
    assert.match(src, /function linkDone\(t: \{ block: number; from: number; to: number \}, since: number\): void \{\s*closeLink\(false\);\s*reselect\(\{ block: t\.block, from: t\.from, to: t\.to \}, since\);/);
    // Two rows: the address (never cut short) and Close; then Open, Remove and Apply.
    const bar = src.slice(src.indexOf('class="dlv-docfind dlv-doclink"'), src.indexOf("const findBar = () => ("));
    assert.ok(bar.indexOf('aria-label={DOCS_WORDS.linkField}') < bar.indexOf('label={DOCS_WORDS.closeFind}') && bar.indexOf('label={DOCS_WORDS.closeFind}') < bar.indexOf('class="dlv-docfind-row dlv-doclink-actions"'));
    assert.ok(bar.indexOf('class="dlv-docfind-row dlv-doclink-actions"') < bar.indexOf("dlv-doclink-apply"));
  });

  test("its look: Find's dock and row, no focus ring as a shadow, a link in Docs' blue; the palette's aimed-at swatch the ink over the menu, the none swatch struck, never a gradient", () => {
    assert.match(src, /class="dlv-docfind dlv-doclink"/);
    for (const m of css.matchAll(/([^{}]*:focus[^{]*)\{([^}]*)\}/g)) assert.doesNotMatch(m[2], /box-shadow/, m[1]);
    assert.match(css, /\.dlv-office-doc \.dlv-doc-link\{color:#1155CC;text-decoration:underline;/);
    assert.match(css, /\.dlv-docfind \.dlv-docfind-act\[aria-busy=true\]\{cursor:progress\}/);
    assert.match(src, /aria-busy=\{replacing\(\) \? "true" : undefined\}/);
    assert.match(parity, /\.dlv-docs-swatch\[data-highlighted\]\{background:color-mix\(in srgb,var\(--u-text\) 14%,transparent\)\}/);
    assert.match(parity, /\.dlv-docs-swatch:hover\{background:color-mix\(in srgb,var\(--u-text\) 14%,transparent\)\}/);
    assert.doesNotMatch(parity, /dlv-docs-swatch[^{]*\{[^}]*var\(--u-step\)/, "never the menu's own colour");
    assert.doesNotMatch(parity, /gradient\(/);
    assert.match(parity, /\.dlv-docs-swatch\.is-none::after\{content:"";position:absolute;[^}]*transform:rotate\(-45deg\)/);
    // A 32px cell round the 20px dot (a 6px halo) under a pointer; under a finger Slides' 28px dot in the 44px cell.
    assert.match(parity, /\.dlv-docs-palette\{display:grid;grid-template-columns:repeat\(6,32px\);gap:2px;/);
    assert.match(parity, /\.dlv-docs-swatch\{position:relative;display:grid;place-items:center;width:32px;height:32px;/);
    const coarse = parity.slice(parity.indexOf("@media (pointer:coarse)"));
    assert.match(coarse, /\.dlv-docs-swatch::before\{width:28px;height:28px\}/);
    assert.match(coarse, /\.dlv-docs-swatch\.is-none::after\{width:28px;margin:-1px 0 0 -14px\}/);
  });
});

describe("Iter 3B · Replace and Replace all", () => {
  const blocks = [para(0, "😀 Gulf and gulf"), tbl(1), para(2, "kept Gulf")];
  const t = { block_index: 1, rows: 2, cols: 2, preview: [], cells: [["Gulf", "Gulf lead gulf"], ["Levant", "Gulf " + "x".repeat(30)]], cut_cells: [[1, 1]] };
  const tables = new Map([[1, t]]);
  const matches = D.findInDocument(blocks, tables, "gulf", { locked: (i) => i === 2 });

  test("in a paragraph: each match replaced in place, its end first, at code points against its own words", () => {
    const { ops, replaced, skipped } = D.replaceOps(matches, blocks, tables, "Maghreb");
    const p = ops.filter((o) => o.op === "docx_replace_text_range");
    assert.deepEqual(p, [
      { op: "docx_replace_text_range", block_index: 0, start: 11, end: 15, expect_text: "gulf", new_text: "Maghreb" },
      { op: "docx_replace_text_range", block_index: 0, start: 2, end: 6, expect_text: "Gulf", new_text: "Maghreb" },
    ]);
    assert.equal(replaced, 5);
    assert.equal(skipped, 2, "the kept paragraph and the cut cell");
    assert.ok(ops.every((o) => !("expected_hash" in o)));
  });

  test("in a cell: each match in place in its paragraph, its end first, never the whole cell; a cut cell never; nothing where the words are the replacement", () => {
    const { ops } = D.replaceOps(matches, blocks, tables, "Maghreb");
    assert.ok(!ops.some((o) => o.op === "docx_set_table_cell_text"), "a cell is never written whole");
    const cells = ops.filter((o) => o.op === "docx_replace_table_cell_text_range");
    assert.deepEqual(cells, [
      { op: "docx_replace_table_cell_text_range", block_index: 1, row: 0, col: 0, para_index: 0, start: 0, end: 4, expect_text: "Gulf", new_text: "Maghreb" },
      { op: "docx_replace_table_cell_text_range", block_index: 1, row: 0, col: 1, para_index: 0, start: 10, end: 14, expect_text: "gulf", new_text: "Maghreb" },
      { op: "docx_replace_table_cell_text_range", block_index: 1, row: 0, col: 1, para_index: 0, start: 0, end: 4, expect_text: "Gulf", new_text: "Maghreb" },
    ]);
    assert.ok(!cells.some((o) => o.row === 1 && o.col === 1), "the cut cell is never written");
    const same = D.replaceOps(D.findInDocument([para(0, "Gulf")], new Map(), "Gulf", { matchCase: true }), [para(0, "Gulf")], new Map(), "Gulf");
    assert.deepEqual(same, { ops: [], replaced: 0, skipped: 0, left: 0 });
    const one = D.replaceOps([matches[1]], blocks, tables, "");
    assert.deepEqual(one.ops, [{ op: "docx_replace_text_range", block_index: 0, start: 11, end: 15, expect_text: "gulf", new_text: "" }], "Replace: the current match alone, to nothing too");
  });

  test("no more operations than the session still takes, in document order: the rest counted as left, never refused whole", () => {
    // 1,200 in one paragraph and 300 more in a second: one operation each, past the 1,000 a save takes.
    const big = [para(0, "x ".repeat(1200)), para(1, "x ".repeat(300)), tbl(2)];
    const cells = new Map([[2, { block_index: 2, rows: 1, cols: 1, preview: [], cells: [["x x"]] }]]);
    const all = D.findInDocument(big, cells, "x");
    assert.equal(all.length, 1502);
    const full = D.replaceOps(all, big, cells, "y", 1000);
    assert.equal(full.ops.length, 1000);
    assert.deepEqual([full.replaced, full.left, full.skipped], [1000, 502, 0]);
    // The first 1,000 in the document, each paragraph still written from its end back.
    const starts = full.ops.map((o) => o.start);
    assert.equal(Math.max(...starts), 1998, "the 1,000th x of the first paragraph");
    assert.ok(full.ops.every((o) => o.block_index === 0));
    assert.ok(starts.every((v, k) => k === 0 || v < starts[k - 1]), "from the end back");
    // What is left of the session's budget; nothing at all, every writable match left.
    const some = D.replaceOps(all, big, cells, "y", 1450);
    assert.deepEqual([some.ops.length, some.replaced, some.left], [1450, 1450, 52]);
    const room = D.replaceOps(all, big, cells, "y", 1500);
    assert.deepEqual([room.ops.length, room.replaced, room.left], [1500, 1500, 2], "the cell's two operations (a match each) past it");
    const none = D.replaceOps(all, big, cells, "y", 0);
    assert.deepEqual([none.ops.length, none.replaced, none.left], [0, 0, 1502]);
    assert.equal(D.replaceOps(all, big, cells, "y").left, 0, "no budget given: all of them");
  });
});

describe("Iter 3B · keys", () => {
  const mac = (key, mods = {}, code) => D.docFindKey({ key, code, metaKey: true, ...mods }, true);
  const win = (key, mods = {}, code) => D.docFindKey({ key, code, ctrlKey: true, ...mods }, false);

  test("⌘F finds, ⌘⇧H (Ctrl+H) finds and replaces, ⌘G and ⌘⇧G step; the platform's own command key, never AltGr", () => {
    assert.equal(mac("f", {}, "KeyF"), "find");
    assert.equal(win("F", {}, "KeyF"), "find");
    assert.equal(mac("H", { shiftKey: true }, "KeyH"), "replace");
    assert.equal(mac("h", {}, "KeyH"), null, "⌘H hides the app on a Mac");
    assert.equal(win("h", {}, "KeyH"), "replace");
    assert.equal(win("H", { shiftKey: true }, "KeyH"), "replace");
    assert.equal(mac("g", {}, "KeyG"), "next");
    assert.equal(mac("G", { shiftKey: true }, "KeyG"), "prev");
    assert.equal(mac("F", { shiftKey: true }, "KeyF"), null);
    assert.equal(D.docFindKey({ key: "f", code: "KeyF", ctrlKey: true }, true), null, "Mac Ctrl+F moves the caret");
    assert.equal(win("f", { altGraph: true }, "KeyF"), null);
    assert.equal(win("f", { altKey: true }, "KeyF"), null);
    assert.equal(win("а", {}, "KeyF"), "find", "Russian Ctrl+А on F's place");
    assert.equal(D.docFindKey({ key: "f", code: "KeyF" }, false), null);
  });

  test("the Docs and Word shortcuts the spec names: ⌘⇧7 and ⌘⇧8 lists, ⌘⌥0..3 Normal text and Headings 1-3", () => {
    const m = (key, mods, code) => D.docsShortcut({ key, code, metaKey: true, ...mods }, true);
    const w = (key, mods, code) => D.docsShortcut({ key, code, ctrlKey: true, ...mods }, false);
    assert.equal(m("&", { shiftKey: true }, "Digit7"), "list-number");
    assert.equal(w("*", { shiftKey: true }, "Digit8"), "list-bullet");
    assert.equal(m("º", { altKey: true }, "Digit0"), "style-normal");
    assert.equal(w("1", { altKey: true }, "Digit1"), "style-h1");
    assert.equal(w("2", { altKey: true }, "Digit2"), "style-h2");
    assert.equal(m("£", { altKey: true }, "Digit3"), "style-h3");
  });
});

describe("Iter 3B · a table cell's keys", () => {
  // A 3 × 3 table: (1,1) cut, row 2 short (two cells).
  const grid = [
    [{ readOnly: false }, { readOnly: false }, { readOnly: false }],
    [{ readOnly: false }, { readOnly: true }, { readOnly: false }],
    [{ readOnly: false }, { readOnly: false }],
  ];

  test("Tab and Shift+Tab: row by row past cut cells, null at either end", () => {
    assert.deepEqual(D.tabCell(grid, 0, 0, 1), { row: 0, col: 1 });
    assert.deepEqual(D.tabCell(grid, 0, 2, 1), { row: 1, col: 0 }, "on to the next row");
    assert.deepEqual(D.tabCell(grid, 1, 0, 1), { row: 1, col: 2 }, "past the cut cell");
    assert.deepEqual(D.tabCell(grid, 1, 2, -1), { row: 1, col: 0 });
    assert.deepEqual(D.tabCell(grid, 2, 0, -1), { row: 1, col: 2 }, "back to the row before's last cell");
    assert.equal(D.tabCell(grid, 2, 1, 1), null);
    assert.equal(D.tabCell(grid, 0, 0, -1), null);
  });

  test("ArrowUp and ArrowDown: the nearest writable cell that way in the column (a short row's last), null where none", () => {
    assert.deepEqual(D.verticalCell(grid, 0, 1, 1), { row: 2, col: 1 }, "over the cut cell");
    assert.deepEqual(D.verticalCell(grid, 2, 0, -1), { row: 1, col: 0 });
    assert.deepEqual(D.verticalCell(grid, 0, 2, 1), { row: 1, col: 2 });
    assert.deepEqual(D.verticalCell(grid, 1, 2, 1), { row: 2, col: 1 }, "a short row: its last cell");
    assert.equal(D.verticalCell(grid, 0, 0, -1), null);
    assert.equal(D.verticalCell(grid, 2, 0, 1), null);
  });

  test("Tab from the last cell appends a row; never where the engine left rows out, nor before the last row", () => {
    const t = { block_index: 4, rows: 3, cols: 3, preview: [], cells: [["a", "b", "c"], ["d", "e", "f"], ["g", "h"]] };
    assert.equal(D.tabAppendsRow(t, grid, 2, 1), true);
    assert.equal(D.tabAppendsRow(t, grid, 2, 0), false, "a cell to go on to");
    assert.equal(D.tabAppendsRow({ ...t, rows: 5, cells_truncated: true }, grid, 2, 1), false, "rows past the ones sent");
    // The engine says `cells_truncated` for a cut cell's text too (every row sent): no bar to a new row.
    assert.equal(D.tabAppendsRow({ ...t, cells_truncated: true, cut_cells: [[2, 2]] }, grid, 2, 1), true);
    const lastCut = [[{ readOnly: false }, { readOnly: false }, { readOnly: true }]];
    assert.equal(D.tabAppendsRow({ block_index: 4, rows: 1, cols: 3, preview: [], cells: [["a", "b", "c"]], cut_cells: [[0, 2]] }, lastCut, 0, 1), true, "the only cell after it is cut");
    assert.equal(D.tabAppendsRow({ block_index: 4, rows: 3, cols: 3, preview: [["a"]] }, grid, 2, 1), false, "a preview of one row of three");
    assert.equal(D.tabAppendsRow(undefined, grid, 2, 1), false);
  });

  test("a table's font: its cells' own as the drawing engine draws them, else the document's body font; never a family not to trust", () => {
    const cellRun = (font) => ({ t: "tbl", rows: [{ cells: [{ blocks: [{ t: "p", runs: [{ t: "text", text: "x", s: font ? { font } : {} }] }] }] }] });
    assert.equal(D.tableFontCss(cellRun('"Calibri", Carlito, sans-serif')), '"Calibri","Carlito",sans-serif');
    assert.equal(D.tableFontCss(cellRun(null)), "");
    assert.equal(D.tableFontCss(null), "");
    const p = (font, text) => ({ t: "p", runs: [{ t: "text", text, s: { font } }] });
    assert.equal(D.bodyFontCss([p("Arial", "a heading"), p('"Calibri", Carlito, sans-serif', "a much longer body paragraph"), { t: "tbl" }]), '"Calibri","Carlito",sans-serif');
    assert.equal(D.bodyFontCss([]), "");
    assert.equal(D.bodyFontCss([p("a;b}", "evil")]), "");
  });
});

describe("Iter 3B · the view, read as source", () => {
  const src = code("DocumentEditor.tsx");
  const css = raw("css/document.css");

  test("Find is the editor's own on its chrome; a card and Compare's side keep the surface's", () => {
    assert.match(src, /const ownFind = \(\) => !props\.compact && props\.placement !== "compare";/);
    assert.match(src, /function openFindBar\(replace: boolean\): void \{\s*if \(!ownFind\(\)\) return hostFind\(\);/);
    // Its floating bar wherever it draws its chrome; a phone held upright draws it in the surface's bars (MobileFind.tsx).
    assert.match(src, /<Show when=\{findOpen\(\) && ownFind\(\) && !mobileFind\(\)\}>\{findBar\(\)\}<\/Show>/);
    assert.match(src, /const mobileFind = \(\) => ownFind\(\) && !!host\?\.findBarMount\?\.\(\);/);
    // Edit › Find and replace with the platform's key; the strip's Find and Edit › Find in file open the bar.
    assert.match(src, /shortcut=\{apple\(\) \? "mod\+shift\+h" : "mod\+h"\} onSelect=\{openReplace\}/);
    assert.match(src, /const openFind = \(\) => openFindBar\(false\);/);
    // Its keys heard first (the window's capture), after the input-method check, and kept from the surface.
    const handler = src.slice(src.indexOf("const onShortcut = (e: KeyboardEvent) => {"));
    assert.ok(handler.indexOf("if (composing(e)) return;") < handler.indexOf("docFindKey("));
  });

  test("its fields: the input-method check first, Enter steps (Shift+Enter back), Escape closes and is kept from the surface", () => {
    for (const label of ["aria-label={DOCS_WORDS.findField}", "aria-label={DOCS_WORDS.replaceField}"]) {
      const at = src.indexOf(label);
      assert.ok(at > 0, label);
      const body = src.slice(src.indexOf("onKeyDown={(e) => {", at), src.indexOf("}}\n", src.indexOf("onKeyDown={(e) => {", at)));
      const guard = body.indexOf("if (composing(e)) return;");
      assert.ok(guard > 0 && guard < body.indexOf("e.preventDefault()"), `${label}: the guard first`);
      assert.match(body, /e\.key === "Escape"\) \{\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*closeFind\(\);/);
    }
    assert.match(src, /findStep\(e\.shiftKey \? -1 : 1\)/);
    // Search fields, not prose: no iOS/iPadOS autocorrect swapping the words looked for, no squiggle (the string form).
    // …and no capital letter forced on the first one (autocorrect="off" alone leaves it), Find's key a search key.
    for (const field of ["findField", "replaceField"]) assert.match(src, new RegExp(`autocomplete="off"\\s*autocorrect="off"\\s*autocapitalize="off"\\s*spellcheck="false"\\s*(?:enterkeyhint="search"\\s*)?placeholder=\\{DOCS_WORDS\\.${field}\\}`), field);
    assert.match(src, /enterkeyhint="search"\s*placeholder=\{DOCS_WORDS\.findField\}/);
    assert.match(src, /void replaceCurrent\(\);/);
  });

  test("Replace all stages one step against the session's document now; what is kept is a count, never a sentence", () => {
    // Within the session's budget; the kept and left counts said only once the stage is taken.
    assert.match(src, /const room = Math\.max\(0, SESSION_MOST_OPS - props\.api\.session\.state\.ops\);\s*const \{ ops, skipped, left \} = replaceOps\(liveMatches\(\), [^;]+, room\);\s*if \(!\(await props\.api\.stage\(DOCS_WORDS\.replaceAll, ops, entered\)\) && ops\.length\) return;\s*setFindKept\(skipped\);\s*setFindLeft\(left\);/);
    assert.match(src, /\{`\$\{countWord\(findKept\(\)\)\} \$\{DOCS_WORDS\.kept\}`\}/);
    assert.match(src, /\{`\$\{countWord\(findLeft\(\)\)\} \$\{DOCS_WORDS\.left\}`\}/);
    // Both read what is drawn now (links, fields, a cell's formatting), never the drawing before an edit.
    assert.match(src, /const turn = commits\.after\(pendingCommit, async \(\) => \{\s*await drawnNow\(\);\s*await run\(entered\);\s*\}\);\s*pendingCommit = turn;/, "in its turn, ahead of what is asked after it");
    assert.equal((src.match(/await replaceInTurn\(async \(entered\) => \{/g) ?? []).length, 2, "Replace and Replace all");
    for (const w of ["findReplace", "findField", "replaceField", "replaceOne", "replaceAll", "matchCase", "prevMatch", "nextMatch", "closeFind", "kept", "left", "showReplace"]) {
      const m = new RegExp(`\\b${w}: "([^"]+)"`).exec(src);
      assert.ok(m, w);
      assert.ok(!/[.!?]$/.test(m[1]) && m[1].split(" ").length <= 3, `${w}: ${m[1]}`);
    }
  });

  test("floating over the page's corner, a row of its own ONLY under 600px of surface (never by placement: a phone draws none of it, its Find the surface's top bar)", () => {
    assert.match(css, /\.dlv-docfind-dock\{position:sticky;top:var\(--dlv-docs-head,0px\);[^}]*height:0;/);
    const narrow = /@container \(max-width: 600px\)\{\s*\.dlv-docfind-dock\{position:static;height:auto;/.exec(css);
    assert.ok(narrow, "in flow only under the container query");
    assert.doesNotMatch(css, /data-placement[^{]*dlv-docfind|dlv-docfind[^{]*data-placement/, "never by placement");
    assert.doesNotMatch(css, /@media[^{]*(max-width|orientation)[^{]*\{[^@]*dlv-docfind-dock/, "never by the screen");
    // A finger's 44px under a coarse pointer; a soft panel with pills in it.
    const coarse = css.slice(css.indexOf("@media (pointer:coarse){\n  .dlv-docfind"));
    assert.match(coarse, /\.dlv-docfind \.dlv-tool\.is-icon\{width:44px;min-width:44px;min-height:44px\}/);
    assert.match(coarse, /\.dlv-docfind \.dlv-docfind-input\{min-height:44px\}/);
    const ours = css.slice(css.indexOf("Find and replace (Iter 3B)"));
    assert.match(ours, /\.dlv-docfind\{[^}]*border-radius:var\(--u-r-window\)/);
    for (const m of ours.matchAll(/([^{}]*):focus(?!-visible)[^{]*\{/g)) assert.fail(`a focus ring off :focus-visible: ${m[0]}`);
    for (const line of ours.split("\n")) if (line.includes(":hover")) assert.match(line, /@media \(hover:hover\)/, line);
  });

  test("its fields wells with no line round them, at rest or typed in (never a box-shadow ring); Previous and Next a chevron pair; the toggle named apart", () => {
    const rule = (sel) => {
      const at = css.indexOf(`${sel}{`);
      return at < 0 ? "" : css.slice(at + sel.length + 1, css.indexOf("}", at));
    };
    assert.match(rule(".dlv-docfind .dlv-docfind-input"), /border-radius:var\(--u-r-pill\);background:var\(--dlv-well\)/);
    assert.doesNotMatch(rule(".dlv-docfind .dlv-docfind-input"), /box-shadow|border:/);
    assert.equal(rule(".dlv-docfind .dlv-docfind-input:focus-visible"), "outline:0");
    for (const m of css.matchAll(/([^{}]*:focus[^{]*)\{([^}]*)\}/g)) assert.doesNotMatch(m[2], /box-shadow/, m[1]);
    // The words found keep their own ink (Dark or Light, the paper is white): no colour set on the soft mark.
    assert.equal(rule("::highlight(dlv-docfind)"), "background-color:#FCE8B2");
    // One frame for a cell being typed in and one ground, the cell's own; its padding stays, so it never moves, and the
    // box lies over its words out of the flow.
    assert.equal(rule(".dlv-office-doc .dlv-doc-table td.is-editing"), "position:relative;background:var(--doc-edit);box-shadow:inset 0 0 0 2px var(--doc-cell-at)");
    assert.match(css, /--doc-edit:#EDF2FA;/, "the paragraph box's own ground");
    assert.match(rule(".dlv-office-cell-edit"), /^position:absolute;inset-inline:0;[^}]*height:1lh;/);
    assert.equal(rule(".dlv-office-cell-hold"), "visibility:hidden");
    assert.doesNotMatch(css, /#F7F9FD/i);
    assert.match(src, /<IconTool icon="i-upc" label=\{DOCS_WORDS\.prevMatch\}/);
    assert.match(src, /<IconTool icon="i-down" label=\{DOCS_WORDS\.nextMatch\}/);
    assert.match(src, /showReplace: "Toggle replace"/);
    assert.match(src, /aria-label=\{DOCS_WORDS\.showReplace\} title=\{DOCS_WORDS\.showReplace\}/);
  });

  test("a paragraph box's Escape keeps what was typed (Tab indents there): staged as an edit, never dropped", () => {
    const box = src.slice(src.indexOf("const onEditKey = (e: KeyboardEvent) => {"));
    assert.match(box, /if \(e\.key === "Escape"\) \{\s*e\.preventDefault\(\);\s*leaving = refusedDraft;\s*void commitEdit\(\);\s*return;/);
    assert.ok(box.indexOf("if (e.isComposing || e.keyCode === 229) return;") < box.indexOf('if (e.key === "Escape")'), "an input method's Escape first");
  });

  test("a refused edit put back in its box: Escape on it unchanged lets it go (no keyboard trap); typed on, Escape commits again", () => {
    // What was put back is remembered, with the document that refused it: once that has changed, the words are tried again.
    assert.match(src, /edit\(\{ block: at\.block, caret: text\.length \}, text\);\s*refusedDraft = \{ text, doc: liveDoc\(\) \};/);
    assert.match(src, /editCell\(at, text\);\s*refusedDraft = \{ text, doc: liveDoc\(\) \};/, "a cell's the same");
    assert.equal((src.match(/refusedDraft = \{/g) ?? []).length, 2, "set only where a refusal puts words back");
    assert.match(src, /=== refusedDraft\.text && refusedDraft\.doc === liveDoc\(\);/);
    assert.match(src, /if \(!on \|\| on !== refusedDraft \|\| !wordsBack\(\)\) return false;/);
  });

  test("Replace and Replace all run one at a time: a second press while one waits (the drawing, the stage) writes nothing; held Enter is one", () => {
    assert.match(src, /const replaceOff = \(\) => !editable\(\) \|\| props\.api\.busy\(\) \|\| replacing\(\) \|\| !findQuery\(\);/);
    assert.match(src, /if \(replaceRunning\) return;\s*replaceRunning = true;\s*setReplacing\(true\);\s*try \{\s*await run\(\);\s*\} finally \{\s*replaceRunning = false;\s*setReplacing\(false\);/);
    assert.match(src, /const replaceCurrent = \(\) => oneReplace\(replaceCurrentNow\);/);
    assert.match(src, /const replaceEvery = \(\) => oneReplace\(replaceEveryNow\);/);
    assert.match(src, /if \(!e\.repeat\) void replaceCurrent\(\);/);
  });

  test("Find from a cell: the cell remembered before its box goes, the search from it, Escape back into it", () => {
    const open = src.slice(src.indexOf("function openFindBar(replace: boolean): void {"));
    assert.ok(open.indexOf("const cellAt = cellNow ? { ...cellNow } : null;") < open.indexOf("if (cellNow) commitCell();"));
    assert.match(open, /cellAt \? \{ cell: cellAt \}/);
    const close = src.slice(src.indexOf("function closeFind(): void {"));
    // Escape goes to the match Find is on, a paragraph's or a cell's, whichever it was opened from; else back where it was.
    assert.match(close, /if \(back && \("box" in back \|\| "cell" in back\)\) \{\s*if \(m\?\.editable && !m\.cell\) return startEdit\(m\.block, m\.from, false, m\.to\);/);
    // A cell's box is one line: a cell holding more (two paragraphs, a line break) is never opened in it (M1).
    assert.match(close, /const oneLine = \(text: string \| null\) => \(text !== null && !text\.includes\("\\n"\) \? text : null\);/);
    // Only a cell that may open takes the match's words as its caret (Track 5A Mi-1).
    assert.match(close, /if \(text !== null\) \{\s*cellPlace = \{ from: m\.from, to: m\.to \};\s*if \(openCell\(m\.block, m\.cell\.row, m\.cell\.col, text\)\) return;\s*\}/);
    assert.match(close, /if \("box" in back\) return startEdit\(back\.box\.block, back\.box\.from, false, back\.box\.to\);\s*cellPlace = "end";\s*const text = oneLine\(/);
    // A move that has nowhere to go puts the caret back in the cell it left, never on the page.
    assert.match(src, /if \(!ops\.length \|\| !\(await props\.api\.stage\(DOCS_WORDS\.rowBelow, ops, entered\)\)\) return stay\(\);/);
    assert.match(src, /if \(!openCell\(at\.block, target\.row, target\.col, editableCellText\(liveTable\(at\.block\), target\.row, target\.col\)\)\) stay\(\);/);
  });

  test("its marks are its own, in the paper's colours (white in both themes), the current one deeper", () => {
    assert.match(css, /::highlight\(dlv-docfind\)\{background-color:#FCE8B2[;}]/);
    assert.match(css, /::highlight\(dlv-docfind-on\)\{background-color:#F6B93B;/);
    assert.match(src, /reg\.set\("dlv-docfind", new H\(\.\.\.all\)\)/);
    assert.match(src, /reg\.set\("dlv-docfind-on", new H\(\.\.\.on\)\)/);
    assert.match(src, /<div class="dlv-docfind-dock" data-find-skip>/, "the surface's own Find never reads the bar");
  });

  test("a cell's keys: guard first; Enter and Escape keep what was typed; Tab, Shift+Tab and the arrows move; its blur commits only itself", () => {
    const at = src.indexOf('class="dlv-office-cell-edit"');
    const body = src.slice(src.indexOf("onKeyDown={(e) => {", at), src.indexOf("onBlur=", at));
    assert.ok(body.indexOf("if (e.isComposing || e.keyCode === 229) return;") < body.indexOf("e.preventDefault()"));
    assert.match(body, /if \(e\.key === "Enter" \|\| e\.key === "Escape"\) \{\s*e\.preventDefault\(\);\s*leaving = e\.key === "Escape" \? refusedDraft : null;\s*commitCell\(\);/);
    assert.match(body, /const to = e\.repeat \? null : cellTarget\(e\.shiftKey \? "prev" : "next"\);\s*if \(to\) void moveCell\(to\);/);
    assert.match(body, /const to = e\.repeat && wordsBack\(\) \? null : cellTarget\(e\.key === "ArrowUp" \? "up" : "down"\);\s*if \(to\) \{\s*e\.preventDefault\(\);/);
    assert.match(body, /\(e\.key === "ArrowUp" \|\| e\.key === "ArrowDown"\) && plain && !e\.shiftKey\) \{/, "a Tab's selection never stops the arrows");
    assert.match(src, /if \(now && now\.block === b\.block_index && now\.row === r && now\.col === c\) commitCell\(\);/);
    assert.match(src, /const ops = tableRowOps\("insert", at\.block, rows, rows\);/, "a row appended at the end");
    assert.match(src, /data-cell=\{`\$\{r\}:\$\{c\}`\}/);
    assert.match(src, /title=\{editable\(\) && !kept\(\) && cell\(\)\.readOnly \? keptWords\(\) : undefined\}/, "the kept words only on a cut or absent cell");
    assert.match(src, /<table class="dlv-doc-table" style=\{font\(\)\} dir=/);
  });

  test("Tab in a paragraph indents half an inch (Shift+Tab out, never past the margin), as the indent tools do", () => {
    const box = src.slice(src.indexOf("const onEditKey = (e: KeyboardEvent) => {"));
    const tab = box.indexOf('if (e.key === "Tab"');
    assert.ok(tab > box.indexOf("if (e.isComposing || e.keyCode === 229) return;"));
    assert.match(box, /if \(e\.repeat \|\| \(e\.shiftKey && toolIndent\(\) <= 0\)\) return;\s*void keep\(\(\) => indentBy\(e\.shiftKey \? -1 : 1\)\);/);
  });
});

// ------------------------------------------------------------------------------------------------- the real engine

function memoryStorage() {
  const m = new Map();
  return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v), removeItem: (k) => m.delete(k) };
}
const KEY = { deliverableId: "del_3b", baseRevisionId: "rev_1", baseSha256: "3b".repeat(32) };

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

const LINES = ["Regional review", "Gulf revenue grew; the gulf office led 😀 Gulf spend.", "The Levant held its line."];
const CLOSE = "Close the Gulf line before the year ends.";
const CUT = `Gulf ${"x".repeat(9000)}`;

/** The review as the engine writes it: three paragraphs, a 3 × 3 table, a closing paragraph; `cut` puts a cell past 8,192 characters. */
function reviewDoc(glue, { cut = false } = {}) {
  let b = glue.create_blank("docx");
  b = glue.apply_operations(b, J([{ op: "docx_replace_paragraph_text", block_index: 0, expect_text: "", new_text: LINES[0] }]));
  for (let i = 1; i < LINES.length; i++) b = glue.apply_operations(b, J(O.insertParagraphOps(i - 1, LINES[i])));
  b = glue.apply_operations(b, J(O.insertTableOps(LINES.length - 1, 3, 3)));
  const t = glue.inspect_document(b).document.tables[0];
  const rows = [
    ["Region", "Q3", "Note"],
    ["Gulf", "120", "Gulf lead"],
    ["Levant", "80", cut ? CUT : "steady"],
  ];
  b = glue.apply_operations(b, J(rows.flatMap((row, r) => row.flatMap((v, c) => O.tableCellOps(t.block_index, r, c, "", v)))));
  b = glue.apply_operations(b, J(O.insertParagraphOps(t.block_index, CLOSE)));
  return Buffer.from(b);
}

/** A `.docx`'s parts, by name (stored or deflated). */
function unzip(bytes) {
  const buf = Buffer.from(bytes);
  const out = {};
  let end = buf.length - 22;
  while (buf.readUInt32LE(end) !== 0x06054b50) end--;
  let at = buf.readUInt32LE(end + 16);
  for (let i = 0, n = buf.readUInt16LE(end + 10); i < n; i++) {
    const method = buf.readUInt16LE(at + 10);
    const size = buf.readUInt32LE(at + 20);
    const [nl, xl, cl] = [buf.readUInt16LE(at + 28), buf.readUInt16LE(at + 30), buf.readUInt16LE(at + 32)];
    const off = buf.readUInt32LE(at + 42);
    const body = off + 30 + buf.readUInt16LE(off + 26) + buf.readUInt16LE(off + 28);
    const data = buf.subarray(body, body + size);
    out[buf.subarray(at + 46, at + 46 + nl).toString()] = method === 8 ? inflateRawSync(data) : Buffer.from(data);
    at += 46 + nl + xl + cl;
  }
  return out;
}

/** A zip of `parts` ({ name: bytes }), each deflated: what a `.docx` is. */
function zip(parts) {
  const locals = [];
  const central = [];
  let at = 0;
  for (const [name, data] of Object.entries(parts)) {
    const body = deflateRawSync(data);
    const n = Buffer.from(name, "utf8");
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(20, 4);
    head.writeUInt16LE(8, 8);
    head.writeUInt32LE(crc32(data), 14);
    head.writeUInt32LE(body.length, 18);
    head.writeUInt32LE(data.length, 22);
    head.writeUInt16LE(n.length, 26);
    const cd = Buffer.alloc(46);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(20, 4);
    cd.writeUInt16LE(20, 6);
    cd.writeUInt16LE(8, 10);
    cd.writeUInt32LE(crc32(data), 16);
    cd.writeUInt32LE(body.length, 20);
    cd.writeUInt32LE(data.length, 24);
    cd.writeUInt16LE(n.length, 28);
    cd.writeUInt32LE(at, 42);
    locals.push(head, n, body);
    central.push(cd, n);
    at += 30 + n.length + body.length;
  }
  const cd = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(central.length / 2, 8);
  end.writeUInt16LE(central.length / 2, 10);
  end.writeUInt32LE(cd.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...locals, cd, end]);
}

const docXml = (bytes) => unzip(bytes)["word/document.xml"].toString("utf8");

/**
 * A Word file as people send them (the engine writes neither): "See Gulf site and Gulf data" with its first Gulf a link
 * (`w:hyperlink`), and a 1 × 2 table whose first cell is a bold label before a plain figure ("**Gulf:** 120").
 */
function markedDoc(glue) {
  let b = glue.create_blank("docx");
  b = glue.apply_operations(b, J([{ op: "docx_replace_paragraph_text", block_index: 0, expect_text: "", new_text: "See LINKED site and Gulf data" }]));
  b = glue.apply_operations(b, J(O.insertTableOps(0, 1, 2)));
  const t = glue.inspect_document(b).document.tables[0];
  b = glue.apply_operations(b, J([...O.tableCellOps(t.block_index, 0, 0, "", "LABEL 120"), ...O.tableCellOps(t.block_index, 0, 1, "", "Gulf lead")]));
  const parts = unzip(b);
  const xml = parts["word/document.xml"].toString("utf8");
  const linked = xml.replace(/<w:r>(?:(?!<w:r>).)*?<w:t>See LINKED site and Gulf data<\/w:t><\/w:r>/s, '<w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink w:anchor="_Top"><w:r><w:t>Gulf</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> site and Gulf data</w:t></w:r>');
  const marked = linked.replace(/<w:r>(?:(?!<w:r>).)*?<w:t>LABEL 120<\/w:t><\/w:r>/s, '<w:r><w:rPr><w:b/></w:rPr><w:t>Gulf:</w:t></w:r><w:r><w:t xml:space="preserve"> 120</w:t></w:r>');
  assert.ok(linked !== xml && marked !== linked, "the link and the bold label spliced in");
  return zip({ ...parts, "word/document.xml": Buffer.from(marked, "utf8") });
}

const engineSkip = existsSync(WASM) ? false : "no prebuilt pill-office-wasm in the tree";

describe("Iter 3B · Find and Replace on the real engine through the edit session", { skip: engineSkip }, () => {
  test("words typed over a link's end are refused and nothing is written (what the live test's refused edit types); inside it they are taken", async () => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(markedDoc(glue), e, new JR.OpJournal({ ...KEY, deliverableId: "over-a-link" }, memoryStorage()));
    const para = () => session.view.inspection.document.blocks[0];
    const text = "See Gulf site and Gulf data";
    const type = (after) => session.stage({ label: "Edit text", ops: O.paragraphTextOps(0, para().text, after, D.paragraphHeld(para(), [])) });
    assert.equal((await type("See Gxite and Gulf data")).ok, false);
    assert.equal(para().text, text);
    assert.equal((await type("See Guxlf site and Gulf data")).ok, true);
    assert.deepEqual([para().text, para().format.links], ["See Guxlf site and Gulf data", [{ start: 4, end: 9, anchor: "_Top" }]]);
  });

  test("Replace all: paragraphs and cells as ONE undo step, a bold run kept round it, the cut cell and a kept block left as they are", async () => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(reviewDoc(glue, { cut: true }), e, new JR.OpJournal(KEY, memoryStorage()));
    const doc = () => session.view.inspection.document;
    const tables = () => new Map(doc().tables.map((t) => [t.block_index, t]));
    const stage = async (label, ops) => {
      assert.ok(ops.length > 0, `${label}: ops`);
      const r = await session.stage({ label, ops });
      assert.equal(r.ok, true, `${label}: ${r.message}`);
    };
    const t = () => doc().tables[0];
    assert.deepEqual(t().cut_cells, [[2, 2]], "the engine cut the 9,000-character cell");
    // The closing paragraph follows the table (a blank file keeps an empty paragraph of its own at the end).
    const closeAt = t().block_index + 1;
    const closing = () => doc().blocks.find((b) => b.block_index === closeAt).text;
    assert.equal(closing(), CLOSE);
    // "revenue" in bold first: a replacement beside it must leave its run as it was.
    const at = LINES[1].indexOf("revenue");
    await stage("Bold", O.runFormatOps(1, LINES[1], at, at + 7, { bold: true }));
    const found = D.findInDocument(doc().blocks, tables(), "gulf");
    assert.equal(found.length, 7, "three in the paragraph, three in cells (one cut), one after the table");
    assert.equal(found.filter((m) => m.editable).length, 6);
    assert.equal(D.findInDocument(doc().blocks, tables(), "Gulf", { matchCase: true }).length, 6, "Match case");
    const steps = session.state.staged;
    const { ops, replaced, skipped } = D.replaceOps(found, doc().blocks, tables(), "Maghreb");
    assert.deepEqual([replaced, skipped], [6, 1]);
    await stage("Replace all", ops);
    assert.equal(session.state.staged, steps + 1, "one undo step");
    assert.equal(doc().blocks[1].text, "Maghreb revenue grew; the Maghreb office led 😀 Maghreb spend.");
    assert.equal(closing(), CLOSE.replace("Gulf", "Maghreb"));
    assert.deepEqual(D.tableCells(t())[1], ["Maghreb", "120", "Maghreb lead"]);
    assert.ok(D.tableCells(t())[2][2].startsWith("Gulf "), "the cut cell is never written");
    const bold = (D.ownFormat(doc().blocks[1])?.runs ?? []).find((r) => r.format.bold);
    const now = doc().blocks[1].text;
    assert.ok(bold, "the bold run is still there");
    assert.equal([...now].slice(bold.start, bold.end).join(""), "revenue", "and still covers exactly its word");
    await session.undo();
    assert.equal(doc().blocks[1].text, LINES[1], "undone in one");
    assert.deepEqual(D.tableCells(t())[1], ["Gulf", "120", "Gulf lead"]);
    assert.equal(closing(), CLOSE);
    // A block the capability map keeps: found, never written.
    const kept = D.replaceOps(D.findInDocument(doc().blocks, tables(), "gulf", { locked: (i) => i === 1 }), doc().blocks, tables(), "X");
    assert.equal(kept.skipped, 4);
    assert.ok(kept.ops.every((o) => o.block_index !== 1));
    // Replace (one): the current match alone.
    const one = D.findInDocument(doc().blocks, tables(), "gulf")[1];
    await stage("Replace", D.replaceOps([one], doc().blocks, tables(), "Oman").ops);
    assert.equal(doc().blocks[1].text, "Gulf revenue grew; the Oman office led 😀 Gulf spend.");
  });

  test("a link and a bold label in a cell, as the drawing shows them: Replace all writes the plain ones, the label in its own bold run, and counts the link kept; blind to the drawing, one match across a link's edge refuses it all", async () => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(markedDoc(glue), e, new JR.OpJournal({ ...KEY, deliverableId: "marked" }, memoryStorage()));
    const doc = () => session.view.inspection.document;
    const tables = () => new Map(doc().tables.map((t) => [t.block_index, t]));
    assert.equal(doc().blocks[0].text, "See Gulf site and Gulf data");
    assert.deepEqual(D.tableCells(doc().tables[0])[0], ["Gulf: 120", "Gulf lead"]);
    // The drawing as the document engine streams it (`docx:blocks`, its `Inline` runs): a link's run carries its
    // bookmark (`lk`), the label's run its bold. Read in the editor through `alignBlocks`; written out here.
    const run = (text, more = {}) => ({ t: "text", text, s: { font: "Calibri" }, ...more });
    const drawn = new Map([
      [0, { t: "p", runs: [run("See "), run("Gulf", { lk: "_Top" }), run(" site and Gulf data")] }],
      [1, { t: "tbl", rows: [{ cells: [{ blocks: [{ t: "p", runs: [run("Gulf:", { s: { font: "Calibri", b: true } }), run(" 120")] }] }, { blocks: [{ t: "p", runs: [run("Gulf lead")] }] }] }] }],
    ]);
    const before = docXml(session.view.bytes);
    const linkXml = /<w:hyperlink[^>]*>.*?<\/w:hyperlink>/s.exec(before)[0];

    // Blind to the drawing: a match that ends in a link is staged with the rest, and the engine refuses the step.
    const blind = D.replaceOps(D.findInDocument(doc().blocks, tables(), "see gulf"), doc().blocks, tables(), "Maghreb");
    assert.equal(blind.skipped, 0);
    const refused = await session.stage({ label: "Replace all", ops: blind.ops });
    assert.equal(refused.ok, false, "it refuses the whole Replace all");
    assert.equal(session.state.staged, 0);

    const found = D.findInDocument(doc().blocks, tables(), "gulf", { drawn: (i) => drawn.get(i) });
    assert.deepEqual(found.map((m) => [m.cell ? `${m.cell.row}:${m.cell.col}` : m.from, m.editable]), [[4, false], [18, true], ["0:0", true], ["0:1", true]]);
    const { ops, replaced, skipped, left } = D.replaceOps(found, doc().blocks, tables(), "Maghreb");
    assert.deepEqual([replaced, skipped, left], [3, 1, 0], "three written, the link kept");
    const r = await session.stage({ label: "Replace all", ops });
    assert.equal(r.ok, true, r.message);
    assert.equal(session.state.staged, 1, "one undo step");
    assert.equal(doc().blocks[0].text, "See Gulf site and Maghreb data");
    assert.deepEqual(D.tableCells(doc().tables[0])[0], ["Maghreb: 120", "Maghreb lead"]);
    const after = docXml(session.view.bytes);
    assert.ok(after.includes(linkXml), "the link as it was");
    const cell = /<w:tc>.*?<\/w:tc>/s.exec(after)[0];
    assert.match(cell, /<w:r><w:rPr><w:b\/><\/w:rPr><w:t[^>]*>Maghreb:<\/w:t><\/w:r><w:r><w:t[^>]*> 120<\/w:t><\/w:r>/, "the label still bold, its figure still plain");
  });

  test("a cell of two paragraphs (Track 3B-Link): each match replaced in its own paragraph by `para_index`, both kept as paragraphs, one step", async () => {
    const { glue, engine: e } = await engine();
    let b = glue.create_blank("docx");
    b = glue.apply_operations(b, J(O.insertTableOps(0, 1, 1)));
    const t0 = glue.inspect_document(b).document.tables[0];
    b = glue.apply_operations(b, J(O.tableCellOps(t0.block_index, 0, 0, "", "Gulf one\ntwo Gulf")));
    const { session } = await S.OfficeEditSession.open(Buffer.from(b), e, new JR.OpJournal({ ...KEY, deliverableId: "paras" }, memoryStorage()));
    const doc = () => session.view.inspection.document;
    const tables = () => new Map(doc().tables.map((t) => [t.block_index, t]));
    const run = (text) => ({ t: "text", text, s: {} });
    const drawn = new Map([[t0.block_index, { t: "tbl", rows: [{ cells: [{ blocks: [{ t: "p", runs: [run("Gulf one")] }, { t: "p", runs: [run("two Gulf")] }] }] }] }]]);
    const found = D.findInDocument(doc().blocks, tables(), "gulf", { drawn: (i) => drawn.get(i) });
    assert.deepEqual(found.map((m) => [m.inPara?.index, m.inPara?.from]), [[0, 0], [1, 4]]);
    const { ops } = D.replaceOps(found, doc().blocks, tables(), "Maghreb");
    assert.deepEqual(ops.map((o) => [o.op, o.para_index, o.start]), [["docx_replace_table_cell_text_range", 1, 4], ["docx_replace_table_cell_text_range", 0, 0]]);
    const r = await session.stage({ label: "Replace all", ops });
    assert.equal(r.ok, true, r.message);
    assert.equal(D.tableCells(doc().tables[0])[0][0], "Maghreb one\ntwo Maghreb");
    assert.equal((/<w:tc>.*?<\/w:tc>/s.exec(docXml(session.view.bytes))[0].match(/<w:p[ >]/g) ?? []).length, 2, "still two paragraphs");
  });

  test("links on the real engine (Track 3B-Link): linked, its address changed, taken off, one step each; an unsafe address never written", async () => {
    const { glue, engine: e } = await engine();
    let b = glue.create_blank("docx");
    b = glue.apply_operations(b, J([{ op: "docx_replace_paragraph_text", block_index: 0, expect_text: "", new_text: "😀 Read the Gulf report" }]));
    const { session } = await S.OfficeEditSession.open(Buffer.from(b), e, new JR.OpJournal({ ...KEY, deliverableId: "links" }, memoryStorage()));
    const para = () => session.view.inspection.document.blocks[0];
    const links = () => D.paragraphLinks(para(), O.safeLinkUrl);
    const stage = async (label, ops) => {
      assert.ok(ops.length > 0, `${label}: ops`);
      const r = await session.stage({ label, ops });
      assert.equal(r.ok, true, `${label}: ${r.message}`);
    };
    const text = para().text;
    const at = text.indexOf("Gulf");
    await stage("Link", O.setLinkOps(0, text, at, at + 4, "https://pill.dev/gulf"));
    assert.deepEqual(links(), [{ from: at, to: at + 4, url: "https://pill.dev/gulf", anchor: null, safe: "https://pill.dev/gulf" }]);
    assert.deepEqual(para().format.links, [{ start: 11, end: 15, url: "https://pill.dev/gulf" }], "code points, as the engine counts");
    assert.equal(para().text, text, "the words as they were");
    // The caret inside it, or at its end: that link; before it: none.
    assert.equal(D.linkAt(links(), at + 2, at + 2)?.url, "https://pill.dev/gulf");
    assert.equal(D.linkAt(links(), at + 4, at + 4)?.url, "https://pill.dev/gulf");
    assert.equal(D.linkAt(links(), at, at)?.url, "https://pill.dev/gulf", "at its first letter too");
    assert.equal(D.linkAt(links(), at - 1, at - 1), null, "before it");
    await stage("Edit link", O.editLinkOps(0, text, at, at + 4, "mailto:ana@pill.dev"));
    assert.deepEqual(links().map((l) => l.url), ["mailto:ana@pill.dev"]);
    await stage("Remove link", O.removeLinkOps(0, text, at, at + 4));
    assert.deepEqual(links(), []);
    assert.equal(para().text, text);
    assert.equal(session.state.staged, 3, "one undo step each");
    // An unsafe address: no op from the client, and the engine refuses one sent anyway.
    for (const bad of ["javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "https://pill.dev/\u202Egulf"]) assert.deepEqual(O.setLinkOps(0, text, at, at + 4, bad), [], bad);
    const raw = await session.stage({ label: "Link", ops: [{ op: "docx_set_hyperlink", block_index: 0, start: 11, end: 15, expect_text: "Gulf", url: "javascript:alert(1)" }] });
    assert.equal(raw.ok, false);
  });

  test("Tab from the last cell: a row appended (its cells empty and writable), and Tab moves past the cut cell to it", async () => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(reviewDoc(glue, { cut: true }), e, new JR.OpJournal({ ...KEY, deliverableId: "tab" }, memoryStorage()));
    const t = () => session.view.inspection.document.tables[0];
    const grid = () => D.tableView(t());
    // From (2,1) the only cell after it is cut: Tab has nowhere to go but a new row.
    assert.equal(D.tabCell(grid(), 2, 1, 1), null);
    assert.equal(D.tabAppendsRow(t(), grid(), 2, 1), true);
    const rows = D.tableShape(t()).rows;
    const r = await session.stage({ label: "Insert row below", ops: O.tableRowOps("insert", t().block_index, rows, rows) });
    assert.equal(r.ok, true, r.message);
    assert.equal(D.tableShape(t()).rows, rows + 1);
    assert.deepEqual(grid()[rows].map((c) => c.readOnly), [false, false, false]);
    assert.equal(D.editableCellText(t(), rows, 0), "");
    const w = await session.stage({ label: "Edit cell", ops: O.tableCellOps(t().block_index, rows, 0, "", "Oman") });
    assert.equal(w.ok, true, w.message);
    assert.equal(D.tableCells(t())[rows][0], "Oman");
  });
});

// ------------------------------------------------------------------------------------------------- in the app

const HUB_BIN = resolve(here, "../../../target/release/pill-hub");
const browserSkip = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB_BIN) ? "no release pill-hub" : !existsSync(WASM) ? "no prebuilt pill-office-wasm" : false;
const SHOTS = !process.env.ITER3B_SHOTS ? null : /^(1|true)$/i.test(process.env.ITER3B_SHOTS) ? join(tmpdir(), "pill-iter3b-shots") : resolve(process.env.ITER3B_SHOTS);
const MAIN = "section.dlv:not([data-placement=inline])";
const CTRL = 2;
const ALT = 1;
const SHIFT = 8;

function kit(app) {
  const Q = (s) => J(`${MAIN} ${s}`);
  const until = (expr, ms = 15_000) => app.until(expr, ms);
  const mouse = (type, x, y) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
  const click = async (x, y) => {
    await mouse("mousePressed", x, y);
    await mouse("mouseReleased", x, y);
  };
  const key = (k, code, vk, modifiers = 0, text) =>
    app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers, ...(text ? { text } : {}) }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
  const type = (text) => app.send("Input.insertText", { text });
  const center = (s) => app.run(`(() => { const e = document.querySelector(${J(s)}); if (!e) return null; e.scrollIntoView({ block: "nearest", inline: "nearest" }); const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
  const press = async (s) => {
    const c = await center(s);
    assert.ok(c, `${s} is on screen`);
    await click(c.x, c.y);
  };
  const count = () => app.run(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim() ?? null`);
  const focused = () => app.run(`document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.className ?? null`);
  const docText = () => app.run(`[...document.querySelectorAll(${Q(".dlv-office-doc [data-text], .dlv-office-doc td, .dlv-office-doc textarea")})].map((e) => e.value ?? e.textContent).join("\\n")`);
  return { Q, until, click, key, type, center, press, count, focused, docText };
}

async function openDoc(app, k, id, project) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
  await k.until(`(document.querySelector(${J(`${MAIN} [data-block="1"]`)})?.textContent ?? "").includes("revenue") && !!document.querySelector(${k.Q(".dlv-doc-table")})`, 30_000);
  await sleep(400);
}

/** How long a press is held: well past a drawing. */
const HOLD = 700;

/**
 * The review open in the app, with what the held-press tests share: the button alone, a letter's place on the page, a
 * box with words selected in it, the page's frames and the engine's edits held and let go, and what each press found.
 */
async function pressApp(t, name) {
  const { openApp } = await import("./browser.mjs");
  const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
  const { glue } = await engine();
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = rows(app.hub, "project")[0]?.id ?? null;
    const title = `Docs 3B ${name} ${Date.now().toString(36)}`;
    cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    const id = registerKept(app.hub, { project, thread, name: `${name}.docx`, mime: DOCX, bytes: reviewDoc(glue) });
    const k = kit(app);
    const { Q, until } = k;
    await openDoc(app, k, id, project);
    await until(`[1, 2].every((i) => document.querySelector(${J(MAIN)} + ' [data-block="' + i + '"] [data-text] span'))`, 30_000);
    await app.run(`(() => {
      const ends = (s) => [[s.anchorNode, s.anchorOffset], [s.focusNode, s.focusOffset]];
      let found = [];
      window.__press = {};
      window.addEventListener("mousedown", () => { const s = getSelection(); found = ends(s); window.__press = { before: s.isCollapsed ? "" : s.toString() }; }, true);
      window.addEventListener("mouseup", () => { const s = getSelection(); window.__press.selected = s.toString(); window.__press.moved = ends(s).filter(([n, at], i) => n !== found[i][0] || at !== found[i][1]).length; }, true);
      const raf = window.requestAnimationFrame.bind(window);
      let frames = null;
      window.requestAnimationFrame = (fn) => (frames ? (frames.push(fn), 0) : raf(fn));
      window.__frames = { hold: () => ((frames = []), true), go: () => { const was = frames ?? []; frames = null; for (const fn of was) raf(fn); return was.length; } };
      const post = Worker.prototype.postMessage;
      let edits = null;
      Worker.prototype.postMessage = function (...args) { if (edits && args[0]?.method === "apply_operations_detailed") edits.push([this, args]); else post.apply(this, args); };
      window.__edits = { hold: () => ((edits = []), true), waiting: () => edits?.length ?? 0, go: () => { const was = edits ?? []; edits = null; for (const [w, args] of was) post.apply(w, args); return was.length; } };
      return true;
    })()`);
    const mouse = (type, c, buttons) => app.send("Input.dispatchMouseEvent", { type, x: c.x, y: c.y, button: "left", buttons, clickCount: type === "mouseMoved" ? 0 : 1 });
    const down = (c) => mouse("mousePressed", c, 1);
    const up = (c) => mouse("mouseReleased", c, 0);
    /** Where the letter at `offset` of a paragraph is drawn. */
    const letter = async (block, offset) => {
      const c = await app.run(`(() => { const w = document.createTreeWalker(document.querySelector(${Q(`[data-block="${block}"] [data-text]`)}), NodeFilter.SHOW_TEXT); let at = 0; for (let n = w.nextNode(); n; n = w.nextNode()) { if (${offset} < at + n.data.length) { const r = document.createRange(); r.setStart(n, ${offset} - at); r.setEnd(n, ${offset} - at + 1); const b = r.getBoundingClientRect(); return { x: b.left + 1, y: b.top + b.height / 2 }; } at += n.data.length; } return null; })()`);
      assert.ok(c, `letter ${offset} of paragraph ${block} is drawn`);
      return c;
    };
    const boxOf = (block) => Q(`[data-block="${block}"] textarea`);
    /** The paragraph's box open, `from..to` selected in it. */
    const boxed = async (block, from, to) => {
      await sleep(2500); // the last words formatted are selected again no more
      if (!(await app.run(`!!document.querySelector(${boxOf(block)})`))) await k.press(`${MAIN} [data-block="${block}"] [data-text]`);
      await until(`!!document.querySelector(${boxOf(block)})`);
      await app.run(`(() => { const t = document.querySelector(${boxOf(block)}); t.focus(); t.setSelectionRange(${from}, ${to}); t.dispatchEvent(new Event("select")); return true; })()`);
    };
    /** The box the keys are in: its paragraph (or cell) and its selection. */
    const at = () => app.run(`(() => { const e = document.activeElement; const open = e?.matches("textarea, input"); return { block: open ? (e.closest("[data-block]")?.dataset.block ?? null) : null, cell: open ? (e.closest("td[data-cell]")?.dataset.cell ?? null) : null, from: open ? e.selectionStart : null, to: open ? e.selectionEnd : null }; })()`);
    /** The button let go, and the box that opened in `block`. */
    const release = async (block, c) => {
      await up(c);
      const opened = await until(`!!document.querySelector(${boxOf(block)})`, 5_000).catch(() => false);
      return { opened, caret: await app.run(`document.querySelector(${boxOf(block)})?.selectionStart ?? null`), ...(await app.run("window.__press")) };
    };
    const bold = (on) => `[...document.querySelectorAll(${Q('[data-block="1"] [data-text] span')})].some((e) => e.textContent === "revenue" && Number(getComputedStyle(e).fontWeight) >= 600) === ${on}`;
    return { app, k, down, up, drag: (c) => mouse("mouseMoved", c, 1), letter, boxed, boxOf, at, release, bold };
  } catch (e) {
    await app.close();
    throw e;
  }
}

describe("Iter 3B · Docs in the app", { skip: browserSkip }, () => {
  test("Find & Replace, table cell keys, Docs shortcuts and the bar's layout on a phone on its side", { timeout: 900_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
    const { glue } = await engine();
    const app = await openApp({ width: 1440, height: 900, signal: t.signal });
    try {
      const project = rows(app.hub, "project")[0]?.id ?? null;
      const title = `Docs 3B ${Date.now().toString(36)}`;
      cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
      const id = registerKept(app.hub, { project, thread, name: "Regional Review.docx", mime: DOCX, bytes: reviewDoc(glue) });
      const k = kit(app);
      const { Q, until } = k;
      await openDoc(app, k, id, project);
      const textOf = (i) => app.run(`(() => { const p = document.querySelector(${Q(`[data-block="${i}"]`)}); return p?.querySelector("textarea")?.value ?? p?.querySelector("[data-text]")?.textContent ?? ""; })()`);

      // Ctrl+F from the title's box: the bar, its field focused, the first match after the caret current.
      await k.press(`${MAIN} [data-block="0"] [data-text]`);
      await until(`!!document.querySelector(${Q('[data-block="0"] textarea')})`);
      await k.key("f", "KeyF", 70, CTRL);
      await until(`!!document.querySelector(${Q(".dlv-docfind")}) && document.activeElement?.getAttribute("aria-label") === "Find"`);
      await k.type("Gulf");
      await until(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim() === "1 / 6"`);
      const painted = () => app.run(`({ all: CSS.highlights.get("dlv-docfind")?.size ?? 0, on: CSS.highlights.get("dlv-docfind-on")?.size ?? 0, onText: [...(CSS.highlights.get("dlv-docfind-on") ?? [])][0]?.toString() ?? null })`);
      await until(`(CSS.highlights.get("dlv-docfind")?.size ?? 0) === 5 && (CSS.highlights.get("dlv-docfind-on")?.size ?? 0) === 1`);
      assert.deepEqual(await painted(), { all: 5, on: 1, onText: "Gulf" });
      await k.key("Enter", "Enter", 13);
      await until(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim() === "2 / 6"`);
      // Painted on the next frame: the current mark moves to the lower-case one.
      await until(`[...(CSS.highlights.get("dlv-docfind-on") ?? [])][0]?.toString() === "gulf"`);
      await k.key("Enter", "Enter", 13, SHIFT);
      await until(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim() === "1 / 6"`);
      // Matches in cells are painted too (the table's "Gulf" and "Gulf lead").
      assert.equal(await app.run(`[...CSS.highlights.get("dlv-docfind")].filter((r) => r.startContainer.parentElement?.closest("td")).length`), 2);
      await app.run(`(document.querySelector(${Q(".dlv-docfind-case")}).click(), true)`);
      await until(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim().endsWith("/ 5")`);
      // The current match kept in view under the head and the bar.
      const inView = await app.run(`(() => { const r = [...CSS.highlights.get("dlv-docfind-on")][0].getBoundingClientRect(); const w = document.querySelector(${Q(".dlv-office-docwrap")}).getBoundingClientRect(); return r.top >= w.top && r.bottom <= w.bottom; })()`);
      assert.equal(inView, true);
      // Escape: the bar goes, its marks too, and the caret is back in a box on the match it was at, the words selected.
      await k.key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-docfind")}) && document.activeElement?.tagName === "TEXTAREA"`);
      assert.equal(await app.run(`CSS.highlights.has("dlv-docfind")`), false);
      assert.equal(await app.run(`(() => { const t = document.activeElement; return t.value.slice(t.selectionStart, t.selectionEnd); })()`), "Gulf");
      console.log("# find: Ctrl+F, 1 / 6, Enter and Shift+Enter, cells painted, Match case 5, Escape back to the match");

      // Ctrl+H from the box: the bar with Replace, the picked words to find, the replacement field focused.
      await k.key("h", "KeyH", 72, CTRL);
      await until(`!!document.querySelector(${Q(".dlv-docfind[data-replace=true]")}) && document.activeElement?.getAttribute("aria-label") === "Replace with"`);
      assert.equal(await app.run(`document.querySelector(${Q('input[aria-label="Find"]')}).value`), "Gulf");
      await k.type("Maghreb");
      await until(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim().endsWith("/ 5")`);
      await k.key("Enter", "Enter", 13);
      await until(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim().endsWith("/ 4")`);
      const replaceAll = await app.run(`(() => { const b = [...document.querySelectorAll(${Q(".dlv-docfind-act")})].find((x) => x.textContent.trim() === "Replace all"); if (!b || b.disabled) return false; b.click(); return true; })()`);
      assert.ok(replaceAll, "Replace all pressed");
      await until(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim() === "0 / 0"`);
      await until(`(document.querySelector(${Q('td[data-cell="1:0"]')})?.textContent ?? "") === "Maghreb"`);
      assert.equal(await app.run(`document.querySelector(${Q('td[data-cell="1:2"]')}).textContent`), "Maghreb lead");
      assert.equal(await app.run(`!!document.querySelector(${Q(".dlv-docfind-kept")})`), false, "nothing kept: nothing said");
      const after = await k.docText();
      assert.equal((after.match(/Gulf/g) ?? []).length, 0);
      // Undo once (Edit › Undo): Replace all goes in one step; the single Replace before it stays.
      await k.key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-docfind")})`);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      const edit = await app.run(`(() => { const b = [...document.querySelectorAll(${Q(".dlv-docs-menu")})].find((x) => x.textContent.trim() === "Edit"); if (!b) return false; b.setAttribute("data-t", "edit"); return true; })()`);
      assert.ok(edit);
      const undoShown = `[...document.querySelectorAll('[role=menu] [role^=menuitem]')].some((x) => x.getClientRects().length > 0 && x.textContent.trim().startsWith("Undo"))`;
      await k.press(`${MAIN} .dlv-docs-menu[data-t=edit]`);
      if (!(await until(undoShown, 2_500).then(() => true, () => false))) {
        await app.run(`(document.querySelector(${Q(".dlv-docs-menu[data-t=edit]")})?.click(), true)`);
        await until(undoShown);
      }
      await app.run(`([...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((x) => x.getClientRects().length > 0 && x.textContent.trim().startsWith("Undo")).click(), true)`);
      await until(`(document.querySelector(${Q('td[data-cell="1:0"]')})?.textContent ?? "") === "Gulf"`);
      const undone = await k.docText();
      assert.equal((undone.match(/Gulf/g) ?? []).length, 4, "five back but the one Replace took");
      assert.equal((undone.match(/Maghreb/g) ?? []).length, 1);
      console.log("# replace: Ctrl+H, Replace one (5 → 4), Replace all across paragraphs and cells, undone in one step");

      // A table cell: Tab and Shift+Tab across, ArrowDown and ArrowUp, Tab from the last cell adds a row.
      await k.press(`${MAIN} td[data-cell="1:1"]`);
      const cellIs = (label) => until(`document.activeElement?.getAttribute("aria-label") === ${J(label)}`);
      await cellIs("Row 2, column 2");
      await k.key("Tab", "Tab", 9);
      await cellIs("Row 2, column 3");
      await k.key("Tab", "Tab", 9, SHIFT);
      await cellIs("Row 2, column 2");
      await k.key("ArrowDown", "ArrowDown", 40);
      await cellIs("Row 3, column 2");
      await k.key("ArrowUp", "ArrowUp", 38);
      await cellIs("Row 2, column 2");
      await k.type("125");
      await k.key("Tab", "Tab", 9);
      await cellIs("Row 2, column 3");
      await until(`(document.querySelector(${Q('td[data-cell="1:1"]')})?.textContent ?? "") === "120125"`);
      await k.press(`${MAIN} td[data-cell="2:2"]`);
      await cellIs("Row 3, column 3");
      await k.key("Tab", "Tab", 9);
      await until(`document.querySelector(${Q(".dlv-doc-table")})?.rows.length === 4`);
      await cellIs("Row 4, column 1");
      await k.type("Oman");
      await k.key("Tab", "Tab", 9);
      await cellIs("Row 4, column 2");
      await until(`(document.querySelector(${Q('td[data-cell="3:0"]')})?.textContent ?? "") === "Oman"`);
      // Ctrl+F from the cell, then Escape: the search starts from the cell, and Escape puts the keys on the match it is
      // on (the closing paragraph's "Gulf", the next after the cell), its words selected, as from a paragraph's box.
      await k.key("f", "KeyF", 70, CTRL);
      await until(`!!document.querySelector(${Q(".dlv-docfind")})`);
      await k.key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-docfind")}) && document.activeElement?.tagName === "TEXTAREA"`);
      assert.equal(await app.run(`(() => { const t = document.activeElement; return t.value.slice(t.selectionStart, t.selectionEnd); })()`), "Gulf");
      assert.equal(await app.run(`document.activeElement.value`), CLOSE);
      await k.key("Escape", "Escape", 27);
      await until(`document.activeElement?.tagName !== "TEXTAREA"`);
      // The cells set in the document's own font (the engine's runs), never the page's fallback serif.
      const fonts = await app.run(`({ cell: getComputedStyle(document.querySelector(${Q('td[data-cell="0:0"]')})).fontFamily, run: getComputedStyle([...document.querySelectorAll(${Q('[data-block="1"] [data-text] span')})].find((e) => e.style.fontFamily) ?? document.querySelector(${Q('[data-block="1"] [data-text]')})).fontFamily })`);
      console.log(`# table: Tab, Shift+Tab, ArrowDown, ArrowUp, a row added by Tab, Ctrl+F from a cell and Escape onto the match, Escape commits; fonts ${J(fonts)}`);
      // The cell's family is the body's own: where the engine draws the body in the file's font, never the page's Georgia.
      assert.equal(fonts.cell.split(",")[0].replace(/"/g, "").trim(), fonts.run.split(",")[0].replace(/"/g, "").trim(), "the body's own family");

      // Shortcuts in a paragraph's box: Ctrl+Shift+8 bullets, Ctrl+Alt+1 Heading 1 and Ctrl+Alt+0 back, Tab in and out.
      await k.press(`${MAIN} [data-block="2"] [data-text]`);
      await until(`!!document.querySelector(${Q('[data-block="2"] textarea')})`);
      await k.key("*", "Digit8", 56, CTRL | SHIFT);
      await until(`document.querySelector(${Q('[data-block="2"]')})?.classList.contains("is-list")`);
      await until(`!!document.querySelector(${Q('[data-block="2"] textarea')})`);
      await k.key("*", "Digit8", 56, CTRL | SHIFT);
      await until(`!document.querySelector(${Q('[data-block="2"]')})?.classList.contains("is-list")`);
      await until(`!!document.querySelector(${Q('[data-block="2"] textarea')})`);
      await k.key("1", "Digit1", 49, CTRL | ALT);
      await until(`document.querySelector(${Q('[data-block="2"]')})?.classList.contains("is-h1")`);
      await until(`!!document.querySelector(${Q('[data-block="2"] textarea')})`);
      await k.key("0", "Digit0", 48, CTRL | ALT);
      await until(`!document.querySelector(${Q('[data-block="2"]')})?.classList.contains("is-h1")`);
      await until(`!!document.querySelector(${Q('[data-block="2"] textarea')})`);
      const indent = () => app.run(`parseFloat(getComputedStyle(document.querySelector(${Q('[data-block="2"]')})).marginInlineStart)`);
      const m0 = await indent();
      await k.key("Tab", "Tab", 9);
      await until(`Math.abs(parseFloat(getComputedStyle(document.querySelector(${Q('[data-block="2"]')})).marginInlineStart) - ${m0 + 48}) < 0.5`);
      await until(`document.activeElement === document.querySelector(${Q('[data-block="2"] textarea')})`);
      await k.key("Tab", "Tab", 9, SHIFT);
      await until(`Math.abs(parseFloat(getComputedStyle(document.querySelector(${Q('[data-block="2"]')})).marginInlineStart) - ${m0}) < 0.5`);
      assert.equal(await textOf(2), LINES[2], "the words untouched by it all");
      console.log("# shortcuts: Ctrl+Shift+8 on and off, Ctrl+Alt+1 and Ctrl+Alt+0, Tab and Shift+Tab indent");

      // The bar's layout: a phone's Find is the surface's top bar, upright and on its side (932×430, #58701).
      const layout = async (width, height) => {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Page.reload", { ignoreCache: false });
        await sleep(500);
        await until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
        await openDoc(app, k, id, project);
        await app.run(`(document.querySelector(${Q(".dlv-strip-find")}).click(), true)`);
        await until(`!!document.querySelector(${Q(".dlv-docfind")})`);
        await sleep(200);
        // A phone held upright draws no dock: Find takes the surface's top bar (MobileFind.tsx), as a phone's Docs does.
        return app.run(`(() => { const dock = document.querySelector(${Q(".dlv-docfind-dock")}); const bar = (dock?.firstElementChild ?? document.querySelector(${Q(".dlv-docfind")})).getBoundingClientRect(); const page = document.querySelector(${Q(".dlv-office-doc")}).getBoundingClientRect(); const s = document.querySelector("section.dlv:not([data-placement=inline])"); return { placement: s?.dataset.placement ?? null, position: dock ? getComputedStyle(dock).position : null, dockHeight: dock ? dock.getBoundingClientRect().height : null, inBar: !!s?.querySelector(".dlv-bar>.dlv-bar-find .dlv-docfind"), slotsHidden: [...(s?.querySelectorAll(".dlv-bar>.dlv-bar-slot") ?? [])].every((e) => e.getClientRects().length === 0), barLeft: bar.left, barRight: bar.right, barBottom: bar.bottom, pageTop: page.top, innerWidth, overflowX: document.documentElement.scrollWidth > innerWidth + 1 }; })()`);
      };
      const sideways = await layout(932, 430);
      console.log(`# 932×430: ${J(sideways)}`);
      assert.equal(sideways.inBar, true, `Find in the top bar on a phone on its side (${J(sideways)})`);
      assert.equal(sideways.slotsHidden, true, `the bar's own slots give way (${J(sideways)})`);
      assert.ok(sideways.barBottom <= sideways.pageTop + 0.5, `over the page, never on it (${J(sideways)})`);
      assert.ok(sideways.barRight <= sideways.innerWidth + 0.5 && sideways.barLeft >= -0.5);
      assert.equal(sideways.overflowX, false);
      const upright = await layout(390, 844);
      console.log(`# 390×844: ${J(upright)}`);
      // A phone held upright: Find takes the top bar whole (its other slots give way), over the page, never on it.
      assert.equal(upright.inBar, true, `Find in the top bar (${J(upright)})`);
      assert.equal(upright.slotsHidden, true, `the bar's own slots give way (${J(upright)})`);
      assert.ok(upright.barBottom <= upright.pageTop + 0.5, "over the page, never on it");
      assert.equal(upright.overflowX, false);
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      await app.send("Emulation.clearDeviceMetricsOverride");

      if (SHOTS) await shots(app, { glue, registerKept, project, thread, k });
    } finally {
      await app.close();
    }
  });
});

describe("Iter 3B · a Word file as people send it, drawn live", { skip: browserSkip }, () => {
  test("a link and a bold label in a cell, drawn by the document engine itself: Replace all writes the plain ones and the label's cell, says 1 kept; a double Replace writes once; a refused edit lets go on the second Escape; ⌘K links, edits and removes", { timeout: 600_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
    const { glue } = await engine();
    const app = await openApp({ width: 1440, height: 900, signal: t.signal });
    try {
      const project = rows(app.hub, "project")[0]?.id ?? null;
      const title = `Docs 3B marked ${Date.now().toString(36)}`;
      cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
      const id = registerKept(app.hub, { project, thread, name: "Marked Review.docx", mime: DOCX, bytes: markedDoc(glue) });
      const k = kit(app);
      const { Q, until } = k;
      const para = `document.querySelector(${Q('[data-block="0"] [data-text]')})?.textContent ?? ""`;
      const cell = (rc) => `document.querySelector(${Q(`td[data-cell="${rc}"]`)})?.textContent ?? ""`;
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
      await until(`(${para}) === "See Gulf site and Gulf data" && (${cell("0:0")}) === "Gulf: 120"`, 30_000);
      // The engine's own runs drawn (the paragraph in spans of its runs, not the file's plain text).
      await until(`document.querySelectorAll(${Q('[data-block="0"] [data-text] span')}).length >= 2`, 30_000);
      await sleep(400);

      // The strip's Find, then its Replace row (a paragraph holding a link may be one the capability map keeps).
      await app.run(`(document.querySelector(${Q(".dlv-strip-find")}).click(), true)`);
      await until(`!!document.querySelector(${Q(".dlv-docfind-more")})`);
      await app.run(`(document.querySelector(${Q(".dlv-docfind-more")}).click(), true)`);
      await until(`!!document.querySelector(${Q(".dlv-docfind[data-replace=true]")})`);
      const fill = async (label, text) => {
        await app.run(`(() => { const f = document.querySelector(${Q(`input[aria-label="${label}"]`)}); f.focus(); f.select(); return true; })()`);
        await k.type(text);
        await until(`document.querySelector(${Q(`input[aria-label="${label}"]`)})?.value === ${J(text)}`);
      };
      await fill("Find", "Gulf");
      await until(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim().endsWith("/ 4")`);
      await fill("Replace with", "Maghreb");
      const pressAct = (word, times = 1) => app.run(`(() => { const b = [...document.querySelectorAll(${Q(".dlv-docfind-act")})].find((x) => x.textContent.trim() === ${J(word)}); if (!b || b.disabled) return false; for (let i = 0; i < ${times}; i++) b.click(); return true; })()`);
      assert.ok(await pressAct("Replace all"), "Replace all pressed");
      await until(`(document.querySelector(${Q(".dlv-docfind-kept")})?.textContent.trim() ?? "") === "1 kept"`);
      await until(`(${para}) === "See Gulf site and Maghreb data"`);
      await until(`(${cell("0:0")}) === "Maghreb: 120"`);
      assert.equal(await app.run(cell("0:1")), "Maghreb lead");
      console.log("# live drawing: the linked Gulf kept (1 kept); the plain one and both cells written, the bold label's in its own run");

      // A replacement holding what is found (Maghreb → Maghrebi, as http → https), pressed twice at once: written once.
      await fill("Find", "Maghreb");
      await until(`document.querySelector(${Q(".dlv-docfind-count")})?.textContent.trim() === "1 / 3"`);
      await fill("Replace with", "Maghrebi");
      assert.ok(await pressAct("Replace", 2), "Replace pressed twice");
      await until(`(${para}).includes("Maghrebi")`);
      await sleep(1500);
      assert.equal(await app.run(para), "See Gulf site and Maghrebi data", "never Maghrebii");
      assert.equal(await app.run(cell("0:0")), "Maghreb: 120", "the second press wrote nothing, not even the next match");
      console.log("# double Replace: one write");
      await k.key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-docfind")})`);

      // Typed over the link's end and the words after it: the engine refuses that edit (one inside the link it takes), so
      // the words come back in their box; Escape on them unchanged lets them go (no trap), the paragraph as it was.
      const box = Q('[data-block="0"] textarea');
      const openBox = async (from, to = from) => {
        if (!(await app.run(`!!document.querySelector(${box})`))) {
          await k.press(`${MAIN} [data-block="0"] [data-text]`);
          await until(`!!document.querySelector(${box})`);
        }
        await app.run(`(() => { const t = document.querySelector(${box}); t.focus(); t.setSelectionRange(${from}, ${to}); t.dispatchEvent(new Event("select")); return true; })()`);
        await until(`document.activeElement === document.querySelector(${box})`);
      };
      await openBox(5, 10);
      await k.type("x");
      await until(`document.querySelector(${box})?.value === "See Gxite and Maghrebi data"`);
      await k.key("Escape", "Escape", 27);
      await sleep(800);
      await until(`document.querySelector(${box})?.value === "See Gxite and Maghrebi data" && document.activeElement === document.querySelector(${box})`, 10_000);
      await k.key("Escape", "Escape", 27);
      await until(`!document.querySelector(${box})`);
      assert.equal(await app.run(para), "See Gulf site and Maghrebi data", "the refused words let go");
      console.log("# refused edit: first Escape keeps the box, the second lets it go");

      const panel = Q(".dlv-doclink");
      const field = Q('.dlv-doclink input[aria-label="Link address"]');
      // ⌘K with a bare caret off any link: never the editor's (nothing prevented), so the app's own ⌘K (Search) has it.
      // Heard just after the editor's own listener (the window's capture): reached and not prevented means the editor
      // left it; the editor taking it stops it before this.
      await app.run(`(window.__k = null, document.addEventListener("keydown", (e) => { if (e.code === "KeyK") window.__k = { prevented: e.defaultPrevented }; }, true), true)`);
      await openBox(1);
      await k.key("k", "KeyK", 75, CTRL);
      await sleep(400);
      assert.deepEqual(await app.run(`window.__k`), { prevented: false }, "a bare caret off a link: ⌘K left to the app");
      assert.equal(await app.run(`!!document.querySelector(${panel})`), false);
      await k.key("Escape", "Escape", 27);
      await sleep(300);
      await k.key("Escape", "Escape", 27);
      await until(`!document.querySelector(${box})`).catch(() => undefined);
      console.log("# link: Ctrl+K with a bare caret is the app's (Search)");

      // ⌘K (Ctrl+K here) on "site": the panel, the field focused, the words painted; a bare address takes https://;
      // Apply (Enter) links it, and the link is drawn at once (no box opens over it).
      await openBox(9, 13);
      await app.run(`(window.__k = null, true)`);
      await k.key("k", "KeyK", 75, CTRL);
      await until(`!!document.querySelector(${panel}) && document.activeElement === document.querySelector(${field})`);
      assert.equal(await app.run(`window.__k`), null, "words selected: ⌘K is Link's, kept from the app");
      await until(`[...(CSS.highlights.get("dlv-doclink-target") ?? [])][0]?.toString() === "site"`);
      const apply = `document.querySelector(${Q(".dlv-doclink-apply")})`;
      assert.equal(await app.run(`${apply}.disabled`), true, "nothing typed: Apply off");
      await k.type("javascript:alert(1)");
      await until(`document.querySelector(${field})?.getAttribute("aria-invalid") === "true" && ${apply}.disabled`);
      await app.run(`(() => { const f = document.querySelector(${field}); f.select(); return true; })()`);
      await k.type("pill.dev");
      await until(`!${apply}.disabled && !document.querySelector(${field}).hasAttribute("aria-invalid")`);
      await k.key("Enter", "Enter", 13);
      await until(`!document.querySelector(${panel})`);
      await until(`[...document.querySelectorAll(${Q('[data-block="0"] .dlv-doc-link')})].some((e) => e.textContent === "site" && e.dataset.link === "https://pill.dev")`);
      assert.equal(await app.run(`!!document.querySelector(${box})`), false, "drawn on the page at once, no box over it");
      assert.equal(await app.run(`CSS.highlights.has("dlv-doclink-target")`), false, "the paint goes with the panel");
      // The file's own link (to a bookmark) drawn as a link too, never followable from here.
      assert.ok(await app.run(`[...document.querySelectorAll(${Q('[data-block="0"] .dlv-doc-link')})].some((e) => e.textContent === "Gulf" && !e.dataset.link)`));
      assert.equal(await app.run(para), "See Gulf site and Maghrebi data", "the words as they were");
      console.log("# link: Ctrl+K on a word, javascript: refused, pill.dev → https://pill.dev, drawn as a link");

      // The caret at the link's first letter: Edit, its address there; a new one applied in place of the old.
      await openBox(9);
      await k.key("k", "KeyK", 75, CTRL);
      await until(`document.querySelector(${field})?.value === "https://pill.dev" && !!document.querySelector(${Q(".dlv-doclink-remove")})`);
      await app.run(`(() => { const f = document.querySelector(${field}); f.select(); return true; })()`);
      await k.type("https://pill.dev/docs");
      await k.key("Enter", "Enter", 13);
      await until(`!document.querySelector(${panel}) && [...document.querySelectorAll(${Q('[data-block="0"] .dlv-doc-link')})].some((e) => e.textContent === "site" && e.dataset.link === "https://pill.dev/docs")`);
      console.log("# link: the caret at its first letter edits it; Apply writes the new address");

      // The caret in the link: Edit, Open on; Remove takes it off, the words kept, drawn plain at once.
      await openBox(11);
      await k.key("k", "KeyK", 75, CTRL);
      await until(`document.querySelector(${field})?.value === "https://pill.dev/docs"`);
      assert.equal(await app.run(`document.querySelector(${Q('.dlv-doclink [aria-label="Open link"]')})?.disabled`), false);
      await app.run(`(document.querySelector(${Q(".dlv-doclink-remove")}).click(), true)`);
      await until(`!document.querySelector(${panel}) && ![...document.querySelectorAll(${Q('[data-block="0"] .dlv-doc-link')})].some((e) => e.textContent === "site")`);
      assert.equal(await app.run(`!!document.querySelector(${box})`), false);
      assert.equal(await app.run(para), "See Gulf site and Maghrebi data");
      console.log("# link: the caret in it edits; Remove takes it off");

      // In a table cell: no Link (the engine links body paragraphs only).
      await k.press(`${MAIN} td[data-cell="0:1"]`);
      await until(`document.activeElement?.classList.contains("dlv-office-cell-edit")`);
      assert.equal(await app.run(`document.querySelector(${Q(".dlv-docs-linktool")})?.disabled`), true, "the strip's Link off in a cell");
      await k.key("k", "KeyK", 75, CTRL);
      await sleep(400);
      assert.equal(await app.run(`!!document.querySelector(${panel})`), false, "Ctrl+K in a cell opens nothing");
      await k.key("Escape", "Escape", 27);
      console.log("# link: off in a table cell");
    } finally {
      await app.close();
    }
  });

  // A press the page draws under: the link just applied is selected again as the engine draws it, for two seconds. That
  // came between the button going down and up too (a person holds it 100 ms and more), so the release found words
  // selected, read as the end of a selection, and no box opened however long one waited. Held here well past a drawing.
  test("a press held while an applied link is drawn opens the paragraph's box where it landed, whether it went down before the link was written or just after", { timeout: 300_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
    const { glue } = await engine();
    const app = await openApp({ width: 1440, height: 900, signal: t.signal });
    try {
      const project = rows(app.hub, "project")[0]?.id ?? null;
      const title = `Docs 3B held press ${Date.now().toString(36)}`;
      cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
      const id = registerKept(app.hub, { project, thread, name: "Held Press.docx", mime: DOCX, bytes: markedDoc(glue) });
      const k = kit(app);
      const { Q, until } = k;
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
      await until(`document.querySelector(${Q('[data-block="0"] [data-text]')})?.textContent === "See Gulf site and Gulf data"`, 30_000);
      await until(`document.querySelectorAll(${Q('[data-block="0"] [data-text] span')}).length >= 2`, 30_000);
      await sleep(400);

      const box = Q('[data-block="0"] textarea');
      const field = Q('.dlv-doclink input[aria-label="Link address"]');
      const linked = (url) => `[...document.querySelectorAll(${Q('[data-block="0"] .dlv-doc-link')})].some((e) => e.textContent === "site" && e.dataset.link === ${J(url)})`;
      const WORD = 24; // inside "data", well off "site" (9 to 13)
      const button = (type, c) => app.send("Input.dispatchMouseEvent", { type, x: c.x, y: c.y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
      /** Where the letter at `offset` of the paragraph is drawn. */
      const letter = (offset) =>
        app.run(`(() => { const w = document.createTreeWalker(document.querySelector(${Q('[data-block="0"] [data-text]')}), NodeFilter.SHOW_TEXT); let at = 0; for (let n = w.nextNode(); n; n = w.nextNode()) { if (${offset} < at + n.data.length) { const r = document.createRange(); r.setStart(n, ${offset} - at); r.setEnd(n, ${offset} - at + 1); const b = r.getBoundingClientRect(); return { x: b.left + 1, y: b.top + b.height / 2 }; } at += n.data.length; } return null; })()`);
      // What each press went down on, and what its release found selected.
      await app.run(`(window.__press = {}, window.addEventListener("mousedown", () => { const s = getSelection(); window.__press = { panel: !!document.querySelector(${Q(".dlv-doclink")}), before: s.isCollapsed ? "" : s.toString() }; }, true), window.addEventListener("mouseup", () => { window.__press.selected = getSelection().toString(); }, true), true)`);
      // The page's frames held and let go: the words are selected again in one, so a press can go down just before it.
      await app.run(`(() => { const raf = window.requestAnimationFrame.bind(window); let kept = null; window.requestAnimationFrame = (fn) => (kept ? (kept.push(fn), 0) : raf(fn)); window.__frames = { hold: () => ((kept = []), true), go: () => { const was = kept ?? []; kept = null; for (const fn of was) raf(fn); return was.length; } }; return true; })()`);
      const release = async (c) => {
        await button("mouseReleased", c);
        const opened = await until(`!!document.querySelector(${box})`, 5_000).catch(() => false);
        return { opened, caret: await app.run(`document.querySelector(${box})?.selectionStart ?? null`), ...(await app.run("window.__press")) };
      };
      /** ⌘K on "site" (its box opened first), an address typed, Apply not pressed yet. */
      const address = async (url) => {
        await sleep(2500); // the last link's words are selected again no more
        if (!(await app.run(`!!document.querySelector(${box})`))) await k.press(`${MAIN} [data-block="0"] [data-text]`);
        await until(`!!document.querySelector(${box})`);
        await app.run(`(() => { const t = document.querySelector(${box}); t.focus(); t.setSelectionRange(9, 13); t.dispatchEvent(new Event("select")); return true; })()`);
        await k.key("k", "KeyK", 75, CTRL);
        await until(`document.activeElement === document.querySelector(${field})`);
        await app.run(`(document.querySelector(${field}).select(), true)`);
        await k.type(url);
        await until(`document.querySelector(${Q(".dlv-doclink-apply")})?.disabled === false`);
      };
      const held = {};
      const say = (when) => console.log(`# held press, ${when}:`, J(held[when]));

      // Nothing being drawn: the same press, held as long, opens the box.
      let c = await letter(WORD);
      await button("mousePressed", c);
      await sleep(HOLD);
      held.quiet = await release(c);
      say("quiet");

      // Down with the link drawn and its words not selected again yet; they would be while it is held.
      await address("https://pill.dev");
      await app.run("window.__frames.hold()");
      await k.key("Enter", "Enter", 13);
      await until(linked("https://pill.dev"));
      c = await letter(WORD);
      await button("mousePressed", c);
      assert.ok((await app.run("window.__frames.go()")) > 0, "a frame was waiting");
      await sleep(HOLD);
      held.drawn = await release(c);
      say("drawn");

      // Down with the words selected again already.
      await address("https://pill.dev/a");
      await k.key("Enter", "Enter", 13);
      await until(`${linked("https://pill.dev/a")} && getSelection().toString() === "site"`);
      c = await letter(WORD);
      await button("mousePressed", c);
      await sleep(HOLD);
      held.selected = await release(c);
      say("selected");

      // Down while the new address is still being written, up once it is drawn.
      await address("https://pill.dev/b");
      c = await letter(WORD);
      await Promise.all([k.key("Enter", "Enter", 13), button("mousePressed", c)]);
      await until(linked("https://pill.dev/b"));
      await sleep(HOLD);
      held.writing = await release(c);
      say("writing");

      assert.equal(held.drawn.before, "", "drawn: down before the words were selected again");
      assert.equal(held.selected.before, "site", "selected: down after they were");
      assert.equal(held.writing.panel, true, "writing: down before the link was written");
      for (const [when, got] of Object.entries(held)) {
        assert.equal(got.opened, true, `${when}: the box opened`);
        assert.ok(Math.abs(got.caret - WORD) <= 1, `${when}: the caret where the press landed (${got.caret})`);
      }
    } finally {
      await app.close();
    }
  });

  // The same press under a format tool (`keep`, as every tool on the strip and every shortcut): bold on "revenue", the
  // button down on "office" in the same paragraph.
  test("a press held while a format tool's words are drawn opens the paragraph's box where it landed", { timeout: 300_000 }, async (t) => {
    const { app, k, down, letter, boxed, boxOf, release, bold } = await pressApp(t, "Held Format");
    const { until } = k;
    try {
      const WORD = 30;
      const held = {};
      const say = (when) => console.log(`# held press, bold, ${when}:`, J(held[when]));
      const press = async () => {
        const c = await letter(1, WORD);
        await down(c);
        return c;
      };
      const boldKey = () => k.key("b", "KeyB", 66, CTRL);

      // Down with the bold drawn and its words not selected again yet; they would be while it is held.
      await boxed(1, 5, 12);
      await app.run("window.__frames.hold()");
      await boldKey();
      await until(bold(true));
      let c = await press();
      assert.ok((await app.run("window.__frames.go()")) > 0, "a frame was waiting");
      await sleep(HOLD);
      held.drawn = await release(1, c);
      say("drawn");

      // Down with the words selected again already.
      await boxed(1, 5, 12);
      await boldKey();
      await until(`${bold(false)} && getSelection().toString() === "revenue"`);
      c = await press();
      await sleep(HOLD);
      held.selected = await release(1, c);
      say("selected");

      // Down while the bold is still being written, up once it is drawn.
      await boxed(1, 5, 12);
      await app.run("window.__edits.hold()");
      await boldKey();
      await until(`window.__edits.waiting() > 0 && !document.querySelector(${boxOf(1)})`);
      c = await press();
      assert.ok((await app.run("window.__edits.go()")) > 0, "the bold was still being written");
      await until(bold(true));
      await sleep(HOLD);
      held.writing = await release(1, c);
      say("writing");

      assert.equal(held.drawn.before, "", "drawn: down before the words were selected again");
      assert.equal(held.selected.before, "revenue", "selected: down after they were");
      for (const [when, got] of Object.entries(held)) {
        assert.equal(got.opened, true, `${when}: the box opened`);
        assert.ok(Math.abs(got.caret - WORD) <= 1, `${when}: the caret where the press landed (${got.caret})`);
      }
    } finally {
      await app.close();
    }
  });

  // A tool that gives the box back (alignment, lists, styles) did so whatever was pressed while it was being written:
  // the box opened by that press went to the old paragraph's, with the words typed in it.
  test("a press on another paragraph or a cell while a tool is being written keeps its box, and the words typed in it", { timeout: 300_000 }, async (t) => {
    const { app, k, down, letter, boxed, boxOf, at, release } = await pressApp(t, "Pressed Away");
    const { Q, until } = k;
    try {
      const WORD = 11; // "held" in "The Levant held its line."
      const aligned = (to) => `getComputedStyle(document.querySelector(${Q('[data-block="1"]')})).textAlign === ${J(to)}`;
      const got = {};
      const say = (when) => console.log(`# pressed away, ${when}:`, J(got[when]));
      /** An alignment asked for from the first paragraph's box, its edit held on its way to the engine. */
      const align = async (from, to, key, code, vk) => {
        await boxed(1, from, to);
        await app.run("window.__edits.hold()");
        await k.key(key, code, vk, CTRL | SHIFT);
        await until(`window.__edits.waiting() > 0 && !document.querySelector(${boxOf(1)})`);
      };
      const land = async (to) => {
        assert.ok((await app.run("window.__edits.go()")) > 0, `${to}: still being written`);
        await until(aligned(to));
        await sleep(HOLD);
      };

      // Nothing pressed: the box comes back, its words selected.
      await align(5, 12, "E", "KeyE", 69);
      await land("center");
      got.stayed = await at();
      say("stayed");

      // Pressed, let go and typed in while the tool is being written.
      await align(5, 12, "R", "KeyR", 82);
      let c = await letter(2, WORD);
      await down(c);
      const early = await release(2, c);
      await k.type("firmly ");
      await land("right");
      got.letGo = { ...(await at()), early: early.opened, text: await app.run(`document.querySelector(${boxOf(2)})?.value ?? document.querySelector(${Q('[data-block="2"] [data-text]')})?.textContent`) };
      say("letGo");

      // Down while it is being written, up once it has landed: no box opens under the press.
      await align(5, 12, "E", "KeyE", 69);
      c = await letter(2, WORD);
      await down(c);
      await land("center");
      const under = await app.run(`!!document.querySelector(${boxOf(1)})`);
      await release(2, c);
      got.held = { ...(await at()), under };
      say("held");

      // From a bare caret, and a table's cell pressed: the cell's box opens once the tool has landed.
      await align(8, 8, "R", "KeyR", 82);
      await k.press(`${MAIN} td[data-cell="1:1"]`);
      await land("right");
      got.cell = await at();
      say("cell");

      assert.deepEqual([got.stayed.block, got.stayed.from, got.stayed.to], ["1", 5, 12], "nothing pressed: the box is back, its words selected");
      assert.equal(got.letGo.early, true, "let go: the box opened while the tool was being written");
      assert.equal(got.letGo.text, "The Levant firmly held its line.", "let go: the words typed are kept");
      assert.deepEqual([got.letGo.block, got.letGo.from], ["2", WORD + "firmly ".length], "let go: typing goes on in the paragraph pressed");
      assert.equal(got.held.under, false, "held: the old paragraph's box stays closed under the press");
      assert.equal(got.held.block, "2", "held: the box of the paragraph pressed");
      assert.ok(Math.abs(got.held.from - WORD) <= 1, `held: the caret where the press landed (${got.held.from})`);
      assert.equal(got.cell.cell, "1:1", "cell: the cell pressed has its box");
    } finally {
      await app.close();
    }
  });

  // A press in the tool's own paragraph: its box opened while the tool was being written, and the tool's edit, drawing
  // that paragraph again, took the box away.
  test("a press in the same paragraph while a tool is being written keeps its box, its caret and the words typed in it", { timeout: 300_000 }, async (t) => {
    const { app, k, down, letter, boxed, boxOf, at, release, bold } = await pressApp(t, "Pressed Same");
    const { Q, until } = k;
    try {
      const PLACE = 30;
      const aligned = (to) => `getComputedStyle(document.querySelector(${Q('[data-block="1"]')})).textAlign === ${J(to)}`;
      const textOf = () => app.run(`document.querySelector(${boxOf(1)})?.value ?? document.querySelector(${Q('[data-block="1"] [data-text]')})?.textContent ?? null`);
      /** The box left, and its words drawn in the paragraph: for a moment after it closes, those from before it show. */
      const leave = async ({ block, text }) => {
        if (block) await k.key("Escape", "Escape", 27);
        await until(`!document.querySelector(${boxOf(1)}) && document.querySelector(${Q('[data-block="1"] [data-text]')})?.textContent === ${J(text)}`);
      };
      const got = {};
      const E = ["E", "KeyE", 69, CTRL | SHIFT];
      const R = ["R", "KeyR", 82, CTRL | SHIFT];
      const B = ["b", "KeyB", 66, CTRL];
      for (const [when, from, to, keys, landed, typed] of [
        ["align, words selected", 5, 12, E, aligned("center"), "firmly "],
        ["align, a caret", 8, 8, R, aligned("right"), "firmly "],
        ["bold, words selected", 5, 12, B, bold(true), "firmly "],
        ["bold, a caret", 8, 8, B, bold(false), "firmly "],
        ["align, nothing typed", 5, 12, E, aligned("center"), ""],
        ["bold, nothing typed", 5, 12, B, bold(true), ""],
      ]) {
        await boxed(1, from, to);
        await app.run("window.__edits.hold()");
        await k.key(...keys);
        await until(`window.__edits.waiting() > 0 && !document.querySelector(${boxOf(1)})`);
        const was = await textOf();
        const c = await letter(1, PLACE);
        await down(c);
        const early = await release(1, c);
        if (typed) await k.type(typed);
        // The box as it stands before the edit lands: gone from the page once its paragraph is drawn again.
        await app.run(`(window.__box = document.querySelector(${boxOf(1)}), true)`);
        assert.ok((await app.run("window.__edits.go()")) > 0, `${when}: still being written`);
        await until("!window.__box?.isConnected");
        await sleep(HOLD);
        const after = { ...(await at()), text: await textOf() };
        await k.type("on ");
        const then = { ...(await at()), text: await textOf() };
        got[when] = { early, was, typed, after, then };
        console.log(`# pressed in the same paragraph, ${when}:`, J(got[when]));
        // Left, its words are staged and the tool's format is there.
        await leave(then);
        await until(landed);
        got[when].left = await textOf();
      }
      // At the edit's own pace, the press straight after the key: whichever comes first, its box is there to type in.
      const own = {};
      for (const [when, from, to, keys] of [
        ["align, words selected", 5, 12, E.with(0, "L").with(1, "KeyL").with(2, 76)],
        ["align, a caret", 8, 8, E],
        ["bold, words selected", 5, 12, B],
        ["bold, a caret", 8, 8, B],
      ]) {
        const was = await textOf();
        const c = await letter(1, PLACE);
        await boxed(1, from, to);
        await k.key(...keys);
        await down(c);
        await release(1, c);
        await sleep(2000);
        const after = await at();
        await k.type("on ");
        own[when] = { was, after, then: { ...(await at()), text: await textOf() } };
        console.log(`# pressed in the same paragraph at once, ${when}:`, J(own[when]));
        await leave(own[when].then);
      }
      for (const [when, { early, was, typed, after, then, left }] of Object.entries(got)) {
        assert.equal(early.opened, true, `${when}: the box opened while the tool was being written`);
        assert.ok(Math.abs(early.caret - PLACE) <= 1, `${when}: the caret where the press landed (${early.caret})`);
        const put = (words) => was.slice(0, early.caret) + words + was.slice(early.caret);
        const caret = early.caret + typed.length;
        assert.deepEqual([after.block, after.from, after.to], ["1", caret, caret], `${when}: the box is still open, its caret where it was`);
        assert.equal(after.text, put(typed), `${when}: the words typed before the edit landed are kept`);
        assert.deepEqual([then.block, then.from, then.text], ["1", caret + 3, put(`${typed}on `)], `${when}: typing goes on there`);
        assert.equal(left, put(`${typed}on `), `${when}: the words stay once the box is left`);
      }
      for (const [when, { was, after, then }] of Object.entries(own)) {
        assert.deepEqual([after.block, after.from], ["1", after.to], `at once, ${when}: the box is open, a caret in it`);
        assert.deepEqual([then.block, then.from, then.text], ["1", after.from + 3, `${was.slice(0, after.from)}on ${was.slice(after.from)}`], `at once, ${when}: typing goes on there`);
      }
    } finally {
      await app.close();
    }
  });

  // Words selected across two paragraphs, one of them drawn again under the press: one end of the selection moves with
  // its words and the other stays, so the selection is neither gone nor the one the press found, and no box opened.
  test("a press held on words selected across two paragraphs opens a box where it landed when one of them is drawn again under it", { timeout: 300_000 }, async (t) => {
    const { app, k, down, up, drag, letter, boxed, release, bold } = await pressApp(t, "Across Two");
    const { Q, until } = k;
    try {
      await boxed(1, 5, 12);
      await k.key("b", "KeyB", 66, CTRL);
      await until(bold(true));
      await sleep(2500); // its words are selected again no more
      const held = {};
      /** Words dragged over from the first paragraph into the second, then a press held on them at a letter. */
      const across = async (when, [block, offset], under) => {
        // The box the last press opened closed, nothing typed in it: Redo stays.
        if (await app.run(`!!document.querySelector(${Q("textarea.dlv-office-edit")})`)) await k.key("Escape", "Escape", 27);
        await until(`!document.querySelector(${Q("textarea.dlv-office-edit")}) && [1, 2].every((i) => document.querySelector(${J(MAIN)} + ' [data-block="' + i + '"] [data-text]'))`);
        await app.run("(getSelection().removeAllRanges(), true)");
        const from = await letter(1, 20);
        const to = await letter(2, 20);
        await down(from);
        await drag({ x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 });
        await drag(to);
        await up(to);
        const c = await letter(block, offset);
        await down(c);
        await under?.();
        await sleep(HOLD);
        held[when] = { ...(await release(block, c)), offset };
        console.log(`# held press, across two paragraphs, ${when}:`, J(held[when]));
      };
      await across("quiet", [2, 6]);
      // Undo and Redo draw the first paragraph again, the second as it was.
      await across("onKept", [2, 6], async () => {
        await k.key("z", "KeyZ", 90, CTRL);
        await until(bold(false));
      });
      await across("onRedrawn", [1, 30], async () => {
        await k.key("Z", "KeyZ", 90, CTRL | SHIFT);
        await until(bold(true));
      });

      assert.equal(held.quiet.moved, 0, "quiet: the selection as the press found it");
      for (const when of ["onKept", "onRedrawn"]) assert.equal(held[when].moved, 1, `${when}: one end moved, the other kept`);
      for (const [when, got] of Object.entries(held)) {
        assert.ok(got.before.includes("\n") && got.selected, `${when}: words selected across both, down and up`);
        assert.equal(got.opened, true, `${when}: the box opened`);
        assert.ok(Math.abs(got.caret - got.offset) <= 1, `${when}: the caret where the press landed (${got.caret})`);
      }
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

/**
 * The gate's pictures, each on a fresh copy of the review (an edit never carried into the next): Find and replace open
 * with its matches painted in paragraphs and the table; and a cell being typed in on the row Tab just added. Each with
 * its facts: no sideways scroll, no coarse target under 44px, the bar inside the screen.
 */
async function shots(app, { glue, registerKept, project, thread, k }) {
  mkdirSync(SHOTS, { recursive: true });
  const manifest = [];
  const facts = (extra) =>
    app
      .run(
        `(() => { const coarse = matchMedia("(pointer: coarse)").matches; const small = coarse ? [...document.querySelectorAll(${J(`${MAIN} .dlv-docfind :is(button,input)`)})].filter((e) => e.getClientRects().length > 0).filter((e) => { const r = e.getBoundingClientRect(); return r.height < 43.5 || (e.tagName === "BUTTON" && r.width < 43.5); }).map((e) => e.getAttribute("aria-label") ?? e.textContent.trim()) : []; const bar = document.querySelector(${J(`${MAIN} .dlv-docfind`)})?.getBoundingClientRect(); return { overflowX: document.documentElement.scrollWidth > innerWidth + 1, coarse, small, barInside: bar ? bar.left >= -0.5 && bar.right <= innerWidth + 0.5 : null, ...${J(extra)} }; })()`,
      )
      .catch(() => ({}));
  const snap = async (name, extra = {}) => {
    await sleep(450);
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
    manifest.push({ name, ...(await facts(extra)) });
  };
  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const theme of ["dark", "light"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await k.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      const id = registerKept(app.hub, { project, thread, name: `Regional Review (${device.name} ${theme}).docx`, mime: DOCX, bytes: reviewDoc(glue) });
      await openDoc(app, k, id, project);
      const base = `docs-3b-${device.name}-${theme}`;
      // (a) Find and replace: "Gulf" painted in paragraphs and cells, the Replace row open.
      await app.run(`(document.querySelector(${k.Q(".dlv-strip-find")}).click(), true)`);
      await k.until(`!!document.querySelector(${k.Q(".dlv-docfind")})`);
      await app.run(`(document.querySelector(${k.Q('input[aria-label="Find"]')}).focus(), true)`);
      await k.type("Gulf");
      await app.run(`(document.querySelector(${k.Q(".dlv-docfind-more")}).click(), true)`);
      await k.until(`!!document.querySelector(${k.Q('input[aria-label="Replace with"]')})`);
      await app.run(`(document.querySelector(${k.Q('input[aria-label="Replace with"]')}).focus(), true)`);
      await k.type("Maghreb");
      await k.until(`(CSS.highlights.get("dlv-docfind")?.size ?? 0) >= 3`);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await snap(`${base}-find-replace`, { count: await k.count() });
      await app.run(`(document.querySelector(${k.Q('.dlv-docfind button[aria-label="Close"]')})?.click(), true)`);
      await k.until(`!document.querySelector(${k.Q(".dlv-docfind")})`);
      // (b) The last cell, Tab: a row added, its first cell open for typing with a word in it.
      await k.press(`${MAIN} td[data-cell="2:2"]`);
      await k.until(`document.activeElement?.getAttribute("aria-label") === "Row 3, column 3"`);
      await k.key("Tab", "Tab", 9);
      await k.until(`document.activeElement?.getAttribute("aria-label") === "Row 4, column 1"`);
      await k.type("Oman");
      await app.run(`(document.querySelector(${k.Q(".dlv-doc-table")}).scrollIntoView({ block: "center" }), true)`);
      await snap(`${base}-table-tab-row`, { rows: await app.run(`document.querySelector(${k.Q(".dlv-doc-table")}).rows.length`) });
      await k.key("Escape", "Escape", 27);
    }
  }
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  await app.send("Emulation.clearDeviceMetricsOverride");
  writeFileSync(join(SHOTS, "docs-3b-manifest.json"), JSON.stringify(manifest, null, 2));
  assert.deepEqual(manifest.filter((m) => m.overflowX || m.barInside === false).map((m) => m.name), [], "no picture scrolls sideways or cuts the bar");
  assert.deepEqual(manifest.filter((m) => (m.small ?? []).length).map((m) => `${m.name}: ${m.small.join(", ")}`), [], "every target of the bar a finger's size");
  assert.deepEqual(manifest.filter((m) => m.name.endsWith("-table-tab-row")).map((m) => m.rows), Array(8).fill(4), "a row added by Tab in every picture");
}

// ------------------------------------------------------------------------------------------------- Track 5A (9.4 → 9.5)

/** A real PNG of `w` × `h` (grey), as a camera or a screenshot tool writes one. */
function tinyPng(w, h) {
  const chunk = (type, data) => {
    const b = Buffer.alloc(12 + data.length);
    b.writeUInt32BE(data.length, 0);
    b.write(type, 4, "latin1");
    data.copy(b, 8);
    b.writeUInt32BE(crc32(b.subarray(4, 8 + data.length)), 8 + data.length);
    return b;
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  const raw = Buffer.alloc((w * 3 + 1) * h, 0x9a);
  for (let y = 0; y < h; y++) raw[y * (w * 3 + 1)] = 0;
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}
/** A JPEG's header as far as its frame (`SOF0`): what its size is read from. */
const jpegHead = (w, h) => Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, ...Buffer.from("JFIF\0"), 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xc0, 0x00, 0x11, 8, h >> 8, h & 255, w >> 8, w & 255, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
const gifHead = (w, h) => Buffer.from([...Buffer.from("GIF89a"), w & 255, w >> 8, h & 255, h >> 8, 0, 0, 0]);

describe("Track 5A · pictures with no page", () => {
  test("a picture's kind and size from its header, as the engine reads it; anything else, or past 16384 px a side, none", () => {
    assert.deepEqual(O.imageFacts(new Uint8Array(tinyPng(1200, 600))), { mime: "image/png", width: 1200, height: 600 });
    assert.deepEqual(O.imageFacts(new Uint8Array(jpegHead(640, 480))), { mime: "image/jpeg", width: 640, height: 480 });
    assert.deepEqual(O.imageFacts(new Uint8Array(gifHead(32, 16))), { mime: "image/gif", width: 32, height: 16 });
    assert.equal(O.imageFacts(new Uint8Array(tinyPng(16385, 1).subarray(0, 33))), null, "a side past the engine's 16384 px");
    for (const bad of [Buffer.from("<svg xmlns='http://www.w3.org/2000/svg'/>"), Buffer.from("BM\0\0"), Buffer.from([0x89, 0x50, 0x4e, 0x47]), Buffer.from([0xff, 0xd8, 0x00]), Buffer.alloc(0)])
      assert.equal(O.imageFacts(new Uint8Array(bad)), null, bad.toString("latin1").slice(0, 8));
  });

  test("its size as the engine would give it: 96 DPI, shrunk (never grown) to the text width and 9 in, proportions kept", () => {
    const fit = { width: O.DOC_TEXT_WIDTH_EMU, height: O.DOC_IMAGE_MAX_HEIGHT_EMU };
    assert.deepEqual(O.imageFitEmu({ width: 100, height: 50 }, fit), { width_emu: 952_500, height_emu: 476_250 }, "small: as it is");
    assert.deepEqual(O.imageFitEmu({ width: 1200, height: 600 }, { width: 5_731_510, height: O.DOC_IMAGE_MAX_HEIGHT_EMU }), { width_emu: 5_731_510, height_emu: 2_865_755 }, "wide: the width limits");
    assert.deepEqual(O.imageFitEmu({ width: 300, height: 3000 }, fit), { width_emu: 822_960, height_emu: 8_229_600 }, "tall: 9 in limits");
    assert.equal(O.imageFitEmu({ width: 0, height: 10 }, fit), null);
  });

  test("Insert › Image's op: the picture after a block (the start when null), base64 and sizes the engine takes, or nothing", () => {
    const data = O.base64Of(new Uint8Array(tinyPng(4, 2)));
    assert.equal(Buffer.from(data, "base64").equals(tinyPng(4, 2)), true, "base64 round trip");
    const big = new Uint8Array(70_000).fill(7);
    assert.equal(Buffer.from(O.base64Of(big), "base64").equals(Buffer.from(big)), true, "past one chunk");
    assert.deepEqual(O.insertImageOps(3, data, { width_emu: 38_100, height_emu: 19_050 }, { name: "chart.png", alt_text: " Q3 chart " }), [
      { op: "docx_insert_image", after_block: 3, data_base64: data, width_emu: 38_100, height_emu: 19_050, name: "chart.png", alt_text: "Q3 chart" },
    ]);
    assert.deepEqual(O.insertImageOps(null, data), [{ op: "docx_insert_image", data_base64: data }], "the start; the engine sizes it");
    assert.deepEqual(O.insertImageOps(-1, data), []);
    assert.deepEqual(O.insertImageOps(0, ""), []);
    assert.deepEqual(O.insertImageOps(0, "not base64!"), []);
    assert.deepEqual(O.insertImageOps(0, "A".repeat(O.IMAGE_MOST.base64 + 4)), [], "past the engine's 14 MiB of base64");
    assert.deepEqual(O.insertImageOps(0, data, { width_emu: 0 }), []);
    assert.deepEqual(O.insertImageOps(0, data, { height_emu: 1.5 }), []);
    assert.deepEqual(O.insertImageOps(0, data, {}, { name: "a\u0001b", alt_text: "x".repeat(1025) }), [{ op: "docx_insert_image", after_block: 0, data_base64: data }], "words the engine refuses are left out");
    assert.deepEqual(O.insertSlideImageOps(1, 257, data, 0, 0, { cx: 952_500 }), [{ op: "pptx_insert_image", slide_index: 1, slide_id: 257, data_base64: data, x: 0, y: 0, cx: 952_500 }]);
    assert.deepEqual(O.insertSlideImageOps(1, null, data, 1.5, 0), []);
  });

  test("the pictures read back by block, counted as crates/office counts blocks (through content controls); never a table's, a fallback's or an external one", () => {
    const xml = `<?xml version="1.0"?><w:document xmlns:w="w" xmlns:wp="wp" xmlns:a="a" xmlns:r="r" xmlns:mc="mc"><w:body>
      <w:p><w:r><w:t>Title &lt;b&gt;</w:t></w:r></w:p>
      <w:p/>
      <w:sdt><w:sdtPr/><w:sdtContent><w:p><w:r><w:drawing><wp:inline><wp:extent cx="952500" cy="476250"/><wp:docPr id="1" name="P1" descr="Q3 &amp; Q4"/><a:graphic><a:blip r:embed="rId5"/></a:graphic></wp:inline></w:drawing></w:r></w:p></w:sdtContent></w:sdt>
      <w:tbl><w:tr><w:tc><w:p><w:r><w:drawing><wp:inline><wp:extent cx="1" cy="1"/><a:blip r:embed="rId5"/></wp:inline></w:drawing></w:r></w:p></w:tc></w:tr></w:tbl>
      <w:p><mc:AlternateContent><mc:Choice><w:drawing><wp:anchor><wp:extent cx="200" cy="100"/><wp:docPr id="2" name="P2" title="Map"/><a:blip r:embed="rId6"/></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:drawing><wp:inline><wp:extent cx="9" cy="9"/><a:blip r:embed="rId5"/></wp:inline></w:drawing></mc:Fallback></mc:AlternateContent><w:r><w:drawing><wp:inline><wp:extent cx="5" cy="5"/><a:blip r:embed="rId7"/></wp:inline></w:drawing></w:r></w:p>
      <w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:left="1800" w:right="1440"/></w:sectPr>
    </w:body></w:document>`;
    const rels = `<Relationships><Relationship Id="rId5" Target="media/image1.png"/><Relationship Id="rId6" Target="/word/media/Map%201.JPEG"/><Relationship Id="rId7" TargetMode="External" Target="https://x.y/z.png"/></Relationships>`;
    const { pictures, textWidthEmu } = D.parseDocxDrawings(xml, rels);
    assert.deepEqual([...pictures], [
      [2, [{ part: "word/media/image1.png", cx: 952500, cy: 476250, alt: "Q3 & Q4", descr: "Q3 & Q4", imageIndex: 0, drawingId: "1" }]],
      [4, [{ part: "word/media/map 1.jpeg", cx: 200, cy: 100, alt: "Map", descr: "", imageIndex: 0, drawingId: "2" }]],
    ]);
    assert.equal(textWidthEmu, (12240 - 1800 - 1440) * 635, "the page less its margins");
    assert.equal(D.parseDocxDrawings("<w:document><w:body><w:p/></w:body></w:document>", null).textWidthEmu, null, "no page said: the engine's own default");
  });

  test("the Link tool's state: a box's offsets past what is typed; a drawn cell's link at a caret or a selection", () => {
    assert.equal(D.savedOffset("Read the Gulf report", "Read the Gulf report", 9), 9);
    assert.equal(D.savedOffset("Read the Gulf report", "Read thexx Gulf report", 3), 3, "before the typing");
    assert.equal(D.savedOffset("Read the Gulf report", "Read thexx Gulf report", 12), 10, "after it");
    assert.equal(D.savedOffset("Read the Gulf report", "Read thexx Gulf report", 9), null, "in it");
    const cell = { t: "p", runs: [{ t: "text", text: "See " }, { t: "text", text: "Gulf", href: "https://pill.dev" }, { t: "text", text: " data" }] };
    assert.equal(D.drawnLinkAt(cell, 6, 6), true, "inside");
    assert.equal(D.drawnLinkAt(cell, 4, 4), true, "at its start");
    assert.equal(D.drawnLinkAt(cell, 8, 8), true, "at its end");
    assert.equal(D.drawnLinkAt(cell, 2, 2), false);
    assert.equal(D.drawnLinkAt(cell, 0, 5), true, "a selection reaching into it");
    assert.equal(D.drawnLinkAt(cell, 9, 12), false);
    assert.equal(D.drawnLinkAt(undefined, 0, 0), false);
  });

  test("Mi-2: Link's words held only while they read as opened and, editing a link, that link is still over them", () => {
    const b = { block_index: 0, kind: "paragraph", text: "Read the Gulf report", format: { links: [{ start: 9, end: 13, url: "https://pill.dev" }] } };
    const t = { from: 9, to: 13, expect: "Gulf", edit: true };
    assert.equal(D.linkHeld(b, t, O.safeLinkUrl), true);
    assert.equal(D.linkHeld({ ...b, format: { links: [] } }, t, O.safeLinkUrl), false, "the link undone, the words left");
    assert.equal(D.linkHeld({ ...b, format: { links: [] } }, { ...t, edit: false }, O.safeLinkUrl), true, "words to link: no link needed");
    assert.equal(D.linkHeld({ ...b, text: "Read the Oman report" }, t, O.safeLinkUrl), false, "the words changed");
    assert.equal(D.linkHeld({ ...b, format: { links: [{ start: 9, end: 20, url: "https://pill.dev" }] } }, t, O.safeLinkUrl), false, "a link over other words");
    assert.equal(D.linkHeld(undefined, t, O.safeLinkUrl), false);
  });
});

describe("Track 5A · the view, read as source", () => {
  const src = code("DocumentEditor.tsx");
  const parity = raw("docs-parity.css");
  const tools = src.slice(src.indexOf("const editTools = () => ("), src.indexOf("const ruler = () => ("));

  test("one Link tool: beside B, I and U under a finger (live with the pointer), in Insert under a mouse; on wherever the caret is on a link", () => {
    assert.equal((src.match(/class="dlv-tool is-icon dlv-docs-linktool"/g) ?? []).length, 1, "drawn once, placed by the pointer");
    assert.match(src, /const coarseQuery = typeof matchMedia === "function" \? matchMedia\("\(pointer: coarse\)"\) : null;/);
    assert.match(src, /coarseQuery\.addEventListener\?\.\("change", onPointer\);/);
    const format = tools.slice(tools.indexOf('<ToolGroup label="Format">'), tools.indexOf('<ToolGroup label="Align"'));
    assert.ok(format.indexOf('aria-label="Underline"') < format.indexOf("<Show when={coarse()}>{linkTool()}</Show>") && format.indexOf("<Show when={coarse()}>{linkTool()}</Show>") < format.indexOf('aria-label="Strikethrough"'), "right after U");
    const insert = tools.slice(tools.indexOf("<ToolGroup label={DOCS_WORDS.insertGroup}"), tools.indexOf("<Show when={tableAt()}>"));
    assert.match(insert, /<Show when=\{!coarse\(\)\}>\{linkTool\(\)\}<\/Show>/);
    assert.match(src, /aria-pressed=\{linkTarget\(\) \|\| linkHere\(\) \? "true" : "false"\}/);
    const here = src.slice(src.indexOf("const linkHere = createMemo(() => {"), src.indexOf("async function openLink()"));
    assert.match(here, /savedOffset\(b\.text, draft\(\), s\.from\)/, "in the box, past what is typed");
    assert.match(here, /return drawnLinkAt\(p\.drawn, from - at, to - at\);/, "in a cell's box, from its drawn runs");
    assert.match(here, /!!linkAt\(paragraphLinks\(b, safeLinkUrl\), from, to\)/);
  });

  test("view only: a bare tap or click follows a safe link, never a drag's end; still one place opens anything", () => {
    assert.match(src, /const followTap = \(\) => !props\.compact && !props\.api\.mayEdit\(\);/);
    assert.match(src, /const tapped = !modified && ev\.button === 0 && followTap\(\) && \(window\.getSelection\(\)\?\.isCollapsed \?\? true\);/);
    assert.match(src, /const link = modified \|\| tapped \? target\?\.closest\?\.\("\[data-link\]"\) : null;/);
    assert.equal((src.match(/window\.open\(/g) ?? []).length, 1, "followLink, safe addresses only");
    assert.match(src, /data-follow=\{followTap\(\) \? "true" : undefined\}/);
    assert.match(parity, /\.dlv-office-doc\[data-follow=true\] \.dlv-doc-link\[data-link\]\{cursor:pointer\}/);
  });

  test("Insert › Image: where the engine takes one and an insert may be made; checked before it is read; one step after the block the tools act on", () => {
    assert.match(src, /const imageOff = \(\) => noInsert\(\) \|\| !\(props\.api\.view\(\)\.inspection\.capabilities\?\.operations \?\? \[\]\)\.includes\("docx_insert_image"\);/);
    assert.match(src, /<MenuItem class="mi dlv-docs-image-item" disabled=\{imageOff\(\)\} onSelect=\{pickImage\}>\s*\{DOCS_WORDS\.image\}/);
    assert.match(tools, /class="dlv-tool is-icon dlv-docs-imagetool" aria-label=\{DOCS_WORDS\.insertImage\}[^>]*disabled=\{imageOff\(\)\} onClick=\{pickImage\}>/);
    assert.match(src, /accept="image\/png,image\/jpeg,image\/gif"/);
    const ins = src.slice(src.indexOf("async function insertImage(file: File)"), src.indexOf("/** What a table tool stages"));
    assert.ok(ins.indexOf("file.size > IMAGE_MOST.bytes") < ins.indexOf("file.arrayBuffer()"), "10 MiB checked before a byte is read");
    assert.ok(ins.indexOf("imageFacts(bytes)") < ins.indexOf("base64Of(bytes)"));
    assert.match(ins, /imageFitEmu\(facts, \{ width, height: DOC_IMAGE_MAX_HEIGHT_EMU \}\)/);
    assert.match(ins, /await insertBlock\(DOCS_WORDS\.insertImage, \(at\) => \{/, "one undo step, after what a box holds is staged");
    assert.equal(DOCS_WORDS_OF(src).image, "Image…");
    // Drawn in Edit and Text from the file's own media, outside the words (so offsets hold), never wider than the page.
    assert.match(src, /void docxPictures\(bytes, \(key\) => pictureUrls\.has\(key\), /);
    assert.match(src, /URL\.revokeObjectURL\(url\);/);
    assert.match(src, /<img class="dlv-doc-pic" src=\{p\.url\} alt=\{p\.alt\} draggable="false"/);
    assert.ok(src.indexOf('<span class="dlv-doc-pics"') >= 0 && src.indexOf('<span class="dlv-doc-pics"') < src.indexOf("<span data-text "));
    assert.match(parity, /\.dlv-office-doc \.dlv-doc-pic\{display:inline-block;max-width:100%;height:auto;/);
  });

  test("Mi-1: a match's words wait for a cell only when that cell opens; Mi-2: Apply, Remove and the panel check the link is still there", () => {
    const close = src.slice(src.indexOf("function closeFind(): void {"), src.indexOf('if ("box" in back) return startEdit(back.box.block'));
    assert.match(close, /if \(text !== null\) \{\s*cellPlace = \{ from: m\.from, to: m\.to \};\s*if \(openCell\(/);
    assert.doesNotMatch(close, /cellPlace = \{ from: m\.from, to: m\.to \};\s*if \(text !== null && openCell/);
    assert.equal((src.match(/if \(!linkHeld\(b, t, safeLinkUrl\)\) return closeLink\(false\);/g) ?? []).length, 2, "Apply and Remove");
    assert.match(src, /!lockedAt\(t\.block\) && linkHeld\(b, t, safeLinkUrl\);/, "the panel goes when its link does");
  });
});

/** DOCS_WORDS as the source says them (a few, for the copy). */
function DOCS_WORDS_OF(src) {
  const block = src.slice(src.indexOf("export const DOCS_WORDS = {"), src.indexOf("} as const;", src.indexOf("export const DOCS_WORDS = {")));
  return Object.fromEntries([...block.matchAll(/^\s*(\w+): "([^"]*)",$/gm)].map((m) => [m[1], m[2]]));
}

describe("Track 5A · on the real engine through the edit session", { skip: engineSkip }, () => {
  test("Insert › Image: a paragraph of its own after the block, read back there at its size, one undo step; a slide takes one too", async () => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(reviewDoc(glue), e, new JR.OpJournal({ ...KEY, deliverableId: "image" }, memoryStorage()));
    assert.ok(session.view.inspection.capabilities.operations.includes("docx_insert_image"));
    const before = session.view.inspection.document.blocks.length;
    const png = new Uint8Array(tinyPng(1200, 600));
    const facts = O.imageFacts(png);
    const width = await D.docxTextWidthEmu(session.view.bytes);
    assert.ok(width > 0, "the file's text width");
    const size = O.imageFitEmu(facts, { width, height: O.DOC_IMAGE_MAX_HEIGHT_EMU });
    const r = await session.stage({ label: "Insert image", ops: O.insertImageOps(1, O.base64Of(png), size, { name: "chart.png" }) });
    assert.equal(r.ok, true, r.message);
    const blocks = session.view.inspection.document.blocks;
    assert.equal(blocks.length, before + 1);
    assert.deepEqual([blocks[2].kind, blocks[2].text], ["paragraph", ""], "its own paragraph, right after block 1");
    assert.equal(blocks[3].text, LINES[2], "the rest moved down by one");
    const pics = await D.docxPictures(session.view.bytes);
    assert.deepEqual([...pics.keys()], [2]);
    const [p] = pics.get(2);
    assert.deepEqual([p.cx, p.cy, p.mime, Buffer.from(p.bytes).equals(Buffer.from(png))], [size.width_emu, size.height_emu, "image/png", true]);
    // Given no size, the engine sizes it the same way: what the client stages is what it would have drawn.
    const plain = glue.apply_operations(glue.create_blank("docx"), J(O.insertImageOps(0, O.base64Of(png))));
    const [q] = (await D.docxPictures(new Uint8Array(plain))).get(1);
    assert.deepEqual([q.cx, q.cy], Object.values(O.imageFitEmu(facts, { width: await D.docxTextWidthEmu(new Uint8Array(plain)), height: O.DOC_IMAGE_MAX_HEIGHT_EMU })));
    // A file with no media reads back nothing, and a picture already drawn is not read again.
    assert.equal((await D.docxPictures(reviewDoc(glue))).size, 0);
    assert.equal((await D.docxPictures(session.view.bytes, () => true)).get(2)[0].bytes, null);
    assert.equal(session.state.staged, 1, "one undo step");
    await session.undo();
    assert.equal(session.view.inspection.document.blocks.length, before);
    assert.equal((await D.docxPictures(session.view.bytes)).size, 0, "undone whole");
    // A GIF and a JPEG header are taken; something else is refused by the engine as well as never staged here.
    const gif = await session.stage({ label: "Insert image", ops: O.insertImageOps(0, O.base64Of(new Uint8Array(gifHead(8, 8)))) });
    assert.equal(gif.ok, true, gif.message);
    const svg = await session.stage({ label: "Insert image", ops: [{ op: "docx_insert_image", after_block: 0, data_base64: Buffer.from("<svg/>").toString("base64") }] });
    assert.equal(svg.ok, false);
    // pptx_insert_image, typed and built here, is the engine's own.
    let deck = glue.create_blank("pptx");
    const slide = glue.inspect_document(deck).deck.slides[0];
    deck = glue.apply_operations(deck, J(O.insertSlideImageOps(0, slide.slide_id, O.base64Of(png), 914_400, 914_400)));
    assert.ok(glue.inspect_document(deck).deck.slides[0].shapes.some((s) => s.kind === "picture"));
  });

  test("Mi-3: the Link panel's stale guard, behaviourally: a link undone under an open Edit panel, or its words changed, lets it go and nothing is staged", async () => {
    const { glue, engine: e } = await engine();
    let b = glue.create_blank("docx");
    b = glue.apply_operations(b, J([{ op: "docx_replace_paragraph_text", block_index: 0, expect_text: "", new_text: "Read the Gulf report" }]));
    const { session } = await S.OfficeEditSession.open(Buffer.from(b), e, new JR.OpJournal({ ...KEY, deliverableId: "stale" }, memoryStorage()));
    const para = () => session.view.inspection.document.blocks[0];
    const text = para().text;
    const at = text.indexOf("Gulf");
    assert.equal((await session.stage({ label: "Link", ops: O.setLinkOps(0, text, at, at + 4, "https://pill.dev/gulf") })).ok, true);
    // The panel as ⌘K opens it on the link (Edit), its words checked as they are now.
    const hit = D.linkAt(D.paragraphLinks(para(), O.safeLinkUrl), at + 2, at + 2);
    const t = { block: 0, from: hit.from, to: hit.to, expect: para().text.slice(hit.from, hit.to), url: hit.url, edit: true };
    assert.equal(D.linkHeld(para(), t, O.safeLinkUrl), true);
    // What Apply and Remove do: write only where the panel's words and link still hold.
    const staged = session.state.staged;
    const press = async (ops) => (D.linkHeld(para(), t, O.safeLinkUrl) && ops.length ? (await session.stage({ label: "Edit link", ops })).ok : "closed");
    // The link undone (Undo pressed while the panel is open): the words are the same, the link is gone.
    await session.undo();
    assert.equal(para().text, text, "the words as they were");
    assert.equal(D.linkHeld(para(), t, O.safeLinkUrl), false, "the panel lets go");
    assert.equal(await press(O.editLinkOps(0, para().text, t.from, t.to, "mailto:ana@pill.dev")), "closed", "Apply writes nothing");
    assert.equal(await press(O.removeLinkOps(0, para().text, t.from, t.to)), "closed", "Remove writes nothing");
    // Blind to the link (the words alone, as before Mi-2), the engine refuses the edit outright: the noise Mi-2 removes.
    const blind = await session.stage({ label: "Edit link", ops: O.editLinkOps(0, para().text, t.from, t.to, "mailto:ana@pill.dev") });
    assert.equal(blind.ok, false);
    // Linked again: held again. Then its words changed under it: let go again.
    assert.equal((await session.stage({ label: "Link", ops: O.setLinkOps(0, para().text, at, at + 4, "https://pill.dev/gulf") })).ok, true);
    assert.equal(D.linkHeld(para(), t, O.safeLinkUrl), true);
    // Words typed before it (the engine never rewrites linked words in place): the link moves, the panel's words no longer read there.
    assert.equal((await session.stage({ label: "Edit text", ops: O.paragraphTextOps(0, para().text, `Now ${para().text}`) })).ok, true);
    assert.equal(D.linkHeld(para(), t, O.safeLinkUrl), false);
    assert.equal(await press(O.removeLinkOps(0, para().text, t.from, t.to)), "closed");
    assert.equal(session.state.staged, staged + 1, "the link again and the text edit; nothing from the panel");
  });
});

// ------------------------------------------------------------------------------------------------- Track 5A · Step 4

/** A JPEG's SOI, then an APP1 Exif segment whose IFD0 holds one Orientation entry (`le`: Intel byte order), then a frame. */
function exifJpeg(orientation, le = false) {
  const w16 = (v) => (le ? [v & 255, v >> 8] : [v >> 8, v & 255]);
  const w32 = (v) => (le ? [v & 255, (v >> 8) & 255, (v >> 16) & 255, v >>> 24] : [v >>> 24, (v >> 16) & 255, (v >> 8) & 255, v & 255]);
  const tiff = [...(le ? [0x49, 0x49] : [0x4d, 0x4d]), ...w16(42), ...w32(8), ...w16(1), ...w16(0x0112), ...w16(3), ...w32(1), ...w16(orientation), 0, 0, ...w32(0)];
  const body = [0x45, 0x78, 0x69, 0x66, 0, 0, ...tiff];
  return Buffer.from([0xff, 0xd8, 0xff, 0xe1, (body.length + 2) >> 8, (body.length + 2) & 255, ...body, ...jpegHead(640, 480).subarray(2)]);
}

/** A zip of one stored entry whose central directory says `csize` and `usize` (a liar, where they differ). */
function storedZip(name, data, csize = data.length, usize = data.length) {
  const n = Buffer.from(name);
  const head = Buffer.alloc(30);
  head.writeUInt32LE(0x04034b50, 0);
  head.writeUInt32LE(crc32(data), 14);
  head.writeUInt32LE(csize, 18);
  head.writeUInt32LE(usize, 22);
  head.writeUInt16LE(n.length, 26);
  const cd = Buffer.alloc(46);
  cd.writeUInt32LE(0x02014b50, 0);
  cd.writeUInt32LE(crc32(data), 16);
  cd.writeUInt32LE(csize, 20);
  cd.writeUInt32LE(usize, 24);
  cd.writeUInt16LE(n.length, 28);
  const local = Buffer.concat([head, n, data]);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(1, 8);
  end.writeUInt16LE(1, 10);
  end.writeUInt32LE(46 + n.length, 12);
  end.writeUInt32LE(local.length, 16);
  return new Uint8Array(Buffer.concat([local, cd, n, end]));
}

describe("Track 5A · Step 4 fixes with no page", () => {
  test("P2: a JPEG's EXIF Orientation read from IFD0 in either byte order; 1 where it says none, or for anything not a JPEG", () => {
    for (const o of [1, 3, 6, 8]) {
      assert.equal(O.jpegOrientation(new Uint8Array(exifJpeg(o))), o, `Motorola ${o}`);
      assert.equal(O.jpegOrientation(new Uint8Array(exifJpeg(o, true))), o, `Intel ${o}`);
    }
    assert.equal(O.jpegOrientation(new Uint8Array(jpegHead(640, 480))), 1, "no EXIF");
    assert.equal(O.jpegOrientation(new Uint8Array(exifJpeg(9))), 1, "out of range");
    assert.equal(O.jpegOrientation(new Uint8Array(tinyPng(4, 2))), 1, "a PNG");
    assert.equal(O.jpegOrientation(new Uint8Array(exifJpeg(6).subarray(0, 20))), 1, "cut short");
    // Its frame is read past the EXIF: the header's own (landscape) pixels, which the editor turns upright before insert.
    assert.deepEqual(O.imageFacts(new Uint8Array(exifJpeg(6))), { mime: "image/jpeg", width: 640, height: 480 });
  });

  test("Minor 6: a stored zip entry is read only at its own size, within the cap, as a deflated one is", async () => {
    const xml = Buffer.from("<w:styles/>");
    const ok = await D.zipTexts(storedZip("word/styles.xml", xml), ["word/styles.xml"]);
    assert.equal(ok.texts.get("word/styles.xml"), "<w:styles/>");
    const lying = await D.zipTexts(storedZip("word/styles.xml", xml, xml.length, xml.length + 5), ["word/styles.xml"]);
    assert.equal(lying.unreadable.has("word/styles.xml"), true, "csize ≠ usize");
    const big = await D.zipTexts(storedZip("word/styles.xml", xml), ["word/styles.xml"], 4);
    assert.equal(big.unreadable.has("word/styles.xml"), true, "past `most`");
  });
});

describe("Track 5A · Step 4 fixes, read as source", () => {
  const src = code("DocumentEditor.tsx");
  const parity = raw("docs-parity.css");
  const model = code("docModel.ts");

  test("P2: a photo with an EXIF Orientation turned upright before it is sized and encoded; the editor never turns one by its tag", () => {
    const ins = src.slice(src.indexOf("async function insertImage(file: File)"), src.indexOf("/** What a table tool stages"));
    assert.match(ins, /const orientation = facts\.mime === "image\/jpeg" \? jpegOrientation\(bytes\) : 1;\s*if \(orientation !== 1\) \{\s*const upright = await uprightJpeg\(file, IMAGE_MOST\.bytes, \{ width: facts\.width, height: facts\.height, orientation \}\);/);
    assert.ok(ins.indexOf("uprightJpeg(") < ins.indexOf("imageFitEmu(") && ins.indexOf("uprightJpeg(") < ins.indexOf("base64Of(bytes)"), "upright before sizing and base64");
    assert.match(model, /createImageBitmap\(photo, \{ imageOrientation: "from-image" \}\)/);
    assert.match(model, /convertToBlob\(\{ type: "image\/jpeg", quality: q \}\)/);
    assert.match(model, /if \(!out \|\| !out\.size \|\| out\.size > most\) return null;/, "still within 10 MiB");
    assert.match(parity, /\.dlv-office-doc \.dlv-doc-pic\{[^}]*image-orientation:none;/);
  });

  test("Minor 1: the person's file name is never written into the file (the engine's own Picture N)", () => {
    assert.doesNotMatch(src, /file\.name/);
    assert.match(src, /return insertImageOps\(at, data, size\);/);
  });

  test("Minor 2: view only, a safe link is a link to the keys (role, Tab stop, Enter or Space); an unsafe one never", () => {
    assert.match(src, /role=\{followTap\(\) && r\.link\?\.safe \? "link" : undefined\}/);
    assert.match(src, /tabindex=\{followTap\(\) && r\.link\?\.safe \? "0" : undefined\}/);
    assert.match(src, /if \(!followTap\(\) \|\| !r\.link\?\.safe \|\| \(e\.key !== "Enter" && e\.key !== " "\)\) return;\s*e\.preventDefault\(\);\s*followLink\(r\.link\.safe\);/);
    assert.equal((src.match(/window\.open\(/g) ?? []).length, 1, "still one place opens anything");
  });

  test("Minor 5: the default text width named as it is (A4 less inch margins)", () => {
    const ops = raw("officeOps.ts");
    assert.match(ops, /A4 less inch\s*\n\s*\* margins/);
    assert.doesNotMatch(ops, /Letter less inch/);
  });
});

describe("Track 5A · Step 4 addendum, read as source", () => {
  const src = code("DocumentEditor.tsx");
  test("Fix A: the strip's Insert image under a finger only (no menu bar there); under a mouse Insert › Image… is the menu bar's, so the strip fits unscrolled", () => {
    const tools = src.slice(src.indexOf("const editTools = () => ("), src.indexOf("const ruler = () => ("));
    assert.match(tools, /<Show when=\{coarse\(\)\}>\s*<button type="button" class="dlv-tool is-icon dlv-docs-imagetool"/);
    assert.equal((tools.match(/dlv-docs-imagetool/g) ?? []).length, 1, "one, never a second under a mouse");
    const insert = src.slice(src.indexOf("const insertItems = () => ("), src.indexOf("const formatItems = () => ("));
    assert.match(insert, /<MenuItem class="mi dlv-docs-image-item" disabled=\{imageOff\(\)\} onSelect=\{pickImage\}>/, "Image… in Insert (the menu bar, and a narrow surface's Menus)");
  });
});
