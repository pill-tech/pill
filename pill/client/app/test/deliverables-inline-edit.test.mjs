// `[Deliverables Inline Editing]` (waves/active #26809), with no page: a CSV/TSV written back per RFC 4180 with its own
// delimiter, line ends and byte-order mark, untouched records byte for byte; the grid's edits (cells, header names, rows
// added and taken out, a column added) each one undo step, on the file's own row whatever the sort and filter show; a
// file read only in part never edited; a text's line ends, byte-order mark and undo kept; and the adapters wired to the
// surface's save (held revisions, flushed before Send updates to thread and before closing, a conflict never
// overwritten). The `.tsx` adapters themselves are read as source for what must be in them.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const [T, G, X, R] = await loadMany(["deliverables/adapters/tabular", "deliverables/adapters/gridEdit", "deliverables/adapters/textEdit", "deliverables/adapters/routing"]);
/** What `hubBridge` reaches past the deliverables layer, stood in for (as `deliverables-step4c.test.mjs` does). */
const STUBS = {
  "../sync": "const read = () => Promise.reject(new Error('no line')); const send = () => ({ answer: Promise.reject(new Error('no line')) }); const status = () => null; const the = () => null; const mayCrossRelay = () => false; const lineTakesBytes = () => false; const link = () => null;",
  "../attach/transfer": "const uploadFile = () => Promise.reject(new Error('no upload'));",
  "../files/threadFile": "const readKept = () => Promise.reject(new Error('no read')); const readWholeBlob = () => Promise.reject(new Error('no read'));",
  "../md/imageRef": "const SVG_MOST = 2 * 1024 * 1024;",
};
const [E, B] = await loadMany(["deliverables/adapters/editSave", "deliverables/hubBridge"], STUBS);

const HERE = dirname(fileURLToPath(import.meta.url));
const ADAPTERS = resolve(HERE, "../src/deliverables/adapters");
/** Source with comments taken out, so a rule is checked against code, not against the words explaining it. */
const code = (name) =>
  readFileSync(resolve(ADAPTERS, name), "utf8")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

const enc = (s) => new TextEncoder().encode(s);
const dec = (b) => new TextDecoder("utf-8", { ignoreBOM: true }).decode(b);
/** A CSV/TSV read as the grid reads it, and its editor. */
const open = (text, ext = "csv", bytes = enc(text)) => {
  const d = T.readData(bytes, ext, `orders.${ext}`, "", { keepSource: true });
  assert.ok(d?.source, "kept to write back");
  return { d, ed: new G.GridEdit(d.source, d.table.head ?? [], d.table.rows, d.table.columns.length) };
};

// ------------------------------------------------------------------------------------------------ RFC 4180

test("a field is quoted only when it holds the delimiter, a quote or a line end; its quotes doubled", () => {
  assert.equal(T.quoteField("Gulf"), "Gulf");
  assert.equal(T.quoteField("a,b"), '"a,b"');
  assert.equal(T.quoteField('say "hi"'), '"say ""hi"""');
  assert.equal(T.quoteField("two\nlines"), '"two\nlines"');
  assert.equal(T.quoteField("cr\rhere"), '"cr\rhere"');
  assert.equal(T.quoteField("a\tb", "\t"), '"a\tb"');
  assert.equal(T.quoteField("a,b", "\t"), "a,b", "a comma is plain in a TSV");
  assert.equal(T.quoteField("a;b", ";"), '"a;b"');
  assert.equal(T.quoteField(""), "");
});

test("serializeDelimited round-trips through parseDelimited: quotes, delimiters, line ends inside cells, short rows", () => {
  const records = [["id", "note", "qty"], ["1", 'He said "go", then left', "3"], ["2", "line one\r\nline two", ""], ["3"], ["", "", ""]];
  for (const d of [",", "\t", ";", "|"]) {
    for (const eol of ["\n", "\r\n"]) {
      const text = T.serializeDelimited(records, d, eol, true);
      assert.ok(text.endsWith(eol));
      const back = T.parseDelimited(text, d);
      assert.deepEqual(back.rows, records, `delimiter ${JSON.stringify(d)} eol ${JSON.stringify(eol)}`);
      assert.equal(back.cut, false);
    }
  }
  assert.equal(T.serializeDelimited([["a", "b"]], ",", "\n", false), "a,b");
  assert.equal(T.serializeDelimited([], ",", "\n", true), "");
  assert.equal(T.recordText(["a", undefined, "c"], ","), "a,,c", "a missing cell is empty");
});

test("a cell cut at CELL_MOST or a row cut at COLUMNS_MOST is said (clipped), and such a file never edits", () => {
  const long = "x".repeat(T.CELL_MOST + 5);
  const p = T.parseDelimited(`a,b\n1,${long}\n`);
  assert.equal(p.cut, true);
  const d = T.readData(enc(`a,b\n1,${long}\n`), "csv", "t.csv", "", { keepSource: true });
  assert.equal(d.table.clipped, true);
  assert.equal(d.table.truncated, false, "clipped is not the first rows only");
  const wide = Array.from({ length: T.COLUMNS_MOST + 3 }, (_, i) => `c${i}`).join(",");
  assert.equal(T.readData(enc(`${wide}\n`), "csv", "w.csv", "", { keepSource: true }).table.clipped, true);
  assert.equal(T.readData(enc("a,b\n1,2\n"), "csv", "ok.csv", "", { keepSource: true }).table.clipped, false);
});

test("each record's place in the text is kept (spans), the header's first, its line end not counted", () => {
  const spans = [];
  const text = 'a,b\r\n"x,1",2\n3,4';
  T.parseDelimited(text, ",", T.ROWS_MOST, T.CELLS_MOST, spans);
  assert.deepEqual(spans, [0, 3, 5, 12, 13, 16]);
  assert.deepEqual([0, 1, 2].map((i) => text.slice(spans[2 * i], spans[2 * i + 1])), ["a,b", '"x,1",2', "3,4"]);
});

test("the source is kept only for UTF-8 CSV/TSV asked for it; JSON, UTF-16 and invalid bytes never", () => {
  assert.equal(T.readData(enc("a,b\n1,2\n"), "csv", "a.csv").source, undefined, "not asked");
  assert.equal(T.readData(enc('[{"a":1}]'), "json", "a.json", "", { keepSource: true }).source, undefined);
  const utf16 = new Uint8Array([0xff, 0xfe, 0x61, 0x00, 0x2c, 0x00, 0x62, 0x00, 0x0a, 0x00]);
  assert.equal(T.readData(utf16, "csv", "u.csv", "", { keepSource: true }).source, undefined);
  const bad = new Uint8Array([0x61, 0x2c, 0x62, 0x0a, 0xc3, 0x28, 0x0a]);
  assert.equal(T.readData(bad, "csv", "bad.csv", "", { keepSource: true }).source, undefined, "invalid UTF-8 stays as it is");
  assert.equal(X.isUtf8(bad), false);
  assert.equal(X.isUtf8(enc("héllo")), true);
  const bom = new Uint8Array([0xef, 0xbb, 0xbf, ...enc("a,b\n1,2\n")]);
  const withBom = T.readData(bom, "csv", "b.csv", "", { keepSource: true });
  assert.equal(withBom.source.bom, true);
  assert.deepEqual(withBom.table.columns, ["a", "b"], "the mark is never part of the first header");
});

// ------------------------------------------------------------------------------------------------ the grid's edits

test("untouched, the file writes back byte for byte: quoting, spacing, CRLF, a BOM, no last line end, ragged rows", () => {
  const cases = [
    'Region,Orders,Note\r\n"Gulf",120,"Big, round"\r\nLevant, 80 ,\r\n',
    "a\tb\tc\n1\t2\t3\n4\t5\n",
    "a;b\n1;2",
    'x,y\n"multi\nline",2\n\n3,4\n',
  ];
  for (const text of cases) {
    const { ed } = open(text, text.includes("\t") ? "tsv" : "csv");
    assert.equal(ed.text(), text, JSON.stringify(text));
    assert.equal(ed.dirty, false);
  }
  const bytes = new Uint8Array([0xef, 0xbb, 0xbf, ...enc("a,b\r\n1,2\r\n")]);
  const { ed } = open("", "csv", bytes);
  assert.deepEqual([...ed.bytes()], [...bytes], "the byte-order mark kept");
});

test("an edited cell rewrites its record alone, quoted per RFC 4180, with the file's delimiter and line end", () => {
  const text = 'Region,Orders,Note\r\n"Gulf",120,"Big, round"\r\nLevant, 80 ,\r\n';
  const { ed } = open(text);
  assert.equal(ed.setCell(1, 2, 'Short "run", maybe'), true);
  assert.equal(ed.text(), 'Region,Orders,Note\r\n"Gulf",120,"Big, round"\r\nLevant, 80 ,"Short ""run"", maybe"\r\n');
  assert.equal(ed.setCell(1, 2, 'Short "run", maybe'), false, "the same value is no edit");
  assert.equal(ed.dirty, true);
  assert.equal(ed.pending, 1);
  // A TSV keeps tabs, and a value with a line end in it is quoted.
  const tsv = open("a\tb\n1\t2\n", "tsv").ed;
  tsv.setCell(0, 1, "two\nlines");
  assert.equal(tsv.text(), 'a\tb\n1\t"two\nlines"\n');
  assert.deepEqual(T.parseDelimited(tsv.text(), "\t").rows, [["a", "b"], ["1", "two\nlines"]]);
  // A semicolon CSV (as European spreadsheets save one) keeps its semicolons.
  const semi = open("a;b\n1;2\n").ed;
  semi.setCell(0, 0, "x;y");
  assert.equal(semi.text(), 'a;b\n"x;y";2\n');
});

test("a short row gains the empty cells up to the one written, never holes", () => {
  const { ed } = open("a,b,c,d\n1\n");
  ed.setCell(0, 2, "z");
  assert.deepEqual(ed.rows[0], ["1", "", "z"]);
  assert.equal(ed.text(), "a,b,c,d\n1,,z\n");
});

test("rows added and taken out, a header renamed, a column added: each one undo step, and the text follows", () => {
  const text = "Region,Orders\nGulf,120\nLevant,80\n";
  const { ed } = open(text);
  const at = ed.insertRow(1);
  assert.equal(at, 1);
  ed.setCell(1, 0, "Maghreb");
  ed.setCell(1, 1, "45");
  assert.equal(ed.text(), "Region,Orders\nGulf,120\nMaghreb,45\nLevant,80\n");
  ed.deleteRow(0);
  assert.equal(ed.text(), "Region,Orders\nMaghreb,45\nLevant,80\n");
  ed.renameColumn(1, "Orders (Q4)");
  assert.equal(ed.text(), "Region,Orders (Q4)\nMaghreb,45\nLevant,80\n");
  assert.deepEqual(ed.columns(), ["Region", "Orders (Q4)"]);
  const col = ed.addColumn();
  assert.equal(col, 2);
  assert.deepEqual(ed.columns(), ["Region", "Orders (Q4)", "Column 3"]);
  // Records that were full width widen with the new column; untouched ones keep their own text.
  assert.equal(ed.text(), "Region,Orders (Q4),Column 3\nMaghreb,45,\nLevant,80,\n");
  ed.setCell(1, 2, "late");
  assert.equal(ed.text(), "Region,Orders (Q4),Column 3\nMaghreb,45,\nLevant,80,late\n");
  assert.equal(ed.pending, 7);
  // Undone all the way: the file as it was read, and clean.
  while (ed.canUndo) ed.undo();
  assert.equal(ed.text(), text);
  assert.equal(ed.dirty, false);
  // Redone all the way: the same file as before.
  while (ed.canRedo) ed.redo();
  assert.equal(ed.text(), "Region,Orders (Q4),Column 3\nMaghreb,45,\nLevant,80,late\n");
  // A new edit drops what was undone.
  ed.undo();
  assert.equal(ed.canRedo, true);
  ed.setCell(0, 0, "Maghrib");
  assert.equal(ed.canRedo, false);
});

test("a column's name is never taken twice; an empty header is written empty, drawn as Column N", () => {
  const { ed } = open("a,,Column 3\n1,2,3\n");
  assert.deepEqual(ed.columns(), ["a", "Column 2", "Column 3"]);
  ed.addColumn();
  assert.deepEqual(ed.columns(), ["a", "Column 2", "Column 3", "Column 4"]);
  assert.equal(ed.text(), "a,,Column 3,Column 4\n1,2,3,\n");
  ed.renameColumn(0, "");
  assert.equal(ed.text(), ",,Column 3,Column 4\n1,2,3,\n");
});

test("saved: clean at the step saved, dirty again on the next edit or an undo past it; revert stops at the save", () => {
  const { ed } = open("a\n1\n2\n");
  ed.setCell(0, 0, "x");
  const mark = ed.mark;
  ed.setCell(1, 0, "y");
  ed.markSaved(mark);
  assert.equal(ed.dirty, true, "an edit after the snapshot still waits");
  assert.equal(ed.pending, 1);
  ed.undo();
  assert.equal(ed.dirty, false, "back at the step saved");
  ed.undo();
  assert.equal(ed.dirty, true, "past it");
  ed.redo();
  ed.setCell(1, 0, "z");
  ed.revert();
  assert.equal(ed.dirty, false);
  assert.equal(ed.text(), "a\nx\n2\n", "the saved edit stays; the later one is dropped");
});

test("edits land on the file's own row whatever the sort and filter show (viewOrder maps view to file)", () => {
  const { ed } = open("name,qty\nzeta,1\nalpha,3\nmid,2\n");
  // Sorted by name, the file's row 1 (alpha) shows first; filtered to "ta", only its row 0 (zeta) shows.
  const order = T.viewOrder(ed.rows, "", { col: 0, dir: "asc" });
  assert.deepEqual(order, [1, 2, 0]);
  const filtered = T.viewOrder(ed.rows, "ta", null);
  assert.deepEqual(filtered, [0]);
  // The first row shown when sorted is the file's row 1: the edit goes there.
  ed.setCell(order[0], 1, "30");
  assert.equal(ed.text(), "name,qty\nzeta,1\nalpha,30\nmid,2\n");
  ed.setCell(filtered[0], 1, "10");
  assert.equal(ed.text(), "name,qty\nzeta,10\nalpha,30\nmid,2\n");
});

test("a file of a header alone, or empty, takes rows and writes them with a line end", () => {
  const head = open("a,b\n").ed;
  head.insertRow(0);
  head.setCell(0, 0, "1");
  assert.equal(head.text(), "a,b\n1,\n");
});

// ------------------------------------------------------------------------------------------------ text

test("a text's layout: its BOM, its first line end, its last line end; written back as it was", () => {
  assert.deepEqual(X.textLayoutOf("a\r\nb\r\n"), { bom: false, eol: "\r\n", trailing: true });
  assert.deepEqual(X.textLayoutOf("\ufeffa\nb"), { bom: true, eol: "\n", trailing: false });
  assert.deepEqual(X.textLayoutOf("a\rb\r"), { bom: false, eol: "\r", trailing: true });
  assert.deepEqual(X.textLayoutOf("one line"), { bom: false, eol: "\n", trailing: false });
  const crlf = "# Plan\r\n\r\n- one\r\n- two\r\n";
  const lf = X.lfOnly(crlf);
  assert.equal(lf, "# Plan\n\n- one\n- two\n");
  assert.equal(X.withLayout(lf, { bom: false, eol: "\r\n" }), crlf);
  assert.equal(X.withLayout("a\nb", { bom: true, eol: "\n" }), "\ufeffa\nb");
  assert.equal(dec(X.utf8Bytes(X.withLayout("é\n", { bom: true, eol: "\r\n" }))), "\ufeffé\r\n");
});

test("TextHistory: typing at one place merges into one step; undo and redo give the text and the choice back", () => {
  const h = new X.TextHistory();
  let t = "const a = 1;";
  const type = (next, sel, now) => {
    h.record(t, next, [t.length, t.length], sel, now);
    t = next;
  };
  type("const a = 12;", [11, 11], 0);
  type("const a = 123;", [12, 12], 100);
  type("const a = 1234;", [13, 13], 200);
  assert.equal(h.canUndo, true);
  let r = h.undo(t);
  assert.equal(r.text, "const a = 1;", "three keys, one step");
  t = r.text;
  assert.equal(h.undo(t), null);
  r = h.redo(t);
  assert.equal(r.text, "const a = 1234;");
  t = r.text;
  // Past the typing pause: a new step.
  h.record(t, `${t}\n`, [15, 15], [16, 16], 5000);
  t = `${t}\n`;
  h.record(t, `${t}x`, [16, 16], [17, 17], 5100);
  assert.equal(h.undo(`${t}x`).text, t, "a new line starts a step of its own");
  const c = X.changeOf("hello world", "hello brave world");
  assert.deepEqual(c, { at: 6, removed: "", inserted: "brave " });
  // Kept as changes, never whole copies.
  const big = "x".repeat(1 << 20);
  const hb = new X.TextHistory();
  for (let i = 0; i < 50; i++) hb.record(big, `${big}${i}`, [0, 0], [0, 0], i * 2000);
  assert.ok(JSON.stringify(hb).length < 20_000, "50 steps on a 1 MiB text stay small");
});

test("Tab indents the lines chosen (two spaces), Shift+Tab takes one indent off; at a caret it types the indent", () => {
  assert.deepEqual(X.indentText("ab", 1, 1, false), { text: "a  b", start: 3, end: 3 });
  const two = "one\ntwo\nthree";
  const r = X.indentText(two, 0, 7, false);
  assert.equal(r.text, "  one\n  two\nthree");
  const back = X.indentText(r.text, r.start, r.end, true);
  assert.equal(back.text, two);
  assert.equal(X.indentText("\tx", 1, 1, true).text, "x", "a tab is one indent");
  assert.equal(X.indentText("   x", 3, 3, true).text, " x", "at most one indent");
});

// ------------------------------------------------------------------------------------------------ the adapters

test("capabilities: CSV/TSV, Markdown and code edit; JSON, diffs, HTML and the rest only view", () => {
  for (const ext of ["csv", "tsv"]) assert.equal(R.capabilitiesFor("data", "", ext).edit, true, ext);
  for (const ext of ["json", "jsonl", "sarif", "parquet"]) assert.equal(R.capabilitiesFor("data", "", ext).edit, false, ext);
  assert.equal(R.capabilitiesFor("data", "application/json", "").edit, false);
  assert.equal(R.capabilitiesFor("markdown", "", "md").edit, true);
  for (const ext of ["ts", "txt", "yaml", "rs", "py"]) assert.equal(R.capabilitiesFor("code", "", ext).edit, true, ext);
  for (const k of ["pdf", "image", "audio", "video", "model3d", "diff", "html"]) assert.equal(R.capabilitiesFor(k, "", "x").edit, false, k);
});

test("the grid edits only a whole UTF-8 CSV/TSV the surface can save, never a card's glimpse or Compare", () => {
  const g = code("DataGridAdapter.tsx");
  assert.match(g, /if \(!ed && r\.source && !r\.table\.truncated && !r\.table\.clipped\) ed = new GridEdit\(/);
  assert.match(g, /const placeEdits = \(\) => !props\.readOnly && !!host\?\.saveSink && props\.placement !== "inline" && props\.placement !== "compare";/);
  assert.match(g, /"File truncated"/);
  assert.match(g, /const canEdit = \(\) => canEditHere\(\) && !edit\.conflict\(\);/);
  // A field being typed in never turns read only because a save was refused: every key after it would be dropped (the
  // text editor here, the cell bar's open draft below).
  assert.match(code("CodeAndDocsAdapter.tsx"), /readOnly=\{!props\.e\.editable\(\)\}/);
  // Icons, not word pills, for the data tools; Undo, Redo and Save in the bar's tools.
  assert.match(g, /<Tool icon="i-copy" label="Copy cell"/);
  for (const [icon, label] of [["i-row-add", "Add row"], ["i-row-del", "Delete row"], ["i-col-add", "Add column"], ["i-col-name", "Rename column"]]) {
    assert.match(g, new RegExp(`<Tool icon="${icon}" label="${label}"`));
    assert.match(readFileSync(resolve(HERE, "../src/design/sprite.svg"), "utf8"), new RegExp(`<symbol id="${icon}" viewBox="0 0 24 24">`), `${icon} is a sprite symbol`);
  }
  assert.match(g, /<ChromeTools label="Edit">\s*<SaveTools/);
  // The cell bar shows in every file, read-only unless the cell may be typed into.
  assert.match(g, /class="dla-cellbar-in"[\s\S]*?placeholder=\{focus\(\) \? "" : "Select a cell"\}[\s\S]*?readonly=\{\(!canEdit\(\) && !editing\(\)\) \|\| !focus\(\) \|\| !!editing\(\)\?\.head\}/);
  // A cell's own field and a column name's are textareas: a value's line ends are kept (an <input> drops them).
  assert.doesNotMatch(g, /<input[^>]*class="dla-grid-in"/);
  assert.equal((g.match(/<textarea\s+ref=\{\(el\) => \((cellInput|headInput) = el\)\}\s+class="dla-grid-in"\s+rows=\{1\}/g) ?? []).length, 2);
});

test("both editors save through the surface's sink as Office does: held revisions on the head they were made on", () => {
  const s = code("editSave.ts");
  assert.match(s, /expectHead: base,/);
  assert.match(s, /host\?\.guardClose\?\.\(/);
  assert.match(s, /host\?\.flushEdits\?\.\(/);
  assert.match(s, /isSaveConflict\(e\)/);
  assert.match(s, /report\("conflict"/);
  // Instant auto-save: the contract's one delay (700ms) for every editable file, re-exported here.
  assert.match(s, /import \{ AUTOSAVE_MS, keptWords \} from "\.\.\/adapterContract";/);
  assert.match(s, /export \{ AUTOSAVE_MS \};/);
  assert.match(readFileSync(resolve(HERE, "../src/deliverables/adapterContract.ts"), "utf8"), /export const AUTOSAVE_MS = 700;/);
  // The next mount takes a save's state by the save's revision id, or before its answer only a revision holding the
  // very bytes saved (its sha256), never one of the same size; and only a mount that edits takes it.
  assert.match(s, /h\.version !== null \? h\.version === revision\.id : revision\.id !== h\.base && !!revision\.sha256 && revision\.sha256 === h\.sha256/);
  assert.match(s, /if \(!revision \|\| !edits\) return null;/);
  assert.doesNotMatch(s, /byte_size/);
  assert.doesNotMatch(s, /__pillEditTrace/);
  // An editor's save word is its own: a viewer's "saved" said mid-save would let the surface open another revision
  // over the edits (the surface holds a newer revision only while the word is unsaved, saving or conflict).
  assert.match(s, /if \(inConflict \|\| running \|\| o\.dirty\(\)\) return;\s*report\(ro \? "readonly" : "saved"\);/);
  assert.doesNotMatch(code("DataGridAdapter.tsx"), /useViewerSaveState\(/);
  const cd = code("CodeAndDocsAdapter.tsx");
  for (const view of ["CodeView", "MarkdownView"]) {
    const body = cd.slice(cd.indexOf(`function ${view}(`), cd.indexOf(`function ${view}(`) + 400);
    assert.doesNotMatch(body, /useViewerSaveState\(/, view);
  }
  const c = code("CodeAndDocsAdapter.tsx");
  assert.match(c, /const e = useTextEdit\(props, t, next\?\.resume \?\? null\);[\s\S]*?<EditTools e=\{e\} label="Edit" viewWord="View"/);
  assert.match(c, /<EditTools e=\{e\} label="Edit" viewWord=\{large\(\) \? "View" : "Preview"\}/);
  assert.match(c, /t\.text\(\) !== null && !!t\.form\(\)\?\.utf8 && !props\.readOnly && !!host\?\.saveSink && props\.placement !== "inline" && props\.placement !== "compare"/);
  // No editor library: a textarea.
  const pkg = JSON.parse(readFileSync(resolve(HERE, "../package.json"), "utf8"));
  for (const dep of ["codemirror", "@codemirror/view", "monaco-editor"]) assert.equal(pkg.dependencies?.[dep], undefined, dep);
  assert.match(code("TextEditor.tsx"), /<textarea/);
});

// ------------------------------------------------------------------------------------------------ residuals (#28914)

/**
 * A clock of the test's own in place of the page's `setTimeout`/`clearTimeout`: the timers set, how many wait, and
 * time moved on by hand. Restored after.
 */
function fakeClock() {
  const real = { set: globalThis.setTimeout, clear: globalThis.clearTimeout };
  const timers = new Map();
  let id = 0;
  let now = 0;
  globalThis.setTimeout = (fn, ms = 0) => {
    const k = ++id;
    timers.set(k, { fn, at: now + ms });
    return k;
  };
  globalThis.clearTimeout = (k) => void timers.delete(k);
  return {
    pending: () => timers.size,
    advance(ms) {
      now += ms;
      for (const [k, t] of [...timers].sort((a, b) => a[1].at - b[1].at)) {
        if (t.at > now || !timers.has(k)) continue;
        timers.delete(k);
        t.fn();
      }
    },
    restore() {
      globalThis.setTimeout = real.set;
      globalThis.clearTimeout = real.clear;
    },
  };
}

/** Each case with the clock above, every hand let go after (so none is left to the next). */
const withClock = (fn) => {
  const clock = fakeClock();
  try {
    fn(clock);
  } finally {
    clock.advance(10 * 60_000);
    clock.restore();
  }
};

const SHA = "ab".repeat(32);
const OTHER = "cd".repeat(32);

test("R2-2: takeNext gives a save's bytes only to an editing mount of its own revision: by sha256 before the answer", () => {
  withClock(() => {
    const bytes = enc("a,b\n1,2\n");
    let adopted = 0;
    E.handOff("dlv_sha", "rev_1", bytes, SHA, () => ({ n: ++adopted }));
    assert.equal(E.takeNext("dlv_sha", { id: "rev_2", sha256: OTHER }, true), null, "another revision's bytes: someone else's work");
    assert.equal(E.takeNext("dlv_sha", { id: "rev_2", sha256: null }, true), null, "a revision whose sha256 isn't known");
    assert.equal(E.takeNext("dlv_sha", { id: "rev_2" }, true), null);
    assert.equal(E.takeNext("dlv_sha", { id: "rev_1", sha256: SHA }, true), null, "never the revision the edits were made on");
    assert.equal(E.takeNext("dlv_sha", { id: "rev_2", sha256: SHA }, false), null, "a mount that doesn't edit takes nothing");
    assert.equal(E.takeNext("dlv_sha", null, true), null);
    assert.equal(E.takeNext("dlv_other", { id: "rev_2", sha256: SHA }, true), null, "another file's mount");
    assert.equal(adopted, 0, "nothing claimed yet");
    const got = E.takeNext("dlv_sha", { id: "rev_2", sha256: SHA }, true);
    assert.equal(got?.bytes, bytes, "the very bytes saved, never read again");
    assert.deepEqual(got.resume, { n: 1 });
    // The same mount's body run again (a loading boundary) opens where the first did.
    assert.deepEqual(E.takeNext("dlv_sha", { id: "rev_2", sha256: SHA }, true)?.resume, { n: 2 });
  });
});

test("R2-2: once the save's answer came, its revision is known by its id alone", () => {
  withClock(() => {
    const bytes = enc("x");
    const h = E.handOff("dlv_ver", "rev_1", bytes, SHA, () => "state");
    h.landed("rev_5");
    assert.equal(E.takeNext("dlv_ver", { id: "rev_4", sha256: SHA }, true), null, "the same bytes under another id: not the save's");
    assert.equal(E.takeNext("dlv_ver", { id: "rev_5", sha256: SHA }, false), null);
    assert.equal(E.takeNext("dlv_ver", { id: "rev_5", sha256: null }, true)?.resume, "state");
  });
});

test("R2-2: a save refused hands nothing over, unless a mount took it already; an older save's refusal leaves a newer", () => {
  withClock((clock) => {
    const bytes = enc("x");
    const at = { id: "rev_2", sha256: SHA };
    E.handOff("dlv_drop", "rev_1", bytes, SHA, () => null).drop();
    assert.equal(E.takeNext("dlv_drop", at, true), null, "refused before any mount took it: gone");
    assert.equal(clock.pending(), 0, "its timer with it");
    const taken = E.handOff("dlv_drop", "rev_1", bytes, SHA, () => null);
    assert.ok(E.takeNext("dlv_drop", at, true));
    taken.drop();
    assert.ok(E.takeNext("dlv_drop", at, true), "taken: it holds exactly these bytes, and stands");
    const older = E.handOff("dlv_drop2", "rev_1", bytes, OTHER, () => null);
    E.handOff("dlv_drop2", "rev_1", bytes, SHA, () => "newer");
    older.drop();
    assert.equal(E.takeNext("dlv_drop2", at, true)?.resume, "newer");
  });
});

test("R2-1: one drop timer per file; a hand replaced is let go at once, never held by its timer for 60 s", () => {
  withClock((clock) => {
    // Ten saves of a large file within the minute: one hand and one timer, not ten (each holding its bytes).
    const big = new Uint8Array(1024);
    for (let i = 0; i < 10; i++) E.handOff("dlv_t", `rev_${i}`, big, SHA, () => i);
    assert.equal(clock.pending(), 1, "each replaced hand's timer cleared");
    E.handOff("dlv_t2", "rev_1", big, SHA, () => null);
    assert.equal(clock.pending(), 2, "one a file");
    // Unclaimed: let go after a minute.
    clock.advance(59_999);
    assert.ok(E.takeNext("dlv_t2", { id: "rev_2", sha256: SHA }, true), "kept within the minute");
    E.handOff("dlv_t", "rev_1", big, SHA, () => null);
    clock.advance(60_000);
    assert.equal(E.takeNext("dlv_t", { id: "rev_2", sha256: SHA }, true), null, "unclaimed for a minute: let go");
    // Claimed: kept 5 s more for the same mount's body run again (the claim moved its one timer), then let go.
    E.handOff("dlv_t3", "rev_1", big, SHA, () => null);
    clock.advance(30_000);
    assert.ok(E.takeNext("dlv_t3", { id: "rev_2", sha256: SHA }, true));
    clock.advance(4_999);
    assert.ok(E.takeNext("dlv_t3", { id: "rev_2", sha256: SHA }, true));
    clock.advance(1);
    assert.equal(E.takeNext("dlv_t3", { id: "rev_2", sha256: SHA }, true), null, "let go 5 s after it was claimed");
    clock.advance(5_000);
    assert.equal(clock.pending(), 0, "no timer left behind");
  });
  const s = code("editSave.ts");
  assert.doesNotMatch(s, /const dropLater = \([^)]*hand/, "the timer never closes over a hand");
});

test("R2-3: a save is hashed once: the editor's sha256 goes through the sink to the commit", async () => {
  const commits = [];
  const sink = B.deliverableSaveSink("dlv_1", {
    upload: async () => ({ id: "att_1" }),
    commit: async (args) => {
      commits.push(args);
      return { deliverable: { revision: `rev_${commits.length + 1}` } };
    },
  });
  const blob = new Blob([enc("a,b\n1,2\n")], { type: "text/csv" });
  const info = { name: "a.csv", mediaType: "text/csv", expectHead: "rev_1", expectSha256: null };
  // A stand-in hash, so a second read of the bytes would show (it would give their real one).
  // The sink says the bytes it stored too: the surface takes that revision in place as this mount's own (#43660).
  assert.deepEqual(await sink.save(blob, { ...info, sha256: SHA }), { version: "rev_2", sha256: SHA });
  assert.equal(commits[0].sha256, SHA, "the caller's hash, the bytes not read again");
  await sink.save(blob, info);
  assert.equal(commits[1].sha256, await B.sha256Hex(blob), "with none given, the sink hashes them itself");
  assert.match(code("editSave.ts"), /expectSha256: baseSha,\s*sha256,\s*\}\);/);
});

test("Minor 4 / R2-4: a text or a cell that mixes line ends keeps each one an edit did not touch", () => {
  const raw = "a\r\nb\nc\rd\r\n";
  assert.equal(X.keepLineEnds(raw, X.lfOnly(raw), "\r\n"), raw, "nothing edited: as it was, byte for byte");
  assert.equal(X.keepLineEnds(raw, "a\nB\nc\nd\n", "\r\n"), "a\r\nB\nc\rd\r\n", "one letter: every line end kept");
  assert.equal(X.keepLineEnds(raw, "a\nb\nx\ny\nc\nd\n", "\r\n"), "a\r\nb\nx\r\ny\r\nc\rd\r\n", "lines typed take the first one");
  assert.equal(X.keepLineEnds("a\r\nb\nc", "a\nc", "\r\n"), "a\r\nc", "a line taken out with its own end");
  assert.equal(X.keepLineEnds("x\r\ny\r\n", "x\nY\nz\n", "\r\n"), X.withLayout("x\nY\nz\n", { bom: false, eol: "\r\n" }), "one kind of line end: as before");
  assert.equal(X.keepLineEnds("a\nb", "a\nc", "\n"), "a\nc");
  assert.equal(X.keepLineEnds("a\r\r\nb", "a\n\nB", "\r"), "a\r\r\nB", "a lone CR then a CRLF, read alike from either end");
  // A grid cell that mixes CRLF and LF, opened and left, is no edit (its draft is LF): the grid keeps the value.
  const cell = "Gate 3\r\nDock B\nCall ahead";
  assert.equal(X.keepLineEnds(cell, X.lfOnly(cell), X.textLayoutOf(cell).eol), cell);
  assert.equal(X.keepLineEnds(cell, "Gate 3\nDock B east\nCall ahead", "\r\n"), "Gate 3\r\nDock B east\nCall ahead");
  const g = code("DataGridAdapter.tsx");
  assert.match(g, /const text = keepLineEnds\(was, draftText, textLayoutOf\(was\)\.eol\);/);
  assert.match(g, /draftText = typed \?\? lfOnly\(heldAt\(d\)\);/);
  const c = code("CodeAndDocsAdapter.tsx");
  assert.match(c, /const raw = keepLineEnds\(savedRaw \?\? "", text, layout\.eol\);/);
});

test("M-1: a file whose last CRLF an edit took out keeps its LFs on the next save", () => {
  const first = X.keepLineEnds("a\r\nb\nc\nd\n", "b\nc\nd\n", "\r\n");
  assert.equal(first, "b\nc\nd\n", "the first line taken out with its CRLF; the LFs as they were");
  assert.equal(X.keepLineEnds(first, "B\nc\nd\n", "\r\n"), "B\nc\nd\n", "the next edit rewrites no untouched LF as CRLF");
  assert.equal(X.keepLineEnds(first, "b\nc\nx\nd\n", "\r\n"), "b\nc\nx\r\nd\n", "a line typed still takes the file's first line end");
  assert.equal(X.keepLineEnds("", "x\ny", "\r\n"), "x\r\ny", "an empty file: what is typed takes the line end");
  assert.equal(X.keepLineEnds("a\nb", "a\nc", "\n"), "a\nc", "an LF file: as before");
});

test("M-2: a lone CR never fuses with an LF next to an edit into one CRLF; the save reads back as typed", () => {
  for (const [raw, lf] of [
    ["a\rX\nb", "a\n\nb"], // X taken out: the CR and the LF would meet
    ["x\ny\rz", "x\ny\n\nz"], // an LF typed right after the CR
    ["p\r\nq\rr\ns", "p\nq\n\ns"], // mixed, r taken out between a lone CR and an LF
  ]) {
    for (const eol of [X.textLayoutOf(raw).eol, "\n", "\r\n", "\r"]) {
      const out = X.keepLineEnds(raw, lf, eol);
      assert.equal(X.lfOnly(out), lf, `${JSON.stringify(raw)} -> ${JSON.stringify(lf)} with ${JSON.stringify(eol)}: ${JSON.stringify(out)}`);
    }
  }
  assert.equal(X.lfOnly(X.keepLineEnds("a\rX\nb", "a\n\nb", "\r")), "a\n\nb", "the blank line kept");
  assert.equal(X.keepLineEnds("x\ny\rz", "x\ny\n\nz", "\n"), "x\ny\n\nz");
  assert.equal(X.keepLineEnds("a\r\r\nb", "a\n\nB", "\r"), "a\r\r\nB", "no fusion: each line end still kept");
});

test("Minor 4: a CSV that mixes line ends keeps each record's own; a record added ends with the file's first", () => {
  const text = "id,name\r\n1,a\n2,b\r\n3,c\n";
  const { ed } = open(text);
  ed.setCell(1, 1, "B");
  assert.equal(ed.text(), "id,name\r\n1,a\n2,B\r\n3,c\n", "the edited record keeps its CRLF, the others theirs");
  ed.setCell(1, 1, "BB");
  assert.equal(ed.text(), "id,name\r\n1,a\n2,BB\r\n3,c\n", "edited twice: still its own");
  ed.insertRow(3);
  ed.setCell(3, 0, "4");
  assert.equal(ed.text(), "id,name\r\n1,a\n2,BB\r\n3,c\n4,\r\n");
  ed.deleteRow(2);
  assert.equal(ed.text(), "id,name\r\n1,a\n2,BB\r\n4,\r\n");
  ed.renameColumn(1, "Name");
  assert.equal(ed.text(), "id,Name\r\n1,a\n2,BB\r\n4,\r\n", "a header written anew keeps its own end");
  while (ed.canUndo) ed.undo();
  assert.equal(ed.text(), text, "undone: the file as read");
  // No last line end: the last record stays without one, whichever it is.
  const bare = open("a\r\nb\n1\r\n2").ed;
  bare.deleteRow(2);
  assert.equal(bare.text(), "a\r\nb\n1");
  bare.insertRow(2);
  bare.setCell(2, 0, "x");
  assert.equal(bare.text(), "a\r\nb\n1\r\nx");
});

test("Minor 7: the line numbers are counted on and cut back, never written out whole again; one IME word is one step", () => {
  assert.equal(X.numbersLength(1), 1);
  assert.equal(X.numbersLength(12), "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12".length);
  for (const n of [9, 10, 99, 100, 1000, 123_457]) assert.equal(X.numbersLength(n), Array.from({ length: n }, (_, i) => i + 1).join("\n").length, String(n));
  const numbers = X.lineNumbers();
  const whole = (n) => Array.from({ length: n }, (_, i) => i + 1).join("\n");
  for (const n of [1, 3, 120, 7, 7, 1, 0, 2000, 1999, 12]) assert.equal(numbers(n), whole(Math.max(1, n)), String(n));
  assert.equal(X.endsIn("a\nb\n\nc"), 3);
  // The history says what changed, so the editor counts lines from the change, not the text.
  const h = new X.TextHistory();
  assert.deepEqual(h.record("a\nb", "a\nX\nY\nb", [2, 2], [6, 6], 0), { at: 2, removed: "", inserted: "X\nY\n" });
  assert.equal(h.record("a", "a", [0, 0], [0, 0], 0), null);
  const ed = readFileSync(resolve(ADAPTERS, "TextEditor.tsx"), "utf8");
  assert.match(ed, /setLines\(\(lineCount \+= endsIn\(c\.inserted\) - endsIn\(c\.removed\)\)\)/);
  assert.match(ed, /\{numbers\(lines\(\)\)\}/);
  assert.doesNotMatch(ed, /numbersOf\(/);
  // An input method's updates are taken once, when it ends: one undo step from where it began.
  assert.match(ed, /if \(!composing && !\(e as InputEvent\)\.isComposing\) took\(\);/);
  assert.match(ed, /onCompositionStart=\{\(\) => \{\s*before = sel\(\);\s*composing = true;/);
  assert.match(ed, /if \(!composing\) before = sel\(\);/);
});

test("R2-4: Shift+Return writes a cell and moves up, Return down; Alt/Option+Return is the line end in a value", () => {
  const g = code("DataGridAdapter.tsx");
  assert.match(g, /\} else if \(e\.key === "Enter" && !\(!d\.head && e\.altKey\)\) \{\s*e\.preventDefault\(\);\s*commitDraft\(\);\s*toGrid\(\);\s*if \(!d\.head\) moveBy\(e\.shiftKey \? -1 : 1, 0\);/);
  assert.match(g, /\} else if \(e\.key === "Enter" && e\.altKey && !e\.shiftKey\) \{\s*e\.preventDefault\(\);[\s\S]*?setRangeText\("\\n"/);
});

test("Minor 8: a large Markdown document that edits keeps Preview or Source, and leaving Edit keeps the one it had", () => {
  const c = code("CodeAndDocsAdapter.tsx");
  const md = c.slice(c.indexOf("function MarkdownView("), c.indexOf("function DiffView("));
  assert.match(md, /<Show when=\{large\(\) && !editing\(\)\}>\s*<DocTools label="Document view"/);
  assert.match(md, /if \(!large\(\)\) setAsked\("preview"\);/);
  assert.doesNotMatch(md, /large\(\) && !e\.editable\(\) && !e\.dirty\(\)/);
  // The outline is parsed again only outside Edit, never on each pause in typing; and never of a long document.
  assert.match(md, /const words = createMemo\(\(\) => \(editing\(\) \? null : doc\(\)\)\);/);
  assert.match(md, /createEffect\(\s*words,\s*\(src\) => \{\s*if \(src !== null && highlightable\(src\) && props\.onOutlineChange\) props\.onOutlineChange\(markdownOutline\(src\)\);/);
});

// ------------------------------------------------------------------------------------------- instant auto-save (#43660)

test("instant auto-save: a save's own bytes are noted per file, so its revision's address is never read again", () => {
  assert.equal(E.isOwnSaved("del_own", { sha256: "a".repeat(64) }), false, "nothing saved yet");
  E.noteOwnSaved("del_own", "a".repeat(64));
  assert.equal(E.isOwnSaved("del_own", { sha256: "a".repeat(64) }), true);
  assert.equal(E.isOwnSaved("del_other", { sha256: "a".repeat(64) }), false, "per file");
  assert.equal(E.isOwnSaved("del_own", { sha256: "b".repeat(64) }), false, "another's bytes");
  assert.equal(E.isOwnSaved("del_own", null), false);
  assert.equal(E.isOwnSaved("del_own", { sha256: null }), false);
  // Only the few newest are kept.
  for (let i = 0; i < 9; i++) E.noteOwnSaved("del_own", String(i).repeat(64));
  assert.equal(E.isOwnSaved("del_own", { sha256: "a".repeat(64) }), false, "the oldest let go");
  assert.equal(E.isOwnSaved("del_own", { sha256: "8".repeat(64) }), true);
});

test("instant auto-save: editSave saves 700ms after the last edit, one at a time, flushes on hide, says a failure once with Retry", () => {
  const s = code("editSave.ts");
  // The save word is never Unsaved/Saving in the bar (the surface's), but a failure is flagged and not retried by itself.
  assert.match(s, /report\("unsaved", \{ message, failed: true, pendingEdits: o\.pending\(\) \}\);/);
  assert.match(s, /if \(inConflict \|\| inFailure \|\| !o\.dirty\(\)\) return;/, "no retry storm: a failed save waits for the next edit, Retry or Cmd/Ctrl+S");
  // After a save lands, the report that follows carries its revision and bytes, saved or (typed on meanwhile) unsaved.
  assert.match(s, /const own = \{ version: out\.version \?\? null, sha256: out\.sha256 \?\? sha256 \};/);
  // Step 4 M9: edits that waited on a save already out are saved at once after it, as Office and PDF do.
  assert.match(s, /report\("unsaved", \{ pendingEdits: o\.pending\(\), \.\.\.own \}\);\s*schedule\(0\);/);
  assert.match(s, /const schedule = \(ms: number = AUTOSAVE_MS\) => \{/);
  assert.match(s, /report\("saved", own\);/);
  assert.match(s, /report\("saving", \{ pendingEdits: o\.pending\(\), sha256 \}\);/, "the surface knows the bytes before the answer");
  assert.match(s, /noteOwnSaved\(untrack\(\(\) => props\.deliverable\.id\), sha256\);/);
  // Hidden or left: what waits is saved now.
  assert.match(s, /window\.addEventListener\("pagehide", flushNow\);/);
  assert.match(s, /document\.addEventListener\("visibilitychange", onVisibility\);/);
  assert.match(s, /if \(document\.visibilityState === "hidden"\) flushNow\(\);/);
  // Cmd/Ctrl+S: never the browser's Save Page As; a clean file is left alone.
  assert.match(s, /e\.preventDefault\(\);\s*if \(o\.dirty\(\) && !inConflict\) void saveAll\(\);/);
  // Step 4 M5: an open draft is committed before either asks whether anything waits.
  assert.match(s, /if \(untrack\(o\.editable\)\) o\.commitDraft\?\.\(\);\s*if \(!untrack\(o\.editable\) && !o\.dirty\(\)\) return;/);
  assert.match(s, /const flushNow = \(\) => \{\s*if \(disposed \|\| inConflict \|\| inFailure \|\| !untrack\(o\.editable\)\) return;\s*o\.commitDraft\?\.\(\);\s*if \(!o\.dirty\(\)\) return;/);
  // Step 4 P2-4: the hand for a new mount is let go once the mount that saved took its revision in place.
  // Step 4b P2-A: let go first, even when the save's answer already moved base (the app's own order).
  assert.match(s, /lastHand\?\.release\(\);\s*lastHand = null;\s*if \(r\.id === base\) return;\s*base = r\.id;\s*baseSha = r\.sha256 \?\? null;/);
  // The revision taken in place moves what the next save expects.
  assert.match(s, /if \(!r \|\| !savedSha \|\| r\.sha256 !== savedSha\) return;[\s\S]*?base = r\.id;/);
  assert.match(s, /retry,/);
});

test("instant auto-save: no Save tool in the text/CSV bar, Undo and Redo live while a save lands, Retry on a failed save", () => {
  const c = code("editChrome.tsx");
  assert.doesNotMatch(c, /i-save|dlv-save-tool|ToolSep|onSave/);
  assert.match(c, /<IconTool icon="i-undo" label="Undo" keys="Meta\+Z Control\+Z" disabled=\{!props\.canUndo\}/);
  assert.match(c, /<IconTool icon="i-redo" label="Redo" keys="Meta\+Shift\+Z Control\+Y" disabled=\{!props\.canRedo\}/);
  // Step 4 M2: a failed save keeps Retry and offers no dead-end Dismiss; other notices are dismissed.
  assert.match(c, /<Show\s+when=\{props\.edit\.failed\(\)\}\s+fallback=\{\s*<button type="button" class="dlv-link" onClick=\{\(\) => props\.edit\.dismissNotice\(\)\}>\s*\{EDIT_WORDS\.dismiss\}\s*<\/button>\s*\}\s*>\s*<button type="button" class="dlv-retry" onClick=\{\(\) => void props\.edit\.retry\(\)\}>\s*\{EDIT_WORDS\.retry\}/);
  assert.equal(E.EDIT_WORDS.retry, "Retry");
  for (const f of ["CodeAndDocsAdapter.tsx", "DataGridAdapter.tsx"]) {
    const t = code(f);
    assert.doesNotMatch(t, /onSave=|saving=\{/, `${f}: no Save tool`);
    assert.match(t, /isOwnSaved\(untrack\(\(\) => props\.deliverable\.id\), untrack\(\(\) => props\.revision\)\)/, `${f}: its own save's address is not read again`);
  }
  assert.match(code("DataGridAdapter.tsx"), /if \(ed\?\.dirty \|\| ownRevision\(\)\) return;/, "the grid's place, sort and filter stay across its own save");
});

test("Step 4 P2-4: a hand released after its save is taken in place is never inherited by a later mount", () => {
  const enc2 = (t) => new TextEncoder().encode(t);
  const sha = "d".repeat(64);
  const h = E.handOff("del_release", "rev_1", enc2("a"), sha, () => ({ editing: true }));
  h.landed("rev_2");
  // Before release a mount of rev_2 would take it (the remount path still works) ...
  // ... but once the mount that saved took rev_2 in place, it is let go: a mount within the minute opens fresh.
  h.release();
  assert.equal(E.takeNext("del_release", { id: "rev_2", sha256: sha }, true), null, "released: nothing inherited");
  // A hand still wanted (not released) is taken as before.
  const h2 = E.handOff("del_keep", "rev_1", enc2("b"), sha, () => ({ editing: true }));
  h2.landed("rev_2");
  assert.ok(E.takeNext("del_keep", { id: "rev_2", sha256: sha }, true), "a remount still takes its hand");
  // Releasing an older hand never drops a newer one.
  const old = E.handOff("del_newer", "rev_1", enc2("c"), sha, () => null);
  const newer = E.handOff("del_newer", "rev_2", enc2("d"), "e".repeat(64), () => null);
  newer.landed("rev_3");
  old.release();
  assert.ok(E.takeNext("del_newer", { id: "rev_3", sha256: "e".repeat(64) }, true), "the newer hand stays");
});
