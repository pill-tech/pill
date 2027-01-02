// DL-2B2's deliverable adapters, with no page: routing by MIME type and extension across the ten non-Office kinds,
// the CSV/TSV/JSON/JSONL readers and the virtual grid's window, every selector the adapters make checked as DL-1C's
// `DeliverableSelector::check` takes it (pages 0-based, times in whole microseconds at most 2^53 - 1, regions in
// [0, 1], code lines 1-based, text offsets spanning exactly the quote in UTF-16 units), and the safety rules: SVG only
// as a picture, HTML only in the app's one interactive frame (scripts alone, no origin), Mermaid strict, the PDF worker local, and a 3D view that says so when
// WebGL won't start. The `.tsx` adapters themselves are read as source for what must (and must never) be in them.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const [R, S, T, SAFE, D, IR, FX, FT, DRAW, VIEW] = await loadMany([
  "deliverables/adapters/routing",
  "deliverables/adapters/selectors",
  "deliverables/adapters/tabular",
  "deliverables/adapters/safety",
  "deliverables/adapters/docs",
  "md/imageRef",
  "files/explorer",
  "deliverables/fileTypes",
  "deliverables/adapters/imageDraw",
  "viz/view",
]);

const HERE = dirname(fileURLToPath(import.meta.url));
const ADAPTERS = resolve(HERE, "../src/deliverables/adapters");
const src = (name) => asEnglish(readFileSync(resolve(ADAPTERS, name), "utf8"), { tr: "" });
/** Source with comments taken out, so a rule is checked against code, not against the words explaining it. */
const code = (name) =>
  src(name)
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

/** CPU milliseconds (user + system) this process spends in `fn`: unlike the wall clock, no wait for a busy machine's other work. */
function cpuMs(fn) {
  const from = process.cpuUsage();
  fn();
  const { user, system } = process.cpuUsage(from);
  return (user + system) / 1000;
}

/** What one `fn()` costs in CPU ms: the mean over at least `ms` of it, so its share of the collector's work and a coarse clock are read well. */
function cpuEach(fn, ms) {
  let spent = 0;
  let runs = 0;
  while (spent < ms) {
    spent += cpuMs(fn);
    runs++;
  }
  return spent / runs;
}

/**
 * How many times the CPU `big` takes of `small`'s, `big` being ten times the input: about 10x for linear work, about 100x
 * for quadratic. The fastest of each, so a pause in either is not read as its work; `small` is warmed first, as one not
 * compiled yet costs more, and would hide quadratic work. Both are read again (five times at most) only while the growth
 * is not under `limit`; a runaway `big` (15s of CPU) is read once.
 */
function growthOf(small, big, limit) {
  cpuEach(small, 100);
  let each = Infinity;
  let ms = Infinity;
  for (let i = 0; i < 5 && ms >= limit * each && (i === 0 || ms < 15_000); i++) {
    each = Math.min(each, cpuEach(small, 20));
    ms = Math.min(ms, cpuMs(big));
  }
  return { growth: ms / each, ms };
}

// ------------------------------------------------------------------ routing

test("every non-Office kind is routed by extension, case and dots aside", () => {
  const cases = {
    pdf: ["pdf", "PDF"],
    image: ["png", "jpg", "jpeg", "webp", "gif", "avif", "bmp", "ico", "svg"],
    audio: ["mp3", "wav", "flac", "m4a", "ogg", "opus"],
    video: ["mp4", "mov", "webm", "mkv", "m4v"],
    model3d: ["glb", "gltf", "stl", "obj", "ply"],
    data: ["csv", "tsv", "json", "jsonl", "ndjson", "parquet", "sqlite", "db"],
    markdown: ["md", "markdown", "mmd", "mermaid"],
    diff: ["diff", "patch"],
    html: ["html", "htm"],
    code: ["ts", "tsx", "rs", "py", "go", "yaml", "toml", "sql", "sh"],
  };
  for (const [kind, exts] of Object.entries(cases)) {
    for (const ext of exts) assert.equal(R.kindFor("application/octet-stream", ext), kind, `${ext} is ${kind}`);
  }
  assert.equal(R.kindFor("", ".PNG"), "image");
});

test("MIME types route when the name says nothing; Office and unknown files are left to others", () => {
  assert.equal(R.kindFor("application/pdf", ""), "pdf");
  assert.equal(R.kindFor("image/svg+xml; charset=utf-8", ""), "image");
  assert.equal(R.kindFor("audio/x-whatever", ""), "audio");
  assert.equal(R.kindFor("video/quicktime", ""), "video");
  assert.equal(R.kindFor("model/gltf-binary", ""), "model3d");
  assert.equal(R.kindFor("text/csv", ""), "data");
  assert.equal(R.kindFor("application/x-ndjson", ""), "data");
  assert.equal(R.kindFor("text/markdown", ""), "markdown");
  assert.equal(R.kindFor("text/x-patch", ""), "diff");
  assert.equal(R.kindFor("text/html", ""), "html");
  assert.equal(R.kindFor("text/plain", ""), "code");
  for (const ext of ["xlsx", "docx", "pptx", "odt", "zip", "exe", ""]) assert.equal(R.kindFor("application/octet-stream", ext), null, `${ext} is not ours`);
  assert.equal(R.kindFor("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", ""), null);
  for (const word of ["constructor", "__proto__"]) assert.equal(R.kindFor(word, word), null, `${word} is no type or ending of ours`);
});

test("CAD is no adapter's, whatever type it is given: the fallback card has its Download, and nothing says it is on its way", () => {
  const CAD = {
    step: ["model/step", "model/step+xml", "application/step", "application/x-step"],
    stp: ["model/step"],
    iges: ["model/iges", "application/iges"],
    igs: ["model/iges"],
    dxf: ["image/vnd.dxf", "image/x-dxf", "image/dxf", "application/dxf"],
    // By its type it says it is a picture, which no browser draws (#59269 minor 3).
    dwg: ["image/vnd.dwg", "image/x-dwg", "image/dwg"],
  };
  for (const [ext, mimes] of Object.entries(CAD)) {
    // By its name, whatever type it was sent as (a STEP file is plain text); and by its own type, with no name to go by.
    for (const mime of ["", "application/octet-stream", "text/plain", ...mimes]) assert.equal(R.kindFor(mime, ext), null, `"${mime}" .${ext}`);
    assert.equal(R.kindFor("", `.${ext.toUpperCase()}`), null, ext);
    for (const mime of mimes) assert.equal(R.kindFor(mime, ""), null, mime);
  }
  // Nor a picture, for a chip's mark or its preview.
  for (const mime of [...CAD.dxf, ...CAD.dwg, "Image/Vnd.DXF; charset=utf-8", "application/pdf", ""]) assert.equal(R.isPictureType(mime), false, mime);
  for (const mime of ["image/png", "IMAGE/JPEG; q=1", "image/svg+xml", "image/heic", "image/tiff"]) assert.equal(R.isPictureType(mime), true, mime);
  // Nor any other model three.js has no loader for here.
  for (const mime of ["model/vnd.usdz+zip", "model/3mf"]) assert.equal(R.kindFor(mime, ""), null, mime);
  for (const f of ["Model3dAdapter.tsx", "safety.ts", "routing.ts"]) assert.doesNotMatch(code(f), /being prepared|converted|Check again|derived|NotReady/i, f);
});

test("exactly one kind claims each file, and the adapters' handles() agree with kindFor", () => {
  const kinds = ["pdf", "image", "audio", "video", "model3d", "data", "code", "markdown", "diff", "html"];
  for (const ext of ["pdf", "svg", "mp3", "mp4", "glb", "csv", "jsonl", "parquet", "md", "patch", "html", "rs"]) {
    const claim = kinds.filter((k) => R.handles(k)("", ext));
    assert.equal(claim.length, 1, `${ext}: ${claim}`);
    assert.equal(claim[0], R.kindFor("", ext));
  }
});

test("capabilities name the selector kinds each adapter makes", () => {
  assert.deepEqual(R.capabilitiesFor("pdf", "", "pdf").selectors, ["page", "whole"]);
  assert.equal(R.capabilitiesFor("pdf", "", "pdf").outline, true);
  assert.deepEqual(R.capabilitiesFor("image", "", "png").selectors, ["geometry", "whole"]);
  assert.deepEqual(R.capabilitiesFor("audio", "", "wav").selectors, ["time", "whole"]);
  assert.deepEqual(R.capabilitiesFor("model3d", "", "stl").selectors, ["model", "whole"]);
  assert.ok(!R.capabilitiesFor("model3d", "", "glb").tierUpgrade, "no better copy of a model is made anywhere");
  assert.deepEqual(R.capabilitiesFor("data", "", "csv").selectors, ["cells", "whole"]);
  assert.deepEqual(R.capabilitiesFor("data", "", "jsonl").selectors, ["record", "whole"]);
  assert.equal(R.capabilitiesFor("data", "", "parquet").annotate, false);
  assert.deepEqual(R.capabilitiesFor("markdown", "", "md").selectors, ["text", "whole"]);
  assert.deepEqual(R.capabilitiesFor("code", "", "rs").selectors, ["code", "whole"]);
  for (const k of ["pdf", "image", "audio", "video", "model3d", "data", "code", "markdown", "diff", "html"]) {
    const c = R.capabilitiesFor(k, "", "x");
    assert.equal(c.view, true);
    // CSV/TSV, Markdown and code edit where the surface can save them (deliverables-inline-edit.test.mjs); the rest
    // only view.
    assert.equal(c.edit, ["data", "code", "markdown"].includes(k), `${k}: edits only where it is an editor`);
  }
});

test("extOf reads a name's extension, paths and queries aside", () => {
  assert.equal(R.extOf("a/b/Report.Final.PDF"), "pdf");
  assert.equal(R.extOf("C:\\x\\y.tar.gz"), "tar.gz");
  assert.equal(R.extOf("C:\\x\\y.sql.gz"), "gz");
  assert.equal(R.extOf(".bashrc"), "");
  assert.equal(R.extOf("noext"), "");
  assert.equal(R.extOf("model.glb?v=2#x"), "glb");
});

// -------------------------------------------------------------- tabular

test("RFC 4180: quoted delimiters, line ends, doubled quotes, CRLF and a BOM", () => {
  const text = '\ufeffname,note,n\r\n"Smith, J","said ""hi""\nthen left",1\r\nplain,,2\n"",x,3';
  const { rows, truncated } = T.parseDelimited(text, ",");
  assert.equal(truncated, false);
  assert.deepEqual(rows, [
    ["name", "note", "n"],
    ["Smith, J", 'said "hi"\nthen left', "1"],
    ["plain", "", "2"],
    ["", "x", "3"],
  ]);
});

test("TSV keeps commas and quotes inside fields; a trailing line end adds no row", () => {
  const { rows } = T.parseDelimited('a\tb\n1,2\t"q"\n', "\t");
  assert.deepEqual(rows, [
    ["a", "b"],
    ["1,2", "q"],
  ]);
});

/** A table's rows as drawn: every column, a missing cell empty. */
const drawn = (t) => t.rows.map((r) => t.columns.map((_, i) => T.cellAt(r, i)));

test("a CSV table: unique, non-empty headers; rows kept as the file has them, never padded", () => {
  const t = T.readDelimited("a,,a\n1\n1,2,3,4\n", ",");
  assert.deepEqual(t.columns, ["a", "Column 2", "a (2)", "Column 4"]);
  // Kept short: a cell past a row's end is not made, it reads as empty.
  assert.deepEqual(t.rows, [["1"], ["1", "2", "3", "4"]]);
  assert.equal(t.cells, 5);
  assert.deepEqual(drawn(t), [
    ["1", "", "", ""],
    ["1", "2", "3", "4"],
  ]);
});

test("a wide header over many short lines keeps only the cells the file has", () => {
  const header = Array.from({ length: 2000 }, (_, i) => `c${i}`).join(",");
  const text = `${header}\n${"x\n".repeat(200_000)}`;
  const t = T.readDelimited(text, ",");
  assert.equal(t.columns.length, 2000);
  assert.equal(t.rows.length, 200_000);
  assert.ok(t.rows.every((r) => r.length === 1), "no row is padded to the header's width");
  // 200k cells, not 200k × 2000 = 400M.
  assert.equal(t.cells, 200_000);
  assert.ok(t.cells <= T.CELLS_MOST);
});

test("a table stops at CELLS_MOST cells and says it was cut", () => {
  const width = 1000;
  const line = Array.from({ length: width }, () => "1").join(",");
  const rows = Math.ceil(T.CELLS_MOST / width) + 500;
  const t = T.readDelimited(`${line}\n${`${line}\n`.repeat(rows)}`, ",");
  assert.equal(t.truncated, true);
  assert.ok(t.cells <= T.CELLS_MOST, `${t.cells} cells`);
  assert.ok(t.rows.length < rows);
});

test("records with many different keys stay sparse and bounded", () => {
  // Each record has its own key: the union is 2,000 columns (the cap), but no row holds 2,000 cells.
  const lines = Array.from({ length: 50_000 }, (_, i) => JSON.stringify({ id: i, [`k${i}`]: "v" })).join("\n");
  const d = T.readData(new TextEncoder().encode(lines), "jsonl", "events.jsonl");
  const t = d.table;
  assert.ok(t.columns.length <= T.COLUMNS_MOST);
  assert.equal(t.truncated, true, "keys past the column cap, and cells past the cell cap, are cut and said");
  assert.ok(t.cells <= T.CELLS_MOST, `${t.cells} cells`);
  // A record holds only its own keys: its id and its one key, at their columns.
  assert.equal(T.cellAt(t.rows[5], 0), "5");
  assert.equal(T.cellAt(t.rows[5], t.columns.indexOf("k5")), "v");
  assert.equal(T.cellAt(t.rows[5], t.columns.indexOf("k6")), "");
  assert.equal(t.rows[5].filter((c) => c !== undefined).length, 2);
  // A sparse export of few keys per record keeps every row.
  const few = Array.from({ length: 10_000 }, (_, i) => JSON.stringify(i % 2 ? { id: i, a: 1 } : { id: i, b: 2 })).join("\n");
  const f = T.readData(new TextEncoder().encode(few), "jsonl", "x.jsonl").table;
  assert.equal(f.rows.length, 10_000);
  assert.equal(f.truncated, false);
  assert.ok(f.cells <= 10_000 * 3);
});

test("reading stops at its bound and says it was cut", () => {
  const big = ["h"].concat(Array.from({ length: 50 }, (_, i) => String(i))).join("\n");
  const t = T.readDelimited(big, ",", 10);
  assert.equal(t.rows.length, 10);
  assert.equal(t.truncated, true);
  assert.equal(T.readDelimited(big, ",", 100).truncated, false);
});

test("the delimiter is sniffed; a .csv is comma or semicolon, a .tsv a tab", () => {
  assert.equal(T.sniffDelimiter("a;b;c\n1;2;3"), ";");
  assert.equal(T.sniffDelimiter("a\tb\n1\t2"), "\t");
  assert.equal(T.sniffDelimiter("a;b;c\n1;2;3", "csv"), ";", "a European spreadsheet's .csv");
  assert.equal(T.sniffDelimiter('"x;y",b,c\n1,2,3', "csv"), ",", "a semicolon inside quotes is not the delimiter");
  assert.equal(T.sniffDelimiter("a,b", "csv"), ",");
  assert.equal(T.sniffDelimiter("a,b", "tsv"), "\t");
});

test("a UTF-16 CSV (with its byte-order mark) is text, not binary", () => {
  const le = new Uint8Array([0xff, 0xfe, ...Buffer.from("a,b\n1,2\n", "utf16le")]);
  assert.equal(T.sniffFormat(le, "csv"), "csv");
  const d = T.readData(le, "csv", "x.csv");
  assert.deepEqual(d.table.columns, ["a", "b"]);
  assert.deepEqual(drawn(d.table), [["1", "2"]]);
  const be = new Uint8Array([0xfe, 0xff, ...Buffer.from("a,b\n1,2\n", "utf16le").swap16()]);
  assert.deepEqual(drawn(T.readData(be, "csv", "x.csv").table), [["1", "2"]]);
});

test("JSON Lines: blank lines skipped, a bad line kept as an error row", () => {
  const r = T.parseJsonLines('{"id":1}\n\n{"id":2,"x":[1]}\nnope\n');
  assert.equal(r.records.length, 3);
  assert.equal(r.errors, 1);
  assert.deepEqual(r.records[2], { _error: "This line isn’t JSON", _line: 4 });
});

test("JSON records become a table keyed by their id", () => {
  const enc = (s) => new TextEncoder().encode(s);
  const d = T.readData(enc('{"users":[{"id":"u1","name":"A","tags":["x"]},{"id":"u2","age":3}]}'), "json", "people.json");
  assert.equal(d.format, "json");
  assert.equal(d.name, "users");
  assert.equal(d.key, "id");
  assert.deepEqual(d.table.columns, ["id", "name", "tags", "age"]);
  assert.deepEqual(drawn(d.table), [
    ["u1", "A", '["x"]', ""],
    ["u2", "", "", "3"],
  ]);
  const l = T.readData(enc('{"uuid":"a"}\n{"uuid":"b"}\n'), "ndjson", "log.ndjson");
  assert.equal(l.format, "jsonl");
  assert.equal(l.key, "uuid");
  assert.equal(l.table.rows.length, 2);
  // A `.json` that is really JSON Lines is read as such.
  assert.equal(T.readData(enc('{"a":1}\n{"a":2}'), "json", "x.json").format, "jsonl");
});

test("binary data is recognised by its bytes and left alone", () => {
  const par = new Uint8Array([0x50, 0x41, 0x52, 0x31, 1, 2, 3]);
  const sqlite = new TextEncoder().encode("SQLite format 3\0rest");
  assert.equal(T.sniffFormat(par, "csv"), "parquet");
  assert.equal(T.sniffFormat(sqlite, "json"), "sqlite");
  assert.equal(T.sniffFormat(new Uint8Array([97, 0, 98]), "csv"), "binary");
  assert.equal(T.readData(par, "parquet", "x.parquet"), null);
  assert.equal(T.readData(sqlite, "db", "x.db"), null);
});

test("a data file with no extension is read by its MIME type (a hub's sealed security scan artifacts)", () => {
  const enc = (s) => new TextEncoder().encode(s);
  const findings = {
    run_id: "run-cs5-001",
    findings: [
      { id: "F-1", severity: "high", file: "src/auth.rs", line: 42, title: "Token compared in variable time" },
      { id: "F-2", severity: "medium", file: "src/http.rs", line: 7, title: "Missing request size limit" },
      { id: "F-3", severity: "low", file: "src/log.rs", line: 88, title: "Path logged verbatim" },
      { id: "F-4", severity: "info", file: "src/main.rs", line: 1, title: "Debug build flag" },
    ],
  };
  const name = "Security scan run-cs5-001 · findings";
  assert.equal(R.extOf(name), "");
  const d = T.readData(enc(JSON.stringify(findings, null, 2)), "", name, "application/json");
  assert.equal(d.format, "json");
  assert.equal(d.name, "findings");
  assert.equal(d.key, "id");
  assert.deepEqual(d.table.columns, ["id", "severity", "file", "line", "title"]);
  assert.equal(d.table.rows.length, 4);
  assert.deepEqual(drawn(d.table)[0], ["F-1", "high", "src/auth.rs", "42", "Token compared in variable time"]);
  // Without its type it is still the old guess (a CSV): the type is what reads it right.
  assert.equal(T.sniffFormat(enc("{}"), ""), "csv");
  assert.equal(T.readData(enc('{"runs":[{"tool":{}}]}'), "", "Security scan run-cs5-001 · SARIF", "application/sarif+json; charset=utf-8").format, "json");

  const head = enc("text");
  assert.equal(T.sniffFormat(head, "", "application/sarif+json"), "json");
  assert.equal(T.sniffFormat(head, "", "application/jsonl"), "jsonl");
  assert.equal(T.sniffFormat(head, "", "application/x-ndjson"), "jsonl");
  assert.equal(T.sniffFormat(head, "", "text/tab-separated-values"), "tsv");
  assert.equal(T.sniffFormat(head, "", "application/vnd.apache.parquet"), "parquet");
  assert.equal(T.sniffFormat(head, "", "application/x-parquet"), "parquet");
  assert.equal(T.sniffFormat(head, "", "application/vnd.sqlite3"), "sqlite");
  assert.equal(T.sniffFormat(head, "", "application/x-sqlite3"), "sqlite");
  assert.equal(T.sniffFormat(head, "", "text/csv"), "csv");
  assert.equal(T.sniffFormat(head, "sarif"), "json");
  assert.equal(R.kindFor("application/sarif+json", ""), "data");
  assert.equal(R.kindFor("application/octet-stream", "sarif"), "data");
  assert.deepEqual(R.capabilitiesFor("data", "application/sarif+json", "").selectors, ["record", "whole"]);
  assert.equal(FT.heldType("application/sarif+json"), "application/sarif+json");
  assert.equal(FT.mimeOfName("results.sarif"), "application/sarif+json");
  for (const name of ["foo.constructor", "foo.__proto__"]) assert.equal(FT.mimeOfName(name), "application/octet-stream", name);
});

test("a SARIF log's results are one flat row each, every run's; a findings key is preferred over earlier arrays", () => {
  const enc = (s) => new TextEncoder().encode(s);
  const sarif = {
    version: "2.1.0",
    $schema: "https://json.schemastore.org/sarif-2.1.0.json",
    runs: [
      {
        tool: { driver: { name: "codex-security", rules: [{ id: "CS001", defaultConfiguration: { level: "error" } }, { id: "CS002" }] } },
        results: [
          {
            ruleId: "CS001",
            ruleIndex: 0,
            level: "error",
            message: { text: "Token compared in variable time" },
            locations: [{ physicalLocation: { artifactLocation: { uri: "src/auth.rs" }, region: { startLine: 42, startColumn: 5 } } }],
          },
          // No level: its rule's default. No ruleId: its rule's id, by index.
          { ruleIndex: 0, message: { markdown: "**Size** unlimited" }, locations: [{ physicalLocation: { artifactLocation: { uri: "src/http.rs" }, region: { startLine: 7 } } }] },
          // No rule default either: SARIF's own, `warning`. No location: empty cells.
          { ruleId: "CS002", ruleIndex: 1, message: { text: "Path logged" } },
        ],
      },
      { tool: { driver: { name: "second" } } },
      { tool: { driver: { name: "third" } }, results: [{ ruleId: "X9", level: "note", message: { text: "Debug flag" }, locations: [{ physicalLocation: { artifactLocation: { uri: "src/main.rs" }, region: { startLine: 1 } } }] }, "junk"] },
    ],
  };
  for (const [ext, name, mime] of [["", "Security scan run-cs5-001 · SARIF", "application/sarif+json"], ["sarif", "results.sarif", ""], ["json", "out.sarif.json", ""]]) {
    const d = T.readData(enc(JSON.stringify(sarif)), ext, name, mime);
    assert.equal(d.format, "json");
    assert.equal(d.name, "results");
    assert.equal(d.key, null, "results have no id: the row number is their key");
    assert.deepEqual(d.table.columns, ["ruleId", "level", "message", "uri", "startLine"]);
    assert.deepEqual(drawn(d.table), [
      ["CS001", "error", "Token compared in variable time", "src/auth.rs", "42"],
      ["CS001", "error", "**Size** unlimited", "src/http.rs", "7"],
      ["CS002", "warning", "Path logged", "", ""],
      ["X9", "note", "Debug flag", "src/main.rs", "1"],
    ]);
  }
  assert.equal(T.isSarif({ runs: [] }), false);
  assert.equal(T.isSarif({ runs: [{ results: [] }] }), false, "a run names its tool");
  assert.equal(T.isSarif({ runs: [{ tool: {} }] }), false, "a tool names its driver");
  assert.equal(T.isSarif({ runs: [{ tool: { name: "bash" } }] }), false);
  assert.equal(T.isSarif({ version: 2, runs: [{ tool: { driver: { name: "t" } } }] }), false, "a version is a string");
  assert.equal(T.isSarif({ runs: [{ tool: { driver: { name: "t" } } }] }), true, "a version may be left out");
  // Something with `runs` that isn't SARIF is read as before: its first array, with no fabricated levels.
  assert.equal(T.readData(enc('{"runs":[{"id":1},{"id":2}]}'), "json", "x.json").table.rows.length, 2);
  const agent = T.readData(enc(JSON.stringify({ runs: [{ id: "r1", tool: { name: "bash" }, ms: 3 }] })), "json", "runs.json");
  assert.equal(agent.name, "runs");
  assert.deepEqual(agent.table.columns, ["id", "tool", "ms"]);
  assert.deepEqual(drawn(agent.table), [["r1", '{"name":"bash"}', "3"]]);
  const ci = T.readData(enc(JSON.stringify({ runs: [{ tool: { name: "jest" }, results: [{ test: "login", status: "pass" }] }] })), "json", "ci.json");
  assert.equal(ci.name, "runs");
  assert.deepEqual(ci.table.columns, ["tool", "results"]);
  assert.ok(!drawn(ci.table).flat().includes("warning"));
  // Results past the row limit are cut, and the table says so.
  const many = { runs: [{ tool: { driver: { name: "t" } }, results: Array.from({ length: 5 }, (_, i) => ({ ruleId: `R${i}` })) }] };
  assert.equal(T.sarifResults(many, 3).length, 4);
  assert.equal(T.recordsTable(T.sarifResults(many, 3), 3).truncated, true);

  // A clean scan keeps its five columns, with no rows.
  const clean = T.readData(enc(JSON.stringify({ version: "2.1.0", runs: [{ tool: { driver: { name: "semgrep" } }, results: [] }] })), "sarif", "clean.sarif");
  assert.equal(clean.name, "results");
  assert.deepEqual(clean.table.columns, ["ruleId", "level", "message", "uri", "startLine"]);
  assert.equal(clean.table.rows.length, 0);

  // `findings` wins over an earlier array, as the hub counts a scan's findings.
  const scan = { run_id: "run-cs5-002", scanned_paths: ["src", "crates"], findings: [{ id: "F-1", severity: "high" }, { id: "F-2", severity: "low" }] };
  const f = T.readData(enc(JSON.stringify(scan)), "", "Security scan run-cs5-002 · findings", "application/json");
  assert.equal(f.name, "findings");
  assert.equal(f.key, "id");
  assert.deepEqual(drawn(f.table), [["F-1", "high"], ["F-2", "low"]]);
  // A `findings` that isn't a list is passed over for the first array.
  assert.equal(T.readData(enc('{"findings":3,"items":[{"a":1}]}'), "json", "x.json").name, "items");
});

test("a SARIF result's rule is found by index or id, in the driver or an extension; a non-fail kind is level none", () => {
  const rows = (run) => T.sarifResults({ version: "2.1.0", runs: [run] }).map((r) => [r.ruleId, r.level]);
  // Semgrep-style: a ruleId and no ruleIndex, found by id.
  assert.deepEqual(
    rows({
      tool: { driver: { name: "semgrep", rules: [{ id: "py.sqli" }, { id: "py.eval", defaultConfiguration: { level: "error" } }] } },
      results: [{ ruleId: "py.eval", message: { text: "eval" } }, { ruleId: "py.unknown", message: { text: "?" } }],
    }),
    [["py.eval", "error"], ["py.unknown", "warning"]],
  );
  // CodeQL-style: the rule is an extension's (a query pack's), by rule.toolComponent.index and rule.index.
  assert.deepEqual(
    rows({
      tool: {
        driver: { name: "CodeQL", rules: [{ id: "driver-only", defaultConfiguration: { level: "note" } }] },
        extensions: [{ name: "codeql/js-queries", rules: [{ id: "js/xss", defaultConfiguration: { level: "error" } }] }],
      },
      results: [
        { ruleId: "js/xss", rule: { id: "js/xss", index: 0, toolComponent: { index: 0 } }, message: { text: "XSS" } },
        // An extension index out of range falls back to the driver's rules.
        { rule: { index: 0, toolComponent: { index: 5 } }, message: { text: "d" } },
      ],
    }),
    [["js/xss", "error"], ["driver-only", "note"]],
  );
  // A result whose kind isn't `fail` has no level of its own: `none`, whatever its rule's default.
  assert.deepEqual(
    rows({
      tool: { driver: { name: "t", rules: [{ id: "R1", defaultConfiguration: { level: "error" } }] } },
      results: [
        { ruleId: "R1", kind: "pass", message: { text: "ok" } },
        { ruleId: "R1", kind: "fail", message: { text: "bad" } },
        { ruleId: "R1", kind: "review", level: "note", message: { text: "look" } },
      ],
    }),
    [["R1", "none"], ["R1", "error"], ["R1", "note"]],
  );
});

test("a CSV known only by its text/csv type is comma or semicolon, never tab or pipe", () => {
  const enc = (s) => new TextEncoder().encode(s);
  const text = "name,note\nA,tab\there\tand\tthere\nB,pipe|a|b|c|d\n";
  const d = T.readData(enc(text), "", "Export · table", "text/csv; charset=utf-8");
  assert.equal(d.format, "csv");
  assert.deepEqual(d.table.columns, ["name", "note"]);
  assert.deepEqual(drawn(d.table), [["A", "tab\there\tand\tthere"], ["B", "pipe|a|b|c|d"]]);
  assert.equal(T.readData(enc("a;b\n1;2\n"), "", "Export", "text/csv").table.columns.length, 2, "a European spreadsheet's");
  // With no type, the text is still sniffed among all four.
  assert.equal(T.readData(enc("a\tb\n1\t2\n"), "", "Export", "").format, "tsv");
  // An extension that names its format still decides the delimiter, whatever the type.
  assert.equal(T.readData(enc("a\tb\n1\t2\n"), "tsv", "x.tsv", "text/csv").format, "tsv");
});

test("the grid's wide text columns take the room a viewport spares, last first, and only then", () => {
  assert.deepEqual(T.widenToFit([100, 320, 80], [100, 900, 80], 1000), [100, 820, 80]);
  assert.deepEqual(T.widenToFit([100, 320, 80], [100, 600, 80], 1000), [100, 600, 80], "never past what its text wants");
  assert.deepEqual(T.widenToFit([320, 320, 80], [700, 700, 80], 1000), [320, 600, 80], "the last held column first");
  assert.deepEqual(T.widenToFit([320, 320, 80], [500, 400, 80], 1200), [500, 400, 80], "then the next, while room is left");
  assert.deepEqual(T.widenToFit([320, 320, 80], [900, 400, 80], 1200), [720, 400, 80], "the room spent, no more");
  // No room, or none held: the very same widths, so a memo of them holds still.
  for (const [w, wants, room] of [[[100, 320, 80], [100, 900, 80], 400], [[100, 80], [100, 80], 1000], [[], [], 1000], [[320], [900], NaN]]) {
    assert.equal(T.widenToFit(w, wants, room), w);
  }
  const c = code("DataGridAdapter.tsx");
  assert.match(c, /widenToFit\(n\.widths, n\.wants, viewW\(\) - NUM_W\)/);
});

test("a data file's own extension beats its MIME type, and its bytes beat both", () => {
  const enc = (s) => new TextEncoder().encode(s);
  const d = T.readData(enc("a,b\n1,2\n"), "csv", "x.csv", "application/json");
  assert.equal(d.format, "csv");
  assert.deepEqual(d.table.columns, ["a", "b"]);
  assert.equal(T.sniffFormat(enc("a,b"), "csv", "application/vnd.apache.parquet"), "csv");
  assert.equal(T.sniffFormat(enc("a\tb"), "tsv", "application/json"), "tsv");
  assert.equal(T.sniffFormat(enc("{}"), "json", "text/tab-separated-values"), "json");
  const par = new Uint8Array([0x50, 0x41, 0x52, 0x31, 1, 2, 3]);
  const sqlite = enc("SQLite format 3\0rest");
  assert.equal(T.sniffFormat(par, "csv", "application/json"), "parquet");
  assert.equal(T.sniffFormat(sqlite, "", "application/json"), "sqlite");
  // A NUL in the first bytes is still binary, whatever the type says.
  assert.equal(T.sniffFormat(new Uint8Array([123, 0, 125]), "", "application/json"), "binary");
});

test("sorting is numeric where both are numbers, stable, empty last; filtering never reorders rows", () => {
  const rows = [["10", "b"], ["9", "a"], ["", "c"], ["9", "d"], ["x", "e"]];
  assert.deepEqual(T.viewOrder(rows, "", { col: 0, dir: "asc" }), [1, 3, 0, 4, 2]);
  assert.deepEqual(T.viewOrder(rows, "", { col: 0, dir: "desc" }), [4, 0, 1, 3, 2]);
  assert.deepEqual(T.viewOrder(rows, "A", null), [1]);
  assert.deepEqual(T.viewOrder(rows, "", null), [0, 1, 2, 3, 4]);
  assert.deepEqual(rows[0], ["10", "b"]);
});

test("a column of numbers is told from one of words, so the grid can stand it against its end edge", () => {
  const table = { columns: ["Region", "Orders", "Revenue", "Month", "Code", "Empty"], rows: [["Gulf", "15", "7860.00", "2026-07", "A12", ""], ["Levant", "", "-1.5e3", "2026-08", "7", ""], ["Nile", "9", ".5", "2026-09", "B3", ""]] };
  // Words, whole numbers (an empty cell aside), decimals and exponents, dates (not numbers), a mix (not numbers), nothing at all.
  assert.deepEqual(T.numericColumns(table), [false, true, true, false, false, false]);
  // Only the first rows are read: a word past the sample never changes a wide table's columns.
  const long = { columns: ["n"], rows: [...Array.from({ length: 5 }, (_, i) => [String(i)]), ["word"]] };
  assert.deepEqual(T.numericColumns(long, 5), [true]);
  assert.deepEqual(T.numericColumns(long, 6), [false]);
  assert.deepEqual(T.numericColumns({ columns: [], rows: [] }), []);
  const grid = code("DataGridAdapter.tsx");
  assert.match(grid, /data-num=\{numeric\(\)\[c\] \? "" : undefined\}/);
  assert.match(readFileSync(resolve(ADAPTERS, "adapters.css"), "utf8"), /\.dla-grid-c\[data-num\],\.dla-grid-h\[data-num\]\{justify-content:flex-end\}/);
});

test("the column window stays bounded for 2,000 columns and in range at every edge", () => {
  const widths = Array.from({ length: 2000 }, (_, i) => 72 + (i % 5) * 40);
  const edges = [0];
  for (const w of widths) edges.push(edges[edges.length - 1] + w);
  for (const left of [0, 1, 500, edges[1000], edges[2000], 1e12, -5, NaN]) {
    const c = T.visibleColumns(left, 1200, edges, 2);
    assert.ok(c.start >= 0 && c.end <= 2000 && c.start <= c.end, `left ${left}`);
    assert.ok(c.end - c.start <= Math.ceil(1200 / 72) + 1 + 4, `left ${left}: ${c.end - c.start} columns`);
  }
  // The columns drawn cover the view.
  const c = T.visibleColumns(edges[1000], 1200, edges, 0);
  assert.equal(c.start, 1000);
  assert.ok(edges[c.end] >= edges[1000] + 1200);
  assert.deepEqual(T.visibleColumns(0, 500, [0], 2), { start: 0, end: 0 });
  // Rows × columns in view: bounded however wide and long the table is.
  const rows = T.visibleWindow(28 * 100_000, 600, 28, 250_000, 8);
  assert.ok((rows.end - rows.start) * (c.end - c.start) < 1000);
});

test("the virtual window stays bounded for 10k+ rows and in range at every edge", () => {
  const total = 250_000;
  for (const top of [0, 1, 27, 28 * 5000, 28 * total, 1e12, -50, NaN]) {
    const w = T.visibleWindow(top, 600, 28, total, 8);
    assert.ok(w.start >= 0 && w.end <= total && w.start <= w.end, `top ${top}`);
    assert.ok(w.end - w.start <= Math.ceil(600 / 28) + 16, `top ${top}: ${w.end - w.start} rows`);
    assert.equal(w.offset, w.start * 28);
    assert.equal(w.height, total * 28);
  }
  assert.deepEqual(T.visibleWindow(0, 600, 28, 0), { start: 0, end: 0, offset: 0, height: 0 });
  const mid = T.visibleWindow(28 * 1000, 280, 28, total, 8);
  assert.equal(mid.start, 992);
  assert.equal(mid.end, 1018);
});

test("a row copies as tab-separated text, a short row filled out to the table's width", () => {
  assert.equal(T.rowText(["a\tb", "c\nd", "e"]), "a b\tc d\te");
  assert.equal(T.rowText(["a"], 3), "a\t\t");
  const sparse = [];
  sparse[2] = "z";
  assert.equal(T.rowText(sparse, 3), "\t\tz");
});

// ------------------------------------------------------------- selectors

const valid = (s) => assert.equal(S.checkSelector(s), null, JSON.stringify(s));
const invalid = (s) => assert.notEqual(S.checkSelector(s), null, JSON.stringify(s));

test("page selectors: 0-based, whole pages, rects clamped inside [0, 1]", () => {
  const p = S.pageSelector(0, { x: 0.9, y: -0.2, w: 0.5, h: 0.5 }, "  quoted  ");
  assert.deepEqual(p, { kind: "page", page_index: 0, rect: { x: 0.9, y: 0, w: 0.09999999999999998, h: 0.3 }, text_quote: "quoted" });
  valid(p);
  assert.equal(S.pageSelector(-3).page_index, 0);
  assert.equal(S.pageSelector(4.7).page_index, 4);
  valid({ kind: "page", page_index: 2 });
  invalid({ kind: "page", page_index: -1 });
  invalid({ kind: "page", page_index: 1.5 });
  invalid({ kind: "page", page_index: 0, rect: { x: 0.6, y: 0, w: 0.5, h: 0.1 } });
});

test("geometry selectors: drags in any direction, held to [0, 1]", () => {
  const g = S.geometrySelector(0.8, 0.9, 0.2, 1.4, "Logo");
  assert.equal(g.kind, "geometry");
  assert.ok(Math.abs(g.x - 0.2) < 1e-12 && Math.abs(g.y - 0.9) < 1e-12 && Math.abs(g.w - 0.6) < 1e-12 && Math.abs(g.h - 0.1) < 1e-12);
  assert.equal(g.label, "Logo");
  valid(g);
  const pt = S.geometrySelector(1.5, -1);
  assert.deepEqual(pt, { kind: "geometry", x: 1, y: 0, w: 0, h: 0 });
  valid(pt);
  invalid({ kind: "geometry", x: 0.5, y: 0.5, w: 0.6, h: 0 });
  invalid({ kind: "geometry", x: NaN, y: 0, w: 0, h: 0 });
  invalid({ kind: "geometry", x: -0.1, y: 0, w: 0, h: 0 });
});

test("time selectors: whole microseconds, ordered, at most 2^53 - 1", () => {
  assert.equal(S.JS_MAX_SAFE_INT, Number.MAX_SAFE_INTEGER);
  assert.deepEqual(S.timeSelector(1.5), { kind: "time", start_us: 1_500_000 });
  assert.deepEqual(S.timeSelector(3.0000004, 1.25), { kind: "time", start_us: 1_250_000, end_us: 3_000_000 });
  assert.deepEqual(S.timeSelector(2, 2), { kind: "time", start_us: 2_000_000 });
  assert.equal(S.timeSelector(-5).start_us, 0);
  assert.equal(S.timeSelector(NaN).start_us, 0);
  // A time past what a JS number holds exactly is held at the limit, never rounded past it.
  assert.equal(S.timeSelector(1e300).start_us, Number.MAX_SAFE_INTEGER);
  assert.ok(Number.isSafeInteger(S.timeSelector(123.4567891).start_us));
  const v = S.timeSelector(10, 12, { frame_index: 299.9, track_id: "v1" });
  assert.deepEqual(v, { kind: "time", start_us: 10_000_000, end_us: 12_000_000, track_id: "v1", frame_index: 299 });
  for (const s of [S.timeSelector(0), v, S.timeSelector(1e300)]) valid(s);
  invalid({ kind: "time", start_us: 5, end_us: 4 });
  invalid({ kind: "time", start_us: 1.5 });
  invalid({ kind: "time", start_us: Number.MAX_SAFE_INTEGER + 1 });
  invalid({ kind: "time", start_us: 0, frame_index: -1 });
  assert.equal(S.secondsToUs(0.000_000_4), 0);
  assert.equal(S.usToSeconds(2_500_000), 2.5);
  assert.equal(S.formatUs(3_723_004_000), "1:02:03.004");
  assert.equal(S.formatUs(61_500_000), "1:01.500");
});

test("model selectors: finite world point, non-zero normal, six-number camera", () => {
  const m = S.modelSelector([1, 2, 3], [0, 0, 1], [5, 5, 5, 0, 0, 0], "Body/Lid");
  assert.deepEqual(m, { kind: "model", world_pos: [1, 2, 3], normal: [0, 0, 1], camera: [5, 5, 5, 0, 0, 0], mesh_path: "Body/Lid" });
  valid(m);
  const bare = S.modelSelector([NaN, 1, Infinity], [0, 0, 0], [1, 2, 3, 4, 5, NaN]);
  assert.deepEqual(bare, { kind: "model", world_pos: [0, 1, 0] });
  valid(bare);
  invalid({ kind: "model", world_pos: [0, 0] });
  invalid({ kind: "model", world_pos: [0, 0, 0], normal: [0, 0, 0] });
  invalid({ kind: "model", world_pos: [0, 0, 0], camera: [1, 2, 3] });
});

test("cells selectors: A1 ranges of data rows below the header, as DL-1C reads them", () => {
  assert.deepEqual(S.cellsSelector("sales", { row: 0, col: 0 }), { kind: "cells", sheet_name: "sales", range: "A2" });
  assert.deepEqual(S.cellsSelector("sales", { row: 12, col: 5 }, { row: 3, col: 2 }), { kind: "cells", sheet_name: "sales", range: "C5:F14" });
  assert.deepEqual(S.cellsSelector("", { row: 0, col: 27 }, undefined, { header: false, valueQuote: "42" }), { kind: "cells", sheet_name: "Sheet1", range: "AB1", value_quote: "42" });
  assert.equal(S.cellsSelector("s", { row: 0, col: 16_384 }), null);
  assert.equal(S.cellsSelector("s", { row: 1_048_575, col: 0 }), null);
  for (const r of ["A1", "C14:F18", "$B$2", "B:D", "3:5", "XFD1048576"]) assert.equal(S.isA1Range(r), true, r);
  for (const r of ["", "A0", "XFE1", "A1:", "1A", "AAAA1", "A1048577", "B:3"]) assert.equal(S.isA1Range(r), false, r);
  assert.deepEqual(S.a1Bounds("C14:F18"), { r0: 13, r1: 17, c0: 2, c1: 5 });
  assert.deepEqual(S.a1Bounds("B:D"), { r0: 0, r1: 1_048_575, c0: 1, c1: 3 });
  assert.deepEqual(S.a1Bounds("3:5"), { r0: 2, r1: 4, c0: 0, c1: 16_383 });
  assert.equal(S.a1Bounds("nope"), null);
  assert.equal(S.columnName(0), "A");
  assert.equal(S.columnName(25), "Z");
  assert.equal(S.columnName(26), "AA");
  assert.equal(S.columnName(16_383), "XFD");
  assert.equal(S.columnIndex("XFD"), 16_383);
  valid(S.cellsSelector("s", { row: 3, col: 1 }));
  invalid({ kind: "cells", sheet_name: " ", range: "A1" });
  invalid({ kind: "cells", sheet_name: "s", range: "Z0" });
});

test("record selectors: a table, a primary key and a column", () => {
  assert.deepEqual(S.recordSelector("users", "u1", "name"), { kind: "record", table: "users", primary_key: "u1", column: "name" });
  assert.equal(S.recordSelector(" ", "u1"), null);
  assert.equal(S.recordSelector("t", "  "), null);
  valid(S.recordSelector("users", "#12"));
  invalid({ kind: "record", table: "t", primary_key: "" });
});

test("code selectors: 1-based, inclusive, ordered", () => {
  assert.deepEqual(S.codeSelector(9, 3, "src/a.rs", "fnv1a:00"), { kind: "code", start_line: 3, end_line: 9, path: "src/a.rs", snippet_hash: "fnv1a:00" });
  assert.deepEqual(S.codeSelector(0, 0), { kind: "code", start_line: 1, end_line: 1 });
  valid(S.codeSelector(1, 1));
  invalid({ kind: "code", start_line: 0, end_line: 1 });
  invalid({ kind: "code", start_line: 5, end_line: 4 });
  assert.match(S.snippetHash("x"), /^fnv1a:[0-9a-f]{8}$/);
  assert.equal(S.snippetHash("abc"), S.snippetHash("abc"));
  assert.notEqual(S.snippetHash("abc"), S.snippetHash("abd"));
  assert.deepEqual(D.pickLines(null, 7, true), { start: 7, end: 7 });
  assert.deepEqual(D.pickLines({ start: 7, end: 7 }, 3, true), { start: 3, end: 7 });
  assert.deepEqual(D.pickLines({ start: 3, end: 7 }, 10, false), { start: 10, end: 10 });
  assert.equal(D.linesOf("a\nb\nc\nd", 2, 3), "b\nc");
});

test("text selectors: UTF-16 offsets always span exactly the quote", () => {
  const source = "Intro 😀 café — naïve 日本語 text. café again 😀 café.";
  for (const exact of ["Intro 😀", "日本語", "naïve", "again 😀", "text."]) {
    const s = S.textSelector(exact, source);
    assert.equal(s.utf16_end - s.utf16_start, exact.length, exact);
    assert.equal(source.slice(s.utf16_start, s.utf16_end), exact);
    assert.equal(S.utf16Length(exact), exact.length);
    valid(s);
  }
  // The emoji is two UTF-16 units: offsets count units, not code points.
  const e = S.textSelector("😀", "a😀b");
  assert.deepEqual([e.utf16_start, e.utf16_end], [1, 3]);
  // Not found: a quote with no offsets, still valid.
  assert.deepEqual(S.textSelector("absent", source), { kind: "text", exact: "absent" });
  assert.equal(S.textSelector("   ", source), null);
  const ctx = S.textSelector("text.", source);
  assert.ok(ctx.prefix.length <= 32 && ctx.suffix.length <= 32);
  assert.ok(source.slice(0, ctx.utf16_start).endsWith(ctx.prefix));
  invalid({ kind: "text", exact: "abc", utf16_start: 0, utf16_end: 2 });
  invalid({ kind: "text", exact: "😀", utf16_start: 0, utf16_end: 1 });
  invalid({ kind: "text", exact: "abc", utf16_start: 0 });
  invalid({ kind: "text", exact: "" });
  invalid({ kind: "text", exact: "a", utf16_start: 0, utf16_end: 2 ** 32 });
  valid({ kind: "text", exact: "😀", utf16_start: 4, utf16_end: 6 });
});

test("a repeated phrase is placed only when its copy is known; otherwise it is the quote alone", () => {
  const source = "Net revenue rose. Later, net revenue fell. Then net revenue rose again.";
  const copies = [];
  for (let i = source.indexOf("net revenue"); i !== -1; i = source.indexOf("net revenue", i + 1)) copies.push(i);
  assert.equal(copies.length, 2);
  // Nothing to tell which: no offsets (a wrong place is worse than none), the reader's own context kept.
  const bare = S.textSelector("net revenue", source, null, { prefix: "Then ", suffix: " rose again." });
  assert.equal(bare.utf16_start, undefined);
  assert.equal(bare.utf16_end, undefined);
  assert.equal(bare.prefix, "Then ");
  assert.equal(bare.suffix, " rose again.");
  valid(bare);
  // The second copy on the page, and the source holds the same two: the second copy in the source.
  const second = S.textSelector("net revenue", source, { occurrence: 1, of: 2 });
  assert.equal(second.utf16_start, copies[1]);
  assert.equal(source.slice(second.utf16_start, second.utf16_end), "net revenue");
  assert.ok(second.prefix.endsWith("Then "));
  valid(second);
  // The page shows a different number of copies than the source holds (Markdown marks, a diagram's words): unplaced.
  assert.equal(S.textSelector("net revenue", source, { occurrence: 0, of: 3 }).utf16_start, undefined);
  // An exact offset (an outline heading's) places it only when a copy starts there.
  assert.equal(S.textSelector("net revenue", source, copies[0]).utf16_start, copies[0]);
  assert.equal(S.textSelector("net revenue", source, copies[0] + 1).utf16_start, undefined);
  // The page's own count, from what it shows.
  const page = "Net revenue rose. Later, net revenue fell. Then net revenue rose again.";
  assert.deepEqual(D.renderedOccurrence(page, "net revenue", page.lastIndexOf("net revenue")), { occurrence: 1, of: 2 });
  assert.equal(D.renderedOccurrence(page, "net revenue", 3), null);
  assert.equal(D.renderedOccurrence(page, "", 0), null);
});

test("context never cuts through a surrogate pair, and a lone surrogate is refused", () => {
  // 32 units before the quote would start on the second half of the emoji.
  const before = "😀" + "a".repeat(31);
  const s1 = S.textSelector("TARGET", `${before}TARGET`);
  assert.equal(s1.prefix, "a".repeat(31));
  assert.ok(S.wellFormed(s1.prefix));
  valid(s1);
  // 32 units after it would end on the first half.
  const s2 = S.textSelector("TARGET", `TARGET${"a".repeat(31)}😀`);
  assert.equal(s2.suffix, "a".repeat(31));
  valid(s2);
  // A whole emoji in the context is kept.
  const s3 = S.textSelector("TARGET", `x😀TARGET😀y`);
  assert.equal(s3.prefix, "x😀");
  assert.equal(s3.suffix, "😀y");
  // The reader's context is snapped too.
  const s4 = S.textSelector("q", null, null, { prefix: "😀" + "b".repeat(31), suffix: "c".repeat(31) + "😀" });
  assert.equal(s4.prefix, "b".repeat(31));
  assert.equal(s4.suffix, "c".repeat(31));
  assert.equal(S.snapStart("a😀", 2), 3);
  assert.equal(S.snapEnd("a😀", 2), 1);
  assert.equal(S.snapStart("abc", 1), 1);
  for (const t of ["\ud83d", "a\ude00b", "\ude00\ud83d"]) assert.equal(S.wellFormed(t), false, JSON.stringify(t));
  for (const t of ["", "abc", "😀", "日本語"]) assert.equal(S.wellFormed(t), true, t);
  invalid({ kind: "text", exact: "\ud83d" });
  invalid({ kind: "text", exact: "ok", prefix: "\ude00" });
  invalid({ kind: "cells", sheet_name: "s", range: "A1", value_quote: "x\ud83d" });
  assert.equal(S.textSelector("\ud83d", "a\ud83d"), null, "a broken quote is never made");
});

test("optional texts are left out rather than sent empty, as DL-1C's bounded_opt requires", () => {
  // The cases the review found: a cell of spaces, a glTF node named " ", a JSON key " ".
  assert.deepEqual(S.cellsSelector("s", { row: 0, col: 0 }, undefined, { valueQuote: " " }), { kind: "cells", sheet_name: "s", range: "A2" });
  assert.deepEqual(S.modelSelector([0, 0, 0], null, null, " "), { kind: "model", world_pos: [0, 0, 0] });
  assert.deepEqual(S.recordSelector("t", "k", " "), { kind: "record", table: "t", primary_key: "k" });
  assert.equal(S.geometrySelector(0.1, 0.1, 0.1, 0.1, "  ").label, undefined);
  assert.equal(S.timeSelector(1, null, { track_id: " " }).track_id, undefined);
  assert.deepEqual(S.codeSelector(1, 2, " ", ""), { kind: "code", start_line: 1, end_line: 2 });
  // And the guard refuses them, as the hub would.
  invalid({ kind: "cells", sheet_name: "s", range: "A1", value_quote: " " });
  invalid({ kind: "cells", sheet_id: "", sheet_name: "s", range: "A1" });
  invalid({ kind: "model", world_pos: [0, 0, 0], mesh_path: " " });
  invalid({ kind: "record", table: "t", primary_key: "k", column: "" });
  invalid({ kind: "geometry", x: 0, y: 0, w: 0, h: 0, label: " " });
  invalid({ kind: "time", start_us: 0, track_id: "" });
  invalid({ kind: "code", start_line: 1, end_line: 1, path: "" });
  invalid({ kind: "page", page_index: 0, text_quote: " " });
  invalid({ kind: "dom", css_selector: "p", xpath: "" });
  invalid({ kind: "text", exact: "a", block_id: "" });
  // Only a text range's context may be empty.
  valid({ kind: "text", exact: "a", prefix: "", suffix: "" });
});

test("only a selector the hub would take is handed on", () => {
  const got = [];
  assert.equal(S.emitIfValid({ kind: "time", start_us: 3, end_us: 1 }, (s) => got.push(s)), false);
  assert.equal(S.emitIfValid(null, (s) => got.push(s)), false);
  assert.equal(S.emitIfValid({ kind: "whole" }, (s) => got.push(s)), true);
  assert.deepEqual(got, [{ kind: "whole" }]);
});

test("mtime_ns is compared as opaque text, never as a rounded JS number", () => {
  // These differ by 1 ns but round to the same JS number.
  const a = "1765432109876543210";
  const b = "1765432109876543211";
  assert.equal(Number(a), Number(b));
  assert.equal(S.sameMtime(a, b), false);
  assert.equal(S.sameMtime(a, BigInt(a)), true);
  assert.equal(S.sameMtime(null, a), false);
  // Nowhere in the adapters is mtime_ns turned into a number.
  for (const f of readdirSync(ADAPTERS).filter((n) => /\.tsx?$/.test(n))) {
    const c = code(f);
    assert.doesNotMatch(c, /(Number|parseInt|parseFloat)\([^)]*mtime_ns/, f);
    assert.doesNotMatch(c, /[+-]\s*[\w.]*mtime_ns|mtime_ns\s*[<>]/, f);
  }
  assert.match(src("types.ts"), /mtime_ns\?: string \| bigint \| null/);
});

test("a code file's box scrolls whatever stylesheet loads last, and the keyboard reaches it; a card's never does", () => {
  const css = src("adapters.css").replace(/\/\*[\s\S]*?\*\//g, "");
  // `.pz-d{overflow:hidden}` weighs one class: the box's own rule must weigh more, never win by its place in the build.
  assert.match(css, /\.dla-code>\.dla-code-host\{flex:1;min-height:0;overflow:auto\}/);
  assert.doesNotMatch(css, /(^|\})\s*\.dla-code-host\{/);
  assert.match(css, /\.dla\[data-placement="inline"\] \.dla-code>\.dla-code-host\{overflow:hidden\}/);
  assert.match(code("CodeAndDocsAdapter.tsx"), /tabindex=\{props\.adapter\.placement === "inline" \? undefined : 0\} onKeyDown=\{sideways\}/);
});

// ----------------------------------------------------------------- safety

test("HTML previews: the app's one interactive frame, scripts alone, under a policy that loads and sends nothing", () => {
  const c = code("CodeAndDocsAdapter.tsx");
  // No frame of the adapters' own: a file's page goes to `viz/HtmlView`, whose frame gives scripts and nothing else.
  assert.equal((c.match(/<iframe/g) ?? []).length, 0);
  assert.doesNotMatch(c, /srcdoc|innerHTML|createObjectURL/, "never drawn on the app's origin");
  const frame = asEnglish(readFileSync(resolve(ADAPTERS, "../../viz/HtmlView.tsx"), "utf8"), { tr: "" }).match(/<iframe[\s\S]*?\/>/g);
  assert.equal(frame.length, 1);
  assert.match(frame[0], /sandbox="allow-scripts"\s/);
  assert.doesNotMatch(frame[0], /allow-(?!scripts)|srcdoc/);
  assert.match(frame[0], /referrerpolicy="no-referrer"/);
  // A file is handed over whole through `previewDoc`; only a page of the hub's own record goes as it is.
  assert.match(c, /const html = createMemo\(\(\) => \(props\.page \? props\.html : previewDoc\(props\.html\)\)\);/);
  assert.match(c, /to=\{null\}/, "no note and no event goes to a thread");
  // Nothing a file saves through the view is kept in the app's storage.
  assert.match(c, /persist=\{!!props\.page\}/);
  const said = Object.fromEntries(VIEW.POLICY.split("; ").map((d) => [d.split(" ")[0], d.split(" ").slice(1).join(" ")]));
  assert.equal(said["default-src"], "'none'");
  assert.equal(said["script-src"], "'unsafe-inline'", "the page's own script, none from anywhere");
  for (const k of ["connect-src", "form-action", "frame-src", "worker-src", "base-uri"]) assert.equal(said[k], "'none'", k);
  assert.doesNotMatch(VIEW.POLICY, /https?:|\*|'self'|unsafe-eval/);
  for (const f of readdirSync(ADAPTERS)) {
    // DL-4: a linked Google document's live frame is Google's own page in the person's own session, never the app's
    // origin and never a file's bytes: its one sandbox is pinned below, and it is framed only at an address rebuilt
    // from the document's id (`providerUrl.ts`). Every other adapter frames nothing that runs.
    const text = f === "ProviderAdapter.tsx" ? code(f).replace(/export const FRAME_SANDBOX = "[^"]*";/, "") : code(f);
    assert.doesNotMatch(text, /allow-scripts|allow-same-origin|allow-top-navigation|allow-popups|allow-forms/, `${f} allows nothing in a frame`);
  }
  const provider = code("ProviderAdapter.tsx");
  assert.match(provider, /export const FRAME_SANDBOX = "allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads";/);
  assert.match(provider, /return isFramableProviderUrl\(url\) \? url : null;/);
  // Sending no referrer, as every frame of the app's (the hub's address is never told to Google).
  assert.match(provider, /referrerpolicy="no-referrer"/);
  assert.equal((provider.match(/<iframe/g) ?? []).length, 1);
});

/** What a file's page is in its frame: the view's page around it (`viz/view.ts`), as the frame's host writes it. */
const framed = (html, dark = false) => VIEW.viewPage({ id: "f", html: SAFE.previewDoc(html), height: 200 }, null, "tok", dark, true);

test("a file's page: the policy is before every word of it, whatever it starts with, and one doctype is written", () => {
  const POLICY = `<meta http-equiv="Content-Security-Policy" content="${VIEW.POLICY}">`;
  for (const html of [
    "<!DOCTYPE html>\n<html lang=\"en\"><head><title>t</title></head><body>MINE</body></html>",
    "\ufeff<!doctype html><script>MINE</script>",
    "<html><head><script>MINE</script></head></html>",
    "<p>MINE</p>",
    "<!-- <head> --><!doctype html><html><head>MINE</head>",
    "<script>const s = '<head>'; MINE</script>",
    "<!doctype html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\"><html>MINE</html>",
  ]) {
    const page = framed(html);
    assert.ok(page.startsWith("<!doctype html><html data-mode="), html);
    assert.equal(page.split(POLICY).length - 1, 1, html);
    assert.ok(page.indexOf(POLICY) < page.indexOf("<script>"), "before any script");
    assert.ok(page.indexOf("<script>(() => {\n  const me = document.currentScript;", page.indexOf(POLICY)) < page.indexOf("MINE"), "the view's scripts before the page's");
    assert.ok(page.includes("MINE"));
    if (!html.startsWith("<!--")) assert.equal(page.match(/<!doctype/gi).length, 1, `one doctype: ${html}`);
  }
  assert.equal(SAFE.previewDoc("<p>a</p>"), SAFE.previewDoc("<p>a</p>"), "the same words, the same page: read again, never drawn afresh");
  // As written: nothing in the page is taken out or rewritten.
  const body = "<html><body onload=\"go()\"><a href=\"b.html\">b</a><script src=\"x.js\"></script></body></html>";
  assert.ok(SAFE.previewDoc(body).endsWith(body));
});

test("a page whose scripts are linked, not inside it, is known: its Preview would be blank", () => {
  for (const html of ['<script type="module" src="/src/main.tsx"></script>', "<SCRIPT SRC=https://cdn.example.com/a.js></SCRIPT>", '<script\n  src="app.js"></script>']) assert.equal(SAFE.linksScripts(html), true, html);
  // As generated React pages load theirs: a module's imports by address or path, or an import map.
  for (const html of [
    '<script type="module">import React from "https://esm.sh/react@19";</script>',
    "<script type=module>\nimport { a,\n  b } from './app.js'\n</script>",
    '<script type="module">import "/src/main.tsx"</script>',
    '<script type="module">export * from "../lib.js"</script>',
    '<script type="module">const m = await import("//cdn.example.com/m.js")</script>',
    '<script type="importmap">{"imports":{"react":"https://esm.sh/react"}}</script>',
    '<!-- one --><script>go()</script><script data-a="1>2" src="a.js"></script>',
    '<script/src="a.js"></script>',
    // A bare name, which only a bundler or an import map resolves: written out, minified, over lines, or as it runs.
    '<script type="module">import React from "react";</script>',
    '<script type="module">import{createRoot as r}from"react-dom/client";r(root)</script>',
    "<script type='module'>const a = 1;import 'app/styles'</script>",
    '<script type="module">\n  import React, {\n    useState,\n    useMemo,\n  } from "react";\n</script>',
    '<script type="module">/*! MIT */import * as THREE from "three"</script>',
    '<script type="module">export { h } from "preact"</script>',
    '<script type="module">export*from"lit"</script>',
    // A comment among the names, whatever marks it holds.
    '<script type="module">import {\n  Scene, // three.js scene\n  Mesh,\n} from "https://esm.sh/three"</script>',
    '<script type="module">import { a /* v1.2 */ } from "./a.js"</script>',
    '<script type="module">import {\n  a, // it\'s = here; `x`\n  b,\n} from "x"</script>',
    '<script type="module">import { a /* it\'s; a=b\n `q` */ } from "x"</script>',
    '<script type="module">const { mount } = await import("app");</script>',
    '<script type="module">const m = await import(`https://esm.sh/app`);</script>',
  ])
    assert.equal(SAFE.linksScripts(html), true, html);
  // A module with all it runs inside it, whatever words it holds.
  for (const js of [
    'const a = Array.from("abc"); go(a)',
    'root.textContent = "A note from \'Bob\'";',
    "say(`Moved from \"main\"`)",
    'const url = import.meta.url; go("a")',
    'fetch("/import"); go("a")',
    'const important = "yes"',
    'export default "a"',
    'export const from = "a"',
    'export { a }; go("b")',
    'loader.import("a")',
    'const LABELS = {\n  import: "Import CSV",\n  export: "Export CSV"\n}',
    'export { a }\nthrow "x"',
    'export { a }\n// taken from "main"\ngo()',
    '// import React from "react"\ngo()',
  ])
    assert.equal(SAFE.linksScripts(`<script type="module">${js}</script>`), false, js);
  for (const html of ["<script>const src = 1</script>", '<img src="a.png"><script>go()</script>', '<script data-src="x">1</script>', "<p>script src=</p>"]) assert.equal(SAFE.linksScripts(html), false, html);
  for (const html of ['<!-- <script src="a.js"></script> --><p>x</p>', '<script>const t = "<script src=a.js>"</script>', '<script type="module">const from = 1; go("a", from)</script>', '<script>const s = \'import x from "./a.js"\'</script>', "<scripture src=a>"]) assert.equal(SAFE.linksScripts(html), false, html);
});

test("tags, imports and comments never closed are read once, not once each: ten times the page, about ten times the CPU", () => {
  const module = (js) => `<script type="module">${js}`;
  const hostile = [
    ...["<script ", "<script>", "<!--", '<script "'].map((s) => (n) => s.repeat(n)),
    (n) => module("import ".repeat(n)),
    (n) => module(`import${" ".repeat(n)}`),
    ...["\nimport a ", "\nexport { a ", ";import{", "\n ", "import( ", "\nimport a from ", "\nimport a /* ", "\nimport a // ", "\nimport a //\n"].map((s) => (n) => module(s.repeat(n))),
    ...["from ", "/* x */ ", "// x\n", "/*", "/"].map((s) => (n) => module(`import a ${s.repeat(n)}`)),
    (n) => `<script type=${" ".repeat(n)}>`,
  ];
  assert.equal(hostile.length, 21);
  const worst = { growth: 0, ms: 0 };
  for (const text of hostile) {
    const what = JSON.stringify(text(2));
    const [small, big] = [text(40_000), text(400_000)];
    assert.equal(SAFE.linksScripts(small), false, what);
    let links;
    const { growth, ms } = growthOf(() => SAFE.linksScripts(small), () => (links = SAFE.linksScripts(big)), 50);
    assert.equal(links, false, what);
    assert.ok(growth < 50, `${what}: ten times the page takes ${growth.toFixed(1)}x the CPU`);
    assert.ok(ms < 15_000, `${what}: ${ms.toFixed(0)}ms of CPU`);
    worst.growth = Math.max(worst.growth, growth);
    worst.ms = Math.max(worst.ms, ms);
  }
  console.log(`perf: ${hostile.length} hostile pages, ten times the size at most ${worst.growth.toFixed(1)}x the CPU, the slowest ${worst.ms.toFixed(1)}ms`);
});

test("a module's imports are read from its code, never from its comments, strings or line endings", () => {
  const module = (js) => `<script type="module">${js}</script>`;
  for (const js of [
    // Windows line endings, with a comment among the names.
    'import {\r\n Scene, // the scene\r\n} from "https://esm.sh/three"',
    'import {\r\n  a, // it\'s = here; `x`\r\n  b, /* and\r\n this */\r\n} from "x"\r\n',
    '// the app\r\nimport "app"\r\n',
    'import { a, // import this one\n  b } from "x"',
    'import a from /* pinned */ "x"',
    'const m = await import(/* @vite-ignore */ "x")',
    `import {${"name as n, ".repeat(1_500)}} from "icons"`,
    // What looks like a comment, a string or a template, and is not one, hides nothing after it.
    'const u = "https://example.com"; import("x")',
    'const u = `https://${host}/a`; import("x")',
    'input.accept = "image/*"; import("x")',
    'const r = /[/*"]/; import("x")',
    'const t = s.replace(/`/g, ""); import("x")',
    'const half = a / 2; import("x"); b / 2',
    "const s = 'it\\'s'; import('x')",
    'const s = "a\\\r\nb"; import("x")',
    'const t = html`<p>${on ? html`<b>${{ a: 1 }.a}</b>` : ""} // `; import("x")',
    'const t = `${await import("x")}`',
    // A regular expression after a sign, `default` or a spread, and a division after `++`, `--` or a variable named `of`.
    'x = a + /`/.source; import("x")',
    'x = a+/`/.source; import("x")',
    'x = a - /`/.exec(s); import("x")',
    'x = -/`/.exec(s); import("x")',
    'export default /[`"]/; import("x")',
    'x = [.../`/.exec(s)]; import("x")',
    'let n = 1. / 2; const s = "/"; import("x")',
    'let n = i++ / 2; const s = "/"; import("x")',
    'let n = i-- / 2; const s = "/"; import("x")',
    'let n = of/2; const s = "/"; import("x")',
    'let n = o.default / 2; const s = "/"; import("x")',
    // Nor is a private field's name a keyword.
    ...["default", "in", "do"].map((name) => `let n = this.#${name} / 2; const s = "/"; import("x")`),
    // Every line end JavaScript has ends a comment, starts a statement, and closes a literal left open.
    ...["\r", "\u2028", "\u2029"].flatMap((end) => [
      `go() // it's${end}import("x")`,
      `// the app${end}import "app"`,
      `go()${end}import a from "x"`,
      `import { a, // one${end}  b } from "x"`,
      `x = /a${end}import("x")`,
    ]),
    "x = 'a\rimport('x')",
    'const s = "a\u2028b\u2029c"; import("x")',
    // A regular expression after `)`, `}` or a loop's `of` is read as a division: with no quote in it, nor a sign before its
    // closing `/`, nothing is lost.
    'if (a) /b/.test(c); import("x")',
    'if (a) {}\n/b/.test(c); import("x")',
    'for (const m of /b/.exec(c)) go(m); import("x")',
  ])
    assert.equal(SAFE.linksScripts(module(js)), true, js.slice(0, 80));
  for (const js of [
    '/** @type {import("three").Scene} */\nlet scene;',
    "/**\r\n * @param {import('./a.js').T} t\r\n */\r\nfunction f(t) {}",
    '// const m = await import("x")\ngo()',
    'go() // import("x")\r\n',
    '/* import("x") */ go()',
    '/*\nimport a from "x"\n*/\ngo()',
    '/* import("x")',
    "go(\"import('x')\")",
    'const t = `${a} import("x")`',
    'const t = `\nimport a from "x"\n`',
    '// import("x")\u2028go()\r// import("x")\u2029go()',
    'const s = "a\u2028import(\'x\')"',
    // A private method of that name is not the import.
    'this.#import("x")',
    // Known limits, not wanted: the same, with a backtick in it, or a sign, a keyword or an escaped `/` before its closing
    // `/`, hides the import after it (`codeOf`).
    'if (a) /`/.test(c); import("x")',
    'if (a) {}\n/`/.test(c); import("x")',
    'for (const m of /`/.exec(c)) go(m); import("x")',
    'if (a) /\\d+/.test(c); import("x")',
    'if (a) /do/.test(c); import("x")',
    'if (a) /\\//.test(c); import("x")',
  ])
    assert.equal(SAFE.linksScripts(module(js)), false, js);
  // Past 4 MiB, as read once the reader asks: answered, never thrown out of the engine's stack, and in no more than 15s of CPU.
  const big = 6 << 20;
  let worst = 0;
  const reads = (js, want, what) => {
    const page = module(js);
    let links;
    const ms = cpuMs(() => (links = SAFE.linksScripts(page)));
    assert.equal(links, want, what);
    assert.ok(ms < 15_000, `${what}: ${ms.toFixed(0)}ms of CPU`);
    worst = Math.max(worst, ms);
  };
  for (const [start, unit] of [["import a", "a"], ["import a ", "\n"], ["", "\r"], ["import", " "], ["import a //", "x"], ["import a /*", "x"], ["import a ", "//x\n"], ["import a ", "//x\r"], ["import a ", `//${"x".repeat(1_990)}\n`], ["import a ", `/*${"x".repeat(1_990)}*/`], ["import a = '", "\\'"], ["`", "${`"], ["", "=/["], ["", "+/["]])
    reads(start + unit.repeat(big / unit.length), false, JSON.stringify(start + unit.slice(0, 10)));
  reads(`const data = "${"A".repeat(big)}";\nimport("x")`, true, "an import after a long string");
  console.log(`perf: a module of 6 MiB read in at most ${worst.toFixed(0)}ms of CPU`);
});

/** `previewDoc`'s own script, run on a stand-in for the frame's window, where storage and cookies throw as an opaque origin's do. */
function pageStart({ opaque = true, htmlGround = "rgba(0, 0, 0, 0)" } = {}) {
  const heard = {};
  const said = [];
  class Element {
    constructor(o = {}) {
      Object.assign(this, o);
    }
    closest() {
      return this.sends ? this : null;
    }
    hasAttribute(k) {
      return this[k] !== undefined;
    }
    getAttribute(k) {
      return this[k] ?? null;
    }
    matches() {
      return !!this.sends;
    }
  }
  class HTMLInputElement extends Element {}
  class HTMLFormElement {
    valid = true;
    elements = [];
    hasAttribute = () => false;
    getAttribute = (k) => (k === "method" ? this.method : null) ?? null;
    closest = () => this.box ?? null;
    reportValidity() {
      return this.valid;
    }
    dispatchEvent(e) {
      said.push(e);
      return !this.stops;
    }
  }
  const style = { textContent: ":root{font:14px}" };
  const root = { dataset: { mode: "light" } };
  const throws = () => {
    throw new Error("SecurityError");
  };
  const store = { real: true };
  const window = {};
  const document = { currentScript: { remove() {} }, documentElement: root, querySelector: () => style };
  if (opaque) {
    for (const k of ["localStorage", "sessionStorage"]) Object.defineProperty(window, k, { get: throws, configurable: true });
    Object.defineProperty(document, "cookie", { get: throws, configurable: true });
  } else Object.assign(window, { localStorage: store, sessionStorage: store });
  const scope = {
    window,
    document,
    Element,
    HTMLInputElement,
    HTMLFormElement,
    SubmitEvent: class {
      constructor(type, o) {
        Object.assign(this, { type, ...o });
      }
    },
    MutationObserver: class {
      observe() {}
    },
    getComputedStyle: () => ({ backgroundImage: "none", backgroundColor: htmlGround }),
    addEventListener: (type, fn) => (heard[type] = fn),
  };
  const script = /<script>([\s\S]*?)<\/script>/.exec(SAFE.previewDoc(""))[1];
  new Function(...Object.keys(scope), script)(...Object.values(scope));
  return { window, document, heard, said, style, store, Element, HTMLInputElement, HTMLFormElement };
}

test("a file's page has storage of its own in the frame's memory, only where the browser gives none", () => {
  const { window: w, document: d } = pageStart();
  const s = w.localStorage;
  assert.equal(s.getItem("a"), null);
  s.setItem("a", 1);
  s.b = 2;
  assert.deepEqual([s.getItem("a"), s.a, s.getItem("b"), s.length, s.key(1), s.none], ["1", "1", "2", 2, "b", undefined]);
  assert.deepEqual([Object.keys(s), { ...s }, "a" in s, "z" in s], [["a", "b"], { a: "1", b: "2" }, true, false]);
  delete s.a;
  s.removeItem("b");
  assert.equal(s.length, 0);
  s.setItem("c", "3");
  assert.equal(w.sessionStorage.getItem("c"), null, "one is not the other");
  s.clear();
  assert.equal(s.getItem("c"), null);
  assert.equal((d.cookie = "a=1", d.cookie), "");
  const own = pageStart({ opaque: false });
  assert.equal(own.window.localStorage, own.store, "a browser's own is never stood in for");
});

test("a file's form says submit to its own page and is never sent; an invalid one, a plain button and one already handled say nothing", () => {
  const p = pageStart();
  const press = (o, e = {}) => {
    let held = false;
    const target = new p.Element(o);
    p.heard.click({ target, composedPath: () => [target], defaultPrevented: false, preventDefault: () => (held = true), ...e });
    return held;
  };
  const form = new p.HTMLFormElement();
  const by = { sends: true, form };
  assert.equal(press(by), true, "the browser's own submit is stopped");
  assert.deepEqual([p.said.length, p.said[0].type, p.said[0].cancelable, p.said[0].bubbles], [1, "submit", true, true]);
  assert.equal(p.said[0].submitter.form, form);
  press({ sends: false, form });
  press({ sends: true, form: null });
  press({ ...by, disabled: true });
  press(by, { defaultPrevented: true });
  form.valid = false;
  press(by);
  assert.equal(p.said.length, 1);
  form.valid = true;
  const field = new p.HTMLInputElement({ form });
  p.heard.keydown({ key: "Enter", target: field });
  assert.equal(p.said.length, 2, "Enter, in a form with no button of its own");
  form.elements = [new p.Element({ sends: true })];
  p.heard.keydown({ key: "Enter", target: field });
  assert.equal(p.said.length, 2, "with one, the browser presses it");
  form.requestSubmit();
  assert.equal(p.said.length, 3);
  // One that closes its dialog closes it, with its button's value, unless the page's own listener stopped it.
  const shut = [];
  Object.assign(form, { method: "Dialog", box: { close: (...v) => shut.push(v) } });
  press({ ...by, value: "ok" });
  press(by);
  form.stops = true;
  press(by);
  Object.assign(form, { method: "post", stops: false });
  press(by);
  assert.deepEqual(shut, [["ok"], []]);
});

test("a press on a link that leaves a file's page does nothing; one within it, one of script and one the page answers are left alone", () => {
  const p = pageStart();
  const press = (o, handled = false) => {
    let held = false;
    // The words inside the link are what is pressed.
    const link = new p.Element({ localName: "a", ...o });
    p.heard.click({ target: new p.Element({}), composedPath: () => [new p.Element({ localName: "b" }), link, {}], defaultPrevented: handled, preventDefault: () => (held = true) });
    return held;
  };
  for (const href of ["/profile", "about.html", "https://example.com/#a", "//example.com", "", "?q=1", "mailto:a@example.com", " https://example.com"]) assert.equal(press({ href }), true, href);
  assert.equal(press({ localName: "area", href: "/a" }), true);
  assert.equal(press({ "xlink:href": "https://example.com" }), true, "an SVG's link");
  for (const href of ["#pricing", "#", " #top", "javascript:void(0)", "JavaScript:go()"]) assert.equal(press({ href }), false, href);
  assert.equal(press({}), false, "an anchor with no address");
  assert.equal(press({ href: "/profile" }, true), false, "the page's own router took it");
});

test("a file's page is drawn on the browser's own defaults, its ground let go of while the page grounds its html", () => {
  const plain = pageStart();
  plain.heard.load();
  assert.equal(plain.style.textContent, ":where(html){color-scheme:light;scrollbar-width:thin;scrollbar-color:rgba(18,19,17,.22) Canvas}:where(body){background:Canvas}");
  const own = pageStart({ htmlGround: "rgb(251, 247, 240)" });
  own.heard.DOMContentLoaded();
  assert.equal(own.style.textContent, ":where(html){color-scheme:light;scrollbar-width:thin;scrollbar-color:rgba(18,19,17,.22) Canvas}");
});

test("SVG is shown only as a picture from a data: address, never blob:, never markup in the page", async () => {
  assert.deepEqual(SAFE.imagePlan("svg", ""), { via: "data", gz: false });
  assert.deepEqual(SAFE.imagePlan("SVG", "text/plain"), { via: "data", gz: false });
  assert.deepEqual(SAFE.imagePlan("svgz", ""), { via: "data", gz: true });
  assert.deepEqual(SAFE.imagePlan("png", "image/png"), { via: "url" });
  assert.equal(SAFE.imageMime("svgz", ""), "image/svg+xml");
  assert.equal(SAFE.imageMime("jpg", ""), "image/jpeg");
  const c = code("ImageAdapter.tsx");
  assert.match(c, /import \{ fileUrl \} from "\.\.\/\.\.\/md\/imageRef";/);
  assert.match(c, /setSvg\(\{ s: "ok", src: fileUrl\(bytes, SVG\) \}\)/);
  // Its plan and address as words (#38144): a record read again never wakes the SVG's read or decode.
  // Read again from the same address only when asked (`again`: Try again, a re-mint that gave it back, #38144 Minor 6).
  // Of any size where it is opened; a card's glimpse reads no more than a card does.
  assert.match(c, /useStream\(\(\) => \(via\(\) === "data" \? url\(\) : ""\), read, again\)/);
  assert.match(c, /fetchBounded\(u, untrack\(\(\) => props\.placement\) === "inline" \? CARD_MOST : Infinity, signal, onProgress\)/);
  assert.match(c, /<img[\s\S]*?src=\{u\(\)\}/);
  // No adapter ever makes a blob: address (an SVG's would carry the app's origin); rasters stream from their own.
  for (const f of readdirSync(ADAPTERS).filter((n) => /\.tsx?$/.test(n))) {
    const text = code(f);
    assert.doesNotMatch(text, /createObjectURL/, `${f} makes no blob: address`);
    assert.doesNotMatch(text, /new Blob\([^)]*(image\/svg|SVG|imageMime)/, `${f} never makes an SVG a blob`);
    assert.doesNotMatch(text, /innerHTML|outerHTML|insertAdjacentHTML|createContextualFragment|DOMParser|document\.write/, `${f} never writes markup`);
    assert.doesNotMatch(text, /<svg[^>]*>\s*\{/, `${f} never inlines an SVG it read`);
  }
  // What fileUrl makes for an SVG: data:image/svg+xml;base64,…
  const svg = new TextEncoder().encode('<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>');
  assert.equal(SAFE.isSvgBytes(svg), true);
  assert.match(IR.fileUrl(svg, SAFE.SVG), /^data:image\/svg\+xml;base64,/);
  assert.match(IR.fileUrl(new Uint8Array(SAFE.SVG_MOST + 1), SAFE.SVG), /^data:image\/svg\+xml;base64,/, "of any size, and never a blob:");
  assert.equal(SAFE.isSvgBytes(new TextEncoder().encode("<html><body>not a drawing")), false);
});

test("an .svgz is un-gzipped within svgzMost before it is looked at, never shown raw", async () => {
  const { gzipSync } = await import("node:zlib");
  const svg = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"><rect width="1" height="1"/></svg>');
  const gz = new Uint8Array(gzipSync(svg));
  assert.equal(SAFE.isGzip(gz), true);
  assert.equal(SAFE.isGzip(new Uint8Array(svg)), false);
  const out = await SAFE.gunzipBounded(gz, SAFE.svgzMost(gz.byteLength));
  assert.equal(Buffer.from(out).toString(), svg.toString());
  assert.equal(SAFE.isSvgBytes(out), true);
  // A gzip bomb: 80 MiB of zeros in some 80 KB, stopped at the bound.
  const bomb = new Uint8Array(gzipSync(Buffer.alloc(80 << 20)));
  assert.ok(bomb.byteLength < 128 << 10);
  await assert.rejects(SAFE.gunzipBounded(bomb, SAFE.svgzMost(bomb.byteLength)), /opens to more than it should/);
  const c = code("ImageAdapter.tsx");
  assert.match(c, /svgBytes\(b\.bytes, untrack\(\(\) => props\.placement\) === "inline", host\?\.unpackMost\)/);
  assert.match(c, /if \(!isSvgBytes\(bytes\)\) return setSvg/);
});

test("Mermaid is at its strictest and drawn by the app's sandboxed diagram frame", () => {
  assert.equal(SAFE.MERMAID_CONFIG.securityLevel, "stricter");
  assert.equal(SAFE.MERMAID_CONFIG.imageLabels, false);
  const c = code("CodeAndDocsAdapter.tsx");
  assert.match(c, /import \{ MermaidBlock \} from "\.\.\/\.\.\/wiki\/Mermaid";/);
  assert.doesNotMatch(c, /from "mermaid"/, "no direct, unsandboxed Mermaid in the page");
  // The frame the adapters draw by keeps its own strict setting.
  const frame = readFileSync(resolve(HERE, "../src/wiki/Mermaid.tsx"), "utf8");
  assert.match(frame, /securityLevel: "stricter"/);
  assert.match(frame, /imageLabels: false/);
  assert.doesNotMatch(frame, /securityLevel: "(strict|loose|antiscript|sandbox)"|imageLabels: true/);
  for (const f of readdirSync(ADAPTERS)) assert.doesNotMatch(code(f), /securityLevel:\s*["']loose/, f);
});

test("Markdown splits out its Mermaid diagrams and outlines its headings", () => {
  const md = "# Title\n\nWords\n\n```mermaid\ngraph TD\nA-->B\n```\n\n## Next *part*\n\n```js\n# not a heading\n```\n";
  const parts = D.splitMermaid(md);
  assert.deepEqual(
    parts.map((p) => p.t),
    ["md", "mermaid", "md"],
  );
  assert.equal(parts[1].source, "graph TD\nA-->B");
  assert.equal(md.slice(parts[1].start).startsWith("```mermaid"), true);
  assert.equal(md.slice(parts[2].start).startsWith("\n## Next"), true);
  const outline = D.markdownOutline(md);
  assert.deepEqual(
    outline.map((o) => [o.title, o.depth]),
    [
      ["Title", 1],
      ["Next part", 2],
    ],
  );
  assert.equal(outline[1].selector.kind, "text");
  assert.equal(md.slice(outline[1].selector.utf16_start, outline[1].selector.utf16_end), "Next *part*");
  // An unclosed fence runs to the end and is never drawn as a diagram.
  assert.deepEqual(
    D.splitMermaid("a\n```js\nb").map((p) => p.t),
    ["md"],
  );
  // Blank lines alone are no part of their own: an empty one between two diagrams would double the gap between them.
  const two = "\n\n```mermaid\ngraph TD\nA-->B\n```\n\n```mermaid\ngraph TD\nC-->D\n```\n\n";
  const both = D.splitMermaid(two);
  assert.deepEqual(
    both.map((p) => p.t),
    ["mermaid", "mermaid"],
  );
  assert.deepEqual(
    both.map((p) => two.slice(p.start).startsWith("```mermaid")),
    [true, true],
    "each diagram still at its own place in the file",
  );
  assert.equal(both[1].source, "graph TD\nC-->D");
  // Words between them are a part, with the blank lines around them.
  assert.deepEqual(
    D.splitMermaid("```mermaid\nA\n```\n\nand then\n\n```mermaid\nB\n```").map((p) => (p.t === "md" ? p.text : p.t)),
    ["mermaid", "\nand then\n\n", "mermaid"],
  );
});

test("the PDF worker is pdf.js's own build, bundled locally; nothing is fetched from a CDN", () => {
  const c = code("PdfAdapter.tsx");
  assert.match(c, /import\("pdfjs-dist\/build\/pdf\.worker\.min\.mjs\?worker"\)/);
  assert.match(c, /GlobalWorkerOptions\.workerPort = new w\.default\(/);
  assert.doesNotMatch(c, /workerSrc\s*=/);
  assert.doesNotMatch(c, /cMapUrl|standardFontDataUrl|wasmUrl|iccUrl/);
  // A stream address is read by range (`pdfRange.ts`): pdf.js asks its parts through a range transport, the ticket
  // minted again when it runs out mid-document (#13256 P2-4); a whole answer is given as data; nothing else is fetched.
  assert.match(c, /class ReMintablePdfRangeTransport extends p\.PDFDataRangeTransport/);
  assert.match(c, /getDocument\(\{ range: rangeTransport\(p, r, src\.total, src\.initial, .*?\), rangeChunkSize: RANGE_CHUNK, enableXfa: false, disableAutoFetch: true, disableStream: true \}\)/);
  // A whole answer is held in the shared bytes for Compare and Edit; pdf.js is handed a copy, its own to transfer.
  assert.match(c, /if \(release\) void sharedPdfBytes\.read\(held, \(\) => Promise\.resolve\(src\.data\)\)/);
  assert.match(c, /getDocument\(\{ data: src\.data\.slice\(\), enableXfa: false, disableAutoFetch: true, disableStream: true \}\)/);
  assert.match(c, /host\?\.remintFileUrl/);
  assert.doesNotMatch(c, /getDocument\(\{ url/);
  for (const f of readdirSync(ADAPTERS)) assert.doesNotMatch(code(f), /https?:\/\/(?!www\.w3\.org)/, `${f} names no remote address`);
  const pkg = JSON.parse(readFileSync(resolve(HERE, "../package.json"), "utf8"));
  assert.equal(pkg.dependencies["pdfjs-dist"], "6.5.438");
  assert.equal(pkg.dependencies.three, "0.187.0");
  assert.equal(pkg.devDependencies["@types/three"], "0.187.0");
  assert.equal(pkg.dependencies.mermaid, "13.0.0");
  assert.equal(pkg.dependencies["@pierre/highlights"], "0.7.0");
  assert.equal(pkg.dependencies["@pierre/diffs"], "1.7.3");
});

test("a PDF's Find is asked for by its glyph on a phone and wherever its row is too narrow for the field", () => {
  assert.equal(D.PDF_FIND_INLINE_MIN, 760);
  // A phone, however wide the page says it is.
  for (const w of [0, 390, 844, 1200]) assert.equal(D.pdfFindOnAsk("mobile", w), true, `a phone at ${w}`);
  // The Side Panel, a tablet upright, a side of Compare: the row's own width decides, whatever the placement.
  for (const placement of ["panel", "fullpage", "compare"]) {
    assert.equal(D.pdfFindOnAsk(placement, 480), true, `${placement} at 480`);
    assert.equal(D.pdfFindOnAsk(placement, 759), true, `${placement} at 759`);
    assert.equal(D.pdfFindOnAsk(placement, 760), false, `${placement} at 760: the field stands in the row`);
    assert.equal(D.pdfFindOnAsk(placement, 1100), false, `${placement} at 1100`);
  }
  // Not yet measured, the row is taken as narrow: the glyph's row is one line at any width, so nothing moves down once
  // the measure comes.
  assert.equal(D.pdfFindOnAsk("fullpage", 0), true);
  assert.equal(D.pdfFindOnAsk("fullpage", Number.NaN), true);
});

test("PDF pages: the canvas stays under MAX_CANVAS_PIXELS, and CSS scales it past that", () => {
  assert.equal(SAFE.MAX_CANVAS_PIXELS, 12_000_000);
  // A4 at 400% on a 3x screen: 72 MP asked, held to 12 MP.
  const w = 595 * 4;
  const h = 842 * 4;
  const s = D.canvasScale(w, h, 3, SAFE.MAX_CANVAS_PIXELS);
  assert.ok(s < 3);
  assert.ok(Math.floor(w * s) * Math.floor(h * s) <= SAFE.MAX_CANVAS_PIXELS);
  // A page that fits is drawn at the screen's full ratio.
  assert.equal(D.canvasScale(800, 1100, 2, SAFE.MAX_CANVAS_PIXELS), 2);
  assert.equal(D.canvasScale(800, 1100, NaN, SAFE.MAX_CANVAS_PIXELS), 1);
  const c = code("PdfAdapter.tsx");
  assert.match(c, /canvasScale\(vp\.width, vp\.height, Math\.min\(3, globalThis\.devicePixelRatio \|\| 1\), MAX_CANVAS_PIXELS\)/);
  // The CSS size is the page's, whatever the canvas holds.
  assert.match(c, /canvas\.style\.width = `\$\{Math\.floor\(vp\.width\)\}px`/);
  // A search of a document replaced meanwhile is dropped; a note chosen before the document opened is shown once it has.
  assert.match(c, /if \(!all \|\| untrack\(doc\) !== d\) return;/);
  assert.match(c, /\(\) => \[props\.selectedNoteId, doc\(\)\] as const/);
  assert.match(c, /shown\.cleanup\(\)/);
});

test("3D: WebGL that won't start is said plainly, and only what three.js reads is loaded", () => {
  const none = { createElement: () => ({ getContext: () => null }) };
  const throws = { createElement: () => ({ getContext: () => { throw new Error("blocked"); } }) };
  let lost = 0;
  const ok = { createElement: () => ({ getContext: (k) => (k === "webgl2" ? { getExtension: () => ({ loseContext: () => lost++ }) } : null) }) };
  assert.equal(SAFE.webglAvailable(none), false);
  assert.equal(SAFE.webglAvailable(throws), false);
  assert.equal(SAFE.webglAvailable(null), false);
  assert.equal(SAFE.webglAvailable(ok), true);
  assert.equal(lost, 1, "the probe's own context is let go");
  assert.deepEqual(SAFE.model3dState("glb", false), { s: "nowebgl" });
  for (const ext of ["glb", "gltf", "stl", "obj", "ply"]) assert.deepEqual(SAFE.model3dState(ext, true), { s: "load", format: ext });
  assert.deepEqual(SAFE.model3dState("STL", true), { s: "load", format: "stl" });
  // Never read as if it were some other file's converted copy: nothing converts CAD.
  for (const ext of ["step", "stp", "iges", "igs", "dxf"]) assert.deepEqual(SAFE.model3dState(ext, true), { s: "unsupported" }, ext);
  assert.deepEqual(SAFE.model3dState("fbx", true), { s: "unsupported" });
});

test("3D cleans up everything it made on the GPU and the size watcher", () => {
  const c = code("Model3dAdapter.tsx");
  assert.match(c, /onCleanup\(teardown\)/);
  for (const must of ["ro?.disconnect()", "controls.dispose()", "disposeTree(", "renderer.dispose()", "renderer.forceContextLoss()", "domElement.remove()", "geometry?.dispose()", "mat.dispose()", ".dispose();"]) {
    assert.ok(c.includes(must), `teardown has ${must}`);
  }
  // Loads only what the model embeds: any other address it names is refused.
  assert.match(c, /setURLModifier\(\(u\) => \(u\.startsWith\("data:"\) \|\| u\.startsWith\("blob:"\) \? u : "data:,"\)\)/);
  for (const l of ["GLTFLoader", "STLLoader", "OBJLoader", "PLYLoader", "OrbitControls"]) assert.match(c, new RegExp(`three/examples/jsm/[a-z]+/${l}\\.js`));
  // Its own bytes read here (of any size, a card's bounded; stopped on teardown) and parsed: no loader fetches the file.
  assert.match(c, /fetchBounded\(url, card \? CARD_MOST : Infinity, ctl\.signal, said\)/);
  assert.match(c, /reading\?\.abort\(\)/);
  assert.doesNotMatch(c, /loadAsync\(/);
  // Under connect-src: pictures by <img> (TextureLoader), data: buffers decoded in memory, nothing else opened.
  assert.match(c, /parser\.textureLoader = new T\.TextureLoader\(manager\)/);
  assert.match(c, /files\.load = /);
  assert.match(c, /decodeDataUri\(url, bytes\.byteLength - decoded\)/);
  // A model that didn't open lets its renderer go at once; pins are moved in place, not made again each frame.
  assert.match(c, /\.catch\(\(e: unknown\) => \{\s*said\.stop\(\);\s*if \(mine !== gen\) return;\s*teardown\(\);/);
  assert.match(c, /<For each=\{notes\(\)\}>/);
  assert.doesNotMatch(c, /setPins\(/);
});

test("data: addresses decode in memory, bounded", () => {
  const b = SAFE.decodeDataUri("data:application/octet-stream;base64,AAEC/w==", 100);
  assert.deepEqual([...b], [0, 1, 2, 255]);
  assert.deepEqual([...SAFE.decodeDataUri("data:,a%20b", 100)], [97, 32, 98]);
  assert.throws(() => SAFE.decodeDataUri(`data:;base64,${"A".repeat(400)}`, 100), /Past its bound/);
  assert.throws(() => SAFE.decodeDataUri("https://example.invalid/x.bin", 100), /Not a data/);
});

test("the data grid is virtualized both ways, filters a moment after typing, and quotes only real values", () => {
  const c = code("DataGridAdapter.tsx");
  // The deliverable's MIME type reaches the reader and the binary notice: a name with no extension reads by it.
  assert.match(c, /readData\(b\.bytes, ext\(\), props\.deliverable\.name, props\.deliverable\.media_type, \{ keepSource, start: of !== null \}\)/);
  assert.match(c, /sniffFormat\(b\.bytes\.subarray\(0, 4096\), ext\(\), props\.deliverable\.media_type\)/);
  assert.match(c, /visibleWindow\(scrollTop\(\), viewH\(\), ROW_H, order\(\)\.length\)/);
  assert.match(c, /visibleColumns\(scrollLeft\(\), Math\.max\(0, viewW\(\) - NUM_W\), edges\(\), 2\)/);
  assert.match(c, /<For each=\{shown\(\)\}>/);
  // Header and cells both draw only the columns in view.
  assert.equal((c.match(/<For each=\{shownCols\(\)\}>/g) ?? []).length, 2);
  assert.doesNotMatch(c, /<For each=\{t\(\)\.table\.rows/);
  assert.doesNotMatch(c, /<For each=\{t\(\)\.table\.columns\}>/);
  // A cell's note is looked up once (one memo), not once per attribute.
  assert.match(c, /const note = createMemo\(\(\) => noteAt\(r\(\), c\)\)/);
  assert.match(c, /setTimeout\(\(\) => setQuery\(v\), FILTER_WAIT_MS\)/);
  assert.match(c, /valueQuote: value\.trim\(\) \? value : null/);
  // Unreadable, or binary: Download, never a table view nothing makes (#57860 P2-A); a table of any size draws its rows.
  assert.doesNotMatch(c, /table view/);
  assert.doesNotMatch(c, /s === "big" \?/);
  assert.equal((c.match(/<NoticeDownload \/>/g) ?? []).length, 2);
  const shared = code("shared.tsx");
  assert.match(shared, /function DownloadButton\([^]*?class=\{props\.primary \? "dlv-btn is-primary" : "dlv-btn"\}[^>]*?aria-disabled=\{host\?\.downloading\?\.\(\) \? "true" : undefined\}/, "the page card's own busy state");
  assert.match(shared, /export function NoticeDownload\(\)[^]*?<DownloadButton primary \/>/, "the one thing to press is the filled one");
  assert.match(shared, /export function DroppedCard\([^]*?class="dlv-btn is-primary"[^\n]*>\s*Try again\s*<\/button>\s*<DownloadButton \/>/, "Try again filled, then Download");
});

test("the waveform decodes only what fits: at 8 kHz, within PCM_MOST, from the player's own duration", () => {
  assert.equal(SAFE.WAVEFORM_RATE, 8000);
  assert.equal(SAFE.waveformFits(0), false, "no duration known yet: nothing read");
  assert.equal(SAFE.waveformFits(NaN), false);
  assert.equal(SAFE.waveformFits(60), true);
  // 105 minutes of Opus (24 MiB) would be ~2.2 GB of 44.1 kHz PCM; at 8 kHz stereo it still passes 32 MiB, so: none.
  assert.equal(SAFE.waveformFits(105 * 60), false);
  const most = SAFE.PCM_MOST / (SAFE.WAVEFORM_RATE * 2 * 4);
  assert.equal(SAFE.waveformFits(most), true);
  assert.equal(SAFE.waveformFits(most + 1), false);
  const c = code("MediaAdapter.tsx");
  assert.match(c, /new Ctx\(1, 1, WAVEFORM_RATE\)/);
  assert.match(c, /waveformFits\(duration\(\)\) && \(props\.revision\?\.byte_size \?\? 0\) <= WAVEFORM_DECODE_MOST/);
  assert.doesNotMatch(c, /deliverable\.size/);
});

test("the waveform: peaks in [0, 1], plain bars when it can't be decoded, seeking held inside", () => {
  const samples = Float32Array.from({ length: 1000 }, (_, i) => Math.sin(i / 10) * (i < 500 ? 0.5 : 1.5));
  const p = D.peaksOf(samples, 10);
  assert.equal(p.length, 10);
  assert.ok(p.every((v) => v >= 0 && v <= 1));
  assert.ok(p[0] < 0.6 && p[9] === 1);
  assert.deepEqual(D.peaksOf([], 3), [0, 0, 0]);
  assert.equal(D.fallbackPeaks(5).length, 5);
  assert.equal(D.seekAt(50, 100, 10), 5);
  assert.equal(D.seekAt(-5, 100, 10), 0);
  assert.equal(D.seekAt(500, 100, 10), 10);
  assert.equal(D.seekAt(5, 0, 10), 0);
  assert.deepEqual([...D.RATES], [0.5, 0.75, 1, 1.25, 1.5, 2]);
});

// -------------------------------------------------------------- contract

test("the contract: all ten adapters and BUILTIN_MEDIA_ADAPTERS, each a full DeliverableAdapter", () => {
  const index = src("index.ts");
  const names = ["pdfAdapter", "imageAdapter", "audioAdapter", "videoAdapter", "model3dAdapter", "dataGridAdapter", "codeAdapter", "markdownAdapter", "diffAdapter", "htmlAdapter"];
  for (const n of names) assert.match(index, new RegExp(`\\b${n}\\b`), n);
  assert.match(index, /export const BUILTIN_MEDIA_ADAPTERS: readonly DeliverableAdapter\[\]/);
  const kinds = { pdfAdapter: "pdf", imageAdapter: "image", audioAdapter: "audio", videoAdapter: "video", model3dAdapter: "model3d", dataGridAdapter: "data", codeAdapter: "code", markdownAdapter: "markdown", diffAdapter: "diff", htmlAdapter: "html" };
  const all = readdirSync(ADAPTERS)
    .filter((f) => f.endsWith(".tsx"))
    .map((f) => code(f))
    .join("\n");
  for (const [n, kind] of Object.entries(kinds)) {
    const m = new RegExp(`export const ${n}: DeliverableAdapter = \\{\\s*id: "builtin\\.${kind}",\\s*kind: "${kind}",\\s*canHandle: handles\\("${kind}"\\),\\s*capabilities: \\(mime, ext\\) => capabilitiesFor\\("${kind}", mime, ext\\),\\s*Component: \\w+,\\s*\\};`).exec(all);
    assert.ok(m, `${n} is a full DeliverableAdapter of kind ${kind}`);
  }
  const types = src("types.ts");
  assert.match(types, /export type DeliverablePlacement = "inline" \| "panel" \| "fullpage" \| "compare" \| "mobile";/);
  assert.match(types, /export type SaveState = "saved" \| "saving" \| "unsaved" \| "conflict" \| "readonly" \| "proposed";/);
  assert.match(types, /export type DeliverableAdapterKind = "office" \| "pdf" \| "image" \| "audio" \| "video" \| "model3d" \| "data" \| "code" \| "markdown" \| "diff" \| "html" \| "archive";/);
  for (const k of ["cells", "text", "slide", "page", "time", "geometry", "model", "dom", "code", "record", "whole"]) assert.match(types, new RegExp(`\\{ kind: "${k}"`), k);
  for (const p of ["deliverable", "revision", "fileUrl", "placement", "theme", "dimPaper", "readOnly", "notes", "selectedNoteId", "activeSelection", "onSelectAnchor", "onNoteSelect", "onSaveStateChange", "onOutlineChange?"]) {
    assert.match(types, new RegExp(`\\n  ${p.replace("?", "\\?")}: `), p);
  }
  // Every selector an adapter makes goes through the one check first.
  for (const f of ["PdfAdapter.tsx", "ImageAdapter.tsx", "MediaAdapter.tsx", "Model3dAdapter.tsx", "DataGridAdapter.tsx", "CodeAndDocsAdapter.tsx"]) {
    const c = code(f);
    assert.doesNotMatch(c, /props(\.adapter)?\.onSelectAnchor\(/, `${f} hands selectors on only through emitIfValid`);
    assert.match(c, /emitIfValid\(/, f);
  }
});

test("nothing outside adapters/ is touched by this layer's sources", () => {
  for (const f of readdirSync(ADAPTERS).filter((n) => /\.tsx?$/.test(n))) {
    for (const m of code(f).matchAll(/from "(\.\.\/[^"]+)"/g)) {
      // DL-2C: `../localBytes` (bytes held on this device for a relay-only line) and `../hostContext` (what the surface
      // lends an adapter: a fresh address when a ticket ran out, #13256 P2-4) are the layer's own, not outside it.
      // `../../files/stream`: a long text's windows (Files Streaming Wave 2b's tested helpers), reused as they are, and only
      // by `longText.ts`: a whole file is saved by the host's own Download (`host.download`), never straight from here.
      // `../../media/nativeVideo`: the app's one way to make a `<video>` (in the live document, never a template's clone,
      // which iOS 27 draws black: waves/active #22036), shared with Review and the asks, and only by `MediaAdapter.tsx`.
      const video = f === "MediaAdapter.tsx" && m[1] === "../../media/nativeVideo";
      // DL-4: the provider's live view reads its link rules (`../providerUrl`) and the surface's adapter contract; it
      // never reaches the hub itself (the view does).
      const own = f === "ProviderAdapter.tsx" && /^\.\.\/(providerUrl|adapterContract)$/.test(m[1]);
      // #26931 (Pill PDF Engine Phase 1): the PDF editor's own controller and chrome (`../pdf/`), and only by `PdfAdapter.tsx`.
      const pdf = f === "PdfAdapter.tsx" && /^\.\.\/pdf\/(pdfEditController|PdfEditToolbar|PdfPageOverlay|PdfPageOrganizer|PdfSignaturePad|pdfSwipe)$/.test(m[1]);
      // waves/active #53101: a trackpad's pinch (`../pinch`, the layer's own: events in, a zoom out, no hub), shared by the
      // picture, the PDF and an HTML page's preview (#59658).
      const pinch = ["ImageAdapter.tsx", "PdfAdapter.tsx", "CodeAndDocsAdapter.tsx"].includes(f) && m[1] === "../pinch";
      // waves/active #59719, #61502: whether a field has the keys, the app's one reading of it (`../../shell/typing`: the
      // event's target in, yes or no out, no hub), in place of a copy of its own, by the views with keys of their own.
      const typing = ["PdfAdapter.tsx", "ImageAdapter.tsx", "MediaAdapter.tsx"].includes(f) && m[1] === "../../shell/typing";
      // waves/active #60790 (N9e): whether a finger pulls a full-screen file away now (`../../kit/pullAway`'s `pulls`: no
      // argument in, yes or no out, no hub), so a fitted picture is not panned under the same finger; the picture alone.
      const pull = f === "ImageAdapter.tsx" && m[1] === "../../kit/pullAway";
      // Inline editing (#26809): the editable adapters put Undo and Redo in the surface's own bar, as Pill Office
      // does (`../ChromeTools`); they save through `../hostContext`'s sink, never to the hub themselves.
      // (`editChrome.tsx` draws them with the bar's own `IconTool`), and a save's bytes are hashed with the app's own
      // `../sha256Stream` so the revision it makes is known by its content (`editSave.ts`).
      const bar =
        (["DataGridAdapter.tsx", "CodeAndDocsAdapter.tsx", "editChrome.tsx"].includes(f) && m[1] === "../ChromeTools") ||
        (f === "editSave.ts" && m[1] === "../sha256Stream") ||
        // Instant auto-save (#43660): the one delay every editable file saves itself after (`AUTOSAVE_MS`), the contract's.
        (f === "editSave.ts" && m[1] === "../adapterContract");
      // DL-2C follow-up R8: Compare's stepper marks its change on the main side (`../compareMark`, the layer's own pure
      // helper: the selector in view while comparing and the mark's attribute), in the code and data views.
      const mark = ["DataGridAdapter.tsx", "CodeAndDocsAdapter.tsx"].includes(f) && m[1] === "../compareMark";
      // `#38144` P2-1: the picture asks whether this browser draws HEIC, HEIF, TIFF and JPEG XL (`mayDrawHeic`, WebKit only)
      // before it mints a failed address again; `../../files/fileLinks` is pure (no imports, no side effects), and only
      // `imageDraw.ts` (the picture's pure `mayDraw`) reads it.
      // The Appearance choices (`appearance/active`, `appearance/motion`, `appearance/store`): which palette code is
      // highlighted in, whether things move and whether long lines wrap, all only read, by the code and data views.
      const looks = f === "CodeAndDocsAdapter.tsx" && /^\.\.\/\.\.\/appearance\/(active|motion|store)$/.test(m[1]);
      const heic = f === "imageDraw.ts" && m[1] === "../../files/fileLinks";
      // waves/active #41301 (M5), #61110: a web page is drawn in Preview by the app's own interactive view
      // (`viz/HtmlView`: its frame scripts-only, never the app's origin, the one the ask draws it in), named by
      // `asks/pageKind`'s view id (a page of the hub's own record) or `files/fileLinks`' (a file); only by
      // `CodeAndDocsAdapter.tsx`.
      // `../surfaceMoves`: the shared surface's count of plain re-inserts (WebKit), so the live view is drawn afresh.
      const livePage = f === "CodeAndDocsAdapter.tsx" && /^\.\.\/\.\.\/(viz\/HtmlView|asks\/pageKind|files\/fileLinks)$|^\.\.\/surfaceMoves$/.test(m[1]);
      // #38104: a Markdown document names its pictures as its notes do (`../imageNoteLabel`, pure: no state, no hub).
      const pictures = f === "CodeAndDocsAdapter.tsx" && m[1] === "../imageNoteLabel";
      // How far a read has got (`../../files/progress`, pure: no page, no line) and the one bar it is said by
      // (`../../kit/StreamProgressBar`, bytes in, a bar out, no hub): `shared.tsx` draws it for every adapter.
      const streaming = m[1] === "../../files/progress" || (f === "shared.tsx" && m[1] === "../../kit/StreamProgressBar");
      // A Markdown document marks its notes on its own words (`../textMarks`, the layer's own: the drawn text in, ranges
      // and numbers out, no hub), as Find tints its matches.
      const noted = f === "CodeAndDocsAdapter.tsx" && m[1] === "../textMarks";
      // The words, and the language spoken (`../../i18n`); what was written says its own (`../../viz/bodyLang`).
      const written = (f === "CodeAndDocsAdapter.tsx" && m[1] === "../../viz/bodyLang") || m[1].startsWith("../../i18n/");
      // A squeezed drawing is unpacked by the layer's one bounded inflater (`../library/inflate`: bytes in, bytes out, in
      // small pieces with the page let in between), which says it is past its bound with `../library/bounds`' error; no hub.
      const inflating = f === "safety.ts" && /^\.\.\/library\/(inflate|bounds)$/.test(m[1]);
      // `../office/officeFormats`: pure extension/MIME helpers (no side effects), for `deliverableExt`.
      // waves/active #65402: `../../files/textEncoding`, pure (bytes in, an encoding's name out): one byte-order mark rule for a text read
      // whole and one read a window at a time (`../../files/stream`); only by `textEdit.ts`, which the rest read it from.
      const encoding = f === "textEdit.ts" && m[1] === "../../files/textEncoding";
      const ok = f === "longText.ts"
        ? /^\.\.\/\.\.\/files\/stream$|^\.\.\/localBytes$/
        : /^\.\.\/\.\.\/(md\/(pierre|Words|imageRef)|wiki\/Mermaid)$|^\.\.\/(localBytes|hostContext|office\/officeFormats)$/;
      assert.ok(own || video || pdf || typing || pinch || pull || bar || mark || heic || looks || livePage || pictures || streaming || noted || written || inflating || encoding || ok.test(m[1]), `${f} imports ${m[1]} (read-only reuse only)`);
    }
  }
  const c = code("CodeAndDocsAdapter.tsx");
  assert.doesNotMatch(c, /streamDownload/, "no way round the host's Download");
  assert.match(c, /function wholeSaver\(host: ReturnType<typeof useDeliverableHost>\): \(\(\) => void\) \| null \{\s*const save = host\?\.download;\s*return save && !host\?\.downloadInBar\?\.\(\) \? \(\) => void save\(\) : null;\s*\}/);
  // R1-M1: Load more puts the place back only when the reader stayed put (within `SCROLL_NUDGE`, plus however much the
  // box grew as the busy bar's words took fewer lines); one who read on is never written to, not even to where the
  // window landed a frame ago. Review 2 #17786 #2: a reader who scrolled (a wheel, a finger, a press, a scroll key) while
  // the window was read is never written to either, and the listeners go once the read is done, whatever it came to.
  assert.match(c, /if \(grew && box && landed !== null && !userMoved && Math\.abs\(landed - pressed\) <= SCROLL_NUDGE \+ Math\.max\(0, landedClientH - pressedClientH\) && box\.scrollTop !== pressed\) box\.scrollTop = pressed;/);
  assert.doesNotMatch(c, /scrollTop = (keep|landed)\b/);
  assert.match(c, /const pressedClientH = box\?\.clientHeight \?\? 0;/);
  assert.match(c, /landedClientH = box\?\.clientHeight \?\? pressedClientH;/);
  for (const type of ["wheel", "touchmove", "pointerdown", "keydown"]) assert.match(c, new RegExp(`\\["${type}", moved(ByKey)?\\]`), type);
  assert.match(c, /box\?\.addEventListener\(type, on as EventListener, \{ passive: true \}\)/);
  assert.match(c, /\} finally \{\s*for \(const \[type, on\] of intents\) box\?\.removeEventListener\(type, on as EventListener\);\s*\}/);
  assert.match(c, /const SCROLL_KEYS = new Set\(\["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", " "\]\);/);
  // `#38144` Minor 5: a long text's first window that failed says Try again, never in a thread's card (its crop is
  // inert, a tap opens the file), as the picture's notice does; every Try again in this file is so guarded.
  assert.match(c, /function LongText\(props: \{[^}]*\binline: boolean \}\)/);
  assert.match(c, /action=\{props\.inline \? undefined : \{ label: "Try again", run: \(\) => props\.t\.retry\(\) \}\}/);
  assert.match(c, /<LongText [^>]*\binline=\{props\.adapter\.placement === "inline"\} \/>/);
  assert.equal((c.match(/label: "Try again"/g) ?? []).length, (c.match(/inline(?:\(\))? \? undefined : \{ label: "Try again"/g) ?? []).length, "no Try again a card could show");
});

test("a picture this browser may draw: web rasters (APNG too) everywhere; HEIC, HEIF, TIFF and JPEG XL in WebKit alone (#38144 R2)", () => {
  for (const webkit of [false, true]) {
    for (const [ext, mime] of [["png", "image/png"], ["apng", ""], ["png", "image/apng"], ["", "image/apng"], ["jpg", ""], ["webp", "image/webp"], ["avif", ""], ["gif", ""], ["svg", ""], ["", "image/svg+xml"], ["", ""], ["bin", "application/octet-stream"]]) {
      assert.equal(DRAW.mayDraw(ext, mime, webkit), true, `${ext}|${mime} (webkit ${webkit})`);
    }
    for (const [ext, mime] of [["jxl", ""], ["", "image/jxl"], ["jxl", "image/jxl"], ["jxl", "IMAGE/JXL; charset=binary"], ["heic", ""], ["", "image/heif"], ["tiff", ""], ["", "image/tiff"]]) {
      assert.equal(DRAW.mayDraw(ext, mime, webkit), webkit, `${ext}|${mime}: WebKit alone (webkit ${webkit})`);
    }
    for (const [ext, mime] of [["psd", ""], ["jp2", ""], ["exr", ""], ["dng", ""], ["", "image/x-photoshop"], ["", "image/jp2"]]) {
      assert.equal(DRAW.mayDraw(ext, mime, webkit), false, `${ext}|${mime}: no browser (webkit ${webkit})`);
    }
  }
  // The picture asks this one rule before it mints a failed address again.
  assert.match(code("ImageAdapter.tsx"), /import \{ mayDraw \} from "\.\/imageDraw";/);
});

test("text past HIGHLIGHT_MOST shows plain; diff notes sit on their line's side; choosing a note never redraws the file", () => {
  assert.equal(SAFE.TEXT_MOST, 4 << 20);
  assert.equal(SAFE.HIGHLIGHT_MOST, 2 << 20);
  const c = code("CodeAndDocsAdapter.tsx");
  assert.match(c, /const highlightable = \(text: string\): boolean => text\.length <= HIGHLIGHT_MOST;/);
  assert.ok((c.match(/fallback=\{<PlainText /g) ?? []).length >= 3, "code, Markdown and diffs fall back to plain text");
  // A Markdown document past PREVIEW_MOST opens on its Source, unless notes are anchored in its words: then Preview,
  // where they show, so a pin never opens on words it can't be seen in.
  // Both memos: the notes come back as new objects every poll, and a plain function would let the parts memo draw the
  // whole document (diagrams and all) again each time for the same answer.
  assert.match(c, /const annotated = createMemo\(\(\) => textNotes\(\)\.length > 0\);/);
  // Decided once the text is read (ER1-M1): the notes handed in are only those the Notes filter shows, so Open or
  // Resolved never flips the document between Preview and Source.
  assert.match(c, /const mode = createMemo\(\(\) => \{\s*if \(e\.text\(\) === null && !huge\(\)\) return "source";\s*if \(card\(\)\) return huge\(\) && !t\.long\(\)\?\.view \? "source" : "preview";\s*return asked\(\) \?\? \(opened \?\?= large\(\) && !annotated\(\) \? "source" : "preview"\);\s*\}\);/);
  // A card draws a large one's first part and never asks for the whole of it.
  assert.match(c, /if \(card\(\) && large\(\)\) return glimpseOf\(/);
  assert.match(c, /\(\) => huge\(\) && !card\(\) && mode\(\) === "preview" && t\.whole\(\) === null,/);
  // The extension a memo too (pre-existing P2): the record comes back as a new object every 15 s re-read, and `parts`
  // reads it, so a function would draw the Preview (diagrams and all) again each time for the same name.
  assert.match(c, /const ext = createMemo\(\(\) => deliverableExt\(props\.deliverable\)\);/);
  assert.doesNotMatch(c, /const ext = \(\) =>/);
  // Every memo `parts` reads is one: nothing it depends on changes identity on a re-read.
  const parts = /const parts = createMemo\(\(\) => \{([\s\S]*?)\n  \}\);/.exec(c)?.[1] ?? "";
  // Its words are a memo of their own: the same ones asked again never draw a long document from its first part again.
  assert.match(c, /const words = createMemo\(\(\) => \(editing\(\) \? null : doc\(\)\)\);\s*const drawnText = createMemo\(\(\) => \(mode\(\) === "preview" \? words\(\) : null\)\);/);
  assert.match(parts, /const src = drawnText\(\);/);
  assert.doesNotMatch(parts, /props\.(deliverable|notes|selectedNoteId)|\b(mode|editing|doc)\(\)/, "parts reads no record or notes directly, nor what its words are a memo of");
  // An HTML page past PREVIEW_MOST opens on its Preview, its Source plain, as a large Markdown document does (M2): never highlighted.
  assert.match(c, /<Show when=\{!large\(\)\} fallback=\{<PlainText text=\{t\.text\(\)!\} label=\{props\.deliverable\.name\} \/>\}>\s*<CodeOrPlain /);
  // The file's render effect does not depend on the notes, the chosen note, or Notes opening (`#22245` n5): Notes
  // sets the drawn view's overflow in place, its highlighting kept.
  assert.match(c, /\(\) => \[diffs\.get\(\), props\.name, props\.text, props\.adapter\.readOnly, paletteKey\(\)\] as const/);
  assert.match(c, /f\.setOptions\(\{ \.\.\.f\.options, overflow \}\);\s*f\.rerender\(\);/);
  assert.match(c, /\(\) => overflowFor\(!!props\.adapter\.notesOpen\),\s*\(overflow\) => setOverflow\?\.\(overflow\),\s*\{ defer: true \},/);
  assert.match(c, /\(\) => \[diffs\.get\(\), props\.file, props\.style, props\.adapter\.readOnly, paletteKey\(\)\] as const/);
  assert.match(c, /view\.setLineAnnotations\(m as never\[\]\);\s*view\.rerender\(\);/);
  assert.match(c, /side: diffSide\(\(props\.file as PatchFile\)\.hunks, line\)/);
  const hunks = [{ additionStart: 10, additionCount: 3, deletionStart: 10, deletionCount: 2 }, { additionStart: 40, additionCount: 1, deletionStart: 50, deletionCount: 4 }];
  assert.equal(D.diffSide(hunks, 11), "additions");
  assert.equal(D.diffSide(hunks, 52), "deletions", "a note on a removed line");
  assert.equal(D.diffSide(hunks, 99), "additions");
  assert.equal(D.diffSide(undefined, 3), "additions");
});

test("keys belong to the control that has focus; a symbol button is named by its title, a word by itself", () => {
  for (const f of ["MediaAdapter.tsx", "PdfAdapter.tsx", "ImageAdapter.tsx"]) assert.match(code(f), /if \(isControl\(e\.target\)\) return;/, f);
  // The inline player's keys (AudioView's `onKey`, `k` its play key) give way to any chord first: ⌘K is Search's.
  const media = code("MediaAdapter.tsx");
  const audioKey = media.slice(media.indexOf("const onKey = (e: KeyboardEvent) => {"), media.indexOf('case "k":'));
  assert.match(audioKey, /if \(e\.metaKey \|\| e\.ctrlKey \|\| e\.altKey\) return;\s*(?:\/\/[^\n]*\n\s*)*if \(isControl\(e\.target\)\) return;\s*switch \(e\.key\)/);
  const sh = code("shared.tsx");
  // A tool drawn as an icon is named by its label (also its tip); a word names itself; a bare symbol, by its title.
  assert.match(sh, /aria-label=\{props\.icon \? props\.label : props\.title && symbolOnly\(props\.label\) \? props\.title : undefined\}/);
  assert.match(sh, /title=\{props\.title \?\? \(props\.icon \? props\.label : undefined\)\}/);
  // No tool row of a view types a glyph for a tool any more: each is the sprite's icon, named.
  for (const f of ["MediaAdapter.tsx", "PdfAdapter.tsx", "ImageAdapter.tsx", "Model3dAdapter.tsx", "DataGridAdapter.tsx"]) assert.doesNotMatch(code(f), /<Tool label="[^\p{L}\p{N}"]+"/u, `${f}: no symbol-only tool`);
  // The inline image never traps the page's scroll: the wheel zooms only with a modifier, or full page.
  assert.match(code("ImageAdapter.tsx"), /if \(!e\.ctrlKey && !e\.metaKey && !free\) return;/);
  assert.match(code("ImageAdapter.tsx"), /useViewerSaveState\(props\);/);
});

// ------------------------------------------------------------------ sizes

/** The readers' `sizeWords` itself (`files/progress.ts`, which `shared.tsx` hands on): its source, compiled and run. */
const sizeWords = (() => {
  const fn = /export function sizeWords\(n: number\): string \{[\s\S]*?\n\}/.exec(src("../../files/progress.ts"))?.[0];
  assert.ok(fn, "sizeWords in files/progress.ts");
  assert.match(src("shared.tsx"), /export \{ sizeWords \};/);
  const js = ts.transpileModule(fn.replace(/^export /, ""), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  return new Function(`${js}; return sizeWords;`)();
})();

test("a reader says a size as a Files row does: 1 KB is 1024 bytes, one decimal under 10, the next unit at 1024", () => {
  const K = 1024;
  const M = K * K;
  const G = K * M;
  const cases = [
    [0, "0 B"],
    [812, "812 B"],
    [1023, "1023 B"],
    [K, "1 KB"],
    [1536, "1.5 KB"],
    [10 * K, "10 KB"],
    [10 * K - 1, "10 KB"],
    [256 * K, "256 KB"],
    [512 * K, "512 KB"],
    [1023 * K, "1023 KB"],
    // The boundary: never "1024 KB" (nor "1024 MB"), the next unit instead.
    [1023.5 * K, "1 MB"],
    [M - 1, "1 MB"],
    [M, "1 MB"],
    [Math.round(4.86 * M), "4.9 MB"],
    [4 * M, "4 MB"],
    [Math.round(8.83 * M), "8.8 MB"],
    [Math.round(12.3 * M), "12 MB"],
    [G - 1, "1 GB"],
    [Math.round(2.5 * G), "2.5 GB"],
    [3 * K * G, "3 TB"],
  ];
  for (const [n, want] of cases) {
    assert.equal(sizeWords(n), want, `sizeWords(${n})`);
    assert.equal(FX.bytes(n), want, `Files' bytes(${n})`);
  }
  // Word for word as a Files row, everywhere, the unit boundaries above all.
  const at = [];
  for (let e = 0; e <= 40; e++) for (const d of [-600, -513, -512, -511, -1, 0, 1, 511, 512]) at.push(Math.max(0, 2 ** e + d * (e >= 20 ? 2 ** (e - 20) : 1)));
  // A seeded generator (mulberry32), so a size that ever differs is the same size on every run.
  let seed = 0x5eed1024;
  const rand = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  for (let i = 0; i < 2000; i++) at.push(Math.floor(rand() * 2 ** (rand() * 42)));
  for (const n of at) assert.equal(sizeWords(n), FX.bytes(n), `n = ${n}`);
  // The windowed reader's own words keep their shape.
  assert.equal(`Load more (+${sizeWords(256 << 10)})`, "Load more (+256 KB)");
  assert.match(`${sizeWords(256 << 10)} / ${sizeWords(5_100_000)}`, /^256 KB \/ \d\.\d MB$/);
});

// -------------------------------------------------------------- video: Video.js 10 (#19703)

test("#19703: video plays in Video.js 10 (read lazily, interactive placements only); a glimpse keeps its bare frame", () => {
  const pkg = JSON.parse(readFileSync(resolve(HERE, "../package.json"), "utf8"));
  assert.equal(pkg.dependencies["@videojs/html"], "10.9.0", "pinned exactly, as every dependency here");
  const c = code("MediaAdapter.tsx");
  // Never a static import: the player's code is read the first time an interactive video shows.
  assert.doesNotMatch(c, /^import [^;]*"@videojs\//m);
  assert.match(c, /import\("@videojs\/html\/video\/player"\),\s*import\("@videojs\/html\/video\/skin"\),/);
  // The skin's words in Pill's ("Full screen"), registered as the player is read (#20062 M7).
  assert.match(c, /import\("@videojs\/html\/i18n"\)\.then\(\(\{ registerI18n \}\) => registerI18n\("en", PLAYER_WORDS\), \(\) => undefined\)/);
  assert.match(c, /fullscreen: \{ enter: "Enter full screen", exit: "Exit full screen" \}/);
  const video = c.slice(c.indexOf("function VideoView("), c.indexOf("export const audioAdapter"));
  const audio = c.slice(c.indexOf("function AudioView("), c.indexOf("function defineVideoJs("));
  assert.ok(video.length > 0 && audio.length > 0);
  assert.match(video, /<video-player class="dla-vjs" lang=\{playerLang\(\)\}>\s*<video-skin ref=\{\(el\) => setSkinEl\(el\)\} class="dla-vjs-skin">\s*\{media\(\)\}\s*<\/video-skin>\s*<\/video-player>/);
  // The drawn skin is dressed once (#20062 M4/M6): its container's ring inside its edge, no Video.js link in its menu.
  assert.match(video, /createEffect\(\s*\(\) => \(skin\(\) === "ok" \? skinEl\(\) : null\),/);
  assert.match(c, /const SKIN_CSS = "\.media-container:focus-visible:not\(:fullscreen\)\{outline:2px solid var\(--media-focus-ring-color,#fff\);outline-offset:-2px\}";/);
  assert.match(c, /root\.querySelector\("\.media-context-menu-about"\)/);
  assert.match(c, /if \(!skin\.shadowRoot && typeof customElements !== "undefined" && customElements\.get\("video-skin"\)\) customElements\.upgrade\(skin\);/);
  assert.match(video, /tabindex=\{!inline\(\) && skin\(\) === "ok" && !m\.failed\(\) \? "-1" : "0"\}/);
  assert.match(video, /<Show when=\{!inline\(\)\} fallback=\{media\(\)\}>/, "a glimpse is the bare <video>, no player");
  // One <video> for both, made in the live document (`media/nativeVideo.ts`, waves/active #22036: iOS 27 draws a JSX
  // template's clone black): inline on a phone, never played elsewhere (Cast, AirPlay: the address is this session's
  // ticket, Review 1 P2-2), and muted in a glimpse.
  assert.match(video, /createNativeVideo\(\{\s*\.\.\.m\.events,\s*ref: \(v\) => m\.setEl\(v\),\s*class: "dla-video",\s*src: url,\s*playsInline: true,\s*disableRemotePlayback: true,\s*muted: glimpse,/, "the glimpse is muted, and never played elsewhere");
  // A silent re-mint never shows the player's own error dialog (M3); a glimpse never shows the audio-only notice (M2).
  assert.match(c, /e\.stopImmediatePropagation\(\);\s*trial = null;/);
  assert.match(video, /<Show when=\{m\.audioOnly\(\) && !inline\(\)\}>/);
  // A field keeps every key; Caps Lock never changes a mark key (M5).
  assert.match(video, /const focused = e\.composedPath\(\)\[0\] \?\? e\.target;\s*if \(typingIn\(focused, \{ anyField: true \}\)\) return;/);
  assert.match(video, /const key = e\.key\.length === 1 \? e\.key\.toLowerCase\(\) : e\.key;/);
  assert.doesNotMatch(c, /frameIndex/, "no dead frame index (M8)");
  assert.match(video, /controls: glimpse \? undefined : \(\) => skin\(\) === "off",/, "the browser's own controls only when Video.js could not be read");
  // The hand-rolled playback chrome is gone from video; a recording keeps its own.
  for (const gone of ["dla-track", "dla-tools", "dla-rate", "Frame {", "−5s", "+5s", "<select"]) assert.ok(!video.includes(gone), `no ${gone} in VideoView`);
  for (const kept of ['class="dla-track"', 'class="dla-tools dla-transport"', "<select", 'label="Back 5 seconds"', 'label="Forward 5 seconds"']) assert.ok(audio.includes(kept), `AudioView keeps ${kept}`);
  // Its transport is icons, each named: never a typed glyph or a bare "−5s".
  for (const glyph of ['label="−5s"', 'label="+5s"', "<Tool label={m.playing()"]) assert.ok(!audio.includes(glyph), `AudioView draws no ${glyph}`);
  assert.match(audio, /<Tool icon=\{m\.playing\(\) \? "i-pause" : "i-play"\} label=\{m\.playing\(\) \? "Pause" : "Play"\} onClick=\{toggle\} \/>/);
  // The review row: interactive only, and only where notes show (`#19158`: no In, Out or Note buttons; notes are made
  // in the one Notes drawer, the playhead anchoring them while it is open).
  assert.match(video, /<Show when=\{!inline\(\) && m\.notes\(\)\.length > 0\}>\s*<div class="dla-review" role="toolbar" aria-label="Review">/);
  for (const gone of ['label="In"', 'label="Out"', 'label="Clear"', '"Note range"', "`Note at ", 'label="Note here"']) assert.ok(!c.includes(gone), `no ${gone}`);
  assert.match(c, /const annotating = \(\) => !!props\.notesOpen && !props\.readOnly && props\.placement !== "inline";/);
  // Pill's review keys go first (a capture), so `i` marks In rather than opening picture-in-picture; read-only leaves it.
  assert.match(video, /r\.addEventListener\("keydown", onKey, true\);/);
  assert.match(video, /case "i":\s*if \(props\.readOnly \|\| inline\(\)\) return;\s*setMarkIn\(m\.here\(\)\);/);
  // A mark is where the <video> is now (Video.js seeks it between time updates); a recording keeps its last time update.
  assert.match(c, /return video && m \? m\.currentTime : untrack\(time\);/);
  assert.match(c, /return `\$\{a \?\? anchorMoment\(time\(\), playing\(\)\)\}\|`;/);
  // Prevented, never stopped: Video.js passes over a prevented key, and its activity listener still hears it.
  // (`#19158`: the scrub bar's range drag is read next, ahead of the key binding.)
  assert.match(video, /default:\s*return;\s*\}\s*e\.preventDefault\(\);\s*\};\s*let scrub/);
  assert.doesNotMatch(video.slice(video.indexOf("const onKey"), video.indexOf("let root")), /stopPropagation/);
  // A re-mint carries the member's speed and sound to the fresh element (Review 1 reconciliation #20060).
  assert.match(c, /const kept = \{ rate: m\.playbackRate, muted: m\.muted, volume: m\.volume \};/);
  assert.match(c, /now\.playbackRate = kept\.rate;\s*now\.muted = kept\.muted;\s*now\.volume = kept\.volume;/);
});

test("#19703: the loading surface gives way to any sign of playing; a picture that can't be decoded is said; the re-mint is kept", () => {
  const c = code("MediaAdapter.tsx");
  const core = c.slice(c.indexOf("function useMedia("), c.indexOf("function Badge("));
  // Ready on metadata, data, can-play, play, playing, a time update, and an idle suspend.
  for (const [ev, body] of [
    ["onTimeUpdate", /setTime\(m\.currentTime\);\s*setReady\(true\);/],
    ["onLoadedMetadata", /setDuration\(lengthOf\(m\)\);\s*setReady\(true\);/],
    ["onPlay", /setPlaying\(true\);\s*setReady\(true\);/],
    ["onPlaying", /setReady\(true\);\s*pictureOf\(m\);/],
  ]) assert.match(core.slice(core.indexOf(`${ev}:`)), body, ev);
  assert.match(core, /onLoadedData: loaded,\s*onCanPlay: loaded,/);
  assert.match(core, /if \(m && m\.readyState === 0 && m\.networkState === NETWORK_IDLE\) setReady\(true\);/);
  // Audio only: data, and no picture.
  assert.match(core, /if \(!video \|\| m\.readyState < 1\) return;\s*const v = m as HTMLVideoElement;\s*setAudioOnly\(v\.videoWidth === 0 && v\.videoHeight === 0\);/);
  assert.match(c, /This browser can’t decode the video track \(audio only\)\. Download to watch externally\./);
  // The re-mint, its guard and the stale-element check, and the stream let go on cleanup: one core, both players.
  for (const kept of [/const guard = remintGuard\(\);/, /remintRearms\(\{ at: trial\.at, time, loaded: trial\.loaded, ageMs: Date\.now\(\) - trial\.mintedAt \}\)/, /guard\.take\(untrack\(view\), fast\)/, /return m === untrack\(el\) \? m : null;/, /m\.pause\(\);\s*m\.removeAttribute\("src"\);\s*m\.load\(\);/]) {
    assert.match(core, kept);
  }
  assert.match(c, /const m = useMedia\(props, false\);/);
  assert.match(c, /const m = useMedia\(props, true\);/);
});

test("#19703: the video stage is a definite box (a 200px floor), and the canvas is its area's height", () => {
  const css = readFileSync(resolve(ADAPTERS, "adapters.css"), "utf8");
  const dlv = readFileSync(resolve(ADAPTERS, "../deliverables.css"), "utf8");
  assert.match(css, /\.dla-video-stage\{position:relative;display:block;flex:1 1 0;min-height:200px;width:100%;padding:0;overflow:hidden;background:#000;border-radius:var\(--u-r-panel\);isolation:isolate;container:dla-video\/inline-size\}/);
  // On a narrow stage the audio-only notice sits under the skin's top controls (picture-in-picture, full screen).
  assert.match(css, /@container dla-video \(width < 32rem\)\{\.dla-video-audio\{top:68px\}\}/);
  assert.match(css, /\.dla-vjs\{position:absolute;inset:0;z-index:0;display:block;width:100%;height:100%\}/);
  // Under a finger the skin's buttons are 45px (2.25 scale units of 20px), on a phone's Full screen and any coarse pointer.
  assert.match(css, /\.dla\[data-placement="mobile"\] \.dla-vjs-skin\{--media-scale-unit:20px\}/);
  assert.match(css, /@media \(pointer:coarse\)\{\.dla-vjs-skin\{--media-scale-unit:20px\}\}/);
  assert.match(css, /\.dla-review-spacer\{min-height:var\(--u-tap,32px\);visibility:hidden\}/);
  // A short host scrolls the view rather than clipping the review row (#20060).
  assert.match(css, /\.dla-media-v:not\(\[data-placement="inline"\]\)\{overflow:hidden auto;overscroll-behavior:contain\}/);
  // The name gives way first, so a short "Rev 2" is never cut (#20466 m2); a long revision's pill takes at most half the
  // slot and ellipsizes, never running under Notes (visual P2-2).
  assert.match(dlv, /\.dlv-rev\{flex:none;min-width:0;[^}]*max-width:max\(50%,100% - 8em\);[^}]*overflow:hidden;text-overflow:ellipsis\}/);
  assert.match(dlv, /\.dlv-title\{flex:0 1 auto;margin:0;min-width:0;overflow:hidden;text-overflow:ellipsis;/);
  assert.match(css, /\.dla-vjs-skin\{position:absolute;inset:0;display:grid;grid-template:minmax\(0,1fr\)\/minmax\(0,1fr\);width:100%;height:100%;/);
  assert.match(css, /--media-object-fit:contain/);
  assert.match(css, /\.dla-video-stage>\.dla-media-wait\{inset:0;pointer-events:none\}/);
  assert.match(css, /\.dla-media-v\[data-placement="inline"\] \.dla-media-stage\{padding:0;min-height:132px;border-radius:0\}/);
  assert.match(dlv, /\.dlv:not\(\[data-placement=inline\]\) \.dlv-side>\.dlv-canvas\{height:100%\}/);
  assert.match(dlv, /\.dlv\[data-placement=inline\] \.dlv-canvas\{min-height:152px;max-height:440px\}/, "a card's crop keeps its own");
});

// ------------------------------------------------------------------ DL-3B Track 3B-B P2 fixes (waves/active #29545)

/**
 * One pure function of an adapter's `.tsx`, compiled on its own: `export function <name>(…) {…}`, which names nothing
 * but its arguments and the language's own (`Math`, `toLocaleString`).
 */
async function pureOf(file, name) {
  const text = src(file);
  const at = text.indexOf(`export function ${name}(`);
  assert.ok(at >= 0, `${file} exports ${name}`);
  let i = text.indexOf("{", at);
  let depth = 0;
  for (; i < text.length; i++) {
    if (text[i] === "{") depth++;
    else if (text[i] === "}" && --depth === 0) break;
  }
  const js = ts.transpileModule(text.slice(at, i + 1), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  return (await import(`data:text/javascript,${encodeURIComponent(js)}`))[name];
}

test("P2-3 (#29424): a model is framed by the narrower angle of view, whole on a phone and a tablet upright", async () => {
  const frameDistance = await pureOf("Model3dAdapter.tsx", "frameDistance");
  const FOV = 45;
  const vHalf = (FOV * Math.PI) / 360;
  // A sphere of radius r seen from d fills a cone of half-angle asin(r / d): across the screen it reaches
  // tan(α) / (tan(vHalf) · aspect) of the half-width in NDC, up and down tan(α) / tan(vHalf).
  const reach = (r, d, aspect) => {
    const t = Math.tan(Math.asin(Math.min(1, r / d)));
    return { x: t / (Math.tan(vHalf) * aspect), y: t / Math.tan(vHalf) };
  };
  for (const [what, aspect] of [["landscape 16:9", 16 / 9], ["square", 1], ["tablet upright 834×1194", 834 / 1194], ["phone 390×844", 390 / 844]]) {
    for (const r of [0.01, 1, 250]) {
      const d = frameDistance(r, FOV, aspect);
      const { x, y } = reach(r, d, aspect);
      assert.ok(x <= 1 && y <= 1, `${what}, radius ${r}: inside [-1, 1] across (${x.toFixed(3)}) and up (${y.toFixed(3)})`);
      // With room round it, never pushed farther than the tighter side needs: one side is near the pad's edge.
      assert.ok(Math.max(x, y) > 0.85, `${what}, radius ${r}: framed, not lost in the middle (${Math.max(x, y).toFixed(3)})`);
    }
    // Wide: the up-and-down angle still frames it, as it did; upright: the across one does.
    if (aspect >= 1) assert.ok(Math.abs(frameDistance(1, FOV, aspect) - 1.12 / Math.sin(vHalf)) < 1e-9, `${what}: as before, padded`);
  }
  // The old framing (the up-and-down angle alone) cut a phone's model at its sides.
  const old = 1 / Math.sin(vHalf);
  assert.ok(reach(1, old, 390 / 844).x > 1.5, "the regression: framed by height alone, the capsule overflows a phone's width");
  // A degenerate view (0 wide) still gives a finite distance.
  assert.ok(Number.isFinite(frameDistance(1, FOV, 0)) && frameDistance(1, FOV, 0) > 0);
});

test("P2-3 (#29425): Reset view frames the model again in the view's shape now; the model is framed after it is sized", () => {
  const c = code("Model3dAdapter.tsx");
  assert.match(c, /const dist = frameDistance\(b\.radius, camera\.fov, camera\.aspect\);/);
  assert.doesNotMatch(c, /Math\.sin\(\(camera\.fov \* Math\.PI\) \/ 360\)/, "never by the up-and-down angle alone");
  assert.match(c, /live\.bounds = \{ center, radius: Math\.max\(size\.length\(\) \/ 2, 1e-6\) \};\s*fit\(\);\s*frame\(\);/, "sized to its host, then framed");
  const frame = c.slice(c.indexOf("const frame = () => {"), c.indexOf("const applyWire = "));
  for (const must of ["camera.near = ", "camera.far = ", "camera.position.copy(b.center)", "camera.updateProjectionMatrix()", "controls.target.copy(b.center)", "controls.update()", "controls.saveState()", "l.draw()"]) assert.ok(frame.includes(must), `frame: ${must}`);
  const reset = c.slice(c.indexOf("const reset = () => {"), c.indexOf("const pending = () =>"));
  assert.match(reset, /if \(l\.bounds\) return frame\(\);/, "Reset view frames for the current shape, never the saved camera of the first one");
});

test("Minor (#29492): the table's readout says 1 row and 1 column, never 1 rows", async () => {
  const rowsWord = await pureOf("DataGridAdapter.tsx", "rowsWord");
  const columnsWord = await pureOf("DataGridAdapter.tsx", "columnsWord");
  assert.equal(rowsWord(1, 1), "1 row");
  assert.equal(rowsWord(0, 0), "0 rows");
  assert.equal(rowsWord(12, 12), "12 rows");
  assert.equal(rowsWord(1, 12), "1 of 12 rows");
  assert.equal(rowsWord(0, 1), "0 of 1 row");
  // Only its first rows are here: said once, of them all or of those filtered.
  assert.equal(rowsWord(12, 12, true), "First 12 rows");
  assert.equal(rowsWord(3, 12, true), "3 of first 12 rows");
  assert.equal(columnsWord(1), "1 column");
  assert.equal(columnsWord(0), "0 columns");
  assert.equal(columnsWord(7), "7 columns");
  const c = code("DataGridAdapter.tsx");
  assert.match(c, /<span>\{rowsWord\(order\(\)\.length, t\(\)\.table\.rows\.length, t\(\)\.table\.truncated\)\}<\/span>\s*<span>\{columnsWord\(t\(\)\.table\.columns\.length\)\}<\/span>/);
  assert.match(c, /const rows = total === 1 \? `[^`]* row` : `[^`]* rows`;/);
  assert.match(c, /return n === 1 \? `[^`]* column` : `[^`]* columns`;/);
  assert.doesNotMatch(c.slice(c.indexOf("const coarse = ")), /\} rows`|\} columns`/, "no count written beside a fixed plural");
});
