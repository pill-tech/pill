// What a file in the Library shows of itself (`src/deliverables/library/`): each family's file read into its specimen.
// Pure; no page is opened. How they are drawn is deliverables-library-browser.test.mjs's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";
import { zip } from "./deliverables-library-seed.mjs";

const [S, C, P, T, K, N, D, Q, A] = await loadMany(["deliverables/library/specimen", "deliverables/library/code", "deliverables/library/prose", "deliverables/library/ledger", "deliverables/library/pack", "deliverables/library/plain", "deliverables/library/look", "deliverables/library/keep", "deliverables/adapters/tabular"]);
const words = (l) => l.runs.map((r) => r.s).join("");
const bytes = (s) => new TextEncoder().encode(s);

test("every file has a family, by its name and then its type", () => {
  const is = { "a.md": "prose", "a.docx": "prose", "a.txt": "prose", "a.rtf": "prose", "a.xlsx": "ledger", "a.csv": "ledger", "a.jsonl": "ledger", "a.ts": "code", "deploy.yaml": "code", "a.log": "code", "a.diff": "diff", "a.png": "picture", "a.svg": "picture", "a.wav": "sound", "a.mp4": "film", "a.pdf": "folio", "a.pptx": "deck", "a.key": "deck", "a.html": "site", "a.stl": "model", "a.zip": "pack", "a.tar.gz": "pack", "a.dwg": "plain", "a.pillpack": "plain" };
  for (const [name, family] of Object.entries(is)) assert.equal(S.familyOf(name), family, name);
  assert.equal(S.familyOf("Q1 plan", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"), "ledger", "a title with no ending");
  assert.equal(S.familyOf("Site", "image/vnd.dwg"), "plain", "a drawing by its type is no picture");
  assert.equal(S.familyOf("notes", "text/plain"), "prose");
});

test("a document gives its title and its first lines as what they are, never its marks", () => {
  const s = P.readMarkdown("---\nowner: x\n---\n# Launch **plan**\n\nThe Gulf opens [first](https://example.com).\n\n## Dates\n\n| Region | Opens |\n|---|---|\n| Gulf | Week 2 |\n\n- [x] Signed\n- [ ] Shipped\n\n> Quoted\n", "plan.md");
  assert.equal(s.title, "Launch plan");
  assert.deepEqual(s.blocks.map((b) => [b.t, b.cells?.join("|") ?? b.text]), [["p", "The Gulf opens first."], ["h", "Dates"], ["row", "Region|Opens"], ["row", "Gulf|Week 2"], ["li", "Signed"], ["li", "Shipped"], ["quote", "Quoted"]]);
  assert.deepEqual(s.blocks.filter((b) => b.t === "li").map((b) => b.done), [true, false]);
  assert.equal(P.readMarkdown("No heading here, only a long sentence that ends as one does.\n\nThen more.", "Trip report.md").title, "Trip report", "a paragraph is no title: its name is");
  assert.equal(P.readMarkdown("# ملاحظات\n\nخمس مكالمات", "a.md").rtl, true);
  assert.ok(P.readMarkdown(`# T\n\n${"word ".repeat(50_000)}`, "a.md").blocks[0].text.length <= 900, "bounded, however long");
});

test("RTF is read for its words alone", () => {
  const t = P.rtfText(String.raw`{\rtf1\ansi{\fonttbl{\f0 Helvetica;}}{\stylesheet{\s0 Normal;}}\pard\b Press note\b0\par Caf\'e9 \u8212? open\rquote s\par}`);
  assert.deepEqual(t.split(/\n+/).map((x) => x.trim()).filter(Boolean), ["Press note", "Café — open’s"]);
});

test("code starts at the file's own first line, past a licence and its imports", () => {
  const s = C.readCode('#!/usr/bin/env node\n// Copyright 2026 Example\nimport {\n  a,\n} from "b";\n\n/** What it costs. */\nexport function price(seats = 1) {\n  return seats * 12; // each\n}\n', "price.ts");
  assert.equal(s.lang, "TypeScript");
  assert.equal(words(s.lines[0]), "/** What it costs. */", "a comment about the code stays");
  assert.deepEqual(s.lines[1].runs.filter((r) => r.t === "f").map((r) => r.s.trim()), ["price"]);
  assert.equal(s.lines[2].indent, 2);
  assert.equal(words(C.readCode('{"a":1,"b":[true]}', "x.json").lines[1]), '"a": 1,', "a file on one line is laid out");
  assert.equal(C.readCode("import a\nimport b\n", "only.py").lines.length, 2, "nothing but imports: shown from its top");
  assert.deepEqual(C.readCode('"""Which carrier."""\nimport json\nfrom x import y\n\nclass Carrier:\n    name: str\n', "r.py").lines.map(words), ['"""Which carrier."""', "", "class Carrier:", "name: str"], "what it says of itself, then what it does");
});

test("a comment or a string left open colours the lines after it, and only those", () => {
  const { lines } = C.readCode("/* one\n two */ let x = `a\nb` + 1;", "a.js");
  assert.equal(lines[1].runs[0].t, "c");
  assert.ok(lines[1].runs.some((r) => r.t === "k" && r.s.trim() === "let"));
  assert.equal(lines[2].runs[0].t, "s");
  assert.ok(lines[2].runs.some((r) => r.t === "n" && r.s.trim() === "1"));
});

test("a change says its file, and counts what it adds and takes away", () => {
  const d = C.readDiff("diff --git a/x.ts b/x.ts\nindex 1..2 100644\n--- a/x.ts\n+++ b/x.ts\n@@ -1,2 +1,3 @@ export const plans\n-  team: 11,\n+  team: 9.8,\n+  -- not a header\n   solo: 12,\n--- a/y.ts\n+++ /dev/null\n@@ -1 +0,0 @@\n-gone\n");
  assert.deepEqual([d.added, d.removed, d.files], [2, 2, 2]);
  assert.deepEqual(d.lines.filter((l) => l.sign === "f").map(words), ["x.ts", "y.ts"], "a file taken away is said by the name it had");
  assert.equal(S.measureOf(d), "+2 −2");
});

test("a table longer than is read never says it ends there", () => {
  const said = (data) => S.measureOf(T.readLedger(data, data.rows.length, 1, T.goesOn(data)));
  const rows = (n) => `Region,Orders\n${"Gulf,1\n".repeat(n)}`;
  assert.equal(said(A.readDelimited(rows(200_005))), "200,000+ rows");
  assert.equal(said(A.readDelimited(rows(200_000))), "200,000 rows", "as long as is read, and no longer");
  assert.equal(said(A.readDelimited(rows(3))), "3 rows");
  assert.match(said(A.readDelimited(`${"a,".repeat(999)}a\n`.repeat(2_100))), /^\d,\d{3}\+ rows$/, "a wide one is cut by its cells");
  const wide = A.recordsTable(Array.from({ length: 30 }, (_, i) => Object.fromEntries(Array.from({ length: 100 }, (_, k) => [`${i}.${k}`, 1]))));
  assert.equal(wide.truncated, true);
  assert.equal(said(wide), "30 rows", "one cut only across has every row");
});

test("a table shows the column that names a row, then its numbers, with a bar on the one that leads", () => {
  const t = { columns: ["id", "Region", "Status", "Orders", "Revenue"], rows: [["1", "Gulf", "Open", "15", "1200"], ["2", "Nile", "Open", "30", "900"], ["3", "Total", "", "45", "2100"]] };
  const s = T.readLedger(t, 60);
  assert.deepEqual(s.columns.map((c) => c.name), ["Region", "Orders", "Revenue"], "an id is left out while there is better to show, and words give way to numbers");
  assert.deepEqual(s.columns.find((c) => c.name === "Orders").bars, [0.5, 1, 0], "a total takes no bar and never flattens the rows'");
  assert.equal(s.total, true);
  assert.equal(S.measureOf(s), "60 rows");
  assert.equal(S.measureOf(T.readLedger(t, 5_000, 1, true)), "5,000+ rows", "read so far, and it goes on");
  assert.equal(S.measureOf(T.readLedger(t, 5_000, 3, true)), "3 sheets");
  assert.equal(s.columns.filter((c) => c.bars).length, 1);
  assert.equal(T.readLedger({ columns: ["Name", "Year"], rows: [["a", "2024"], ["b", "2025"]] }).columns.some((c) => c.bars), false, "a year is no amount");
  assert.deepEqual(["1,200", "$4.50", "(300)", "12%", "€ 1 200"].map(T.numberIn), [1200, 4.5, -300, 12, 1200]);
  for (const v of ["2026-07", "A12", "", "1.2.3"]) assert.ok(Number.isNaN(T.numberIn(v)), v);
});

test("a table's columns are only as many as fit whole beside the name of each row", () => {
  const rows = Array.from({ length: 9 }, (_, i) => [["Gulf", "Maghreb"][i % 2], "Noor Haddad", String(42000 - i * 900), String(31200 - i), String(10800 + i), "On track"]);
  const s = T.readLedger({ columns: ["Region", "Owner", "Budget", "Spent", "Left", "Status"], rows });
  assert.deepEqual(s.columns.map((c) => c.name), ["Region", "Budget", "Spent"]);
  assert.ok(s.columns[1].bars, "the one with the bar is always there");
  assert.equal(s.columns[0].cells.length, T.ROWS_SHOWN);
});

test("a sheet's head is found under a title and a blank line", () => {
  assert.deepEqual(T.sheetTable([["Q4 budget"], [], ["", "Region", "Spent"], ["", "Gulf", "31,200"]]), { columns: ["Region", "Spent"], rows: [["Gulf", "31,200"]] });
  assert.deepEqual(T.sheetTable([["1", "2"], ["3", "4"]]).columns, ["A", "B"], "no head: its columns by letter");
  assert.deepEqual(T.sheetTable([]), { columns: [], rows: [] });
});

test("an archive lists its top level, its one wrapping folder opened, its litter left out", async () => {
  const z = zip([["kit/logos/a.svg", bytes("aaaa")], ["kit/logos/b.svg", bytes("bb")], ["kit/read me.txt", bytes("hello there")], ["__MACOSX/kit/._a", bytes("x")]]);
  const entries = K.zipEntries(new Uint8Array(z));
  const s = K.readPack(entries, z.length);
  assert.deepEqual(s.entries.map((e) => [e.name, e.folder, e.files, e.size]), [["logos", true, 2, 6], ["read me.txt", false, 1, 11]]);
  assert.equal(s.files, 3);
  assert.equal(new TextDecoder().decode(await K.zipRead(new Uint8Array(z), entries[2], 100)), "hello there");
  assert.equal(await K.zipRead(new Uint8Array(z), entries[2], 4), null, "never past its bound");
  assert.equal(K.zipEntries(new Uint8Array(400)), null);
  assert.equal(K.tarEntries(new Uint8Array(1024)), null);
});

test("a file nothing draws is said by its bytes, then its ending, with a print of its own", () => {
  assert.equal(N.formatOf("bin", bytes("SQLite format 3\0")), "SQLite database");
  assert.equal(N.formatOf("dwg", bytes("AC1032")), "AutoCAD drawing");
  assert.equal(N.formatOf("pillpack", bytes("PILLPACK\0")), "Binary file");
  // An ending that is a name every object has says nothing of itself.
  for (const ext of ["constructor", "__proto__"]) {
    assert.equal(N.formatOf(ext), "", ext);
    assert.equal(N.formatOf(ext, bytes("words")), "Text file", ext);
    assert.equal(C.readCode("let a = 1;", `foo.${ext}`).lang, ext.toUpperCase());
  }
  const [a, b] = [N.printOf(bytes("one build of it ".repeat(90))), N.printOf(bytes("two build of it ".repeat(90)))];
  assert.equal(a.length, N.PRINT_CELLS);
  assert.ok(a.every((v) => v >= 0 && v <= 1));
  assert.notDeepEqual(a, b);
  assert.deepEqual(N.printOf(new Uint8Array()), []);
});

test("measures are said as people say them", () => {
  assert.equal(S.clock(8), "0:08");
  assert.equal(S.clock(3729), "1:02:09");
  assert.equal(S.measureOf({ k: "folio", src: "", pages: 1, ratio: 1 }), "1 page");
  assert.equal(S.measureOf({ k: "prose", title: "", blocks: [], words: 12_400, paper: "note", rtl: false }), "12,400 words");
  assert.deepEqual(S.picturesOf({ k: "deck", src: "blob:a", next: ["blob:b", "data:c"], slides: 3, ratio: 1.7 }), ["blob:a", "blob:b"], "only its own pictures are let go");
});

test("a picture is hung by its shape and its edge: to the edge, on its own colour, or on the mat it stands out from", () => {
  const px = (w, h, at) => Uint8ClampedArray.from({ length: w * h }, (_, i) => i).length && new Uint8ClampedArray(Array.from({ length: w * h }, (_, i) => at(i % w, Math.floor(i / w))).flat());
  const look = (w, h, at) => D.lookOf(px(w, h, at), w, h);
  const photo = look(32, 24, (x, y) => [x * 8, y * 10, 90, 255]);
  assert.deepEqual(D.hangOf(1200, 900, photo), { fit: "cover", mat: "" });
  assert.equal(D.hangOf(600, 1300, photo).fit, "mat", "a tall one is shown whole");
  const plain = look(32, 24, (x, y) => (x > 12 && x < 20 && y > 8 && y < 16 ? [20, 20, 20, 255] : [250, 250, 250, 255]));
  assert.deepEqual(D.hangOf(3000, 600, plain), { fit: "mat", mat: "rgb(250 250 250)" }, "one colour all round it: its edge is not seen");
  assert.equal(D.edgeOf(plain), "paper");
  const ink = look(40, 20, (x, y) => (x >= 10 && x < 30 && y >= 5 && y < 15 ? [18, 19, 17, 255] : [0, 0, 0, 0]));
  assert.equal(ink.clear, true);
  assert.equal(D.hangOf(400, 200, ink).mat, "paper", "dark artwork on nothing is seen on paper");
  assert.ok(Math.abs(ink.box.w - 22 / 40) < 0.02 && Math.abs(ink.box.x - 9 / 40) < 0.02, "its clear margin is no part of it");
  assert.equal(D.edgeOf(ink), "", "artwork on nothing has no edge to lose");
});

test("a recording is drawn by how loud it is, not by its loudest moments", () => {
  const talk = Float32Array.from({ length: 44_000 }, (_, i) => (Math.floor(i / 4_000) % 2 ? 0.02 : 0.4) * Math.sin(i * 0.7) + (i % 1_000 === 0 ? 0.9 : 0));
  const bars = D.shapeOf(talk, 11);
  assert.equal(Math.max(...bars), 1);
  assert.ok(bars[1] < 0.35 && bars[0] > 0.9, `a pause is a pause, whatever clicks in it: ${bars.map((b) => b.toFixed(2))}`);
  assert.deepEqual(D.shapeOf(new Float32Array(1_000), 4), [0, 0, 0, 0], "silence");
});

const settled = () => new Promise((r) => setTimeout(r, 5));

test("files are read in the order asked, the heavy ones one at a time, and one whose tile has gone never starts", async () => {
  const t = Q.turns({ light: 2, heavy: 1 });
  const started = [];
  const ends = {};
  const ask = (name, lane, ctl = new AbortController()) => (t.take(lane, ctl.signal, () => (started.push(name), new Promise((r) => (ends[name] = r)))).catch((e) => e.name), ctl);
  ask("deck", "heavy");
  const gone = ask("film", "heavy");
  ask("pdf", "heavy");
  for (const n of ["a", "b", "c"]) ask(n, "light");
  assert.deepEqual(started, ["deck", "a", "b"]);
  gone.abort();
  ends.deck();
  ends.a();
  await settled();
  assert.deepEqual(started, ["deck", "a", "b", "pdf", "c"], "the film was passed over");
  assert.equal(Q.laneOf("picture", 9 << 20), "heavy", "a very large photo is decoded alone");
  assert.equal(Q.laneOf("picture", 90_000), "light");
});

test("a read that hangs gives up its turn, and a failure of the line is told from one of the file", async () => {
  await assert.rejects(Q.within(10, () => new Promise(() => {})), (e) => Q.passing(e));
  assert.equal(await Q.within(1_000, async () => 7), 7);
  assert.equal(Q.passing(new TypeError("Failed to fetch")), true);
  assert.equal(Q.passing(new Q.Unread("dropped")), true);
  assert.equal(Q.passing(new Error("Not a workbook")), false);
});

test("what is kept is bounded: the longest unseen goes first with its pictures, never one a tile is drawing", () => {
  const dropped = [];
  const s = Q.shelf(2, (u) => dropped.push(u));
  const pic = (n) => ({ k: "folio", src: `blob:${n}`, pages: 1, ratio: 1 });
  s.keep("a", pic("a"));
  const a = s.hold("a");
  s.keep("b", pic("b"));
  s.keep("c", pic("c"));
  assert.deepEqual(dropped, ["blob:b"], "a is on screen: b goes though it is newer");
  assert.equal(s.hold("b"), null);
  s.keep("a", pic("a2"));
  assert.deepEqual(dropped, ["blob:b", "blob:a2"], "read twice at once: the first stands");
  a.letGo();
  a.letGo();
  s.keep("d", pic("d"));
  assert.equal(s.size(), 2);
  assert.ok(dropped.includes("blob:c") || dropped.includes("blob:a"));
});
