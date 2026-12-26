// The unified model picker's logic (UNIFIED_SPEC 5.4): what a value stands on, the views and their rows, the box's
// size, the dock, the bars and the slider, and the names a screen reader hears. Pure: `kit/modelPick.ts`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const pick = await load("kit/modelPick");

const ROWS = [
  { harness: "claude-code", harnessName: "Claude Code", model: "north-large", name: "north-large", efforts: ["low", "medium", "high", "xhigh"] },
  { harness: "claude-code", harnessName: "Claude Code", model: "north-small", name: "north-small", efforts: [] },
  { harness: "codex", harnessName: "Codex", model: "terra", name: "terra", efforts: ["low", "high"], state: "Limited" },
  { harness: "opencode", harnessName: "OpenCode", model: "north-large", name: "north-large", provider: "OpenRouter", efforts: ["Low", "High"], state: "Sign in again" },
];
const none = () => false;

test("5.4: a value stands on its harness's row, or on the first row of its model when saved with none", () => {
  assert.equal(pick.rowOf(ROWS, { model: "north-large", harness: "opencode", effort: null }), ROWS[3]);
  assert.equal(pick.rowOf(ROWS, { model: "north-large", harness: null, effort: null }), ROWS[0]);
  assert.equal(pick.rowOf(ROWS, { model: "gone", harness: null, effort: null }), null);
  assert.equal(pick.rowOf(ROWS, { model: null, harness: null, effort: null }), null);
  assert.deepEqual(pick.readValue({ model: "", harness: "x" }), { model: null, harness: "x", effort: null });
});

test("5.4: an effort is kept in the new model's own spelling where it is offered, and said with a capital", () => {
  assert.equal(pick.keptEffort("high", ["Low", "High"]), "High");
  assert.equal(pick.keptEffort("xhigh", ["low", "high"]), null);
  assert.equal(pick.keptEffort(null, ["low"]), null);
  assert.equal(pick.effortWord("xhigh"), "Extra high");
  assert.equal(pick.effortWord("medium"), "Medium");
  assert.equal(pick.effortWord(""), "");
  assert.deepEqual(pick.pickRow(ROWS[3], "high"), { model: "north-large", harness: "opencode", effort: "High" });
  assert.deepEqual(pick.pickRow(ROWS[1], "high"), { model: "north-small", harness: "claude-code", effort: null });
});

test("5.4: the view it opens on, the rows each view shows, and the words where none show", () => {
  const favs = new Set([pick.favKey("codex", "terra")]);
  const isFav = (k) => favs.has(k);
  assert.equal(pick.openingView(ROWS, { model: "terra", harness: "codex", effort: null }, isFav), "codex");
  assert.equal(pick.openingView(ROWS, { model: null, harness: null, effort: null }, isFav), pick.FAVS);
  assert.equal(pick.openingView(ROWS, { model: null, harness: null, effort: null }, none), "claude-code");
  assert.deepEqual(pick.shownRows(ROWS, "claude-code", "", none), [ROWS[0], ROWS[1]]);
  assert.deepEqual(pick.shownRows(ROWS, pick.FAVS, "", isFav), [ROWS[2]]);
  // Typing looks at the name only, in any case, across every harness, whatever view is on: as the row says it, or as
  // its harness writes it.
  assert.deepEqual(pick.shownRows(ROWS, "codex", "NORTH-L", none), [ROWS[0], ROWS[3]]);
  assert.deepEqual(pick.shownRows(ROWS, "codex", "north l", none), [ROWS[0], ROWS[3]]);
  assert.deepEqual(pick.shownRows(ROWS, "codex", "codex", none), [], "the harness's name is not searched");
  assert.equal(pick.emptyWords(ROWS, pick.FAVS, ""), "No favourites yet. Star a model to keep it here.");
  assert.equal(pick.emptyWords(ROWS, "codex", " zeta "), "No model called zeta");
  assert.equal(pick.emptyWords([], "codex", ""), "No model to run");
  assert.deepEqual(pick.harnessesOf(ROWS).map((x) => [x.id, x.name]), [["claude-code", "Claude Code"], ["codex", "Codex"], ["opencode", "OpenCode"]]);
});

test("5.4: the box is sized to its longest view, and the dock shows for efforts or a second harness", () => {
  assert.equal(pick.mostRows(ROWS, 0, false), 3, "at least three rows");
  assert.equal(pick.mostRows(ROWS, 5, true), 6);
  assert.equal(pick.anyDock(ROWS), true);
  assert.equal(pick.anyDock([ROWS[1]]), false);
  assert.equal(pick.showsDock(ROWS, ROWS[1]), false, "no efforts, one harness");
  assert.equal(pick.showsDock(ROWS, ROWS[3]), true, "two harnesses run it");
  assert.equal(pick.showsDock(ROWS, null), false);
  assert.deepEqual(pick.twinsOf(ROWS, "north-large"), [ROWS[0], ROWS[3]]);
});

test("UX-37(1): the box takes the height of the view it shows, never the longest harness's with a void under one row", () => {
  assert.equal(pick.viewRows(ROWS, "codex", 0, false), 1, "a one-model harness is one row");
  assert.equal(pick.viewRows(ROWS, "claude-code", 0, false), 2);
  assert.equal(pick.viewRows(ROWS, "codex", 0, true), 2, "and one more for the row that picks no model");
  assert.equal(pick.viewRows(ROWS, pick.FAVS, 3, false), 3, "Favourites: as many rows as stars");
  assert.equal(pick.viewRows(ROWS, pick.FAVS, 0, false), 1, "none starred: a row's room for its empty words");
  assert.equal(pick.viewRows(ROWS, "gone", 0, false), 1);
});

test("5.4: the bars rise from 6 to 14, the slider's stops and fill deepen with the effort", () => {
  assert.deepEqual([0, 1, 2, 3].map((i) => pick.barHeight(i, 4)), [6, 9, 11, 14]);
  assert.equal(pick.barHeight(0, 1), 10);
  const es = ["low", "medium", "high"];
  assert.deepEqual(pick.stopsOf(es), es);
  assert.deepEqual(pick.stopsOf(es, "Default"), [null, ...es]);
  assert.equal(pick.stopIndex(pick.stopsOf(es), es, null), -1, "no effort set: no thumb");
  assert.equal(pick.stopIndex(pick.stopsOf(es, "Default"), es, null), 0);
  assert.equal(pick.stopIndex(pick.stopsOf(es), es, "HIGH"), 2);
  assert.deepEqual(es.map((e) => pick.fillShare(e, es)), [12, 18, 24]);
  assert.equal(pick.fillShare(null, es), 8);
  assert.equal(pick.stopKey("ArrowRight", 1, 2), 2);
  assert.equal(pick.stopKey("ArrowRight", 2, 2), 2);
  assert.equal(pick.stopKey("ArrowLeft", 0, 2), 0);
  assert.equal(pick.stopKey("ArrowRight", -1, 2), 0, "from no effort the first key lands on the first stop");
  assert.equal(pick.stopKey("End", 0, 2), 2);
  assert.equal(pick.stopKey("Tab", 0, 2), null);
  assert.equal(pick.cycleKey("ArrowRight", 2, 3), 0, "the strip's ends wrap");
  assert.equal(pick.cycleKey("ArrowLeft", 0, 3), 2);
  assert.equal(pick.cycleKey("Enter", 0, 3), null);
});

test("5.4: names for a screen reader, the chip's words and the state's colour", () => {
  // A model its harness names by id alone reads in words, as a reply's own head says it; a name already in words stays.
  assert.equal(pick.rowName({ harness: "claude-code", model: "claude-opus-5-6", name: "claude-opus-5-6" }), "Claude Opus 5.6");
  assert.equal(pick.rowName({ harness: "codex", model: "gpt-6.1-sol", name: "GPT-6.1 Sol" }), "GPT-6.1 Sol");
  assert.equal(pick.rowName(ROWS[2]), "terra");
  // Every provider before the slug goes, however many: a router's model reads by its own name.
  assert.equal(pick.rowName({ harness: "opencode", model: "openrouter/x-ai/grok-4", name: "openrouter/x-ai/grok-4" }), "Grok 4");
  assert.equal(pick.rowName({ harness: "opencode", model: "anthropic/claude-opus-5-6", name: "anthropic/claude-opus-5-6" }), "Claude Opus 5.6");
  assert.equal(pick.rowLabel(ROWS[3], true), "North Large, OpenCode, OpenRouter, Sign in again, chosen");
  assert.equal(pick.rowLabel(ROWS[1], false), "North Small, Claude Code");
  assert.equal(pick.stateIsFault("Sign in again"), true);
  assert.equal(pick.stateIsFault("Down"), true);
  assert.equal(pick.stateIsFault("Limited"), false, "Limited passes by itself (ruling 46)");
  assert.equal(pick.stateIsFault(undefined), false);
  const v = { model: "north-large", harness: "claude-code", effort: "xhigh" };
  assert.deepEqual(pick.chipFace(ROWS, v), { row: ROWS[0], name: "North Large", effort: "Extra high", speed: "", source: "", bolts: 0, label: "Model: North Large, Extra high" });
  assert.equal(pick.chipFace(ROWS, { model: null, harness: null, effort: "high" }, "Auto").name, "Auto");
  assert.equal(pick.chipFace(ROWS, { model: null, harness: null, effort: "high" }).effort, "", "the effort shows only beside a model");
  assert.equal(pick.chipFace(ROWS, { model: null, harness: null, effort: null }).name, "Choose a model");
  assert.equal(pick.chipFace(ROWS, { model: "retired-7", harness: null, effort: null }).name, "Retired 7", "a saved model that left the catalogue shows by its id, in words");
  assert.equal(pick.chipFace(ROWS, v, undefined, "Assistant model: north-large").label, "Assistant model: north-large");
  assert.equal(pick.favKey("codex", "terra"), "codex\u0001terra");
  assert.equal(pick.sameValue({ model: "a", harness: "b", effort: "High" }, { model: "a", harness: "b", effort: "high" }), true);
});

test("the list opens with the chosen row in sight: at its top while the row shows there, else whole rows over it", () => {
  assert.equal(pick.openScroll(0, 32, 68), 0, "the first row");
  assert.equal(pick.openScroll(32, 32, 68), 0, "the second of two: whole at the top");
  assert.equal(pick.openScroll(64, 32, 68), 64, "two rows show: the chosen one is the first of them");
  assert.equal(pick.openScroll(320, 32, 164), 256, "five show: two over it, two under");
  assert.equal(pick.openScroll(320, 32, 200), 256, "six show: two over it");
  assert.equal(pick.openScroll(150, 32, 164), 86, "cut by the foot is not in sight");
  assert.equal(pick.openScroll(40, 32, 20), 40, "less room than a row: from its top");
  assert.equal(pick.openScroll(0, 0, 0), 0, "not laid out yet");
  // Near the list's end (`end`, the furthest it scrolls): the last whole row before it, never the first row cut.
  assert.equal(pick.openScroll(384, 32, 244, 208), 192, "a mouse's rows, the last but one chosen");
  assert.equal(pick.openScroll(528, 44, 334, 286), 264, "a finger's");
  assert.equal(pick.openScroll(416, 32, 244, 208), 208, "the last: the end itself, or it would be cut");
  assert.equal(pick.openScroll(320, 32, 164, 1000), 256, "far from the end: as without one");
});
