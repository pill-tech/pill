// [PDF · Acrobat parity, Iter 1A] Every mark placed while editing stays a live object until Save, as Acrobat and
// Preview keep annotations: chosen, dragged, resized from its handles, its words typed again, restyled from the bar,
// nudged, duplicated, deleted, every change one Undo step, and Save writing exactly the ops the engine takes.
//
//   - with no page: the object model (`pdfObjects.ts`: resolving steps, boxes, move, resize, restyle, duplicate), the
//     session holding live marks back from the view and folding a gesture's repeats into one step, the bar's model;
//   - with the prebuilt `pill-pdf-wasm`: the stamp's measured box, and a text box's whole life (place, move, resize,
//     retype, restyle, nudge, duplicate, delete, undo, redo) saved and opened again by the engine;
//   - in a real headless Chrome (`CHROME`): the same life with a mouse and keys on the built surface;
//   - with `PDF_SHOTS_DIR`: Desktop 1440x900, Tablet 834x1194 and Phone 390x844 (finger) x Dark and Light pictures of the
//     Acrobat bar with a selected, movable, resizable text box beside a box, an arrow and a stamp.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";
import { samplePdf } from "./pdf-fixtures.mjs";
import { pageDrawn } from "./pdf-page-drawn.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const PDFDIR = resolve(SRC, "deliverables/pdf");
const J = JSON.stringify;
const WASM = resolve(PDFDIR, "wasm/pill_pdf_wasm_bg.wasm");
const GLUE = resolve(PDFDIR, "wasm/pill_pdf_wasm.js");
const HAVE_ENGINE = existsSync(WASM);

const [O, S, M, C, L] = await loadMany(["deliverables/pdf/pdfObjects", "deliverables/pdf/pdfEditSession", "deliverables/pdf/pdfEditModel", "deliverables/pdf/pdfClient", "deliverables/pdf/pdfMaxLen"]);

const near = (a, b, eps = 0.01) => Math.abs(a - b) <= eps;
const nearAll = (a, b, eps = 0.01) => a.length === b.length && a.every((v, i) => near(v, b[i], eps));
const PAGE = { width: 612, height: 792 };

// ------------------------------------------------------------------------------------------------- fakes

const enc = (v) => new TextEncoder().encode(JSON.stringify(v));
const dec = (b) => JSON.parse(new TextDecoder().decode(b));
const KEY = { deliverableId: "del_pdf", baseRevisionId: "rev_2", baseSha256: "ab".repeat(32) };
function memoryStorage() {
  const m = new Map();
  return { m, getItem: (k) => m.get(k) ?? null, setItem: (k, v) => void m.set(k, v), removeItem: (k) => void m.delete(k) };
}
/** An engine whose "PDF" is the JSON list of ops applied (named, as it was given them): what a session sends. */
function fakeEngine() {
  const engine = {
    calls: [],
    async inspect(bytes) {
      return { engine_version: "t", page_count: 1, pages: [], form_fields: [], annotations: [], encrypted: false, signed: false, capabilities: { level: "editable" } };
    },
    async apply(bytes, ops, date) {
      engine.calls.push(ops);
      return { bytes: enc([...dec(bytes), ...ops]), mode: "incremental", page_count: 1, applied: ops.length };
    },
  };
  return engine;
}
const sink = () => {
  const saved = [];
  return {
    saved,
    async save(blob, info) {
      saved.push({ bytes: new Uint8Array(await blob.arrayBuffer()), info });
      return { version: `rev_${saved.length + 2}` };
    },
  };
};
const INFO = { name: "contract.pdf", mediaType: "application/pdf", expectHead: "rev_2", expectSha256: null };

// ------------------------------------------------------------------------------------------------- the object model

describe("live objects (pdfObjects)", () => {
  test("resolving steps: a named op stands in its object's first place; drop takes it away; unnamed ops stay", () => {
    const steps = [
      { label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 10, 10], oid: "a" }] },
      { label: "Fill", ops: [{ op: "set_field", name: "n", value: "x" }] },
      { label: "Text", ops: [{ op: "text_box", page: 0, rect: [20, 20, 120, 40], text: "Hi", oid: "b" }] },
      { label: "Move box", ops: [{ op: "rect", page: 0, rect: [5, 5, 15, 15], oid: "a" }] },
      { label: "Delete text", ops: [{ op: "drop", oid: "b" }] },
    ];
    const r = O.resolveOps(steps);
    assert.deepEqual(r.map((o) => o.op), ["rect", "set_field"]);
    assert.deepEqual(r[0].rect, [5, 5, 15, 15], "the move, where the box was first placed");
    assert.deepEqual(O.engineOps(r), [{ op: "rect", page: 0, rect: [5, 5, 15, 15] }, { op: "set_field", name: "n", value: "x" }], "the engine never sees a name");
    const again = O.resolveOps([...steps, { label: "Text again", ops: [{ op: "text_box", page: 0, rect: [1, 1, 50, 20], text: "Back", oid: "b" }] }]);
    assert.equal(again.at(-1).text, "Back", "a dropped name placed again is a new object at the end");
  });

  test("live objects are the named marks after the last page change; earlier ones settle into the page", () => {
    const ops = [
      { op: "rect", page: 0, rect: [0, 0, 10, 10], oid: "a" },
      { op: "rotate", pages: [0], degrees: 90 },
      { op: "arrow", page: 0, from: [1, 1], to: [50, 50], oid: "b" },
      { op: "rect", page: 0, rect: [0, 0, 10, 10] },
      { op: "move_annot", page: 0, id: "7 0", rect: [1, 1, 2, 2], oid: "mark:7 0" },
    ];
    assert.deepEqual(O.liveObjects(ops).map((o) => o.oid), ["b"]);
    assert.equal(O.lastPageChange(ops), 1);
    assert.equal(O.pageOf({ op: "redact", areas: [{ page: 3, rects: [[0, 0, 1, 1]] }] }), 3);
  });

  test("boxes: every kind; a stamp's height as the engine measures its words", () => {
    assert.deepEqual(O.boxOf({ op: "note", page: 0, at: [100, 100], contents: "x" }), [100, 100, 120, 120]);
    assert.deepEqual(O.boxOf({ op: "highlight", page: 0, rects: [[10, 10, 50, 20], [10, 22, 30, 32]] }), [10, 10, 50, 32]);
    assert.deepEqual(O.boxOf({ op: "ink", page: 0, strokes: [[[5, 6], [40, 2], [20, 30]]] }), [5, 2, 40, 30]);
    assert.deepEqual(O.boxOf({ op: "arrow", page: 0, from: [50, 90], to: [10, 20] }), [10, 20, 50, 90]);
    // Measured on the engine (pill-pdf-wasm): APPROVED at 150 wide is 39.86 high; CONFIDENTIAL at 100 wide, 20.9.
    assert.ok(near(O.stampMetrics("APPROVED", 150).height, 39.86, 0.3), String(O.stampMetrics("APPROVED", 150).height));
    assert.ok(near(O.stampMetrics("CONFIDENTIAL", 100).height, 20.9, 0.3), String(O.stampMetrics("CONFIDENTIAL", 100).height));
    const s = O.boxOf({ op: "stamp", page: 0, center: [300, 300], width: 150, text: "APPROVED" });
    assert.ok(nearAll(s, [225, 280.07, 375, 319.93], 0.3), J(s));
  });

  test("move: every point of every kind, kept on the page; text marks stay on their words", () => {
    const tb = { op: "text_box", page: 0, rect: [100, 100, 300, 130], text: "Hi", size: 12, oid: "t" };
    assert.deepEqual(O.translated(tb, [10, -5], PAGE).rect, [110, 95, 310, 125]);
    assert.deepEqual(O.translated(tb, [1000, 1000], PAGE).rect, [412, 762, 612, 792], "held at the page's far corner");
    assert.deepEqual(O.translated(tb, [-500, -500], PAGE).rect, [0, 0, 200, 30]);
    const ink = { op: "ink", page: 0, strokes: [[[10, 10], [20, 30]]] };
    assert.deepEqual(O.translated(ink, [5, 5], PAGE).strokes, [[[15, 15], [25, 35]]]);
    const arrow = { op: "arrow", page: 0, from: [10, 10], to: [60, 40] };
    assert.deepEqual(O.translated(arrow, [3, 4], PAGE), { ...arrow, from: [13, 14], to: [63, 44] });
    const stamp = { op: "stamp", page: 0, center: [300, 300], width: 150, text: "APPROVED" };
    assert.deepEqual(O.translated(stamp, [10, 0], PAGE).center, [310, 300]);
    const red = { op: "redact", areas: [{ page: 0, rects: [[10, 10, 50, 20]] }] };
    assert.deepEqual(O.translated(red, [1, 2], PAGE).areas[0].rects[0], [11, 12, 51, 22]);
    assert.equal(O.canMove({ op: "highlight" }), false);
    assert.equal(O.canMove({ op: "note" }), true);
    assert.deepEqual(O.handlesOf({ op: "note" }), []);
    assert.deepEqual(O.handlesOf({ op: "arrow" }), ["from", "to"]);
    assert.equal(O.handlesOf({ op: "text_box" }).length, 8);
    assert.deepEqual(O.handlesOf({ op: "signature" }), ["nw", "ne", "se", "sw"]);
    const eight = O.handlesOf({ op: "text_box" });
    assert.deepEqual(O.shownHandles(eight, [0, 0, 200, 100], 1, false), eight, "a roomy box: all eight");
    assert.deepEqual(O.shownHandles(eight, [0, 0, 200, 20], 1, false), ["nw", "n", "ne", "se", "s", "sw"], "a short box: no side handles");
    assert.deepEqual(O.shownHandles(eight, [0, 0, 60, 20], 1, true), ["nw", "ne", "se", "sw"], "small under a finger: corners only");
    assert.deepEqual(O.shownHandles(["from", "to"], [0, 0, 1, 1], 1, true), ["from", "to"], "an arrow keeps its ends");
    assert.equal(O.shownHandles.length, 4, "the pointer is asked live, never frozen at load");
  });

  test("resize: eight handles hold the other side; never smaller than 8pt; a signature and a stamp keep their shape", () => {
    const tb = { op: "text_box", page: 0, rect: [100, 100, 300, 130], text: "Hi" };
    assert.deepEqual(O.resized(tb, "se", [20, 10], PAGE).rect, [100, 100, 320, 140]);
    assert.deepEqual(O.resized(tb, "nw", [-20, -10], PAGE).rect, [80, 90, 300, 130]);
    assert.deepEqual(O.resized(tb, "e", [50, 99], PAGE).rect, [100, 100, 350, 130], "an edge moves one side only");
    assert.deepEqual(O.resized(tb, "w", [500, 0], PAGE).rect, [292, 100, 300, 130], "pulled past the other side: the smallest box");
    assert.deepEqual(O.resized(tb, "se", [1000, 1000], PAGE).rect, [100, 100, 612, 792], "stops at the page's edges");
    const sig = { op: "signature", page: 0, rect: [100, 100, 250, 150], ink: { kind: "strokes", strokes: [[[0, 0], [1, 1]]], pad: [480, 180] } };
    const big = O.resized(sig, "se", [150, 0], PAGE).rect;
    assert.ok(near((big[2] - big[0]) / (big[3] - big[1]), 3, 0.02), `aspect kept: ${J(big)}`);
    const nw = O.resized(sig, "nw", [-30, 0], PAGE).rect;
    assert.ok(near(nw[2], 250) && near(nw[3], 150), `the far corner is held: ${J(nw)}`);
    const stamp = { op: "stamp", page: 0, center: [300, 300], width: 150, text: "APPROVED" };
    const s2 = O.resized(stamp, "se", [30, 0], PAGE);
    assert.ok(near(s2.width, 180, 0.05), J(s2));
    assert.ok(near(O.boxOf(s2)[0], 225, 0.05) && near(O.boxOf(s2)[1], O.boxOf(stamp)[1], 0.05), "grown from its held corner");
    const ink = { op: "ink", page: 0, strokes: [[[10, 10], [30, 50]]] };
    assert.deepEqual(O.resized(ink, "se", [20, 40], PAGE).strokes, [[[10, 10], [50, 90]]], "points scale with the box");
    const arrow = { op: "arrow", page: 0, from: [10, 10], to: [60, 40] };
    assert.deepEqual(O.resized(arrow, "to", [5, 5], PAGE).to, [65, 45]);
    assert.deepEqual(O.resized(arrow, "from", [-50, -50], PAGE).from, [0, 0], "an end stays on the page");
    const red = { op: "redact", areas: [{ page: 2, rects: [[10, 10, 50, 20]] }] };
    assert.deepEqual(O.resized(red, "e", [10, 0], PAGE).areas, [{ page: 2, rects: [[10, 10, 60, 20]] }]);
  });

  test("restyle: only what applies; sizes step through Acrobat's presets; duplicates land beside, then inside the page", () => {
    const tb = { op: "text_box", page: 0, rect: [100, 100, 300, 130], text: "Hi", size: 12, oid: "t" };
    const r = O.restyled(tb, { size: 18, align: 1, color: [0, 0, 1], width: 9 });
    assert.deepEqual([r.size, r.align, r.color, r.width], [18, 1, [0, 0, 1], undefined]);
    assert.equal(O.restyled(tb, { size: 500 }).size, 96);
    const box = { op: "rect", page: 0, rect: [0, 0, 9, 9], width: 2 };
    assert.deepEqual(O.restyled(box, { size: 30, width: 4 }), { ...box, width: 4 });
    assert.deepEqual(O.stylesFor({ op: "redact" }), { color: false, size: false, align: false, width: false, opacity: false });
    assert.deepEqual(O.styleOf(tb), { size: 12, align: 0 });
    assert.equal(O.steppedSize(12, true), 14);
    assert.equal(O.steppedSize(12, false), 11);
    assert.equal(O.steppedSize(48, true), 49);
    assert.equal(O.steppedSize(8, false), 7);
    const d = O.duplicated(tb, "t2", PAGE);
    assert.deepEqual([d.oid, d.rect], ["t2", [112, 112, 312, 142]]);
    const edge = O.duplicated({ ...tb, rect: [505, 770, 605, 790] }, "t3", PAGE);
    assert.deepEqual(edge.rect, [493, 758, 593, 778], "near the far corner the copy goes up and left");
    assert.equal(O.textBoxHeight(2, 20), 52);
    assert.ok(O.newOid() !== O.newOid());
  });

  test("what the engine refuses is known before staging: words its text-box font lacks, an arrow with one end", () => {
    assert.equal(O.unsupportedChar("Price: 12 € – “quoted” — ok… ™ café\nnext line"), null);
    for (const ch of ["П", "Δ", "中", "✓", "→", "\u2212", "\t", "\u201e"]) assert.equal(O.unsupportedChar(`a${ch}b`), ch, J(ch));
    assert.equal(O.typedWords("a\tb\r\nc\rd"), "a    b\nc\nd");
    assert.match(O.liveRefusal({ op: "text_box", page: 0, rect: [0, 0, 9, 9], text: "Привет" }), /can't hold “П”/);
    assert.equal(O.liveRefusal({ op: "note", page: 0, at: [0, 0], contents: "Привет ✓" }), null, "notes take any words");
    assert.equal(O.liveRefusal({ op: "arrow", page: 0, from: [10, 10], to: [10.5, 10] }), O.PDF_OBJECT_WORDS.shortArrow);
    assert.equal(O.liveRefusal({ op: "arrow", page: 0, from: [10, 10], to: [11, 10] }), null);
  });

  test("a larger size grows a text box to hold every line, never shrinks it, and keeps it on the page", () => {
    const measure = (t, size) => t.length * size * 0.5;
    const one = { op: "text_box", page: 0, rect: [100, 100, 300, 118.4], text: "Hello", size: 12, oid: "t" };
    const big = O.restyled(one, { size: 24 }, PAGE, measure);
    assert.deepEqual(big.rect, [100, 100, 300, O.textBoxHeight(1, 24) + 100], "one line at 24pt");
    assert.deepEqual(O.restyled(big, { size: 12 }, PAGE, measure).rect, big.rect, "a smaller size never shrinks it");
    const wraps = { ...one, text: "word ".repeat(12).trim() };
    const w = O.restyled(wraps, { size: 20 }, PAGE, measure);
    // "word" is 40pt wide at 20pt here: four to a 196pt line, so twelve take three lines.
    assert.equal(O.wrappedLines(wraps.text, 20, 196, measure), 3);
    assert.deepEqual(w.rect, [100, 100, 300, 100 + O.textBoxHeight(3, 20)], "wrapped lines held");
    const two = { ...one, rect: [100, 100, 300, 132.8] };
    assert.deepEqual(O.restyled(two, { size: 24 }, PAGE).rect, [100, 100, 300, 100 + O.textBoxHeight(2, 24)], "without a measure, the lines it held stay as many");
    const low = { ...one, rect: [100, 780, 300, 792] };
    const kept = O.restyled(low, { size: 24 }, PAGE, measure).rect;
    assert.ok(kept[3] === 792 && near(kept[3] - kept[1], O.textBoxHeight(1, 24)), `at the page's foot it grows upward: ${J(kept)}`);
  });

  test("a redaction over several boxes or pages moves only; never collapsed to one box", () => {
    const multi = { op: "redact", areas: [{ page: 0, rects: [[10, 10, 50, 20], [10, 30, 50, 40]] }] };
    assert.deepEqual(O.handlesOf(multi), []);
    assert.equal(O.resized(multi, "se", [5, 5], PAGE), multi);
    const pages = { op: "redact", areas: [{ page: 0, rects: [[10, 10, 50, 20]] }, { page: 1, rects: [[10, 10, 50, 20]] }] };
    assert.deepEqual(O.handlesOf(pages), []);
  });

  test("the bar: Acrobat's tools in order, each with a tip and its key; a group shows the tool last used", () => {
    assert.deepEqual(M.TOOL_GROUPS.map((g) => g.label), ["Select", "Text box", "Note", "Mark text", "Draw", "Stamp", "Sign", "Fill form", "Redact"]);
    assert.equal(M.toolForKey("v"), "select");
    assert.equal(M.toolForKey("T"), "text");
    assert.equal(M.toolForKey("r"), "rect");
    assert.equal(M.toolForKey("z"), null);
    assert.equal(M.toolTip("text"), "Text box (T)");
    assert.deepEqual(M.rgbOfHex("#ff8000"), [1, 0.502, 0]);
    assert.equal(M.hexOfRgb([1, 0.5, 0]), "#ff8000");
    const bar = asEnglish(readFileSync(resolve(PDFDIR, "PdfEditToolbar.tsx"), "utf8"), { tr: "" });
    for (const label of ["Delete selected", "Turn page left", "Turn page right", "Add a blank page", "Smaller text", "Larger text", "Custom colour"]) assert.ok(bar.includes(label), label);
    assert.match(bar, /c\.groupTool\(g\.id\)/, "a group's button chooses the tool last used in it");
    // Undo, Redo and Save stay the surface's own tools (one copy each, beside Edit): the bar never draws them again.
    assert.doesNotMatch(bar.slice(bar.indexOf("export function PdfEditToolbar")), /label=\{PDF_EDIT_WORDS\.(undo|redo|save)\}/);
  });
});

// ------------------------------------------------------------------------------------------------- the session

describe("a live session", () => {
  const open = async (engine = fakeEngine(), options = { live: true }) => {
    const r = await S.PdfEditSession.open(enc([]), engine, new S.PdfJournal(KEY, memoryStorage()), options);
    return { ...r, engine };
  };

  test("live marks are never drawn by the engine: only a new mark or new words are put to it once, as a check", async () => {
    const { session: s, engine } = await open();
    await s.stage({ label: "Text", ops: [{ op: "text_box", page: 0, rect: [10, 10, 110, 30], text: "Hi", oid: "t" }] });
    await s.stage({ label: "Move text box", ops: [{ op: "text_box", page: 0, rect: [20, 20, 120, 40], text: "Hi", oid: "t" }] });
    await s.stage({ label: "Edit text", ops: [{ op: "text_box", page: 0, rect: [20, 20, 120, 40], text: "Hello", oid: "t" }] });
    assert.deepEqual(engine.calls.map((ops) => ops.map((o) => o.text)), [["Hi"], ["Hello"]], "placed and retyped: checked; moved: not asked");
    assert.deepEqual(dec(s.view.bytes), [], "the view is the base itself");
    assert.equal(s.state.ops, 1, "one object, however often it changed");
    assert.deepEqual(s.stagedOps.map((o) => [o.oid, o.text]), [["t", "Hello"]]);
    const k = sink();
    assert.equal((await s.save(k, INFO)).ok, true);
    assert.deepEqual(dec(k.saved[0].bytes), [{ op: "text_box", page: 0, rect: [20, 20, 120, 40], text: "Hello" }]);
    assert.ok(engine.calls.every((ops) => ops.every((o) => !("oid" in o) && o.op !== "drop")), "the engine never sees a name or a drop");
  });

  test("a live mark the engine would refuse is refused at staging, not at Save: nothing staged, the reason said", async () => {
    const engine = fakeEngine();
    const apply = engine.apply;
    engine.apply = async (bytes, ops, date) => {
      if (ops.some((o) => o.op === "stamp" && o.text === "BAD")) throw new C.PdfRefusal({ code: "op_failed", message: "no such stamp" });
      return apply(bytes, ops, date);
    };
    const { session: s } = await open(engine);
    const r = await s.stage({ label: "Text", ops: [{ op: "text_box", page: 0, rect: [10, 10, 110, 30], text: "Привет", oid: "t" }] });
    assert.deepEqual(r, { ok: false, message: O.PDF_OBJECT_WORDS.unsupported("П") });
    const a = await s.stage({ label: "Arrow", ops: [{ op: "arrow", page: 0, from: [10, 10], to: [10.4, 10], oid: "a" }] });
    assert.deepEqual(a, { ok: false, message: O.PDF_OBJECT_WORDS.shortArrow });
    await s.stage({ label: "Arrow", ops: [{ op: "arrow", page: 0, from: [10, 10], to: [60, 10], oid: "a" }] });
    const end = await s.stage({ label: "Move arrow end", ops: [{ op: "arrow", page: 0, from: [10, 10], to: [10, 10], oid: "a" }] });
    assert.equal(end.ok, false, "an end dragged onto the other is refused");
    const bad = await s.stage({ label: "Stamp", ops: [{ op: "stamp", page: 0, center: [50, 50], width: 100, text: "BAD", oid: "s" }] });
    assert.equal(bad.ok, false, "a refusal only the engine knows comes from its one-mark check on the view");
    assert.match(bad.message, /no such stamp/);
    assert.equal(s.state.ops, 1);
    assert.equal(s.dirty, true);
  });

  test("a mark placed and then deleted leaves nothing to save: not dirty, and an autosave stores nothing", async () => {
    const { session: s } = await open();
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9], oid: "a" }] });
    await s.stage({ label: "Delete box", ops: [{ op: "drop", oid: "a" }] });
    assert.equal(s.state.staged, 2);
    assert.equal(s.state.ops, 0);
    assert.equal(s.dirty, false);
    const k = sink();
    assert.deepEqual(await s.save(k, INFO), { ok: true, version: null, sha256: null });
    assert.equal(k.saved.length, 0, "no revision of the same bytes");
    assert.equal(s.state.staged, 2, "the history stays: Undo still brings the box back");
  });

  test("a page change settles the marks before it: drawn by the engine from then on, the ones after it stay live", async () => {
    const { session: s, engine } = await open();
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9], oid: "a" }] });
    await s.stage({ label: "Turn", ops: [{ op: "rotate", pages: [0], degrees: 90 }] });
    await s.stage({ label: "Arrow", ops: [{ op: "arrow", page: 0, from: [0, 0], to: [9, 9], oid: "b" }] });
    assert.deepEqual(dec(s.view.bytes).map((o) => o.op), ["rect", "rotate"]);
    const drawn = engine.calls.filter((ops) => ops.some((o) => o.op === "rotate"));
    assert.equal(drawn.length, 1, "one view drawn (the turn, the box settled in it); the same ops are never built twice");
    assert.ok(engine.calls.filter((ops) => !drawn.includes(ops)).every((ops) => ops.length === 1), "the rest are one-mark checks");
    await s.undo();
    await s.undo();
    assert.deepEqual(dec(s.view.bytes), [], "the turn undone: the box is live again");
    assert.deepEqual(dec(await s.exportBytes()).map((o) => o.op), ["rect"], "a download carries live marks too");
  });

  test("with `live: false`, every mark is drawn by the engine (as before); unnamed ops always are", async () => {
    const { session: s, engine } = await open(fakeEngine(), { live: false });
    await s.stage({ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9], oid: "a" }] });
    assert.equal(engine.calls.length, 1);
    assert.deepEqual(dec(s.view.bytes), [{ op: "rect", page: 0, rect: [0, 0, 9, 9] }]);
  });

  test("a gesture's repeats fold into one step (nudges, a size stepped); Undo takes the whole gesture back", async () => {
    const { session: s } = await open();
    await s.stage({ label: "Text", ops: [{ op: "text_box", page: 0, rect: [10, 10, 110, 30], text: "Hi", oid: "t" }] });
    for (let i = 1; i <= 5; i++) await s.stage({ label: "Move text box", ops: [{ op: "text_box", page: 0, rect: [10 + i, 10, 110 + i, 30], text: "Hi", oid: "t" }], merge: "nudge:t" });
    assert.equal(s.state.staged, 2, "five nudges, one step");
    assert.deepEqual(s.stagedOps[0].rect, [15, 10, 115, 30]);
    await s.stage({ label: "Change size", ops: [{ op: "text_box", page: 0, rect: [15, 10, 115, 30], text: "Hi", size: 14, oid: "t" }], merge: "style:size:t" });
    await s.stage({ label: "Move text box", ops: [{ op: "text_box", page: 0, rect: [16, 10, 116, 30], text: "Hi", size: 14, oid: "t" }], merge: "nudge:t" });
    assert.equal(s.state.staged, 4, "another gesture between them: a new step");
    await s.undo();
    await s.undo();
    assert.deepEqual(s.stagedOps[0].rect, [15, 10, 115, 30]);
    await s.undo();
    assert.deepEqual(s.stagedOps[0].rect, [10, 10, 110, 30], "all five nudges undone together");
    await s.redo();
    await s.stage({ label: "Move text box", ops: [{ op: "text_box", page: 0, rect: [99, 10, 199, 30], text: "Hi", oid: "t" }], merge: "nudge:t" });
    assert.equal(s.state.redo, 0);
    assert.equal(s.state.staged, 3, "with something to redo, a repeat never folds into the step before it");
  });

  test("a journal of live marks the engine refuses is dropped on opening, never left to fail every Save", async () => {
    const st = memoryStorage();
    new S.PdfJournal(KEY, st).save([{ label: "Stamp", ops: [{ op: "stamp", page: 0, center: [50, 50], width: 100, text: "BAD", oid: "s" }] }]);
    const engine = fakeEngine();
    const apply = engine.apply;
    engine.apply = async (bytes, ops, date) => {
      if (ops.some((o) => o.op === "stamp" && o.text === "BAD")) throw new C.PdfRefusal({ code: "op_failed", message: "no such stamp" });
      return apply(bytes, ops, date);
    };
    const r = await S.PdfEditSession.open(enc([]), engine, new S.PdfJournal(KEY, st), { live: true });
    assert.equal(r.restored, 0);
    assert.equal(r.session.dirty, false);
    assert.equal(st.m.size, 0);
  });

  test("a redaction box is never dry-run per box (Save checks it); steps that cancel out journal nothing", async () => {
    const st = memoryStorage();
    const e2 = fakeEngine();
    const t = (await S.PdfEditSession.open(enc([]), e2, new S.PdfJournal(KEY, st), { live: true })).session;
    await t.stage({ label: "Redact", ops: [{ op: "redact", areas: [{ page: 0, rects: [[10, 10, 50, 20]] }], oid: "r" }] });
    assert.equal(e2.calls.length, 0, "no true-removal rewrite for a box drawn");
    await t.stage({ label: "Delete redaction", ops: [{ op: "drop", oid: "r" }] });
    assert.equal(st.m.size, 0, "nothing journaled for zero edits");
    // A journal written before (zero net ops) is dropped on opening: no "your edits are back" for nothing.
    new S.PdfJournal(KEY, st).save([{ label: "Box", ops: [{ op: "rect", page: 0, rect: [0, 0, 9, 9], oid: "a" }] }, { label: "Delete", ops: [{ op: "drop", oid: "a" }] }]);
    const back = await S.PdfEditSession.open(enc([]), fakeEngine(), new S.PdfJournal(KEY, st), { live: true });
    assert.equal(back.restored, 0);
    assert.equal(st.m.size, 0);
  });

  test("Try again after a crash never puts back a journal the engine refuses", async () => {
    const st = memoryStorage();
    new S.PdfJournal(KEY, st).save([{ label: "Stamp", ops: [{ op: "stamp", page: 0, center: [50, 50], width: 100, text: "BAD", oid: "s" }] }]);
    let crashes = 1;
    const engine = fakeEngine();
    const apply = engine.apply;
    engine.apply = async (bytes, ops, date) => {
      if (crashes > 0) {
        crashes -= 1;
        throw new C.PdfEngineCrashedError();
      }
      if (ops.some((o) => o.op === "stamp" && o.text === "BAD")) throw new C.PdfRefusal({ code: "op_failed", message: "no such stamp" });
      return apply(bytes, ops, date);
    };
    const { session: s, restored } = await S.PdfEditSession.open(enc([]), engine, new S.PdfJournal(KEY, st), { live: true });
    assert.equal(restored, 0);
    assert.equal(s.state.held, true, "the crash held the journal");
    const r = await s.restore();
    assert.equal(r.ok, false);
    assert.equal(s.state.held, false);
    assert.equal(s.dirty, false, "refused: not put back");
    assert.equal(st.m.size, 0, "and dropped");
  });

  test("journaled live marks come back with their names", async () => {
    const st = memoryStorage();
    const j = new S.PdfJournal(KEY, st);
    const a = await S.PdfEditSession.open(enc([]), fakeEngine(), j, { live: true });
    await a.session.stage({ label: "Note", ops: [{ op: "note", page: 0, at: [5, 5], contents: "Check", oid: "n" }] });
    const b = await S.PdfEditSession.open(enc([]), fakeEngine(), new S.PdfJournal(KEY, st), { live: true });
    assert.equal(b.restored, 1);
    assert.equal(b.session.stagedOps[0].oid, "n");
  });
});

// ------------------------------------------------------------------------------------------------- Iter 3A

describe("Iter 3A: smooth ink, nibs, the form's sheet, the rail's outline (no page)", () => {
  test("inkPath: a stroke is one smooth path through its midpoints, its ends kept; one point is a dot", () => {
    assert.equal(M.inkPath([]), "");
    assert.equal(M.inkPath([[10, 10]]), "M10 10l0 0");
    assert.equal(M.inkPath([[10, 10], [20, 30]]), "M10 10L20 30");
    const d = M.inkPath([[0, 0], [10, 0], [10, 10], [20, 10]]);
    assert.equal(d, "M0 0L5 0Q10 0 10 5Q10 10 15 10L20 10");
    // Every curve's control is a sample the pointer gave: the line never strays past where the hand went.
    const pts = [[1.234, 2.346], [3.333, 9.999], [7.5, 4.25], [12, 12], [13, 2]];
    const path = M.inkPath(pts);
    assert.match(path, /^M1\.23 2\.35L/);
    assert.match(path, /L13 2$/);
    const controls = [...path.matchAll(/Q([\d.]+) ([\d.]+)/g)].map((m) => [Number(m[1]), Number(m[2])]);
    assert.equal(controls.length, pts.length - 2);
    for (const [i, c] of controls.entries()) assert.ok(nearAll(c, pts[i + 1], 0.006), J(c));
  });

  test("nibs: Solid and Marker (40%); ink restyled to a marker and back, nothing else takes one", () => {
    assert.deepEqual(M.INK_NIBS.map((n) => [n.id, n.label, n.opacity]), [["solid", "Solid", 1], ["marker", "Marker", 0.4]]);
    assert.equal(M.nibOf(undefined), "solid");
    assert.equal(M.nibOf(1), "solid");
    assert.equal(M.nibOf(0.4), "marker");
    const ink = { op: "ink", page: 0, strokes: [[[0, 0], [9, 9]]], width: 2, oid: "i" };
    assert.equal(O.stylesFor(ink).opacity, true);
    assert.equal(O.styleOf(ink).opacity, 1);
    const marked = O.restyled(ink, { opacity: 0.4 });
    assert.equal(marked.opacity, 0.4);
    assert.equal(O.styleOf(marked).opacity, 0.4);
    // Back to solid: the op says nothing of opacity, as a solid stroke was placed.
    assert.equal("opacity" in O.restyled(marked, { opacity: 1 }), false);
    assert.equal(O.restyled(ink, { opacity: 0 }).opacity, 0.05, "the engine's floor");
    const box = { op: "rect", page: 0, rect: [0, 0, 9, 9], width: 2 };
    assert.deepEqual(O.restyled(box, { opacity: 0.4 }), box);
    assert.equal(O.stylesFor(box).opacity, false);
  });

  test("the form's sheet: only under a finger and under 24px; Prev and Next walk text and choice fields in reading order", () => {
    assert.equal(M.FIELD_SHEET_BELOW_PX, 24);
    assert.equal(M.fillsInSheet(11, true), true);
    assert.equal(M.fillsInSheet(23.9, true), true);
    assert.equal(M.fillsInSheet(24, true), false, "a tall field is typed in place");
    assert.equal(M.fillsInSheet(11, false), false, "a pointer types in place");
    const w = (page, rect) => ({ page, rect });
    const fields = [
      { name: "b.city", type: "text", widgets: [w(0, [72, 100, 300, 112])] },
      { name: "agree", type: "checkbox", widgets: [w(0, [72, 60, 82, 70])] },
      { name: "country", type: "combo", options: ["EE", "AE"], widgets: [w(0, [320, 101, 500, 113])] },
      { name: "a.name", type: "text", widgets: [w(0, [72, 80, 300, 92])] },
      { name: "locked", type: "text", read_only: true, widgets: [w(0, [72, 40, 300, 52])] },
      { name: "sig", type: "signature", widgets: [w(0, [72, 20, 300, 32])] },
      { name: "later", type: "text", widgets: [w(1, [72, 10, 300, 22])] },
      { name: "twice", type: "text", widgets: [w(0, [72, 300, 300, 312]), w(0, [72, 320, 300, 332]), w(1, [72, 400, 300, 412])] },
    ];
    assert.deepEqual(
      M.formSteps(fields).map((s) => `${s.page}:${s.name}`),
      ["0:a.name", "0:b.city", "0:country", "0:twice", "1:later", "1:twice"],
      "page, then top to bottom, a line's fields left to right; a field once a page; no box, radio, signature or locked field",
    );
  });

  test("the rail's outline: rows by depth with their pages, the chapter being read", () => {
    const items = [
      { id: "o0", title: "Application", depth: 1, selector: { kind: "page", page_index: 0 }, children: [{ id: "o1", title: "Terms", depth: 2, selector: { kind: "page", page_index: 0 } }] },
      { id: "o2", title: "Broken link", depth: 1 },
      { id: "o3", title: "Pricing", depth: 1, selector: { kind: "page", page_index: 1 } },
      { id: "o4", title: "Appendix", depth: 1, selector: { kind: "page", page_index: 2 } },
    ];
    const rows = M.outlineRows(items);
    assert.deepEqual(rows.map((r) => [r.title, r.depth, r.page]), [["Application", 1, 0], ["Terms", 2, 0], ["Broken link", 1, null], ["Pricing", 1, 1], ["Appendix", 1, 2]]);
    assert.equal(M.currentOutlineRow(rows, 0), "o1", "the last entry on the page (the section being read)");
    assert.equal(M.currentOutlineRow(rows, 1), "o3");
    assert.equal(M.currentOutlineRow(rows, 7), "o4");
    assert.equal(M.currentOutlineRow([], 0), null);
    assert.deepEqual(M.outlineRows([]), []);
    // Only pages the file has: a destination past the end, below 0 or not a whole number points nowhere.
    const odd = [
      { id: "a", title: "Past the end", depth: 1, selector: { kind: "page", page_index: 47 } },
      { id: "b", title: "Below", depth: 1, selector: { kind: "page", page_index: -1 } },
      { id: "c", title: "Half", depth: 1, selector: { kind: "page", page_index: 1.5 } },
      { id: "d", title: "Last", depth: 1, selector: { kind: "page", page_index: 11 } },
    ];
    assert.deepEqual(M.outlineRows(odd, 12).map((r) => r.page), [null, null, null, 11]);
    assert.equal(M.currentOutlineRow(M.outlineRows(odd, 12), 3), null, "no row past the end is ever the one being read");
  });

  test("the craft: exact field boxes, a 44px reach round a box, smooth ink, Preview, the sheet focused in the tap", () => {
    const css = readFileSync(resolve(PDFDIR, "pdf-editor.css"), "utf8");
    // Beats adapters.css's finger floor (`.dla[data-placement="mobile"] :is(…,input,select,…)`: 0,3,0) at 0,4,0.
    assert.match(css, /\n\.dla \.pdfe-overlay\[data-tool="form"\] \.pdfe-field\{min-width:0;min-height:0\}/);
    assert.match(css, /@media \(pointer:coarse\)\{\.dla \.pdfe-check::after\{content:"";position:absolute;inset:min\(0px,calc\(50% - 22px\)\)\}\}/);
    assert.match(css, /\.dla\[data-placement="mobile"\] \.pdfe-check::after\{content:"";position:absolute;inset:min\(0px,calc\(50% - 22px\)\)\}/);
    assert.match(css, /\.pdfe-overlay\[data-redact-preview\] \.pdfe-redact:not\(\[data-draft\]\)\{fill:#000;stroke:#000\}/);
    assert.match(css, /@media \(hover:hover\)\{\n {2}\.pdfe-overlay\[data-tool="redact"\] \.pdfe-redact:not\(\[data-draft\]\):hover\{fill:#000;stroke:#000\}/);
    assert.match(css, /\.pdfe-tool,\.pdfe-chip,\.pdfe-mini\{[^}]*border-radius:var\(--u-r-pill\)/, "the rail's tabs are chips: pills");
    assert.doesNotMatch(css, /\.pdfe-rail-tabs [^{]*\{[^}]*border-radius:/, "with no corner of their own");
    assert.match(css, /\n\.dla \.pdfe-fsheet-input\{[^}]*height:44px;[^}]*font:var\(--u-t-ui\);/, "the sheet's field: a finger's height, the interface's type");
    // P1-1: a text or choice field stands over every box's reach.
    assert.match(css, /\.dla \.pdfe-check\{position:absolute;z-index:0;/);
    assert.match(css, /\n\.dla \.pdfe-overlay\[data-tool="form"\] \.pdfe-field:not\(\.pdfe-check > \*\)\{z-index:1\}/);
    // P2-2: room under the page for the sheet while it is up.
    assert.match(css, /\.dla-pdf:has\(\.pdfe-fsheet\) \.dla-pdf-view\{padding-bottom:calc\(16px \+ var\(--pdfe-fsheet-h,0px\)\);scroll-padding-bottom:calc\(var\(--pdfe-fsheet-h,0px\) \+ 16px\)\}/);
    const overlay = asEnglish(readFileSync(resolve(PDFDIR, "PdfPageOverlay.tsx"), "utf8"), { tr: "" });
    // The one polyline left is an arrow's head: every stroke (live, placed, a drawn signature) is a smooth path.
    assert.equal(overlay.match(/<polyline/g)?.length, 1);
    assert.equal(overlay.match(/d=\{inkPath\(/g)?.length, 3);
    assert.match(overlay, /c\.setFormSheet\(\{ name: f\.name, page: w\.page, rect: w\.rect \}\);\s*flush\(\);\s*\(root\?\.closest\("\.dla-pdf"\) \?\? document\)\.querySelector<HTMLElement>\(FSHEET_INPUT\)\?\.focus/);
    assert.match(overlay, /\.\.\.\(opacity < 1 \? \{ opacity \} : \{\}\)/);
    // M1: an IME's Enter (a conversion confirmed) never leaves a field typed in place.
    assert.match(overlay, /e\.key === "Enter" && !e\.isComposing && e\.keyCode !== 229 && e\.currentTarget\.blur\(\)/);
    const bar = asEnglish(readFileSync(resolve(PDFDIR, "PdfEditToolbar.tsx"), "utf8"), { tr: "" });
    assert.match(bar, /aria-label=\{PDF_EDIT_WORDS\.redactPreview\}/);
    assert.match(bar, /role="radiogroup" aria-label="Nib"/);
    for (const f of ["PdfFormFieldSheet.tsx", "PdfViewTools.tsx", "PdfEditToolbar.tsx", "PdfPageOverlay.tsx"]) {
      const src = asEnglish(readFileSync(resolve(PDFDIR, f), "utf8"), { tr: "" });
      assert.doesNotMatch(src, /draggable=\{|spellcheck=\{/, f);
    }
  });
});

// ------------------------------------------------------------------------------------------------- the real engine

/** The real engine as a session engine, every call checked: never a name or a drop. */
async function realEngine() {
  const g = await import(pathToFileURL(GLUE).href);
  g.initSync({ module: readFileSync(WASM) });
  for (const f of g.bundled_font_files()) g.add_bundled_font(f, readFileSync(resolve(PDFDIR, "wasm/fonts", f)));
  const seen = [];
  return {
    g,
    seen,
    async inspect(bytes) {
      return g.inspect_pdf(bytes);
    },
    async apply(bytes, ops, date) {
      seen.push(ops);
      for (const o of ops) assert.ok(!("oid" in o) && o.op !== "drop", `the engine was handed ${J(o)}`);
      return g.apply_pdf_ops(bytes, JSON.stringify({ ops, date }));
    },
  };
}

describe("pill-pdf-wasm: a text box's whole life", { skip: !HAVE_ENGINE && "the prebuilt engine is not in the tree" }, () => {
  test("place, move, resize, retype, restyle, nudge, duplicate, delete, undo, redo, then Save: opened again as left", async () => {
    const engine = await realEngine();
    const { session: s } = await S.PdfEditSession.open(samplePdf({ field: false }), engine, new S.PdfJournal(KEY, memoryStorage()), { live: true });
    const at = () => s.stagedOps.find((o) => o.oid === "t");
    const step = (label, op, merge) => s.stage({ label, ops: [{ ...op, oid: op.oid ?? "t" }], ...(merge ? { merge } : {}) });
    await step("Text", { op: "text_box", page: 0, rect: [100, 200, 300, 220.4], text: "Checked by Pill", size: 12, color: [0.1, 0.1, 0.12], align: 0 });
    await step("Move text box", O.translated(at(), [40, 60], PAGE));
    await step("Resize text box", O.resized(at(), "se", [60, 20], PAGE));
    await step("Edit text", { ...at(), text: "Checked by Pill\nand moved" });
    await step("Change text box size", O.restyled(at(), { size: 14 }), "style:size:t");
    await step("Change text box size", O.restyled(at(), { size: 16 }), "style:size:t");
    await step("Change text box alignment", O.restyled(at(), { align: 1 }), "style:alignment:t");
    await step("Change text box colour", O.restyled(at(), { color: [0.16, 0.4, 0.86] }), "style:colour:t");
    for (let i = 0; i < 3; i++) await step("Move text box", O.translated(at(), [1, 0], PAGE), "nudge:t");
    await step("Move text box", O.translated(at(), [0, 10], PAGE), "nudge:t");
    await s.stage({ label: "Duplicate text box", ops: [O.duplicated(at(), "t2", PAGE)] });
    assert.equal(s.stagedOps.length, 2);
    await s.stage({ label: "Delete text box", ops: [{ op: "drop", oid: "t2" }] });
    assert.equal(s.stagedOps.length, 1);
    await s.undo();
    assert.equal(s.stagedOps.length, 2, "Undo brings the copy back");
    await s.redo();
    assert.equal(s.stagedOps.length, 1, "Redo deletes it again");
    assert.equal(s.state.staged, 10, "ten steps: the two size steps and the four nudges are one each");
    assert.equal(s.view.bytes, s.baseBytes, "nothing was drawn by the engine while editing: live marks are the editor's");
    assert.ok(engine.seen.length <= 3 && engine.seen.every((ops) => ops.length === 1), `only one-mark checks (placed, retyped, duplicated): ${J(engine.seen.map((o) => o.map((x) => x.op)))}`);
    const final = at();
    // Resized to 40.4pt (three 12pt lines' room), then sized up to 16pt: grown to hold three lines at 16pt.
    assert.deepEqual(final.rect, [143, 270, 403, 270 + O.textBoxHeight(3, 16)]);
    assert.deepEqual([final.size, final.align, final.color], [16, 1, [0.16, 0.4, 0.86]]);
    const k = sink();
    const r = await s.save(k, INFO);
    assert.equal(r.ok, true, J(r));
    const back = engine.g.inspect_pdf(k.saved[0].bytes);
    const boxes = back.annotations.filter((a) => a.subtype === "FreeText");
    assert.equal(boxes.length, 1, J(back.annotations));
    assert.equal(boxes[0].contents, "Checked by Pill\nand moved");
    assert.ok(nearAll(boxes[0].rect, final.rect, 0.5), `saved where it was left: ${J(boxes[0].rect)} vs ${J(final.rect)}`);
    assert.equal(s.dirty, false);
    assert.equal(s.stagedOps.length, 1, "saved, the box stays a live object (moved, retyped, undone as before)");
  });

  test("refused at staging, as the engine would at Save: words a text box can't hold, an arrow with one end", async () => {
    const engine = await realEngine();
    const { session: s } = await S.PdfEditSession.open(samplePdf({ field: false }), engine, new S.PdfJournal(KEY, memoryStorage()), { live: true });
    for (const text of ["Привет", "Δ", "✓ done", "a → b", "5 \u2212 3"]) {
      const r = await s.stage({ label: "Text", ops: [{ op: "text_box", page: 0, rect: [100, 200, 300, 220], text, oid: "t" }] });
      assert.equal(r.ok, false, text);
      const tried = await engine.apply(samplePdf({ field: false }), [{ op: "text_box", page: 0, rect: [100, 200, 300, 220], text }], "2026-12-19T10:00:00Z").then(() => "took", (e) => e.code);
      assert.equal(tried, "op_failed", `the engine refuses ${J(text)} too`);
    }
    assert.equal((await s.stage({ label: "Text", ops: [{ op: "text_box", page: 0, rect: [100, 200, 300, 220], text: "Café € – “ok”", oid: "t" }] })).ok, true);
    assert.equal((await s.stage({ label: "Note", ops: [{ op: "note", page: 0, at: [10, 10], contents: "Привет ✓", oid: "n" }] })).ok, true, "a note takes any words");
    assert.equal((await s.stage({ label: "Arrow", ops: [{ op: "arrow", page: 0, from: [10, 10], to: [10.6, 10], oid: "a" }] })).ok, false);
    const k = sink();
    assert.equal((await s.save(k, INFO)).ok, true, "what was staged saves");
  });

  test("a form field takes any script the engine has letters for; one it lacks is refused by name, never saved as ?", async () => {
    const engine = await realEngine();
    // A refusal as the app's client hands it on.
    const apply = engine.apply;
    engine.apply = (...args) => apply(...args).catch((e) => Promise.reject(C.toPdfError(e)));
    const { session: s } = await S.PdfEditSession.open(samplePdf(), engine, new S.PdfJournal(KEY, memoryStorage()), { live: true });
    const fill = (value) => s.stage({ label: "Fill", ops: [{ op: "set_field", name: "name", value }] });
    const r = await fill("Tokyo 東京");
    assert.equal(r.ok, false);
    assert.match(r.message, /A form field can't hold “東”\.$/);
    assert.equal(s.dirty, false, "nothing staged");
    for (const value of ["Привет", "شركة ABC للتجارة"]) {
      assert.deepEqual(await fill(value), { ok: true }, value);
      const k = sink();
      assert.equal((await s.save(k, INFO)).ok, true);
      assert.equal(engine.g.inspect_pdf(k.saved[0].bytes).form_fields.find((f) => f.name === "name").value, value);
    }
  });

  test("a field's `/MaxLen` counts the same characters in the app as in the engine", async () => {
    const { g } = await realEngine();
    const range = (from, to) => Array.from({ length: to - from + 1 }, (_, i) => String.fromCodePoint(from + i));
    const chars = [...range(1, 0xad), ..."\u061Cہй", ...range(0x2000, 0x206f), "\uFE0E", "\uFE0F", "\uFEFF"];
    let [unseen, seen] = [0, 0];
    for (const password of [false, true]) {
      const pdf = samplePdf({ limits: `/MaxLen 3${password ? "/Ff 8192" : ""}` });
      const field = g.inspect_pdf(pdf).form_fields.find((f) => f.name === "name");
      assert.deepEqual([field.max_len, field.password], [3, password]);
      for (const c of chars) {
        const cut = L.cutTo(`A${c}BC`, 3, field);
        let stored;
        try {
          const out = g.apply_pdf_ops(pdf, JSON.stringify({ ops: [{ op: "set_field", name: "name", value: `A${c}BC` }] }));
          stored = g.inspect_pdf(out.bytes).form_fields.find((f) => f.name === "name").value;
        } catch {
          continue; // a letter no face has
        }
        assert.equal(cut.endsWith("C"), stored.endsWith("C"), `U+${c.codePointAt(0).toString(16)}, password: ${password}`);
        cut.endsWith("C") ? unseen++ : seen++;
      }
    }
    assert.ok(unseen > 60 && seen > 200, `${unseen} unseen, ${seen} seen`);
  });

  test("a stamp and a note: the editor's boxes are the engine's", async () => {
    const engine = await realEngine();
    const base = samplePdf({ field: false });
    const ops = [
      { op: "stamp", page: 0, center: [300, 300], width: 150, text: "APPROVED", color: [0.75, 0.13, 0.13] },
      { op: "stamp", page: 0, center: [300, 500], width: 120, text: "CONFIDENTIAL" },
      { op: "note", page: 0, at: [100, 100], contents: "hi" },
      { op: "rect", page: 0, rect: [60, 600, 200, 680], width: 2 },
    ];
    const out = await engine.apply(base, ops, "2026-12-19T10:00:00Z");
    const got = engine.g.inspect_pdf(out.bytes).annotations;
    for (const [i, o] of ops.entries()) {
      // A box's annotation takes in half its stroke on each side (the stroke is drawn on its edge).
      const w = o.op === "rect" ? (o.width ?? 2) / 2 : 0;
      const want = O.boxOf(o).map((v, j) => (j < 2 ? v - w : v + w));
      const a = got[i];
      assert.ok(nearAll(a.rect, want, 0.6), `${o.op}: engine ${J(a.rect)}, editor ${J(want)}`);
    }
  });
});

describe("pill-pdf-wasm: a marker's opacity is saved", { skip: !HAVE_ENGINE && "the prebuilt engine is not in the tree" }, () => {
  test("ink at 40% is written with /CA 0.4; solid ink at the engine's full 1", async () => {
    const engine = await realEngine();
    const base = samplePdf({ field: false });
    const strokes = [[[100, 100], [140, 120], [180, 100], [220, 130]]];
    const caOf = (bytes) => [...Buffer.from(bytes).toString("latin1").matchAll(/\/CA\s+([0-9.]+)/g)].map((m) => Number(m[1]));
    const marker = await engine.apply(base, [{ op: "ink", page: 0, strokes, color: [0.86, 0.2, 0.18], width: 6, opacity: 0.4 }], "2026-12-20T10:00:00Z");
    assert.ok(caOf(marker.bytes).some((v) => near(v, 0.4, 0.005)), `a marker's /CA: ${J(caOf(marker.bytes))}`);
    const solid = await engine.apply(base, [{ op: "ink", page: 0, strokes, color: [0.86, 0.2, 0.18], width: 2 }], "2026-12-20T10:00:00Z");
    assert.ok(caOf(solid.bytes).every((v) => near(v, 1, 0.005)), `solid ink's /CA: ${J(caOf(solid.bytes))}`);
    const ink = engine.g.inspect_pdf(marker.bytes).annotations.find((a) => a.subtype === "Ink");
    assert.ok(ink, "the ink is a mark of the file's own once saved");
  });
});

// ------------------------------------------------------------------------------------------------- Chrome (the harness `pdf-editor-browser.test.mjs` uses)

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
  const run = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, sessionId);
    if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails).slice(0, 1500));
    return r.result.value;
  };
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
  const key = async (k, modifiers = 0) => {
    await send("Input.dispatchKeyEvent", { type: "keyDown", key: k, modifiers }, sessionId);
    await send("Input.dispatchKeyEvent", { type: "keyUp", key: k, modifiers }, sessionId);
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
  return { run, until, drag, click, press, moveTo, release, key, type, shot, size, close, said, requests };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { pdfAdapter } from ${J(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};
import sprite from ${J(`${resolve(SRC, "design/sprite.svg")}?raw`)};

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
  true;
`;

const BEFORE = samplePdf({ words: "Invoice 2026 net 30 total due" });
/** An older side with no form field: its diff against AFTER holds more than one change, for the stepper to walk. */
const OLDER = samplePdf({ words: "Invoice 2026 net 30 total due", field: false });
/** GETs of each file address the page made, and the addresses answering 404 from now on (a ticket that ran out). */
const SERVED = new Map();
const GONE = new Set();
const AFTER = samplePdf({ words: "Invoice 2026 SECRET-42 total due" });

async function harness(flags = []) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".pdfe-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-pdfe-out-"));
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
      if (path.startsWith("/f/")) SERVED.set(path, (SERVED.get(path) ?? 0) + 1);
      if (GONE.has(path)) return void res.writeHead(404).end();
      if (path === "/f/older.pdf") return void res.writeHead(200, { "content-type": "application/pdf", "content-length": OLDER.length }).end(Buffer.from(OLDER));
      if (path === "/f/contract.pdf") return void res.writeHead(200, { "content-type": "application/pdf", "content-length": AFTER.length }).end(Buffer.from(AFTER));
      if (path === "/f/two.pdf" && TWO) return void res.writeHead(200, { "content-type": "application/pdf", "content-length": TWO.length }).end(Buffer.from(TWO));
      if (path === "/f/before.pdf") return void res.writeHead(200, { "content-type": "application/pdf", "content-length": BEFORE.length }).end(Buffer.from(BEFORE));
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

/** The PDF engine's own files (never pdf.js's viewing worker, `pdf.worker.min-*`). */
const engineFetched = (page) => page.requests.some((u) => /pill_pdf_wasm|\/pdf\.worker-[^/]*\.js/.test(u));

/** The page's own box, and a point in it as a fraction of its size (Fit width on 1440px draws it ~1800px tall: points stay in the top third, on screen). */
async function pagePoint(page, fx, fy) {
  const b = await page.run(`window.__box(".dla-pdf-page")`);
  return { x: Math.round(b.x + b.w * fx), y: Math.round(b.y + b.h * fy) };
}

async function chooseTool(page, group, tool) {
  await page.run(`window.__btn(${J(group)}).click()`);
  if (tool) await page.until(`!!window.__btn(${J(tool)})`).then(() => page.run(`window.__btn(${J(tool)}).click()`));
}


/** A two-page contract (the engine adds the blank second page), for what a page change does to a chosen mark. */
const TWO = HAVE_ENGINE
  ? await (async () => {
      const g = await import(pathToFileURL(GLUE).href);
      g.initSync({ module: readFileSync(WASM) });
      return g.apply_pdf_ops(samplePdf({ field: false }), JSON.stringify({ ops: [{ op: "insert_blank", at: 1, count: 1 }] })).bytes;
    })()
  : null;

/** A box as page space, from the drawn page's box: points from its top-left. */
async function pointsOf(page, sel) {
  return page.run(`(() => {
    const p = document.querySelector(".dla-pdf-page").getBoundingClientRect();
    const r = document.querySelector(${J(sel)}).getBoundingClientRect();
    const k = p.width / 612;
    return [(r.left - p.left) / k, (r.top - p.top) / k, (r.right - p.left) / k, (r.bottom - p.top) / k].map((v) => Math.round(v * 10) / 10);
  })()`);
}
const centerOf = async (page, sel) => {
  const b = await page.run(`window.__box(${J(sel)})`);
  return { x: Math.round(b.x + b.w / 2), y: Math.round(b.y + b.h / 2) };
};
const CTRL = 2;
const SHIFT = 8;
const SELECTED_TEXT = `.pdfe-obj[data-kind="text_box"][data-selected]`;
const fontPx = (page) => page.run(`parseFloat(getComputedStyle(document.querySelector(".pdfe-o-text")).fontSize)`);

/** Edit pressed on a freshly mounted PDF, the editor's bar up. */
async function openEditor(page, o) {
  // A test that failed midway left its surface mounted: it goes first, so this one's controls are the only ones.
  await page.run(`(() => { try { window.__m?.dispose?.(); } catch {} window.__m = null; document.querySelectorAll(".t-shot").forEach((e) => e.remove()); sessionStorage.clear(); return true; })()`);
  await page.run(`window.__m = window.__t.mount(${J(o)}); true`);
  await page.until(pageDrawn(), 30_000);
  await page.until(`!!document.querySelector(".pdfe-toggle")`);
  await page.run(`document.querySelector(".pdfe-toggle").click()`);
  await page.until(`!!document.querySelector(".pdfe-bar")`, 30_000);
}
/** A text box typed where `at` is and put down (a press elsewhere): chosen, in Select. */
async function typeTextBox(page, at, words) {
  await page.run(`window.__btn("Text box").click()`);
  await page.click(at);
  await page.until(`document.activeElement?.classList.contains("pdfe-typing")`);
  await page.type(words);
  await page.run(`(document.activeElement.blur(), true)`);
  await page.until(`!!document.querySelector(${J(SELECTED_TEXT)}) && !!document.querySelector(".pdfe-sel")`);
}

describe("Acrobat parity in Chrome", { skip: (!process.env.CHROME && "CHROME is not set") || (!HAVE_ENGINE && "the prebuilt engine is not in the tree") }, () => {
  let h;
  before(async () => {
    h = await harness();
  });
  after(async () => {
    await h?.close();
  });

  test("a text box: placed, chosen, dragged, resized, typed again, restyled, nudged, duplicated, deleted, undone, saved", async () => {
    const { page } = h;
    await page.size(1440, 900);
    await openEditor(page, { placement: "fullpage", theme: "dark" });
    const k = await page.run(`document.querySelector(".dla-pdf-page").getBoundingClientRect().width / 612`);

    // Placed: chosen at once with its frame, eight handles and its quick actions; the tool back to Select.
    await typeTextBox(page, await pagePoint(page, 0.2, 0.2), "Hello from Pill");
    assert.equal(await page.run(`document.querySelector(".pdfe-o-text").textContent`), "Hello from Pill");
    // Corners always; an edge's middle handle only where that edge is drawn long enough (48px, a mouse).
    const sel = await page.run(`window.__box(${J(SELECTED_TEXT)})`);
    const want = ["ne", "nw", "se", "sw", ...(sel.w >= 48 ? ["n", "s"] : []), ...(sel.h >= 48 ? ["e", "w"] : [])].sort();
    assert.deepEqual(await page.run(`[...document.querySelectorAll(".pdfe-handle")].map((h) => h.dataset.handle).sort()`), want, J(sel));
    assert.equal(await page.run(`window.__btn("Select").getAttribute("aria-pressed")`), "true");
    assert.ok(await page.run(`!!window.__btn("Duplicate") && !!window.__btn("Delete") && !!window.__btn("Edit text")`));
    assert.equal(await page.run(`window.__staged()`), true);
    const placed = await pointsOf(page, SELECTED_TEXT);
    // One line typed: one line tall (the engine's 1.2 leading and 2pt padding at 12pt), never a second empty row.
    assert.ok(near(placed[3] - placed[1], O.textBoxHeight(1, 12), 1.5), `a one-line box is ${placed[3] - placed[1]}pt tall`);
    await page.until(`document.activeElement?.dataset?.kind === "text_box"`); // the placed box has the keys

    // Dragged: it moves under the pointer and stays where it is let go.
    const c0 = await centerOf(page, SELECTED_TEXT);
    const x0 = (await page.run(`window.__box(${J(SELECTED_TEXT)})`)).x;
    await page.drag([c0, { x: c0.x + 60, y: c0.y + 30 }, { x: c0.x + 120, y: c0.y + 60 }]);
    await page.until(`(() => { const b = window.__box(${J(SELECTED_TEXT)}); return b && Math.abs(b.x - ${x0 + 120}) < 2; })()`);
    const moved = await pointsOf(page, SELECTED_TEXT);
    assert.ok(near(moved[0] - placed[0], 120 / k, 1) && near(moved[1] - placed[1], 60 / k, 1), `moved: ${J(placed)} -> ${J(moved)}`);

    // Resized from its bottom-right handle.
    const se = await centerOf(page, `.pdfe-handle[data-handle="se"]`);
    await page.drag([se, { x: se.x + 40, y: se.y + 20 }, { x: se.x + 80, y: se.y + 40 }]);
    await page.until(`window.__box(${J(SELECTED_TEXT)}).w > ${(moved[2] - moved[0]) * k + 70}`);
    const grown = await pointsOf(page, SELECTED_TEXT);
    assert.ok(near(grown[0], moved[0], 1) && near(grown[2] - moved[2], 80 / k, 1.5), `resized: ${J(moved)} -> ${J(grown)}`);

    // Typed again with a double click, its words kept and added to.
    const c1 = await centerOf(page, SELECTED_TEXT);
    await page.click(c1);
    await page.click(c1);
    await page.until(`document.activeElement?.classList.contains("pdfe-typing") && document.activeElement.value === "Hello from Pill"`);
    await page.type(" and edited");
    await page.key("Enter", CTRL);
    await page.until(`document.querySelector(".pdfe-o-text")?.textContent === "Hello from Pill and edited"`);
    assert.equal(await page.run(`!!document.querySelector(${J(SELECTED_TEXT)})`), true, "still chosen after typing");

    // Restyled live from the bar: larger twice (one step), centred, blue.
    const f12 = await fontPx(page);
    await page.run(`window.__btn("Larger text").click()`);
    await page.until(`parseFloat(getComputedStyle(document.querySelector(".pdfe-o-text")).fontSize) > ${f12 + 0.5}`);
    await page.run(`window.__btn("Larger text").click()`);
    await page.until(`Math.abs(parseFloat(getComputedStyle(document.querySelector(".pdfe-o-text")).fontSize) - ${(f12 * 16) / 12}) < 0.5`);
    assert.equal(await page.run(`document.querySelector(".pdfe-size-pick select").value`), "16");
    await page.run(`window.__btn("Align center").click()`);
    await page.until(`getComputedStyle(document.querySelector(".pdfe-o-text")).textAlign === "center"`);
    await page.run(`window.__btn("Blue").click()`);
    await page.until(`getComputedStyle(document.querySelector(".pdfe-o-text")).color === "rgb(41, 102, 219)"`);
    // Undo walks back colour, alignment, then both size steps at once; Redo brings them all back.
    await page.key("z", CTRL);
    await page.until(`getComputedStyle(document.querySelector(".pdfe-o-text")).color !== "rgb(41, 102, 219)"`);
    await page.key("z", CTRL);
    await page.until(`getComputedStyle(document.querySelector(".pdfe-o-text")).textAlign !== "center"`);
    await page.key("z", CTRL);
    await page.until(`Math.abs(parseFloat(getComputedStyle(document.querySelector(".pdfe-o-text")).fontSize) - ${f12}) < 0.5`);
    assert.equal(await page.run(`!!document.querySelector(${J(SELECTED_TEXT)})`), true, "Undo keeps the object chosen");
    for (let i = 0; i < 3; i++) await page.key("z", CTRL | SHIFT);
    await page.until(`getComputedStyle(document.querySelector(".pdfe-o-text")).color === "rgb(41, 102, 219)" && getComputedStyle(document.querySelector(".pdfe-o-text")).textAlign === "center"`);

    // Nudged with the arrow keys (1pt, 10pt with Shift); the view's own arrow keys never turn the page meanwhile.
    const before = await pointsOf(page, SELECTED_TEXT);
    for (let i = 0; i < 3; i++) await page.key("ArrowRight");
    await page.key("ArrowDown", SHIFT);
    await page.until(`(() => { const b = window.__box(${J(SELECTED_TEXT)}); return Math.abs(b.y - ${(before[1] + 10) * k} - document.querySelector(".dla-pdf-page").getBoundingClientRect().top) < 1.5; })()`);
    const nudged = await pointsOf(page, SELECTED_TEXT);
    assert.ok(near(nudged[0] - before[0], 3, 0.6) && near(nudged[1] - before[1], 10, 0.6), `nudged: ${J(before)} -> ${J(nudged)}`);
    const oid = await page.run(`document.querySelector(${J(SELECTED_TEXT)}).dataset.obj`);
    await page.run(`document.querySelector(${J(SELECTED_TEXT)}).focus(); true`);
    await page.key("ArrowLeft");
    await page.until(`document.activeElement?.dataset?.obj === ${J(oid)}`);
    assert.equal(await page.run(`document.activeElement === document.querySelector(${J(SELECTED_TEXT)})`), true, "focus stays on the mark through a nudge");

    // Duplicated (Ctrl/Cmd+D), deleted (Delete), and back and forth with Undo and Redo.
    await page.key("d", CTRL);
    await page.until(`document.querySelectorAll(".pdfe-o-text").length === 2`);
    await page.until(`!!document.activeElement?.dataset?.obj && document.activeElement.dataset.obj !== ${J(oid)} && document.activeElement.hasAttribute("data-selected")`);
    await page.key("Delete");
    await page.until(`document.querySelectorAll(".pdfe-o-text").length === 1`);
    await page.key("z", CTRL);
    await page.until(`document.querySelectorAll(".pdfe-o-text").length === 2`);
    await page.key("z", CTRL | SHIFT);
    await page.until(`document.querySelectorAll(".pdfe-o-text").length === 1`);

    // A key chooses a tool (R: Draw's Box), Escape goes back to Select.
    await page.key("r");
    await page.until(`window.__btn("Box")?.getAttribute("aria-pressed") === "true"`);
    await page.key("Escape");
    await page.until(`window.__btn("Select").getAttribute("aria-pressed") === "true"`);

    // Saved by itself (no Save): the last revision holds the text box where it was left, as it was left, and the box
    // stays a live object the editor draws (a save never settles it into the page).
    const left = await pointsOf(page, `.pdfe-o-text`);
    assert.equal(await page.run(`!!window.__btn("Save")`), false, "no Save tool");
    let n = -1;
    for (let k = 0; k < 20; k++) {
      const m = await page.run(`window.__m.log.saved.length`);
      if (m === n && m >= 1) break;
      n = m;
      await new Promise((r) => setTimeout(r, 1500));
    }
    assert.equal(await page.run(`document.querySelectorAll(".pdfe-o-text").length`), 1, "still live after its save");
    const saved = await page.run(`window.__m.log.saved.at(-1)`);
    const g = await import(pathToFileURL(GLUE).href);
    g.initSync({ module: readFileSync(WASM) });
    const i = g.inspect_pdf(new Uint8Array(Buffer.from(saved.b64, "base64")));
    const boxes = i.annotations.filter((a) => a.subtype === "FreeText");
    assert.equal(boxes.length, 1, J(i.annotations));
    assert.equal(boxes[0].contents, "Hello from Pill and edited");
    assert.ok(nearAll(boxes[0].rect, left, 1.5), `saved where it was left: ${J(boxes[0].rect)} vs ${J(left)}`);
    assert.deepEqual(page.said.filter((s) => !/favicon|ResizeObserver/.test(s)), []);
    await page.run(`window.__m.dispose(); true`);
  });

  test("a box and an arrow: chosen after drawing, moved, resized, end moved, deleted from the bar", async () => {
    const { page } = h;
    await page.size(1440, 900);
    await openEditor(page, { placement: "fullpage", theme: "light" });
    await chooseTool(page, "Draw", "Box");
    await page.drag([await pagePoint(page, 0.15, 0.2), await pagePoint(page, 0.3, 0.24), await pagePoint(page, 0.4, 0.28)]);
    await page.until(`!!document.querySelector('.pdfe-obj[data-kind="rect"][data-selected]')`);
    assert.equal(await page.run(`!!document.querySelector('.pdfe-objs [data-kind="rect"] rect')`), true, "drawn by the editor, live");
    assert.equal(await page.run(`window.__btn("Stroke 2 pt").getAttribute("aria-checked")`), "true");
    await page.run(`window.__btn("Stroke 4 pt").click()`);
    await page.until(`getComputedStyle(document.querySelector('.pdfe-objs [data-kind="rect"] rect')).strokeWidth === "4px"`);
    const b0 = await pointsOf(page, `.pdfe-obj[data-kind="rect"]`);
    const c = await centerOf(page, `.pdfe-obj[data-kind="rect"]`);
    await page.drag([c, { x: c.x + 50, y: c.y + 20 }]);
    await page.until(`(() => { const p = document.querySelector(".dla-pdf-page").getBoundingClientRect(); const r = document.querySelector('.pdfe-obj[data-kind="rect"]').getBoundingClientRect(); return (r.left - p.left) / (p.width / 612) > ${b0[0] + 5}; })()`);
    // An arrow: its two ends are its handles.
    await chooseTool(page, "Draw", "Arrow");
    await page.drag([await pagePoint(page, 0.5, 0.2), await pagePoint(page, 0.6, 0.23), await pagePoint(page, 0.7, 0.26)]);
    await page.until(`!!document.querySelector('.pdfe-obj[data-kind="arrow"][data-selected]')`);
    assert.deepEqual(await page.run(`[...document.querySelectorAll(".pdfe-handle")].map((h) => h.dataset.handle)`), ["from", "to"]);
    const to = await centerOf(page, `.pdfe-handle[data-handle="to"]`);
    const line = () => page.run(`(() => { const l = document.querySelector('.pdfe-objs [data-kind="arrow"] line'); return [+l.getAttribute("x2"), +l.getAttribute("y2")]; })()`);
    const end0 = await line();
    await page.drag([to, { x: to.x + 30, y: to.y + 40 }]);
    await page.until(`(() => { const l = document.querySelector('.pdfe-objs [data-kind="arrow"] line'); return +l.getAttribute("y2") > ${end0[1] + 5}; })()`);
    await page.run(`window.__btn("Delete selected").click()`);
    await page.until(`!document.querySelector('.pdfe-objs [data-kind="arrow"]')`);
    assert.equal(await page.run(`!!document.querySelector('.pdfe-objs [data-kind="rect"]')`), true);
    await page.run(`window.__m.dispose(); true`);
  });

  test("Escape mid-drag drops the drag (nothing staged); Escape that deselects is the editor's (preventDefault)", async () => {
    const { page } = h;
    await page.size(1440, 900);
    await openEditor(page, { placement: "fullpage", theme: "dark" });
    await chooseTool(page, "Draw", "Box");
    await page.drag([await pagePoint(page, 0.15, 0.2), await pagePoint(page, 0.3, 0.24), await pagePoint(page, 0.4, 0.28)]);
    await page.until(`!!document.querySelector('.pdfe-obj[data-kind="rect"][data-selected]')`);
    const b0 = await pointsOf(page, `.pdfe-obj[data-kind="rect"]`);
    const c = await centerOf(page, `.pdfe-obj[data-kind="rect"]`);
    await page.run(`window.__esc = []; window.addEventListener("keydown", (e) => e.key === "Escape" && window.__esc.push(e.defaultPrevented)); true`);
    await page.drag([c, { x: c.x + 40, y: c.y + 20 }]);
    const moved = await pointsOf(page, `.pdfe-obj[data-kind="rect"]`);
    assert.ok(moved[0] > b0[0] + 5, "a plain drag moves it (control)");
    await page.key("z", CTRL);
    await page.until(`(() => { const p = document.querySelector(".dla-pdf-page").getBoundingClientRect(); const r = document.querySelector('.pdfe-obj[data-kind="rect"]').getBoundingClientRect(); return Math.abs((r.left - p.left) / (p.width / 612) - ${b0[0]}) < 0.6; })()`);
    await page.press(c);
    await page.moveTo({ x: c.x + 60, y: c.y + 30 });
    await page.until(`!!document.querySelector(".pdfe-overlay[data-grabbing]")`);
    // Pressed, moved, Escape, let go: the box is where it was and no Move step was made.
    await page.key("Escape");
    await page.release({ x: c.x + 60, y: c.y + 30 });
    await page.until(`!document.querySelector(".pdfe-overlay[data-grabbing]")`);
    await new Promise((r) => setTimeout(r, 150));
    assert.deepEqual(await pointsOf(page, `.pdfe-obj[data-kind="rect"]`), b0, "Escape dropped the drag");
    assert.equal(await page.run(`window.__btn("Redo").disabled`), false, "the undone move is still there to redo: nothing new was staged");
    // Escape again deselects, and says so (an Expanded frame's own Escape never also closes the file).
    await page.key("Escape");
    await page.until(`!document.querySelector('.pdfe-obj[data-selected]')`);
    assert.deepEqual(await page.run(`window.__esc`), [true, true]);
    await page.run(`window.__m.dispose(); true`);
  });

  test("keys outside the PDF are left alone: a menu's ArrowDown and a letter never move a chosen mark or change the tool", async () => {
    const { page } = h;
    await page.size(1440, 900);
    await openEditor(page, { placement: "panel", theme: "dark", width: 640, thread: true });
    await chooseTool(page, "Draw", "Box");
    await page.drag([await pagePoint(page, 0.15, 0.2), await pagePoint(page, 0.3, 0.24), await pagePoint(page, 0.4, 0.28)]);
    await page.until(`!!document.querySelector('.pdfe-obj[data-kind="rect"][data-selected]')`);
    const b0 = await pointsOf(page, `.pdfe-obj[data-kind="rect"]`);
    await page.run(`(() => {
      const m = document.createElement("div");
      m.id = "ext-menu"; m.setAttribute("role", "menu"); m.tabIndex = 0; m.textContent = "Menu";
      m.style.cssText = "position:fixed;left:8px;top:8px;z-index:9999";
      window.__menu = [];
      m.addEventListener("keydown", (e) => window.__menu.push([e.key, e.defaultPrevented]));
      document.body.append(m); m.focus(); return true;
    })()`);
    await page.key("ArrowDown");
    await page.key("a");
    await page.key("Delete");
    assert.deepEqual(await page.run(`window.__menu`), [["ArrowDown", false], ["a", false], ["Delete", false]], "the menu's keys reach it untouched");
    assert.deepEqual(await pointsOf(page, `.pdfe-obj[data-kind="rect"]`), b0, "the chosen mark never moved");
    assert.equal(await page.run(`!!document.querySelector('.pdfe-obj[data-kind="rect"][data-selected]')`), true, "nor was deleted");
    assert.equal(await page.run(`window.__btn("Select").getAttribute("aria-pressed")`), "true", "nor the tool changed");
    await page.run(`(document.getElementById("ext-menu").remove(), window.__m.dispose(), true)`);
  });

  test("inside a modal overlay (the surface stands in a dialog), the editor's keys still work and its Escape stays its own", async () => {
    const { page } = h;
    await page.size(1440, 900);
    await openEditor(page, { placement: "fullpage", theme: "dark", dialog: true });
    await chooseTool(page, "Draw", "Box");
    await page.drag([await pagePoint(page, 0.15, 0.2), await pagePoint(page, 0.3, 0.24), await pagePoint(page, 0.4, 0.28)]);
    await page.until(`!!document.querySelector('.pdfe-obj[data-kind="rect"][data-selected]')`);
    await page.until(`document.activeElement?.dataset?.kind === "rect"`);
    const b0 = await pointsOf(page, `.pdfe-obj[data-kind="rect"]`);
    await page.key("ArrowRight", SHIFT);
    await page.until(`(() => { const p = document.querySelector(".dla-pdf-page").getBoundingClientRect(); const r = document.querySelector('.pdfe-obj[data-kind="rect"]').getBoundingClientRect(); return Math.abs((r.left - p.left) / (p.width / 612) - ${b0[0] + 10}) < 0.6; })()`);
    // A drag dropped by Escape: the overlay's own Escape never fires.
    const b1 = await pointsOf(page, `.pdfe-obj[data-kind="rect"]`);
    const c = await centerOf(page, `.pdfe-obj[data-kind="rect"]`);
    await page.press(c);
    await page.moveTo({ x: c.x + 50, y: c.y + 25 });
    await page.until(`!!document.querySelector(".pdfe-overlay[data-grabbing]")`);
    await page.key("Escape");
    await page.release({ x: c.x + 50, y: c.y + 25 });
    await page.until(`!document.querySelector(".pdfe-overlay[data-grabbing]")`);
    assert.deepEqual(await pointsOf(page, `.pdfe-obj[data-kind="rect"]`), b1, "the drag was dropped");
    // Escape deselects (its own), then Delete on a chosen mark deletes it.
    await page.key("Escape");
    await page.until(`!document.querySelector('.pdfe-obj[data-selected]')`);
    assert.equal(await page.run(`window.__wrapEsc`), 0, "the overlay's Escape never fired while the editor used it");
    await page.click(await centerOf(page, `.pdfe-obj[data-kind="rect"]`));
    await page.until(`!!document.querySelector('.pdfe-obj[data-kind="rect"][data-selected]')`);
    await page.key("Delete");
    await page.until(`!document.querySelector('.pdfe-objs [data-kind="rect"]')`);
    // Nothing left for the editor: Escape is the overlay's again.
    await page.key("Escape");
    await page.until(`window.__wrapEsc === 1`);
    await page.run(`window.__m.dispose(); true`);
  });

  test("another page shown: nothing stays chosen, so no key or control acts on a mark out of sight", async () => {
    const { page } = h;
    await page.size(1440, 900);
    await openEditor(page, { placement: "fullpage", theme: "light", fileUrl: "/f/two.pdf" });
    await page.until(`(document.querySelector(".dla-pdf .dla-readout")?.textContent ?? "").includes("of 2")`);
    await chooseTool(page, "Draw", "Box");
    await page.drag([await pagePoint(page, 0.15, 0.2), await pagePoint(page, 0.3, 0.24), await pagePoint(page, 0.4, 0.28)]);
    await page.until(`!!document.querySelector('.pdfe-obj[data-kind="rect"][data-selected]')`);
    await page.run(`window.__btn("Next page").click()`);
    await page.until(`document.querySelector(".dla-pageno input")?.value === "2"`);
    await page.until(`!document.querySelector(".pdfe-sel") && window.__btn("Delete selected").disabled`);
    await page.run(`document.querySelector(".dla-pdf-view").focus(); true`);
    await page.key("Delete");
    await page.key("ArrowRight");
    await page.run(`window.__btn("Previous page").click()`);
    await page.until(`document.querySelector(".dla-pageno input")?.value === "1"`);
    assert.equal(await page.run(`!!document.querySelector('.pdfe-objs [data-kind="rect"]')`), true, "the box on page 1 is still there");
    await page.run(`window.__m.dispose(); true`);
  });
});

// ------------------------------------------------------------------------------------------------- Layer 3 pictures

const SHOTS = process.env.PDF_SHOTS_DIR;
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, coarse: false, placement: "fullpage" },
  { name: "tablet-portrait", width: 834, height: 1194, coarse: true, placement: "fullpage" },
  { name: "phone", width: 390, height: 844, coarse: true, placement: "mobile" },
];
const MODES = [
  { name: "dark", mode: "ink", theme: "dark" },
  { name: "light", mode: "paper", theme: "light" },
];

describe("Acrobat parity pictures", { skip: (!SHOTS && "PDF_SHOTS_DIR is not set") || (!process.env.CHROME && "CHROME is not set") || (!HAVE_ENGINE && "no engine") }, () => {
  for (const coarse of [false, true]) {
    test(`${coarse ? "finger" : "mouse"} devices: the bar and a chosen text box among live marks`, async () => {
      mkdirSync(SHOTS, { recursive: true });
      const h = await harness(coarse ? COARSE_FLAGS : []);
      const { page } = h;
      const found = [];
      try {
        for (const d of DEVICES.filter((x) => x.coarse === coarse)) {
          for (const m of MODES) {
            await page.size(d.width, d.height, d.coarse);
            await page.run(`document.documentElement.dataset.mode = ${J(m.mode)}; true`);
            await openEditor(page, { placement: d.placement, theme: m.theme });
            await new Promise((r) => setTimeout(r, 300));
            const base = `acrobat-${d.name}-${m.name}`;
            await chooseTool(page, "Draw", "Box");
            await page.drag([await pagePoint(page, 0.1, 0.17), await pagePoint(page, 0.25, 0.22), await pagePoint(page, 0.42, 0.27)]);
            await page.until(`!!document.querySelector('.pdfe-objs [data-kind="rect"]')`);
            await chooseTool(page, "Draw", "Arrow");
            await page.drag([await pagePoint(page, 0.5, 0.26), await pagePoint(page, 0.6, 0.23), await pagePoint(page, 0.68, 0.19)]);
            await page.until(`!!document.querySelector('.pdfe-objs [data-kind="arrow"]')`);
            await chooseTool(page, "Stamp");
            await page.run(`window.__btn("Approved").click()`);
            await page.click(await pagePoint(page, 0.8, 0.2));
            await page.until(`!!document.querySelector('.pdfe-objs [data-kind="stamp"]')`);
            await typeTextBox(page, await pagePoint(page, 0.1, 0.31), "Reviewed in Pill");
            await page.run(`window.__btn("Larger text").click()`);
            await page.until(`document.querySelector(".pdfe-size-pick select")?.value === "14"`);
            await page.until(`document.getAnimations().every((a) => a.playState !== "running")`);
            await new Promise((r) => setTimeout(r, 300));
            await page.shot(join(SHOTS, `${base}-1-selected.png`));
            await chooseTool(page, "Mark text", "Highlight");
            await page.shot(join(SHOTS, `${base}-2-markup.png`));
            // A note in the page's margin: its actions stay inside the page (nothing clipped at the edge).
            await page.run(`window.__btn("Note").click()`);
            await page.click(await pagePoint(page, 0.01, 0.34));
            await page.until(`document.activeElement?.classList.contains("pdfe-typing")`);
            await page.type("Check the total");
            await page.run(`(document.activeElement.blur(), true)`);
            await page.until(`!!document.querySelector('.pdfe-obj[data-kind="note"][data-selected]') && !!document.querySelector(".pdfe-sel-actions")`);
            await page.until(`document.getAnimations().every((a) => a.playState !== "running")`);
            await page.shot(join(SHOTS, `${base}-3-margin.png`));
            const margin = await page.run(`(() => {
              const p = document.querySelector(".dla-pdf-page").getBoundingClientRect();
              const a = document.querySelector(".pdfe-sel-actions").getBoundingClientRect();
              return { inside: a.left >= p.left - 0.5 && a.right <= p.right + 0.5, edit: !!window.__btn("Edit text") };
            })()`);
            found.push({
              view: base,
              ...(await page.run(`(() => {
                const doc = document.scrollingElement;
                const coarse = matchMedia("(pointer: coarse)").matches;
                const g = document.querySelector(".pdfe-groups");
                const overflows = g.scrollWidth > g.clientWidth + 1;
                const small = coarse ? [...document.querySelectorAll(".pdfe-bar button, .pdfe-sel-actions button")].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== "hidden").map((b) => b.getBoundingClientRect()).filter((r) => r.width > 0 && (r.height < 43.5 || r.width < 43.5)).length : 0;
                return { coarse, overflow: Math.max(0, Math.round(doc.scrollWidth - doc.clientWidth)), smallTargets: small, rowCue: !overflows || g.hasAttribute("data-more"), chromeSelect: getComputedStyle(document.querySelector(".pdfe-bar")).userSelect };
              })()`)),
              marginActionsInside: margin.inside,
              marginEditReachable: margin.edit,
            });
            await page.run(`window.__m.dispose(); true`);
          }
        }
      } finally {
        writeFileSync(join(SHOTS, `acrobat-manifest-${coarse ? "finger" : "mouse"}.json`), JSON.stringify(found, null, 2));
        await h.close();
      }
      for (const f of found) {
        assert.equal(f.overflow, 0, `${f.view}: horizontal overflow`);
        assert.equal(f.smallTargets, 0, `${f.view}: finger targets under 44px`);
        assert.equal(f.rowCue, true, `${f.view}: a tool row runs past the bar with no cue`);
        assert.equal(f.chromeSelect, "none", `${f.view}: the bar's words select as text`);
        assert.equal(f.marginActionsInside, true, `${f.view}: a margin note's actions run past the page`);
        assert.equal(f.marginEditReachable, true, `${f.view}: a margin note's Edit text can't be reached`);
      }
    });
  }
});

// ------------------------------------------------------------------------------- the bar's rows, right to left

// itm_01MADHKFXEHRZ2PM096W8CXVXA: the bar's two rows (`ScrollRow`) kept their own copy of the end marks on a signed
// `scrollLeft`, so right to left (0 at the start, negative toward the end) `data-scrolled` never set and `data-more`
// never cleared at the far end, and the stylesheet faded only left to right. Now they mark through ChromeTools'
// `watchScrollEnds` and fade mirrored. Checked in a real Chrome on every device: at the start the far end alone is
// marked, at the far end the near end alone, in between both, each row's mask runs `to left`, and left to right is as
// it was. A row that fits its bar (or runs a hair past it) is narrowed, its own size changing heard too, so every device checks
// the marks.
// With `PDF_SHOTS_DIR`: Desktop, Tablet and Phone x Dark and Light pictures of the bar with a row mid-scroll.

describe("the bar's rows right to left: end marks and mirrored fades", { skip: (!process.env.CHROME && "CHROME is not set") || (!HAVE_ENGINE && "no engine") }, () => {
  for (const coarse of [false, true]) {
    test(`${coarse ? "finger" : "mouse"} devices`, async () => {
      if (SHOTS) mkdirSync(SHOTS, { recursive: true });
      const h = await harness(coarse ? COARSE_FLAGS : []);
      const { page } = h;
      const found = [];
      const marks = (sel) => `(() => { const r = document.querySelector(${J(sel)}); return { more: r.hasAttribute("data-more"), scrolled: r.hasAttribute("data-scrolled") }; })()`;
      const settle = () => page.until(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
      try {
        for (const d of DEVICES.filter((x) => x.coarse === coarse)) {
          for (const m of SHOTS ? MODES : MODES.slice(0, 1)) {
            await page.size(d.width, d.height, d.coarse);
            await page.run(`document.documentElement.dataset.mode = ${J(m.mode)}; document.documentElement.dir = "rtl"; true`);
            await openEditor(page, { placement: d.placement, theme: m.theme });
            await chooseTool(page, "Draw");
            await page.until(`!!document.querySelector(".pdfe-sub")`);
            await page.until(`document.getAnimations().every((a) => a.playState !== "running")`);
            await settle();
            const view = `rtl-${d.name}-${m.name}`;
            for (const sel of [".pdfe-groups", ".pdfe-sub"]) {
              const fits = await page.run(`(() => { const r = document.querySelector(${J(sel)}); return r.scrollWidth - r.clientWidth < 40; })()`);
              // A row that fits (or runs only a hair past): narrowed to half its tools, so the marks are read on every device.
              if (fits) await page.run(`(() => { const r = document.querySelector(${J(sel)}); r.style.maxWidth = Math.floor(r.scrollWidth / 2) + "px"; return true; })()`);
              await page.until(`(() => { const r = document.querySelector(${J(sel)}); return r.scrollWidth > r.clientWidth + 1 && r.hasAttribute("data-more"); })()`);
              const start = await page.run(marks(sel));
              const mask = await page.run(`(() => { const s = getComputedStyle(document.querySelector(${J(sel)})); return s.maskImage || s.webkitMaskImage || ""; })()`);
              // Right to left the far end is the left one: Chrome's scrollLeft runs from 0 down to -(scrollWidth - clientWidth).
              await page.run(`(() => { const r = document.querySelector(${J(sel)}); r.scrollLeft = -(r.scrollWidth - r.clientWidth); return true; })()`);
              await page.until(`(() => { const r = document.querySelector(${J(sel)}); return r.hasAttribute("data-scrolled") && !r.hasAttribute("data-more"); })()`, 5_000).catch(() => {});
              const end = await page.run(marks(sel));
              const atEnd = await page.run(`document.querySelector(${J(sel)}).scrollLeft`);
              await page.run(`(() => { const r = document.querySelector(${J(sel)}); r.scrollLeft = -Math.round((r.scrollWidth - r.clientWidth) / 2); return true; })()`);
              await page.until(`(() => { const r = document.querySelector(${J(sel)}); return r.hasAttribute("data-scrolled") && r.hasAttribute("data-more"); })()`, 5_000).catch(() => {});
              const mid = await page.run(marks(sel));
              found.push({ view, row: sel, narrowed: fits, start, end, mid, atEnd, mask: mask.slice(0, 40) });
            }
            await settle();
            if (SHOTS) await page.shot(join(SHOTS, `acrobat-${view}-bar.png`));
            // Left to right again, as it was: the mask runs to the right.
            await page.run(`document.documentElement.removeAttribute("dir"); true`);
            const ltr = await page.run(`(() => { const s = getComputedStyle(document.querySelector(".pdfe-groups")); return s.maskImage || s.webkitMaskImage || ""; })()`);
            found.push({ view: view.replace(/^rtl/, "ltr"), row: ".pdfe-groups", ltrMask: ltr.slice(0, 40) });
            await page.run(`window.__m.dispose(); true`);
          }
        }
      } finally {
        await page.run(`document.documentElement.removeAttribute("dir"); true`).catch(() => {});
        if (SHOTS) writeFileSync(join(SHOTS, `acrobat-rtl-manifest-${coarse ? "finger" : "mouse"}.json`), JSON.stringify(found, null, 2));
        await h.close();
      }
      const TURNED = /^linear-gradient\((?:270deg|to left)/;
      for (const f of found) {
        console.log(JSON.stringify(f));
        if ("ltrMask" in f) {
          assert.ok(f.ltrMask.startsWith("linear-gradient(") && !TURNED.test(f.ltrMask), `${f.view}: left to right fades as it did (${f.ltrMask})`);
          continue;
        }
        const at = `${f.view} ${f.row}${f.narrowed ? " (narrowed)" : ""}`;
        assert.deepEqual(f.start, { more: true, scrolled: false }, `${at}: at the start only the far end is marked`);
        assert.ok(f.atEnd < -1, `${at}: scrolled right to left (scrollLeft ${f.atEnd})`);
        assert.deepEqual(f.end, { more: false, scrolled: true }, `${at}: at the far end only the near end is marked`);
        assert.deepEqual(f.mid, { more: true, scrolled: true }, `${at}: in between both ends are marked`);
        assert.match(f.mask, TURNED, `${at}: the fade is mirrored (${f.mask})`);
      }
    });
  }
});
