// Speed (service tier) picks in the unified model picker (Slice 4, Option A): which speeds a model's picker shows (flex
// never), a pick clamped down to what the model offers and never up, the box's room for the speed control (+0px on a
// Standard-only model), the chip (Standard adds nothing), the crowded effort ladder's names, and every screen's wire:
// a thread made or handed off, its next turn's speed as the hub works it out, a role's fallbacks, a queued message's
// target and an ask's model. Standard is the default everywhere; nothing here picks a faster speed on its own.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const P = await load("kit/modelPick");
const C = await load("thread/effortChoice");
const F = await load("settings/effortPick");
const H = await load("thread/handoffHints");
/** The queue chip's words in one line: what changes, then the speed drawn beside it (its harness is its mark). */
const short = (prev, next) => [H.switchChip(prev, next)].flatMap((c) => [c.name, c.speed]).filter(Boolean).join(" · ");
const A = await load("asks/askEdits");

const THREE = ["standard", "fast", "ultrafast"];
const TWO = ["standard", "fast"];
const ROWS = [
  { harness: "codex", harnessName: "Codex", model: "sol", name: "GPT-6 Sol", efforts: ["low", "medium", "high"], speeds: THREE },
  { harness: "claude-code", harnessName: "Claude Code", model: "opus", name: "Opus 5.5", efforts: ["low", "high"], speeds: TWO },
  { harness: "claude-code", harnessName: "Claude Code", model: "haiku", name: "Haiku 5.5", speeds: ["standard"] },
  { harness: "claude-code", harnessName: "Claude Code", model: "quick", name: "Quick", speeds: ["flex", "standard", "fast"] },
  { harness: "pi", harnessName: "Pi", model: "plain", name: "Plain" },
];

test("the speeds a picker shows: Standard, Fast, Ultra Fast in order; flex never; none under two", () => {
  assert.deepEqual(P.visibleSpeeds(THREE), THREE);
  assert.deepEqual(P.visibleSpeeds(["ultrafast", "Fast", "default"]), THREE, "any name, any order: canonical and in order");
  assert.deepEqual(P.visibleSpeeds(["flex", "standard", "fast"]), TWO, "flex is kept by the hub, never shown");
  assert.deepEqual(P.visibleSpeeds(["priority"]), TWO, "Standard is always offered; priority is Fast");
  assert.deepEqual(P.visibleSpeeds(["standard"]), [], "Standard alone: no control");
  assert.deepEqual(P.visibleSpeeds(["flex", "standard"]), [], "flex and Standard: one shown, no control");
  assert.deepEqual(P.visibleSpeeds([]), [], "not known: no control");
  assert.deepEqual(P.visibleSpeeds(undefined), []);
  assert.deepEqual(P.visibleSpeeds(["turbo"]), []);
});

test("a pick is clamped down to what the model offers, never up; Standard and unknown are none (clamp_speed)", () => {
  assert.equal(P.clampSpeed(null, THREE), null);
  assert.equal(P.clampSpeed("standard", THREE), null);
  assert.equal(P.clampSpeed("default", THREE), null);
  assert.equal(P.clampSpeed("ultrafast", THREE), "ultrafast");
  assert.equal(P.clampSpeed("fast", THREE), "fast");
  assert.equal(P.clampSpeed("priority", TWO), "fast");
  assert.equal(P.clampSpeed("ultrafast", TWO), "fast", "down to the fastest offered below");
  assert.equal(P.clampSpeed("fast", ["standard"]), null);
  assert.equal(P.clampSpeed("fast", []), null, "speeds not known: Standard, never faster");
  assert.equal(P.clampSpeed("fast", undefined), null);
  assert.equal(P.clampSpeed("turbo", THREE), null);
  assert.equal(P.clampSpeed("flex", ["flex", "standard"]), "flex", "flex only where asked and offered");
  assert.equal(P.clampSpeed("flex", TWO), null);
  assert.equal(P.clampSpeed("fast", ["flex", "standard"]), null, "flex never stands in for a faster pick");
});

test("a speed as it is said and drawn; Standard is said by naming none", () => {
  assert.equal(P.speedWord("fast"), "Fast");
  assert.equal(P.speedWord("ultrafast"), "Ultra Fast");
  assert.equal(P.speedWord("standard"), "");
  assert.equal(P.speedWord(null), "");
  assert.equal(P.speedWord("flex"), "", "never shown");
  assert.deepEqual([P.speedBolts("fast"), P.speedBolts("ultrafast"), P.speedBolts("standard"), P.speedBolts(null)], [1, 2, 0, 0]);
  assert.deepEqual(P.readValue({ model: "sol", speed: "standard" }), { model: "sol", harness: null, effort: null }, "Standard: no speed");
  assert.deepEqual(P.readValue({ model: "sol", speed: "Priority" }), { model: "sol", harness: null, effort: null, speed: "fast" });
  assert.equal(P.sameValue({ model: "a", harness: null, effort: null }, { model: "a", harness: null, effort: null, speed: "standard" }), true);
  assert.equal(P.sameValue({ model: "a", harness: null, effort: null, speed: "fast" }, { model: "a", harness: null, effort: null }), false);
});

test("a speed goes with the model it was picked for: another model starts at Standard; a harness twin clamps down, never up", () => {
  const was = (model, speed) => ({ model, harness: "codex", effort: null, speed });
  // Another model: Standard, whatever was chosen before (own or inherited).
  assert.deepEqual(P.pickRow(ROWS[1], "high", was("sol", "ultrafast")), { model: "opus", harness: "claude-code", effort: "high" });
  assert.deepEqual(P.pickRow(ROWS[0], null, was("opus", "fast")), { model: "sol", harness: "codex", effort: null });
  assert.deepEqual(P.pickRow(ROWS[1], "high"), { model: "opus", harness: "claude-code", effort: "high" }, "nothing before");
  // The same model again: its speed as far as the row offers it.
  assert.deepEqual(P.pickRow(ROWS[0], null, was("sol", "ultrafast")), { model: "sol", harness: "codex", effort: null, speed: "ultrafast" });
  assert.deepEqual(P.pickRow(ROWS[0], null, was("sol", "fast"), false), { model: "sol", harness: "codex", effort: null }, "a screen with no speed names none");
  // A harness twin: clamped down to what that harness sends for the model, never up.
  const solClaude = { ...ROWS[0], harness: "claude-code" };
  const solPi = { ...ROWS[0], harness: "pi" };
  assert.deepEqual(P.swapHarness(solClaude, "high", "ultrafast"), { model: "sol", harness: "claude-code", effort: "high", speed: "fast" }, "Claude Code: Fast at most");
  assert.deepEqual(P.swapHarness(solPi, "high", "fast"), { model: "sol", harness: "pi", effort: "high" }, "Pi takes no speed: Standard");
  assert.deepEqual(P.swapHarness(ROWS[0], null, null), { model: "sol", harness: "codex", effort: null }, "never upgraded");
  assert.equal(P.speedOn(ROWS[2], "fast"), null, "Standard-only: back to Standard");
  assert.equal(P.speedOn(ROWS[4], "fast"), null, "speeds not known");
});

test("speeds by harness, as the hub sends them (speed_option): Codex every one, Claude Code Fast alone, the rest none", () => {
  assert.deepEqual(P.harnessSpeeds("codex", THREE), THREE);
  assert.deepEqual(P.harnessSpeeds("Codex Security", THREE), THREE);
  assert.deepEqual(P.harnessSpeeds("codex@0.179", TWO), TWO);
  assert.deepEqual(P.harnessSpeeds("claude-code", THREE), TWO, "Claude Code caps at Fast");
  assert.deepEqual(P.harnessSpeeds("Claude Code", TWO), TWO);
  for (const h of ["opencode", "pi", "antigravity", "muse", "", null]) assert.deepEqual(P.harnessSpeeds(h, THREE), [], `${h}: Standard only`);
  assert.deepEqual(P.rowSpeeds({ ...ROWS[1], harness: "opencode" }), [], "Opus under OpenCode: no control");
  assert.deepEqual(P.rowSpeeds({ ...ROWS[0], harness: "claude-code" }), TWO);
  assert.equal(P.dockKind(ROWS, { ...ROWS[1], harness: "pi" }), "base", "efforts alone: today's dock, +0px");
  assert.deepEqual([P.harnessApplies("codex", "ultrafast"), P.harnessApplies("claude-code", "fast"), P.harnessApplies("claude-code", "ultrafast"), P.harnessApplies("pi", "fast"), P.harnessApplies("codex", "standard")], ["ultrafast", "fast", null, null, null]);
});

test("a saved speed shows, and is edited, as its turn runs it (runsAt): the hub's clamp to the model, then its harness", () => {
  const on = (harness, speeds) => ({ ...ROWS[0], harness, speeds });
  for (const [harness, speeds, saved, runs] of [
    ["codex", THREE, "ultrafast", "ultrafast"],
    ["codex", TWO, "ultrafast", "fast"],
    ["codex", ["standard"], "fast", null],
    ["codex", [], "fast", null],
    ["codex", ["flex", ...THREE], "flex", "flex"],
    ["claude-code", THREE, "ultrafast", null],
    ["claude-code", TWO, "ultrafast", "fast"],
    ["claude-code", THREE, "fast", "fast"],
    ["opencode", THREE, "fast", null],
    ["codex", THREE, "standard", null],
  ]) {
    const said = `${harness} ${JSON.stringify(speeds)} ${saved}`;
    assert.equal(P.runsAt(on(harness, speeds), saved), runs, said);
    // The one the composer works out for the thread's next turn: never two answers.
    assert.equal(C.effectiveSpeed({ own: saved, chosen: true, role: null, assistant: null, default: null, model: "sol", speeds, harness }), runs, `${said}: as effectiveSpeed`);
  }
});

test("a press on the speed control: a change, or Standard over a saved speed that is not run (pressedSpeed)", () => {
  assert.equal(P.pressedSpeed("fast", null, null), "fast");
  assert.equal(P.pressedSpeed("standard", "fast", "fast"), null);
  assert.equal(P.pressedSpeed("fast", "fast", "fast"), undefined, "lit already: nothing");
  assert.equal(P.pressedSpeed("standard", null, null), undefined, "lit already: nothing");
  assert.equal(P.pressedSpeed("standard", null, "standard"), undefined, "Standard by name: nothing to clear");
  // Ultra Fast saved under Claude Code, which sends none: Standard is lit, and a press clears what is saved.
  assert.equal(P.pressedSpeed("standard", null, "ultrafast"), null);
  assert.equal(P.pressedSpeed("fast", null, "ultrafast"), "fast");
  // Ultra Fast saved on a model offered at Fast at most: Fast is lit and run.
  assert.equal(P.pressedSpeed("fast", "fast", "ultrafast"), undefined);
});

test("the harness a value is shown under: its own, else its model's first row's; a default saved with none takes the first press", () => {
  const index = P.indexRows([{ ...ROWS[1], speeds: THREE }, { ...ROWS[1], harness: "opencode", speeds: THREE }]);
  assert.equal(P.shownHarness(index, { model: "opus", harness: "opencode", effort: null }), "opencode");
  assert.equal(P.shownHarness(index, { model: "opus", harness: null, effort: null }), "claude-code");
  assert.equal(P.shownHarness(index, { model: "gone", harness: null, effort: null }), null);
  assert.equal(P.shownHarness(index, null), null);
  // Ultra Fast saved with no harness, shown at Standard under Claude Code: Fast pressed is the member's.
  const from = P.shownHarness(index, { model: "opus", harness: null, effort: null, speed: "ultrafast" });
  assert.equal(C.unaskedSpeed("fast", "ultrafast", THREE, "claude-code", from), "fast");
  assert.equal(C.unaskedSpeed(null, "ultrafast", THREE, "claude-code", from), null, "an effort changed there: still none");
});

test("the dock: a speed-capable model opens it; the box keeps +0px on a Standard-only model", () => {
  assert.equal(P.showsDock(ROWS, ROWS[2]), false, "Standard-only, no efforts, one harness: no dock");
  assert.equal(P.showsDock(ROWS, ROWS[3]), true, "speeds alone open it");
  assert.equal(P.showsDock(ROWS, ROWS[3], false), false, "not on a screen with no speed");
  assert.equal(P.anyDock([ROWS[2], ROWS[4]]), false);
  assert.equal(P.anyDock([ROWS[3]]), true);
  assert.equal(P.anyDock([ROWS[3]], false), false);
  assert.equal(P.dockKind(ROWS, ROWS[2]), "none");
  assert.equal(P.dockKind(ROWS, ROWS[0]), "speed");
  assert.equal(P.dockKind(ROWS, ROWS[1]), "speed");
  assert.equal(P.dockKind(ROWS, ROWS[3]), "speedOnly");
  assert.equal(P.dockKind(ROWS, ROWS[0], false), "base", "no speed control: today's dock");
  assert.equal(P.dockKind(ROWS, { ...ROWS[2], efforts: ["low", "high"] }), "base", "efforts on a Standard-only model: today's dock, +0px");
  assert.equal(P.DOCK_ROOM.base, null, "the stylesheet's own 2*tap+33");
  assert.equal(P.DOCK_ROOM.none, "0px");
  assert.equal(P.DOCK_ROOM.speed, "calc(var(--u-tap) * 3 + 41px + var(--u-mp-spd-extra, 0px))");
  assert.equal(P.DOCK_ROOM.speedOnly, "calc(var(--u-tap) * 2 + 23px + var(--u-mp-spd-extra, 0px))");
});

test("the chip: Standard adds nothing; Fast and Ultra Fast are said after the effort", () => {
  const face = (v) => P.chipFace(ROWS, { harness: "codex", effort: "high", ...v });
  assert.deepEqual(face({ model: "sol" }), { row: ROWS[0], name: "GPT-6 Sol", effort: "High", speed: "", source: "", bolts: 0, label: "Model: GPT-6 Sol, High" });
  assert.equal(face({ model: "sol", speed: "ultrafast" }).bolts, 2);
  assert.equal(face({ model: "sol", speed: "standard" }).label, "Model: GPT-6 Sol, High");
  assert.equal(face({ model: "sol", speed: "fast" }).label, "Model: GPT-6 Sol, High, Fast");
  assert.equal(face({ model: "sol", speed: "ultrafast" }).speed, "Ultra Fast");
  assert.equal(face({ model: null, speed: "fast" }).speed, "", "only beside a model");
  // A saved speed the row no longer offers is not said; nor any on a screen that takes none.
  const gone = P.chipFace([{ ...ROWS[0], speeds: [] }], { model: "sol", harness: "codex", effort: null, speed: "fast" });
  assert.deepEqual([gone.speed, gone.bolts], ["", 0], "speeds dropped to none: no bolt");
  const capped = P.chipFace([{ ...ROWS[0], speeds: TWO }], { model: "sol", harness: "codex", effort: null, speed: "ultrafast" });
  assert.deepEqual([capped.speed, capped.bolts], ["Fast", 1], "offered at Fast at most: one bolt (never two bolts and Fast)");
  const unsent = P.chipFace([{ ...ROWS[0], harness: "claude-code" }], { model: "sol", harness: "claude-code", effort: null, speed: "ultrafast" });
  assert.deepEqual([unsent.speed, unsent.bolts], ["", 0], "Claude Code sends no Ultra Fast: its turn runs at Standard, and the chip says so");
  assert.equal(P.chipSpeedWord({ ...ROWS[0], speeds: [] }, { model: "sol", harness: "codex", effort: null, speed: "fast" }), "", "a screen's own chip name says no speed the chip does not show");
  assert.equal(P.chipSpeedWord(ROWS[0], { model: "sol", harness: "codex", effort: null, speed: "ultrafast" }), "Ultra Fast");
  assert.equal(P.chipFace(ROWS, { model: "sol", harness: "codex", effort: null, speed: "fast" }, undefined, undefined, false).speed, "", "no speed taken here");
  assert.equal(P.chipFace(ROWS, { model: "gone", harness: null, effort: null, speed: "fast" }).speed, "Fast", "a model that left the catalogue says what is saved");
});

test("a crowded effort ladder names the chosen stop and its ends first; one with room names every stop", () => {
  // Seven names 60px wide, 46px apart (a 344px popover): only every other one has room.
  const w = Array(7).fill(60);
  const c = [30, 76, 122, 168, 214, 260, 306];
  const on = P.stopNamesShown(w, c, 336, 3);
  assert.equal(on[3], true, "the chosen stop");
  assert.equal(on[0], true, "the low end");
  assert.equal(on[6], true, "the high end");
  // No two shown names come closer than the gap.
  const box = (k) => [Math.max(0, Math.min(336 - w[k], c[k] - w[k] / 2)), Math.max(0, Math.min(336 - w[k], c[k] - w[k] / 2)) + w[k]];
  const shown = on.map((s, k) => (s ? k : -1)).filter((k) => k >= 0);
  for (let i = 1; i < shown.length; i++) assert.ok(box(shown[i])[0] - box(shown[i - 1])[1] >= 8, `${shown[i - 1]}..${shown[i]}`);
  // The chosen stop next to an end: the end yields to it.
  const near = P.stopNamesShown(w, c, 336, 1);
  assert.deepEqual([near[1], near[0]], [true, false]);
  // Four names with room (today's ladders): every one.
  assert.deepEqual(P.stopNamesShown([24, 52, 30, 62], [20, 110, 210, 300], 336, 2), [true, true, true, true]);
  // No stop on (no effort set): the ends first.
  const off = P.stopNamesShown(w, c, 336, -1);
  assert.deepEqual([off[0], off[6]], [true, true]);
});

test("a thread is made at the speed picked, and handed off with it; Standard said only to undo a faster one", () => {
  const c = { model: "sol", harness: "codex", effort: null, place: null };
  assert.deepEqual(C.createdOn({ ...c, speed: "fast" }, true, false), { model: "sol", harness: "codex", speed: "fast" });
  assert.deepEqual(C.createdOn({ ...c, speed: "standard" }, true, false), { model: "sol", harness: "codex" });
  assert.deepEqual(C.createdOn({ ...c, speed: "fast" }, false, false), {}, "nothing picked: nothing sent");
  assert.deepEqual(C.createdOn({ ...c, speed: "fast" }, true, true), {}, "a project's: Hive's");
  // The same model: a speed alone is a handoff; back to Standard is `standard`, never a clear that could inherit.
  assert.deepEqual(C.handoffOf("t", { ...c, speed: "fast" }, c, false), { thread: "t", speed: "fast" });
  assert.deepEqual(C.handoffOf("t", c, { ...c, speed: "fast" }, false), { thread: "t", speed: "standard" });
  assert.equal(C.handoffOf("t", { ...c, speed: "fast" }, { ...c, speed: "Fast" }, false), null);
  // A new model: the speed said only where faster than Standard (left out, the hub clears the thread's own).
  assert.deepEqual(C.handoffOf("t", { ...c, model: "opus", harness: "claude-code", speed: "fast" }, { ...c, speed: "ultrafast" }, false), { thread: "t", model: "opus", harness: "claude-code", speed: "fast" });
  assert.deepEqual(C.handoffOf("t", { ...c, model: "opus", harness: "claude-code" }, { ...c, speed: "fast" }, false), { thread: "t", model: "opus", harness: "claude-code" });
  assert.equal(C.handoffOf("t", { ...c, speed: "fast" }, c, true), null, "a project's: only the place moves");
});

test("the speed a thread's next turn asks, as the hub works it out (turn_speed)", () => {
  const base = { own: null, chosen: false, role: null, fallbacks: [], assistant: null, default: null, model: "sol", speeds: THREE };
  assert.equal(C.effectiveSpeed(base), null, "nothing picked: Standard");
  assert.equal(C.effectiveSpeed({ ...base, own: "ultrafast", speeds: TWO }), "fast", "its own, clamped");
  assert.equal(C.effectiveSpeed({ ...base, own: "standard", role: { model: "sol", speed: "fast" } }), null, "its own Standard owns it");
  assert.equal(C.effectiveSpeed({ ...base, chosen: true, default: { model: "sol", speed: "fast" } }), null, "a model it chose: Standard");
  assert.equal(C.effectiveSpeed({ ...base, role: { model: "sol", speed: "fast" } }), "fast", "its role's, on the role's model");
  assert.equal(C.effectiveSpeed({ ...base, role: { model: "opus", speed: "fast" }, fallbacks: [{ model: "sol", speed: "ultrafast" }] }), "ultrafast", "its role's fallback's");
  assert.equal(C.effectiveSpeed({ ...base, role: { model: "opus", speed: "fast" } }), null, "a role on another model owns no speed here");
  assert.equal(C.effectiveSpeed({ ...base, assistant: { model: "sol", speed: "fast" }, default: { model: "sol", speed: "ultrafast" } }), "fast");
  assert.equal(C.effectiveSpeed({ ...base, default: { model: "sol", speed: "ultrafast" } }), "ultrafast", "the default's, on its model");
  assert.equal(C.effectiveSpeed({ ...base, default: { model: "opus", speed: "fast" } }), null);
  assert.equal(C.effectiveSpeed({ ...base, own: "fast", speeds: [] }), null, "speeds not known: Standard");
  assert.equal(C.effectiveSpeed({ ...base, model: null, own: "fast" }), null);
  // Then as its harness sends it (speed_option).
  assert.equal(C.effectiveSpeed({ ...base, own: "ultrafast", harness: "codex" }), "ultrafast");
  assert.equal(C.effectiveSpeed({ ...base, own: "ultrafast", harness: "claude-code" }), null, "Claude Code sends Fast alone: Ultra Fast runs Standard");
  assert.equal(C.effectiveSpeed({ ...base, own: "fast", harness: "claude-code" }), "fast");
  assert.equal(C.effectiveSpeed({ ...base, own: "fast", harness: "opencode" }), null, "OpenCode takes no speed");
});

test("the default's speed is never written down unasked: only a speed the member picked is said (unaskedSpeed)", () => {
  // The default at Ultra Fast on a 3-tier Codex model: an effort changed there carries it, as shown: none of its own.
  assert.equal(C.unaskedSpeed("ultrafast", "ultrafast", THREE, "codex"), null);
  // Its Claude Code twin: the clamp carries Fast, still the default's: none.
  assert.equal(C.unaskedSpeed("fast", "ultrafast", THREE, "claude-code"), null);
  // The member picks Fast where the default is Ultra Fast: theirs.
  assert.equal(C.unaskedSpeed("fast", "ultrafast", THREE, "codex"), "fast");
  // Nothing shown (the default at Standard, or the Assistant's own): the pick stands.
  assert.equal(C.unaskedSpeed("fast", null, THREE, "codex"), "fast");
  assert.equal(C.unaskedSpeed(null, "ultrafast", THREE, "codex"), null);
  assert.equal(C.unaskedSpeed("standard", "fast", TWO, "claude-code"), null);
  // The shown speed itself (a change of place alone) where the model's speeds or its harness are not known here.
  assert.equal(C.unaskedSpeed("fast", "fast", [], "claude-code"), null);
  assert.equal(C.unaskedSpeed("fast", "fast", TWO, null), null);
  assert.equal(C.unaskedSpeed("fast", "fast", TWO, "opencode"), null);
  // A default at Ultra Fast on Claude Code runs (and shows) Standard: Fast pressed there is the member's, at the first press.
  assert.equal(C.unaskedSpeed("fast", "ultrafast", THREE, "claude-code", "claude-code"), "fast");
  // The same default on Codex runs at Ultra Fast: its Claude Code twin still only carries it.
  assert.equal(C.unaskedSpeed("fast", "ultrafast", THREE, "claude-code", "codex"), null);
  // One above what its model is now offered at runs at Fast: an effort changed there only carries it.
  assert.equal(C.unaskedSpeed("fast", "ultrafast", TWO, "codex", "codex"), null);
});

test("a role's fallbacks keep their speeds when one is added or removed, and say them on the wire", () => {
  const was = F.fallbacksOf({ fallbacks: [{ model: "opus", harness: "claude-code", effort: "high", speed: "fast" }, { model: "haiku", speed: "standard" }] });
  assert.deepEqual(was, [
    { model: "opus", harness: "claude-code", effort: "high", speed: "fast" },
    { model: "haiku", harness: null, effort: null },
  ]);
  const add = F.pickFallback(was, null, { model: "sol", harness: "codex", effort: null, speed: "ultrafast" });
  assert.deepEqual(add.next.at(-1), { model: "sol", harness: "codex", effort: null, speed: "ultrafast" });
  assert.deepEqual(F.fallbacksUpdate("rol", add.next).fallbacks, [
    { model: "opus", harness: "claude-code", effort: "high", speed: "fast" },
    { model: "haiku" },
    { model: "sol", harness: "codex", speed: "ultrafast" },
  ]);
  // A model already there, picked anew, keeps its own speed.
  assert.equal(F.pickFallback(was, null, { model: "opus", harness: "claude-code", effort: null, speed: null }).next, null);
  // Its speed changed in the same open picker: that one, at it.
  const s = F.pickFallback(add.next, add.session, { model: "sol", harness: "codex", effort: null, speed: "fast" });
  assert.equal(s.next.at(-1).speed, "fast");
});

test("a queued message's target carries the speed; a new model with none runs at Standard", () => {
  const sol = { harness: "codex", model: "sol", effort: "high" };
  assert.equal(H.sameTarget(sol, { ...sol, speed: "standard" }), true);
  assert.equal(H.sameTarget(sol, { ...sol, speed: "fast" }), false);
  assert.deepEqual(H.targetOf({ execution_target: { speed: "fast" } }), { speed: "fast" });
  assert.deepEqual(H.applied({ ...sol, speed: "fast" }, { model: "opus" }), { harness: "codex", model: "opus", effort: null });
  assert.deepEqual(H.applied(sol, { speed: "ultrafast" }), { ...sol, speed: "ultrafast" });
  assert.deepEqual(H.wireTarget({ ...sol, speed: "fast" }), { ...sol, speed: "fast" });
  assert.deepEqual(H.stampOf({ ...sol, speed: "fast" }, sol, sol), { ...sol, speed: "fast" });
  assert.deepEqual(H.stampOf(sol, sol, { ...sol, speed: "fast" }), { ...sol, speed: "standard" }, "Standard after a faster line: said, never inherited");
  assert.equal(H.targetLabel({ ...sol, speed: "ultrafast" }), "Codex · sol · High · Ultra Fast");
  assert.equal(H.switchLabel({ ...sol, speed: "fast" }, sol), "Switches to Codex · sol · Standard", "only the speed dropped: said");
  assert.equal(short({ ...sol, speed: "fast" }, sol), "Standard");
  assert.equal(H.switchLabel(sol, { ...sol, speed: "fast" }), "Switches to Codex · sol · Fast");
  assert.equal(H.switchLabel({ ...sol, speed: "fast" }, { ...sol, effort: "Low" }), "Switches to Codex · sol · Low · Standard", "an effort changed and the speed dropped: both said");
  assert.equal(short({ ...sol, speed: "fast" }, { ...sol, effort: "Low" }), "Low · Standard", "on a narrow chip too");
  assert.equal(H.switchLabel({ ...sol, speed: "fast" }, { ...sol, effort: null }), "Switches to Codex · sol · Default effort · Standard", "an effort cleared and the speed dropped: both said");
  assert.equal(short({ ...sol, speed: "fast" }, { ...sol, effort: null }), "Default effort · Standard");
  assert.equal(short(sol, { ...sol, speed: "fast" }), "Fast", "only the speed raised: it alone");
  // A harness twin that takes no speed: the drop is said, short and long.
  const twin = { ...sol, harness: "opencode" };
  assert.equal(H.switchLabel({ ...sol, speed: "fast" }, twin), "Switches to OpenCode · sol · Standard");
  assert.equal(short({ ...sol, speed: "fast" }, twin), "OpenCode · Standard", "short: the model, unchanged, gives way to the speed");
  assert.equal(short(sol, twin), "OpenCode", "nothing dropped: nothing said");
  assert.equal(short({ ...sol, speed: "fast" }, { ...twin, harness: "claude-code", speed: "fast" }), "Claude Code", "the speed kept: not a change");
  assert.equal(short({ ...sol, speed: "fast" }, { ...twin, model: "opus" }), "opus", "a new model starts at Standard: not said");
  // A new model at any speed but Standard: said, whatever the one before it ran at (silence is Standard).
  const opus = { harness: "claude-code", model: "opus", effort: "high" };
  for (const before of [null, "fast", "ultrafast"]) {
    const prev = { ...sol, speed: before };
    assert.equal(short(prev, { ...opus, speed: "fast" }), "opus · Fast", `another harness, after ${before}`);
    assert.equal(H.switchLabel(prev, { ...opus, speed: "fast" }), "Switches to Claude Code · opus · Fast", `another harness, after ${before}: the whole switch`);
    assert.equal(short(prev, { ...sol, model: "astra", speed: "fast" }), "astra · Fast", `the same harness, after ${before}`);
    assert.equal(H.switchLabel(prev, { ...sol, model: "astra", speed: "fast" }), "Switches to Codex · astra · Fast");
    assert.equal(short(prev, opus), "opus", `at Standard, after ${before}: not said`);
  }
  // The speed is a part of its own, never cut with the name, drawn with its bolts (Standard has none).
  assert.deepEqual(H.switchChip({ ...sol, speed: "fast" }, { ...opus, speed: "fast" }), { harness: "claude-code", name: "opus", speed: "Fast", bolts: 1 });
  assert.deepEqual(H.switchChip({ ...sol, speed: "fast" }, twin), { harness: "opencode", name: "OpenCode", speed: "Standard", bolts: 0 });
  assert.deepEqual(H.switchChip(sol, { ...sol, speed: "ultrafast" }), { harness: sol.harness, name: "", speed: "Ultra Fast", bolts: 2 });
  // A target that names the harness alone: the speed goes on only where that harness sends it, as the hub keeps it.
  assert.deepEqual(H.applied({ ...sol, speed: "fast" }, { harness: "opencode" }), twin);
  assert.deepEqual(H.applied({ ...sol, speed: "fast" }, { harness: "claude-code" }), { ...twin, harness: "claude-code", speed: "fast" });
  assert.deepEqual(H.applied({ ...sol, speed: "ultrafast" }, { harness: "claude-code" }), { ...twin, harness: "claude-code" });
  assert.deepEqual(H.applied({ ...sol, speed: "ultrafast" }, { harness: "Codex" }), { ...sol, harness: "Codex", speed: "ultrafast" }, "the same harness by another name");
});

test("an ask's model: the asker's suggestion is always Standard; the member's own pick says its speed", () => {
  const part = { spec: { kind: "model", suggested: { model: "sol", harness: "codex", speed: "fast" } } };
  assert.deepEqual(A.suggestedOf(part), { model: "sol", harness: "codex", effort: null });
  assert.deepEqual(A.modelAnswer(part, undefined), { kind: "model", model: { model: "sol", harness: "codex" } });
  assert.deepEqual(A.modelAnswer(part, { model: "sol", harness: "codex", effort: null, speed: "ultrafast" }), { kind: "model", model: { model: "sol", harness: "codex", speed: "ultrafast" } });
  assert.deepEqual(A.pickOf({ model: "sol", speed: "standard" }), { model: "sol", harness: null, effort: null });
  assert.equal(A.modelWords({ model: "sol", effort: "high", speed: "fast" }), "sol, high, Fast");
});

test("a narrow line hides the speed's word and never its bolts: no mark of theirs is a <span>, which is what it hides", () => {
  const src = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), "utf8");
  assert.match(src("design/picker-rows.css"), /> \.u-mp-chip-s > span \{\s*display: none;/);
  const picker = src("kit/ModelPicker.tsx");
  const bolts = picker.slice(picker.indexOf("export function Bolts"), picker.indexOf("\n}\n", picker.indexOf("export function Bolts")));
  assert.equal((bolts.match(/<Ic i="i-bolt"/g) ?? []).length, 3, "one for Fast, two for Ultra Fast");
  assert.doesNotMatch(bolts, /<span/);
});
