// Slides 1E (Deliverables Iter 2B): the presentation editor's ops wiring for the engine's Track 1E operations. With no
// page: the op builders (`officeOps.ts`: `pptx_add_shape`, `pptx_reorder_shape`, `pptx_duplicate_shape`,
// `pptx_set_slide_background`, a shape's `alignment` and `font_family`) and the view logic (`deckModel.ts`: where an
// inserted shape goes, what a stack allows, what the engine duplicates itself, the look read back from the deck). On
// the real engine (the prebuilt `pill_office_wasm_bg.wasm`): every one of them round-trips, one undo step each, and the
// TypeScript op union names every operation the engine's capability map lists. In the editor's source and CSS: the
// toolbar's and menus' new controls, and the menu bar folded into Menus on a coarse pointer or a narrow surface. In the
// app (CHROME set, the hub built): a shape inserted from the toolbar and picked, text alignment and a font from the
// toolbar, a true duplicate (Cmd/Ctrl+D) of a drawn shape, Cmd/Ctrl+Shift+↓ ↑ to the back and front, a slide's
// background from the toolbar and reset, and the iPad's and phone's folded Menus. With SLIDES_SHOTS=<folder>, the
// 4-layer gate's pictures: Desktop 1440×900, iPad Landscape 1180×820 and Portrait 834×1194 and Phone 390×844 (a
// finger), Dark and Light.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { inflateRawSync } from "node:zlib";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const WASM = resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SRC = (f) => asEnglish(readFileSync(resolve(OFFICE, f), "utf8"), { tr: "" });

const [W, JR, S, O, D, F] = await loadMany([
  "deliverables/office/wasmClient",
  "deliverables/office/opJournal",
  "deliverables/office/editSession",
  "deliverables/office/officeOps",
  "deliverables/office/deckModel",
  "deliverables/office/officeFonts",
]);

const SIZE = { w: 12_192_000, h: 6_858_000 };
const B = (x, y, cx, cy) => ({ x, y, cx, cy });

// ------------------------------------------------------------------------------------------------- no page

describe("1E: the op builders", () => {
  test("pptx_add_shape: a preset at a whole box; a line takes no fill and no text; nothing for an unknown preset", () => {
    assert.deepEqual(O.addShapeOps(0, 256, "rect", B(10.4, 20.6, 300.2, 400.7), { fill: "#3a6db8", text: "Go", name: " Box " }), [
      { op: "pptx_add_shape", slide_index: 0, slide_id: 256, preset: "rect", x: 10, y: 21, cx: 300, cy: 401, fill: "3A6DB8", text: "Go", name: "Box" },
    ]);
    assert.deepEqual(O.addShapeOps(1, 257, "line", B(0, 0, 100, 0), { fill: "FF0000", text: "no" }), [{ op: "pptx_add_shape", slide_index: 1, slide_id: 257, preset: "line", x: 0, y: 0, cx: 100, cy: 0 }]);
    assert.deepEqual(O.addShapeOps(0, 256, "ellipse", B(0, 0, 10, 10), { fill: "none" })[0].fill, "none");
    assert.equal(O.addShapeOps(0, 256, "ellipse", B(0, 0, 10, 10), { fill: "red" })[0].fill, undefined, "a colour the engine refuses is left out");
    assert.equal(O.addShapeOps(0, 256, "round_rect", B(0, 0, -5, 10))[0].cx, 0, "a size never below 0");
    assert.deepEqual(O.addShapeOps(0, 256, "star", B(0, 0, 10, 10)), []);
    assert.deepEqual(O.addShapeOps(0, 256, "rect", B(0, Number.NaN, 10, 10)), []);
    for (const p of ["rect", "round_rect", "ellipse", "line", "right_arrow"]) assert.equal(O.isShapePreset(p), true, p);
    assert.equal(O.isShapePreset("roundRect"), false, "the engine's presets are snake_case; DrawingML's names are read back");
  });

  test("pptx_reorder_shape, pptx_duplicate_shape and pptx_set_slide_background", () => {
    for (const order of ["front", "back", "forward", "backward"])
      assert.deepEqual(O.reorderShapeOps(0, 256, { id: 4 }, order), [{ op: "pptx_reorder_shape", slide_index: 0, slide_id: 256, shape: { id: 4 }, order }]);
    assert.deepEqual(O.reorderShapeOps(0, 256, { id: 4 }, "top"), []);
    assert.deepEqual(O.duplicateShapeOps(2, 258, { index: 3 }), [{ op: "pptx_duplicate_shape", slide_index: 2, slide_id: 258, shape: { index: 3 } }], "the engine's own offset");
    assert.deepEqual(O.duplicateShapeOps(2, 258, { id: 9 }, 243_840.4, -0.2), [{ op: "pptx_duplicate_shape", slide_index: 2, slide_id: 258, shape: { id: 9 }, dx_emu: 243_840, dy_emu: -0 }]);
    assert.deepEqual(O.slideBackgroundOps(0, 256, "#1f2937"), [{ op: "pptx_set_slide_background", slide_index: 0, slide_id: 256, color: "1F2937" }]);
    assert.deepEqual(O.slideBackgroundOps(0, 256, "none"), [{ op: "pptx_set_slide_background", slide_index: 0, slide_id: 256, color: "none" }]);
    for (const bad of ["#fff", "blue", ""]) assert.deepEqual(O.slideBackgroundOps(0, 256, bad), [], bad);
  });

  test("a shape's alignment and font: only what the engine takes; one style op each", () => {
    for (const a of ["left", "center", "right", "justify"]) assert.deepEqual(O.cleanShapeStyle({ alignment: a }), { alignment: a });
    assert.equal(O.cleanShapeStyle({ alignment: "ctr" }), null, "DrawingML's algn is the engine's to write");
    assert.deepEqual(O.cleanShapeStyle({ font_family: "  Arial  " }), { font_family: "Arial" });
    assert.equal(O.cleanShapeStyle({ font_family: "   " }), null);
    assert.equal(O.cleanShapeStyle({ font_family: "A\u0007B" }), null, "a control character");
    assert.equal(O.fontName("x".repeat(255)), "x".repeat(255));
    assert.equal(O.fontName("x".repeat(256)), null, "the engine's 255");
    assert.deepEqual(O.cleanRunFormat({ font_family: "Georgia", bold: true }), { bold: true, font_family: "Georgia" });
    assert.deepEqual(O.shapeAlignmentOps(0, 256, { id: 2 }, "center"), [{ op: "pptx_set_shape_style", slide_index: 0, slide_id: 256, shape: { id: 2 }, style: { alignment: "center" } }]);
    assert.deepEqual(O.shapeFontOps(0, 256, { id: 2 }, "Times New Roman"), [{ op: "pptx_set_shape_style", slide_index: 0, slide_id: 256, shape: { id: 2 }, style: { font_family: "Times New Roman" } }]);
    assert.deepEqual(O.shapeFontOps(0, 256, { id: 2 }, ""), []);
    // The look a copy carries says its font and alignment too.
    assert.deepEqual(D.lookStyle({ font_family: "Arial", alignment: "right", bold: true }), { text: { bold: true }, font_family: "Arial", alignment: "right" });
  });
});

describe("1E: the view logic", () => {
  test("an inserted shape: centred on the slide, sized to it; an ellipse a circle, a line flat", () => {
    for (const p of D.SHAPE_PRESETS) {
      const b = D.shapeInsertBox(p.id, SIZE);
      assert.ok(Math.abs(b.x + b.cx / 2 - SIZE.w / 2) <= 1 && Math.abs(b.y + b.cy / 2 - SIZE.h / 2) <= 1, `${p.id} centred`);
      for (const v of Object.values(b)) assert.equal(Number.isInteger(v), true, `${p.id}: whole EMUs`);
      assert.ok(b.cx > 0 && b.cx < SIZE.w / 2, `${p.id} a proportion of the slide`);
    }
    const e = D.shapeInsertBox("ellipse", SIZE);
    assert.equal(e.cx, e.cy, "a circle");
    assert.equal(D.shapeInsertBox("line", SIZE).cy, 0);
    assert.deepEqual(
      D.SHAPE_PRESETS.map((p) => [p.id, p.drawn, p.label]),
      [
        ["rect", "rect", "Rectangle"],
        ["round_rect", "roundRect", "Rounded rectangle"],
        ["ellipse", "ellipse", "Ellipse"],
        ["line", "line", "Line"],
        ["right_arrow", "rightArrow", "Arrow"],
      ],
    );
  });

  test("the stack: forward and front not from the top, backward and back not from the bottom; where each lands", () => {
    const slide = { shapes: [0, 1, 2, 3].map((i) => ({ shape_index: i })) };
    assert.equal(D.canReorder(slide, 3, "front"), false);
    assert.equal(D.canReorder(slide, 3, "forward"), false);
    assert.equal(D.canReorder(slide, 3, "back"), true);
    assert.equal(D.canReorder(slide, 0, "backward"), false);
    assert.equal(D.canReorder(slide, 0, "back"), false);
    assert.equal(D.canReorder(slide, 1, "forward"), true);
    assert.equal(D.canReorder({ shapes: [{ shape_index: 0 }] }, 0, "front"), false, "one shape: nothing to order");
    assert.deepEqual(["front", "forward", "backward", "back"].map((o) => D.reorderedIndex(1, 4, o)), [3, 2, 0, 0]);
    assert.deepEqual(
      D.Z_ORDERS.map((z) => [z.id, z.label]),
      [
        ["front", "Bring to front"],
        ["forward", "Bring forward"],
        ["backward", "Send backward"],
        ["back", "Send to back"],
      ],
    );
    assert.equal(D.shortcutWords("mod+shift+ArrowUp", true), "⌘⇧↑");
    assert.equal(D.shortcutWords("mod+ArrowDown", false), "Ctrl+↓");
    assert.equal(D.ariaShortcut("mod+ArrowDown"), "Meta+ArrowDown Control+ArrowDown");
  });

  test("the engine duplicates a drawn shape, picture or line itself, never a placeholder; offset as the first paste", () => {
    const bounds = B(914_400, 914_400, 3_000_000, 600_000);
    assert.equal(D.canEngineDuplicate({ kind: "shape", placeholder: null, bounds }), true);
    assert.equal(D.canEngineDuplicate({ kind: "picture", bounds }), true);
    assert.equal(D.canEngineDuplicate({ kind: "connector", bounds: B(0, 0, 2_000_000, 0) }), true, "a flat line");
    assert.equal(D.canEngineDuplicate({ kind: "shape", placeholder: "title", bounds }), false);
    for (const kind of ["group", "graphic_frame", "other"]) assert.equal(D.canEngineDuplicate({ kind, bounds }), false, kind);
    assert.equal(D.canEngineDuplicate({ kind: "shape", bounds: null }), false);
    assert.equal(D.canEngineDuplicate(null), false);
    assert.deepEqual(D.duplicateOffset(bounds, SIZE), { dx: 243_840, dy: 137_160 });
    assert.deepEqual(D.duplicateOffset(B(SIZE.w - 1_000_000, SIZE.h - 500_000, 1_000_000, 500_000), SIZE), { dx: 0, dy: 0 }, "kept on the slide");
  });

  test("the look read back: a shape's own fill, a slide's own background, upper case; the fonts are the ones Pill ships", () => {
    assert.deepEqual(D.seedLook({ fill: "3a6db8" }), { fill: "3A6DB8" });
    assert.deepEqual(D.seedLook({ fill: "none" }), { fill: "none" });
    assert.deepEqual(D.seedLook({}), {});
    assert.deepEqual(D.seedLook({ fill: "accent1" }), {});
    // Iter 2A's read back: outline, alignment (DrawingML's words), font, size, colour, B/I/U; mixed or unset stays out.
    assert.deepEqual(
      D.seedLook({ fill: "3a6db8", line_color: "none", line_width_emu: 25_400, alignment: "ctr", font_family: " Arial ", font_size_pt: 32, font_color: "c0392b", bold: true, italic: false, underline: false }),
      { fill: "3A6DB8", line_color: "none", line_width: 25_400, alignment: "center", font_family: "Arial", size_pt: 32, color: "C0392B", bold: true, italic: false, underline: false },
    );
    assert.deepEqual(
      ["l", "ctr", "r", "just", "dist", "constructor"].map((a) => D.seedLook({ alignment: a }).alignment),
      ["left", "center", "right", "justify", undefined, undefined],
    );
    assert.deepEqual(D.seedLook({ font_family: "", font_size_pt: 0, font_color: "accent2", bold: null }), {}, "unset reads as nothing");
    assert.equal(D.slideBackground({ background: "1f2937" }), "1F2937");
    assert.equal(D.slideBackground({}), null);
    assert.equal(D.slideBackground(null), null);
    for (const f of D.SLIDE_FONTS) assert.ok(F.OFFICE_FONT_FAMILIES.has(f.toLowerCase()), `${f}: a twin ships`);
    assert.deepEqual([...D.SLIDE_FONTS], [...D.SLIDE_FONTS].sort((a, b) => a.localeCompare(b)));
    for (const c of D.BACKGROUND_SWATCHES) assert.match(c, /^[0-9A-F]{6}$/);
    assert.deepEqual(
      D.TEXT_ALIGNMENTS.map((a) => [a.id, a.icon]),
      [
        ["left", "i-al-l"],
        ["center", "i-al-c"],
        ["right", "i-al-r"],
        ["justify", "i-al-j"],
      ],
    );
  });
});

// ------------------------------------------------------------------------------------------------- the real engine

function memoryStorage() {
  const m = new Map();
  return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v), removeItem: (k) => m.delete(k) };
}
const KEY = { deliverableId: "del_1e", baseRevisionId: "rev_1", baseSha256: "cd".repeat(32) };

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

/** "Launch Review Deck.pptx" as the showcase seeds it (as `slides-parity.test.mjs`): six slides and a text box. */
function launchDeck(glue) {
  const apply = (b, ops) => glue.apply_operations(b, J(ops));
  let b = glue.create_blank("pptx");
  const shapes = glue.inspect_document(b).deck.slides[0].shapes.filter((x) => x.has_text_frame);
  const [title, sub] = [shapes[0]?.shape_index, shapes[1]?.shape_index];
  const slides = [
    ["Launch review", "Q4, the Gulf first"],
    ["Where we stand", "Revenue up 18% on the quarter\nEight regions on one calendar\nCollections down to 71 days"],
    ["Three steps to launch", "Price: four plans, not eleven\nPartners: one in each new region\nPeople: seven roles from November"],
    ["What it costs", "Maghreb: 18,000 for the year\nMoved from the Levant: 2,000\nContingency held at 5%"],
    ["Risks", "The exchange rate, held at 3.67\nTwo renewals due in December\nSupplier lead times through winter"],
    ["What we ask", "Approve the Maghreb line\nMove 2,000 from the Levant\nOpen hiring in November"],
  ];
  const ops = [];
  for (let i = 1; i < slides.length; i++) ops.push({ op: "pptx_duplicate_slide", slide_index: i - 1 });
  b = apply(b, ops);
  const words = [];
  slides.forEach(([t, s], i) => {
    if (title !== undefined) words.push({ op: "pptx_replace_shape_text", slide_index: i, shape: { index: title }, new_text: t });
    if (sub !== undefined) words.push({ op: "pptx_replace_shape_text", slide_index: i, shape: { index: sub }, new_text: s });
  });
  words.push({ op: "pptx_add_text_box", slide_index: 0, x: 914_400, y: 5_486_400, cx: 3_200_400, cy: 548_640, text: "Owner: Regional leads" });
  b = apply(b, words);
  return Buffer.from(b);
}

/** A part of a package, as text (the central directory's entries, stored or deflated). */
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

const engineSkip = existsSync(WASM) ? false : "no prebuilt pill-office-wasm in the tree";

describe("1E: every op on the real engine (prebuilt pill-office-wasm)", { skip: engineSkip }, () => {
  const open = async (name) => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(launchDeck(glue), e, new JR.OpJournal({ ...KEY, deliverableId: name }, memoryStorage()));
    return { glue, session, deck: () => session.view.inspection.deck, slide: (i = 0) => session.view.inspection.deck.slides[i] };
  };
  const added = (before, after) => after.shapes.find((x) => !before.shapes.some((y) => y.shape_id === x.shape_id));

  test("the TypeScript op union names every operation the engine's capability map lists, one for one", async () => {
    const { glue } = await engine();
    const types = SRC("officeTypes.ts");
    const union = types.slice(types.indexOf("export type OfficePatch ="), types.indexOf("export interface OperationBatch"));
    const listed = new Set();
    for (const kind of ["xlsx", "docx", "pptx"]) for (const op of glue.inspect_document(glue.create_blank(kind)).capabilities.operations) listed.add(op);
    for (const op of ["pptx_add_shape", "pptx_reorder_shape", "pptx_duplicate_shape", "pptx_set_slide_background", "xlsx_merge_cells", "docx_insert_table"]) assert.ok(listed.has(op), `the engine lists ${op}`);
    for (const op of listed) assert.match(union, new RegExp(`"${op}"`), `${op} is typed`);
    const typed = new Set([...union.matchAll(/"((?:xlsx|docx|pptx)_[a-z_]+|expect_hash)"/g)].map((m) => m[1]));
    for (const op of typed) assert.ok(listed.has(op), `${op} is an operation the engine takes`);
  });

  test("Insert › Shape: each preset lands where it was put, reads back as its geometry, one undo step", async () => {
    const t = await open("insert");
    const size = D.slideSize(t.deck());
    for (const p of D.SHAPE_PRESETS) {
      const s0 = t.slide(1);
      const box = D.shapeInsertBox(p.id, size);
      const r = await t.session.stage({ label: "Insert shape", ops: O.addShapeOps(1, s0.slide_id, p.id, box) });
      assert.equal(r.ok, true, `${p.id}: ${r.message}`);
      const s1 = t.slide(1);
      const shape = added(s0, s1);
      assert.ok(shape, `${p.id} on the slide`);
      assert.equal(shape.preset, p.drawn, p.id);
      assert.equal(shape.kind, p.id === "line" ? "connector" : "shape", p.id);
      assert.deepEqual(shape.bounds, box, p.id);
      assert.equal(shape.shape_index, D.nextShapeIndex(s0), `${p.id} on top`);
      assert.equal(D.canEngineDuplicate(shape), true, `${p.id} the engine copies`);
      await t.session.undo();
      assert.equal(t.slide(1).shapes.length, s0.shapes.length, `${p.id} undone in one`);
    }
  });

  test("a fill set reads back as the shape's own, seeding the controls; a true duplicate keeps it, offset, on top", async () => {
    const t = await open("dup");
    const size = D.slideSize(t.deck());
    const s0 = t.slide(0);
    let r = await t.session.stage({ label: "Insert shape", ops: O.addShapeOps(0, s0.slide_id, "round_rect", D.shapeInsertBox("round_rect", size)) });
    assert.equal(r.ok, true, r.message);
    const rect = added(s0, t.slide(0));
    r = await t.session.stage({ label: "Fill", ops: O.shapeStyleOps(0, s0.slide_id, O.shapeById(rect.shape_id, rect.shape_index), { fill: "3A6DB8" }) });
    assert.equal(r.ok, true, r.message);
    const filled = t.slide(0).shapes.find((x) => x.shape_id === rect.shape_id);
    assert.equal(filled.fill?.toUpperCase(), "3A6DB8");
    // Iter 2A reads back the fill and the alignment the engine gave the new shape (centred); no font or size yet.
    assert.deepEqual(D.seedLook(filled), { fill: "3A6DB8", alignment: "center" });
    const s1 = t.slide(0);
    const { dx, dy } = D.duplicateOffset(filled.bounds, size);
    r = await t.session.stage({ label: "Duplicate shape", ops: O.duplicateShapeOps(0, s1.slide_id, O.shapeById(filled.shape_id, filled.shape_index), dx, dy) });
    assert.equal(r.ok, true, r.message);
    const s2 = t.slide(0);
    const copy = added(s1, s2);
    assert.ok(copy && copy.shape_id !== filled.shape_id, "a fresh id");
    assert.equal(copy.preset, "roundRect");
    assert.equal(copy.fill?.toUpperCase(), "3A6DB8", "its whole look kept");
    assert.deepEqual(copy.bounds, { ...filled.bounds, x: filled.bounds.x + dx, y: filled.bounds.y + dy });
    assert.equal(copy.shape_index, s2.shapes.length - 1, "on top of the stack");
    const staged = t.session.state.staged;
    await t.session.undo();
    assert.equal(t.slide(0).shapes.length, s1.shapes.length, "undone in one");
    assert.equal(t.session.state.staged, staged - 1);
    // A line duplicates as a line; the text box from the deck duplicates too (no longer by remaking it).
    r = await t.session.stage({ label: "Insert shape", ops: O.addShapeOps(0, s1.slide_id, "line", D.shapeInsertBox("line", size)) });
    const line = added(s1, t.slide(0));
    r = await t.session.stage({ label: "Duplicate shape", ops: O.duplicateShapeOps(0, s1.slide_id, O.shapeById(line.shape_id, line.shape_index)) });
    assert.equal(r.ok, true, r.message);
    assert.equal(t.slide(0).shapes.filter((x) => x.kind === "connector").length, 2);
    const owner = t.slide(0).shapes.find((x) => x.text === "Owner: Regional leads");
    assert.equal(D.canEngineDuplicate(owner), true);
    r = await t.session.stage({ label: "Duplicate shape", ops: O.duplicateShapeOps(0, s1.slide_id, O.shapeById(owner.shape_id, owner.shape_index)) });
    assert.equal(r.ok, true, r.message);
    assert.equal(t.slide(0).shapes.filter((x) => x.text === "Owner: Regional leads").length, 2);
  });

  test("a placeholder is not the engine's to duplicate: refused, nothing changed (the editor remakes its text)", async () => {
    const t = await open("ph");
    const s0 = t.slide(0);
    const title = s0.shapes.find((x) => x.placeholder && x.text === "Launch review");
    assert.ok(title, "the title placeholder");
    assert.equal(D.canEngineDuplicate(title), false);
    assert.equal(D.canClip(title), true, "Duplicate still makes its text again");
    const r = await t.session.stage({ label: "Duplicate shape", ops: O.duplicateShapeOps(0, s0.slide_id, O.shapeById(title.shape_id, title.shape_index)) });
    assert.equal(r.ok, false);
    assert.equal(t.slide(0).shapes.length, s0.shapes.length);
  });

  test("Arrange › Order: back, forward, front, backward as the engine moves them, each one undo step", async () => {
    const t = await open("order");
    const size = D.slideSize(t.deck());
    const sid = t.slide(2).slide_id;
    await t.session.stage({ label: "Insert shape", ops: O.addShapeOps(2, sid, "rect", D.shapeInsertBox("rect", size)) });
    await t.session.stage({ label: "Insert shape", ops: O.addShapeOps(2, sid, "ellipse", D.shapeInsertBox("ellipse", size)) });
    const top = t.slide(2).shapes.find((x) => x.preset === "ellipse");
    const n = t.slide(2).shapes.length;
    assert.equal(top.shape_index, n - 1);
    assert.equal(D.canReorder(t.slide(2), top.shape_index, "forward"), false);
    let at = top.shape_index;
    for (const order of ["back", "forward", "front", "backward"]) {
      assert.equal(D.canReorder(t.slide(2), at, order), true, order);
      const r = await t.session.stage({ label: order, ops: O.reorderShapeOps(2, sid, { id: top.shape_id }, order) });
      assert.equal(r.ok, true, `${order}: ${r.message}`);
      const want = D.reorderedIndex(at, n, order);
      at = t.slide(2).shapes.find((x) => x.shape_id === top.shape_id).shape_index;
      assert.equal(at, want, order);
    }
    assert.equal(at, n - 2);
    await t.session.undo();
    assert.equal(t.slide(2).shapes.find((x) => x.shape_id === top.shape_id).shape_index, n - 1, "undone in one");
  });

  test("Slide › Background: the slide's own colour reads back; Reset lets it follow its layout again", async () => {
    const t = await open("bg");
    const s0 = t.slide(3);
    assert.equal(D.slideBackground(s0), null);
    let r = await t.session.stage({ label: "Background", ops: O.slideBackgroundOps(3, s0.slide_id, "1F2937") });
    assert.equal(r.ok, true, r.message);
    assert.equal(D.slideBackground(t.slide(3)), "1F2937");
    assert.equal(D.slideBackground(t.slide(2)), null, "only that slide");
    r = await t.session.stage({ label: "Background", ops: O.slideBackgroundOps(3, s0.slide_id, "#e8eef8") });
    assert.equal(D.slideBackground(t.slide(3)), "E8EEF8");
    r = await t.session.stage({ label: "Reset background", ops: O.slideBackgroundOps(3, s0.slide_id, "none") });
    assert.equal(r.ok, true, r.message);
    assert.equal(D.slideBackground(t.slide(3)), null);
    await t.session.undo();
    assert.equal(D.slideBackground(t.slide(3)), "E8EEF8", "undone in one");
  });

  test("a text shape's alignment and font: every paragraph aligned, every run in the font, in the slide's XML", async () => {
    const t = await open("text");
    const s0 = t.slide(1);
    const body = s0.shapes.find((x) => x.text.startsWith("Revenue up"));
    const sel = O.shapeById(body.shape_id, body.shape_index);
    let r = await t.session.stage({ label: "Align text", ops: O.shapeAlignmentOps(1, s0.slide_id, sel, "center") });
    assert.equal(r.ok, true, r.message);
    r = await t.session.stage({ label: "Font", ops: O.shapeFontOps(1, s0.slide_id, sel, "Times New Roman") });
    assert.equal(r.ok, true, r.message);
    const xml = partText(t.session.view.bytes, t.slide(1).part_path ?? "ppt/slides/slide2.xml");
    assert.ok(xml, "the slide's part");
    const sp = xml.slice(xml.search(new RegExp(`cNvPr id="${body.shape_id}"`)));
    const tx = sp.slice(0, sp.indexOf("</p:sp>"));
    assert.equal((tx.match(/<a:p>|<a:p /g) ?? []).length, 3, "three paragraphs");
    assert.ok((tx.match(/algn="ctr"/g) ?? []).length >= 3, "each centred");
    assert.doesNotMatch(tx, /algn="(?!ctr)/, "none left otherwise");
    assert.ok((tx.match(/typeface="Times New Roman"/g) ?? []).length >= 3, "each run in the font");
    for (const a of ["left", "right", "justify"]) {
      r = await t.session.stage({ label: "Align text", ops: O.shapeAlignmentOps(1, s0.slide_id, sel, a) });
      assert.equal(r.ok, true, `${a}: ${r.message}`);
    }
    const after = partText(t.session.view.bytes, t.slide(1).part_path ?? "ppt/slides/slide2.xml");
    const sp2 = after.slice(after.search(new RegExp(`cNvPr id="${body.shape_id}"`)));
    assert.match(sp2.slice(0, sp2.indexOf("</p:sp>")), /algn="just"/);
    // A line has no text frame: the engine refuses an alignment on it (the toolbar never offers one).
    await t.session.stage({ label: "Insert shape", ops: O.addShapeOps(1, s0.slide_id, "line", D.shapeInsertBox("line", D.slideSize(t.deck()))) });
    const line = t.slide(1).shapes.find((x) => x.kind === "connector");
    r = await t.session.stage({ label: "Align text", ops: O.shapeAlignmentOps(1, s0.slide_id, O.shapeById(line.shape_id, line.shape_index), "center") });
    assert.equal(r.ok, false);
  });
});

// ------------------------------------------------------------------------------------------------- Step 4: held run styles

describe("1E Step 4: run styles on an empty shape wait for its first words", () => {
  test("which shapes hold their run styles, and how a style splits", () => {
    assert.equal(D.holdsRunStyle({ has_text_frame: true, text: "" }), true);
    assert.equal(D.holdsRunStyle({ has_text_frame: true, text: " " }), false, "a space is a run");
    assert.equal(D.holdsRunStyle({ has_text_frame: false, text: "" }), false, "a line or a picture: no text to hold for");
    assert.equal(D.holdsRunStyle(null), false);
    assert.deepEqual(D.splitRunStyle({ font_family: "Arial", text: { bold: true }, fill: "3A6DB8", alignment: "center" }), { run: { text: { bold: true }, font_family: "Arial" }, rest: { fill: "3A6DB8", alignment: "center" } });
    assert.deepEqual(D.splitRunStyle({ text: { size_pt: 32 } }), { run: { text: { size_pt: 32 } }, rest: null });
    assert.deepEqual(D.splitRunStyle({ alignment: "right" }), { run: null, rest: { alignment: "right" } });
    const look = { bold: true, size_pt: 32, font_family: "Arial", color: "C0392B", fill: "3A6DB8", alignment: "center", line_width: 0 };
    assert.deepEqual(D.runLook(look), { bold: true, size_pt: 32, font_family: "Arial", color: "C0392B" });
    assert.deepEqual(D.paragraphLook(look), { fill: "3A6DB8", alignment: "center", line_width: 0 });
  });

  test("the first words carry the held look as one step; later words, or none held, carry nothing more", () => {
    const sel = { id: 7 };
    const held = { font_family: "Arial", bold: true, size_pt: 32, alignment: "center", fill: "000000" };
    assert.deepEqual(D.textCommitOps(0, 256, sel, "", "Hello", held), [
      { op: "pptx_replace_shape_text", slide_index: 0, slide_id: 256, shape: sel, expect_text: "", new_text: "Hello" },
      { op: "pptx_set_shape_style", slide_index: 0, slide_id: 256, shape: sel, style: { text: { bold: true, size_pt: 32 }, font_family: "Arial" } },
    ]);
    assert.equal(D.textCommitOps(0, 256, sel, "Hi", "Hello", held).length, 1, "a shape with words writes its styles at once");
    assert.equal(D.textCommitOps(0, 256, sel, "", "Hello", null).length, 1);
    assert.equal(D.textCommitOps(0, 256, sel, "", "Hello", { alignment: "right" }).length, 1, "nothing run-level held");
    assert.deepEqual(D.textCommitOps(0, 256, sel, "", "", held), [], "no words: nothing");
  });

  test("on the real engine: held Arial, bold and 32 pt are written with the first words, one undo step", { skip: engineSkip }, async () => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(launchDeck(glue), e, new JR.OpJournal({ ...KEY, deliverableId: "held" }, memoryStorage()));
    const size = D.slideSize(session.view.inspection.deck);
    const s0 = session.view.inspection.deck.slides[0];
    let r = await session.stage({ label: "Insert shape", ops: O.addShapeOps(0, s0.slide_id, "round_rect", D.shapeInsertBox("round_rect", size)) });
    assert.equal(r.ok, true, r.message);
    const shape = session.view.inspection.deck.slides[0].shapes.find((x) => x.preset === "roundRect");
    assert.equal(D.holdsRunStyle(shape), true, "just inserted: no text");
    const sel = O.shapeById(shape.shape_id, shape.shape_index);
    // Why they are held: with no words a style now shows nowhere, only on the blank line's end mark.
    const bytes0 = Buffer.from(session.view.bytes);
    const direct = await e.applyOperationsDetailed(bytes0, { ops: O.shapeStyleOps(0, s0.slide_id, sel, { font_family: "Arial", text: { bold: true, size_pt: 32 } }) });
    const xmlOf = (bytes) => partText(bytes, s0.part_path ?? "ppt/slides/slide1.xml");
    const mark = '<a:endParaRPr b="1" sz="3200"><a:latin typeface="Arial"/></a:endParaRPr>';
    assert.equal(xmlOf(direct.bytes).split(mark).length, 2);
    assert.equal(xmlOf(direct.bytes).replace(mark, ""), xmlOf(bytes0));
    // The editor holds them (no stage) and splits off what applies now.
    const held = {};
    for (const [style, remember] of [
      [{ font_family: "Arial" }, { font_family: "Arial" }],
      [{ text: { bold: true } }, { bold: true }],
      [{ text: { size_pt: 32 } }, { size_pt: 32 }],
    ]) {
      const { run, rest } = D.splitRunStyle(style);
      assert.ok(run && !rest, "run-level only");
      Object.assign(held, D.runLook(remember));
    }
    const staged = session.state.staged;
    r = await session.stage({ label: "Edit text", ops: D.textCommitOps(0, s0.slide_id, sel, shape.text, "Hello", held) });
    assert.equal(r.ok, true, r.message);
    assert.equal(session.state.staged, staged + 1, "the words and their look: one step");
    const slide = session.view.inspection.deck.slides[0];
    assert.equal(slide.shapes.find((x) => x.shape_id === shape.shape_id).text, "Hello");
    const xml = partText(session.view.bytes, slide.part_path ?? "ppt/slides/slide1.xml");
    const sp = xml.slice(xml.search(new RegExp(`cNvPr id="${shape.shape_id}"`)));
    const tx = sp.slice(0, sp.indexOf("</p:sp>"));
    assert.match(tx, /<a:t>Hello<\/a:t>/);
    assert.match(tx, /typeface="Arial"/);
    assert.match(tx, /<a:rPr[^>]*\bb="1"/);
    assert.match(tx, /<a:rPr[^>]*\bsz="3200"/);
    // Iter 2A's read back says what was written: the controls show it with nothing remembered here.
    const read = D.seedLook(slide.shapes.find((x) => x.shape_id === shape.shape_id));
    assert.deepEqual({ font_family: read.font_family, bold: read.bold, size_pt: read.size_pt }, { font_family: "Arial", bold: true, size_pt: 32 });
    await session.undo();
    assert.equal(session.view.inspection.deck.slides[0].shapes.find((x) => x.shape_id === shape.shape_id).text, "", "undone in one: empty again");
  });
});

// ------------------------------------------------------------------------------------------------- the source

describe("1E: the editor's source and CSS", () => {
  const src = SRC("PresentationEditor.tsx");
  const css = SRC("slides-parity.css");

  test("the toolbar: Shape beside Text box, Background with nothing picked, the font, Align text, Order", () => {
    assert.match(src, /<MenuTrigger class="dlv-tool is-icon dlv-sp-shape" aria-label="Shape"/);
    assert.match(src, /<Show when=\{editable\(\) && !toolShape\(\) && slide\(\)\}>/);
    assert.match(src, /<MenuTrigger class="dlv-tool dlv-sp-bg" aria-label="Background"/);
    assert.match(src, /<MenuTrigger class="dlv-tool dlv-sp-family"/);
    // Step 4 P2-1: one Align text button (the set alignment's glyph), its menu the four; the slide's tools only with nothing picked.
    assert.match(src, /<MenuTrigger class="dlv-tool dlv-sp-talign" aria-label=\{alignNow\(\) \? `Align text, /);
    assert.doesNotMatch(src, /<ToolGroup label="Align text">/);
    // Iter 3 m4: at the end of the bar's changing part, after a separator.
    assert.match(src, /<Show when=\{editable\(\) && !toolShape\(\)\}>\s*<ToolSep \/>\s*<ToolGroup label="Slide">/);
    assert.match(css, /\.dlv-tool\.dlv-sp-family\{[^}]*width:96px;/);
    assert.match(src, /<MenuTrigger class="dlv-tool is-icon dlv-sp-order" aria-label="Order"/);
    // The inspector's Arrange keeps its Order rail (#42861: a framed segmented rail).
    assert.match(src, /<div class="dlv-od-seg" role="group" aria-label="Order">/);
  });

  test("the menus: Insert › Shape, Format › Font and Align text, Slide › Background, Arrange › Order (Align on slide kept)", () => {
    for (const [trigger, sub] of [
      ["Shape", "shapeItems()"],
      ["Align text", "alignRadios()"],
      ["Background", "backgroundItems()"],
      ["Order", "orderItems()"],
      ["Align on slide", 'mi("align:left"'],
    ])
      assert.match(src, new RegExp(`<MenuSubTrigger[^>]*>\\s*(?:\\{noTick\\(\\)\\}\\s*)?${trigger}\\s*<Ic i="i-chev" class="ic s dlv-sp-go" />\\s*</MenuSubTrigger>\\s*<MenuSubContent[^>]*>\\s*\\{?${sub.replace(/[()]/g, "\\$&")}`), trigger);
    assert.match(src, /<span class="dlv-sp-mi-w">Font<\/span>/);
    assert.match(src, /mi\("bg-custom", "Custom color"/);
    assert.match(src, /mi\("bg:none", "Reset"/);
    assert.match(src, /<input class="dlv-sp-bg-pick" type="color" tabindex=\{-1\} aria-hidden="true"/);
    for (const c of ['case "shape":', 'case "order":', 'case "bg":', 'case "bg-custom":', 'case "family":', 'case "talign":']) assert.ok(src.includes(c), c);
  });

  test("Duplicate: the engine's own copy where it can, the text remade for a placeholder; Cmd/Ctrl+↑ ↓ order", () => {
    assert.match(src, /const canDupShape = \(\) => editable\(\) && idle\(\) && \(canEngineDup\(\) \|\| canCopy\(\)\);/);
    assert.match(src, /duplicateShapeOps\(now\.slide_index, slideId, shapeById\(shape\.shape_id, shape\.shape_index\), dx, dy\)/);
    assert.match(src, /if \(!canEngineDup\(\)\) \{\s*const c = selClip\(\);/);
    assert.match(src, /const order: ZOrder = e\.key === "ArrowUp" \? \(e\.shiftKey \? "front" : "forward"\) : e\.shiftKey \? "back" : "backward";/);
    // The fill the deck reads back seeds the controls; what this editor set stands over it.
    assert.match(src, /return \{ \.\.\.seedLook\(shape\), \.\.\.formats\(\)\[key\], \.\.\.\(holdsRunStyle\(shape\) \? pending\(\)\[pendingKeyOf\(s\.slide_id, shape\)\] : undefined\) \};/);
    // Step 4 P1-1: an empty shape's run styles are held, never staged alone, and go in with its first words.
    assert.match(src, /if \(holdsRunStyle\(shape\)\) \{\s*\/\/[^\n]*\n[^\n]*\n\s*const \{ run, rest \} = splitRunStyle\(style\);/);
    assert.match(src, /const ops = textCommitOps\(s\.slide_index, s\.slide_id, shapeById\(shape\.shape_id, shape\.shape_index\), shape\.text, after, held\);/);
  });

  test("Menus: the menu bar folds into one toolbar button on a coarse pointer or a surface 1,024px wide or less", () => {
    // The suite's one Menus button (FoldedMenus.tsx, held in office-menu-bars.test.mjs), in Slides' own classes.
    assert.match(src, /<FoldedMenus\s+menus=\{slideMenus\(\)\}\s+label="Menus"\s+triggerClass="dlv-tool is-icon dlv-sp-menus"/);
    assert.match(src, /\{menusButton\(\)\}/);
    // The menu bar's seven menus and the drill's are the same items.
    for (const f of ["fileItems", "editItems", "viewItems", "insertItems", "formatItems", "slideItems", "arrangeItems"]) assert.equal(src.split(`{${f}()}`).length - 1, 1, f);
    assert.match(css, /\.dlv-office-deck \.dlv-sp-menus\{display:none\}/);
    assert.match(css, /@container deck \(max-width:1024px\)\{\s*\.dlv-office-deck \.dlv-sp-menubar\{display:none\}\s*\.dlv-office-deck \.dlv-sp-menus\{display:inline-grid;/);
    assert.match(css, /@media \(pointer:coarse\)\{\s*\.dlv-office-deck \.dlv-sp-menubar\{display:none\}\s*\.dlv-office-deck \.dlv-sp-menus\{display:inline-grid;/);
  });

  test("hygiene: no boolean draggable or spellcheck, every :hover behind (hover:hover), no new focus ring off :focus-visible", () => {
    assert.doesNotMatch(src, /(draggable|spellcheck)=\{(true|false)\}/);
    for (const line of css.split("\n")) if (line.includes(":hover")) assert.match(line, /@media \(hover:hover\)/, line);
    // The toolbar's controls take the layer's own pill (deliverables.css `.dlv-tool`): none sets a corner of its own.
    for (const m of css.matchAll(/([^{}]*\.dlv-tool[^{}]*)\{([^}]*)\}/g)) if (!/dlv-sp-new-(add|menu)/.test(m[1])) assert.doesNotMatch(m[2], /border-radius:/, m[1].trim());
    for (const m of css.matchAll(/([^{}]*):focus(?!-visible)[^{]*\{/g)) assert.fail(`a focus ring off :focus-visible: ${m[0]}`);
    // The primary button's own ink is never overridden.
    assert.doesNotMatch(css, /\.is-primary[^{]*\{[^}]*color:(?!var\(--u-on-button\))/);
  });
});

// ------------------------------------------------------------------------------------------------- in the app

const HUB_BIN = resolve(here, "../../../target/release/pill-hub");
const browserSkip = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB_BIN) ? "no release pill-hub" : !existsSync(WASM) ? "no prebuilt pill-office-wasm" : false;
const SHOTS = process.env.SLIDES_SHOTS ? resolve(process.env.SLIDES_SHOTS) : null;

describe("1E: Slides ops in the app", { skip: browserSkip }, () => {
  test("insert a shape, align and set its font, duplicate it, order it, a slide's background; Menus folded on a finger", { timeout: 900_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
    const { glue } = await engine();
    const bytes = launchDeck(glue);
    const app = await openApp({ width: 1440, height: 900, signal: t.signal });
    try {
      const project = rows(app.hub, "project")[0]?.id ?? null;
      const title = `Slides 1E ${Date.now().toString(36)}`;
      cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
      const id = registerKept(app.hub, { project, thread, name: "Launch Review Deck.pptx", mime: "application/vnd.openxmlformats-officedocument.presentationml.presentation", bytes });
      const MAIN = "section.dlv:not([data-placement=inline])";
      const Q = (sel) => J(`${MAIN} ${sel}`);
      const until = (expr, ms = 10_000) => app.until(expr, ms);
      const open = async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
        await app.until(`!!document.querySelector(${Q(".dlv-office-deck .dlv-od-pick img")})`, 30_000);
        await app.until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length >= 1`, 15_000);
        await sleep(400);
      };
      const mouse = (type, x, y, extra = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, ...extra });
      const click = async (x, y) => {
        await mouse("mousePressed", x, y);
        await mouse("mouseReleased", x, y);
      };
      const key = (k, code, vk, modifiers = 0) =>
        app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
      const CTRL = 2;
      const SHIFT = 8;
      // A control in a row that scrolls sideways (a phone's toolbar) is brought into view first.
      const center = (sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ inline: "nearest", block: "nearest" }); const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
      const menuT = (word) => app.run(`(() => { const b = [...document.querySelectorAll(${Q(".dlv-sp-menubar .dlv-sp-menu-t")})].find((x) => x.textContent.trim() === ${J(word)}); if (!b) return false; b.setAttribute("data-t", ${J(word)}); return true; })()`);
      const menuOpen = `[...document.querySelectorAll('[role=menu]')].some((m) => m.getClientRects().length > 0)`;
      const openMenu = async (sel) => {
        const c = await center(sel);
        assert.ok(c, `${sel} is on screen`);
        await click(c.x, c.y);
        await until(menuOpen);
      };
      const chooseItem = (startsWith) =>
        app.run(`(() => { const i = [...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((x) => x.getClientRects().length > 0 && (x.textContent.trim().startsWith(${J(startsWith)}) || x.getAttribute("aria-label") === ${J(startsWith)})); if (!i) return false; i.click(); return true; })()`);
      const closeMenus = async () => {
        await key("Escape", "Escape", 27);
        await until(`!${menuOpen}`).catch(() => undefined);
      };
      const hits = () => app.run(`document.querySelectorAll(${Q(".dlv-od-hit")}).length`);
      const picked = () => app.run(`(() => { const e = document.querySelector(${Q(".dlv-od-hit.is-selected")}); return e ? { key: e.dataset.shape, kind: e.dataset.kind, left: parseFloat(e.style.left), top: parseFloat(e.style.top), width: parseFloat(e.style.width), height: parseFloat(e.style.height) } : null; })()`);
      const tool = (label) => `${MAIN} .dlv-sp-toolbar [aria-label=${J(label)}]`;
      const focusPicked = () => app.run(`(document.querySelector(${Q(".dlv-od-hit.is-selected")})?.focus(), true)`);
      const slideSrc = () => app.run(`document.querySelector(${Q(".dlv-od-pick img")})?.getAttribute("src") ?? ""`);
      /** Waits for the drawn slide to differ from `was`: an edit's redraw has landed before the next step reads it. */
      const redrawn = (was, ms) => until(`document.querySelector(${Q(".dlv-od-pick img")})?.getAttribute("src") !== ${J(was)}`, ms);
      /** Types into the picked shape: Enter opens its text, the words go in, Cmd/Ctrl+Enter commits. */
      const typeInto = async (words) => {
        await focusPicked();
        await key("Enter", "Enter", 13);
        await until(`document.activeElement?.matches?.(".dlv-od-edit")`);
        await app.send("Input.insertText", { text: words });
        await key("Enter", "Enter", 13, CTRL);
        await until(`!document.querySelector(${Q(".dlv-od-edit")})`);
      };
      const deckWidth = () => app.run(`Math.round(document.querySelector(${Q(".dlv-office-deck")}).getBoundingClientRect().width)`);
      /** Where the bar's fixed tools stand (left edge, px): Menus, Zoom, Select, Text box, Shape. */
      const barAt = () => app.run(`Object.fromEntries([["zoom", ".dlv-sp-zoom"], ["select", '[aria-label="Select"]'], ["text", '[aria-label="Text box"]'], ["shape", ".dlv-sp-shape"]].map(([k, sel]) => { const e = document.querySelector(${J(`${MAIN} .dlv-sp-toolbar `)} + sel); return [k, e ? Math.round(e.getBoundingClientRect().left * 10) / 10 : null]; }))`);
      /**
       * A shape's own menu: a right click on it, through the page's own hit testing. `real`: only that (a mouse: the
       * desktop); else, where the emulated finger's press brings no menu, a contextmenu sent on the shape (as Shift+F10
       * does). Says which opened it.
       */
      const contextOn = async (k, { real = false } = {}) => {
        const c = await app.run(`(() => { const e = document.querySelector(${Q(`.dlv-od-hit[data-shape="${k}"]`)}); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        assert.ok(c, `shape ${k} on screen`);
        await mouse("mousePressed", c.x, c.y, { button: "right", buttons: 2 });
        await mouse("mouseReleased", c.x, c.y, { button: "right", buttons: 0 });
        const opened = await until(menuOpen, 1_500).then(() => true, () => false);
        if (!opened) {
          assert.ok(!real, `a real right click on shape ${k} opens its menu`);
          await app.run(`(() => { const e = document.querySelector(${Q(`.dlv-od-hit[data-shape="${k}"]`)}); e.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: ${c.x}, clientY: ${c.y}, button: 2 })); return true; })()`);
          await until(menuOpen);
        }
        console.log(`# shape menu on ${k}: ${opened ? "right click (CDP)" : "contextmenu event (fallback)"}`);
        return opened ? "right-click" : "event";
      };
      const menuWords = () => app.run(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].filter((x) => x.getClientRects().length > 0).map((x) => ({ w: (x.querySelector(".dlv-sp-mi-w") ?? x).textContent.trim(), off: x.getAttribute("aria-disabled") === "true" || x.hasAttribute("data-disabled") }))`);
      const folded = () => app.run(`({ bar: getComputedStyle(document.querySelector(${Q(".dlv-sp-menubar")})).display, menus: getComputedStyle(document.querySelector(${Q(".dlv-sp-menus")})).display, coarse: matchMedia("(pointer: coarse)").matches })`);

      await open();
      const desk = await folded();
      const deskW = await deckWidth();
      console.log(`# desktop 1440×900: deck ${deskW}px wide, menu bar ${desk.bar}, Menus ${desk.menus}`);
      if (deskW > 1024) assert.deepEqual([desk.bar === "none", desk.menus === "none"], [false, true], "a wide desktop keeps its menu bar");

      // Insert a rectangle from the toolbar's Shape menu: centred, picked, its look in the toolbar.
      const n0 = await hits();
      // Iter 3 m4: the bar's fixed tools stand where they were as a shape is picked (the slide's own tools at its end).
      const unpickedAt = await barAt();
      await openMenu(tool("Shape"));
      for (const w of ["Rectangle", "Rounded rectangle", "Ellipse", "Line", "Arrow"]) assert.ok((await app.run(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].filter((x) => x.getClientRects().length > 0).map((x) => x.textContent.trim())`)).includes(w), w);
      const src0 = await slideSrc();
      assert.ok(await chooseItem("Rounded rectangle"));
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${n0 + 1} && !!document.querySelector(${Q(".dlv-od-hit.is-selected")})`);
      await redrawn(src0);
      const rect = await picked();
      await sleep(200);
      const pickedAt = await barAt();
      console.log(`# toolbar, nothing picked ${J(unpickedAt)} · a shape picked ${J(pickedAt)}`);
      for (const k of Object.keys(unpickedAt)) assert.ok(unpickedAt[k] !== null && Math.abs(unpickedAt[k] - pickedAt[k]) <= 0.5, `${k} stands still (${unpickedAt[k]} → ${pickedAt[k]})`);
      assert.ok(Math.abs(rect.left + rect.width / 2 - 50) < 0.2 && Math.abs(rect.top + rect.height / 2 - 50) < 0.2, `centred (${J(rect)})`);
      // The theme's fill is its layout's: nothing read back; the controls are there for it.
      for (const t of ["Fill color", "Font", "Order"]) assert.ok(await app.run(`!!document.querySelector(${J(tool(t))})`), t);
      assert.equal(await app.run(`!!document.querySelector(${Q(".dlv-sp-talign")})`), true, "Align text");
      assert.equal(await app.run(`!!document.querySelector(${J(tool("Background"))})`), false, "Background only with nothing picked");
      assert.equal(await app.run(`!!document.querySelector(${J(tool("Duplicate slide"))})`), false, "the slide's tools only with nothing picked");
      // V-N1: an unknown size says so.
      assert.equal(await app.run(`document.querySelector(${Q(".dlv-sp-font-input")}).placeholder`), "—");

      // P1-1: on the empty shape, Arial, Bold and 32 pt are held, shown as set, and staged as nothing (the drawn slide does
      // not change; the undo count at the end proves no step was made), then written with the first words.
      const src1 = await slideSrc();
      await openMenu(`${MAIN} .dlv-sp-family`);
      assert.ok(await chooseItem("Arial"));
      await until(`document.querySelector(${Q(".dlv-sp-family-w")})?.textContent.trim() === "Arial"`);
      await app.run(`(document.querySelector(${J(tool("Bold"))}).click(), true)`);
      await until(`document.querySelector(${J(tool("Bold"))})?.getAttribute("aria-pressed") === "true"`);
      await openMenu(`${MAIN} .dlv-sp-font-menu`);
      assert.ok(await chooseItem("32 pt"));
      await until(`document.querySelector(${Q(".dlv-sp-font-input")})?.value === "32"`);
      await sleep(400);
      assert.equal(await slideSrc(), src1, "nothing staged for the held run styles");
      await typeInto("Hello");
      await until(`document.querySelector(${Q(".dlv-od-panel-text")})?.textContent.trim() === "Hello"`);
      await until(`document.querySelector(${Q(".dlv-od-pick img")})?.getAttribute("src") !== ${J(src1)}`);
      await sleep(300);
      assert.deepEqual(
        await app.run(`({ font: document.querySelector(${Q(".dlv-sp-family-w")})?.textContent.trim(), bold: document.querySelector(${J(tool("Bold"))})?.getAttribute("aria-pressed"), size: document.querySelector(${Q(".dlv-sp-font-input")})?.value })`),
        { font: "Arial", bold: "true", size: "32" },
        "the toolbar keeps the look written with the words",
      );

      // Align text: Right from its one button (each choice with its glyph), whose glyph then says it; the words move.
      await openMenu(`${MAIN} .dlv-sp-talign`);
      assert.deepEqual(await app.run(`[...document.querySelectorAll('[role=menu] [role^=menuitemradio]')].filter((x) => x.getClientRects().length > 0).map((x) => [x.textContent.trim(), !!x.querySelector('use[href$="i-al-l"],use[href$="i-al-c"],use[href$="i-al-r"],use[href$="i-al-j"]')])`), [["Left", true], ["Center", true], ["Right", true], ["Justified", true]]);
      const src2 = await slideSrc();
      assert.ok(await chooseItem("Right"));
      await until(`document.querySelector(${Q(".dlv-sp-talign")})?.getAttribute("aria-label") === "Align text, Right align"`);
      await until(`document.querySelector(${Q(".dlv-od-pick img")})?.getAttribute("src") !== ${J(src2)}`);

      // P2-1: on the desktop, a text shape picked, the whole toolbar fits: Order, Delete, Speaker notes and Present in view.
      if (deskW > 1024) {
        const fit = await app.run(`(() => { const bar = document.querySelector(${Q(".dlv-sp-toolbar")}); const r = bar.getBoundingClientRect(); const at = (l) => { const e = bar.querySelector('[aria-label=' + JSON.stringify(l) + ']'); if (!e) return null; const b = e.getBoundingClientRect(); return b.left >= r.left - 0.5 && b.right <= r.right + 0.5; }; return { scroll: bar.scrollWidth, client: bar.clientWidth, order: at("Order"), del: at("Delete shape"), notes: at("Speaker notes"), present: (() => { const b = bar.querySelector(".dlv-sp-present-btn").getBoundingClientRect(); return b.right <= r.right + 0.5; })(), clipped: [...bar.querySelectorAll("button")].filter((b) => b.getClientRects().length > 0).filter((b) => { const q = b.getBoundingClientRect(); return q.right > r.right + 0.5 || q.left < r.left - 0.5; }).map((b) => b.getAttribute("aria-label") ?? b.textContent.trim()) }; })()`);
        console.log(`# desktop toolbar, text shape picked: scrollWidth ${fit.scroll}, clientWidth ${fit.client}`);
        assert.deepEqual({ ...fit, scroll: fit.scroll <= fit.client }, { scroll: true, client: fit.client, order: true, del: true, notes: true, present: true, clipped: [] });
      }
      // Fill: a swatch, read back from the deck as the shape's own (pressed in the menu once the deck says it).
      await openMenu(tool("Fill color"));
      const src3 = await slideSrc();
      assert.ok(await chooseItem("Fill color #3A6DB8"));
      await until(`!${menuOpen}`);
      await redrawn(src3);
      await sleep(300);

      // Cmd/Ctrl+D: the engine's own copy (its whole look), offset 2%, picked, its kind kept.
      await focusPicked();
      const before = await picked();
      const src4 = await slideSrc();
      await key("d", "KeyD", 68, CTRL);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${n0 + 2}`);
      await redrawn(src4);
      await until(`document.querySelector(${Q(".dlv-od-hit.is-selected")})?.dataset.shape !== ${J(before.key)}`);
      const dup = await picked();
      assert.ok(Math.abs(dup.left - before.left - 2) < 0.05 && Math.abs(dup.top - before.top - 2) < 0.05, `offset 2% (${dup.left - before.left}, ${dup.top - before.top})`);
      assert.equal(dup.kind, "shape");

      // Order: Cmd/Ctrl+Shift+↓ sends the copy to the back (index 0), Cmd/Ctrl+Shift+↑ to the front; Order's menu agrees.
      const indexOf = (k) => Number(k.split(":").pop());
      await focusPicked();
      const src5 = await slideSrc();
      await key("ArrowDown", "ArrowDown", 40, CTRL | SHIFT);
      await until(`(document.querySelector(${Q(".dlv-od-hit.is-selected")})?.dataset.shape ?? "").endsWith(":0")`);
      await redrawn(src5);
      // That edit forgot every look this editor set: the copy's fill now comes only from the deck's own read back.
      await sleep(300);
      await openMenu(tool("Fill color"));
      assert.equal(await app.run(`[...document.querySelectorAll('[role=menu] .dlv-sp-swatch')].filter((x) => x.getClientRects().length > 0).find((x) => x.dataset.on === "true")?.getAttribute("aria-label") ?? null`), "Fill color #3A6DB8");
      // Iter 2A: the copy's font, size and bold are read back from the deck too.
      assert.deepEqual(
        await app.run(`({ font: document.querySelector(${Q(".dlv-sp-family-w")})?.textContent.trim(), bold: document.querySelector(${J(tool("Bold"))})?.getAttribute("aria-pressed"), size: document.querySelector(${Q(".dlv-sp-font-input")})?.value })`),
        { font: "Arial", bold: "true", size: "32" },
        "the copy's look read back from the deck",
      );
      await closeMenus();
      await openMenu(tool("Order"));
      const order = await app.run(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].filter((x) => x.getClientRects().length > 0).map((x) => ({ w: x.textContent.trim(), off: x.getAttribute("aria-disabled") === "true" || x.hasAttribute("data-disabled") }))`);
      assert.deepEqual(order.map((o) => [o.w.replace(/[⌘⇧↑↓]|Ctrl\+|Shift\+/g, "").trim(), o.off]), [["Bring to front", false], ["Bring forward", false], ["Send backward", true], ["Send to back", true]]);
      const src6 = await slideSrc();
      assert.ok(await chooseItem("Bring to front"));
      await until(`!${menuOpen}`);
      await redrawn(src6);
      await until(`(() => { const all = [...document.querySelectorAll(${Q(".dlv-od-hit")})].map((e) => Number(e.dataset.shape.split(":").pop())); const s = document.querySelector(${Q(".dlv-od-hit.is-selected")}); return !!s && Number(s.dataset.shape.split(":").pop()) === Math.max(...all); })()`);
      assert.ok(indexOf((await picked()).key) > 0);
      // Each step is one undo, and each undo changes the drawn slide: front, back, duplicate, fill, alignment, the words
      // with their look (font, bold and size made no step of their own), insert: seven in all, back to the deck as opened.
      for (let i = 0; i < 7; i++) {
        const was = await slideSrc();
        await app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
        await key("z", "KeyZ", 90, CTRL);
        await redrawn(was, 20_000).catch(async (e) => {
          const at = await app.run(`({ hits: document.querySelectorAll(${Q(".dlv-od-hit")}).length, selected: document.querySelector(${Q(".dlv-od-hit.is-selected")})?.dataset.shape ?? null, busy: document.querySelector(${Q(".dlv-office-deck")})?.getAttribute("aria-busy") ?? null, undo: [...document.querySelectorAll('[role=menuitem]')].find((x) => x.textContent.trim().startsWith("Undo"))?.getAttribute("aria-disabled") ?? null })`);
          throw new Error(`undo ${i + 1} of 7 drew nothing new (${J(at)}): ${String(e.message).slice(0, 60)}`);
        });
        console.log(`# undo ${i + 1} of 7: drawn anew`);
      }
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${n0}`);

      // A slide's background from the toolbar (nothing picked): a swatch, read back as the chip; Reset.
      await app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
      await key("Escape", "Escape", 27);
      await until(`!!document.querySelector(${J(tool("Background"))})`);
      await openMenu(tool("Background"));
      assert.ok(await chooseItem("Background #E8EEF8"));
      await until(`document.querySelector(${Q(".dlv-sp-bg-chip")})?.dataset.own === "true" && getComputedStyle(document.querySelector(${Q(".dlv-sp-bg-chip")})).backgroundColor === "rgb(232, 238, 248)"`);
      // Custom color: the system picker's choice.
      await app.run(`(() => { const i = document.querySelector(${Q(".dlv-sp-bg-pick")}); i.value = "#123456"; i.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`);
      await until(`getComputedStyle(document.querySelector(${Q(".dlv-sp-bg-chip")})).backgroundColor === "rgb(18, 52, 86)"`);
      await openMenu(tool("Background"));
      assert.ok(await chooseItem("Reset"));
      await until(`!document.querySelector(${Q(".dlv-sp-bg-chip")})?.dataset.own`);

      // Slide › Background from the menu bar too (where the bar is drawn).
      if ((await folded()).bar !== "none" && (await menuT("Slide"))) {
        await openMenu(`${MAIN} .dlv-sp-menu-t[data-t="Slide"]`);
        assert.ok((await app.run(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].filter((x) => x.getClientRects().length > 0).map((x) => x.textContent.trim())`)).some((w) => w.startsWith("Background")));
        await closeMenus();
      }

      // Iter 3 2B.5: a shape's own menu on the canvas. A right click on the deck's text box picks it and offers Order ›,
      // Duplicate and Delete; Duplicate makes the engine's copy (picked); the copy's own menu deletes it.
      await app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
      await key("Escape", "Escape", 27);
      const owner = await app.run(`[...document.querySelectorAll(${Q(".dlv-od-hit.is-text")})].pop()?.dataset.shape ?? null`);
      assert.ok(owner, "a text shape to open a menu on");
      await contextOn(owner, { real: true });
      await until(`document.querySelector(${Q(".dlv-od-hit.is-selected")})?.dataset.shape === ${J(owner)}`);
      const words = await menuWords();
      assert.deepEqual(
        words.map((w) => w.w),
        ["Order", "Duplicate", "Delete"],
        "Order, Duplicate, Delete",
      );
      assert.deepEqual(words.map((w) => w.off), [false, false, false], "each for the shape it opened on");
      assert.ok(await chooseItem("Duplicate"));
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${n0 + 1}`);
      await until(`(document.querySelector(${Q(".dlv-od-hit.is-selected")})?.dataset.shape ?? ${J(owner)}) !== ${J(owner)}`);
      const copyKey = (await picked()).key;
      await sleep(300);
      await contextOn(copyKey, { real: true });
      assert.ok(await chooseItem("Delete"));
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${n0} && !document.querySelector(${Q(".dlv-od-hit.is-selected")})`);

      // Iter 3 m1: Align text claims an alignment only where one is known; else its own name, unset, no radio checked.
      const firstText = await app.run(`document.querySelector(${Q(".dlv-od-hit.is-text")})?.dataset.shape ?? null`);
      await app.run(`(document.querySelector(${Q(`.dlv-od-hit[data-shape="${firstText}"]`)}).click(), true)`);
      await until(`!!document.querySelector(${Q(".dlv-sp-talign")})`);
      const al = await app.run(`(() => { const t = document.querySelector(${Q(".dlv-sp-talign")}); return { label: t.getAttribute("aria-label"), unset: t.dataset.unset ?? null }; })()`);
      console.log(`# Align text on the first text shape: ${J(al)}`);
      assert.equal(al.unset === "true", al.label === "Align text", "unset exactly when no alignment is named");
      assert.ok(/^Align text(, (Left align|Center align|Right align|Justify))?$/.test(al.label), al.label);
      await app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
      await key("Escape", "Escape", 27);

      // An iPad, landscape and portrait, and a phone: a finger folds the menu bar into Menus; its menus drill in place.
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const [name, width, height, mobile] of [
        ["ipad-landscape", 1180, 820, false],
        ["ipad-portrait", 834, 1194, false],
        ["phone", 390, 844, true],
      ]) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile });
        await sleep(600);
        const f = await folded();
        console.log(`# ${name} ${width}×${height}: deck ${await deckWidth()}px wide, coarse ${f.coarse}, menu bar ${f.bar}, Menus ${f.menus}`);
        assert.equal(f.bar, "none", `${name}: the menu bar folded`);
        assert.notEqual(f.menus, "none", `${name}: Menus shown`);
        assert.equal(await app.run(`document.documentElement.scrollWidth > innerWidth + 1`), false, `${name}: no page overflow`);
      }
      await openMenu(`${MAIN} .dlv-sp-menus`);
      const top = await app.run(`[...document.querySelectorAll('.dlv-sp-drill [role^=menuitem]')].map((x) => x.textContent.trim())`);
      assert.deepEqual(top, ["File", "Edit", "View", "Insert", "Format", "Slide", "Arrange"]);
      assert.ok(await chooseItem("Insert"));
      await until(`[...document.querySelectorAll('.dlv-sp-drill [role^=menuitem]')].some((x) => x.textContent.trim().startsWith("Text box"))`);
      assert.ok(await chooseItem("Insert"), "the way back");
      await until(`[...document.querySelectorAll('.dlv-sp-drill [role^=menuitem]')].length === 7`);
      await closeMenus();

      // Iter 3 Step 4 P2-A: a finger's hold opens the shape's menu with no contextmenu event (iOS, iPadOS): the drag the
      // press armed ends there. Hold on a picked movable shape, then slide past DRAG_PX and lift: no drag drawn, the
      // shape where it was, no step staged (the slide not drawn anew), and the release opens no text.
      // P2-A2: with the menu still open, a hold on another shape, then on the first again (ui-sdk takes the open menu
      // over, no onOpenChange): each press closes the menu first, so neither drags.
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1180, height: 820, deviceScaleFactor: 2, mobile: false });
      await sleep(600);
      const held = await app.run(`[...document.querySelectorAll(${Q(".dlv-od-hit.is-text")})].pop()?.dataset.shape ?? null`);
      assert.ok(held, "a text shape to hold");
      const other = await app.run(`[...document.querySelectorAll(${Q(".dlv-od-hit.is-movable")})].map((e) => e.dataset.shape).find((k) => k !== ${J(held)}) ?? null`);
      assert.ok(other, "a second movable shape to hold");
      await app.run(`(document.querySelector(${Q(`.dlv-od-hit[data-shape="${held}"]`)}).click(), true)`);
      await until(`document.querySelector(${Q(".dlv-od-hit.is-selected")})?.dataset.shape === ${J(held)}`);
      await until(`!!document.querySelector(${Q(".dlv-od-hit.is-selected.is-movable")})`);
      await sleep(500);
      const boxAt = (k) => app.run(`(() => { const e = document.querySelector(${Q(".dlv-od-hit")} + '[data-shape="' + ${J(k)} + '"]'); return e ? { left: parseFloat(e.style.left), top: parseFloat(e.style.top) } : null; })()`);
      const sameBox = (a, b) => !!a && !!b && Math.abs(a.left - b.left) < 0.01 && Math.abs(a.top - b.top) < 0.01;
      const heldAt0 = await boxAt(held);
      const otherAt0 = await boxAt(other);
      const holdSrc0 = await slideSrc();
      // Every contextmenu stopped before the page sees it: the menu can only come from the hold, as on iOS.
      await app.run(`(window.__ctxSeen = 0, window.addEventListener("contextmenu", window.__ctxStop = (e) => { window.__ctxSeen++; e.stopImmediatePropagation(); e.preventDefault(); }, true), true)`);
      const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1, radiusX: 4, radiusY: 4, force: 1 }] });
      /** A finger held on a shape until its menu shows, then slid past DRAG_PX and lifted away: whether a drag was drawn. */
      const holdSlide = async (k) => {
        const pt = await app.run(`(() => { const r = document.querySelector(${Q(".dlv-od-hit")} + '[data-shape="' + ${J(k)} + '"]').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
        const wasOpen = await app.run(menuOpen);
        await touch("touchStart", pt.x, pt.y);
        // #36630 Minor 1: a press while the menu is open closes it at once (before the hold's 500 ms opens it again).
        await sleep(150);
        const closedAtPress = !(await app.run(menuOpen));
        await sleep(600);
        const opened = await until(menuOpen, 2_000).then(() => true, () => false);
        let dragged = false;
        for (let i = 1; i <= 8; i++) {
          await touch("touchMove", pt.x + i * 5, pt.y + i * 3);
          await sleep(30);
          dragged ||= await app.run(`!!document.querySelector(${Q(".dlv-od-sel.is-dragging")})`);
        }
        await touch("touchEnd", pt.x + 40, pt.y + 24);
        await sleep(900);
        return { opened, dragged, wasOpen, closedAtPress };
      };
      const first = await holdSlide(held);
      const after = await app.run(`({ edit: !!document.querySelector(${Q(".dlv-od-edit")}), ctx: window.__ctxSeen })`);
      const stillOpen = await app.run(menuOpen);
      console.log(`# P2-A hold on ${held}: menu by hold ${first.opened}, contextmenu events stopped ${after.ctx}, drag drawn ${first.dragged}, moved ${!sameBox(heldAt0, await boxAt(held))}, redrawn ${(await slideSrc()) !== holdSrc0}, text opened ${after.edit}, menu still open ${stillOpen}`);
      const second = await holdSlide(other);
      console.log(`# P2-A2 hold on ${other} (menu open): menu ${second.opened}, drag drawn ${second.dragged}, moved ${!sameBox(otherAt0, await boxAt(other))}, redrawn ${(await slideSrc()) !== holdSrc0}`);
      const third = await holdSlide(held);
      const holdSrc1 = await slideSrc();
      const heldAt1 = await boxAt(held);
      const otherAt1 = await boxAt(other);
      console.log(`# P2-A2 hold on ${held} again (menu open): menu ${third.opened}, drag drawn ${third.dragged}, moved ${!sameBox(heldAt0, heldAt1)}, redrawn ${holdSrc1 !== holdSrc0}`);
      // #36630 Minor 1: the true same-shape take-over: the third hold left the menu open on `held` itself, so this fourth
      // hold on `held` is a hold on the very shape the menu is open on (ui-sdk sees an equal payload: no onPayloadChange).
      const pickedBefore4 = await app.run(`document.querySelector(${Q(".dlv-od-hit.is-selected")})?.dataset.shape ?? null`);
      const fourth = await holdSlide(held);
      const holdSrc2 = await slideSrc();
      const heldAt2 = await boxAt(held);
      console.log(`# #36630 4th hold on ${held} (menu open on it, picked ${pickedBefore4}): was open ${fourth.wasOpen}, closed at the press ${fourth.closedAtPress}, menu ${fourth.opened}, drag drawn ${fourth.dragged}, moved ${!sameBox(heldAt0, heldAt2)}, redrawn ${holdSrc2 !== holdSrc0}`);
      await app.run(`(window.removeEventListener("contextmenu", window.__ctxStop, true), true)`);
      assert.equal(first.opened, true, "the hold opens the shape's menu with no contextmenu event");
      assert.equal(first.dragged, false, "no drag drawn under the open menu");
      assert.equal(after.edit, false, "the release opens no text");
      assert.equal(stillOpen, true, "the menu stays open after the lift (what the next holds take over)");
      assert.equal(second.dragged, false, "P2-A2: a hold on another shape with the menu open draws no drag");
      assert.equal(third.dragged, false, "P2-A2: a hold on the same shape with the menu open draws no drag");
      assert.equal(second.opened && third.opened, true, "each hold shows the menu again");
      assert.ok(sameBox(heldAt0, heldAt1), `the first shape where it was (${J(heldAt0)} → ${J(heldAt1)})`);
      assert.ok(sameBox(otherAt0, otherAt1), `the second shape where it was (${J(otherAt0)} → ${J(otherAt1)})`);
      assert.equal(holdSrc1, holdSrc0, "no Move shape staged: the slide never drawn anew");
      // Holds 2 to 4 each began on an open menu, which the press closed before the hold opened it again.
      for (const [n, h] of [["2nd", second], ["3rd", third], ["4th", fourth]]) {
        assert.equal(h.wasOpen, true, `${n} hold: the menu was open before it`);
        assert.equal(h.closedAtPress, true, `${n} hold: the press closed the menu at once`);
      }
      assert.equal(pickedBefore4, held, "the 4th hold is on the shape the menu is open on");
      assert.equal(fourth.opened, true, "4th hold: the menu shows again");
      assert.equal(fourth.dragged, false, "4th hold: the same-shape take-over draws no drag");
      assert.ok(sameBox(heldAt0, heldAt2), `the shape where it was after the 4th hold (${J(heldAt0)} → ${J(heldAt2)})`);
      assert.equal(holdSrc2, holdSrc0, "4th hold: no Move shape staged");
      await closeMenus();

      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      await app.send("Emulation.clearDeviceMetricsOverride");

      if (SHOTS) await shots(app, { open, until, key, Q, MAIN, tool, openMenu, chooseItem, closeMenus, picked, menuT, CTRL, hits, contextOn });
    } finally {
      await app.close();
    }
  });
});

/**
 * The 4-layer gate's pictures: Desktop, iPad Landscape and Portrait, Phone; Dark and Light. On each: a shape inserted
 * and picked (the alignment and font in the toolbar), its own menu on the canvas, the Shape menu, the Background menu
 * (nothing picked) and, on a finger, the folded Menus open; on the desktop, Align text unset on a shape that names no
 * alignment. Each round makes exactly three steps (insert, Right, the words with their held font) and undoes exactly
 * those, so no picture drifts onto an earlier round's (or the run's) slide backgrounds.
 */
async function shots(app, { open, until, key, Q, MAIN, tool, openMenu, chooseItem, closeMenus, picked, menuT, CTRL, hits, contextOn }) {
  mkdirSync(SHOTS, { recursive: true });
  const DEVICES = [
    { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
    { name: "ipad-landscape", width: 1180, height: 820, touch: true, mobile: false },
    { name: "ipad-portrait", width: 834, height: 1194, touch: true, mobile: false },
    { name: "phone", width: 390, height: 844, touch: true, mobile: true },
  ];
  const manifest = [];
  const snap = async (name) => {
    await sleep(400);
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
    const facts = await app
      .run(`({ overflowX: document.documentElement.scrollWidth > innerWidth + 1, menubar: getComputedStyle(document.querySelector(${Q(".dlv-sp-menubar")})).display !== "none", picked: !!document.querySelector(${Q(".dlv-od-sel")}), deck: Math.round(document.querySelector(${Q(".dlv-office-deck")}).getBoundingClientRect().width) })`)
      .catch(() => null);
    manifest.push({ name, ...facts });
  };
  const deselect = async () => {
    await app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
    await key("Escape", "Escape", 27);
    await sleep(200);
  };
  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const theme of ["dark", "light"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await open();
      const base = `slides-1e-${device.name}-${theme}`;
      const n = await hits();
      // m3: every round starts on the deck as the run left it: the slide's own background back to its layout's.
      await app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
      await key("Escape", "Escape", 27);
      await until(`!!document.querySelector(${J(tool("Background"))})`);
      assert.equal(await app.run(`document.querySelector(${Q(".dlv-sp-bg-chip")})?.dataset.own ?? null`), null, `${base}: no background left over`);
      // The Shape menu open, then a rounded rectangle inserted and picked: centre-aligned, in Arial.
      await openMenu(tool("Shape"));
      await snap(`${base}-shape-menu`);
      assert.ok(await chooseItem("Rounded rectangle"));
      await until(`!!document.querySelector(${Q(".dlv-od-hit.is-selected")})`);
      await openMenu(`${MAIN} .dlv-sp-talign`);
      if (device.name === "desktop") await snap(`${base}-align-menu`);
      // m3: Right, never Center: a new shape reads back centred, so choosing Center changes nothing and makes no step,
      // and the round's undos would then eat into the steps before it.
      assert.ok(await chooseItem("Right"));
      await until(`document.querySelector(${Q(".dlv-sp-talign")})?.getAttribute("aria-label") === "Align text, Right align"`);
      await openMenu(`${MAIN} .dlv-sp-family`);
      assert.ok(await chooseItem("Arial"));
      await until(`document.querySelector(${Q(".dlv-sp-family-w")})?.textContent.trim() === "Arial"`);
      // Its first words, written in the font held for them.
      await app.run(`(document.querySelector(${Q(".dlv-od-hit.is-selected")})?.focus(), true)`);
      await key("Enter", "Enter", 13);
      await until(`document.activeElement?.matches?.(".dlv-od-edit")`);
      await app.send("Input.insertText", { text: "Launch plan" });
      await key("Enter", "Enter", 13, CTRL);
      await until(`!document.querySelector(${Q(".dlv-od-edit")})`);
      await sleep(400);
      // The toolbar scrolls to the text tools where it is narrower than they are (never on the desktop: it fits).
      if (device.touch) await app.run(`(document.querySelector(${Q(".dlv-sp-family")})?.scrollIntoView({ inline: "center", block: "nearest" }), true)`);
      await snap(`${base}-shape-picked`);
      // Iter 3 2B.5: the shape's own menu on the canvas (Order ›, Duplicate, Delete).
      const k = (await picked())?.key;
      if (k) {
        await contextOn(k, { real: !device.touch });
        await snap(`${base}-shape-context`);
        await closeMenus();
      }
      // Nothing picked: the slide's Background menu.
      await deselect();
      await app.run(`(document.querySelector(${J(tool("Background"))})?.scrollIntoView({ inline: "center", block: "nearest" }), true)`);
      await openMenu(tool("Background"));
      await snap(`${base}-background`);
      await closeMenus();
      // The folded Menus on a finger; the menu bar on the desktop (Arrange › Order).
      if (device.touch) {
        await app.run(`(document.querySelector(${Q(".dlv-sp-toolbar")}).scrollLeft = 0, true)`);
        await openMenu(`${MAIN} .dlv-sp-menus`);
        await snap(`${base}-menus`);
        await closeMenus();
      } else {
        const p = await picked();
        if (!p) {
          const k = await app.run(`[...document.querySelectorAll(${Q(".dlv-od-hit")})].pop()?.dataset.shape`);
          await app.run(`(document.querySelector(${Q(`.dlv-od-hit[data-shape="${k}"]`)}).click(), true)`);
          await until(`!!document.querySelector(${Q(".dlv-od-sel")})`);
        }
        assert.ok(await menuT("Arrange"), "the desktop's menu bar");
        await openMenu(`${MAIN} .dlv-sp-menu-t[data-t="Arrange"]`);
        const at = await app.run(`(() => { const t = [...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((x) => x.getClientRects().length > 0 && x.textContent.trim() === "Order"); if (!t) return null; const r = t.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        if (at) {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
          await sleep(400);
        }
        await snap(`${base}-arrange-order`);
        await closeMenus();
      }
      // Desktop: Align text on a shape whose alignment the deck does not name (a placeholder following its layout).
      if (device.name === "desktop") {
        const first = await app.run(`document.querySelector(${Q(".dlv-od-hit.is-text")})?.dataset.shape ?? null`);
        if (first) {
          await app.run(`(document.querySelector(${Q(`.dlv-od-hit[data-shape="${first}"]`)}).click(), true)`);
          await until(`!!document.querySelector(${Q(".dlv-sp-talign")})`);
          await snap(`${base}-align-state`);
        }
      }
      // Back as it opened for the next picture: the round's three steps undone (the words, Right, the insert), each
      // waited for; the insert undone last, so the shapes as opened say all three went.
      for (let i = 0; i < 3; i++) {
        await app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
        await key("z", "KeyZ", 90, CTRL);
        await sleep(250);
      }
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${n}`, 20_000);
    }
  }
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  writeFileSync(join(SHOTS, "manifest.json"), JSON.stringify(manifest, null, 2));
}
