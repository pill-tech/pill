// [PDF · Acrobat parity, Iter 3B] Saved ink as smooth as it is drawn, the rail's Annotations, the page box, zoom keys
// and a pinch, and the form's sheet revealing its field across a zoomed page and while it rises. Checked by behaviour:
//
//   - with no page: `smoothInkStroke` (the curve `inkPath` draws, cut fine; 0, 1 and 2 points kept; at most 2,000 points
//     a stroke), `engineOps` smoothing ink and drawn signatures only, the Annotations list's rows, the zoom keys and a
//     pinch's zoom;
//   - with the prebuilt `pill-pdf-wasm`: a curved Marker stroke saved as a smooth /InkList (no corner past 25 degrees),
//     a marathon stroke within the cap, and a drawn signature saved through its smooth line;
//   - in a real headless Chrome on the Deliverable Surface built by Vite: Annotations while reading (pdf.js) and while
//     editing (chosen and deleted from the list, one Undo step), the page box (Enter, Escape, kept within the
//     document), Cmd/Ctrl +, -, 0 and 1, Ctrl+wheel held on the pointer, and a Marker stroke and a signature saved;
//   - under a finger (a phone): the sheet's Next brings a field across a page zoomed past the view, and a field opened
//     at the view's foot stands clear of the sheet once it has risen;
//   - with `PDF_SHOTS_DIR`: Desktop 1440x900, iPad landscape 1180x820 and portrait 834x1194 (finger) and Phone 390x844
//     (finger) x Dark and Light pictures of Annotations, the page box, a zoomed page and the sheet's reveal.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { inflateSync } from "node:zlib";
import { loadMany } from "./ts.mjs";
import { reportPdf } from "./pdf-fixture.mjs";
import { samplePdf } from "./pdf-fixtures.mjs";
import { pageDrawn } from "./pdf-page-drawn.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const PDFDIR = resolve(SRC, "deliverables/pdf");
const J = JSON.stringify;
const WASM = resolve(PDFDIR, "wasm/pill_pdf_wasm_bg.wasm");
const GLUE = resolve(PDFDIR, "wasm/pill_pdf_wasm.js");
const HAVE_ENGINE = existsSync(WASM);

const [O, M] = await loadMany(["deliverables/pdf/pdfObjects", "deliverables/pdf/pdfEditModel"]);

// ------------------------------------------------------------------------------------------------- geometry

/** Where a quadratic from `a` through control `c` to `b` stands at `t`. */
const quad = (a, c, b, t) => [(1 - t) ** 2 * a[0] + 2 * (1 - t) * t * c[0] + t * t * b[0], (1 - t) ** 2 * a[1] + 2 * (1 - t) * t * c[1] + t * t * b[1]];
const mid = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
/** The distance from `p` to a polyline. */
function distToLine(p, line) {
  let best = Infinity;
  for (let i = 1; i < line.length; i++) {
    const [a, b] = [line[i - 1], line[i]];
    const dx = b[0] - a[0];
    const dy = b[1] - a[1];
    const len = dx * dx + dy * dy;
    const t = len === 0 ? 0 : Math.max(0, Math.min(1, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len));
    best = Math.min(best, Math.hypot(p[0] - a[0] - t * dx, p[1] - a[1] - t * dy));
  }
  return best;
}
/** The sharpest turn between two pieces of a polyline, in degrees (a chain of chords turns at every sample). */
function sharpestTurn(line) {
  let most = 0;
  let prev = null;
  for (let i = 1; i < line.length; i++) {
    const d = [line[i][0] - line[i - 1][0], line[i][1] - line[i - 1][1]];
    if (Math.hypot(d[0], d[1]) < 1e-6) continue;
    if (prev) {
      const cos = (prev[0] * d[0] + prev[1] * d[1]) / (Math.hypot(...prev) * Math.hypot(...d));
      most = Math.max(most, (Math.acos(Math.max(-1, Math.min(1, cos))) * 180) / Math.PI);
    }
    prev = d;
  }
  return most;
}
/** A zigzag as a pointer samples a scribble: a sharp corner at every sample. */
const zigzag = (n, x0 = 100, y0 = 300, step = 30, amp = 30) => Array.from({ length: n }, (_, i) => [x0 + i * step, y0 + (i % 2 ? amp : 0)]);

/** Every text a saved PDF holds: its bytes as they are, then each stream's content (a Flate stream opened). */
function pdfTexts(bytes) {
  const b = Buffer.from(bytes);
  const raw = b.toString("latin1");
  const out = [raw];
  const re = /stream\r?\n/g;
  let m;
  while ((m = re.exec(raw))) {
    const start = m.index + m[0].length;
    const end = raw.indexOf("endstream", start);
    if (end < 0) break;
    try {
      out.push(inflateSync(b.subarray(start, end)).toString("latin1"));
    } catch {
      out.push(raw.slice(start, end));
    }
  }
  return out;
}
/** Each /InkList's strokes in a saved PDF (points in PDF space). */
function inkLists(bytes) {
  const lists = [];
  for (const text of pdfTexts(bytes))
    for (const m of text.matchAll(/\/InkList\s*\[((?:\s*\[[^\]]*\])+)\s*\]/g))
      lists.push([...m[1].matchAll(/\[([^\]]*)\]/g)].map((s) => {
        const n = s[1].trim().split(/\s+/).map(Number);
        const pts = [];
        for (let i = 0; i + 1 < n.length; i += 2) pts.push([n[i], n[i + 1]]);
        return pts;
      }));
  return lists;
}
/** How many straight and curved pieces the saved file's drawings hold (`l` and `c`). */
const pathPieces = (bytes) => pdfTexts(bytes).slice(1).reduce((n, t) => n + (t.match(/(?:^|\s)(?:l|c)(?=\s)/g)?.length ?? 0), 0);

// ------------------------------------------------------------------------------------------------- no page

describe("Iter 3B: smooth saved ink, Annotations rows, zoom keys (no page)", () => {
  test("smoothInkStroke: 0, 1 and 2 points as they are; ends kept; every point on the curve inkPath draws", () => {
    assert.deepEqual(O.smoothInkStroke([]), []);
    assert.deepEqual(O.smoothInkStroke([[10, 10]]), [[10, 10]]);
    assert.deepEqual(O.smoothInkStroke([[10, 10], [20, 30]]), [[10, 10], [20, 30]]);
    const raw = zigzag(9);
    const out = O.smoothInkStroke(raw);
    assert.deepEqual(out[0], raw[0]);
    assert.deepEqual(out.at(-1), raw.at(-1));
    assert.ok(out.length > raw.length * 3, `cut finer than the samples: ${out.length}`);
    // The curve inkPath draws (straight to the first midpoint, a quadratic through each, straight to the end), sampled
    // densely: the saved line never strays from it by more than the tolerance (and its rounding).
    const curve = [raw[0], mid(raw[0], raw[1])];
    for (let i = 1; i < raw.length - 1; i++) {
      const a = mid(raw[i - 1], raw[i]);
      const b = mid(raw[i], raw[i + 1]);
      for (let t = 0.02; t <= 1.0001; t += 0.02) curve.push(quad(a, raw[i], b, t));
    }
    curve.push(raw.at(-1));
    for (const p of curve) assert.ok(distToLine(p, out) <= 0.12, `${J(p)} is ${distToLine(p, out)} from the saved line`);
    assert.ok(sharpestTurn(raw) >= 85, "the samples turn sharply");
    assert.ok(sharpestTurn(out) < 25, `the saved line turns gently: ${sharpestTurn(out)}`);
    for (const p of out) assert.ok(p.every((v) => Math.abs(v * 100 - Math.round(v * 100)) < 1e-6), `two places: ${J(p)}`);
  });

  test("smoothInkStroke: a straight or tiny run stays a few points; a marathon stroke is walked again within 2,000", () => {
    const line = Array.from({ length: 40 }, (_, i) => [i * 3, i * 3]);
    assert.ok(O.smoothInkStroke(line).length <= line.length + 1, "nearly straight: no curve to cut");
    const tiny = [[10, 10], [10.6, 10.4], [11, 10], [11.5, 10.3]];
    assert.ok(O.smoothInkStroke(tiny).length <= tiny.length + 1, "under 2pt: no curve to cut");
    const long = Array.from({ length: 12000 }, (_, i) => [i * 0.25, 300 + 40 * Math.sin(i / 200)]);
    const out = O.smoothInkStroke(long);
    assert.equal(O.INK_MAX_POINTS, 2000);
    assert.ok(out.length <= 2000 && out.length >= 1990, `within the cap: ${out.length}`);
    assert.deepEqual(out[0], [0, 300]);
    assert.ok(Math.abs(out.at(-1)[0] - long.at(-1)[0]) < 0.01 && Math.abs(out.at(-1)[1] - long.at(-1)[1]) < 0.01, "its last point kept");
    // Walked at even steps: no gap much longer than another.
    const gaps = out.slice(1).map((p, i) => Math.hypot(p[0] - out[i][0], p[1] - out[i][1]));
    assert.ok(Math.max(...gaps) < Math.min(...gaps.filter((g) => g > 0)) * 1.2 + 0.05, "even steps");
    assert.ok(O.smoothInkStroke(long, { max: 50 }).length === 50);
  });

  test("engineOps: ink and a drawn signature go to the engine smooth; names left off; nothing else changed", () => {
    const strokes = [zigzag(5)];
    const ops = [
      { op: "ink", page: 0, strokes, width: 6, opacity: 0.4, oid: "i" },
      { op: "signature", page: 0, rect: [10, 10, 160, 60], ink: { kind: "strokes", strokes: [zigzag(6, 0, 20, 20, 30)], pad: [480, 180], width: 2.5 }, oid: "s" },
      { op: "signature", page: 0, rect: [10, 10, 160, 60], ink: { kind: "image", png_base64: "AAAA" }, oid: "t" },
      { op: "rect", page: 0, rect: [5, 5, 15, 15], oid: "r" },
      { op: "set_field", name: "n", value: "x" },
    ];
    const out = O.engineOps(ops);
    for (const o of out) assert.ok(!("oid" in o), `no name: ${J(o)}`);
    assert.deepEqual(out[0].strokes, [O.smoothInkStroke(strokes[0])]);
    assert.equal(out[0].opacity, 0.4);
    assert.deepEqual(out[1].ink.strokes, [O.smoothInkStroke(ops[1].ink.strokes[0])]);
    assert.deepEqual([out[1].ink.pad, out[1].ink.width], [[480, 180], 2.5]);
    assert.deepEqual(out[2].ink, { kind: "image", png_base64: "AAAA" });
    assert.deepEqual(out.slice(3), [{ op: "rect", page: 0, rect: [5, 5, 15, 15] }, { op: "set_field", name: "n", value: "x" }]);
    assert.deepEqual(ops[0].strokes, strokes, "the editor's own samples are left as they were");
  });

  test("Annotations rows: the file's markup and the marks placed, by page then top; links and fields never listed", () => {
    const marks = [
      { id: "9 0", page: 1, subtype: "Text", rect: [400, 170, 420, 190], contents: "Sign  by\nFriday", editable: true },
      { id: "7 0", page: 0, subtype: "Highlight", rect: [72, 72, 300, 92], contents: "Check the totals", editable: true },
      { id: "8 0", page: 0, subtype: "Link", rect: [72, 670, 200, 690], contents: null, editable: false },
      { id: "10 0", page: 2, subtype: "Square", rect: [100, 392, 200, 492], contents: null, editable: false },
    ];
    const objects = [
      { oid: "o1", page: 0, op: { op: "ink", page: 0, strokes: [[[50, 400], [90, 420]]], oid: "o1" } },
      { oid: "o2", page: 0, op: { op: "text_box", page: 0, rect: [60, 30, 200, 50], text: "Draft", oid: "o2" } },
      { oid: "o3", page: 1, op: { op: "stamp", page: 1, center: [300, 300], width: 120, text: "APPROVED", oid: "o3" } },
      { oid: "o4", page: 2, op: { op: "set_field", name: "x", value: "y", oid: "o4" } },
    ];
    const rows = M.annotationRows(objects, marks);
    assert.deepEqual(rows.map((r) => [r.page, r.kind, r.source, r.words]), [
      [0, "text", "object", "Draft"],
      [0, "highlight", "mark", "Check the totals"],
      [0, "ink", "object", ""],
      [1, "note", "mark", "Sign by Friday"],
      [1, "stamp", "object", "APPROVED"],
      [2, "shape", "mark", ""],
    ]);
    assert.deepEqual(rows.map((r) => r.deletable), [true, true, true, true, true, false], "the file's own only where the engine edits it");
    assert.deepEqual(M.annotationRows([], marks, "file").map((r) => r.deletable), [false, false, false], "read with pdf.js: nothing deleted");
    assert.deepEqual(M.annotationGroups(rows).map((g) => [g.page, g.rows.length]), [[0, 3], [1, 2], [2, 1]]);
    assert.equal(M.annotWords(`${"word ".repeat(40)}`).length, M.ANNOT_WORDS_MOST);
    assert.ok(M.annotWords(`${"word ".repeat(40)}`).endsWith("\u2026"));
    assert.equal(M.annotWords(null), "");
    assert.deepEqual(M.objectRow({ oid: "c", page: 0, op: { op: "ink", page: 0, strokes: [[[0, 0], [9, 9]]], color: [1, 0, 0], oid: "c" } }).color, [1, 0, 0], "a placed mark's colour");
    assert.deepEqual(M.markRow({ ...marks[1], color: [1, 0.85, 0.2] }, "file").color, [1, 0.85, 0.2], "a file's mark's colour, read by pdf.js");
    assert.equal("color" in M.markRow(marks[1]), false, "none where the engine gives none");
    for (const k of Object.values(M.ANNOT_KINDS)) assert.ok(k.label && k.icon, J(k));
  });

  test("zoom keys and a pinch: Cmd/Ctrl +, =, -, 0, 1; Alt or no modifier is no zoom; a pinch is smooth and bounded", () => {
    const k = (key, extra = {}) => M.zoomKey({ key, code: "", metaKey: false, ctrlKey: true, altKey: false, ...extra });
    assert.deepEqual([k("+"), k("="), k("-"), k("0"), k("1")], ["in", "in", "out", "width", "actual"]);
    assert.equal(k("=", { ctrlKey: false, metaKey: true }), "in");
    assert.equal(k("", { code: "NumpadAdd" }), "in");
    assert.equal(k("=", { ctrlKey: false }), null);
    assert.equal(k("=", { altKey: true }), null);
    assert.equal(k("2"), null);
    assert.ok(Math.abs(M.wheelZoom(1, -100) - Math.exp(0.25)) < 1e-9, "a notch in is about one step");
    assert.ok(Math.abs(M.wheelZoom(1, 100) - Math.exp(-0.25)) < 1e-9);
    assert.ok(Math.abs(M.wheelZoom(1, -3) - 1) < 0.01 && M.wheelZoom(1, -3) > 1, "a pinch's few pixels: a fraction of a percent");
    assert.equal(M.wheelZoom(1, -3, 1), M.wheelZoom(1, -48), "lines are 16px");
    assert.equal(M.wheelZoom(3.9, -100000), 4);
    assert.equal(M.wheelZoom(0.3, 100000), 0.25);
  });

  test("the craft: IME guards, a non-passive pinch, the sheet's resting top from layout, no boolean draggable", () => {
    const read = (f) => readFileSync(resolve(SRC, "deliverables", f), "utf8");
    const adapter = read("adapters/PdfAdapter.tsx");
    assert.match(adapter, /el\.addEventListener\("wheel", onWheel, \{ passive: false \}\)/);
    assert.match(adapter, /if \(!\(e\.ctrlKey \|\| e\.metaKey\) \|\| !view/, "a wheel alone scrolls");
    assert.match(adapter, /if \(e\.defaultPrevented \|\| e\.isComposing \|\| e\.keyCode === 229 \|\| typingIn\(e\.target, \{ anyField: true \}\)\) return false;/);
    assert.match(adapter, /if \(e\.isComposing \|\| e\.keyCode === 229\) return;\s*const el = e\.currentTarget as HTMLInputElement;/, "the page box's Enter is never an IME's");
    const sheet = read("pdf/PdfFormFieldSheet.tsx");
    assert.match(sheet, /return host\.getBoundingClientRect\(\)\.top \+ host\.clientTop \+ sheet\.offsetTop;/);
    assert.match(sheet, /view\.scrollLeft \+= Math\.min\(r\.right - right, r\.left - left\);/);
    assert.match(sheet, /el\.addEventListener\("animationend", risen\);/);
    assert.doesNotMatch(sheet, /sheet\.getBoundingClientRect\(\)\.top\) - FIELD_ROOM/);
    const tools = read("pdf/PdfViewTools.tsx");
    assert.match(tools, /const tabKey = \(e: KeyboardEvent\) => \{\s*if \(e\.isComposing \|\| e\.keyCode === 229\) return;/);
    for (const [f, src] of [["adapters/PdfAdapter.tsx", adapter], ["pdf/PdfFormFieldSheet.tsx", sheet], ["pdf/PdfViewTools.tsx", tools]]) assert.doesNotMatch(src, /\bdraggable=\{|\bspellcheck=\{/, f);
    const css = readFileSync(resolve(PDFDIR, "pdf-editor.css"), "utf8");
    assert.match(css, /\.pdfe-rail\[data-annots\]\{width:232px\}/);
    assert.match(css, /@media \(pointer:coarse\)\{[^@]*\.pdfe-outline-go,\.pdfe-annot-go\{min-height:44px\}\s*\.pdfe-annot-del\{width:44px;min-height:44px\}/);
    // Where the keys are is a tone, never a ring (design/no-focus-outline.css takes every one off).
    assert.match(css, /:is\(\.pdfe-outline-go,\.pdfe-annot-go\):focus-visible\{background-color:color-mix\(in srgb,var\(--u-text\) 12%,transparent\)\}/);
    assert.match(css, /\.pdfe-annot-del:focus-visible\{background-color:var\(--dlv-over,var\(--u-control\)\);color:var\(--u-text\)\}/);
  });
});

// ------------------------------------------------------------------------------------------------- the real engine

describe("pill-pdf-wasm: saved ink as smooth as drawn", { skip: !HAVE_ENGINE && "the prebuilt engine is not in the tree" }, () => {
  const engine = async () => {
    const g = await import(pathToFileURL(GLUE).href);
    g.initSync({ module: readFileSync(WASM) });
    for (const f of g.bundled_font_files()) g.add_bundled_font(f, readFileSync(resolve(PDFDIR, "wasm/fonts", f)));
    return g;
  };
  const apply = (g, bytes, ops) => g.apply_pdf_ops(bytes, J({ ops, date: "2026-12-20T10:00:00Z" }));

  test("a curved Marker stroke: an /InkList through its smooth line (no corner past 25 degrees), at 40%", async () => {
    const g = await engine();
    const raw = zigzag(9);
    const [op] = O.engineOps([{ op: "ink", page: 0, strokes: [raw], color: [0.86, 0.2, 0.18], width: 6, opacity: 0.4, oid: "m" }]);
    const saved = apply(g, samplePdf({ field: false }), [op]);
    const lists = inkLists(saved.bytes);
    assert.equal(lists.length, 1, "one ink mark");
    const [stroke] = lists[0];
    const want = O.smoothInkStroke(raw).length;
    assert.ok(stroke.length >= want - 1 && stroke.length <= want, `every smooth point saved: ${stroke.length} of ${want}`);
    assert.ok(sharpestTurn(stroke) < 25, `no chord corners: ${sharpestTurn(stroke)} degrees`);
    assert.ok(g.inspect_pdf(saved.bytes).annotations.some((a) => a.subtype === "Ink"));
  });

  test("a marathon stroke stays within the cap, and is still taken whole", async () => {
    const g = await engine();
    const long = Array.from({ length: 9000 }, (_, i) => [50 + i * 0.05, 300 + 40 * Math.sin(i / 9)]);
    const [op] = O.engineOps([{ op: "ink", page: 0, strokes: [long], width: 2, oid: "l" }]);
    assert.ok(op.strokes[0].length <= 2000);
    const [stroke] = inkLists(apply(g, samplePdf({ field: false }), [op]).bytes)[0];
    assert.ok(Math.abs(stroke.length - op.strokes[0].length) <= 1, `${stroke.length} saved of ${op.strokes[0].length}`);
  });

  test("a drawn signature: saved through its smooth line, more pieces than its samples' chords", async () => {
    const g = await engine();
    const ink = { kind: "strokes", strokes: [zigzag(7, 20, 60, 60, 70)], pad: [480, 180], width: 2.5 };
    const sig = { op: "signature", page: 0, rect: [80, 600, 260, 660], ink };
    const chords = apply(g, samplePdf({ field: false }), [sig]);
    const [smooth] = O.engineOps([{ ...sig, oid: "s" }]);
    const saved = apply(g, samplePdf({ field: false }), [smooth]);
    assert.ok(g.inspect_pdf(saved.bytes).annotations.some((a) => a.subtype === "Stamp"), "a signature mark");
    assert.ok(pathPieces(saved.bytes) > pathPieces(chords.bytes), `drawn through the curve: ${pathPieces(saved.bytes)} pieces against ${pathPieces(chords.bytes)}`);
  });
});

// ------------------------------------------------------------------------------------------------- Chrome

/**
 * A reviewed contract of three pages, each with words: on page 1 a highlight with a comment and a link (no one's mark),
 * on page 2 a sticky note, on page 3 a box.
 */
function annotPdf() {
  const words = (n) => `BT /F1 20 Tf 72 740 Td (Contract page ${n}) Tj ET BT /F1 12 Tf 72 700 Td (The totals are due on Friday.) Tj ET`;
  const stream = (s) => `<</Length ${s.length}>>stream\n${s}\nendstream`;
  const page = (contents, annots) => `<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents ${contents} 0 R/Annots[${annots}]>>`;
  const objs = [
    /* 1 */ "<</Type/Catalog/Pages 2 0 R>>",
    /* 2 */ "<</Type/Pages/Kids[4 0 R 7 0 R 10 0 R]/Count 3>>",
    /* 3 */ "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    /* 4 */ page(5, "6 0 R 13 0 R"),
    /* 5 */ stream(words(1)),
    /* 6 */ "<</Type/Annot/Subtype/Highlight/Rect[72 696 250 714]/QuadPoints[72 714 250 714 72 696 250 696]/C[1 0.85 0.2]/Contents(Check the totals)/T(Ada)/P 4 0 R>>",
    /* 7 */ page(8, "9 0 R"),
    /* 8 */ stream(words(2)),
    /* 9 */ "<</Type/Annot/Subtype/Text/Rect[400 600 420 620]/Contents(Sign by Friday)/T(Ada)/C[1 0.8 0]/P 7 0 R>>",
    /* 10 */ page(11, "12 0 R"),
    /* 11 */ stream(words(3)),
    /* 12 */ "<</Type/Annot/Subtype/Square/Rect[100 300 200 400]/C[0.9 0.1 0.1]/BS<</W 2>>/T(Ada)/P 10 0 R>>",
    /* 13 */ "<</Type/Annot/Subtype/Link/Rect[72 100 200 120]/Border[0 0 0]/A<</S/URI/URI(https://example.com/terms)>>>>",
  ];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/**
 * A tax form's first lines, as a W-9 is laid out: a 12pt business name, a row of 8pt classification boxes 4pt under it
 * (filed after it), a state chosen from a list, and a 12pt date at the page's foot.
 */
function w9Pdf() {
  const text = "BT /F1 18 Tf 72 740 Td (Request for taxpayer details) Tj ET BT /F1 9 Tf 84 689 Td (Individual) Tj ET BT /F1 9 Tf 162 689 Td (C corporation) Tj ET BT /F1 9 Tf 240 689 Td (LLC) Tj ET BT /F1 9 Tf 72 615 Td (State) Tj ET BT /F1 9 Tf 400 75 Td (Date) Tj ET";
  const stream = (s, extra = "") => `<<${extra}/Length ${s.length}>>stream\n${s}\nendstream`;
  const ap = "/AP<</N<</Yes 6 0 R/Off 7 0 R>>>>/AS/Off/V/Off";
  const box = (name, x) => `<</Type/Annot/Subtype/Widget/FT/Btn/T(${name})/Rect[${x} 688 ${x + 8} 696]/P 4 0 R/F 4${ap}>>`;
  const objs = [
    /* 1 */ "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[8 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R]/DA(/Helv 10 Tf 0 g)/DR<</Font<</Helv 3 0 R>>>>>>>>",
    /* 2 */ "<</Type/Pages/Kids[4 0 R]/Count 1>>",
    /* 3 */ "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    /* 4 */ "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R/Annots[8 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R]>>",
    /* 5 */ stream(text),
    /* 6 */ stream("0 0 0 rg 1.5 1.5 5 5 re f", "/Type/XObject/Subtype/Form/BBox[0 0 8 8]"),
    /* 7 */ stream("", "/Type/XObject/Subtype/Form/BBox[0 0 8 8]"),
    /* 8 */ "<</Type/Annot/Subtype/Widget/FT/Tx/T(business)/Rect[72 700 400 712]/P 4 0 R/DA(/Helv 10 Tf 0 g)/F 4>>",
    /* 9 */ box("individual", 72),
    /* 10 */ box("ccorp", 150),
    /* 11 */ box("llc", 228),
    /* 12 */ "<</Type/Annot/Subtype/Widget/FT/Ch/Ff 131072/T(state)/Opt[(CA)(NY)(TX)]/V()/Rect[100 600 228 612]/P 4 0 R/DA(/Helv 10 Tf 0 g)/F 4>>",
    /* 13 */ "<</Type/Annot/Subtype/Widget/FT/Tx/T(date)/Rect[430 60 540 72]/P 4 0 R/DA(/Helv 10 Tf 0 g)/F 4>>",
  ];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/** A one-page letter, with a sticky note on it (`note`) or with no marks at all. */
function onePagePdf(note) {
  const words = "BT /F1 20 Tf 72 740 Td (Engagement letter) Tj ET BT /F1 12 Tf 72 700 Td (Please initial each paragraph.) Tj ET";
  const objs = [
    /* 1 */ "<</Type/Catalog/Pages 2 0 R>>",
    /* 2 */ "<</Type/Pages/Kids[4 0 R]/Count 1>>",
    /* 3 */ "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    /* 4 */ `<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R${note ? "/Annots[6 0 R]" : ""}>>`,
    /* 5 */ `<</Length ${words.length}>>stream\n${words}\nendstream`,
    ...(note ? ["<</Type/Annot/Subtype/Text/Rect[400 690 420 710]/Contents(Initial here)/T(Ada)/C[1 0.8 0]/P 4 0 R>>"] : []),
  ];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/** The files the harness serves. */
const FILES = {
  "/f/annotated.pdf": annotPdf(),
  "/f/one-note.pdf": onePagePdf(true),
  "/f/one-plain.pdf": onePagePdf(false),
  "/f/w9.pdf": w9Pdf(),
  "/f/report.pdf": new Uint8Array(reportPdf({ pages: 5, pad: 64, title: "Quarterly report" })),
};

const COARSE_FLAGS = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

async function openChrome(url, flags = []) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1440,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), ...flags, "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  const requests = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
    if (m.method === "Network.requestWillBeSent") requests.push(m.params.request.url);
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  await send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }).catch(() => {});
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Page.enable", {}, sessionId);
  await send("Network.enable", {}, sessionId);
  let viewport = { width: 1440, height: 900 };
  const size = async (width, height, touch = false) => {
    viewport = { width, height };
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: touch && width < 600 }, sessionId);
    await send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false }, sessionId);
  };
  await size(1440, 900);
  await send("Page.navigate", { url }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 20_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  const mouse = (type, x, y, extra = {}) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", ...extra }, sessionId);
  const drag = async (points) => {
    const [first, ...rest] = points;
    await mouse("mouseMoved", first.x, first.y, { button: "none" });
    await mouse("mousePressed", first.x, first.y, { buttons: 1, clickCount: 1 });
    for (const p of rest) await mouse("mouseMoved", p.x, p.y, { buttons: 1 });
    const last = rest.at(-1) ?? first;
    await mouse("mouseReleased", last.x, last.y, { buttons: 0, clickCount: 1 });
  };
  const click = (p) => drag([p]);
  /** A press held: pressed, moved, and let go as separate steps (keys between them). */
  const press = async (p) => {
    await mouse("mouseMoved", p.x, p.y, { button: "none" });
    await mouse("mousePressed", p.x, p.y, { buttons: 1, clickCount: 1 });
  };
  const moveTo = (p) => mouse("mouseMoved", p.x, p.y, { buttons: 1 });
  const release = (p) => mouse("mouseReleased", p.x, p.y, { buttons: 0, clickCount: 1 });
  // A key as a keyboard sends it: its code too, so Enter or Space on a button presses it as a real key does.
  const CODES = { Enter: [13, "\r"], " ": [32, " "], Escape: [27], Delete: [46], Backspace: [8], ArrowDown: [40], ArrowUp: [38], ArrowLeft: [37], ArrowRight: [39], Home: [36], End: [35], Tab: [9] };
  const key = async (k, modifiers = 0) => {
    const [vk, text] = CODES[k] ?? [];
    const extra = vk ? { windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, code: k === " " ? "Space" : k } : {};
    await send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: k, modifiers, ...extra, ...(text ? { text } : {}) }, sessionId);
    await send("Input.dispatchKeyEvent", { type: "keyUp", key: k, modifiers, ...extra }, sessionId);
  };
  const type = (text) => send("Input.insertText", { text }, sessionId);
  const shot = async (path) => {
    const g = await send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: viewport.width, height: viewport.height, scale: 1 } }, sessionId);
    writeFileSync(path, Buffer.from(g.data, "base64"));
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  /** A finger's drag through `points` (touch events, as a phone sends them; touch emulation on). */
  const touchDrag = async (points) => {
    const [first, ...rest] = points;
    await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: first.x, y: first.y }] }, sessionId);
    for (const p of rest) {
      await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: p.x, y: p.y }] }, sessionId);
      await new Promise((r) => setTimeout(r, 16));
    }
    await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }, sessionId);
  };
  /** The mouse moved with no button held: what it is over is pointed at (hover). */
  const hover = (p) => mouse("mouseMoved", p.x, p.y, { button: "none" });
  /** A wheel turned (or a trackpad pinched: Chrome sends a pinch as a wheel with Ctrl held) at `p`. */
  const wheel = (p, deltaY, modifiers = 0) => send("Input.dispatchMouseEvent", { type: "mouseWheel", x: p.x, y: p.y, deltaX: 0, deltaY, modifiers, button: "none" }, sessionId);
  return { run, until, drag, click, press, moveTo, release, hover, wheel, touchDrag, key, type, shot, size, close, said, requests };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { pdfAdapter } from ${J(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};
import sprite from ${J(`${resolve(SRC, "design/sprite.svg")}?raw`)};
// Last, as main.tsx loads it: the app draws no focus rings (the pictures show what a person sees).
import ${J(resolve(SRC, "design/no-focus-outline.css"))};

const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_a" };

function mount(o: any) {
  const el = document.createElement("div");
  el.className = "t-shot";
  el.style.cssText = "position:fixed;inset:0;display:flex;justify-content:flex-end;background:var(--u-ground);color:var(--u-text)";
  if (o.thread) el.innerHTML = '<div style="flex:1;min-width:0;padding:24px;color:var(--u-text-2);font:var(--u-t-ui)">Thread · Supplier contract</div>';
  const host = document.createElement("div");
  host.style.cssText = "display:grid;min-width:0;height:100%;" + (o.width ? "width:" + o.width + "px;flex:none;border-left:1px solid var(--u-line);" : "flex:1;");
  if (o.dialog) {
    // As DeliverableOverlay stands the surface: a modal dialog around it, and an Escape on the document that honours
    // defaultPrevented (PinFrame's contract), counted when it fires.
    const box = document.createElement("div");
    box.setAttribute("role", "dialog");
    box.setAttribute("aria-modal", "true");
    box.style.cssText = "display:grid;min-width:0;height:100%;flex:1";
    box.append(host);
    el.append(box);
    (window as any).__wrapEsc = 0;
    const esc = (e: KeyboardEvent) => e.key === "Escape" && !e.defaultPrevented && ((window as any).__wrapEsc += 1);
    document.addEventListener("keydown", esc);
    el.addEventListener("pill-dispose", () => document.removeEventListener("keydown", esc));
  } else el.append(host);
  document.body.append(el);
  const d = { id: "del_pdf", name: "Supplier contract.pdf", media_type: "application/pdf", source: { kind: "artifact", attachment: "att_p" }, scope: "owner", revision_count: 2, head_revision: "rev_2", thread: "thr_a", archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_2", deliverable: "del_pdf", seq: 2, state: "committed", parents: ["rev_1"], actor: AGENT, summary: "Drafted", created_at: 0, byte_size: 1000 };
  const r1 = { id: "rev_1", deliverable: "del_pdf", seq: 1, state: "committed", parents: [], actor: AGENT, summary: "First draft", created_at: 0, byte_size: 900 };
  const log = { saved: [] as any[] };
  const saveSink = {
    save: async (blob: Blob, info: any) => {
      const b = new Uint8Array(await blob.arrayBuffer());
      let s = "";
      for (let i = 0; i < b.length; i++) s += String.fromCharCode(b[i]);
      log.saved.push({ b64: btoa(s), info });
      return { version: "rev_" + (2 + log.saved.length) };
    },
  };
  // The records as signals: \`reread()\` is the hub reading them again (new objects, the same ids and addresses).
  const [dl, setDl] = createSignal<any>(d);
  const [rev, setRev] = createSignal<any>(r);
  const [cmp, setCmp] = createSignal<any>(o.compare ? { revision: r1, fileUrl: o.before ?? "/f/before.pdf" } : null);
  const reread = (only?: string) => {
    if (!only || only === "dl") setDl({ ...dl() });
    if (!only || only === "rev") setRev({ ...rev() });
    const c = cmp();
    if (c && (!only || only === "cmp")) setCmp({ revision: { ...c.revision }, fileUrl: c.fileUrl });
  };
  /** Compare's older side set anew: another address, another revision (\`id\`), or none (Compare left). */
  const setBefore = (next: { fileUrl?: string; id?: string } | null) => {
    const c = cmp();
    if (!next || !c) return void setCmp(next && c);
    setCmp({ revision: next.id ? { ...r1, id: next.id, seq: 0, summary: "Older still" } : { ...c.revision }, fileUrl: next.fileUrl ?? c.fileUrl });
  };
  const dispose = render(
    () => (
      <DeliverableSurface
        deliverable={dl()}
        revision={rev()}
        fileUrl={o.fileUrl ?? "/f/contract.pdf"}
        placement={o.placement}
        theme={o.theme}
        me={ME}
        notes={[]}
        sendCommand={async () => ({})}
        adapter={pdfAdapter as any}
        saveSink={saveSink}
        confirmDiscard={() => true}
        compare={cmp()}
        canCompare={!!o.compare}
        onPlacementChange={() => {}}
        onClose={() => {}}
        notesOpen={false}
        authorName={(a: any) => (a.kind === "member" ? "You" : "Agent")}
      />
    ),
    host,
  );
  return { el, log, reread, setBefore, dispose: () => (dispose(), el.dispatchEvent(new Event("pill-dispose")), el.remove()) };
}

// The app's icons, in the page as main.tsx puts them: the surface's tools and the PDF's own row are drawn, not blank.
document.body.insertAdjacentHTML("afterbegin", sprite);

(window as any).__t = { mount };
(window as any).__ready = true;
`;

const HELPERS = `
  window.__sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  window.__q = (sel) => document.querySelector(sel);
  window.__btn = (label) => [...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && (b.textContent.replace(/\\s+/g, " ").trim() === label || b.getAttribute("aria-label") === label));
  window.__box = (sel) => { const r = document.querySelector(sel)?.getBoundingClientRect(); return r ? { x: r.left, y: r.top, w: r.width, h: r.height } : null; };
  window.__staged = () => { const u = window.__btn("Undo"); return u ? !u.disabled : false; };
  window.__log = [];
  for (const type of ["pointerdown", "pointerup", "pointercancel", "pointermove", "lostpointercapture", "gotpointercapture", "keydown", "focusin", "dblclick", "dragstart"]) document.addEventListener(type, (e) => { if (type === "pointermove" && !e.buttons) return; const t = e.target; window.__log.push([Math.round(performance.now()), type, e.key ?? e.pointerType ?? "", t?.className?.baseVal ?? t?.className ?? t?.tagName ?? "", e.defaultPrevented]); if (window.__log.length > 40) window.__log.shift(); }, true);
  true;
`;


async function harness(flags = []) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".pdfe-iter3b-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-pdfe-iter3b-out-"));
  let server;
  let page;
  const close = async () => {
    await page?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html data-mode="ink"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0;background:var(--u-ground)"><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      worker: { format: "es" },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      const pdf = FILES[path];
      if (pdf) return void res.writeHead(200, { "content-type": "application/pdf", "content-length": pdf.length }).end(Buffer.from(pdf));
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`, flags);
    await page.until("window.__ready === true", 30_000);
    await page.run(HELPERS);
  } catch (e) {
    await close();
    throw e;
  }
  return { page, close, url: `http://127.0.0.1:${server.address().port}/` };
}

// ------------------------------------------------------------------------------------------------- helpers

async function mount(page, o) {
  // A test that failed midway left its surface mounted: it goes first, so this one's controls are the only ones.
  await page.run(`(() => { try { window.__m?.dispose?.(); } catch {} window.__m = null; document.querySelectorAll(".t-shot").forEach((e) => e.remove()); sessionStorage.clear(); getSelection()?.removeAllRanges(); return true; })()`);
  await page.run(`window.__m = window.__t.mount(${J(o)}); true`);
  await page.until(`${pageDrawn()} && document.querySelectorAll(".textLayer span").length > 0`, 30_000);
}
/** Edit pressed on a freshly mounted PDF, the editor's bar up and the file's own marks read. */
async function openEditor(page, o) {
  await mount(page, o);
  await page.until(`!!document.querySelector(".pdfe-toggle")`);
  await page.run(`document.querySelector(".pdfe-toggle").click()`);
  await page.until(`!!document.querySelector(".pdfe-bar") && !!document.querySelector(".pdfe-overlay") && !document.querySelector(".pdfe-opening")`, 30_000);
}
const centerOf = async (page, sel) => {
  // In sight first: a list scrolled by a drag may have moved it out of view.
  await page.run(`(document.querySelector(${J(sel)})?.scrollIntoView({ block: "nearest", inline: "nearest" }), true)`);
  // And at rest: a press aimed at a sheet's button while the sheet still rises lands below it once it has risen.
  await page.until(`(() => { const e = document.querySelector(${J(sel)}); return !document.getAnimations().some((a) => a.playState === "running" && a.effect?.target?.contains(e)); })()`);
  const b = await page.run(`window.__box(${J(sel)})`);
  assert.ok(b, `${sel} is drawn`);
  return { x: Math.round(b.x + b.w / 2), y: Math.round(b.y + b.h / 2) };
};
/** Edit on, then a tool group (and one of its tools) chosen from the bar. */
async function chooseTool(page, group, tool) {
  await page.run(`window.__btn(${J(group)}).click()`);
  if (tool) await page.until(`!!window.__btn(${J(tool)})`).then(() => page.run(`window.__btn(${J(tool)}).click()`));
}
/** A point on the page shown, as fractions of its width and height. */
async function pagePoint(page, fx, fy) {
  const b = await page.run(`window.__box(".dla-pdf-page")`);
  return { x: Math.round(b.x + b.w * fx), y: Math.round(b.y + b.h * fy) };
}
// ------------------------------------------------------------------------------------------------- Chrome helpers

/** The Annotations list as shown: each page's head and its rows (kind, words, chosen, with a delete). */
const ANNOTS = `(() => [...document.querySelectorAll(".pdfe-annots-group")].map((g) => ({
  head: g.querySelector(".pdfe-annots-t").textContent,
  n: g.querySelector(".pdfe-annots-n").textContent,
  rows: [...g.querySelectorAll(".pdfe-annot")].map((r) => ({ id: r.dataset.annot, kind: r.querySelector(".pdfe-annot-kind").textContent, words: r.querySelector(".pdfe-annot-words")?.textContent ?? "", current: r.querySelector(".pdfe-annot-go").getAttribute("aria-current"), del: !!r.querySelector(".pdfe-annot-del"), dot: !!r.querySelector(".pdfe-annot-dot") })),
})))()`;
const TABS = `[...document.querySelectorAll(".pdfe-rail-tab")].map((t) => [t.textContent, t.getAttribute("aria-selected"), t.tabIndex])`;
const pageNo = `document.querySelector(".dla-pageno input")?.value`;
const zoomNow = `document.querySelector(".pdfe-zoom-val")?.textContent`;
const fitPressed = `[...document.querySelectorAll('[aria-label="Fit width"]')].find((b) => b.offsetParent)?.getAttribute("aria-pressed")`;
/** Opens the rail and its Annotations. */
async function openAnnotations(page) {
  if (!(await page.run(`!!document.querySelector(".pdfe-rail")`))) await page.click(await centerOf(page, ".pdfe-rail-toggle"));
  await page.until(`!!document.querySelector('.pdfe-rail-tab[data-tab="annotations"]')`, 30_000);
  await page.click(await centerOf(page, '.pdfe-rail-tab[data-tab="annotations"]'));
  await page.until(`!document.querySelector(".pdfe-annots").hidden`);
}
/** A pen stroke drawn across page 1 (a scribble of `n` samples) with the nib named. */
async function scribble(page, nib, y = 0.22, n = 10) {
  await page.run(`(document.querySelector(".dla-pdf-view").scrollTop = 0, true)`);
  await chooseTool(page, "Draw", "Pen");
  await page.until(`!!window.__btn(${J(nib)})`);
  await page.run(`window.__btn(${J(nib)}).click()`);
  const pts = [];
  for (let i = 0; i <= n; i++) pts.push(await pagePoint(page, 0.15 + (i * 0.6) / n, y + (i % 2 ? 0.04 : 0)));
  await page.drag(pts);
  return pts;
}
/** The engine, for reading what was saved. */
async function engine() {
  const g = await import(pathToFileURL(GLUE).href);
  g.initSync({ module: readFileSync(WASM) });
  return g;
}

/** What became of an Enter in the page box: its value, who has the keys, the page shown, the last keys heard. */
const PAGEBOX_DIAG = `(() => J0({ value: document.querySelector(".dla-pageno input")?.value, inputs: document.querySelectorAll(".dla-pageno input").length, active: (document.activeElement?.tagName ?? "") + "." + (document.activeElement?.getAttribute("class") ?? ""), readout: document.querySelector(".dla-pdf .dla-readout")?.textContent, text: [...document.querySelectorAll(".textLayer span")].map((s) => s.textContent).join(" ").slice(0, 60), keys: (window.__log ?? []).filter((l) => l[1] === "keydown" || l[1] === "focusin").slice(-8) }))()`.replace("J0", "JSON.stringify");
/** The page box: pressed, `n` typed, Enter; it goes there (said in full when it doesn't). */
async function jumpBy(page, n, label) {
  const at = await centerOf(page, ".dla-pageno input");
  await page.click(at);
  await page.until(`document.activeElement === document.querySelector(".dla-pageno input")`, 5_000);
  await page.type(String(n));
  assert.equal(await page.run(pageNo), String(n), `${label}: pressed, the page box's number is typed over`);
  await page.run(`(window.__heard = [], document.querySelector(".dla-pageno input").addEventListener("keydown", (e) => window.__heard.push([e.key, e.defaultPrevented]), { once: true }), true)`);
  await page.key("Enter");
  await page.until(`${pageNo} === ${J(String(n))}`, 8_000).catch(async (e) => {
    throw new Error(`${label}: ${e.message}\n${await page.run(PAGEBOX_DIAG)}\nheard on the box: ${J(await page.run("window.__heard"))}`);
  });
}

const RUN = (!process.env.CHROME && "CHROME is not set") || (!HAVE_ENGINE && "the prebuilt engine is not in the tree");

describe("Iter 3B PDF in Chrome (a mouse)", { skip: RUN }, () => {
  let h;
  before(async () => {
    h = await harness();
  });
  after(async () => {
    await h?.close();
  });

  test("Annotations while reading: Pages | Annotations, by page, links left out; a row goes to its page; keys walk the tabs", async () => {
    const { page } = h;
    page.said.length = 0;
    await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/annotated.pdf" });
    await page.click(await centerOf(page, ".pdfe-rail-toggle"));
    await page.until(`(${TABS}).length === 2`, 30_000);
    assert.deepEqual(await page.run(TABS), [["Pages", "true", 0], ["Annotations", "false", -1]]);
    assert.equal(await page.run(`Math.round(document.querySelector(".pdfe-rail").getBoundingClientRect().width)`), 232, "wide enough for three panels' words");
    await openAnnotations(page);
    const list = await page.run(ANNOTS);
    assert.deepEqual(list.map((g) => [g.head, g.n, g.rows.map((r) => [r.kind, r.words, r.del])]), [
      ["Page 1", "1", [["Highlight", "Check the totals", false]]],
      ["Page 2", "1", [["Note", "Sign by Friday", false]]],
      ["Page 3", "1", [["Shape", "", false]]],
    ]);
    assert.deepEqual(list.flatMap((g) => g.rows.map((r) => r.dot)), [true, true, true], "each mark's own colour, read from the file");
    // Each tab's word whole in its tab.
    assert.equal(await page.run(`[...document.querySelectorAll(".pdfe-rail-tab")].filter((t) => t.scrollWidth > t.clientWidth + 1).length`), 0);
    await page.click(await centerOf(page, '.pdfe-annots-group[data-page="2"] .pdfe-annot-go'));
    await page.until(`${pageNo} === "3"`);
    // The tabs by keys: Home, End, and an arrow round the end.
    await page.run(`document.querySelector('.pdfe-rail-tab[data-tab="annotations"]').focus()`);
    await page.key("Home");
    await page.until(`document.activeElement?.dataset.tab === "pages" && !document.querySelector(".pdfe-rail-list").hidden && document.querySelector(".pdfe-annots").hidden`);
    await page.key("End");
    await page.until(`document.activeElement?.dataset.tab === "annotations" && !document.querySelector(".pdfe-annots").hidden`);
    await page.key("ArrowRight");
    await page.until(`document.activeElement?.dataset.tab === "pages"`);
    assert.deepEqual((await page.run(TABS)).map((t) => t[2]), [0, -1], "one tab stop");
    // A PDF with no marks: no switch.
    await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
    await page.until(`!!document.querySelector(".pdfe-rail-toggle")`, 15_000);
    await page.click(await centerOf(page, ".pdfe-rail-toggle"));
    await page.until(`document.querySelectorAll(".pdfe-rail-item").length === 5`);
    await new Promise((r) => setTimeout(r, 400));
    assert.equal(await page.run(`!!document.querySelector(".pdfe-rail-tabs, .pdfe-annots")`), false);
    assert.deepEqual(page.said, []);
  });

  test("Annotations while editing: a row chooses its mark on its page; its delete is one step, Undo brings it back", async () => {
    const { page } = h;
    page.said.length = 0;
    await openEditor(page, { placement: "fullpage", theme: "light", fileUrl: "/f/annotated.pdf" });
    await scribble(page, "Solid", 0.22);
    await page.until(`!!document.querySelector('.pdfe-objs g[data-kind="ink"]') && !document.querySelector(".pdfe-bar[data-busy]")`);
    await openAnnotations(page);
    await page.until(`(${ANNOTS}).flatMap((g) => g.rows).length === 4`);
    let list = await page.run(ANNOTS);
    assert.deepEqual(list.map((g) => [g.head, g.rows.map((r) => [r.kind, r.del])]), [
      ["Page 1", [["Highlight", true], ["Ink", true]]],
      ["Page 2", [["Note", true]]],
      ["Page 3", [["Shape", true]]],
    ]);
    // The note on page 2: its page shown, the note chosen there, Select taken up.
    await page.click(await centerOf(page, '.pdfe-annots-group[data-page="1"] .pdfe-annot-go'));
    await page.until(`${pageNo} === "2"`);
    const note = list[1].rows[0].id;
    await page.until(`document.querySelector('.pdfe-mark[data-mark=${J(note)}]')?.hasAttribute("data-selected") && document.querySelector(".pdfe-overlay").dataset.tool === "select"`);
    await page.until(`document.querySelector('.pdfe-annot[data-annot=${J(note)}] .pdfe-annot-go').getAttribute("aria-current") === "true"`);
    // The ink on page 1: back there, chosen with its handles.
    const ink = list[0].rows[1].id;
    await page.click(await centerOf(page, `.pdfe-annot[data-annot=${J(ink)}] .pdfe-annot-go`));
    await page.until(`${pageNo} === "1" && document.querySelector('.pdfe-obj[data-kind="ink"]')?.hasAttribute("data-selected")`);
    // Deleted from the list: one step, the keys on the row now in its place; Undo brings it back.
    await page.hover(await centerOf(page, `.pdfe-annot[data-annot=${J(ink)}] .pdfe-annot-go`));
    await page.click(await centerOf(page, `.pdfe-annot[data-annot=${J(ink)}] .pdfe-annot-del`));
    await page.until(`!document.querySelector('.pdfe-objs g[data-kind="ink"]') && (${ANNOTS}).flatMap((g) => g.rows).length === 3`);
    await page.until(`document.activeElement?.classList.contains("pdfe-annot-go")`);
    await page.run(`window.__btn("Undo").click()`);
    await page.until(`!!document.querySelector('.pdfe-objs g[data-kind="ink"]') && (${ANNOTS}).flatMap((g) => g.rows).length === 4`);
    // The file's own note deleted from the list (chosen first, then its delete), then back.
    await page.click(await centerOf(page, `.pdfe-annot[data-annot=${J(note)}] .pdfe-annot-go`));
    await page.until(`document.querySelector('.pdfe-annot[data-annot=${J(note)}]')?.hasAttribute("data-current") && (document.querySelector('.pdfe-annot[data-annot=${J(note)}] .pdfe-annot-del')?.getClientRects().length ?? 0) > 0`);
    await page.click(await centerOf(page, `.pdfe-annot[data-annot=${J(note)}] .pdfe-annot-del`));
    await page.until(`!document.querySelector('.pdfe-annot[data-annot=${J(note)}]') && !document.querySelector('.pdfe-annots-group[data-page="1"]')`);
    await page.run(`window.__btn("Undo").click()`);
    await page.until(`!!document.querySelector('.pdfe-annot[data-annot=${J(note)}]')`);
    // The page box while editing, a mark chosen: Enter goes there.
    await page.click(await centerOf(page, `.pdfe-annot[data-annot=${J(ink)}] .pdfe-annot-go`));
    await page.until(`document.querySelector('.pdfe-obj[data-kind="ink"]')?.hasAttribute("data-selected")`);
    await jumpBy(page, 3, "editing");
    await jumpBy(page, 1, "editing, back");
    // Pages rearranged: the list stands aside, as Outline does.
    await page.click(await centerOf(page, '.pdfe-bar button[aria-label="Turn page right"]'));
    await page.until(`!document.querySelector('.pdfe-rail-tab[data-tab="annotations"]') && !document.querySelector(".pdfe-rail-list").hidden`);
    assert.deepEqual(page.said, []);
  });

  test("one page: its rail offered for its marks alone, opened on Annotations; its last mark deleted, the rail goes and the keys stay in the PDF", async () => {
    const { page } = h;
    page.said.length = 0;
    // Reading: the file's own note offers the rail, opened on Annotations.
    await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/one-note.pdf" });
    await page.until(`!!document.querySelector(".pdfe-rail-toggle")`, 15_000);
    await page.click(await centerOf(page, ".pdfe-rail-toggle"));
    await page.until(`(${TABS}).length === 2`);
    assert.deepEqual(await page.run(TABS), [["Pages", "false", -1], ["Annotations", "true", 0]]);
    assert.deepEqual((await page.run(ANNOTS)).map((g) => [g.head, g.rows.map((r) => [r.kind, r.words])]), [["Page 1", [["Note", "Initial here"]]]]);
    // A page with no marks, no bookmarks: no rail to offer.
    await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/one-plain.pdf" });
    await new Promise((r) => setTimeout(r, 600));
    assert.equal(await page.run(`!!document.querySelector(".pdfe-rail-toggle, .pdfe-rail")`), false);
    // Editing: a stroke placed offers it; its delete from the list takes the rail away, the keys on the page.
    await openEditor(page, { placement: "fullpage", theme: "light", fileUrl: "/f/one-plain.pdf" });
    assert.equal(await page.run(`!!document.querySelector(".pdfe-rail-toggle")`), false);
    await scribble(page, "Solid", 0.22, 8);
    await page.until(`!!document.querySelector('.pdfe-objs g[data-kind="ink"]') && !document.querySelector(".pdfe-bar[data-busy]")`);
    await page.until(`!!document.querySelector(".pdfe-rail-toggle")`);
    await page.click(await centerOf(page, ".pdfe-rail-toggle"));
    await page.until(`document.querySelector('.pdfe-rail-tab[data-tab="annotations"]')?.getAttribute("aria-selected") === "true" && !document.querySelector(".pdfe-annots").hidden`);
    // Chosen first, then its delete (a second, deliberate press).
    await page.click(await centerOf(page, ".pdfe-annot-go"));
    await page.until(`document.querySelector(".pdfe-annot")?.hasAttribute("data-current") && (document.querySelector(".pdfe-annot-del")?.getClientRects().length ?? 0) > 0`);
    await page.click(await centerOf(page, ".pdfe-annot-del"));
    await page.until(`!document.querySelector('.pdfe-objs g[data-kind="ink"]') && !document.querySelector(".pdfe-rail") && !document.querySelector(".pdfe-rail-toggle")`);
    await page.until(`document.activeElement !== document.body && !!document.activeElement?.closest(".dla-pdf")`, 5_000).catch(async (e) => {
      throw new Error(`${e.message}: the keys are on ${await page.run(`(document.activeElement?.tagName ?? "") + "." + (document.activeElement?.getAttribute("class") ?? "")`)}`);
    });
    // Undo: the mark is back, and with it the rail's toggle.
    await page.run(`window.__btn("Undo").click()`);
    await page.until(`!!document.querySelector('.pdfe-objs g[data-kind="ink"]') && !!document.querySelector(".pdfe-rail-toggle")`);
    assert.deepEqual(page.said, []);
  });

  test("the page box: Enter goes there (kept within the PDF), Escape leaves it, an IME's Enter is the IME's", async () => {
    const { page } = h;
    page.said.length = 0;
    await mount(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
    const box = ".dla-pageno input";
    assert.equal(await page.run(`getComputedStyle(document.querySelector(${J(box)})).appearance`), "textfield", "typed in, with no stepper to hold");
    await page.click(await centerOf(page, box));
    await page.until(`document.activeElement === document.querySelector(${J(box)})`);
    await page.type("4");
    assert.equal(await page.run(pageNo), "4", "pressed, its number is chosen and typed over");
    await page.key("Enter");
    await page.until(`${pageNo} === "4" && document.activeElement === document.querySelector(".dla-pdf-view")`);
    await page.until(`[...document.querySelectorAll(".textLayer span")].some((s) => s.textContent.includes("Page 4"))`);
    await page.click(await centerOf(page, box));
    await page.type("99");
    await page.key("Enter");
    await page.until(`${pageNo} === "5"`, 5_000);
    await page.click(await centerOf(page, box));
    await page.type("2");
    await page.key("Escape");
    await page.until(`${pageNo} === "5" && document.activeElement === document.querySelector(".dla-pdf-view")`);
    await page.click(await centerOf(page, box));
    await page.type("1");
    await page.run(`(document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true, cancelable: true })), true)`);
    assert.equal(await page.run(pageNo), "1", "still being typed");
    assert.equal(await page.run(`document.activeElement === document.querySelector(${J(box)})`), true);
    await page.key("Escape");
    await page.until(`${pageNo} === "5"`);
    assert.deepEqual(page.said, []);
  });

  test("zoom: Cmd/Ctrl +, -, 0 (Fit width) and 1 (100%); never in a field; Ctrl+wheel zooms on the pointer, a wheel scrolls", async () => {
    const { page } = h;
    page.said.length = 0;
    await mount(page, { placement: "fullpage", theme: "light", fileUrl: "/f/report.pdf" });
    const CTRL = 2;
    await page.run(`document.querySelector(".dla-pdf-view").focus()`);
    assert.equal(await page.run(fitPressed), "true");
    await page.key("1", CTRL);
    await page.until(`${zoomNow} === "100%" && ${fitPressed} === "false"`);
    await page.key("=", CTRL);
    await page.until(`${zoomNow} === "125%"`);
    await page.key("-", CTRL);
    await page.key("-", CTRL);
    await page.until(`${zoomNow} === "80%"`);
    await page.key("0", CTRL);
    await page.until(`${fitPressed} === "true"`);
    // In the page box, Ctrl+= is the browser's own: the PDF stays fitted to its width.
    await page.run(`document.querySelector(".dla-pageno input").focus()`);
    await page.key("=", CTRL);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await page.run(fitPressed), "true");
    // From 100%, a notch of Ctrl+wheel in: about one step, the point under the pointer held there.
    await page.run(`document.querySelector(".dla-pdf-view").focus()`);
    await page.key("1", CTRL);
    await page.until(`${zoomNow} === "100%"`);
    await page.until(`document.querySelectorAll(".textLayer span").length > 0`);
    const at = await pagePoint(page, 0.3, 0.2);
    // Down the page (it grows from its top, so held there it has to scroll): the point keeps its place under the pointer.
    // Across, a page narrower than the view stays centred, as Preview's does.
    const frac = `(() => { const r = document.querySelector(".dla-pdf-page").getBoundingClientRect(); return [(${at.x} - r.left) / r.width, (${at.y} - r.top) / r.height]; })()`;
    const before = await page.run(frac);
    await page.wheel(at, -100, CTRL);
    await page.until(`${zoomNow} === "128%"`);
    await page.until(`(() => { const f = ${frac}; return Math.abs(f[1] - ${before[1]}) < 0.02; })()`, 5_000).catch(async (e) => {
      throw new Error(`${e.message}: ${J(await page.run(frac))} against ${J(before)}`);
    });
    // A pinch's small steps add up rather than round away.
    for (let i = 0; i < 20; i++) await page.wheel(at, -4, CTRL);
    await page.until(`parseInt(${zoomNow}) >= 150`);
    // A wheel alone scrolls the page and leaves the zoom.
    const z = await page.run(zoomNow);
    const top = await page.run(`document.querySelector(".dla-pdf-view").scrollTop`);
    await page.wheel(at, 200);
    await page.until(`document.querySelector(".dla-pdf-view").scrollTop > ${top}`);
    assert.equal(await page.run(zoomNow), z);
    assert.deepEqual(page.said, []);
  });

  test("saved: a curved Marker stroke as a smooth /InkList at 40%, and a drawn signature", async () => {
    const { page } = h;
    page.said.length = 0;
    await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/report.pdf" });
    const pts = await scribble(page, "Marker", 0.18, 10);
    await page.until(`!!document.querySelector('.pdfe-objs g[data-kind="ink"]') && !document.querySelector(".pdfe-bar[data-busy]")`);
    await chooseTool(page, "Sign");
    await page.until(`!!document.querySelector(".pdfe-pad")`);
    const pad = await page.run(`window.__box(".pdfe-pad")`);
    await page.drag([40, 90, 140, 200, 260].map((x, i) => ({ x: pad.x + x, y: pad.y + (i % 2 ? 60 : 130) })));
    await page.run(`window.__btn("Use signature").click()`);
    await page.until(`!document.querySelector(".pdfe-pad")`);
    await page.drag([await pagePoint(page, 0.15, 0.28), await pagePoint(page, 0.45, 0.33)]);
    await page.until(`!document.querySelector(".pdfe-bar[data-busy]") && !!document.querySelector('.pdfe-obj[data-kind="signature"]')`);
    // No Save: every edit saves itself. Settled (no save landing over an autosave's wait and more), the last one holds both.
    let n = -1;
    for (let i = 0; i < 20; i++) {
      const m = await page.run(`window.__m.log.saved.length`);
      if (m === n && m >= 1) break;
      n = m;
      await new Promise((r) => setTimeout(r, 1500));
    }
    const bytes = new Uint8Array(Buffer.from((await page.run(`window.__m.log.saved.at(-1)`)).b64, "base64"));
    const g = await engine();
    const kinds = g.inspect_pdf(bytes).annotations.map((a) => a.subtype);
    assert.equal(kinds.filter((k) => k === "Ink").length, 1, `one ink mark: ${J(kinds)}`);
    assert.ok(kinds.includes("Stamp"), `a signature: ${J(kinds)}`);
    // The file may hold its mark's words more than once (an incremental save keeps the older copy): each is smooth.
    const lists = inkLists(bytes);
    assert.ok(lists.length >= 1, "its /InkList is written");
    for (const l of lists) assert.ok(l.every((s) => sharpestTurn(s) < 25), `no chord corners: ${J(l.map((s) => sharpestTurn(s)))}`);
    const stroke = lists.at(-1)[0];
    assert.ok(stroke.length > pts.length * 2, `saved through its curve: ${stroke.length} points for ${pts.length} samples`);
    assert.ok(sharpestTurn(stroke) < 25, `no chord corners: ${sharpestTurn(stroke)} degrees`);
    assert.ok(stroke.length <= 2000);
    assert.ok([...Buffer.from(bytes).toString("latin1").matchAll(/\/CA\s+([0-9.]+)/g)].some((m) => Math.abs(Number(m[1]) - 0.4) < 0.005), "a marker: 40%");
    assert.deepEqual(page.said.filter((s) => !/favicon|ResizeObserver/.test(s)), []);
  });
});

/** The field and the sheet as they stand: the field's box against the view's and the sheet's top at rest. */
const REVEAL = (name) => `(() => {
  const f = document.querySelector('.pdfe-overlay [data-field="${name}"]').getBoundingClientRect();
  const view = document.querySelector(".dla-pdf-view");
  const v = view.getBoundingClientRect();
  const s = document.querySelector(".pdfe-fsheet");
  return { left: f.left - v.left, right: v.left + view.clientWidth - f.right, top: f.top - v.top, gap: s ? s.getBoundingClientRect().top - f.bottom : null, scrollLeft: view.scrollLeft };
})()`;
const still = (page) => page.until(`document.getAnimations().every((a) => a.playState !== "running")`).then(() => new Promise((r) => setTimeout(r, 150)));
/** `REVEAL` once `clear` holds of it (`r`): the sheet scrolls the field in on a frame of its own, which a busy browser
 * draws late. A field never brought in is given as it stands after 5 s, for the checks to refuse. */
const revealed = (page, name, clear) => page.until(`((r) => (${clear}) && r)(${REVEAL(name)})`, 5_000).catch(() => page.run(REVEAL(name)));

describe("Iter 3B the form's sheet under a finger (a phone)", { skip: RUN }, () => {
  test("Next brings a field across a page zoomed past the view; a field opened at the foot stands clear once the sheet has risen", async () => {
    const h = await harness(COARSE_FLAGS);
    const { page } = h;
    try {
      await page.size(390, 844, true);
      await openEditor(page, { placement: "mobile", theme: "dark", fileUrl: "/f/w9.pdf" });
      // 100%: the page wider than the phone, its fields still too short for a finger's words.
      await page.run(`document.querySelector(".dla-pdf-view").focus()`);
      await page.key("1", 2);
      await page.until(`${zoomNow} === "100%" && document.querySelector(".dla-pdf-view").scrollWidth > document.querySelector(".dla-pdf-view").clientWidth + 100`);
      await chooseTool(page, "Fill form");
      await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
      await page.run(`(() => { const v = document.querySelector(".dla-pdf-view"); v.scrollLeft = 0; v.scrollTop = 0; return true; })()`);
      const biz = await page.run(`(() => { const r = document.querySelector('.pdfe-overlay [data-field="business"]').getBoundingClientRect(); return { x: Math.round(r.left + 60), y: Math.round(r.top + r.height / 2) }; })()`);
      await page.click(biz);
      await page.until(`!!document.querySelector(".pdfe-fsheet") && document.activeElement?.matches("[data-fsheet-input]")`);
      await page.click(await centerOf(page, '.pdfe-fsheet [aria-label="Next field"]'));
      await page.until(`document.querySelector(".pdfe-fsheet-name")?.textContent === "State"`);
      await page.click(await centerOf(page, '.pdfe-fsheet [aria-label="Next field"]'));
      await page.until(`document.querySelector(".pdfe-fsheet-name")?.textContent === "Date"`);
      await still(page);
      const across = await revealed(page, "date", "r.left >= 15 && r.right >= 15 && r.gap >= 15 && r.top >= 15");
      assert.ok(across.scrollLeft > 0, `scrolled across: ${J(across)}`);
      assert.ok(across.left >= 15 && across.right >= 15, `inside the view's sides with room: ${J(across)}`);
      assert.ok(across.gap >= 15 && across.top >= 15, `above the sheet with room: ${J(across)}`);
      await page.click(await centerOf(page, ".pdfe-fsheet-done"));
      await page.until(`!document.querySelector(".pdfe-fsheet")`);
      // The date a little above the view's foot, then tapped: the sheet rises over it, and once it has risen the field
      // stands clear of it (measured from where the sheet rests, never from where its rise had carried it).
      await page.run(`(() => {
        const view = document.querySelector(".dla-pdf-view");
        const f = document.querySelector('.pdfe-overlay [data-field="date"]').getBoundingClientRect();
        const v = view.getBoundingClientRect();
        view.scrollTop += f.bottom - (v.top + view.clientHeight - 40);
        return true;
      })()`);
      await still(page);
      const date = await page.run(`(() => { const r = document.querySelector('.pdfe-overlay [data-field="date"]').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
      assert.ok(await page.run(`!!document.elementFromPoint(${date.x}, ${date.y})?.closest('[data-field="date"]')`), "the date is in sight to tap, near the view's foot");
      await page.click(date);
      await page.until(`document.querySelector(".pdfe-fsheet-name")?.textContent === "Date"`);
      await still(page);
      const risen = await revealed(page, "date", "r.gap >= 15");
      assert.ok(risen.gap >= 15, `clear of the risen sheet: ${J(risen)}`);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });
});

describe("Iter 3B Annotations under a finger (an iPad)", { skip: RUN }, () => {
  test("a tap at an unchosen row's far end chooses it and deletes nothing; its delete shows then, for a second tap", async () => {
    const h = await harness(COARSE_FLAGS);
    const { page } = h;
    try {
      await page.size(1180, 820, true);
      await openEditor(page, { placement: "fullpage", theme: "dark", fileUrl: "/f/annotated.pdf" });
      await scribble(page, "Solid", 0.22, 8);
      await page.until(`!!document.querySelector('.pdfe-objs g[data-kind="ink"]') && !document.querySelector(".pdfe-bar[data-busy]")`);
      await page.run(`window.__btn("Select").click()`);
      await openAnnotations(page);
      await page.until(`(${ANNOTS}).flatMap((g) => g.rows).length === 4`);
      const note = (await page.run(ANNOTS))[1].rows[0].id;
      const row = `.pdfe-annot[data-annot=${J(note)}]`;
      const del = `document.querySelector('${row} .pdfe-annot-del')`;
      const shown = `(${del}?.getClientRects().length ?? 0) > 0`;
      assert.equal(await page.run(`matchMedia("(hover: none)").matches`), true, "a finger: nothing hovers");
      // No delete in sight, or under the finger, on a row not chosen: its whole width chooses it.
      assert.equal(await page.run(`[...document.querySelectorAll(".pdfe-annot:not([data-current]) .pdfe-annot-del")].filter((b) => b.getClientRects().length).length`), 0, "no unseen delete to tap");
      const end = await page.run(`(() => { const r = document.querySelector(${J(row)}).getBoundingClientRect(); return { x: Math.round(r.right - 10), y: Math.round(r.top + r.height / 2) }; })()`);
      assert.ok(await page.run(`!!document.elementFromPoint(${end.x}, ${end.y})?.closest(".pdfe-annot-go")`), "its far end is the row's own press");
      await page.click(end);
      await page.until(`${pageNo} === "2" && document.querySelector('.pdfe-mark[data-mark=${J(note)}]')?.hasAttribute("data-selected")`);
      assert.equal((await page.run(ANNOTS)).flatMap((g) => g.rows).length, 4, "nothing deleted");
      // Chosen: its 44px delete is offered, and a second tap deletes it (one step, Undo brings it back).
      await page.until(`${shown} && ${del}.getBoundingClientRect().width >= 43.5 && ${del}.getBoundingClientRect().height >= 43.5`);
      await page.click(await centerOf(page, `${row} .pdfe-annot-del`));
      await page.until(`!document.querySelector(${J(row)}) && (${ANNOTS}).flatMap((g) => g.rows).length === 3`);
      await page.run(`window.__btn("Undo").click()`);
      await page.until(`!!document.querySelector(${J(row)})`);
      assert.deepEqual(page.said, []);
    } finally {
      await h.close();
    }
  });
});

// ------------------------------------------------------------------------------------------------- Layer 3 pictures

const SHOTS = process.env.PDF_SHOTS_DIR;
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, coarse: false, placement: "fullpage" },
  { name: "ipad-landscape", width: 1180, height: 820, coarse: true, placement: "fullpage" },
  { name: "ipad-portrait", width: 834, height: 1194, coarse: true, placement: "fullpage" },
  { name: "phone", width: 390, height: 844, coarse: true, placement: "mobile" },
];
const MODES = [
  { name: "dark", mode: "ink", theme: "dark" },
  { name: "light", mode: "paper", theme: "light" },
];
const settled = (page) => page.until(`document.getAnimations().every((a) => a.playState !== "running")`).then(() => new Promise((r) => setTimeout(r, 200)));
/** Controls under 44px among `sel` (shown ones), and the page's sideways overflow. */
const MEASURE = (sel) => `(() => {
  const doc = document.scrollingElement;
  const coarse = matchMedia("(pointer: coarse)").matches;
  const shown = [...document.querySelectorAll(${J(sel)})].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== "hidden" && !b.closest("[hidden]"));
  const small = coarse ? shown.map((b) => b.getBoundingClientRect()).filter((r) => r.width > 0 && (r.height < 43.5 || r.width < 43.5)).length : 0;
  const tab = document.querySelector('.pdfe-rail-tab[aria-selected="true"]');
  return { overflow: Math.max(0, Math.round(doc.scrollWidth - doc.clientWidth)), small, clipped: [...document.querySelectorAll(".pdfe-rail-tab")].filter((t) => t.scrollWidth > t.clientWidth + 1).length, tabFill: tab ? getComputedStyle(tab).backgroundColor : null };
})()`;

describe("Iter 3B pictures", { skip: (!SHOTS && "PDF_SHOTS_DIR is not set") || RUN }, () => {
  for (const coarse of [false, true]) {
    test(`${coarse ? "finger" : "mouse"} devices`, async () => {
      mkdirSync(SHOTS, { recursive: true });
      const h = await harness(coarse ? COARSE_FLAGS : []);
      const { page } = h;
      const found = [];
      try {
        for (const d of DEVICES.filter((x) => x.coarse === coarse)) {
          for (const m of MODES) {
            const base = `${d.name}-${m.name}`;
            const row = { view: base };
            await page.size(d.width, d.height, d.coarse);
            await page.run(`document.documentElement.dataset.mode = ${J(m.mode)}; true`);
            await openEditor(page, { placement: d.placement, theme: m.theme, fileUrl: "/f/annotated.pdf" });
            // (a) Annotations: a stroke placed beside the file's own marks, chosen from the list (no rail on a phone).
            await scribble(page, "Marker", 0.22, 8);
            await page.until(`!!document.querySelector('.pdfe-objs g[data-kind="ink"]') && !document.querySelector(".pdfe-bar[data-busy]")`);
            await page.run(`window.__btn("Select").click()`);
            if (await page.run(`!!document.querySelector(".pdfe-rail-toggle")`)) {
              await openAnnotations(page);
              await page.click(await centerOf(page, '.pdfe-annot-go[data-kind="ink"]'));
              await page.until(`document.querySelector('.pdfe-obj[data-kind="ink"]')?.hasAttribute("data-selected")`);
              await settled(page);
              await page.shot(join(SHOTS, `${base}-a-annotations.png`));
              row.rail = await page.run(MEASURE(".pdfe-rail-tab, .pdfe-annot-go, .pdfe-annot-del"));
              await page.click(await centerOf(page, ".pdfe-rail-toggle"));
              await page.until(`!document.querySelector(".pdfe-rail")`);
            }
            // (b) The page box being typed in.
            const boxAt = await centerOf(page, ".dla-pageno input");
            await page.click(boxAt);
            await page.until(`document.activeElement === document.querySelector(".dla-pageno input")`, 5_000).catch(async (e) => {
              throw new Error(`${base}: ${e.message}\nunder the pointer: ${await page.run(`(() => { const e = document.elementFromPoint(${boxAt.x}, ${boxAt.y}); return [e?.tagName, e?.getAttribute("class"), document.activeElement?.tagName, document.activeElement?.getAttribute("class"), document.querySelectorAll(".dla-pageno input").length].join(" | "); })()`)}`);
            });
            await page.type("3");
            assert.equal(await page.run(pageNo), "3", `${base}: the page box's number typed over`);
            await settled(page);
            await page.shot(join(SHOTS, `${base}-b-page-box.png`));
            row.box = await page.run(MEASURE(".dla-pageno input"));
            row.ring = await page.run(`(() => { const i = document.querySelector(".dla-pageno input"); const s = getComputedStyle(i); const r = i.getBoundingClientRect(); const bar = i.closest(".pdfe-groups, .dla-tools")?.getBoundingClientRect(); return { outline: s.outlineStyle, shadow: s.boxShadow !== "none", filled: s.backgroundColor !== "rgba(0, 0, 0, 0)" && s.backgroundColor !== getComputedStyle(i.closest(".dla-stepper"), "::before").backgroundColor, inside: !bar || (r.top >= bar.top - 0.5 && r.bottom <= bar.bottom + 0.5) }; })()`);
            await page.run(`(window.__heard = [], document.querySelector(".dla-pageno input").addEventListener("keydown", (e) => window.__heard.push([e.key, e.defaultPrevented]), { once: true }), true)`);
            await page.key("Enter");
            await page.until(`${pageNo} === "3"`, 8_000).catch(async (e) => {
              throw new Error(`${base}: ${e.message}\n${await page.run(PAGEBOX_DIAG)}\nheard on the box: ${J(await page.run("window.__heard"))}`);
            });
            // (c) Zoomed in twice by keys, the page wider than the view.
            await page.run(`document.querySelector(".dla-pdf-view").focus()`);
            await page.key("=", 2);
            await page.key("=", 2);
            await page.until(`${fitPressed} !== "true"`);
            await page.until(`document.querySelectorAll(".textLayer span").length > 0`);
            await settled(page);
            await page.shot(join(SHOTS, `${base}-c-zoom.png`));
            row.zoom = await page.run(MEASURE(".pdfe-bar button, .dla-tools .dla-tool"));
            await page.run(`window.__m.dispose(); true`);
            // (e) A one-page letter with a sticky note, read: its rail offered for the note, opened on Annotations.
            if (d.name === "desktop") {
              await mount(page, { placement: d.placement, theme: m.theme, fileUrl: "/f/one-note.pdf" });
              await page.until(`!!document.querySelector(".pdfe-rail-toggle")`, 15_000);
              await page.click(await centerOf(page, ".pdfe-rail-toggle"));
              await page.until(`document.querySelector('.pdfe-rail-tab[data-tab="annotations"]')?.getAttribute("aria-selected") === "true" && !document.querySelector(".pdfe-annots").hidden`);
              await settled(page);
              await page.shot(join(SHOTS, `${base}-e-onepage-annotations.png`));
              row.one = await page.run(MEASURE(".pdfe-rail-tab, .pdfe-annot-go"));
              await page.run(`window.__m.dispose(); true`);
            }
            // (d) Under a finger: the W-9 at 100%, Next to the date at the page's far corner.
            if (coarse) {
              await openEditor(page, { placement: d.placement, theme: m.theme, fileUrl: "/f/w9.pdf" });
              await page.run(`document.querySelector(".dla-pdf-view").focus()`);
              await page.key("1", 2);
              await page.until(`${zoomNow} === "100%"`);
              await chooseTool(page, "Fill form");
              await page.until(`document.querySelectorAll(".pdfe-overlay [data-field]").length === 6`);
              await page.run(`(() => { const v = document.querySelector(".dla-pdf-view"); v.scrollLeft = 0; v.scrollTop = 0; return true; })()`);
              const biz = await page.run(`(() => { const r = document.querySelector('.pdfe-overlay [data-field="business"]').getBoundingClientRect(); return { x: Math.round(r.left + 60), y: Math.round(r.top + r.height / 2) }; })()`);
              await page.click(biz);
              await page.until(`!!document.querySelector(".pdfe-fsheet")`);
              for (const next of ["State", "Date"]) {
                await page.click(await centerOf(page, '.pdfe-fsheet [aria-label="Next field"]'));
                await page.until(`document.querySelector(".pdfe-fsheet-name")?.textContent === ${J(next)}`);
              }
              await page.type("2026-12-20");
              await settled(page);
              await page.shot(join(SHOTS, `${base}-d-sheet-reveal.png`));
              row.reveal = await page.run(REVEAL("date"));
              row.sheet = await page.run(MEASURE(".pdfe-fsheet button"));
              await page.run(`window.__m.dispose(); true`);
            }
            found.push(row);
          }
        }
      } finally {
        writeFileSync(join(SHOTS, `manifest-3b-${coarse ? "finger" : "mouse"}.json`), JSON.stringify(found, null, 2));
        await h.close();
      }
      for (const f of found) {
        for (const k of ["rail", "box", "zoom", "sheet", "one"]) {
          if (!f[k]) continue;
          assert.equal(f[k].overflow, 0, `${f.view} ${k}: horizontal overflow`);
          assert.equal(f[k].small, 0, `${f.view} ${k}: targets under 44px`);
          assert.equal(f[k].clipped, 0, `${f.view} ${k}: a tab's word cut`);
          if (f[k].tabFill) assert.notEqual(f[k].tabFill, "rgba(0, 0, 0, 0)", `${f.view} ${k}: the chosen tab is a filled pill, with no underline`);
        }
        if (f.ring) assert.ok(f.ring.outline === "none" && !f.ring.shadow && f.ring.filled && f.ring.inside, `${f.view}: the page box, focused, is filled apart from the well it is in, inside its bar, and draws no ring (${J(f.ring)})`);
        if (f.reveal) assert.ok(f.reveal.left >= 15 && f.reveal.right >= 15 && f.reveal.gap >= 15, `${f.view}: the field in sight (${J(f.reveal)})`);
      }
      assert.equal(found.filter((f) => f.rail).length, coarse ? 4 : 2, "the rail on every view wide enough for it");
      assert.equal(found.filter((f) => f.one).length, coarse ? 0 : 2, "a one-page letter's rail, Dark and Light");
    });
  }
});
