// A thread's effort, as the composer asks the hub for it: a new thread is made on the model, harness and effort the
// member picked (none in a project); a change hands the thread off when its model, its harness, its effort alone, or
// its place changes, and an effort cleared goes back to the model's own default.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const E = await load("thread/effortChoice");
const choice = (model, effort = null, place = null, harness = null) => ({ model, harness, effort, place });

test("a new thread is made on the picked model, harness and effort, and nothing in a project", () => {
  assert.deepEqual(E.createdOn(choice("gemini-4-neon", "xhigh", null, "antigravity"), true, false), { model: "gemini-4-neon", harness: "antigravity", effort: "xhigh" });
  assert.deepEqual(E.createdOn(choice("claude-opus-5-5"), true, false), { model: "claude-opus-5-5" });
  assert.deepEqual(E.createdOn(choice("gpt-6-sol", "high"), false, false), {}, "not picked: the hub's default");
  assert.deepEqual(E.createdOn(choice("gpt-6-sol", "high"), true, true), {}, "a project's discussion runs on Hive's");
});

test("where it runs picked before any model is known: the start model fills in once it is, its speed left out", () => {
  const start = { model: "gemini-4-neon", harness: "antigravity", effort: "high", speed: "fast" };
  const place = { ...choice(null, null, "plc_a"), speed: null };
  assert.deepEqual(E.shownChoice(place, true, false, {}), place, "none known yet");
  const shown = E.shownChoice(place, true, false, start);
  assert.deepEqual(shown, { ...start, place: "plc_a", speed: null });
  assert.deepEqual(E.createdOn(shown, true, false), { model: "gemini-4-neon", harness: "antigravity", effort: "high" }, "sent as shown");
  assert.deepEqual(E.createdOn(place, true, false), {}, "the place alone names nothing to run on");
  assert.equal(E.shownChoice(choice(null), false, false, start).speed, "fast", "nothing picked: as the default runs");
  assert.deepEqual(E.shownChoice(choice("other"), true, false, start), choice("other"), "a picked model stands");
  assert.deepEqual(E.shownChoice(place, true, true, start), place, "a project's runs on Hive's");
});

test("a thread is handed off on a new model, a new effort alone, or a new place", () => {
  const was = choice("gemini-4-neon", "high", "plc_a");
  assert.equal(E.handoffOf("thr_1", was, was, false), null, "nothing changed");
  assert.deepEqual(E.handoffOf("thr_1", choice("gemini-4-neon", "high", "plc_b"), was, false), { thread: "thr_1", place: "plc_b" });
  assert.deepEqual(E.handoffOf("thr_1", choice("other", "low", "plc_b"), was, true), { thread: "thr_1", place: "plc_b" }, "in a project only the place moves");
  assert.equal(E.handoffOf("thr_1", choice("other", "low", "plc_a"), was, true), null);
  assert.equal(E.handoffOf("thr_1", choice("gemini-4-neon", null, "plc_a"), choice("gemini-4-neon", undefined, "plc_a"), false), null, "no effort either way");
});

test("a new model keeps an effort it offers: the effort is left to the hub, not forced", () => {
  const was = choice("gemini-4-neon", "high", "plc_a");
  // The picker kept `high` (the new model offers it): the hub keeps the thread's own.
  assert.deepEqual(E.handoffOf("thr_1", choice("gemini-4-carbon", "high", "plc_a"), was, false), { thread: "thr_1", model: "gemini-4-carbon" });
  assert.deepEqual(E.handoffOf("thr_1", choice("gemini-4-carbon", "HIGH", "plc_a"), was, false), { thread: "thr_1", model: "gemini-4-carbon" }, "the same in another case");
});

test("a new model that drops an effort it does not offer sends no empty effort", () => {
  const was = choice("gemini-4-neon", "xhigh", "plc_a");
  // The picker dropped `xhigh` (carbon tops out at high): left out, the hub drops it, nothing forces "".
  assert.deepEqual(E.handoffOf("thr_1", choice("gemini-4-carbon", null, "plc_a"), was, false), { thread: "thr_1", model: "gemini-4-carbon" });
  // A new effort picked with the new model is said.
  assert.deepEqual(E.handoffOf("thr_1", choice("gemini-4-carbon", "medium", "plc_a"), was, false), { thread: "thr_1", model: "gemini-4-carbon", effort: "medium" });
});

test("on the same model an effort alone is a handoff, and none clears the thread's own", () => {
  const was = choice("gemini-4-neon", "high", "plc_a");
  assert.deepEqual(E.handoffOf("thr_1", choice("gemini-4-neon", "xhigh", "plc_a"), was, false), { thread: "thr_1", effort: "xhigh" });
  assert.deepEqual(E.handoffOf("thr_1", choice("gemini-4-neon", null, "plc_a"), was, false), { thread: "thr_1", effort: "" }, "cleared: it inherits again");
  // An inheriting thread (none of its own, shown its role's) given one of its own.
  assert.deepEqual(E.handoffOf("thr_1", choice("gemini-4-neon", "low", "plc_a"), choice("gemini-4-neon", "medium", "plc_a"), false), { thread: "thr_1", effort: "low" });
});

test("a new model goes with the harness picked for it, whether or not the harness changes", () => {
  // The same harness: said anyway, since another harness may run the new model too and the hub would ask which.
  const was = choice("claude-opus-5-5", "high", "plc_a", "claude-code");
  assert.deepEqual(E.handoffOf("thr_1", choice("claude-sonnet-5-5", "high", "plc_a", "claude-code"), was, false), { thread: "thr_1", model: "claude-sonnet-5-5", harness: "claude-code" });
  // Another harness with it.
  assert.deepEqual(E.handoffOf("thr_1", choice("gemini-4-neon", "xhigh", "plc_a", "antigravity"), was, false), { thread: "thr_1", model: "gemini-4-neon", harness: "antigravity", effort: "xhigh" });
  // No harness picked: left out, as before.
  assert.deepEqual(E.handoffOf("thr_1", choice("claude-sonnet-5-5", "high", "plc_a", null), was, false), { thread: "thr_1", model: "claude-sonnet-5-5" });
});

test("the same model in another harness is a handoff that says both, and keeps the effort", () => {
  const was = choice("claude-sonnet-5-5", "high", "plc_a", "claude-code");
  const moved = E.handoffOf("thr_1", choice("claude-sonnet-5-5", "high", "plc_a", "antigravity"), was, false);
  assert.deepEqual(moved, { thread: "thr_1", model: "claude-sonnet-5-5", harness: "antigravity" });
  assert.equal("effort" in moved, false, "no empty effort: the thread's own stays");
  // With a new effort too, that is said as on the same model.
  assert.deepEqual(E.handoffOf("thr_1", choice("claude-sonnet-5-5", "low", "plc_a", "antigravity"), was, false), { thread: "thr_1", model: "claude-sonnet-5-5", harness: "antigravity", effort: "low" });
  // A thread on no harness yet (none written on its row) given one, on the same model.
  const none = choice("claude-sonnet-5-5", "high", "plc_a", null);
  assert.deepEqual(E.handoffOf("thr_1", choice("claude-sonnet-5-5", "high", "plc_a", "claude-code"), none, false), { thread: "thr_1", model: "claude-sonnet-5-5", harness: "claude-code" });
  // A harness with no model chosen (nothing shown): the harness alone, against the model it runs on.
  assert.deepEqual(E.handoffOf("thr_1", choice(null, null, "plc_a", "opencode"), choice(null, null, "plc_a", null), false), { thread: "thr_1", harness: "opencode" });
});

test("in a project the harness is Hive's too: only the place moves", () => {
  const was = choice("claude-sonnet-5-5", "high", "plc_a", "claude-code");
  assert.equal(E.handoffOf("thr_1", choice("claude-sonnet-5-5", "high", "plc_a", "antigravity"), was, true), null);
  assert.deepEqual(E.handoffOf("thr_1", choice("claude-opus-5-5", "low", "plc_b", "antigravity"), was, true), { thread: "thr_1", place: "plc_b" });
});

test("an effort or a place alone, on the same model and harness, says neither the model nor the harness", () => {
  const was = choice("claude-sonnet-5-5", "high", "plc_a", "claude-code");
  assert.equal(E.handoffOf("thr_1", was, was, false), null, "nothing changed");
  assert.deepEqual(E.handoffOf("thr_1", choice("claude-sonnet-5-5", "xhigh", "plc_a", "claude-code"), was, false), { thread: "thr_1", effort: "xhigh" });
  assert.deepEqual(E.handoffOf("thr_1", choice("claude-sonnet-5-5", null, "plc_a", "claude-code"), was, false), { thread: "thr_1", effort: "" });
  assert.deepEqual(E.handoffOf("thr_1", choice("claude-sonnet-5-5", "high", "plc_b", "claude-code"), was, false), { thread: "thr_1", place: "plc_b" });
  // The picker cleared its harness (a model with none named): no harness move is made of that.
  assert.equal(E.handoffOf("thr_1", choice("claude-sonnet-5-5", "high", "plc_a", null), was, false), null);
});

test("the picker keeps an effort the new model offers, in its spelling", () => {
  assert.equal(E.keptEffort("high", ["low", "medium", "high"]), "high");
  assert.equal(E.keptEffort("XHigh", ["low", "xhigh"]), "xhigh");
  assert.equal(E.keptEffort("xhigh", ["low", "medium", "high"]), null);
  assert.equal(E.keptEffort(null, ["low"]), null);
  assert.equal(E.keptEffort("high", []), null, "a model with no efforts keeps none");
});

test("the effort shown is the one the next turn asks, as the hub works it out", () => {
  const four = ["low", "medium", "high", "xhigh"];
  const at = (model, effort) => ({ model, effort });
  const of = (o) => E.effectiveEffort({ own: null, role: null, assistant: null, default: null, model: "neon", efforts: four, ...o });
  assert.equal(of({ own: "xhigh", role: at("neon", "low") }), "xhigh", "its own first");
  assert.equal(of({ role: at("neon", "medium"), default: at("neon", "low") }), "medium", "then its role's");
  assert.equal(of({ assistant: at("neon", "high"), default: at("neon", "low") }), "high", "then the Assistant's, on the default's model too");
  assert.equal(of({ assistant: at("neon", null), default: at("neon", "low") }), "low", "then the default's");
  assert.equal(of({ default: at("carbon", "low") }), null, "the default's on its model alone");
  assert.equal(of({ own: "max", role: at("neon", "medium") }), "medium", "one the model does not offer is passed over");
  assert.equal(of({ own: "HIGH" }), "high", "in the model's spelling");
  assert.equal(of({ role: at("other", "medium"), efforts: [] }), null, "a model with no list: a role's only on its own model");
  assert.equal(of({ own: "high", efforts: [] }), "high");
  assert.equal(of({ own: "high", model: null }), null);
});

test("on one of its role's fallbacks, the chip shows that fallback's effort, as the hub asks it", () => {
  // As `runner::tests::context_and_opening::a_turn_on_a_fallback_asks_the_fallbacks_effort`.
  const four = ["low", "medium", "high", "xhigh"];
  const role = { model: "gemini-4-neon", effort: "medium" };
  const fallbacks = [
    { model: "gemini-4-carbon", effort: "xhigh" },
    { model: "gemini-4-flint", effort: null },
    { model: "gemini-4-neon", effort: "low" },
  ];
  const of = (o) => E.effectiveEffort({ own: null, role, fallbacks, assistant: null, default: null, model: "gemini-4-carbon", efforts: four, ...o });
  assert.equal(of({}), "xhigh");
  assert.equal(of({ efforts: ["XHigh"] }), "XHigh", "in the model's spelling");
  assert.equal(of({ own: "high" }), "high", "the thread's own first");
  assert.equal(of({ efforts: ["low", "medium"] }), "medium", "not offered: the role's");
  assert.equal(of({ efforts: [] }), "xhigh", "a model with no list: the fallback's stands");
  assert.equal(of({ model: "gemini-4-flint" }), "medium", "a fallback with none: the role's");
  assert.equal(of({ model: "gemini-4-neon" }), "medium", "the role's own model: the role's, never a fallback's of that name");
  assert.equal(of({ fallbacks: undefined }), "medium", "a row with no fallbacks: as before");
});

test("an effort the model does not offer is clamped to the nearest it does, not dropped", () => {
  // As `runner::tests::retry_and_limits::an_effort_the_model_does_not_offer_is_clamped_not_dropped`.
  const three = ["low", "medium", "high"];
  assert.equal(E.clampEffort("max", three), "high");
  assert.equal(E.clampEffort("xhigh", ["Low", "High"]), "High", "in the model's spelling");
  assert.equal(E.clampEffort("medium", ["none", "low", "high", "xhigh", "max"]), "low");
  assert.equal(E.clampEffort("minimal", ["none", "low", "high"]), "low", "never none unasked");
  assert.equal(E.clampEffort("none", ["none", "low"]), "none");
  assert.equal(E.clampEffort("none", three), "low");
  assert.equal(E.clampEffort("minimal", three), "low", "nothing at or below: the lowest above");
  assert.equal(E.clampEffort("minimal", ["high", "max"]), "high");
  assert.equal(E.clampEffort("turbo", three), null, "no known name");
  assert.equal(E.clampEffort("high", ["turbo"]), null, "nothing to clamp to");
  assert.equal(E.clampEffort("high", []), null);
  assert.equal(E.clampEffort(" MAX ", three), "high", "whatever its case and spaces");
  assert.deepEqual(E.EFFORT_ORDER, ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"], "as `catalog::EFFORT_ORDER`");
});

test("the chip shows a clamped effort where the hub clamps one, as `runner::turn_effort`", () => {
  // As `runner::tests::retry_and_limits::a_turns_effort_is_the_threads_then_its_roles_then_the_defaults` and
  // `a_roles_effort_for_the_model_is_clamped_before_the_defaults_is_taken`.
  const four = ["low", "medium", "high", "xhigh"];
  const three = ["low", "medium", "high"];
  const at = (model, effort) => ({ model, effort });
  const on = (model, efforts, o) => E.effectiveEffort({ own: null, role: null, assistant: null, default: null, model, efforts, ...o });

  // The thread's own, not offered: its role's where the model offers it, else clamped.
  assert.equal(on("neon", four, { own: "max", role: at("neon", "medium"), default: at("neon", "low") }), "medium");
  assert.equal(on("neon", four, { own: "max" }), "xhigh", "clamped, not none");

  // A role's effort set for this model is clamped before the default's is taken.
  const role = at("kimi-k3", "max");
  for (const low of ["low", "medium"]) assert.equal(on("kimi-k3", three, { role, default: at("kimi-k3", low) }), "high", `role max, default ${low}`);
  // The Assistant's, set for another model, does not stand in either.
  assert.equal(on("kimi-k3", three, { role, assistant: at("other-model", "medium") }), "high");
  // The thread's own, with no role.
  assert.equal(on("kimi-k3", three, { own: "max", default: at("kimi-k3", "low") }), "high");
  // The Assistant's, set for this model, ahead of the default's.
  assert.equal(on("kimi-k3", three, { assistant: at("kimi-k3", "max"), default: at("kimi-k3", "low") }), "high");
  assert.equal(on("kimi-k3", three, { assistant: at("kimi-k3", "medium"), default: at("kimi-k3", "low") }), "medium", "the Assistant's as named");
  // A role set for another model: the default's as named wins.
  const cross = at("claude", "max");
  assert.equal(on("kimi-k3", three, { role: cross, default: at("kimi-k3", "low") }), "low");
  // With nothing else, that role's is clamped rather than dropped.
  assert.equal(on("kimi-k3", three, { role: cross }), "high");
  // An Assistant's set for another model: likewise, the default's first, then clamped last.
  assert.equal(on("kimi-k3", three, { assistant: at("other-model", "max"), default: at("kimi-k3", "low") }), "low");
  assert.equal(on("kimi-k3", three, { assistant: at("other-model", "max") }), "high");
  // An effort of no known name blocks nothing, and is never clamped.
  assert.equal(on("kimi-k3", three, { own: "turbo", default: at("kimi-k3", "low") }), "low");
  assert.equal(on("kimi-k3", three, { own: "turbo" }), null);
  // A default that itself needs clamping is clamped last.
  assert.equal(on("kimi-k3", three, { default: at("kimi-k3", "max") }), "high");
  // The default's on another model is never looked at, clamped or not.
  assert.equal(on("kimi-k3", three, { default: at("other-model", "max") }), null);
});

test("a role with no model of its own clamps ahead of the default's, as `runner::turn_effort`", () => {
  // As `runner::tests::retry_and_limits::a_roles_effort_with_no_model_of_its_own_is_clamped_before_the_defaults`.
  const three = ["low", "medium", "high"];
  const at = (model, effort) => ({ model, effort });
  const on = (model, efforts, o) => E.effectiveEffort({ own: null, role: null, assistant: null, default: null, model, efforts, ...o });
  for (const unbound of [null, "  "]) {
    const role = at(unbound, "max");
    assert.equal(on("kimi-k3", three, { role, default: at("kimi-k3", "low") }), "high", `model ${JSON.stringify(unbound)}`);
    assert.equal(on("custom", [], { role }), null, `model ${JSON.stringify(unbound)}: no efforts listed`);
    assert.equal(on("custom", [], { role, default: at("custom", "low") }), "low", `model ${JSON.stringify(unbound)}: the default's`);
    // Clamped ahead of the Assistant's, even one the model names.
    assert.equal(on("kimi-k3", three, { role, assistant: at("kimi-k3", "medium") }), "high", `model ${JSON.stringify(unbound)}: the Assistant's`);
    // A fallback on the model comes ahead of the role's: as named, else clamped first.
    assert.equal(on("kimi-k3", three, { role, fallbacks: [at("kimi-k3", "medium")] }), "medium", `model ${JSON.stringify(unbound)}: the fallback's as named`);
    assert.equal(on("kimi-k3", three, { role, fallbacks: [at("kimi-k3", "minimal")] }), "low", `model ${JSON.stringify(unbound)}: the fallback's clamped`);
  }
  // A runtime caller passing no role at all (undefined, not null) is a role-less thread.
  assert.equal(on("kimi-k3", three, { role: undefined, default: at("kimi-k3", "low") }), "low", "role undefined");
  assert.equal(on("kimi-k3", three, { role: at("other", "max"), default: at("kimi-k3", "low") }), "low", "a role bound to another model");
});

test("clamping between efforts of one rank keeps Rust's tie order", () => {
  // `max_by_key` takes the last of equals, `min_by_key` the first.
  assert.equal(E.clampEffort("max", ["high", "High"]), "High");
  assert.equal(E.clampEffort("minimal", ["High", "high"]), "High");
});

test("a clamped effort never goes down to none unasked, and climbs where nothing is at or below", () => {
  const at = (model, effort) => ({ model, effort });
  const on = (efforts, o) => E.effectiveEffort({ own: null, role: null, assistant: null, default: null, model: "neon", efforts, ...o });
  assert.equal(on(["none", "low", "high"], { own: "minimal" }), "low", "none passed over");
  assert.equal(on(["none", "high"], { own: "none" }), "none", "none asked, none offered");
  assert.equal(on(["low", "medium", "high"], { own: "none" }), "low", "none asked, not offered: the lowest above");
  assert.equal(on(["low", "medium", "high"], { role: at("neon", "minimal") }), "low", "nothing at or below: the lowest above");
  assert.equal(on(["none"], { own: "high" }), null, "only none offered: never clamped down to it");
  assert.equal(on(["Low", "High"], { role: at("neon", "XHigh") }), "High", "in the model's spelling");
});

test("on a fallback's model the fallback's effort is clamped before the role's on another model", () => {
  const role = { model: "gemini-4-neon", effort: "medium" };
  const fallbacks = [{ model: "gemini-4-carbon", effort: "xhigh" }];
  const of = (o) => E.effectiveEffort({ own: null, role, fallbacks, assistant: null, default: null, model: "gemini-4-carbon", efforts: ["low", "high"], ...o });
  // The role's `medium` is not offered either, and is set for another model: the fallback's xhigh is clamped.
  assert.equal(of({}), "high");
  // Offered as named, the role's comes first (the first named in the thread's tier).
  assert.equal(of({ efforts: ["low", "medium", "high"] }), "medium");
  // The default's on this model does not stand in for the fallback's clamped.
  assert.equal(of({ default: { model: "gemini-4-carbon", effort: "low" } }), "high");
});

test("a model with no efforts listed: unchanged, nothing is clamped", () => {
  const at = (model, effort) => ({ model, effort });
  const on = (o) => E.effectiveEffort({ own: null, role: null, assistant: null, default: null, model: "custom", efforts: [], ...o });
  assert.equal(on({ own: "max" }), "max", "the thread's own stands");
  assert.equal(on({ role: at("custom", "turbo") }), "turbo", "the role's on its model");
  assert.equal(on({ role: at("other", "high"), assistant: at("other", "high") }), null, "on another model, never");
  assert.equal(on({ assistant: at("custom", "high"), default: at("custom", "low") }), "high");
  assert.equal(on({ default: at("custom", "low") }), "low");
});
