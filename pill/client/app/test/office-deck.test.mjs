// PO-1B's presentation editor, with no page: where text shapes sit over the slide's picture (EMU bounds to % of the
// slide), which shapes take edits (text shapes the capability map does not lock; a slide-wide entry never locks them),
// the filmstrip's words, keeping the slide in view by its id across edits, and what its gestures stage. The `.tsx`
// itself is read as source for the rules it must keep.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { closureOfAll } from "./office-closure.mjs";
import { rooted, S as Idle } from "./office-commit-race.mjs";

const [D, O] = await loadMany(["deliverables/office/deckModel", "deliverables/office/officeOps"]);

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = (p) => asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office", p), "utf8"), { tr: "" });

const shape = (over = {}) => ({ shape_index: 0, shape_id: 2, name: "Title 1", kind: "shape", placeholder: "title", bounds: { x: 0, y: 0, cx: 6096000, cy: 3429000 }, has_text_frame: true, text: "Hello", ...over });
const slide = (over = {}) => ({ slide_id: 256, slide_index: 0, hidden: false, title: "Welcome", shapes: [shape()], notes: null, ...over });

test("slide size: the deck's, else 16:9", () => {
  assert.deepEqual(D.slideSize({ slide_width: 9144000, slide_height: 6858000 }), { w: 9144000, h: 6858000 });
  assert.deepEqual(D.slideSize(null), { w: D.DEFAULT_SLIDE_W, h: D.DEFAULT_SLIDE_H });
  assert.deepEqual(D.slideSize({ slide_width: 0, slide_height: null }), { w: D.DEFAULT_SLIDE_W, h: D.DEFAULT_SLIDE_H });
});

test("hit boxes are EMU bounds in % of the slide, clipped to it", () => {
  const size = { w: 12192000, h: 6858000 };
  assert.deepEqual(D.hitBox({ x: 0, y: 0, cx: 6096000, cy: 3429000 }, size), { left: 0, top: 0, width: 50, height: 50 });
  // Off the edge: only the part on the slide.
  assert.deepEqual(D.hitBox({ x: 9144000, y: 5143500, cx: 6096000, cy: 3429000 }, size), { left: 75, top: 75, width: 25, height: 25 });
  assert.equal(D.hitBox({ x: 13000000, y: 0, cx: 100, cy: 100 }, size), null);
  assert.equal(D.hitBox(null, size), null);
  assert.equal(D.hitBox({ x: 0, y: 0, cx: 0, cy: 10 }, size), null);
});

test("only text shapes are drawn as boxes; locked ones by their own target are view-only", () => {
  const s = slide({
    shapes: [
      shape(),
      shape({ shape_index: 1, shape_id: 3, kind: "picture", has_text_frame: false }),
      shape({ shape_index: 2, shape_id: 4, kind: "shape", has_text_frame: false }),
      shape({ shape_index: 3, shape_id: null, text: "No id" }),
      shape({ shape_index: 4, shape_id: 7, bounds: null }),
    ],
  });
  const size = { w: 12192000, h: 6858000 };
  const open = D.textShapes(s, size, new Set());
  assert.deepEqual(open.map((h) => [h.shape.shape_index, h.editable]), [[0, true], [3, true]]);
  const locked = D.textShapes(s, size, new Set(["slide:0/shape:2", "slide:0/shape:index:3"]));
  assert.deepEqual(locked.map((h) => [h.shape.shape_index, h.editable]), [[0, false], [3, false]]);
  // A slide-wide entry (animations, media) keeps text editable.
  assert.deepEqual(D.textShapes(s, size, new Set(["slide:0"])).map((h) => h.editable), [true, true]);
  // Another slide's lock is not this one's.
  assert.equal(D.isEditableShape(new Set(["slide:1/shape:2"]), 0, shape()), true);
});

test("filmstrip words: title, else first text, trimmed to one line", () => {
  const titles = D.slideTitles([slide(), slide({ title: null, shapes: [shape({ text: "" }), shape({ text: "  Revenue\nby region" })] }), slide({ title: "", shapes: [] }), slide({ title: "x".repeat(100) })]);
  assert.deepEqual(titles.slice(0, 3), ["Welcome", "Revenue", ""]);
  assert.equal([...titles[3]].length, 80);
  assert.ok(titles[3].endsWith("…"));
});

test("the slide in view follows its id across edits, else the fallback, clamped", () => {
  const slides = [slide({ slide_id: 256 }), slide({ slide_id: 300 }), slide({ slide_id: 257 })];
  assert.equal(D.keepSlide(slides, 257, 0), 2);
  assert.equal(D.keepSlide(slides, 999, 1), 1);
  assert.equal(D.keepSlide(slides, null, 9), 2);
  assert.equal(D.keepSlide([], 256, 3), 0);
  assert.equal(D.editorText("a\r\nb\rc"), "a\nb\nc");
});

test("the filmstrip draws its small pictures from the slide in view outward, a bounded number of them", () => {
  assert.deepEqual(D.thumbOrder(5, 0, 48), [0, 1, 2, 3, 4]);
  assert.deepEqual(D.thumbOrder(5, 2, 48), [2, 3, 1, 4, 0]);
  // A long deck: only the slides round the one in view.
  assert.deepEqual(D.thumbOrder(100, 50, 6), [50, 51, 49, 52, 48, 53]);
  assert.deepEqual(D.thumbOrder(100, 99, 3), [99, 98, 97]);
  // Nothing to draw, and an index past the deck's end is held to it.
  assert.deepEqual(D.thumbOrder(0, 0, 48), []);
  assert.deepEqual(D.thumbOrder(4, 0, 0), []);
  assert.deepEqual(D.thumbOrder(3, 9, 2), [2, 1]);
  for (const [count, at, most] of [[1, 0, 48], [48, 10, 48], [200, 0, 48], [200, 199, 48], [7, 3, 4]]) {
    const order = D.thumbOrder(count, at, most);
    assert.equal(order.length, Math.min(count, most), `${count} slides, ${most} at most`);
    assert.equal(new Set(order).size, order.length, "no slide twice");
    assert.equal(order[0], at, "the slide in view first");
    assert.ok(order.every((i) => i >= 0 && i < count), "every index is a slide");
  }
});

test("a slide's filmstrip key is its place and its own part's hash under the file the edits stand on; a slide with no hash has none", () => {
  const k = D.thumbKeys(
    [
      { slide_id: 256, slide_index: 0, hash: "aa" },
      { slide_id: 257, slide_index: 1, hash: "bb" },
      { slide_id: 258, slide_index: 2, hash: "" },
    ],
    "base1",
  );
  assert.equal(k.get(256), "base1:0:aa");
  assert.equal(k.get(257), "base1:1:bb");
  assert.equal(k.has(258), false, "no hash: the caller keys it by the engine's version");
  // The same slide under another file (a theme another revision changed) is another key: drawn again.
  assert.notEqual(D.thumbKeys([{ slide_id: 256, slide_index: 0, hash: "aa" }], "base2").get(256), k.get(256));
  // The same slide in another place is another key: its slide-number field is drawn again.
  assert.notEqual(D.thumbKeys([{ slide_id: 256, slide_index: 1, hash: "aa" }], "base1").get(256), k.get(256));
  assert.equal(D.thumbKeys(undefined, "base1").size, 0);
  assert.equal(D.thumbKeys(null, "base1").size, 0);
});

test("the deck's tool row says each slide tool once, as an icon; the filmstrip holds none", () => {
  const src = asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/PresentationEditor.tsx"), "utf8"), { tr: "" });
  // One Duplicate slide and one Delete slide in the whole editor: the tool row's (the owner's 2026-12-18 screenshot
  // showed a second pair wrapped under the picked slide).
  for (const label of ["Duplicate slide", "Delete slide"]) assert.equal(src.split(`label="${label}"`).length - 1, 1, `${label} is said once`);
  assert.doesNotMatch(src, /dlv-od-film-act/, "no actions in the filmstrip");
  const css = readFileSync(resolve(HERE, "../src/deliverables/office/css/deck.css"), "utf8");
  assert.doesNotMatch(css, /dlv-od-film-act/);
  assert.doesNotMatch(css, /li\[data-active=true\]\{[^}]*flex-wrap:wrap/, "a picked slide's tile never wraps a second line");
  // The row's tools are icons, each named; the slide's move points the way the strip lies.
  for (const icon of ["i-copy", "i-trash", "i-textbox", "i-spknotes"]) assert.match(src, new RegExp(`<IconTool icon="${icon}" label="`), icon);
  assert.match(src, /across\(\) \? \(by < 0 \? \{ icon: "i-arrow-l", label: "Move slide left" \} : \{ icon: "i-go", label: "Move slide right" \}\)/);
  // The strip tells a side strip from one across by its display: a grid beside the slide, a flex row across the top.
  assert.match(css, /\.dlv-od-film\{display:grid;/);
  assert.match(css, /@container deck \(max-width:600px\)\{[\s\S]*?\.dlv-od-film\{display:flex;/);
  // A tile's picture never takes the pointer: a press on it would start the browser's own image drag and end the
  // tile's, so a slide could not be dragged to a new place by its picture.
  assert.match(css, /\.dlv-film-thumb>img\{[^}]*pointer-events:none;-webkit-user-drag:none;user-select:none\}/);
  // Each tile keeps its words under its picture, so a slide not drawn yet still says which it is.
  assert.match(src, /<span class="dlv-film-thumb"[^>]*>\s*<span class="dlv-film-t" dir="auto">\s*\{slideLabel\(i\(\)\)\}\s*<\/span>\s*<Show when=\{thumbs\(\)\[s\.slide_id\]\}>/);
});

test("a card's crop draws its slide at any width, as tall as the crop allows", () => {
  const css = readFileSync(resolve(HERE, "../src/deliverables/office/css/deck.css"), "utf8");
  // Under 600px of card (a phone, a thread with a file beside it) the narrow layout's first row is the filmstrip's
  // own height; a crop has no filmstrip, so its stage took that row at no height: a blank card. One row, always.
  assert.match(css, /\.dlv-office-deck\[data-compact=true\] \.dlv-od-body\{grid-template-columns:minmax\(0,1fr\);grid-template-rows:minmax\(0,1fr\)\}/);
  const narrow = /@container deck \(max-width:600px\)\{\s*\.dlv-od-body\{grid-template-columns:minmax\(0,1fr\);grid-template-rows:auto minmax\(0,1fr\)\}/;
  assert.match(css, narrow, "the editor itself keeps the filmstrip's row across the top");
  assert.ok(css.indexOf(".dlv-office-deck[data-compact=true] .dlv-od-body{") < css.search(narrow), "and the crop's rule outweighs it by its selector, wherever it stands");
  // The slide is sized by the stage's own room (`100cqh` is inside its padding already): the padding never comes off
  // twice, which left a 152px crop a slide 56px tall.
  assert.match(css, /\.dlv-od-slide\{width:min\(100%,1100px,calc\(\(100cqh - 1px\) \* var\(--dlv-od-ratio,1\.7778\)\)\)\}/);
  assert.match(css, /\.dlv-office-deck\[data-compact=true\] \.dlv-od-stage\{padding:8px\}/);
});

test("deck gestures stage typed operations by slide id and shape id", () => {
  assert.deepEqual(O.shapeTextOps(0, 256, O.shapeById(2, 0), "Hello", "Hi"), [{ op: "pptx_replace_shape_text", slide_index: 0, slide_id: 256, shape: { id: 2 }, expect_text: "Hello", new_text: "Hi" }]);
  assert.deepEqual(O.shapeTextOps(0, 256, O.shapeById(null, 3), "Same", "Same"), []);
  assert.deepEqual(O.shapeById(null, 3), { index: 3 });
  assert.deepEqual(O.shapeFormatOps(1, 257, { id: 2 }, { bold: true }), [{ op: "pptx_set_shape_style", slide_index: 1, slide_id: 257, shape: { id: 2 }, style: { text: { bold: true } } }]);
  assert.deepEqual(O.speakerNotesOps(0, "", "Say hi"), [{ op: "pptx_set_speaker_notes", slide_index: 0, expect_text: "", new_text: "Say hi" }]);
  assert.deepEqual(O.moveSlideOps([256, 257, 258], 0, 2), [{ op: "pptx_reorder_slides", slide_ids: [257, 258, 256] }]);
  assert.deepEqual(O.moveSlideOps([256, 257], 1, 2), []);
  assert.deepEqual(O.duplicateSlideOps(0, 256), [{ op: "pptx_duplicate_slide", slide_index: 0, slide_id: 256 }]);
  assert.deepEqual(O.deleteSlideOps(1, 257), [{ op: "pptx_delete_slide", slide_index: 1, slide_id: 257 }]);
  const [box] = O.addTextBoxOps(0, 256, 12192000, 6858000, "Text");
  assert.equal(box.op, "pptx_add_text_box");
  assert.ok(box.x >= 0 && box.x + box.cx <= 12192000 && box.y >= 0 && box.y + box.cy <= 6858000);
});

test("the editor's source keeps its rules", () => {
  const src = SRC("PresentationEditor.tsx");
  // Drawn from the session's bytes (through their draw copy, `office-draw-copy.test.mjs`), an SVG as a data: address,
  // never a blob: one.
  assert.match(src, /createEngineProjection\(undefined, pptxDrawCopy\(\)\)/);
  // The slide and the filmstrip are drawn by `slideDrawing.ts`, which opens the engine on the view's bytes.
  const drawing = SRC("slideDrawing.ts");
  assert.match(drawing, /projection\.open\(bytes,/);
  for (const s of [src, drawing]) {
    assert.match(s, /svgUrl\(new TextEncoder\(\)\.encode\(svg\)\)/);
    assert.doesNotMatch(s, /createObjectURL/);
  }
  // The root the canvas rules key on, and the tool row's name.
  assert.match(src, /class="dlv-deck dlv-office-deck" data-kind="pptx"/);
  assert.match(src, /role="toolbar" aria-label="Slide tools"/);
  // Every edit goes through the session; no engine edit method is called from here.
  assert.doesNotMatch(src, /"pptx\.(setText|shapes|slides|undo)"/);
  // Text editors follow the text's direction.
  assert.ok((src.match(/dir="auto"/g) ?? []).length >= 3);
});

test("an added text box takes the slide's direction (#18966 P2-6)", () => {
  const ar = slide({ shapes: [shape({ text: "خطة الإطلاق" }), shape({ shape_index: 1, shape_id: 3, text: "الربع الرابع" }), shape({ shape_index: 2, shape_id: 4, text: "Q4" })] });
  assert.equal(D.slideRtl(ar), true);
  assert.equal(D.slideRtl(slide()), false);
  assert.equal(D.slideRtl(slide({ shapes: [shape({ text: "" }), shape({ has_text_frame: false, text: "عربي" })] })), false);
  assert.equal(D.slideRtl(null), false);
  const box = O.addTextBoxOps(0, 256, 12192000, 6858000, "Text", D.slideRtl(ar))[0];
  assert.equal(box.rtl, true);
  assert.equal("rtl" in O.addTextBoxOps(0, 256, 12192000, 6858000, "Text")[0], false);
  assert.match(SRC("PresentationEditor.tsx"), /addTextBoxOps\(s\.slide_index, s\.slide_id, w, h, "Text", slideRtl\(s, deckRtl\(slides\(\)\)\)\)/);
});

test("Review 2 m5: an empty slide in a right-to-left deck takes the deck's direction, as an empty paragraph does", () => {
  const ar = slide({ shapes: [shape({ text: "خطة الإطلاق" }), shape({ shape_index: 1, shape_id: 3, text: "الربع الرابع" })] });
  const blank = slide({ slide_id: 257, slide_index: 1, shapes: [shape({ text: "" })] });
  const en = slide({ slide_id: 258, slide_index: 2, shapes: [shape({ text: "Roadmap" })] });
  assert.equal(D.deckRtl([ar, blank]), true);
  assert.equal(D.deckRtl([en, blank]), false);
  assert.equal(D.deckRtl([]), false);
  // An empty slide follows the deck; a slide with text of its own keeps its own direction.
  assert.equal(D.slideRtl(blank, D.deckRtl([ar, blank])), true);
  assert.equal(D.slideRtl(blank, D.deckRtl([en, blank])), false);
  assert.equal(D.slideRtl(en, true), false);
  assert.equal(D.slideRtl(ar, false), true);
  assert.equal(D.slideRtl(null, true), true);
  // Digits and punctuation say nothing: "٣." on its own is no right-to-left text.
  assert.equal(D.slideRtl(slide({ shapes: [shape({ text: "٣." })] }), true), true);
  assert.equal(D.slideRtl(slide({ shapes: [shape({ text: "٣. Introduction" })] }), true), false);
});

test("the text box and unstaged notes are flushed before a save or close; formats never show stale (#18966)", () => {
  const src = SRC("PresentationEditor.tsx");
  assert.match(src, /props\.api\.onFlush\(async \(\) => \{\s*await commit\(\);\s*await commitNotes\(\);/);
  // Commits read plain values, never a signal written a moment before.
  assert.match(src, /if \(!editingNow\) return commitRun;/);
  assert.doesNotMatch(src, /const after = draft\(\);/);
  // Notes typed are kept for the slide they were typed on, staged on blur or flush.
  assert.match(src, /notesDraft = \{ slideId: s\.slide_id, value: e\.currentTarget\.value \}/);
  // Any change to the deck that is not a format set here forgets the remembered formats (Undo, Redo).
  assert.match(src, /if \(formatting > 0\) return;\s*setFormats\(\{\}\);/);
});

// ------------------------------------------------------------------------------------------------- PO-2D: the canvas

const SIZE = { w: 12192000, h: 6858000 };
const B = (x, y, cx, cy) => ({ x, y, cx, cy });

test("PO-2D: a transform is a whole box in whole EMUs, all four always given, nothing when it lands where it was", () => {
  const from = B(914400, 914400, 6096000, 1371600);
  assert.deepEqual(O.shapeTransformOps(0, 256, { id: 2 }, from, B(1000000.4, 914399.6, 6096000.5, 1371600)), [{ op: "pptx_set_shape_transform", slide_index: 0, slide_id: 256, shape: { id: 2 }, x: 1000000, y: 914400, cx: 6096001, cy: 1371600 }]);
  assert.deepEqual(O.shapeTransformOps(0, 256, { id: 2 }, from, B(914400.2, 914399.8, 6096000, 1371600)), [], "rounds back to where it was");
  // No earlier box (a placeholder placed by its layout): still the whole box.
  const [op] = O.shapeTransformOps(1, 257, { index: 3 }, null, B(-5.5, 10, 20, 30));
  assert.deepEqual(Object.keys(op).sort(), ["cx", "cy", "op", "shape", "slide_id", "slide_index", "x", "y"]);
  assert.ok([op.x, op.y, op.cx, op.cy].every(Number.isInteger));
  // Sizes never below zero, positions inside the engine's bound; not a box is nothing.
  assert.equal(O.shapeTransformOps(0, 256, { id: 2 }, null, B(0, 0, -10, 5))[0].cx, 0);
  assert.equal(O.shapeTransformOps(0, 256, { id: 2 }, null, B(-1e15, 0, 5, 5))[0].x, -O.MAX_COORD_EMU);
  assert.deepEqual(O.shapeTransformOps(0, 256, { id: 2 }, null, B(NaN, 0, 5, 5)), []);
});

test("PO-2D: a shape style holds only what the engine takes (RRGGBB or none, whole EMUs, no empty text format)", () => {
  assert.deepEqual(O.shapeStyleOps(0, 256, { id: 2 }, { fill: "#3a6db8", line_color: "none", line_width: 12700.4 }), [{ op: "pptx_set_shape_style", slide_index: 0, slide_id: 256, shape: { id: 2 }, style: { fill: "3A6DB8", line_color: "none", line_width: 12700 } }]);
  assert.deepEqual(O.shapeStyleOps(0, 256, { id: 2 }, { line_width: 1e9 })[0].style, { line_width: O.MAX_LINE_WIDTH_EMU });
  assert.deepEqual(O.shapeStyleOps(0, 256, { id: 2 }, { line_width: -3 })[0].style, { line_width: 0 });
  assert.equal(O.EMU_PER_PT * 4, 50800);
  // Text: colour without #, size 1 to 4000, empty dropped (the engine refuses an empty RunFormat or ShapeStyle).
  assert.deepEqual(O.shapeStyleOps(0, 256, { id: 2 }, { text: { color: "#c0392b", size_pt: 24, bold: true } })[0].style, { text: { color: "C0392B", size_pt: 24, bold: true } });
  assert.deepEqual(O.shapeStyleOps(0, 256, { id: 2 }, { text: {} }), []);
  assert.deepEqual(O.shapeStyleOps(0, 256, { id: 2 }, { text: { size_pt: 0 } }), []);
  assert.deepEqual(O.shapeStyleOps(0, 256, { id: 2 }, { text: { size_pt: Infinity, color: "red" } }), []);
  assert.deepEqual(O.shapeStyleOps(0, 256, { id: 2 }, { fill: "#12345" }), []);
  assert.deepEqual(O.shapeStyleOps(0, 256, { id: 2 }, {}), []);
  assert.equal(O.shapeColor(" None "), "none");
  assert.equal(O.shapeColor("ffffff"), "FFFFFF");
  // Bold, italic and underline still go as a text format.
  assert.deepEqual(O.shapeFormatOps(0, 256, { id: 2 }, { italic: false }), [{ op: "pptx_set_shape_style", slide_index: 0, slide_id: 256, shape: { id: 2 }, style: { text: { italic: false } } }]);
  assert.deepEqual(O.deleteShapeOps(1, 257, { index: 4 }), [{ op: "pptx_delete_shape", slide_index: 1, slide_id: 257, shape: { index: 4 } }]);
});

test("PO-2D: the canvas holds every shape with bounds, and says what each takes", () => {
  const s = slide({
    shapes: [
      shape(),
      shape({ shape_index: 1, shape_id: 3, kind: "picture", has_text_frame: false, text: "" }),
      shape({ shape_index: 2, shape_id: 4, kind: "connector", has_text_frame: false, text: "" }),
      shape({ shape_index: 3, shape_id: 5, kind: "group", has_text_frame: false }),
      shape({ shape_index: 4, shape_id: 6, kind: "graphic_frame", has_text_frame: false }),
      shape({ shape_index: 5, shape_id: 7 }),
      shape({ shape_index: 6, shape_id: 8, bounds: null }),
      shape({ shape_index: 7, shape_id: null, kind: "shape", has_text_frame: false }),
    ],
  });
  const c = D.canvasShapes(s, SIZE, new Set(["slide:0/shape:7"]));
  const row = (h) => [h.shape.shape_index, h.locked, h.editable, h.transformable, h.styleable, h.textStyleable, h.deletable];
  assert.deepEqual(c.map(row), [
    [0, false, true, true, true, true, true],
    [1, false, false, true, true, false, true],
    [2, false, false, true, true, false, true],
    [3, true, false, false, false, false, false],
    [4, true, false, false, false, false, false],
    [5, true, false, false, false, false, false],
    [7, false, false, true, true, false, true],
  ]);
  assert.deepEqual(c.map((h) => h.key), ["256:2:0", "256:3:1", "256:4:2", "256:5:3", "256:6:4", "256:7:5", "256:i7"]);
  // M6: two shapes sharing an id (a copy pasted in another app) keep keys of their own.
  assert.notEqual(D.shapeKeyOf(256, { shape_id: 9, shape_index: 1 }), D.shapeKeyOf(256, { shape_id: 9, shape_index: 2 }));
  // A slide-wide entry (animations) locks none of them; textShapes keeps its old answer for its callers.
  assert.ok(D.canvasShapes(s, SIZE, new Set(["slide:0"])).filter((h) => h.shape.kind === "shape" && h.shape.shape_id).every((h) => !h.locked));
  assert.deepEqual(D.textShapes(s, SIZE, new Set()).map((h) => h.shape.shape_index), [0, 5]);
  assert.equal(D.shapeWord({ kind: "connector", has_text_frame: false }), "Line");
  assert.equal(D.shapeWord({ kind: "shape", has_text_frame: true }), "Text");
});

test("PO-2D: eight handles resize from the opposite edge, never below 0.25 in nor inverted", () => {
  const b = B(1000000, 1000000, 2000000, 1000000);
  assert.deepEqual(D.HANDLES, ["nw", "n", "ne", "e", "se", "s", "sw", "w"]);
  assert.deepEqual(D.resizeBounds(b, "se", 500000, 250000), B(1000000, 1000000, 2500000, 1250000));
  assert.deepEqual(D.resizeBounds(b, "nw", -100000, -200000), B(900000, 800000, 2100000, 1200000));
  assert.deepEqual(D.resizeBounds(b, "n", 999999, 999999), B(1000000, 1000000 + 1000000 - D.MIN_SHAPE_EMU, 2000000, D.MIN_SHAPE_EMU), "n moves only the top edge");
  assert.deepEqual(D.resizeBounds(b, "e", -9e9, 0), B(1000000, 1000000, D.MIN_SHAPE_EMU, 1000000));
  assert.deepEqual(D.resizeBounds(b, "w", 9e9, 0), B(3000000 - D.MIN_SHAPE_EMU, 1000000, D.MIN_SHAPE_EMU, 1000000));
  assert.deepEqual(D.resizeBounds(b, "s", 0, -9e9).cy, D.MIN_SHAPE_EMU);
  assert.deepEqual(D.resizeBounds(b, "ne", 10, -10), B(1000000, 999990, 2000010, 1000010));
  assert.deepEqual(D.resizeBounds(b, "sw", -10, 10), B(999990, 1000000, 2000010, 1000010));
  // A line (no height) keeps its own floor of zero, and never goes negative.
  const line = B(0, 500000, 3000000, 0);
  assert.equal(D.resizeBounds(line, "s", 0, -50).cy, 0);
  assert.equal(D.resizeBounds(line, "s", 0, 400000).cy, 400000);
  for (const h of D.HANDLES) {
    const r = D.resizeBounds(b, h, 7e6, -7e6);
    assert.ok(r.cx >= D.MIN_SHAPE_EMU && r.cy >= D.MIN_SHAPE_EMU, h);
  }
});

test("PO-2D: snapping holds an edge or a centre to the slide's centre and margins and to the other shapes, within 1%", () => {
  const s = slide({ shapes: [shape({ bounds: B(1000000, 1000000, 2000000, 1000000) }), shape({ shape_index: 1, shape_id: 3, bounds: B(7000000, 4000000, 2000000, 1000000) })] });
  const lines = D.snapLines(s, SIZE, "256:2:0");
  assert.ok(lines.xs.includes(SIZE.w / 2) && lines.xs.includes(SIZE.w * 0.05) && lines.xs.includes(SIZE.w * 0.95));
  assert.ok(lines.xs.includes(7000000) && lines.xs.includes(8000000) && lines.xs.includes(9000000));
  assert.ok(!lines.xs.includes(1000000), "not to itself");
  // Its centre lands near the slide's centre: held there, with a vertical guide.
  const near = B(SIZE.w / 2 - 1000000 + 50000, 2000000, 2000000, 1000000);
  const m = D.snapMove(near, lines, SIZE);
  assert.equal(m.bounds.x + m.bounds.cx / 2, SIZE.w / 2);
  assert.equal(m.guides.x, SIZE.w / 2);
  // Its top near the other shape's top.
  const top = D.snapMove(B(3000000, 4000000 + 60000, 1000000, 500000), lines, SIZE);
  assert.equal(top.bounds.y, 4000000);
  assert.equal(top.guides.y, 4000000);
  // Out of reach (over 1%): left alone, no guide.
  const far = D.snapMove(B(3000000, 2500000, 1000000, 500000), lines, SIZE);
  assert.deepEqual(far.guides, D.NO_GUIDES);
  assert.deepEqual(far.bounds, B(3000000, 2500000, 1000000, 500000));
  // A resize snaps only the edge its handle moves.
  const r = D.snapResize(B(1000000, 1000000, 5900000, 1000000), "e", lines, SIZE);
  assert.equal(r.bounds.x, 1000000);
  assert.equal(r.bounds.x + r.bounds.cx, 7000000);
  assert.equal(r.guides.x, 7000000);
  assert.equal(r.guides.y, null);
  const w = D.snapResize(B(7050000, 1000000, 1000000, 1000000), "w", lines, SIZE);
  assert.equal(w.bounds.x, 7000000);
  assert.equal(w.bounds.x + w.bounds.cx, 8050000, "the right edge stays");
  // Never below the floor to snap.
  const tiny = D.snapResize(B(6900000, 0, 250000, 300000), "w", { xs: [7000000], ys: [] }, SIZE, { w: 228600, h: 228600 });
  assert.equal(tiny.bounds.x, 6900000);
});

test("PO-2D: arrows move by 1% of the slide (Shift 5%), Alt+arrows resize; the geometry reads in inches", () => {
  const b = B(1000000, 1000000, 2000000, 1000000);
  assert.deepEqual(D.nudgeBounds(b, 1, 0, false, SIZE), B(1000000 + SIZE.w * 0.01, 1000000, 2000000, 1000000));
  assert.deepEqual(D.nudgeBounds(b, 0, -1, true, SIZE), B(1000000, 1000000 - SIZE.h * 0.05, 2000000, 1000000));
  assert.deepEqual(D.growBounds(b, 1, 0, false, SIZE), B(1000000, 1000000, 2000000 + SIZE.w * 0.01, 1000000));
  assert.equal(D.growBounds(B(0, 0, 300000, 300000), -1, -1, true, SIZE).cx, D.MIN_SHAPE_EMU);
  assert.equal(D.geometryWords(B(1097280, 731520, 5943600, 1280160)), 'X 1.2" · Y 0.8" · 6.5" × 1.4"');
  assert.equal(D.geometryWords(B(-10, 0, 0, 0)), 'X 0.0" · Y 0.0" · 0.0" × 0.0"');
  assert.deepEqual(D.freeBox(B(-1219200, 0, 6096000, 3429000), SIZE), { left: -10, top: 0, width: 50, height: 50 });
});

test("PO-2D: a slide dragged in the filmstrip drops at the line nearest the pointer, either way the strip runs", () => {
  const mids = [10, 30, 50, 70];
  assert.equal(D.dropSlot(mids, 5), 0);
  assert.equal(D.dropSlot(mids, 35), 2);
  assert.equal(D.dropSlot(mids, 90), 4);
  assert.equal(D.dropIndex(0, 2, 4), 0);
  assert.equal(D.dropIndex(4, 0, 4), 3);
  assert.equal(D.dropIndex(2, 1, 4), 1, "just after itself: where it was");
  assert.equal(D.dropIndex(1, 1, 4), 1, "just before itself: where it was");
  assert.equal(D.dropIndex(3, 0, 4), 2);
  // A right-to-left strip: centres run down.
  assert.equal(D.dropSlot([70, 50, 30, 10], 75), 0);
  assert.equal(D.dropSlot([70, 50, 30, 10], 5), 4);
  assert.deepEqual(O.moveSlideOps([256, 257, 258, 259], 0, D.dropIndex(3, 0, 4)), [{ op: "pptx_reorder_slides", slide_ids: [257, 258, 256, 259] }]);
});

test("PO-2D: the editor's source keeps the canvas rules", () => {
  const src = SRC("PresentationEditor.tsx");
  const css = SRC("css/deck.css");
  // Pointer Events with capture for shapes, handles and the filmstrip; no HTML5 drag and drop (touch and WebKit).
  assert.ok((src.match(/setPointerCapture\(/g) ?? []).length >= 2);
  assert.match(src, /onPointerDown=\{\(e\) => onShapeDown\(e, h\(\)\)\}/);
  assert.match(src, /onPointerDown=\{\(e\) => onHandleDown\(e, handle\)\}/);
  assert.match(src, /onPointerDown=\{\(e\) => onFilmDown\(e, i\(\)\)\}/);
  assert.doesNotMatch(src, /onDragStart|onDrop=|draggable=\{true\}|dataTransfer/);
  // One staged step on release; Escape drops a gesture with nothing staged.
  assert.match(src, /stage\(g\.kind === "move" \? "Move shape" : "Resize shape", ops\)/);
  assert.match(src, /shapeTransformOps\(g\.slideIndex, g\.slideId, shapeById\(g\.shape\.shape_id, g\.shape\.shape_index\), g\.from, g\.last\)/);
  assert.match(src, /if \(e\.key === "Escape"\) \{[\s\S]*?cancelGesture\(\);/);
  assert.match(src, /const DRAG_PX = 3;/);
  assert.match(src, /const FILM_DRAG_PX = 6;/);
  // Alt holds snapping off.
  assert.match(src, /e\.altKey\s*\?\s*\{ bounds: moveBounds\(g\.from, dx, dy\), guides: NO_GUIDES \}/);
  // Delete, Backspace and arrows never act from a field or the tool row; IME composition is passed over.
  assert.match(src, /el\.tagName === "TEXTAREA" \|\| el\.tagName === "INPUT" \|\| el\.tagName === "SELECT" \|\| el\.isContentEditable/);
  // P2-2: shape keys only on the picked shape's own box (or the editor itself), never another shape, a marker or the slide.
  assert.match(src, /if \(!h \|\| !t \|\| !\(t === rootEl \|\| \(t\.classList\.contains\("dlv-od-hit"\) && t\.dataset\.shape === h\.key\)\)\) return;/);
  assert.doesNotMatch(src, /stageEl\?\.contains\(t\)/);
  assert.ok((src.match(/e\.isComposing \|\| e\.keyCode === 229/g) ?? []).length >= 3);
  // Keyboard and button ways to move and resize.
  // M3: the shape's own words (never the slide's "Move up"), the visible W−/W+/H−/H+ inside each name (WCAG 2.5.3).
  for (const label of ["Move shape left", "Move shape right", "Move shape up", "Move shape down", "W− narrower", "W+ wider", "H− shorter", "H+ taller", "Delete shape", "Edit text"]) assert.ok(src.includes(label), label);
  assert.doesNotMatch(src, /aria-label="(Move (left|right|up|down)|Narrower|Wider|Shorter|Taller)"/);
  // Strips that scroll sideways say so; the inspector bar too, the panel never.
  assert.match(src, /role="toolbar" aria-label="Slide tools" data-scroll-x/);
  assert.match(src, /data-scroll-x=\{across\(\) \? "" : undefined\}/);
  assert.match(src, /data-scroll-x=\{wide\(\) \? undefined : ""\}/);
  // Structured readouts, no prose: a chip for a view-only shape, the geometry in inches.
  assert.match(src, /<span class="dlv-od-chip">Preview only<\/span>/);
  assert.doesNotMatch(src, /Kept as it is|can't be (moved|edited)|is not editable/);
  // Every edit through the session; the engine draws only.
  assert.doesNotMatch(src, /"pptx\.(setText|shapes|slides|undo|redo)"/);
  assert.doesNotMatch(src, /createObjectURL|["']blob:/);
  // The added text box is found by its new id (by position only when it has none).
  assert.match(src, /!beforeIds\.has\(sh\.shape_id\)/);
  // CSS: handles keep a clean dot with a finger-sized reach; 44px controls on a coarse pointer; strips scroll, never wrap down.
  assert.match(css, /\.dlv-od-handle\{[^}]*width:10px;height:10px/);
  assert.match(css, /@media \(pointer:coarse\)\{[\s\S]*\.dlv-od-handle::before\{width:44px;height:44px\}/);
  assert.match(css, /@media \(pointer:coarse\)\{[\s\S]*\.dlv-od-swatch\{width:44px;height:44px\}/);
  assert.match(css, /\.dlv-od-panel\.is-bar\{[^}]*overflow-x:auto;overflow-y:hidden/);
  assert.match(css, /\.dlv-od-hit\.is-selected\.is-movable\{touch-action:none\}/);
  for (const legacy of [/\.sec\b/, /\.pls\b/, /\.dk\b/, /\.sdp\b/]) assert.doesNotMatch(css, legacy);
});

test("PO-2D P2-3: a straight line or connector is on the canvas, as a box thick enough to find", () => {
  // Horizontal (no height) and vertical (no width): 1.5% thick, centred on the line.
  const h = D.canvasHitBox(B(1219200, 3429000, 6096000, 0), SIZE);
  assert.deepEqual(h, { left: 10, top: 49.25, width: 50, height: 1.5 });
  const v = D.canvasHitBox(B(6096000, 685800, 0, 3429000), SIZE);
  assert.deepEqual(v, { left: 49.25, top: 10, width: 1.5, height: 50 });
  // Kept on the slide at its edge; nothing for a point, a negative size or a line off the slide.
  assert.deepEqual(D.canvasHitBox(B(0, 0, 6096000, 0), SIZE), { left: 0, top: 0, width: 50, height: 1.5 });
  assert.deepEqual(D.canvasHitBox(B(0, SIZE.h, 6096000, 0), SIZE), { left: 0, top: 98.5, width: 50, height: 1.5 });
  assert.equal(D.canvasHitBox(B(10, 10, 0, 0), SIZE), null);
  assert.equal(D.canvasHitBox(B(0, -10, 6096000, 0), SIZE), null);
  assert.equal(D.canvasHitBox(B(0, 0, -5, 10), SIZE), null);
  // A box with both sides is the same as hitBox; textShapes keeps hitBox (no lines there).
  assert.deepEqual(D.canvasHitBox(B(0, 0, 6096000, 3429000), SIZE), D.hitBox(B(0, 0, 6096000, 3429000), SIZE));
  const s = slide({ shapes: [shape({ shape_index: 0, shape_id: 4, kind: "connector", has_text_frame: false, text: "", bounds: B(1219200, 3429000, 6096000, 0) }), shape({ shape_index: 1, shape_id: 5, kind: "connector", has_text_frame: false, text: "", bounds: B(6096000, 685800, 0, 3429000) })] });
  const c = D.canvasShapes(s, SIZE, new Set());
  assert.deepEqual(c.map((x) => [x.shape.shape_index, x.transformable, x.styleable, x.deletable]), [[0, true, true, true], [1, true, true, true]]);
  assert.equal(D.textShapes(s, SIZE, new Set()).length, 0);
});

test("PO-2D Step 4: a first pick holds the inspector until the press ends; gestures never outlive their release", () => {
  const src = SRC("PresentationEditor.tsx");
  // P1-1: the inspector waits for the press to end when it was not open; the slide's own click after a press is no deselect.
  assert.match(src, /<Show when=\{!props\.compact && !holdPanel\(\) && selHit\(\)\}>/);
  assert.match(src, /if \(!selHit\(\)\) \{\s*holding = true;\s*setHoldPanel\(true\);/);
  assert.match(src, /onClick=\{onSlideClick\}/);
  assert.match(src, /if \(performance\.now\(\) < pickGuardUntil\) \{/);
  // The movement follows the slide as drawn now.
  assert.match(src, /const rect = slideEl\?\.getBoundingClientRect\(\);\s*const pxW = rect && rect\.width > 0 \? rect\.width : g\.pxW;/);
  // P2-1: a gesture ends before the next begins; a mouse with no button held, a context menu or a lost capture ends it.
  assert.match(src, /const begin = \([^)]*\) => \{\s*\/\/[^\n]*\n\s*cancelGesture\(\);/);
  assert.match(src, /swallowFilmClick = false;\s*\/\/[^\n]*\n\s*endFilm\(\);/);
  assert.ok((src.match(/e\.pointerType === "mouse" && e\.buttons === 0/g) ?? []).length >= 2);
  assert.match(src, /onLostPointerCapture=\{onLostCapture\}/);
  assert.match(src, /onLostPointerCapture=\{onFilmLostCapture\}/);
  assert.match(src, /onContextMenu=\{onContextMenu\}/);
  // M1: only a move swallows its click; the flags a press set are reset after it.
  assert.match(src, /swallowClick = g\.kind === "move";/);
  // M2: colour rows read their colour as an accessor.
  assert.match(src, /colorRow\("Fill", \(\) => look\(\)\.fill,/);
  // M4: the filmstrip drag holds the slide by its id.
  assert.match(src, /slideId: s\.slide_id, startX: e\.clientX/);
  // V4: no handles while a move drags.
  assert.match(src, /<Show when=\{\(!preview\(\) \|\| preview\(\)!\.resizing\) &&/);
  const css = SRC("css/deck.css");
  assert.match(css, /\.dlv-office-deck \.dlv-office-tools>\*\{flex:none;white-space:nowrap\}/);
  assert.match(css, /\.dlv-od-film\[data-scroll-x\]\{scrollbar-width:none\}/);
  assert.match(css, /\.dlv-od-sel\.is-dragging\{outline-style:dashed;/);
  assert.match(css, /\.dlv-od-handle\[data-h=se\]::before\{transform:translate\(calc\(-50% \+ 10px\),calc\(-50% \+ 10px\)\)\}/);
});

test("PO-2D Step 4b: a dragged line keeps its hit thickness; clicks read their own pointer; a press always ends", () => {
  // m5: a line's preview box is as thick as its hit box (unclipped, centred); a box with both sides is freeBox's.
  assert.deepEqual(D.previewBox(B(-1219200, 3429000, 6096000, 0), SIZE), { left: -10, top: 49.25, width: 50, height: 1.5 });
  assert.deepEqual(D.previewBox(B(6096000, 0, 0, 3429000), SIZE), { left: 49.25, top: 0, width: 1.5, height: 50 });
  assert.deepEqual(D.previewBox(B(0, 0, 6096000, 3429000), SIZE), D.freeBox(B(0, 0, 6096000, 3429000), SIZE));
  const src = SRC("PresentationEditor.tsx");
  assert.match(src, /previewBox\(p\.bounds, size\(\)\)/);
  // P2-A: the click flags are read by the click itself (a finger's comes a task later), never reset on a timer.
  assert.match(src, /const fromPointer = e\.detail > 0;/);
  assert.match(src, /const again = fromPointer && downWasPicked;/);
  assert.doesNotMatch(src, /setTimeout\(\(\) => \{\s*swallowClick = false;/);
  // P2-B: a first pick of a text shape keeps the inspector back for a double click.
  assert.match(src, /if \(holding && fromPointer && h\.editable && editable\(\)\) holdFor\(320\);/);
  // m1/m3: a press released anywhere ends (window, once), cleaned up with the editor; Escape and a context menu let go.
  assert.match(src, /window\.addEventListener\("pointerup", onWindowRelease\);/);
  assert.match(src, /onCleanup\(\(\) => \{\s*clearTimeout\(holdTimer\);\s*unwatchRelease\(\);/);
  assert.match(src, /if \(pressing \|\| holding\) \{\s*endPress\(\);\s*releaseHold\(\);/);
  // m4: the slide-click guard is armed only by a held first pick or a drag.
  assert.match(src, /pickGuardUntil = holding \? Number\.POSITIVE_INFINITY : 0;/);
  // m2: the coarse bar keeps one height.
  assert.match(SRC("css/deck.css"), /@media \(pointer:coarse\)\{[\s\S]*\.dlv-od-panel\.is-bar\{min-height:61px\}/);
});

test("PO-2D-F: a blank deck's placeholders come from the engine placed by their layout, so the canvas holds them", async () => {
  const wasm = resolve(HERE, "../src/deliverables/office/wasm");
  const glue = await import(pathToFileURL(resolve(wasm, "pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(wasm, "pill_office_wasm_bg.wasm")) });
  const doc = glue.inspect_document(glue.create_blank("pptx"));
  const s = doc.deck.slides[0];
  assert.deepEqual(
    s.shapes.map((x) => [x.placeholder, x.bounds]),
    [
      ["ctrTitle", { x: 1524000, y: 1122363, cx: 9144000, cy: 2387600 }],
      ["subTitle", { x: 1524000, y: 3602038, cx: 9144000, cy: 1655762 }],
    ],
  );
  assert.deepEqual(doc.deck.warnings, []);
  const c = D.canvasShapes(s, D.slideSize(doc.deck), O.lockedTargets(doc.capabilities));
  assert.deepEqual(c.map((h) => [h.shape.placeholder, h.transformable]), [["ctrTitle", true], ["subTitle", true]]);
});

test("#42861: Arrange is three rails (Position, Size with live W/H, Order) of one width, never loose icons", () => {
  const src = SRC("PresentationEditor.tsx");
  const css = SRC("css/deck.css");
  const at = src.indexOf('<section class="dlv-od-group dlv-od-arrange" aria-label="Arrange">');
  assert.ok(at > 0, "the Arrange section carries its own class");
  const arrange = src.slice(at, src.indexOf("</section>", at));
  // Each part under its own small name (beside the slide), the group named for a screen reader; the names are not read
  // twice.
  for (const part of ["Position", "Size", "Order"]) {
    assert.match(arrange, new RegExp(`<span class="dlv-od-sublabel" aria-hidden="true">\\s*${part}\\s*</span>`), part);
  }
  // Position is physical (left, right, up, down): held left to right, so a right-to-left page never puts "left" on the
  // right. Size and Order turn with the page; the lengths stay isolated below.
  assert.match(arrange, /<div class="dlv-od-seg" dir="ltr" role="group" aria-label="Position">/);
  assert.match(arrange, /<div class="dlv-od-dim-list" role="group" aria-label="Size">/);
  assert.match(arrange, /<div class="dlv-od-seg" role="group" aria-label="Order">/);
  assert.doesNotMatch(arrange, /<div class="dlv-od-(seg|dim-list)" dir="ltr" role="group" aria-label="(Size|Order)">/);
  // The length beside each letter, live (the preview's bounds while dragging), in inches; the steps keep their names.
  assert.match(src, /^\s*inches,$/m);
  // Isolated left to right: a right-to-left page keeps 7.0" (never "7.0).
  assert.match(arrange, /<bdi dir="ltr">\{inches\(b\(\)\.cx\)\}<\/bdi>/);
  assert.match(arrange, /<bdi dir="ltr">\{inches\(b\(\)\.cy\)\}<\/bdi>/);
  assert.equal((arrange.match(/class="dlv-od-dim-v" aria-hidden="true"/g) ?? []).length, 2);
  for (const label of ["Move shape left", "Move shape right", "Move shape up", "Move shape down", "W− narrower", "W+ wider", "H− shorter", "H+ taller"]) assert.ok(arrange.includes(`label="${label}"`), label);
  assert.match(arrange, /<For each=\{Z_ORDERS\}>/);
  // Many picked: Position stays; Size and Order (and their names) go, together.
  const many = arrange.indexOf("<Show when={!many()}>");
  assert.ok(many > arrange.indexOf('aria-label="Position"'), "Position sits outside the one-shape Show");
  assert.ok(many < arrange.search(/<span class="dlv-od-sublabel" aria-hidden="true">\s*Size\s*<\/span>/) && many < arrange.indexOf('aria-label="Order"'), "Size and Order sit inside it");
  // The old unframed row and its rule are gone.
  assert.doesNotMatch(src, /dlv-od-sizes/);
  assert.doesNotMatch(css, /dlv-od-sizes/);
  // CSS: one flat well for all three (the kit's pill, no line round it or between its cells), clipped; a four-cell grid.
  // Each rail's name in the 11px dock token (never a hand-set size or line height over the small one).
  assert.match(css, /\.dlv-od-sublabel\{color:var\(--u-text-2\);font:var\(--u-t-dock\);letter-spacing:\.01em;white-space:nowrap\}/);
  assert.doesNotMatch(css, /\.dlv-od-sublabel\{[^}]*(font-size|line-height|opacity):/);
  assert.match(css, /\.dlv-od-seg,\.dlv-od-dim\{box-sizing:border-box;width:100%;border-radius:var\(--u-r-pill\);background:var\(--dlv-well\);overflow:hidden\}/);
  assert.match(css, /\.dlv-od-seg\{display:grid;grid-template-columns:repeat\(4,minmax\(0,1fr\)\)\}/);
  // A cell fills its column (the surface's fixed icon width let go), a step stays a control's width; a cell's
  // press is a pill inside the well, with nothing drawn between two cells on either rail (Position's run left to right on
  // every page, Order's with the page); a disabled cell fades its glyph; the keys' place is any tool's tone step.
  assert.match(css, /\.dlv-od-seg>\.dlv-tool\.is-icon\{width:auto;min-width:0\}/);
  assert.match(css, /\.dlv-od-dim>\.dlv-tool\.is-icon\{flex:none;width:var\(--u-tap\);min-width:var\(--u-tap\)\}/);
  assert.match(css, /:is\(\.dlv-od-seg,\.dlv-od-dim\)>\.dlv-tool\.is-icon\{min-height:var\(--u-tap\);border-radius:var\(--u-r-pill\)/);
  assert.doesNotMatch(css, /dlv-od-(seg|dim)[^{]*\{[^}]*border-(left|right|inline-start|inline-end):/);
  assert.match(css, /:is\(\.dlv-od-seg,\.dlv-od-dim\)>\.dlv-tool:disabled\{opacity:1\}/);
  assert.match(css, /:is\(\.dlv-od-seg,\.dlv-od-dim\)>\.dlv-tool:disabled>\.ic\{opacity:\.38\}/);
  assert.doesNotMatch(css, /:focus-visible\{[^}]*outline/, "no ring: design/no-focus-outline.css takes every one off");
  assert.match(css, /\.dlv-od-dim-v\{[^}]*font-variant-numeric:tabular-nums/);
  // The sub-labels keep the panel's calibrated secondary colour at full strength (no opacity under AA).
  assert.match(css, /\.dlv-od-sublabel\{color:var\(--u-text-2\);/);
  assert.doesNotMatch(css, /\.dlv-od-sublabel\{[^}]*opacity/);
  // The bar under the slide: one row, no names, each rail as wide as its controls, a control's width per step.
  assert.match(css, /\.is-bar \.dlv-od-sub\{flex-direction:row;align-items:center;gap:8px\}/);
  assert.match(css, /\.is-bar \.dlv-od-sublabel\{display:none\}/);
  assert.match(css, /\.is-bar \.dlv-od-seg\{display:inline-flex;flex:none;width:auto\}/);
  assert.match(css, /\.is-bar \.dlv-od-seg>\.dlv-tool\.is-icon\{width:var\(--u-tap\);min-width:var\(--u-tap\)\}/);
  assert.match(css, /\.is-bar \.dlv-od-dim-list\{flex-direction:row;/);
});

// ---- `#48240` m-a and Step 4b P1-A, driven: a text box or speaker notes closed while their pause-save is still applying
// wait for it, read the slide as it left it, write the words once, and stay a draft until their own stage has landed.

const R = await import("./office-commit-race.mjs");
const CODE = (p) =>
  SRC(p)
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

/** A shape's text as the engine leaves it after one text op, or null where it refuses it. */
function textAfter(text, op) {
  if (op.op === "pptx_replace_shape_text") return text === op.expect_text ? op.new_text : null;
  if (op.op !== "pptx_replace_text_range") throw new Error(`no such op here: ${op.op}`);
  const all = text.split("\n").map((line) => [...line]);
  const to = op.end_paragraph_index ?? op.paragraph_index;
  const at = (paragraph, offset) => all.slice(0, paragraph).reduce((n, line) => n + line.length + 1, 0) + offset;
  const chars = [...text];
  const [start, end] = [at(op.paragraph_index, op.start), at(to, op.end)];
  if (chars.slice(start, end).join("") !== op.expect_text) return null;
  return [...chars.slice(0, start), op.new_text, ...chars.slice(end)].join("");
}

/** One slide's text shape and notes, and the engine's ops on them. */
function deckSession() {
  const deck = { slide_id: 256, slide_index: 0, text: "Plan", notes: "Say hi" };
  const s = R.deferredSession((op) => {
    if (op.op === "pptx_set_speaker_notes") {
      if ((deck.notes ?? "") !== op.expect_text) return false;
      deck.notes = op.new_text;
      return true;
    }
    const text = textAfter(deck.text, op);
    if (text === null) return false;
    deck.text = text;
    return true;
  });
  s.deck = deck;
  return s;
}

/** `PresentationEditor`'s text box and notes, their pause-saves and commits, as its source has them. */
function deckBoxes(s) {
  const flags = [];
  let commitRun = Promise.resolve();
  let editingNow = false;
  let draftNow = "";
  let notesDraft = null;
  const freshSlide = () => s.deck;
  const commits = R.S.commitChain(() => syncDraft());
  function syncDraft() {
    const box = editingNow && draftNow !== D.editorText(s.deck.text);
    const d = notesDraft;
    flags.push(commits.active() || box || (!!d && (s.deck.notes ?? "") !== d.value));
  }
  const textOps = (sl, after) => D.textCommitOps(sl.slide_index, sl.slide_id, { id: 2 }, sl.text, after, undefined);
  const { out, dispose } = R.rooted(() => ({
    boxStage: R.S.idleStage({
      busy: () => false,
      stage: () => {
        if (!editingNow) return null;
        const after = draftNow;
        const run = commitRun
          .catch(() => undefined)
          .then(() => {
            const sl = freshSlide();
            if (!editingNow || after === D.editorText(sl.text)) return;
            return s.stage("Edit text", textOps(sl, after)).then(() => syncDraft());
          });
        commitRun = run;
        return run;
      },
    }),
    notesStage: R.S.idleStage({
      busy: () => false,
      stage: () => {
        const d = notesDraft;
        if (!d) return null;
        const run = commitRun
          .catch(() => undefined)
          .then(() => {
            const sl = freshSlide();
            const value = notesDraft ? notesDraft.value : d.value;
            if ((sl.notes ?? "") === value) return;
            return s.stage("Edit speaker notes", R.O.speakerNotesOps(sl.slide_index, sl.notes ?? "", value)).then(() => syncDraft());
          });
        commitRun = run;
        return run;
      },
    }),
  }));
  const { boxStage, notesStage } = out;
  return {
    flag: () => flags.at(-1),
    dispose,
    type(text) {
      editingNow = true;
      draftNow = text;
      syncDraft();
      boxStage.poke();
    },
    typeNotes(value) {
      notesDraft = { slideId: 256, value };
      syncDraft();
      notesStage.poke();
    },
    pause: async () => (boxStage.now(), notesStage.now(), await R.settle()),
    commit() {
      if (!editingNow) return commitRun;
      boxStage.cancel();
      editingNow = false;
      const after = draftNow;
      commitRun = commits.after(commitRun, () => {
        const sl = freshSlide();
        if (after === D.editorText(sl.text)) return;
        return s.stage("Edit text", textOps(sl, after)).then(() => undefined);
      });
      syncDraft();
      return commitRun;
    },
    commitNotes() {
      const d = notesDraft;
      notesDraft = null;
      notesStage.cancel();
      if (!d) {
        syncDraft();
        return Promise.resolve();
      }
      commitRun = commits.after(commitRun, () => {
        const sl = freshSlide();
        if ((sl.notes ?? "") === d.value) return;
        return s.stage("Edit speaker notes", R.O.speakerNotesOps(sl.slide_index, sl.notes ?? "", d.value)).then(() => undefined);
      });
      syncDraft();
      return commitRun;
    },
  };
}

for (const which of ["text box", "notes"]) {
  test(`P1-A + m-a: the ${which}' commit while its pause-save applies waits, writes once, and stays a draft until it lands`, async () => {
    const s = deckSession();
    const ed = deckBoxes(s);
    const notes = which === "notes";
    const type = (t) => (notes ? ed.typeNotes(t) : ed.type(t));
    const [half, whole, op] = notes ? ["Say hi to", "Say hi to all", "pptx_set_speaker_notes"] : ["Plan Q", "Plan Q4", "pptx_replace_text_range"];
    type(half);
    assert.equal(ed.flag(), true);
    await ed.pause();
    assert.equal(s.staged.length, 1, "the pause's own save, still applying");
    type(whole);
    const done = notes ? ed.commitNotes() : ed.commit();
    await R.settle();
    assert.equal(s.staged.length, 1, "the commit waits for the save before it reads the slide");
    assert.equal(ed.flag(), true, "box closed, words not staged: still a draft (leaving the page asks)");
    await s.land();
    assert.equal(s.staged.length, 2, "then the commit stages");
    const next = s.staged[1].ops[0];
    assert.equal(next.op, op);
    if (notes) assert.deepEqual([next.expect_text, next.new_text], [half, whole], "against the slide as the pause left it");
    else assert.deepEqual([next.start, next.end, next.expect_text, next.new_text], [6, 6, "", "4"], "only what came after the pause's own");
    assert.equal(ed.flag(), true, "its own stage still applying: still a draft");
    await s.land();
    await done;
    assert.equal(ed.flag(), false, "landed: no draft");
    assert.equal(s.refused, 0, "nothing refused");
    assert.equal(notes ? s.deck.notes : s.deck.text, whole, "written exactly once");
    ed.dispose();
  });
}

test("m-a: the editor counts a closed box's commit until it lands, text box and notes, and says so in its draft flag", () => {
  const src = CODE("PresentationEditor.tsx");
  assert.match(src, /const commits = commitChain\(\(\) => syncDraft\(\)\);/);
  assert.match(src, /props\.api\.draft\?\.\(commits\.active\(\) \|\| box \|\|/);
  assert.match(src, /commitRun = commits\.after<void>\(commitRun, \(\) => \{\s*const s = freshSlide\(slideId\);/);
  assert.match(src, /commitRun = commits\s*\.after<void>\(commitRun, \(\) => \{\s*const s = freshSlide\(d\.slideId\);/);
  assert.equal((src.match(/\}\);\s*syncDraft\(\);\s*return commitRun;/g) ?? []).length, 2, "each told after its commit is counted");
  assert.doesNotMatch(src, /const after = draftNow;\s*syncDraft\(\);/);
  assert.doesNotMatch(src, /notesStage\.cancel\(\);\s*syncDraft\(\);/);
});

// ---- `#50404`: a session update that keeps the view (a save landing by itself) never forgets the looks armed here nor
// prunes the held run styles; Undo and Redo still follow every update.

test("#50404: the formats and held-styles effects are keyed on memos of the view; the history still reads every update", () => {
  const src = CODE("PresentationEditor.tsx");
  assert.equal((src.match(/const viewNow = createMemo\(\(\) => props\.api\.view\(\)\);/g) ?? []).length, 1, "one memo of the view");
  assert.match(src, /createEffect\(\s*viewNow,\s*\(\) => \{\s*if \(formatting > 0\) return;\s*setFormats\(\{\}\);/);
  assert.match(src, /const deckSlides = createMemo\(\(\) => viewNow\(\)\.inspection\.deck\?\.slides \?\? \[\]\);\s*createEffect\(\s*deckSlides,\s*\(all\) => \{\s*setPending\(\(m\) => prunePending\(m, all\)\);/);
  assert.doesNotMatch(src, /createEffect\(\s*\(\) => props\.api\.view\(\)/);
  assert.match(src, /const history = createMemo\(\(\) => \{\s*props\.api\.view\(\);\s*const st = props\.api\.session\.state;/, "Undo and Redo follow every update");
});

test("#50404: driven, an unchanged-view update keeps the armed formats and prunes nothing; a new view clears them", () => {
  const { createEffect, createMemo, createRoot, createSignal, flush } = R.solid;
  const v1 = { inspection: { deck: { slides: [slide()] } } };
  const api = R.viewSession(v1);
  let formatting = 0;
  let prunes = 0;
  let unmemoized = 0;
  const history = [];
  let formats;
  let dispose;
  createRoot((d) => {
    dispose = d;
    const [f, setFormats] = createSignal({ "256:2": { b: true } }, { ownedWrite: true });
    formats = f;
    // As `PresentationEditor` has them.
    const viewNow = createMemo(() => api.view());
    createEffect(
      viewNow,
      () => {
        if (formatting > 0) return;
        setFormats({});
      },
      { defer: true },
    );
    const deckSlides = createMemo(() => viewNow().inspection.deck?.slides ?? []);
    createEffect(deckSlides, () => void prunes++, { defer: true });
    const hist = createMemo(() => {
      api.view();
      return { undo: api.live.state.staged > 0, dirty: api.live.dirty };
    });
    createEffect(hist, (h) => void history.push(h));
    // The hazard the memos remove: keyed straight on `view()`, it runs again for an update that kept the view.
    createEffect(
      () => api.view(),
      () => void unmemoized++,
      { defer: true },
    );
  });
  flush();
  api.saved();
  assert.deepEqual(formats(), { "256:2": { b: true } }, "a save landing by itself keeps the look armed for the next words");
  assert.equal(prunes, 0, "and prunes nothing");
  assert.equal(unmemoized, 1, "(an effect keyed straight on the view would have run)");
  assert.deepEqual(history.at(-1), { undo: true, dirty: false }, "the history still follows it");
  api.changed({ inspection: { deck: { slides: [slide({ title: "Changed" })] } } });
  assert.deepEqual(formats(), {}, "a new view (Undo, Redo, another edit) forgets the looks");
  assert.equal(prunes, 1);
  assert.equal(history.length, 3);
  dispose();
});

// ---- `#52765` m1: the slide drawing is handed the memo of the view, so a session update that keeps the view (a save
// landing by itself) never opens the deck in the engine again.

test("m1: createSlideDrawing reads the view through viewNow, declared before it", () => {
  const src = CODE("PresentationEditor.tsx");
  const memo = src.indexOf("const viewNow = createMemo(() => props.api.view());");
  const drawing = src.indexOf("const { slideUrl, drawFailed, thumbs } = createSlideDrawing({");
  assert.ok(memo > 0 && drawing > memo, "the memo is declared before the drawing reads it");
  assert.match(src, /createSlideDrawing\(\{\s*projection,\s*view: viewNow,/);
  assert.doesNotMatch(src, /view: \(\) => props\.api\.view\(\)/);
});

test("m1: driven, an unchanged-view save landing never re-opens the deck; a new view opens it once", async () => {
  const { createMemo, createRoot, flush } = R.solid;
  const [SD] = await loadMany(["deliverables/office/slideDrawing"], {
    "solid-js": `import { createEffect, createSignal, onCleanup, untrack } from ${JSON.stringify(R.SOLID)};`,
    "../../md/imageRef": "const svgUrl = () => '';",
  });
  const viewOf = (b) => ({ bytes: new Uint8Array([b]), inspection: { deck: { slides: [] }, targets: { slides: [] } } });
  const api = R.viewSession(viewOf(1));
  const drawing = (view, opens) =>
    SD.createSlideDrawing({
      // No engine yet: nothing is drawn, only the copies handed to it are counted.
      projection: { client: () => null, version: () => 0, opened: () => null, open: (b) => void opens.push(b[0]) },
      view,
      slides: () => [],
      active: () => 0,
      base: () => "",
      name: () => "deck.pptx",
      compact: () => true,
    });
  const memoOpens = [];
  const rawOpens = [];
  let dispose;
  createRoot((d) => {
    dispose = d;
    // As `PresentationEditor` has it.
    const viewNow = createMemo(() => api.view());
    drawing(viewNow, memoOpens);
    // The hazard the memo removes: handed straight to the drawing, a kept view is opened again.
    drawing(() => api.view(), rawOpens);
  });
  flush();
  assert.deepEqual(memoOpens, [1], "the deck opens once");
  api.saved();
  assert.deepEqual(memoOpens, [1], "a save landing by itself never opens it again");
  assert.deepEqual(rawOpens, [1, 1], "(read straight from the view, it would have)");
  api.changed(viewOf(2));
  assert.deepEqual(memoOpens, [1, 2], "a new view is opened once");
  dispose();
});

// Escape in a slide's text box (itm_01MAP5AB92HABNJ6TWPT471DCC): the words go even once a pause had saved them. The
// editor's own lines run here (its open, commit, pause, Escape and Delete), on a deck of plain text shapes.

const PAUSE = 15;
const settle = (ms = PAUSE * 5) => new Promise((r) => setTimeout(r, ms));

function textBox({ text = "Before", held, refuse = () => false, takes = true } = {}) {
  const shapes = [shape({ shape_id: 7, shape_index: 0, text }), shape({ shape_id: 8, shape_index: 1, text: "Other" })];
  const deck = { slide_id: 256, slide_index: 0, shapes };
  /** What was staged, in order; `gate.held` keeps each on its way until `land`. */
  const staged = [];
  /** The steps done: each one's operations, and the shapes before it (`takes`: whether the session can take them back). */
  const steps = [];
  const takeBack = async (saves) => {
    const tail = steps.slice(-saves.length);
    if (!takes || !saves.length || tail.length !== saves.length || !tail.every((s, i) => s.ops === saves[i])) return false;
    shapes.splice(0, shapes.length, ...tail[0].was);
    steps.length -= saves.length;
    return true;
  };
  const gate = { held: false, waiting: [], land: async () => (gate.waiting.shift()(), await settle(0)) };
  const at = { ref: null };
  const env = {
    props: { api: { busy: () => false, draft: (on) => (env.draftOpen = on), takeBack } },
    draftOpen: false,
    stage: async (label, ops) => {
      if (gate.held) await new Promise((r) => gate.waiting.push(r));
      if (refuse(ops)) return false;
      staged.push(label);
      steps.push({ ops, was: [...shapes] });
      for (const op of ops) {
        const i = shapes.findIndex((s) => s.shape_id === op.shape.id);
        if (op.op === "delete") shapes.splice(i, 1);
        else if (op.op !== "pptx_set_shape_style") {
          const text = textAfter(shapes[i].text, op);
          assert.notEqual(text, null, "written over the words the shape holds");
          shapes[i] = { ...shapes[i], text };
        }
      }
      return true;
    },
    commitChain: Idle.commitChain,
    idleStage: (o) => rooted(() => Idle.idleStage({ ...o, ms: PAUSE })).out,
    untrack: (f) => f(),
    editingNow: false,
    draftNow: "",
    notesDraft: null,
    formatting: 0,
    setEditing: () => undefined,
    setDraft: () => undefined,
    releaseHold: () => undefined,
    cancelGesture: () => undefined,
    editable: () => true,
    pick: (s) => {
      if (env.editingNow) void box.commit();
      at.ref = env.refOf(deck.slide_id, s);
    },
    stageEl: null,
    requestAnimationFrame: () => 0,
    slide: () => deck,
    slides: () => [deck],
    freshSlide: (id) => (id === deck.slide_id ? deck : null),
    sel: () => at.ref,
    selShape: () => shapes.find((s) => s.shape_id === at.ref?.shapeId) ?? null,
    refOf: (slideId, s) => ({ slideId, shapeId: s.shape_id, shapeIndex: s.shape_index }),
    resolveRef: (s, ref) => s.shapes.find((x) => x.shape_id === ref.shapeId) ?? null,
    editorText: D.editorText,
    textCommitOps: D.textCommitOps,
    shapeById: O.shapeById,
    shapeKey: () => "k",
    pendingKeyOf: () => "k",
    pending: () => ({}),
    heldLook: (s) => (s.text === "" ? held : undefined),
    setPending: () => undefined,
    runLook: () => ({}),
    setFormats: () => undefined,
    dropPending: () => undefined,
    multi: () => false,
    can: () => true,
    setSel: () => undefined,
    rootEl: null,
    deleteShapeOps: (_i, _id, sel) => [{ op: "delete", shape: sel }],
  };
  const box = closureOfAll(
    "PresentationEditor.tsx",
    [
      ["const startEdit = (shape: ShapeSummary) => {", "/** Of a style, the parts a shape takes"],
      ["const deleteShape = () => {", "/** Duplicates the slide at"],
      ["const boxStage = idleStage({", "/** The same for speaker notes being typed"],
    ],
    env,
    ["startEdit", "commit", "dropEdit", "syncDraft", "boxStage", "deleteShape"],
  );
  const words = (id = 7) => shapes.find((s) => s.shape_id === id)?.text;
  return {
    box,
    env,
    gate,
    staged,
    words,
    open: (id = 7) => box.startEdit(shapes.find((s) => s.shape_id === id)),
    type: (v) => {
      env.draftNow = v;
      box.syncDraft();
      box.boxStage.poke();
    },
  };
}

for (const takes of [true, false]) test(`Escape after a pause saved puts back what the shape held as its box opened, ${takes ? "its saves undone" : "written back in one step where they can't be"}`, async () => {
  const d = textBox({ text: "Before\r\nit", takes });
  d.open();
  for (const v of ["Before\nit, one", "Before\nit, one two"]) {
    d.type(v);
    await settle();
    assert.equal(D.editorText(d.words()), v, "the pause saved, the box still open");
  }
  assert.equal(d.staged.length, 2);
  d.type("Before\nit, one two three");
  d.box.dropEdit();
  assert.deepEqual([d.env.editingNow, d.env.draftOpen], [false, true], "closed; a draft until what it held is back");
  await d.box.commit();
  assert.equal(d.words(), "Before\r\nit", "a flush waits for it");
  await settle();
  assert.deepEqual([d.words(), d.staged.length, d.env.draftOpen], ["Before\r\nit", takes ? 2 : 3, false]);
});

test("Escape before any pause saved, or with nothing left to put back, stages nothing", async () => {
  const quick = textBox();
  quick.open();
  quick.type("Before, more");
  quick.box.dropEdit();
  assert.equal(quick.env.draftOpen, false);
  await settle();
  assert.deepEqual([quick.words(), quick.staged], ["Before", []]);

  const refused = textBox({ refuse: () => true });
  refused.open();
  refused.type("Refused");
  await settle();
  refused.box.dropEdit();
  await settle();
  assert.deepEqual([refused.words(), refused.staged, refused.env.draftOpen], ["Before", [], false], "the pause's save was refused");

  const held = textBox({ text: "", held: { bold: true } });
  held.open();
  held.type("First");
  await settle();
  assert.deepEqual([held.words(), held.staged, held.env.draftOpen], ["First", ["Edit text"], false], "first words saved by the pause, with the look held for them");
  held.box.dropEdit();
  await settle();
  assert.deepEqual([held.words(), held.staged, held.env.draftOpen], ["", ["Edit text"], false], "and undone");

  // Committed, then opened again with nothing typed: the words kept stay.
  const kept = textBox();
  kept.open();
  kept.type("Kept");
  await settle();
  await kept.box.commit();
  kept.open();
  kept.box.dropEdit();
  await settle();
  assert.deepEqual([kept.words(), kept.staged.length], ["Kept", 1]);
});

test("Escape while the pause's save is still being applied waits for it, then puts the words back", async () => {
  const d = textBox({ takes: false });
  d.gate.held = true;
  d.open();
  d.type("Saving");
  await settle();
  assert.equal(d.gate.waiting.length, 1, "on its way");
  d.box.dropEdit();
  await settle(0);
  assert.equal(d.gate.waiting.length, 1, "never raced");
  await d.gate.land();
  assert.deepEqual([d.words(), d.env.draftOpen, d.gate.waiting.length], ["Saving", true, 1]);
  await d.gate.land();
  await settle(0);
  assert.deepEqual([d.words(), d.staged.length, d.env.draftOpen], ["Before", 2, false]);
});

test("a save still queued behind another box's commit as Escape closes its own never lands", async () => {
  const d = textBox();
  d.gate.held = true;
  d.open(8);
  d.type("Other, more");
  // Straight from one box to the next: the first one's commit is on its way, this one's save (the page hidden) behind it.
  d.open();
  d.type("Dropped");
  const queued = d.box.boxStage.now();
  await settle(0);
  assert.equal(d.gate.waiting.length, 1, "the other box's commit alone is on its way");
  d.box.dropEdit();
  // Only the commit already on its way is held: a save that did land would show, not wait.
  d.gate.held = false;
  await d.gate.land();
  await queued;
  await settle();
  assert.deepEqual([d.words(), d.words(8), d.staged], ["Before", "Other, more", ["Edit text"]]);
});

test("a shape deleted with its box open is not written back first", async () => {
  const d = textBox();
  d.open();
  d.type("Typed");
  await settle();
  d.box.deleteShape();
  await settle();
  assert.deepEqual([d.words(), d.staged], [undefined, ["Edit text", "Delete shape"]]);
  const src = SRC("PresentationEditor.tsx");
  assert.equal(src.match(/if \(editingNow\) dropEdit\(false\);/g)?.length, 2, "one shape's Delete and several's");
  assert.match(src, /if \(e\.key === "Escape"\) \{\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*dropEdit\(\);/);
});
