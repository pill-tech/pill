// The pure parts of the Deliverables redesign (waves/active #64956): where a note's words are drawn, a file's own glyph
// and whether it has a crop, what a revision changed, a region as a word; and its two gated parts, read as source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const T = await load("deliverables/textMarks");
const L = await load("deliverables/library");
const S = await load("deliverables/surfaceModel");
const N = await load("deliverables/notes/notesModel");

const at = (pieces, p) => (p ? pieces.map((t, i) => (i < p.from.piece || i > p.to.piece ? "" : t.slice(i === p.from.piece ? p.from.at : 0, i === p.to.piece ? p.to.at : undefined))).join("") : null);

test("a note's words are found across the pieces they are drawn in, white space aside", () => {
  const pieces = ["The ", "Gulf", " opens first.", "Each region after it."];
  const run = T.runOf(pieces);
  assert.equal(at(pieces, T.passageIn(run, { exact: "The Gulf opens" })), "The Gulf opens");
  assert.equal(at(pieces, T.passageIn(run, { exact: "first.\nEach region" })), "first.Each region", "a selection breaks a line where a block ends; the drawn words do not");
  assert.equal(T.passageIn(run, { exact: "not here" }), null);
  assert.equal(T.passageIn(run, { exact: "  \n " }), null, "blank words are nowhere");
});

test("every character is told for white space or not as the reader's selection has it", () => {
  const all = Array.from({ length: 0x10000 }, (_, c) => String.fromCharCode(c));
  const run = T.runOf(all);
  const kept = all.flatMap((c, i) => (/\s/.test(c) ? [] : [i]));
  assert.equal(run.text, kept.map((i) => all[i]).join(""));
  assert.deepEqual([...run.piece.slice(0, kept.length)], kept, "each still knows the piece it came from");
});

test("a long document's notes are looked for as its parts arrive, and none is lost while some still are", () => {
  const src = readFileSync(new URL("../src/deliverables/adapters/CodeAndDocsAdapter.tsx", import.meta.url), "utf8");
  assert.match(src, /useTextMarks\(\{[^\n]*\blong, coming: \(\) => parts\(\)\.length > drawnParts\(\)\.length,/);
  assert.match(readFileSync(new URL("../src/deliverables/textMarks.ts", import.meta.url), "utf8"), /if \(m\.gone \|\| !coming\) gone\.push\(m\.note\.id\);/);
});

test("of several copies, the one whose surroundings the note kept; the first where none tells them apart", () => {
  const pieces = ["Total 40, spent. ", "Total 40, left."];
  const run = T.runOf(pieces);
  assert.equal(T.passageIn(run, { exact: "Total 40" }).from.piece, 0);
  assert.equal(T.passageIn(run, { exact: "Total 40", suffix: ", left." }).from.piece, 1);
  assert.equal(T.passageIn(run, { exact: "Total 40", prefix: "spent. " }).from.piece, 1);
});

test("a copy says how much of what the note kept stands around it", () => {
  const run = T.runOf(["Contents", "The orders", "The lamps", "All was well.", "The orders", "Round one."]);
  const on = (sel) => { const p = T.passageIn(run, { exact: "The orders", ...sel }); return [p.from.piece, p.match]; };
  assert.deepEqual(on({ prefix: "All was well.\n", suffix: "\nRound one." }), [4, 1], "its own copy");
  assert.deepEqual(on({}), [1, 1], "nothing kept: the first will do");
  const early = T.passageIn(T.runOf(["Contents", "The orders", "The lamps"]), { exact: "The orders", prefix: "All was well.\n", suffix: "\nRound one." });
  assert.equal(early.from.piece, 1);
  assert.ok(early.match < 0.5, `the contents' copy, its own not there yet: ${early.match}`);
});

test("numbers in the margin keep clear of each other, in order", () => {
  assert.deepEqual(T.spread([10, 12, 80], 24), [10, 34, 80]);
  assert.deepEqual(T.spread([], 24), []);
});

const note = (id, over = {}) => ({ id, selector: { kind: "text", exact: "Total 40" }, body: "b", status: "open", revision: "r1", remap_state: "exact", ...over });
const placed = (notes, viewing) => T.textNotesOn(notes, viewing).map((m) => [m.note.id, m.sel.exact, m.gone]);

test("a mapped note's words are the ones the hub moved it to, on that revision alone", () => {
  const mapped = note("a", { remap_state: "mapped", remapped_revision: "r2", remapped_selector: { kind: "text", exact: "Total 44" } });
  assert.deepEqual(placed([mapped], "r2"), [["a", "Total 44", false]]);
  assert.deepEqual(placed([mapped], "r1"), [["a", "Total 40", false]], "its own revision: its own words");
  assert.deepEqual(placed([mapped], undefined), [["a", "Total 40", false]]);
  const off = note("b", { remap_state: "mapped", remapped_revision: "r2", remapped_selector: { kind: "whole" } });
  assert.deepEqual(placed([off], "r2"), [["b", "Total 40", true]], "moved to no words: listed, never marked");
});

test("a note the hub no longer finds, or finds twice, is listed on any revision but its own, never looked for", () => {
  for (const remap_state of ["orphaned", "ambiguous"]) {
    const n = note("a", { remap_state, remapped_revision: "r2" });
    assert.deepEqual(placed([n], "r2"), [["a", "Total 40", true]], remap_state);
    assert.deepEqual(placed([n], "r3"), [["a", "Total 40", true]], `${remap_state}, a later one`);
    assert.deepEqual(placed([n], "r1"), [["a", "Total 40", false]], `${remap_state}, its own`);
  }
  assert.deepEqual(placed([note("a")], "r2"), [["a", "Total 40", false]], "found unchanged");
  assert.deepEqual(placed([note("a", { selector: { kind: "whole" } })], "r1"), [], "no words of its own");
});

test("one mark for each number, at its first passage; resolved once every note of it is", () => {
  const f = (id, n, top, resolved = false) => ({ id, n, top, resolved });
  assert.deepEqual(T.marksOf([f("b", 1, 40), f("a", 1, 40, true), f("c", 2, 41.4)]), [
    { ids: ["b", "a"], n: 1, top: 40, resolved: false },
    { ids: ["c"], n: 2, top: 64, resolved: false },
  ]);
  assert.deepEqual(T.marksOf([f("a", 1, 9, true), f("b", 1, 9, true)]).map((m) => m.resolved), [true]);
  assert.deepEqual(T.marksOf([]), []);
});

test("a press on a number reaches 44px, or half way to the number beside it", () => {
  const marks = T.marksOf([40, 41, 200].map((top, i) => ({ id: `n${i}`, n: i + 1, top, resolved: false })));
  assert.deepEqual(marks.map((m) => m.top), [40, 64, 200]);
  assert.deepEqual([1, 2, 3].map((n) => T.pressOf(marks, n)), [{ above: 22, below: 12 }, { above: 12, below: 22 }, { above: 22, below: 22 }]);
});

test("a picked passage is in view whole, or from its first line when it is taller; else it goes to the middle of what is seen, or to its top", () => {
  const seen = { top: 50, seen: 296 };
  const at = (top, h = 24) => ({ top, bottom: top + h });
  assert.deepEqual([at(58), at(200), at(314), at(330), at(40), at(600)].map((p) => T.standsIn(p, seen)), [true, true, true, false, false, false]);
  assert.deepEqual([at(58, 400), at(300, 400), at(-40, 400)].map((p) => T.standsIn(p, seen)), [true, false, false], "taller than what is seen");
  assert.equal(T.standsIn(at(58), { top: 50, seen: 0 }), false, "nothing is seen under a whole sheet of Notes");
  // Its middle is 198.
  assert.equal(T.scrollFor(at(600), seen), 612 - 198);
  assert.equal(T.scrollFor(at(-100), seen), -88 - 198, "back up to one above");
  assert.equal(T.scrollFor(at(600, 400), seen), 600 - 58, "from its first line");
  for (const p of [at(600), at(-100), at(600, 400)]) {
    const by = T.scrollFor(p, seen);
    assert.ok(T.standsIn({ top: p.top - by, bottom: p.bottom - by }, seen), "and is in view there");
  }
});

test("a thread's files stand in the order made, by their ids within one millisecond, whatever order they are read in", () => {
  const d = (id, created_at, over = {}) => ({ id, created_at, ...over });
  const all = [d("c", 5), d("a", 5), d("b", 5), d("z", 1), d("x", 2, { archived: true }), d("y", 3, { role: "working_asset" })];
  assert.deepEqual(S.filesInOrder(all).map((x) => x.id), ["z", "a", "b", "c"]);
  assert.deepEqual(S.filesInOrder([...all].reverse()).map((x) => x.id), ["z", "a", "b", "c"]);
});

test("a sound, a film, a model and a deck lead with their own glyph", () => {
  assert.equal(L.glyphFor("take.mp3", "audio/mpeg"), "i-speak");
  assert.equal(L.glyphFor("film.mp4", "video/mp4"), "i-play");
  assert.equal(L.glyphFor("Capsule.glb"), "i-mesh");
  assert.equal(L.glyphFor("Deck.pptx"), "i-rect");
  assert.equal(L.glyphFor("clip", "audio/ogg"), "i-speak", "its type, where its name has no ending");
  assert.equal(L.glyphFor("plan.md"), "i-doc");
  assert.equal(L.glyphFor("Bracket.step", "model/step"), "i-mesh");
  assert.equal(L.glyphFor("Floor plan.dxf", "image/vnd.dxf"), "i-box", "a drawing no browser draws is no picture");
  assert.equal(L.glyphFor("Board deck", "application/octet-stream", { kind: "node", path: "/w/q4.pptx" }), "i-rect", "titled in words: its own file's ending");
  assert.equal(L.glyphFor("Launch archive.pillpack", "application/octet-stream"), "i-box");
});

test("a file has a crop only where something here draws its kind", () => {
  for (const n of ["plan.md", "Q4 budget.xlsx", "deck.pptx", "brief.pdf", "take.mp3", "Capsule.glb", "pricing.ts"]) assert.equal(L.previewable(n), true, n);
  for (const n of ["Press note.rtf", "Launch archive.pillpack"]) assert.equal(L.previewable(n, "application/octet-stream"), false, n);
  assert.equal(L.previewable("Launch plan", "application/octet-stream"), false);
  assert.equal(L.previewable("Launch plan", "application/octet-stream", { kind: "node", path: "/w/plan.pdf" }), true, "titled in words: its own file's ending");
});

test("a revision's row says what it changed: the headline, else the summary", () => {
  const rev = (over) => ({ id: "r", seq: 1, state: "committed", actor: { kind: "hub" }, created_at: 1, summary: "", ...over });
  const rows = S.revisionRows([rev({ id: "a", summary: "long words", change_set_summary: { headline: "Levant to Maghreb" } }), rev({ id: "b", summary: "First cut" }), rev({ id: "c" })], "a", "a");
  assert.deepEqual(rows.map((r) => r.what), ["Levant to Maghreb", "First cut", ""]);
});

test("a region as a word", () => {
  assert.equal(N.regionWord("Box (40%, 30% · 16%×42%)"), "Area");
  assert.equal(N.regionWord("Pin (42%, 68%)"), "Point");
  assert.equal(N.regionWord("Whole image"), "Whole image");
});

const src = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");

test("the slider is gated by its own word: unsaid, Compare's adapter is told of no layout, so it draws as before", () => {
  const surface = src("deliverables/DeliverableSurface.tsx");
  assert.match(surface, /if \(!other \|\| !hasFeature\("deliverable_image_compare_slider"\) \|\| adapter\(\)\.id !== "builtin\.image"\) return false;/);
  assert.match(surface, /compareView=\{offersSlider\(\) \? compareView\(\) : undefined\}/);
  const image = src("deliverables/adapters/ImageAdapter.tsx");
  assert.match(image, /props\.compareView === "slider" && w \? w : null/);
  assert.match(image, /<For each=\{props\.compareView \? \[\] : notes\(\)\}>/, "its pins stand aside only where the slider is offered");
  assert.match(image, /class="dla-under"[^>]*onError=\{\(\) => props\.onCompareViewLost\?\.\(\)\}/, "a side that can't be drawn over the other goes back beside it");
  assert.match(image, /if \(cutting\(\) && over\(\)\) return void cutAt\(e\.clientX\);/, "a drag still held as it goes moves nothing");
  // The older picture lies on a ground of its own: the checkerboard is asked for on both, or its half would hide it.
  const css = src("deliverables/adapters/adapters.css");
  assert.match(css, /\n\.dla-stage\[data-checker\],\.dla-stage\[data-checker\] \.dla-under\{background:repeating-conic-gradient\(/);
});

test("the stepper is gated by its own word: unsaid, nothing of the thread is read for it", () => {
  const page = src("deliverables/DeliverablePage.tsx");
  assert.match(page, /const steps = \(\) => !pop && !props\.page && hasFeature\("deliverable_thread_stepper"\);/);
  assert.match(page, /useThreadDeliverables\(\(\) => \(steps\(\) \? \(from\(\) \?\? thread\(\)\) : null\), \(\) => null, came\?\.files\)/);
});
