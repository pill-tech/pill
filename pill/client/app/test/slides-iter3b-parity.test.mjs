// Slides Iter 3B (Track 3D): many shapes picked at once, Align and Distribute, Find and replace across the deck and a
// new slide in a layout. With no page: the box round a selection, mutual alignment, even distribution, the marquee's
// hit test, the deck-wide match engine (code points, case aside or not, never overlapping), Replace all's ops (the
// later matches of a paragraph first), each layout's boxes and its one-step ops. On the real engine (the prebuilt
// `pill_office_wasm_bg.wasm`): a group move, Align, Distribute, Delete and Duplicate of many shapes, Replace all with
// several matches in one paragraph (and why the order matters), its runs' formatting kept, and each layout's new slide,
// every one a single undo step. In the editor's source and CSS: the keys, the menus, the bar, the strip's New slide,
// the hygiene and the Iter 3 polish residuals. In the app (CHROME set, the hub built): Shift+click, a group drag with
// one undo, Cmd/Ctrl+A, Arrange › Align and Distribute, Delete of many, the canvas menu on many, Find and replace with
// Replace all undone in one, New slide and a layout; with SLIDES_SHOTS=<folder>, the 4-layer gate's pictures (Desktop
// 1440×900, iPad 1180×820 and 834×1194 and Phone 390×844 on a finger, Dark and Light).

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { crc32, deflateSync, inflateRawSync } from "node:zlib";
import { loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const WASM = resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm");
const J = JSON.stringify;
const SRC = (f) => readFileSync(resolve(OFFICE, f), "utf8");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const [W, JR, S, O, D] = await loadMany(["deliverables/office/wasmClient", "deliverables/office/opJournal", "deliverables/office/editSession", "deliverables/office/officeOps", "deliverables/office/deckModel"]);

const B = (x, y, cx, cy) => ({ x, y, cx, cy });
const SIZE = { w: 12_192_000, h: 6_858_000 };

// ------------------------------------------------------------------------------------------------- no page

describe("3B: many shapes, with no page", () => {
  test("the box round a selection; in % for the frame drawn round a group", () => {
    assert.deepEqual(D.selectionBox([B(10, 20, 30, 40), B(100, 5, 10, 10), B(50, 60, 5, 5)]), B(10, 5, 100, 60));
    assert.equal(D.selectionBox([]), null);
    assert.deepEqual(D.selectionHitBox([{ left: 10, top: 10, width: 5, height: 5 }, { left: 30, top: 2, width: 10, height: 4 }]), { left: 10, top: 2, width: 30, height: 13 });
  });

  test("Align with many: each edge or centre against the box round them, in the order given", () => {
    const boxes = [B(100, 100, 200, 100), B(500, 300, 100, 300), B(250, 700, 50, 50)];
    assert.deepEqual(D.alignSelection(boxes, "left").map((b) => b.x), [100, 100, 100]);
    assert.deepEqual(D.alignSelection(boxes, "right").map((b) => b.x + b.cx), [600, 600, 600]);
    assert.deepEqual(D.alignSelection(boxes, "center").map((b) => b.x + b.cx / 2), [350, 350, 350]);
    assert.deepEqual(D.alignSelection(boxes, "top").map((b) => b.y), [100, 100, 100]);
    assert.deepEqual(D.alignSelection(boxes, "bottom").map((b) => b.y + b.cy), [750, 750, 750]);
    assert.deepEqual(D.alignSelection(boxes, "middle").map((b) => b.y + b.cy / 2), [425, 425, 425]);
    // Only the one axis moves; sizes never change.
    for (const how of ["left", "center", "right"]) D.alignSelection(boxes, how).forEach((b, i) => assert.deepEqual([b.y, b.cx, b.cy], [boxes[i].y, boxes[i].cx, boxes[i].cy], how));
    assert.equal(D.sameBoxes(boxes, D.alignSelection(boxes, "left")), false);
    assert.equal(D.sameBoxes(D.alignSelection(boxes, "left"), D.alignSelection(D.alignSelection(boxes, "left"), "left")), true, "aligned already: nothing to do");
  });

  test("Distribute: the outer two stay, every gap between neighbours the same; three at least; any input order", () => {
    // Given out of order: the middle one by centre is the last given.
    const boxes = [B(0, 0, 100, 10), B(900, 50, 100, 10), B(150, 20, 200, 10)];
    const out = D.distributeSelection(boxes, "horizontal");
    assert.deepEqual(out.map((b) => b.x), [0, 900, 400], "gaps of 300 between 0..100, 400..600, 900..1000");
    assert.deepEqual(out.map((b) => b.y), [0, 50, 20], "the other axis untouched");
    const v = D.distributeSelection([B(0, 0, 10, 100), B(0, 120, 10, 50), B(0, 600, 10, 100), B(0, 250, 10, 50)], "vertical");
    const order = [...v].sort((a, b) => a.y - b.y);
    const gaps = order.slice(1).map((b, i) => b.y - (order[i].y + order[i].cy));
    assert.ok(gaps.every((g) => Math.abs(g - gaps[0]) <= 1), `even gaps ${gaps}`);
    assert.equal(order[0].y, 0);
    assert.equal(order[3].y, 600);
    assert.deepEqual(D.distributeSelection(boxes.slice(0, 2), "horizontal"), boxes.slice(0, 2), "two: nothing to space");
    assert.equal(D.MIN_DISTRIBUTE, 3);
  });

  test("the marquee: a box kept on the slide either way it is dragged; the shapes it touches (touching edges do not)", () => {
    assert.deepEqual(D.marqueeBox({ x: 60, y: 70 }, { x: 10, y: -5 }), { left: 10, top: 0, width: 50, height: 70 });
    assert.deepEqual(D.marqueeBox({ x: 90, y: 90 }, { x: 140, y: 120 }), { left: 90, top: 90, width: 10, height: 10 });
    const shapes = [
      { key: "a", box: { left: 0, top: 0, width: 10, height: 10 } },
      { key: "b", box: { left: 20, top: 20, width: 10, height: 10 } },
      { key: "c", box: { left: 10, top: 40, width: 10, height: 10 } },
    ];
    assert.deepEqual(D.marqueeHits({ left: 5, top: 5, width: 20, height: 20 }, shapes), ["a", "b"]);
    assert.deepEqual(D.marqueeHits({ left: 10, top: 10, width: 10, height: 10 }, shapes), [], "edges that only touch");
  });
});

describe("3B: Find and replace, with no page", () => {
  const slides = [
    { slide_id: 256, slide_index: 0, shapes: [{ shape_id: 2, shape_index: 0, has_text_frame: true, text: "The cat and the hat\nthe end" }, { shape_id: 3, shape_index: 1, has_text_frame: false, text: "the" }] },
    { slide_id: 257, slide_index: 1, shapes: [{ shape_id: null, shape_index: 0, has_text_frame: true, text: "Other 😀 the" }] },
  ];

  test("every match, slide by slide, shape by shape, paragraph by paragraph; case aside unless asked; no text frame, no match", () => {
    const m = D.deckMatches(slides, "the");
    assert.deepEqual(
      m.map((x) => [x.slideIndex, x.key, x.paragraphIndex, x.start, x.end, x.matchText]),
      [
        [0, "256:2:0", 0, 0, 3, "The"],
        [0, "256:2:0", 0, 12, 15, "the"],
        [0, "256:2:0", 1, 0, 3, "the"],
        [1, "257:i0", 0, 1, 4, "the"],
        [1, "257:i0", 0, 8, 11, "the"],
      ],
    );
    // "Other" holds one too; and code points, as the engine counts: the emoji is one character.
    assert.equal(m[4].start, [..."Other 😀 "].length);
    assert.deepEqual(
      D.deckMatches(slides, "The", true).map((x) => [x.slideIndex, x.start]),
      [[0, 0]],
      "Match case",
    );
    assert.deepEqual(D.deckMatches(slides, ""), []);
    assert.deepEqual(D.deckMatches([{ slide_id: 1, slide_index: 0, shapes: [{ shape_index: 0, has_text_frame: true, text: "aaaa" }] }], "aa").map((x) => x.start), [0, 2], "never overlapping");
    assert.equal(D.deckMatches(slides, "e", false, 2).length, 2, "counted up to the most");
  });

  test("Step 4 P2-1, M4: a slide number's or a date's field is never matched; a carriage return is a character of its paragraph", () => {
    const deck = [
      {
        slide_id: 300,
        slide_index: 0,
        shapes: [
          { shape_id: 2, shape_index: 0, has_text_frame: true, text: "Q4 2025 plan", placeholder: "title" },
          // A date the field writes, and one typed as plain words (no field): the second is found.
          { shape_id: 8, shape_index: 1, has_text_frame: true, text: "12/20/2025", placeholder: "dt", field_spans: [{ paragraph_index: 0, start: 0, end: 10, field_type: "datetime1" }] },
          { shape_id: 11, shape_index: 4, has_text_frame: true, text: "Dec 2025", placeholder: "dt" },
          { shape_id: 9, shape_index: 2, has_text_frame: true, text: "2025", placeholder: "sldNum", field_spans: [{ paragraph_index: 0, start: 0, end: 4, field_type: "slidenum" }] },
          { shape_id: 10, shape_index: 3, has_text_frame: true, text: "a\r2025\nb 2025" },
        ],
      },
    ];
    assert.deepEqual(
      D.deckMatches(deck, "2025").map((m) => [m.key, m.paragraphIndex, m.start]),
      [
        ["300:2:0", 0, 3],
        ["300:11:4", 0, 4],
        ["300:10:3", 0, 2],
        ["300:10:3", 1, 2],
      ],
    );
  });

  test("Follow-up: a field's span as the engine gives it (`field_spans`): a match reaching into one is passed by, one beside it is found", () => {
    // "Page 7 of 7": the first 7 is a slide number field (5..6); a zero-width field sits at 9 (between "of" and " 7").
    const shape = { shape_id: 4, shape_index: 0, has_text_frame: true, text: "Page 7 of 7\nnext 7", field_spans: [{ paragraph_index: 0, start: 5, end: 6, field_type: "slidenum" }, { paragraph_index: 0, start: 9, end: 9 }] };
    const at = (q) => D.deckMatches([{ slide_id: 1, slide_index: 0, shapes: [shape] }], q).map((m) => [m.paragraphIndex, m.start, m.end]);
    assert.deepEqual(at("7"), [
      [0, 10, 11],
      [1, 5, 6],
    ], "the field's 7 left out; the same words in another paragraph found (a span is its paragraph's)");
    assert.deepEqual(at("Page 7"), [], "overlapping the field");
    assert.deepEqual(at("Page "), [[0, 0, 5]], "ending where the field starts: beside it");
    assert.deepEqual(at("of 7"), [], "an empty field strictly inside");
    assert.deepEqual(at("of"), [[0, 7, 9]], "ending at the empty field: beside it");
    assert.deepEqual(at(" 7"), [[0, 9, 11], [1, 4, 6]], "starting at the empty field: beside it");
    // After a passed-by place the search goes on one character on, never skipping a match that starts inside it.
    assert.deepEqual(
      D.deckMatches([{ slide_id: 1, slide_index: 0, shapes: [{ shape_index: 0, has_text_frame: true, text: "aaaa", field_spans: [{ paragraph_index: 0, start: 0, end: 1 }] }] }], "aa").map((m) => m.start),
      [1],
    );
    assert.equal(D.touchesField({ start: 2, end: 4 }, 0, 2), false);
    assert.equal(D.touchesField({ start: 2, end: 4 }, 3, 5), true);
    assert.equal(D.touchesField({ start: 2, end: 2 }, 0, 2), false);
    assert.equal(D.touchesField({ start: 2, end: 2 }, 1, 3), true);
    assert.equal(D.isFieldPlaceholder, undefined, "the placeholder guess is gone: the engine's spans decide");
  });

  test("Step 4 P2-2: Replace goes on after the words it wrote, never onto them; round to the first past the last", () => {
    const at = (slideIndex, shape_index, paragraphIndex, start) => ({ slideIndex, shape: { shape_id: 1, shape_index }, paragraphIndex, start });
    // "Q4" replaced by "Q4 2026" at 0: the fresh matches are the new "Q4" at 0 and one on slide 2.
    const fresh = [at(0, 0, 0, 0), at(2, 1, 0, 4)];
    assert.equal(D.matchAfter(fresh, at(0, 0, 0, 0), "Q4 2026"), 1, "on to slide 2, not the words just written");
    assert.equal(D.matchAfter([at(0, 0, 0, 0), at(0, 0, 0, 9)], at(0, 0, 0, 0), "Q4 2026"), 1, "the next in the same paragraph, past the new words");
    assert.equal(D.matchAfter([at(0, 0, 0, 0), at(2, 1, 0, 4)], at(2, 1, 0, 4), "Q4 2026"), 0, "the last replaced: round to the first");
    assert.equal(D.matchAfter([at(0, 0, 1, 0)], at(0, 0, 0, 5), "x"), 0, "a later paragraph");
    assert.equal(D.matchAfter([at(0, 0, 0, 3)], at(0, 0, 0, 0), "😀😀😀"), 0, "the end in code points");
  });

  test("the counter, the steps round, where a search starts", () => {
    assert.equal(D.findCounter(0, 5, "x"), "1 / 5");
    assert.equal(D.findCounter(9, 5, "x"), "5 / 5");
    assert.equal(D.findCounter(0, 0, "x"), "0 / 0");
    assert.equal(D.findCounter(0, 0, ""), "");
    assert.equal(D.findCounter(0, D.DECK_FIND_MOST, "x"), `1 / ${D.DECK_FIND_MOST}+`);
    assert.equal(D.findStep(4, 5, 1), 0);
    assert.equal(D.findStep(0, 5, -1), 4);
    assert.equal(D.findStep(0, 0, 1), 0);
    assert.equal(D.firstMatchFrom([{ slideIndex: 0 }, { slideIndex: 2 }, { slideIndex: 3 }], 1), 1);
    assert.equal(D.firstMatchFrom([{ slideIndex: 0 }], 4), 0, "none after: the first");
  });

  test("Replace all: one range op a match, the later matches of a paragraph first, each by its slide and shape", () => {
    const ops = D.replaceOps(D.deckMatches(slides, "the"), "a");
    assert.deepEqual(
      ops.map((o) => [o.slide_index, o.slide_id, J(o.shape), o.paragraph_index, o.start, o.end, o.expect_text, o.new_text]),
      [
        [0, 256, J({ id: 2 }), 0, 12, 15, "the", "a"],
        [0, 256, J({ id: 2 }), 0, 0, 3, "The", "a"],
        [0, 256, J({ id: 2 }), 1, 0, 3, "the", "a"],
        [1, 257, J({ index: 0 }), 0, 8, 11, "the", "a"],
        [1, 257, J({ index: 0 }), 0, 1, 4, "the", "a"],
      ],
    );
    for (const o of ops) assert.equal(o.op, "pptx_replace_text_range");
    assert.equal(D.replaceOps(D.deckMatches(slides, "the"), "x\ny")[0].new_text, "x\u000by", "a line break stays in its paragraph");
    assert.equal(D.replaceOps(D.deckMatches(slides, "the", true), "the").length, 0, "the same words: nothing to do");
  });
});

describe("3B: slide layouts, with no page", () => {
  test("five layouts, Title and body the default; each one's boxes on the slide", () => {
    assert.deepEqual(
      D.SLIDE_LAYOUTS.map((l) => [l.id, l.label]),
      [
        ["title-body", "Title and body"],
        ["title", "Title slide"],
        ["section", "Section header"],
        ["two-columns", "Two columns"],
        ["blank", "Blank"],
      ],
    );
    assert.equal(D.DEFAULT_LAYOUT, "title-body");
    assert.deepEqual(
      D.SLIDE_LAYOUTS.map((l) => D.layoutBoxes(l.id).length),
      [2, 2, 1, 3, 0],
    );
    for (const l of D.SLIDE_LAYOUTS) for (const b of D.layoutBoxes(l.id)) assert.ok(b.x >= 0 && b.y >= 0 && b.x + b.w <= 1 && b.y + b.h <= 1, `${l.id} on the slide`);
    const [a, b] = D.layoutBoxes("two-columns").slice(1);
    assert.ok(a.x + a.w < b.x, "two columns side by side");
  });

  test("Follow-up: New slide says why it is off only when the reason is its own (the engine adds no slide here); never a slide's contents", () => {
    assert.equal(D.newSlideOff(true, ["pptx_add_slide", "pptx_add_text_box"]), null);
    assert.equal(D.newSlideOff(false, ["pptx_add_slide"]), null, "not editable here: the trail says so for every tool");
    assert.equal(D.newSlideOff(false, []), null);
    assert.equal(D.newSlideOff(true, []), "Can't add here", "an editable file whose map lists no new slide, in the surface's voice");
    assert.equal(D.newSlideOff(true, undefined), "Can't add here");
    assert.equal(D.layoutSource, undefined, "no slide is copied: none can keep New slide off");
    assert.equal(D.isDeletableShape, undefined);
  });

  test("Step 4 P2-3: deleting many: connectors first, then the rest from the top down; ids kept, positions as they stand", () => {
    const all = [
      { shape_index: 0, shape_id: 81, kind: "connector" },
      { shape_index: 1, shape_id: 80, kind: "shape" },
      { shape_index: 2, shape_id: null, kind: "picture" },
      { shape_index: 3, shape_id: null, kind: "connector" },
      { shape_index: 4, shape_id: 12, kind: "shape" },
    ];
    assert.deepEqual(
      D.deleteShapesOps(0, 256, all, [all[1], all[0], all[2], all[3]]).map((o) => [o.slide_id, J(o.shape)]),
      [
        [256, J({ index: 3 })],
        [256, J({ id: 81 })],
        [256, J({ index: 1 })],
        [256, J({ id: 80 })],
      ],
      "the connectors (3, then 81) before the shape 81 holds; then the id-less picture at its place after two deletes, then 80",
    );
    assert.deepEqual(D.deleteShapesOps(1, undefined, all, [all[4]]), [{ op: "pptx_delete_shape", slide_index: 1, shape: { id: 12 } }]);
  });

  test("the ops: an empty slide at the place asked (`pptx_add_slide`), then the layout's boxes, each sized", () => {
    const ops = D.layoutSlideOps(1, "title-body", SIZE, false);
    assert.deepEqual(ops[0], { op: "pptx_add_slide", position: 1 });
    assert.deepEqual(
      ops.map((o) => o.op),
      ["pptx_add_slide", "pptx_add_text_box", "pptx_set_shape_style", "pptx_add_text_box", "pptx_set_shape_style"],
      "no copy, no deletes, no notes to clear",
    );
    const adds = ops.filter((o) => o.op === "pptx_add_text_box");
    assert.deepEqual(
      adds.map((o) => o.text),
      ["Title", "Text"],
    );
    assert.ok(adds.every((o) => o.slide_index === 1 && o.slide_id === undefined && o.rtl === false));
    assert.deepEqual(
      ops.filter((o) => o.op === "pptx_set_shape_style").map((o) => [o.slide_index, o.shape.index, o.style.text.size_pt]),
      [
        [1, 0, 32],
        [1, 1, 20],
      ],
    );
    assert.deepEqual(D.layoutSlideOps(3, "blank", SIZE), [{ op: "pptx_add_slide", position: 3 }], "Blank: the empty slide alone");
    assert.equal(D.layoutSlideOps(0, "title", SIZE).find((o) => o.op === "pptx_add_text_box").rtl, undefined, "no direction asked: none said");
    // A 4:3 slide's text scales with its height.
    assert.equal(D.layoutSlideOps(1, "title", { w: 9_144_000, h: 3_429_000 }).find((o) => o.op === "pptx_set_shape_style").style.text.size_pt, 22);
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

/** "Launch Review Deck.pptx" as the showcase seeds it (as `slides-iter2-1e.test.mjs`): six slides and a text box. */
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

/** Every part of a package, in its order: name and bytes. */
function parts(bytes) {
  const b = Buffer.from(bytes);
  let end = b.length - 22;
  while (end >= 0 && b.readUInt32LE(end) !== 0x06054b50) end--;
  const out = [];
  for (let k = 0, at = b.readUInt32LE(end + 16); k < b.readUInt16LE(end + 10); k++) {
    const nameLen = b.readUInt16LE(at + 28);
    const local = b.readUInt32LE(at + 42);
    const name = b.subarray(at + 46, at + 46 + nameLen).toString("utf8");
    const from = local + 30 + b.readUInt16LE(local + 26) + b.readUInt16LE(local + 28);
    const raw = b.subarray(from, from + b.readUInt32LE(at + 20));
    out.push({ name, data: b.readUInt16LE(at + 10) === 8 ? inflateRawSync(raw) : Buffer.from(raw) });
    at += 46 + nameLen + b.readUInt16LE(at + 30) + b.readUInt16LE(at + 32);
  }
  return out;
}
/** A package of these parts, stored. */
function zipStored(entries) {
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const { name, data } of entries) {
    const n = Buffer.from(name, "utf8");
    const crc = crc32(data);
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0);
    lh.writeUInt16LE(20, 4);
    lh.writeUInt16LE(0x21, 12);
    lh.writeUInt32LE(crc, 14);
    lh.writeUInt32LE(data.length, 18);
    lh.writeUInt32LE(data.length, 22);
    lh.writeUInt16LE(n.length, 26);
    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0);
    ch.writeUInt16LE(20, 4);
    ch.writeUInt16LE(20, 6);
    ch.writeUInt16LE(0x21, 14);
    ch.writeUInt32LE(crc, 16);
    ch.writeUInt32LE(data.length, 20);
    ch.writeUInt32LE(data.length, 24);
    ch.writeUInt16LE(n.length, 28);
    ch.writeUInt32LE(offset, 42);
    locals.push(lh, n, data);
    centrals.push(ch, n);
    offset += 30 + n.length + data.length;
  }
  const cd = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cd.length, 12);
  eocd.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, cd, eocd]);
}
/** A slide part with more shapes at the top of its tree, as PowerPoint writes them. */
const withShapes = (bytes, part, xml) => zipStored(parts(bytes).map((p) => (p.name === part ? { name: p.name, data: Buffer.from(p.data.toString("utf8").replace("</p:spTree>", `${xml}</p:spTree>`), "utf8") } : p)));
const GROUP_XML =
  '<p:grpSp><p:nvGrpSpPr><p:cNvPr id="90" name="Group 1"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="914400" y="914400"/><a:ext cx="1828800" cy="914400"/><a:chOff x="914400" y="914400"/><a:chExt cx="1828800" cy="914400"/></a:xfrm></p:grpSpPr><p:sp><p:nvSpPr><p:cNvPr id="91" name="Box"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="914400" y="914400"/><a:ext cx="1828800" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:sp></p:grpSp>';
const SLIDE_NUMBER_XML =
  '<p:sp><p:nvSpPr><p:cNvPr id="70" name="Slide Number"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldNum" sz="quarter" idx="12"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr lang="en-US"/><a:t>7</a:t></a:fld><a:endParaRPr lang="en-US"/></a:p></p:txBody></p:sp>';
const TABLE_XML =
  '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="95" name="Table 1"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="914400" y="2743200"/><a:ext cx="3657600" cy="741680"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr firstRow="1"/><a:tblGrid><a:gridCol w="3657600"/></a:tblGrid><a:tr h="370840"><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Cell</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>';
/** An entrance effect on the slide's first shape, as PowerPoint writes it: the capability map locks the slide. */
const TIMING_XML =
  '<p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"/></p:par></p:tnLst></p:timing>';
/** A plain text box (no placeholder) whose words hold a slide number's field and an empty field: "Page 7 of 7 7". */
const INLINE_FIELDS_XML =
  '<p:sp><p:nvSpPr><p:cNvPr id="60" name="Footer words"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="914400" y="4572000"/><a:ext cx="4572000" cy="457200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Page </a:t></a:r><a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2C}" type="slidenum"><a:rPr lang="en-US"/><a:t>7</a:t></a:fld><a:r><a:rPr lang="en-US"/><a:t> of 7</a:t></a:r><a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2D}" type="datetime1"><a:rPr lang="en-US"/></a:fld><a:r><a:rPr lang="en-US"/><a:t> 7</a:t></a:r></a:p></p:txBody></p:sp>';
/** A date placeholder whose words are typed (a run, not a field), as a fixed date is. */
const FIXED_DATE_XML =
  '<p:sp><p:nvSpPr><p:cNvPr id="61" name="Date"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="dt" sz="half" idx="10"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Dec 2025</a:t></a:r></a:p></p:txBody></p:sp>';
/** A connector below (behind) the rectangle it is attached to, as a flowchart sent to the back leaves it. */
const CONNECTOR_XML =
  '<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="81" name="Connector"/><p:cNvCxnSpPr><a:stCxn id="80" idx="0"/></p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm><a:off x="914400" y="3000000"/><a:ext cx="2000000" cy="0"/></a:xfrm><a:prstGeom prst="line"><a:avLst/></a:prstGeom></p:spPr></p:cxnSp><p:sp><p:nvSpPr><p:cNvPr id="80" name="Target"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="2914400" y="2600000"/><a:ext cx="1000000" cy="800000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:sp>';

const engineSkip = existsSync(WASM) ? false : "no prebuilt pill-office-wasm in the tree";

describe("3B on the real engine (prebuilt pill-office-wasm)", { skip: engineSkip }, () => {
  const open = async (name) => {
    const { glue, engine: e } = await engine();
    const bytes = launchDeck(glue);
    const { session } = await S.OfficeEditSession.open(bytes, e, new JR.OpJournal({ ...KEY, deliverableId: name }, memoryStorage()));
    const deck = () => session.view.inspection.deck;
    return { e, glue, session, deck, slide: (i = 0) => deck().slides[i], size: () => D.slideSize(deck()) };
  };
  /** Three rectangles on slide 0, left to right, uneven gaps: what a group is made of here. */
  const threeRects = async (s) => {
    const sid = s.slide().slide_id;
    const ids0 = new Set(s.slide().shapes.map((x) => x.shape_id));
    const ops = [B(500_000, 600_000, 1_000_000, 800_000), B(2_400_000, 1_200_000, 1_400_000, 600_000), B(8_000_000, 900_000, 1_200_000, 1_000_000)].flatMap((b) => O.addShapeOps(0, sid, "rect", b));
    const r = await s.session.stage({ label: "Insert shapes", ops });
    assert.equal(r.ok, true, r.message);
    // The three just added (the deck's own text box may read back as a rectangle too).
    const added = s.slide().shapes.filter((x) => !ids0.has(x.shape_id));
    assert.equal(added.length, 3);
    return added;
  };
  const step = async (s, label, ops) => {
    const before = s.session.state.staged;
    const r = await s.session.stage({ label, ops });
    assert.equal(r.ok, true, `${label}: ${r.message}`);
    assert.equal(s.session.state.staged, before + 1, `${label}: one undo step`);
  };
  const boundsOf = (s, shapes) => shapes.map((x) => s.slide().shapes.find((y) => y.shape_id === x.shape_id).bounds);

  test("a group move, Align and Distribute: every shape in one step, and one Undo puts them all back", async () => {
    const s = await open("group");
    const sid = s.slide().slide_id;
    const rects = await threeRects(s);
    const at0 = boundsOf(s, rects);
    // A drag of the group: the same step for each (the editor's onPointerUp).
    await step(
      s,
      "Move shapes",
      rects.flatMap((x, i) => O.shapeTransformOps(0, sid, O.shapeById(x.shape_id, x.shape_index), at0[i], D.moveBounds(at0[i], 300_000, -100_000))),
    );
    assert.deepEqual(
      boundsOf(s, rects).map((b, i) => [b.x - at0[i].x, b.y - at0[i].y]),
      [
        [300_000, -100_000],
        [300_000, -100_000],
        [300_000, -100_000],
      ],
    );
    await s.session.undo();
    assert.deepEqual(boundsOf(s, rects), at0, "one Undo: all three back");
    // Align › Top against their box.
    const top = D.alignSelection(at0, "top");
    await step(
      s,
      "Align shapes",
      rects.flatMap((x, i) => O.shapeTransformOps(0, sid, O.shapeById(x.shape_id, x.shape_index), at0[i], top[i])),
    );
    assert.deepEqual(boundsOf(s, rects).map((b) => b.y), [600_000, 600_000, 600_000]);
    await s.session.undo();
    // Distribute › Horizontally.
    const even = D.distributeSelection(at0, "horizontal");
    await step(
      s,
      "Distribute shapes",
      rects.flatMap((x, i) => O.shapeTransformOps(0, sid, O.shapeById(x.shape_id, x.shape_index), at0[i], even[i])),
    );
    const got = boundsOf(s, rects).sort((a, b) => a.x - b.x);
    const gaps = got.slice(1).map((b, i) => b.x - (got[i].x + got[i].cx));
    assert.ok(Math.abs(gaps[0] - gaps[1]) <= 1, `even gaps ${gaps}`);
    await s.session.undo();
    assert.deepEqual(boundsOf(s, rects), at0);
  });

  test("Delete and Duplicate of many: one step each, the last in the stack deleted first", async () => {
    const s = await open("many");
    const sid = s.slide().slide_id;
    const rects = await threeRects(s);
    const n0 = s.slide().shapes.length;
    // Duplicate: each copy on top, offset as the first paste.
    await step(
      s,
      "Duplicate shapes",
      rects.flatMap((x) => {
        const { dx, dy } = D.duplicateOffset(x.bounds, s.size());
        return O.duplicateShapeOps(0, sid, O.shapeById(x.shape_id, x.shape_index), dx, dy);
      }),
    );
    assert.equal(s.slide().shapes.length, n0 + 3);
    await s.session.undo();
    // Delete, as the editor orders it (by position, last first) even by position alone.
    const gone = [...rects].sort((a, b) => b.shape_index - a.shape_index);
    await step(
      s,
      "Delete shapes",
      gone.flatMap((x) => O.deleteShapeOps(0, sid, { index: x.shape_index })),
    );
    assert.equal(s.slide().shapes.length, n0 - 3);
    assert.equal(s.slide().shapes.some((x) => rects.some((y) => y.shape_id === x.shape_id)), false);
    await s.session.undo();
    assert.equal(s.slide().shapes.length, n0);
  });

  test("Replace all: several matches in one paragraph and across slides, one step; the order is why it holds", async () => {
    const s = await open("replace");
    const body = s.slide(3).shapes.find((x) => x.text.startsWith("Maghreb"));
    // Several "o" in one paragraph (and on other slides): each replaced by a longer word.
    const matches = D.deckMatches(s.deck().slides, "o");
    const perPara = new Map();
    for (const m of matches) perPara.set(`${m.slideIndex}:${m.key}:${m.paragraphIndex}`, (perPara.get(`${m.slideIndex}:${m.key}:${m.paragraphIndex}`) ?? 0) + 1);
    assert.ok([...perPara.values()].some((n) => n >= 3), "a paragraph with three matches or more");
    // In the order the deck reads (ascending), the second match of a paragraph is looked for where it no longer is.
    const ascending = D.replaceOps(matches, "00").reverse();
    const refused = await s.session.stage({ label: "Replace all", ops: ascending });
    assert.equal(refused.ok, false, "ascending offsets: refused, nothing changed");
    const before = s.session.state.staged;
    const texts0 = s.deck().slides.map((x) => x.shapes.map((y) => y.text));
    await step(s, "Replace all", D.replaceOps(matches, "00"));
    assert.equal(s.session.state.staged, before + 1);
    const want = texts0.map((shapes) => shapes.map((t) => t.replace(/o/gi, "00")));
    assert.deepEqual(
      s.deck().slides.map((x) => x.shapes.map((y) => y.text)),
      want,
      "every o, upper or lower, in every shape",
    );
    assert.equal(D.deckMatches(s.deck().slides, "o").length, 0);
    await s.session.undo();
    assert.deepEqual(
      s.deck().slides.map((x) => x.shapes.map((y) => y.text)),
      texts0,
      "one Undo",
    );
    assert.ok(body);
  });

  test("Replace keeps each run's own look: a bold word replaced stays bold", async () => {
    const s = await open("runs");
    const sid = s.slide(1).slide_id;
    const shape = s.slide(1).shapes.find((x) => x.text.startsWith("Revenue"));
    await step(s, "Bold", O.shapeStyleOps(1, sid, O.shapeById(shape.shape_id, shape.shape_index), { text: { bold: true } }));
    const m = D.deckMatches(s.deck().slides, "quarter");
    assert.equal(m.length, 1);
    await step(s, "Replace", D.replaceOps(m, "half"));
    // The slide's part, whatever the copies named it: the one with the new words.
    const xml = Array.from({ length: 12 }, (_, i) => partText(s.session.view.bytes, `ppt/slides/slide${i + 1}.xml`)).find((x) => x?.includes("half")) ?? "";
    const at = xml.indexOf("half");
    assert.ok(at > 0, "the new words");
    const run = xml.slice(xml.lastIndexOf("<a:r>", at), at);
    assert.match(run, /\bb="1"/, "the run's bold kept");
    assert.ok(s.slide(1).shapes.find((x) => x.shape_id === shape.shape_id).text.startsWith("Revenue up 18% on the half\n"));
  });

  test("New slide: each layout an empty slide after the one in view, its boxes in place, the slide in view untouched; one Undo takes it away", async () => {
    const s = await open("layouts");
    const sid0 = s.slide(0).slide_id;
    const noted = (await s.session.stage({ label: "Edit speaker notes", ops: O.speakerNotesOps(0, s.slide(0).notes ?? "", "Open with the Gulf") })).ok;
    for (const l of D.SLIDE_LAYOUTS) {
      const ids0 = s.deck().slides.map((x) => x.slide_id);
      const shapes0 = s.slide(0).shapes.map((x) => x.text);
      await step(s, "New slide", D.layoutSlideOps(1, l.id, s.size(), false));
      const made = s.slide(1);
      assert.equal(s.deck().slides.length, ids0.length + 1, l.id);
      assert.ok(!ids0.includes(made.slide_id), `${l.id}: a new slide`);
      assert.equal(s.slide(0).slide_id, sid0, `${l.id}: the slide in view stays first`);
      assert.deepEqual(s.slide(0).shapes.map((x) => x.text), shapes0, `${l.id}: the slide in view untouched`);
      assert.equal(made.hidden, false, `${l.id}: shown`);
      assert.deepEqual(
        made.shapes.map((x) => x.text),
        D.layoutBoxes(l.id).map((b) => b.text),
        `${l.id}: only the layout's boxes`,
      );
      assert.equal(made.notes ?? "", "", `${l.id}: no notes`);
      for (const [k, b] of D.layoutBoxes(l.id).entries()) {
        const x = made.shapes[k];
        assert.ok(Math.abs(x.bounds.x - Math.round(s.size().w * b.x)) <= 1 && Math.abs(x.bounds.cy - Math.round(s.size().h * b.h)) <= 1, `${l.id} box ${k} placed`);
        assert.equal(x.font_size_pt, Math.max(1, Math.round((b.pt * s.size().h) / D.DEFAULT_SLIDE_H)), `${l.id} box ${k} sized`);
      }
      if (noted) assert.equal(s.slide(0).notes, "Open with the Gulf", "the slide in view keeps its notes");
      await s.session.undo();
      assert.deepEqual(
        s.deck().slides.map((x) => x.slide_id),
        ids0,
        `${l.id}: one Undo, the deck as it was`,
      );
    }
    // At the end of the deck, and at its start.
    const n = s.deck().slides.length;
    await step(s, "New slide", D.layoutSlideOps(n, "title", s.size(), false));
    assert.deepEqual(s.slide(n).shapes.map((x) => x.text), ["Title", "Subtitle"], "after the last");
    await s.session.undo();
    await step(s, "New slide", D.layoutSlideOps(0, "section", s.size(), false));
    assert.deepEqual(s.slide(0).shapes.map((x) => x.text), ["Section title"], "before the first");
    assert.equal(s.slide(1).slide_id, sid0);
    await s.session.undo();
  });
});

describe("3B Step 4 on the real engine (prebuilt pill-office-wasm)", { skip: engineSkip }, () => {
  /** A blank deck of two slides, the first with `xml` added to its tree (every slide, with `every`; `after` past the tree, `hide` hidden). */
  const deckWith = async (name, xml, slideCount = 2, { every = false, after = "", hide = false } = {}) => {
    const { glue, engine: e } = await engine();
    let bytes = Buffer.from(glue.create_blank("pptx"));
    if (slideCount > 1) bytes = Buffer.from(glue.apply_operations(bytes, J(Array.from({ length: slideCount - 1 }, () => ({ op: "pptx_duplicate_slide", slide_index: 0 })))));
    const slideParts = parts(bytes)
      .map((p) => p.name)
      .filter((n) => /^ppt\/slides\/slide\d+\.xml$/.test(n));
    for (const part of every ? slideParts : ["ppt/slides/slide1.xml"]) {
      bytes = withShapes(bytes, part, xml);
      const edit = (t) => (hide ? t.replace("<p:sld ", '<p:sld show="0" ') : t).replace("</p:sld>", `${after}</p:sld>`);
      if (after || hide) bytes = zipStored(parts(bytes).map((p) => (p.name === part ? { name: p.name, data: Buffer.from(edit(p.data.toString("utf8")), "utf8") } : p)));
    }
    const { session } = await S.OfficeEditSession.open(bytes, e, new JR.OpJournal({ ...KEY, deliverableId: name }, memoryStorage()));
    const deck = () => session.view.inspection.deck;
    return { session, deck, locked: () => O.lockedTargets(session.view.inspection.capabilities), size: () => D.slideSize(deck()) };
  };

  test("Follow-up P1: every slide holds a group, a table and an animation: New slide still makes one, one step; one Undo takes it away", async () => {
    const s = await deckWith("every-locked", GROUP_XML + TABLE_XML, 3, { every: true, after: TIMING_XML });
    const slides0 = s.deck().slides;
    for (const sl of slides0) {
      assert.ok(sl.shapes.some((x) => x.kind === "group") && sl.shapes.some((x) => x.kind === "graphic_frame"), `slide ${sl.slide_index}: a group and a table`);
      assert.ok(s.locked().has(`slide:${sl.slide_index}`), `slide ${sl.slide_index}: animated, the map keeps it`);
    }
    assert.equal(D.newSlideOff(true, s.session.view.inspection.capabilities.operations), null, "New slide on");
    const ids0 = slides0.map((x) => x.slide_id);
    const staged = s.session.state.staged;
    const r = await s.session.stage({ label: "New slide", ops: D.layoutSlideOps(1, "title-body", s.size(), false) });
    assert.equal(r.ok, true, r.message);
    assert.equal(s.session.state.staged, staged + 1, "one step");
    assert.equal(s.deck().slides.length, 4);
    assert.deepEqual(
      s.deck().slides[1].shapes.map((x) => x.text),
      ["Title", "Text"],
    );
    assert.equal(s.locked().has("slide:1"), false, "the new slide is no animated one");
    assert.ok(s.deck().slides[0].shapes.some((x) => x.kind === "group"), "the slide in view keeps its group");
    await s.session.undo();
    assert.deepEqual(
      s.deck().slides.map((x) => x.slide_id),
      ids0,
      "one Undo",
    );
    // Every slide hidden: no slide is copied, so none needs to be shown.
    const hidden = await deckWith("every-hidden", "", 2, { every: true, hide: true });
    assert.ok(hidden.deck().slides.every((x) => x.hidden), "every slide hidden");
    const h = await hidden.session.stage({ label: "New slide", ops: D.layoutSlideOps(2, "blank", hidden.size(), false) });
    assert.equal(h.ok, true, h.message);
    assert.equal(hidden.deck().slides.length, 3);
    assert.equal(hidden.deck().slides[2].hidden, false, "the new slide shown");
  });

  test("Follow-up M6: a deck with no slide: New slide makes the first, at position 0, one step", async () => {
    const { glue, engine: e } = await engine();
    let bytes = Buffer.from(glue.create_blank("pptx"));
    const sid = glue.inspect_document(bytes).deck.slides[0].slide_id;
    bytes = Buffer.from(glue.apply_operations(bytes, J([{ op: "pptx_delete_slide", slide_index: 0, slide_id: sid }])));
    const { session } = await S.OfficeEditSession.open(bytes, e, new JR.OpJournal({ ...KEY, deliverableId: "empty" }, memoryStorage()));
    const deck = () => session.view.inspection.deck;
    assert.equal(deck().slides.length, 0, "no slide");
    assert.equal(D.newSlideOff(true, session.view.inspection.capabilities.operations), null, "New slide on");
    const r = await session.stage({ label: "New slide", ops: D.layoutSlideOps(0, "title", D.slideSize(deck()), false) });
    assert.equal(r.ok, true, r.message);
    assert.equal(session.state.staged, 1, "one step");
    assert.deepEqual(
      deck().slides.map((x) => x.shapes.map((y) => y.text)),
      [["Title", "Subtitle"]],
    );
    await session.undo();
    assert.equal(deck().slides.length, 0, "one Undo");
  });

  test("P2-1: Find leaves a slide number's field out; Replace all of the rest goes in, one step (the field's range the engine refuses)", async () => {
    const s = await deckWith("p2-field", SLIDE_NUMBER_XML);
    const sid = s.deck().slides[0].slide_id;
    let r = await s.session.stage({ label: "Add text box", ops: D.textBoxAtOps(0, sid, B(914_400, 4_000_000, 3_000_000, 600_000), "Page 7 of 9") });
    assert.equal(r.ok, true, r.message);
    const num = s.deck().slides[0].shapes.find((x) => x.placeholder === "sldNum");
    assert.equal(num?.text, "7", "the field's words are in the summary");
    assert.deepEqual(num.field_spans, [{ paragraph_index: 0, start: 0, end: 1, field_type: "slidenum" }], "and where its field is");
    const m = D.deckMatches(s.deck().slides, "7");
    assert.deepEqual(
      m.map((x) => x.matchText),
      ["7"],
    );
    assert.notEqual(m[0].key, D.shapeKeyOf(sid, num), "never the slide number");
    // Why: the field's own range is refused, and a batch with it would be refused whole.
    const field = { slideId: sid, slideIndex: 0, shape: num, key: D.shapeKeyOf(sid, num), paragraphIndex: 0, start: 0, end: 1, matchText: "7" };
    r = await s.session.stage({ label: "Replace all", ops: D.replaceOps([...m, field], "8") });
    assert.equal(r.ok, false, "a field in the batch: refused whole");
    const staged = s.session.state.staged;
    r = await s.session.stage({ label: "Replace all", ops: D.replaceOps(m, "8") });
    assert.equal(r.ok, true, r.message);
    assert.equal(s.session.state.staged, staged + 1);
    assert.ok(s.deck().slides[0].shapes.some((x) => x.text === "Page 8 of 9"));
    assert.equal(s.deck().slides[0].shapes.find((x) => x.placeholder === "sldNum").text, "7", "the slide number untouched");
  });

  test("Follow-up: a field inside a plain text box, an empty field, and a date typed as words: Replace all goes in whole, the fields untouched", async () => {
    const s = await deckWith("fields-inline", INLINE_FIELDS_XML + FIXED_DATE_XML);
    const shapes = () => s.deck().slides[0].shapes;
    const box = shapes().find((x) => x.shape_id === 60);
    const date = shapes().find((x) => x.shape_id === 61);
    assert.equal(box.text, "Page 7 of 7 7");
    assert.deepEqual(
      box.field_spans.map((f) => [f.paragraph_index, f.start, f.end]),
      [
        [0, 5, 6],
        [0, 11, 11],
      ],
      "the slide number's field and the empty one, at the engine's offsets",
    );
    assert.equal(date.placeholder, "dt");
    assert.equal(date.field_spans, undefined, "a date typed as words holds no field");
    // "7": the field's 7 passed by; the plain 7s found. "7 7" across the empty field: passed by.
    assert.deepEqual(
      D.deckMatches(s.deck().slides, "7").map((x) => [x.key, x.start]),
      [
        [D.shapeKeyOf(s.deck().slides[0].slide_id, box), 10],
        [D.shapeKeyOf(s.deck().slides[0].slide_id, box), 12],
      ],
    );
    assert.deepEqual(D.deckMatches(s.deck().slides, "7 7"), [], "never across the empty field");
    // Why the empty field matters: the engine refuses a range holding it.
    const across = { slideId: s.deck().slides[0].slide_id, slideIndex: 0, shape: box, key: D.shapeKeyOf(s.deck().slides[0].slide_id, box), paragraphIndex: 0, start: 10, end: 13, matchText: "7 7" };
    let r = await s.session.stage({ label: "Replace", ops: D.replaceOps([across], "x") });
    assert.equal(r.ok, false, "a range holding the empty field: refused");
    const staged = s.session.state.staged;
    r = await s.session.stage({ label: "Replace all", ops: D.replaceOps(D.deckMatches(s.deck().slides, "7"), "9") });
    assert.equal(r.ok, true, r.message);
    assert.equal(s.session.state.staged, staged + 1, "one step, never refused whole");
    const after = shapes().find((x) => x.shape_id === 60);
    assert.equal(after.text, "Page 7 of 9 9", "the field's 7 kept");
    assert.deepEqual(after.field_spans.map((f) => [f.start, f.end]), [[5, 6], [11, 11]]);
    // The typed date is found and replaced like any words.
    const dm = D.deckMatches(s.deck().slides, "2025");
    assert.deepEqual(dm.map((x) => x.key), [D.shapeKeyOf(s.deck().slides[0].slide_id, date)]);
    r = await s.session.stage({ label: "Replace all", ops: D.replaceOps(dm, "2026") });
    assert.equal(r.ok, true, r.message);
    assert.equal(shapes().find((x) => x.shape_id === 61).text, "Dec 2026");
  });

  test("P2-3: deleting a connector behind the shape it holds, with the shape: refused by stack order, taken connector first, one step", async () => {
    const s = await deckWith("p2-connector", CONNECTOR_XML);
    const slide = () => s.deck().slides[0];
    const sid = slide().slide_id;
    const cxn = slide().shapes.find((x) => x.shape_id === 81);
    const target = slide().shapes.find((x) => x.shape_id === 80);
    assert.equal(cxn.kind, "connector");
    assert.ok(cxn.shape_index < target.shape_index, "the connector below its shape");
    const byStack = [target, cxn].flatMap((x) => O.deleteShapeOps(0, sid, O.shapeById(x.shape_id, x.shape_index)));
    const refused = await s.session.stage({ label: "Delete shapes", ops: byStack });
    assert.equal(refused.ok, false, "the top first: the connector still holds it");
    const n0 = slide().shapes.length;
    const staged = s.session.state.staged;
    const r = await s.session.stage({ label: "Delete shapes", ops: D.deleteShapesOps(0, sid, slide().shapes, [target, cxn]) });
    assert.equal(r.ok, true, r.message);
    assert.equal(s.session.state.staged, staged + 1, "one step");
    assert.equal(slide().shapes.length, n0 - 2);
    await s.session.undo();
    assert.equal(slide().shapes.length, n0, "one Undo");
  });
});

// ------------------------------------------------------------------------------------------------- the source

describe("3B: the editor's source and CSS", () => {
  const src = SRC("PresentationEditor.tsx");
  const css = SRC("slides-parity.css");
  const model = SRC("deckModel.ts");

  test("many picked: a set beside the first, each group edit one stage, keys and menus for it", () => {
    assert.match(src, /const \[others, setOthers\] = createSignal<ShapeRef\[\]>\(\[\]/);
    assert.match(src, /const setSel = \(p: ShapeRef \| null\) => \{\s*setOthers\(\[\]\);\s*setSelOne\(p\);\s*\};/, "picking one lets the others go");
    for (const label of ['"Move shapes"', '"Delete shapes"', '"Duplicate shapes"', '"Align shapes"', '"Distribute shapes"', '"Replace all"', '"New slide"']) assert.ok(src.includes(`stage(${label}`) || src.includes(`transformMany(${label}`), label);
    // Every group edit is one call to stage, never one per shape.
    assert.match(src, /void stage\("Move shapes", moves\)/);
    assert.match(src, /const ops = deleteShapesOps\(\s*s\.slide_index,\s*s\.slide_id,\s*s\.shapes,\s*gone\.map\(\(h\) => h\.shape\),\s*\);/, "connectors first, then the top of the stack down (Step 4 P2-3)");
    assert.match(src, /if \(e\.shiftKey\) \{\s*\/\/[^\n]*\n\s*shiftPress = true;/);
    assert.match(src, /if \(k === "a" && !e\.shiftKey && !inFilm\(e\.target\) && slide\(\)\) \{/);
    assert.match(src, /mi\("select-all", "Select all", "mod\+a"/);
    assert.match(src, /lines: snapLines\(s, size\(\), group \? new Set\(group\.map\(\(m\) => m\.key\)\) : h\.key\)/, "a group snaps by its box, none of it its own guide");
    assert.match(src, /<MenuSubTrigger[^>]*>\s*Distribute\s*<Ic i="i-chev" class="ic s dlv-sp-go" \/>\s*<\/MenuSubTrigger>/);
    assert.match(src, /<MenuSubTrigger[^>]*>\s*Align\s*<Ic i="i-chev" class="ic s dlv-sp-go" \/>\s*<\/MenuSubTrigger>/);
    assert.match(src, /<Show when=\{multi\(\)\}>\s*\{alignSub\(\)\}\s*\{distributeSub\(\)\}\s*<\/Show>/, "the canvas menu on many");
    assert.match(src, /<div class="dlv-sp-group" role="presentation"/);
    assert.match(src, /<div class="dlv-sp-marquee" role="presentation"/);
    assert.match(src, /if \(e\.button !== 0 \|\| e\.pointerType !== "mouse" \|\| props\.compact \|\| mode\(\) !== "select"\) return;/, "the marquee is a mouse's (a finger or a pen pans)");
    // Step 4 M5: Escape drops a marquee being drawn, and its release's click is no deselect.
    assert.match(src, /if \(e\.key === "Escape" && marquee\) \{[\s\S]{0,200}endMarquee\(\);\s*pickGuardUntil = Number\.POSITIVE_INFINITY;/);
    assert.match(src, /const canCopy = \(\) => !!selHit\(\) && !multi\(\) && canClip\(selShape\(\)\);/);
  });

  test("Find and replace: the deck's own keys, its bar, one stage for Replace all", () => {
    assert.match(src, /import \{ isFindKey \} from "\.\.\/findInFile";/);
    assert.match(src, /const isReplaceKey = \(e: KeyboardEvent\) =>/);
    // Step 4 M2: from any field of the deck too (a shape's words, the notes), never the surface's find or History.
    // #38817: onKey's input-method guard (Safari's 229 too) returns before it, so the branch no longer asks isComposing.
    assert.match(src, /if \(e\.isComposing \|\| e\.keyCode === 229\) return;[\s\S]{0,600}?if \(!props\.compact && \(isFindKey\(e\) \|\| isReplaceKey\(e\)\)\) \{\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);/);
    // Step 4 M3: the disclosure is named apart from the Replace action.
    assert.match(src, /<IconTool icon="i-chev" label="Show replace" class="dlv-sp-find-more" expanded=\{replaceOpen\(\)\}/);
    // #37624 Minor 2: a Mac's bare Ctrl+H stays the text field's delete-backward (the menu says Cmd+Shift+H there).
    assert.match(src, /\(!MAC && e\.ctrlKey && !e\.metaKey && !e\.shiftKey\)/);
    // #37624 Minor 1: Escape mid-marquee arms a one-shot release on the window, so the guard always runs out.
    assert.match(src, /pickGuardUntil = Number\.POSITIVE_INFINITY;[\s\S]{0,260}window\.addEventListener\(\s*"pointerup",[\s\S]{0,200}\{ once: true, capture: true \}/);
    // Step 4 P2-2: Replace goes on past the words it wrote.
    assert.match(src, /showMatch\(fresh, matchAfter\(fresh, m, /);
    assert.match(src, /mi\("find:replace", "Find and replace", REPLACE_KEYS/);
    assert.match(src, /const REPLACE_KEYS = MAC \? "mod\+shift\+h" : "mod\+h";/);
    assert.match(src, /<div class="dlv-sp-find" role="search" aria-label="Find and replace"/);
    assert.match(src, /\{findCounter\(findIndex\(\), matches\(\)\.length, findQuery\(\)\)\}/);
    for (const l of ['"Previous match"', '"Next match"', '"Match case"', '"Close find"', '"Replace with"']) assert.ok(src.includes(l), l);
    assert.match(src, /void stage\("Replace all", ops\)/);
    // IME: Enter and Escape in either field wait for the composition.
    const bar = src.slice(src.indexOf("const findBar = () =>"), src.indexOf("return (\n    <div class=\"dlv-deck"));
    assert.equal(bar.split("if (e.isComposing || e.keyCode === 229) return;").length - 1, 2);
    assert.match(model, /\.sort\(\(a, b\) => a\.slideIndex - b\.slideIndex \|\| a\.shape\.shape_index - b\.shape\.shape_index \|\| a\.paragraphIndex - b\.paragraphIndex \|\| b\.start - a\.start\)/);
  });

  test("New slide: Slide › New slide and the strip's foot (kept out of the drop slots), the layouts one menu", () => {
    assert.match(src, /<MenuSubTrigger class="mi dlv-sp-mi" disabled=\{!canNewSlide\(\)\} aria-describedby=\{newOff\(\) \? offId : undefined\}>\s*<span class="dlv-sp-mi-w">New slide<\/span>\s*<Show when=\{newOff\(\)\}>\s*\{\(why\) => \(\s*<span class="dlv-sp-off" id=\{offId\}>\s*\{why\(\)\}\s*<\/span>\s*\)\}\s*<\/Show>\s*<Ic i="i-chev" class="ic s dlv-sp-go" \/>\s*<\/MenuSubTrigger>\s*<MenuSubContent[^>]*aria-label="New slide">\s*\{layoutItems\(\)\}/);
    // Its own id where each menu draws it (the menu bar's, the folded Menus'): never one id twice.
    assert.match(src, /const offId = `\$\{drillMark\}-new-off-\$\{\+\+offSeq\}`;/);
    assert.match(src, /<li class="dlv-sp-new-li">/);
    assert.match(src, /aria-label="New slide" title="New slide" disabled=\{!canNewSlide\(\)\} onClick=\{\(\) => newSlide\(\)\}/);
    // The strip's control is never drawn where it can never work.
    assert.match(src, /<Show when=\{editable\(\) && !newOff\(\)\}>\s*<li class="dlv-sp-new-li">/);
    assert.match(src, /aria-label="Slide layouts"/);
    assert.match(src, /:scope > li:not\(\.dlv-sp-new-li\)/, "the New slide row is no drop slot");
    assert.match(src, /void stage\("New slide", layoutSlideOps\(position, layout, size\(\)/);
  });

  test("Follow-up: New slide is off only for a read-only file, a deck the engine adds no slide to, or an edit in flight; the reason said on every pointer", () => {
    assert.match(src, /const newOff = \(\) => newSlideOff\(props\.api\.mayEdit\(\), props\.api\.view\(\)\.inspection\.capabilities\?\.operations\);/);
    assert.match(src, /const canNewSlide = \(\) => editable\(\) && idle\(\) && newOff\(\) === null;/);
    assert.doesNotMatch(src, /Locked elements|layoutSource|newSource|newSlideTip/, "a slide's contents never turn it off");
    assert.doesNotMatch(model, /pptx_duplicate_slide"[^\n]*position \}/, "no copy of a slide");
    assert.match(model, /const ops: OfficePatch\[\] = \[\{ op: "pptx_add_slide", position \}\];/);
    assert.doesNotMatch(src + css, /dlv-sp-new-off|Read only|Unsupported deck/, "no token on the strip; never the engine's words");
    assert.match(css, /\.dlv-sp-off\{flex:none;margin-inline-start:auto;color:var\(--u-text-2\);font:var\(--u-t-small\);white-space:nowrap\}/);
    // In a menu the item's words fade, never the reason (a finger has no title to read it from).
    assert.match(css, /\.dlv-sp-mi:is\(\[aria-disabled=true\],\[data-disabled\]\):has\(>\.dlv-sp-off\)\{opacity:1\}/);
    assert.match(css, /\.dlv-sp-mi:is\(\[aria-disabled=true\],\[data-disabled\]\):has\(>\.dlv-sp-off\)>:is\(\.dlv-sp-mi-w,\.dlv-sp-go\)\{opacity:\.45\}/);
    // The slide in view kept in the strip's view, clear of New slide pinned at its end.
    assert.match(css, /\.dlv-od-film\{scroll-padding-block-end:calc\(var\(--u-tap\) \+ 16px\)\}/);
    assert.match(css, /@container deck \(max-width:600px\)\{[\s\S]*?\.dlv-od-film>li\.dlv-sp-new-li\{align-self:stretch;height:auto;margin-block:-6px;border-inline-start:1px solid var\(--u-rule\);background:var\(--u-panel\)\}\s*\.dlv-od-film\{scroll-padding-block-end:0;scroll-padding-inline-end:calc\(var\(--u-tap\) \* 2 \+ 24px\)\}/);
    assert.match(src, /if \(!inView\) tile\.scrollIntoView\(\{ block: "nearest", inline: "nearest" \}\);/);
    // Its effect reads the strip's direction as it is made: below where that signal and the strip are declared (above
    // them it threw at every mount, a reference before initialization).
    const scrollFx = src.indexOf("() => ({ i: active(), n: slides().length, x: across() })");
    assert.ok(scrollFx > src.indexOf("const [across, setAcross]") && scrollFx > src.indexOf("let filmEl: HTMLOListElement | undefined;"), "declared before it is read");
    // Find: the engine's own field spans, never the placeholder's name.
    assert.match(model, /const fields = \(sh\.field_spans \?\? \[\]\)\.filter\(\(f\) => f\.paragraph_index === paragraphIndex\);/);
    assert.doesNotMatch(model, /isFieldPlaceholder|FIELD_PLACEHOLDERS/);
  });

  test("Follow-up: a phone on its side keeps the strip a column (deck.css); a swatch's highlight is a plate of the ink; the toolbar's top padding said once", () => {
    const deck = SRC("css/deck.css");
    assert.doesNotMatch(deck, /^\.dlv\[data-placement=mobile\] \.dlv-od-(body|film)[^{]*\{[^}]*(grid-template-rows|display:flex)/m, "the phone placement alone never lays the strip across the top");
    assert.match(deck, /@container deck \(max-width:600px\)\{\s*\.dlv-od-body\{grid-template-columns:minmax\(0,1fr\);grid-template-rows:auto minmax\(0,1fr\)\}\s*\.dlv-od-film\{display:flex;/, "a narrow deck: across the top");
    // Never a card's crop or a deck with its strip hidden: they keep their one column.
    assert.match(deck, /@container deck \(width > 600px\)\{\s*\.dlv\[data-placement=mobile\] \.dlv-office-deck:not\(\[data-compact=true\]\) \.dlv-od-body:not\(\[data-film=off\]\)\{grid-template-columns:128px minmax\(0,1fr\)\}\s*(\/\*[^*]*\*\/\s*)?\.dlv\[data-placement=mobile\] \.dlv-office-deck:not\(\[data-compact=true\]\) \.dlv-od-body:not\(\[data-film=off\]\)>\.dlv-od-film\{display:grid\}\s*\}/);
    assert.doesNotMatch(css, /\.dlv\[data-placement=mobile\] \.dlv-od-film>li\.dlv-sp-new-li/);
    assert.match(css, /\.dlv-sp-swatch:is\(\[data-highlighted\],:focus-visible\)\{background:color-mix\(in srgb,var\(--u-text\) 14%,transparent\)\}/);
    assert.equal(css.split(".dlv-office-deck .dlv-sp-menubar+.dlv-sp-toolbar{").length - 1, 1, "the toolbar under the bar: one rule");
  });

  test("Iter 3 polish residuals: the shape menu's controller with the canvas's state, pickForMenu's own JSDoc, a handle's press closes the menu", () => {
    const ctl = src.indexOf("const shapeMenu = createMenuController<string>();");
    assert.ok(ctl > 0 && ctl < src.indexOf("const onShapeDown"), "declared before its first use");
    assert.ok(ctl > src.indexOf("let gesture: Gesture | null = null;"), "with the canvas's state");
    assert.match(src, /\*\/\n  const pickForMenu = \(key: string\) => \{/, "pickForMenu's JSDoc right above it");
    assert.doesNotMatch(src, /\*\/\n\s*\/\*\* The canvas's shape menu/, "no JSDoc left orphaned above another");
    assert.match(src, /if \(e\.button === 0 && shapeMenu\.isOpen\(\)\) \{\s*e\.preventDefault\(\);\s*shapeMenu\.close\(\);\s*return;\s*\}/);
    assert.doesNotMatch(src, /A hold on the menu already open never gets here/);
  });

  test("craft and hygiene: a soft panel, pills in it, 44px on a finger, hover behind (hover:hover), focus rings on :focus-visible", () => {
    assert.doesNotMatch(src, /(draggable|spellcheck)=\{(true|false)\}/);
    const mine = css.slice(css.indexOf("/* ------------------------------------------------------------------------------------------- Iter 3B */"));
    assert.ok(mine.length > 100);
    for (const line of mine.split("\n")) if (line.includes(":hover")) assert.match(line, /@media \(hover:hover\)/, line);
    for (const m of mine.matchAll(/([^{}]*):focus(?!-visible)[^{]*\{/g)) assert.fail(`a focus ring off :focus-visible: ${m[0]}`);
    assert.match(mine, /\.dlv-sp-find\{[^}]*border-radius:var\(--u-r-window\)/);
    assert.match(mine, /\.dlv-sp-find \.dlv-sp-find-input\{[^}]*border-radius:var\(--u-r-pill\);background:var\(--dlv-well\)/);
    assert.match(mine, /@media \(pointer:coarse\)\{[\s\S]*\.dlv-sp-find \.dlv-sp-find-input\{min-height:44px\}/);
    assert.match(mine, /\.dlv-od-hit\.is-picked\.is-movable\{touch-action:none\}/);
    // Step 4 M1: a picked shape keeps its keyboard focus ring.
    assert.match(mine, /\.dlv-od-hit\.is-picked:not\(:focus-visible\)\{outline:0\}/);
    assert.doesNotMatch(mine, /\.dlv-od-hit\.is-picked\{outline:0\}/);
    assert.match(mine, /@media \(prefers-reduced-motion:reduce\)\{\.dlv-tool\.dlv-sp-find-more>\.ic\{transition:none\}\}/);
    // Owner sign-off round 1: Office's notices flush and square above the editor (office.css, never an inset card).
    const office = SRC("css/office.css");
    assert.match(office, /\.dlv-office>\.dlv-notice\{[^}]*margin:0;[^}]*border-radius:0;border-bottom:1px solid var\(--u-rule\)\}/);
    // Phone: the find bar is a row above the slide, never floating over it.
    assert.match(mine, /@container deck \(max-width:600px\)\{\s*\.dlv-sp-find\{position:static;/);
    // #37930 P2-1: never by the phone placement alone (a large phone on its side lays out as a row: the bar would be a column).
    assert.doesNotMatch(mine, /\.dlv\[data-placement=mobile\][^{]*\.dlv-sp-find\{[^}]*position:static/);
  });
});

// ------------------------------------------------------------------------------------------------- in the app

const HUB_BIN = resolve(here, "../../../target/release/pill-hub");
const browserSkip = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB_BIN) ? "no release pill-hub" : !existsSync(WASM) ? "no prebuilt pill-office-wasm" : false;
const SHOTS = process.env.SLIDES_SHOTS ? resolve(process.env.SLIDES_SHOTS) : null;

describe("3B: in the app", { skip: browserSkip }, () => {
  test("Shift+click, a group drag, Cmd/Ctrl+A, Align, Distribute, Delete of many, Find and replace, New slide", { timeout: 900_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, registerKept, rows } = await import("./deliverables-seed.mjs");
    const { glue } = await engine();
    const bytes = launchDeck(glue);
    const app = await openApp({ width: 1440, height: 900, signal: t.signal });
    try {
      const project = rows(app.hub, "project")[0]?.id ?? null;
      const title = `Slides 3B ${Date.now().toString(36)}`;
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
      const SHIFT = 8;
      const CTRL = 2;
      const ALT = 1;
      const mouse = (type, x, y, extra = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, ...extra });
      const click = async (x, y, modifiers = 0) => {
        await mouse("mousePressed", x, y, { modifiers });
        await mouse("mouseReleased", x, y, { modifiers });
      };
      const key = (k, code, vk, modifiers = 0) =>
        app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: vk, modifiers }).then(() => app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk, modifiers }));
      const center = (sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ inline: "nearest", block: "nearest" }); const r = e.getBoundingClientRect(); return r.width > 0 ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
      const hitAt = (k) => center(`${MAIN} .dlv-od-hit[data-shape="${k}"]`);
      const menuOpen = `[...document.querySelectorAll('[role=menu]')].some((m) => m.getClientRects().length > 0)`;
      const openMenu = async (sel) => {
        const c = await center(sel);
        assert.ok(c, `${sel} is on screen`);
        await click(c.x, c.y);
        await until(menuOpen);
      };
      const visibleItems = () => app.run(`[...document.querySelectorAll('[role=menu] [role^=menuitem]')].filter((x) => x.getClientRects().length > 0).map((x) => ({ w: (x.querySelector(".dlv-sp-mi-w") ?? x).textContent.trim(), off: x.getAttribute("aria-disabled") === "true" || x.hasAttribute("data-disabled") }))`);
      const chooseItem = (startsWith) =>
        app.run(`(() => { const i = [...document.querySelectorAll('[role=menu] [role^=menuitem]')].filter((x) => x.getClientRects().length > 0).reverse().find((x) => (x.querySelector(".dlv-sp-mi-w") ?? x).textContent.trim() === ${J(startsWith)} || x.textContent.trim().startsWith(${J(startsWith)})); if (!i) return false; i.click(); return true; })()`);
      /** A submenu by its trigger's words: pointed at (as a mouse opens it), else pressed. */
      const openSub = async (word, item) => {
        const at = await app.run(`(() => { const t = [...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((x) => x.getClientRects().length > 0 && (x.querySelector(".dlv-sp-mi-w") ?? x).textContent.trim() === ${J(word)}); if (!t) return null; const r = t.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        assert.ok(at, `${word} in the menu`);
        const shown = `[...document.querySelectorAll('[role=menu] [role^=menuitem]')].some((x) => x.getClientRects().length > 0 && x.textContent.trim() === ${J(item)})`;
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
        if (!(await until(shown, 1_500).then(() => true, () => false))) {
          await chooseItem(word);
          await until(shown);
        }
      };
      const closeMenus = async () => {
        await key("Escape", "Escape", 27);
        await until(`!${menuOpen}`).catch(() => undefined);
      };
      const focusDeck = () => app.run(`(document.querySelector(${Q(".dlv-office-deck")}).focus(), true)`);
      const undo = async () => {
        await focusDeck();
        await key("z", "KeyZ", 90, CTRL);
      };
      const hits = () => app.run(`document.querySelectorAll(${Q(".dlv-od-hit")}).length`);
      const pickedKeys = () => app.run(`[...document.querySelectorAll(${Q(".dlv-od-hit.is-picked")})].map((e) => e.dataset.shape)`);
      const boxes = () => app.run(`Object.fromEntries([...document.querySelectorAll(${Q(".dlv-od-hit")})].map((e) => [e.dataset.shape, { left: parseFloat(e.style.left), top: parseFloat(e.style.top), width: parseFloat(e.style.width), height: parseFloat(e.style.height) }]))`);
      const slideCount = () => app.run(`document.querySelectorAll(${Q(".dlv-od-film > li:not(.dlv-sp-new-li)")}).length`);
      const filmTitles = () => app.run(`[...document.querySelectorAll(${Q(".dlv-od-film .dlv-film")})].map((b) => b.getAttribute("aria-label"))`);
      const deselect = async () => {
        await focusDeck();
        await key("Escape", "Escape", 27);
        await until(`!document.querySelector(${Q(".dlv-od-hit.is-picked")})`);
      };

      await open();
      const n0 = await hits();
      const keys = await app.run(`[...document.querySelectorAll(${Q(".dlv-od-hit.is-movable, .dlv-od-hit.is-text")})].map((e) => e.dataset.shape)`);
      assert.ok(keys.length >= 3, `three shapes on the first slide (${J(keys)})`);
      const [ka, kb, kc] = keys;

      // Shift+click: a second shape picked with the first; both framed, a frame round them, the inspector counts them.
      let c = await hitAt(ka);
      await click(c.x, c.y);
      await until(`document.querySelector(${Q(".dlv-od-hit.is-selected")})?.dataset.shape === ${J(ka)}`);
      c = await hitAt(kb);
      await click(c.x, c.y, SHIFT);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit.is-picked")}).length === 2`);
      assert.deepEqual((await pickedKeys()).sort(), [ka, kb].sort());
      assert.equal(await app.run(`document.querySelectorAll(${Q(".dlv-od-sel.is-member")}).length`), 2, "each one's frame");
      assert.equal(await app.run(`!!document.querySelector(${Q(".dlv-sp-group")})`), true, "a frame round them");
      assert.equal(await app.run(`document.querySelectorAll(${Q(".dlv-od-handle")}).length`), 0, "no handles on many");
      await until(`document.querySelector(${Q(".dlv-od-panel-h")})?.textContent.trim() === "2 shapes"`);
      // Shift+click again: let go of one.
      await click(c.x, c.y, SHIFT);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit.is-picked")}).length === 1`);
      await click(c.x, c.y, SHIFT);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit.is-picked")}).length === 2`);

      // A group drag (Alt: no snapping): both move by the same step, one Undo puts both back.
      const b0 = await boxes();
      const from = await hitAt(kb);
      await mouse("mousePressed", from.x, from.y);
      for (let i = 1; i <= 8; i++) await mouse("mouseMoved", from.x + i * 8, from.y + i * 4, { modifiers: ALT });
      await until(`!!document.querySelector(${Q(".dlv-sp-group")}) && document.querySelectorAll(${Q(".dlv-od-sel.is-member.is-dragging")}).length === 2`);
      await mouse("mouseReleased", from.x + 64, from.y + 32, { modifiers: ALT });
      await until(`(() => { const e = document.querySelector(${Q(`.dlv-od-hit[data-shape="${ka}"]`)}); return !!e && Math.abs(parseFloat(e.style.left) - ${b0[ka].left}) > 0.5; })()`, 15_000);
      await sleep(400);
      const b1 = await boxes();
      const d = (k, f) => b1[k][f] - b0[k][f];
      console.log(`# group drag: ${ka} moved ${d(ka, "left").toFixed(3)}%,${d(ka, "top").toFixed(3)}% · ${kb} ${d(kb, "left").toFixed(3)}%,${d(kb, "top").toFixed(3)}% · ${kc} ${d(kc, "left").toFixed(3)}%`);
      assert.ok(Math.abs(d(ka, "left") - d(kb, "left")) < 0.05 && Math.abs(d(ka, "top") - d(kb, "top")) < 0.05, "the same step for both");
      assert.ok(Math.abs(d(kc, "left")) < 0.01, "the third untouched");
      assert.equal((await pickedKeys()).length, 2, "still both picked");
      await undo();
      await until(`(() => { const e = document.querySelector(${Q(`.dlv-od-hit[data-shape="${kb}"]`)}); return !!e && Math.abs(parseFloat(e.style.left) - ${b0[kb].left}) < 0.01; })()`, 15_000);
      const b2 = await boxes();
      assert.ok(Math.abs(b2[ka].left - b0[ka].left) < 0.01, "one Undo: the first back too");

      // Cmd/Ctrl+A: every shape; Escape: none.
      await focusDeck();
      await key("a", "KeyA", 65, CTRL);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit.is-picked")}).length === ${n0}`);
      await until(`document.querySelector(${Q(".dlv-od-panel-h")})?.textContent.trim() === ${J(`${n0} shapes`)}`);

      // The canvas menu on many: Align and Distribute; Order is one shape's.
      const opened = await hitAt(ka);
      await mouse("mousePressed", opened.x, opened.y, { button: "right", buttons: 2 });
      await mouse("mouseReleased", opened.x, opened.y, { button: "right", buttons: 0 });
      await until(menuOpen);
      const ctx = await visibleItems();
      console.log(`# canvas menu on ${n0} shapes: ${J(ctx)}`);
      assert.deepEqual(
        ctx.map((x) => x.w),
        ["Order", "Align", "Distribute", "Duplicate", "Delete"],
      );
      assert.deepEqual(
        ctx.map((x) => x.off),
        [true, false, n0 < 3, false, false],
      );
      assert.equal((await pickedKeys()).length, n0, "the menu kept them all picked");
      await closeMenus();

      // Arrange › Align › Left (the menu bar on the desktop): every left edge on the box's; one Undo.
      const wide = await app.run(`getComputedStyle(document.querySelector(${Q(".dlv-sp-menubar")})).display !== "none"`);
      if (wide) {
        await app.run(`(() => { const b = [...document.querySelectorAll(${Q(".dlv-sp-menubar .dlv-sp-menu-t")})].find((x) => x.textContent.trim() === "Arrange"); b.setAttribute("data-t", "Arrange"); return true; })()`);
        await openMenu(`${MAIN} .dlv-sp-menu-t[data-t="Arrange"]`);
        assert.ok((await visibleItems()).some((x) => x.w === "Align" && !x.off), "Align for many");
        assert.ok(!(await visibleItems()).some((x) => x.w === "Align on slide"), "never Align on slide for many");
        await openSub("Align", "Left");
        assert.ok(await chooseItem("Left"));
        await until(`(() => { const l = [...document.querySelectorAll(${Q(".dlv-od-hit.is-picked")})].map((e) => parseFloat(e.style.left)); return l.length > 1 && Math.max(...l) - Math.min(...l) < 0.01; })()`, 15_000);
        await undo();
        await until(`(() => { const b = ${J(b0)}; return [...document.querySelectorAll(${Q(".dlv-od-hit")})].every((e) => Math.abs(parseFloat(e.style.left) - (b[e.dataset.shape]?.left ?? -1)) < 0.01); })()`, 15_000);
      }

      // Three rectangles at uneven gaps (inserted from the toolbar, each dragged on its own, Alt: no snapping).
      await deselect();
      const tool = (label) => `${MAIN} .dlv-sp-toolbar [aria-label=${J(label)}]`;
      const rects = [];
      for (const dx of [-150, 30, 170]) {
        const was = Object.keys(await boxes());
        await openMenu(tool("Shape"));
        assert.ok(await chooseItem("Rectangle"));
        await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${was.length + 1}`, 15_000);
        const k = Object.keys(await boxes()).find((x) => !was.includes(x));
        rects.push(k);
        const at = await hitAt(k);
        const left0 = (await boxes())[k].left;
        await mouse("mousePressed", at.x, at.y);
        for (let i = 1; i <= 10; i++) await mouse("mouseMoved", at.x + (dx * i) / 10, at.y, { modifiers: ALT });
        await mouse("mouseReleased", at.x + dx, at.y, { modifiers: ALT });
        await until(`(() => { const e = document.querySelector(${Q(`.dlv-od-hit[data-shape="${k}"]`)}); return !!e && Math.abs(parseFloat(e.style.left) - ${left0}) > 1; })()`, 15_000);
        await sleep(300);
      }
      // Picked together (a click, then Shift+clicks), Distribute › Horizontally from their own menu: the gaps even, the
      // outer two where they were; one Undo.
      c = await hitAt(rects[0]);
      await click(c.x, c.y);
      for (const k of rects.slice(1)) {
        c = await hitAt(k);
        await click(c.x, c.y, SHIFT);
      }
      await until(`document.querySelectorAll(${Q(".dlv-od-hit.is-picked")}).length === 3`);
      const r0 = await boxes();
      c = await hitAt(rects[1]);
      await mouse("mousePressed", c.x, c.y, { button: "right", buttons: 2 });
      await mouse("mouseReleased", c.x, c.y, { button: "right", buttons: 0 });
      await until(menuOpen);
      await openSub("Distribute", "Horizontally");
      assert.equal((await visibleItems()).find((x) => x.w === "Horizontally")?.off, false, "uneven: Distribute has work");
      assert.ok(await chooseItem("Horizontally"));
      await until(`(() => { const e = document.querySelector(${Q(`.dlv-od-hit[data-shape="${rects[1]}"]`)}); return !!e && Math.abs(parseFloat(e.style.left) - ${r0[rects[1]].left}) > 0.05; })()`, 15_000);
      await sleep(300);
      const r1 = await boxes();
      const got = rects.map((k) => r1[k]).sort((p, q) => p.left - q.left);
      const gaps = got.slice(1).map((x, i) => x.left - (got[i].left + got[i].width));
      console.log(`# distributed gaps (%): ${gaps.map((g) => g.toFixed(3)).join(", ")}`);
      assert.ok(Math.abs(gaps[0] - gaps[1]) < 0.05, "even gaps");
      assert.ok(Math.abs(r1[rects[0]].left - r0[rects[0]].left) < 0.01 && Math.abs(r1[rects[2]].left - r0[rects[2]].left) < 0.01, "the outer two stay");
      await undo();
      await until(`(() => { const e = document.querySelector(${Q(`.dlv-od-hit[data-shape="${rects[1]}"]`)}); return !!e && Math.abs(parseFloat(e.style.left) - ${r0[rects[1]].left}) < 0.01; })()`, 15_000);

      // Delete of many: the three gone in one step; one Undo brings all three back; then gone again.
      await until(`document.querySelectorAll(${Q(".dlv-od-hit.is-picked")}).length === 3`);
      await app.run(`(document.querySelector(${Q(".dlv-od-hit.is-picked")}).focus(), true)`);
      await key("Delete", "Delete", 46);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${n0}`, 15_000);
      await undo();
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${n0 + 3}`, 15_000);
      c = await hitAt(rects[0]);
      await click(c.x, c.y);
      for (const k of rects.slice(1)) {
        c = await hitAt(k);
        await click(c.x, c.y, SHIFT);
      }
      await until(`document.querySelectorAll(${Q(".dlv-od-hit.is-picked")}).length === 3`);
      await app.run(`(document.querySelector(${Q(".dlv-od-hit.is-picked")}).focus(), true)`);
      await key("Backspace", "Backspace", 8);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === ${n0}`, 15_000);

      // Find and replace: Cmd/Ctrl+F opens the deck's own bar; a search counts every slide's matches; Enter steps.
      await deselect();
      await key("f", "KeyF", 70, CTRL);
      await until(`document.activeElement?.matches?.(".dlv-sp-find-input[aria-label=Find]")`);
      await app.send("Input.insertText", { text: "o" });
      await until(`/^1 \\/ \\d+$/.test(document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() ?? "")`);
      const total = Number((await app.run(`document.querySelector(${Q(".dlv-sp-find-n")}).textContent.trim()`)).split("/")[1]);
      assert.ok(total >= 10, `matches across the deck (${total})`);
      await key("Enter", "Enter", 13);
      await until(`document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() === ${J(`2 / ${total}`)}`);
      await key("Enter", "Enter", 13, SHIFT);
      await until(`document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() === ${J(`1 / ${total}`)}`);
      assert.ok(await app.run(`!!document.querySelector(${Q(".dlv-od-hit.is-selected")})`), "the match's shape framed");
      // The surface's own Find in file stayed shut: the deck took the key.
      assert.equal(await app.run(`!!document.querySelector(${Q(".dlv-find")})`), false, "no second find");
      // Replace all, one step: every "o" made "00" (several in one paragraph); one Undo puts every word back.
      const titles0 = await filmTitles();
      await key("h", "KeyH", 72, CTRL);
      await until(`!!document.querySelector(${Q(".dlv-sp-find-input[aria-label='Replace with']")})`);
      await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label='Replace with']")}).focus(), true)`);
      await app.send("Input.insertText", { text: "00" });
      assert.ok(await app.run(`(() => { const b = [...document.querySelectorAll(${Q(".dlv-sp-find-btn")})].find((x) => x.textContent.trim() === "Replace all"); if (!b || b.disabled) return false; b.click(); return true; })()`), "Replace all");
      await until(`document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() === "0 / 0"`, 20_000);
      await until(`[...document.querySelectorAll(${Q(".dlv-od-film .dlv-film")})].some((b) => (b.getAttribute("aria-label") ?? "").includes("t00 launch"))`, 20_000);
      console.log(`# Replace all: ${total} matches → 0; ${J((await filmTitles())[2])}`);
      await undo();
      await until(`[...document.querySelectorAll(${Q(".dlv-od-film .dlv-film")})].some((b) => (b.getAttribute("aria-label") ?? "").includes("to launch"))`, 20_000);
      assert.deepEqual(await filmTitles(), titles0, "one Undo: every slide's words back");
      await until(`(document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() ?? "").endsWith(" / ${total}")`, 15_000);
      // Step 4 P2-2: Replace goes on past the words it wrote. "launch" → "launch plan" on slide 1 steps to slide 3's (never
      // the new words in place); there, past the last, round to the first. Two steps, two Undos.
      const setField = async (label, words) => {
        await app.run(`(document.querySelector(${Q(`.dlv-sp-find-input[aria-label='${label}']`)}).focus(), true)`);
        await key("a", "KeyA", 65, CTRL);
        await app.send("Input.insertText", { text: words });
      };
      const counter = () => app.run(`document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() ?? ""`);
      const current = () => app.run(`document.querySelector(${Q(".dlv-film[aria-current=true] .dlv-film-n")})?.textContent.trim() ?? ""`);
      const pressReplace = () => app.run(`(() => { const b = [...document.querySelectorAll(${Q(".dlv-sp-find-btn")})].find((x) => x.textContent.trim() === "Replace"); if (!b || b.disabled) return false; b.click(); return true; })()`);
      await setField("Find", "launch");
      await until(`document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() === "1 / 2"`);
      await until(`document.querySelector(${Q(".dlv-film[aria-current=true] .dlv-film-n")})?.textContent.trim() === "1"`);
      await setField("Replace with", "launch plan");
      assert.ok(await pressReplace(), "Replace");
      await until(`[...document.querySelectorAll(${Q(".dlv-od-film .dlv-film")})].some((b) => (b.getAttribute("aria-label") ?? "").includes("launch plan review"))`, 20_000);
      await until(`document.querySelector(${Q(".dlv-film[aria-current=true] .dlv-film-n")})?.textContent.trim() === "3"`, 15_000);
      const afterFirst = { counter: await counter(), slide: await current() };
      assert.ok(await pressReplace(), "Replace again");
      await until(`[...document.querySelectorAll(${Q(".dlv-od-film .dlv-film")})].some((b) => (b.getAttribute("aria-label") ?? "").includes("to launch plan"))`, 20_000);
      await until(`document.querySelector(${Q(".dlv-film[aria-current=true] .dlv-film-n")})?.textContent.trim() === "1"`, 15_000);
      const afterSecond = { counter: await counter(), slide: await current() };
      console.log(`# P2-2 Replace: after the first ${J(afterFirst)}, after the last ${J(afterSecond)}`);
      assert.deepEqual(afterFirst, { counter: "2 / 2", slide: "3" }, "on to the next match, not the words just written");
      assert.deepEqual(afterSecond, { counter: "1 / 2", slide: "1" }, "past the last: round to the first");
      assert.ok(!(await filmTitles()).some((t) => (t ?? "").includes("plan plan")), "never replaced twice in place");
      await undo();
      await undo();
      await until(`[...document.querySelectorAll(${Q(".dlv-od-film .dlv-film")})].every((b) => !(b.getAttribute("aria-label") ?? "").includes("launch plan"))`, 20_000);
      assert.deepEqual(await filmTitles(), titles0, "two Undos: as it was");
      // Escape in the bar closes it.
      await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label=Find]")}).focus(), true)`);
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-sp-find")})`);

      // New slide: + makes Title and body after the slide in view, shown with its title picked; the chevron's Two columns
      // makes three boxes; one Undo each.
      const s0 = await slideCount();
      c = await center(`${MAIN} .dlv-sp-new-add`);
      assert.ok(c, "New slide at the strip's foot");
      await click(c.x, c.y);
      await until(`document.querySelectorAll(${Q(".dlv-od-film > li:not(.dlv-sp-new-li)")}).length === ${s0 + 1}`, 15_000);
      await until(`document.querySelector(${Q(".dlv-film[aria-current=true] .dlv-film-n")})?.textContent.trim() === "2"`);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === 2 && !!document.querySelector(${Q(".dlv-od-hit.is-selected")})`, 15_000);
      await openMenu(`${MAIN} .dlv-sp-new-menu`);
      assert.deepEqual(
        (await visibleItems()).map((x) => x.w),
        ["Title and body", "Title slide", "Section header", "Two columns", "Blank"],
      );
      assert.ok(await chooseItem("Two columns"));
      await until(`document.querySelectorAll(${Q(".dlv-od-film > li:not(.dlv-sp-new-li)")}).length === ${s0 + 2}`, 15_000);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit")}).length === 3`, 15_000);
      await undo();
      await until(`document.querySelectorAll(${Q(".dlv-od-film > li:not(.dlv-sp-new-li)")}).length === ${s0 + 1}`, 15_000);
      await undo();
      await until(`document.querySelectorAll(${Q(".dlv-od-film > li:not(.dlv-sp-new-li)")}).length === ${s0}`, 15_000);
      assert.deepEqual(await filmTitles(), titles0, "the deck as it was");

      // A large phone on its side (932×430, a finger): Find is the surface's one bar (#58701), never over the slide, never a
      // side column that squeezes it (#37930 P2-1), never eating the short height.
      await app.send("Emulation.setDeviceMetricsOverride", { width: 932, height: 430, deviceScaleFactor: 2, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await sleep(800);
      await focusDeck();
      await key("f", "KeyF", 70, CTRL);
      await until(`!!document.querySelector(${Q(".dlv-sp-find")})`);
      await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label=Find]")}).focus(), true)`);
      await key("a", "KeyA", 65, CTRL);
      await app.send("Input.insertText", { text: "launch" });
      await until(`/^\\d+ \\/ \\d+$/.test(document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() ?? "")`);
      await sleep(500);
      const sideways = await app.run(`(() => { const f = document.querySelector(${Q(".dlv-sp-find")}); const st = document.querySelector(${Q(".dlv-od-stage")}).getBoundingClientRect(); const sl = document.querySelector(${Q(".dlv-od-slide")}).getBoundingClientRect(); return { placement: f.closest(".dlv")?.dataset.placement ?? null, inspector: document.querySelector(${Q(".dlv-od-main")})?.dataset.inspector ?? null, deck: Math.round(document.querySelector(${Q(".dlv-office-deck")}).getBoundingClientRect().width), inBar: !!f.closest(".dlv-bar"), over: Math.round(Math.max(0, f.getBoundingClientRect().bottom - st.top)), stage: Math.round(st.width), slide: Math.round(sl.width), overflowX: document.documentElement.scrollWidth > innerWidth + 1, film: getComputedStyle(document.querySelector(${Q(".dlv-od-film")})).display }; })()`);
      console.log(`# 932×430 sideways phone, Find open: ${J(sideways)}`);
      // Follow-up: the strip stays a column beside the slide (never a row over it), and the slide keeps its size.
      assert.equal(sideways.film, "grid", `a sideways phone's strip is a column (${J(sideways)})`);
      // Its size is held in slides-followup-shots.mjs with no edit held (an edit grows the surface's steer foot).
      console.log(`# 932×430 slide ${sideways.slide}px wide`);
      assert.equal(sideways.inBar, true, `a sideways phone's Find is the top bar (${J(sideways)})`);
      assert.equal(sideways.over, 0, `never over the slide's stage (${J(sideways)})`);
      assert.ok(sideways.stage >= 500, `the stage keeps its width (${J(sideways)})`);
      assert.equal(sideways.overflowX, false, "no page overflow");
      await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label=Find]")}).focus(), true)`);
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-sp-find")})`);
      // Review 1 M5: the same deck freshly kept (no edit held: the surface's steer foot at rest), Find closed: the slide
      // takes the short screen's height beside the column, at least 300px wide.
      const fresh = registerKept(app.hub, { project, thread, name: "Launch Review Deck (sideways).pptx", mime: "application/vnd.openxmlformats-officedocument.presentationml.presentation", bytes });
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(fresh)} } })`);
      await until(`!!document.querySelector(${Q(".dlv-office-deck .dlv-od-pick img")}) && document.querySelector(${Q(".dlv-office-deck")})?.closest("section")?.querySelector(".dlv-bar")?.textContent.includes("sideways")`, 30_000);
      await sleep(800);
      const rest = await app.run(`(() => { const sl = document.querySelector(${Q(".dlv-od-slide")}).getBoundingClientRect(); return { slide: Math.round(sl.width), film: getComputedStyle(document.querySelector(${Q(".dlv-od-film")})).display, find: !!document.querySelector(${Q(".dlv-sp-find")}), overflowX: document.documentElement.scrollWidth > innerWidth + 1 }; })()`);
      console.log(`# 932×430 at rest: ${J(rest)}`);
      assert.equal(rest.film, "grid", `at rest, a column (${J(rest)})`);
      assert.equal(rest.find, false);
      assert.ok(rest.slide >= 300, `at rest, the slide at least 300px wide (${J(rest)})`);
      assert.equal(rest.overflowX, false);
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      await app.send("Emulation.clearDeviceMetricsOverride");
      await sleep(500);

      if (SHOTS) await shots(app, { open, until, key, Q, MAIN, openMenu, closeMenus, center, CTRL, focusDeck, deselect });
    } finally {
      await app.close();
    }
  });
});

/**
 * The 4-layer gate's pictures: Desktop, iPad Landscape and Portrait, Phone; Dark and Light. On each: many shapes picked
 * (Cmd/Ctrl+A: their frames and the frame round them), the Find and replace bar open with a search and its Replace row,
 * and New slide's layouts menu. Each picture's facts: no page overflow, and on a finger every control of the find bar and
 * of New slide at least 44px.
 */
async function shots(app, { open, until, key, Q, MAIN, openMenu, closeMenus, center, CTRL, focusDeck, deselect }) {
  mkdirSync(SHOTS, { recursive: true });
  const DEVICES = [
    { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
    { name: "ipad-landscape", width: 1180, height: 820, touch: true, mobile: false },
    { name: "ipad-portrait", width: 834, height: 1194, touch: true, mobile: false },
    { name: "phone", width: 390, height: 844, touch: true, mobile: true },
  ];
  const manifest = [];
  const small = (scope) =>
    app.run(`[...document.querySelectorAll(${Q(scope)})].filter((e) => e.getClientRects().length > 0).filter((e) => { const r = e.getBoundingClientRect(); return r.height < 43.5 || (e.tagName === "BUTTON" && r.width < 43.5); }).map((e) => (e.getAttribute("aria-label") ?? e.textContent.trim()) + " " + Math.round(e.getBoundingClientRect().width) + "×" + Math.round(e.getBoundingClientRect().height))`);
  const snap = async (name, device, scope) => {
    await sleep(400);
    const { data } = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
    const facts = await app.run(`({ overflowX: document.documentElement.scrollWidth > innerWidth + 1, picked: document.querySelectorAll(${Q(".dlv-od-hit.is-picked")}).length, find: !!document.querySelector(${Q(".dlv-sp-find")}), deck: Math.round(document.querySelector(${Q(".dlv-office-deck")}).getBoundingClientRect().width) })`).catch(() => null);
    const under44 = device.touch && scope ? await small(scope) : [];
    // Owner sign-off round 1: Office's notice (edits restored) runs edge to edge with the editor under it, square.
    const notice = await app.run(`(() => { const n = document.querySelector(${Q(".dlv-office > .dlv-notice")}); if (!n || !n.getClientRects().length) return null; const r = n.getBoundingClientRect(); const d = document.querySelector(${Q(".dlv-office-deck")}).getBoundingClientRect(); const b = n.querySelector("button"); const br = b ? b.getBoundingClientRect() : null; return { left: Math.round(r.left - d.left), right: Math.round(r.right - d.right), radius: getComputedStyle(n).borderRadius, dismiss: br ? Math.round(Math.min(br.width, br.height)) : null }; })()`);
    manifest.push({ name, ...facts, under44, notice });
    if (notice) {
      assert.ok(Math.abs(notice.left) <= 1 && Math.abs(notice.right) <= 1, `${name}: the notice flush with the editor (${J(notice)})`);
      assert.equal(notice.radius, "0px", `${name}: the notice square`);
      if (device.touch) assert.ok(notice.dismiss === null || notice.dismiss >= 44, `${name}: Dismiss a finger's reach (${J(notice)})`);
    }
    assert.equal(facts?.overflowX, false, `${name}: no page overflow`);
    assert.deepEqual(under44, [], `${name}: every control a finger's reach`);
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
      const base = `slides-3b-${device.name}-${theme}`;
      // Many picked: every shape on the first slide.
      await focusDeck();
      await key("a", "KeyA", 65, CTRL);
      await until(`document.querySelectorAll(${Q(".dlv-od-hit.is-picked")}).length > 1`);
      await snap(`${base}-multi`, device, null);
      await deselect();
      // Find and replace: a search, the Replace row open.
      await focusDeck();
      await key("h", "KeyH", 72, CTRL);
      await until(`!!document.querySelector(${Q(".dlv-sp-find")})`);
      await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label=Find]")}).focus(), true)`);
      await app.send("Input.insertText", { text: "launch" });
      await until(`/^\\d+ \\/ \\d+$/.test(document.querySelector(${Q(".dlv-sp-find-n")})?.textContent.trim() ?? "")`);
      await snap(`${base}-find`, device, `.dlv-sp-find :is(button, input)`);
      // A phone: the bar is a row above the slide, never over it (the match in a title stays in view).
      const lay = await app.run(`(() => { const f = document.querySelector(${Q(".dlv-sp-find")}).getBoundingClientRect(); const s = document.querySelector(${Q(".dlv-od-slide")}).getBoundingClientRect(); const h = document.querySelector(${Q(".dlv-od-hit.is-selected")})?.getBoundingClientRect(); return { find: Math.round(f.bottom), slide: Math.round(s.top), match: h ? Math.round(h.top) : null, position: getComputedStyle(document.querySelector(${Q(".dlv-sp-find")})).position }; })()`);
      manifest[manifest.length - 1].layout = lay;
      if (device.name === "phone") {
        assert.equal(lay.position, "static", `${base}: the bar in flow`);
        assert.ok(lay.find <= lay.slide + 1, `${base}: the bar above the slide (${J(lay)})`);
        assert.ok(lay.match === null || lay.match >= lay.find - 1, `${base}: the matched shape below the bar (${J(lay)})`);
      }
      await app.run(`(document.querySelector(${Q(".dlv-sp-find-input[aria-label=Find]")}).focus(), true)`);
      await key("Escape", "Escape", 27);
      await until(`!document.querySelector(${Q(".dlv-sp-find")})`);
      await deselect().catch(() => undefined);
      // New slide's layouts menu.
      await app.run(`(document.querySelector(${Q(".dlv-sp-new")})?.scrollIntoView({ inline: "nearest", block: "nearest" }), true)`);
      const c = await center(`${MAIN} .dlv-sp-new-menu`);
      assert.ok(c, `${base}: New slide on screen`);
      await openMenu(`${MAIN} .dlv-sp-new-menu`);
      await snap(`${base}-new-slide`, device, `.dlv-sp-new button`);
      await closeMenus();
    }
  }
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  await app.send("Emulation.clearDeviceMetricsOverride");
  writeFileSync(join(SHOTS, "manifest-3b.json"), JSON.stringify(manifest, null, 2));
}

// ------------------------------------------------------------------------------------------------- Wave 5B · Insert image

/** A real PNG of `w` × `h` (grey), as a screenshot tool writes one. */
function pngOf(w, h) {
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
/** A JPEG's SOI, an APP1 Exif segment whose IFD0 holds one Orientation entry, then a frame of `w` × `h`. */
function exifJpegOf(orientation, w = 640, h = 480) {
  const tiff = [0x4d, 0x4d, 0, 42, 0, 0, 0, 8, 0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, orientation >> 8, orientation & 255, 0, 0, 0, 0, 0, 0];
  const body = [0x45, 0x78, 0x69, 0x66, 0, 0, ...tiff];
  const frame = [0xff, 0xc0, 0x00, 0x11, 8, h >> 8, h & 255, w >> 8, w & 255, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1];
  return Buffer.from([0xff, 0xd8, 0xff, 0xe1, (body.length + 2) >> 8, (body.length + 2) & 255, ...body, ...frame]);
}

describe("Wave 5B · Insert image, with no page", () => {
  const ratio = (b) => b.cx / b.cy;

  test("slideImageBox: a wide chart shrunk to the engine's 7.5 × 5 in, proportions kept, centred on a 16:9 slide", () => {
    const box = D.slideImageBox({ width: 1200, height: 640 }, SIZE);
    // 1200 × 640 px at 96 DPI is 11 430 000 × 6 096 000 EMU: wider than 7.5 in for its height, so the width limits.
    assert.deepEqual(box, { x: 2_667_000, y: 1_600_200, cx: 6_858_000, cy: 3_657_600 });
    assert.ok(Math.abs(ratio(box) - 1200 / 640) < 1e-6, "proportions kept");
    assert.equal(box.x * 2 + box.cx, SIZE.w, "centred across");
    assert.equal(box.y * 2 + box.cy, SIZE.h, "centred down");
    assert.deepEqual(D.SLIDE_IMAGE_MOST, { cx: 6_858_000, cy: 4_572_000 });
  });

  test("slideImageBox: a portrait photo limited by its height; a small picture never grown", () => {
    const tall = D.slideImageBox({ width: 480, height: 640 }, SIZE);
    assert.equal(tall.cy, 4_572_000, "5 in tall");
    assert.equal(tall.cx, 3_429_000, "its width by its proportions");
    assert.ok(tall.cy > tall.cx, "upright");
    assert.equal(Math.abs(tall.x * 2 + tall.cx - SIZE.w) <= 1 && Math.abs(tall.y * 2 + tall.cy - SIZE.h) <= 1, true, "centred");
    const icon = D.slideImageBox({ width: 100, height: 50 }, SIZE);
    assert.deepEqual([icon.cx, icon.cy], [952_500, 476_250], "its pixels at 96 DPI");
    assert.deepEqual([icon.x, icon.y], [Math.round((SIZE.w - 952_500) / 2), Math.round((SIZE.h - 476_250) / 2)]);
  });

  test("slideImageBox: on a smaller slide, never past 62% of its width or 72% of its height; inside it, always", () => {
    const four3 = { w: 9_144_000, h: 6_858_000 };
    const wide = D.slideImageBox({ width: 4000, height: 1000 }, four3);
    assert.equal(wide.cx, Math.round(four3.w * 0.62), "62% across on a 4:3 slide");
    const tiny = { w: 1_000_000, h: 500_000 };
    for (const px of [{ width: 4000, height: 1000 }, { width: 1000, height: 4000 }, { width: 2000, height: 2000 }, { width: 1, height: 1 }]) {
      const b = D.slideImageBox(px, tiny);
      assert.ok(b.cx <= 620_000 && b.cy <= 360_000, `${J(px)} within 62% × 72% (${J(b)})`);
      assert.ok(b.x >= 0 && b.y >= 0 && b.x + b.cx <= tiny.w && b.y + b.cy <= tiny.h, `${J(px)} inside the slide`);
      assert.ok(Math.abs(ratio(b) - px.width / px.height) / (px.width / px.height) < 0.01 || b.cx === 1 || b.cy === 1, `${J(px)} proportions kept (${J(b)})`);
    }
    for (const sz of [SIZE, four3, tiny, { w: 30_000_000, h: 20_000_000 }]) {
      const b = D.slideImageBox({ width: 16_384, height: 16_384 }, sz);
      assert.ok(b.cx <= D.SLIDE_IMAGE_MOST.cx && b.cy <= D.SLIDE_IMAGE_MOST.cy, `never past 7.5 × 5 in on ${J(sz)}`);
    }
  });

  test("slideImageBox: nothing for no pixels", () => {
    assert.equal(D.slideImageBox({ width: 0, height: 10 }, SIZE), null);
    assert.equal(D.slideImageBox({ width: 10, height: -1 }, SIZE), null);
    assert.equal(D.slideImageBox({ width: 1.5, height: 10 }, SIZE), null);
  });

  test("what the picker's file is checked against: a PNG, JPEG or GIF; a sideways phone photo read as such; 10 MiB", () => {
    assert.deepEqual(O.imageFacts(new Uint8Array(pngOf(12, 8))), { mime: "image/png", width: 12, height: 8 });
    const photo = new Uint8Array(exifJpegOf(6));
    assert.deepEqual(O.imageFacts(photo), { mime: "image/jpeg", width: 640, height: 480 }, "landscape pixels");
    assert.equal(O.jpegOrientation(photo), 6, "Orientation 6: turned upright before it is inserted");
    assert.equal(O.jpegOrientation(new Uint8Array(exifJpegOf(1))), 1, "upright already: inserted as it is");
    assert.equal(O.imageFacts(new TextEncoder().encode("<svg xmlns='http://www.w3.org/2000/svg'/>")), null, "an SVG refused");
    assert.equal(O.imageFacts(new Uint8Array([0x42, 0x4d, 0, 0, 0, 0, 0, 0, 0, 0])), null, "a BMP refused");
    assert.equal(O.IMAGE_MOST.bytes, 10 * 1024 * 1024);
    // Data the engine would refuse is never staged.
    assert.deepEqual(O.insertSlideImageOps(0, 256, "", 0, 0), []);
    assert.deepEqual(O.insertSlideImageOps(0, 256, "not base64!", 0, 0), []);
    assert.deepEqual(O.insertSlideImageOps(0, 256, "AAAA", 1.5, 0), []);
  });
});

describe("Wave 5B · Insert image on the real engine (prebuilt pill-office-wasm)", { skip: engineSkip }, () => {
  test("a PNG on the slide in view: one step, a picture at the centred box, on top of the stack; one Undo takes it away", async () => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(launchDeck(glue), e, new JR.OpJournal({ ...KEY, deliverableId: "5b-png" }, memoryStorage()));
    const deck = () => session.view.inspection.deck;
    assert.ok(session.view.inspection.capabilities.operations.includes("pptx_insert_image"), "the capability Insert image is gated on");
    const s1 = deck().slides[1];
    const before = s1.shapes.map((x) => x.shape_id);
    const next = D.nextShapeIndex(s1);
    const box = D.slideImageBox({ width: 1200, height: 640 }, D.slideSize(deck()));
    const staged = session.state.staged;
    const r = await session.stage({ label: "Insert image", ops: O.insertSlideImageOps(s1.slide_index, s1.slide_id, O.base64Of(pngOf(1200, 640)), box.x, box.y, { cx: box.cx, cy: box.cy }) });
    assert.equal(r.ok, true, r.message);
    assert.equal(session.state.staged, staged + 1, "one undo step");
    const now = deck().slides.find((x) => x.slide_id === s1.slide_id);
    const added = now.shapes.filter((x) => !before.includes(x.shape_id));
    assert.equal(added.length, 1, "one shape added");
    const pic = added[0];
    assert.equal(pic.kind, "picture");
    assert.equal(typeof pic.shape_id, "number", "an id to pick it by");
    assert.equal(pic.shape_index, next, "on top of the stack");
    assert.deepEqual(pic.bounds, box, "where it was asked, at its size");
    assert.ok(/^Picture \d+$/.test(pic.name ?? "Picture 1"), `named by the engine, never by the person's file (${pic.name})`);
    // The other slides untouched.
    assert.deepEqual(deck().slides[0].shapes.map((x) => x.shape_id), launchShapeIds(glue, 0));
    await session.undo();
    assert.deepEqual(
      deck().slides.find((x) => x.slide_id === s1.slide_id).shapes.map((x) => x.shape_id),
      before,
      "one Undo, the slide as it was",
    );
  });

  test("an upright photo (Orientation 1 JPEG header) and a GIF are taken as well; the box follows each one's own proportions", async () => {
    const { glue, engine: e } = await engine();
    const { session } = await S.OfficeEditSession.open(launchDeck(glue), e, new JR.OpJournal({ ...KEY, deliverableId: "5b-kinds" }, memoryStorage()));
    const s0 = session.view.inspection.deck.slides[0];
    const gif = Buffer.from([...Buffer.from("GIF89a"), 40, 0, 80, 0, 0, 0, 0]);
    const facts = O.imageFacts(new Uint8Array(gif));
    const box = D.slideImageBox(facts, D.slideSize(session.view.inspection.deck));
    assert.ok(box.cy > box.cx, "a tall GIF stays tall");
    const r = await session.stage({ label: "Insert image", ops: O.insertSlideImageOps(s0.slide_index, s0.slide_id, O.base64Of(gif), box.x, box.y, { cx: box.cx, cy: box.cy }) });
    assert.equal(r.ok, true, r.message);
    assert.ok(session.view.inspection.deck.slides[0].shapes.some((x) => x.kind === "picture" && x.bounds.cx === box.cx && x.bounds.cy === box.cy));
  });
});

function launchShapeIds(glue, i) {
  return glue.inspect_document(launchDeck(glue)).deck.slides[i].shapes.map((x) => x.shape_id);
}

describe("Wave 5B · Insert image in the editor's source", () => {
  const src = SRC("PresentationEditor.tsx");
  const model = SRC("deckModel.ts");
  const fn = src.slice(src.indexOf("async function insertImage(file: File)"), src.indexOf("/** The slide in view's own background"));

  test("its parts come from the shared picture helpers, never copied", () => {
    assert.match(src, /import \{ IMAGE_WORDS, readyOnceSettled, sidewaysWords, uprightJpeg \} from "\.\/docModel";/);
    for (const name of ["IMAGE_MOST", "base64Of", "imageFacts", "insertSlideImageOps", "jpegOrientation"]) assert.match(src, new RegExp(`\\n  ${name},\\n`), name);
    assert.match(src, /\n  slideImageBox,\n/);
    assert.match(model, /import \{[^}]*\bimageFitEmu\b[^}]*\} from "\.\/officeOps";/);
    assert.match(model, /export function slideImageBox\(px: \{ width: number; height: number \}, size: SlideSize\): EmuBounds \| null \{/);
  });

  test("off unless the file is editable, idle, a slide in view, no insert in flight, and the engine takes pictures", () => {
    assert.match(src, /const \[insertingImage, setInsertingImage\] = createSignal\(false, \{ ownedWrite: true \}\);/);
    assert.match(src, /const imageOff = \(\) => !editable\(\) \|\| !idle\(\) \|\| !slide\(\) \|\| insertingImage\(\) \|\| !\(props\.api\.view\(\)\.inspection\.capabilities\?\.operations \?\? \[\]\)\.includes\("pptx_insert_image"\);/);
  });

  test("two ways in: Insert › Image… beside Text box and Shape, and the bar's Insert image among the Tools", () => {
    assert.match(src, /\{mi\("image", "Image…", undefined, \(\) => imageOff\(\)\)\}/);
    const insert = src.slice(src.indexOf("const insertItems = () => ("), src.indexOf("const formatItems = () => ("));
    assert.ok(insert.indexOf('mi("text-box"') < insert.indexOf("<MenuSub>") && insert.indexOf("<MenuSub>") < insert.indexOf('mi("image"'), "Text box, Shape, Image…");
    assert.match(src, /case "image":\s*return pickImage\(\);/);
    const tools = src.slice(src.indexOf('<ToolGroup label="Tools">'), src.indexOf("</ToolGroup>", src.indexOf('<ToolGroup label="Tools">')));
    assert.match(tools, /<IconTool icon="i-image" label="Insert image" class="dlv-sp-imagetool" disabled=\{imageOff\(\)\} onClick=\{pickImage\} \/>/);
    assert.ok(tools.indexOf('label="Text box"') < tools.indexOf('aria-label="Shape"') && tools.indexOf('aria-label="Shape"') < tools.indexOf('label="Insert image"'));
    // The Tools group is drawn only for a file that may be edited (as Select, Text box and Shape are).
    assert.match(src, /<Show when=\{editable\(\)\}>\s*<ToolSep \/>\s*<ToolGroup label="Tools">/);
  });

  test("the platform's own picker, out of sight and out of the tab order, emptied before each pick", () => {
    assert.match(src, /<input\s+class="dlv-sp-imagefile"\s+type="file"\s+accept="image\/png,image\/jpeg,image\/gif"\s+tabindex=\{-1\}\s+aria-hidden="true"\s+style="display:none"/);
    assert.match(src, /const pickImage = \(\) => \{\s*if \(untrack\(imageOff\) \|\| !imageInput\) return;\s*imageInput\.value = "";\s*imageInput\.click\(\);\s*\};/);
    assert.match(src, /const file = e\.currentTarget\.files\?\.\[0\];\s*e\.currentTarget\.value = "";[^]*?if \(file\) insertImage\(file\)\.catch\(\(\) => props\.api\.say\(IMAGE_WORDS\.unreadable\)\);/);
  });

  test("insertImage: settles the slide, holds its id, guards a second insert, checks size and kind, straightens a photo", () => {
    const at = (s) => {
      const i = fn.indexOf(s);
      assert.ok(i >= 0, s);
      return i;
    };
    // The text box committed and any drag let go before anything is read, then the slide's id held.
    assert.ok(at("if (editingNow) await commit();") < at("cancelGesture();") && at("cancelGesture();") < at('setMode("select");'));
    assert.ok(at("const targetSlideId = s.slide_id;") < at("await file.arrayBuffer()"));
    // One insert at a time, let go however it ends.
    assert.ok(at("setInsertingImage(true);") < at("try {") && at("} finally {\n      setInsertingImage(false);\n    }") > at("await stage("));
    // 10 MiB, then the kind, in the person's words.
    assert.ok(at("if (file.size > IMAGE_MOST.bytes) {") < at("await file.arrayBuffer()"));
    assert.match(fn, /props\.api\.say\(IMAGE_WORDS\.tooBig\);\s*return false;/);
    assert.match(fn, /if \(!facts\) \{\s*props\.api\.say\(IMAGE_WORDS\.kind\);\s*return false;/);
    // A sideways phone photo made upright; where the browser cannot, the bytes as they came.
    assert.match(fn, /const orientation = facts\.mime === "image\/jpeg" \? jpegOrientation\(bytes\) : 1;\s*if \(orientation !== 1\) \{\s*const upright = await uprightJpeg\(new Blob\(\[bytes as Uint8Array<ArrayBuffer>\], \{ type: "image\/jpeg" \}\), IMAGE_MOST\.bytes, \{ width: facts\.width, height: facts\.height, orientation \}\);\s*const uprightFacts = upright \? imageFacts\(upright\) : null;\s*if \(upright && uprightFacts\) \{\s*bytes = upright;\s*facts = uprightFacts;\s*\} else sideways = true;/);
  });

  test("insertImage: after the reads, the slide and the file checked again; one stage; the picture picked", () => {
    const reads = Math.max(fn.indexOf("await file.arrayBuffer()"), fn.indexOf("await uprightJpeg("));
    const recheck = fn.indexOf("const now = freshSlide(targetSlideId);\n      if (!now) {");
    assert.ok(recheck > reads, "rechecked after every await that reads");
    assert.ok(fn.indexOf("await readyOnceSettled(() => editable() && idle(),") > reads && fn.indexOf("await readyOnceSettled(") < recheck, "a save on its way waited out before the slide is read again");
    assert.match(fn, /if \(!now\) \{[^}]*\}\s*const box = slideImageBox\(facts, size\(\)\);\s*if \(!box\) \{/);
    assert.match(fn, /await stage\("Insert image", insertSlideImageOps\(now\.slide_index, targetSlideId, base64Of\(bytes\), box\.x, box\.y, \{ cx: box\.cx, cy: box\.cy \}\)\)/);
    assert.equal((fn.match(/stage\(/g) ?? []).length, 1, "one stage: one undo step");
    assert.doesNotMatch(fn, /file\.name/, "the person's own file name is never written into the file");
    assert.match(fn, /setSel\(\{ slideId: targetSlideId, shapeId: typeof added\.shape_id === "number" \? added\.shape_id : null, shapeIndex: added\.shape_index \}\);\s*refocus\(\);/);
  });

  test("hygiene: Solid 2 attributes, no new square or bordered control, no new CSS", () => {
    assert.doesNotMatch(src, /(draggable|spellcheck)=\{(true|false)\}/);
    assert.doesNotMatch(SRC("slides-parity.css"), /dlv-sp-imagetool|dlv-sp-imagefile/, "the bar's own icon tool, styled as its neighbours");
  });
});
