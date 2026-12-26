// Cross-harness handoff in the composer and the timeline (NH-4, waves/active #26853): the same model picked in another
// harness is a handoff; a queued message for another harness is never sent now into the running turn; a staged pick
// stamps what is sent next and queues it rather than steering; the queue says where its line switches target; and a
// handoff entry is a seam of its own between turns, settled in place, read whole from an older hub's entry too, folded
// to one line (where it went and how) that opens on one more (where it came from, its counts, the full history kept).

import { test } from "node:test";
import assert from "node:assert/strict";
import { SYNC_FRAMES, load } from "./ts.mjs";

const E = await load("thread/effortChoice");
const Q = await load("thread/queuedSteer");
const H = await load("thread/handoffHints");
/** The queue chip's words in one line: what changes, then the speed drawn beside it (its harness is its mark). */
const short = (prev, next) => [H.switchChip(prev, next)].flatMap((c) => [c.name, c.speed]).filter(Boolean).join(" · ");
const B = await load("thread/blocks", SYNC_FRAMES);

const T = "thr_01M9AX91NZB0A1F9YKNHDAQZE3";
const CC_OPUS = { harness: "claude-code", model: "Opus 5.5", effort: "High" };
const PI_OPUS = { harness: "pi", model: "Opus 5.5", effort: "High" };
const PI_DS = { harness: "pi", model: "DeepSeek v4.1", effort: null };
const choice = (t, place = null) => ({ ...t, place, target: null });

test("the same model in another harness is a handoff that names both", () => {
  assert.deepEqual(E.handoffOf(T, choice(PI_OPUS), choice(CC_OPUS), false), { thread: T, model: "Opus 5.5", harness: "pi" });
  assert.equal(E.handoffOf(T, choice(CC_OPUS), choice(CC_OPUS), false), null, "nothing changed");
  assert.deepEqual(E.handoffOf(T, choice(PI_DS), choice(PI_OPUS), false), { thread: T, model: "DeepSeek v4.1", harness: "pi" }, "a new model says its harness");
});

test("a queued message for another target is never sent now into the running turn (ExecutionTarget::met_by)", () => {
  const RUN = { harness: "claude-code", model: "Opus 5.5", effort: "High" };
  const plain = { id: "q1", text: "also check the lease" };
  const forPi = { id: "q2", text: "carry on in Pi", execution_target: { harness: "pi", model: "Opus 5.5" } };
  const forClaude = { id: "q3", text: "carry on", execution_target: { harness: "Claude Code" } };
  const modelOnly = { id: "q4", text: "on Fable", execution_target: { model: "Fable 5.2" } };
  const effortOnly = { id: "q5", text: "think harder", execution_target: { effort: "max" } };
  const met = { id: "q6", text: "same again", execution_target: { harness: "claude@2.1", model: "Opus 5.5", effort: "high" } };
  const noEffort = { id: "q7", text: "no effort", execution_target: { effort: "" } };
  assert.equal(Q.steerOf(T, plain, RUN)?.name, "thread.steer");
  assert.equal(Q.steerOf(T, forPi, RUN), null, "Pi's waits for its own turn");
  assert.equal(Q.steerOf(T, forPi, null), null, "nor into a turn whose harness is not known");
  assert.equal(Q.steerOf(T, forClaude, RUN)?.name, "thread.steer", "the same harness by its id");
  assert.equal(Q.steerOf(T, modelOnly, RUN), null, "another model waits: a steer would run it on the turn's own");
  assert.equal(Q.steerOf(T, effortOnly, RUN), null, "another effort waits too");
  assert.equal(Q.steerOf(T, met, RUN)?.name, "thread.steer", "a target the turn already meets steers (harness by id, effort in any case)");
  assert.equal(Q.steerOf(T, noEffort, RUN), null, "an empty effort is none, which the turn does not run at");
  assert.equal(Q.steerOf(T, noEffort, { ...RUN, effort: null })?.name, "thread.steer");
  assert.equal(Q.steerOf(T, plain)?.name, "thread.steer", "nothing named: as before");
  assert.equal(Q.metBy(forPi, { harness: "pi", model: "Opus 5.5", effort: null }), true);
  assert.equal(Q.metBy(forClaude, "claude-code"), true, "a turn known by its harness alone meets a harness alone");
  assert.equal(Q.metBy(modelOnly, "claude-code"), false);
});

test("only the member's own words from the app are theirs to steer or retarget", () => {
  assert.equal(Q.memberQueued({ id: "a", text: "x" }), true);
  assert.equal(Q.memberQueued({ id: "a", text: "x", by: { kind: "member", member: "mem_1" } }), true);
  assert.equal(Q.memberQueued({ id: "a", text: "x", via: "whatsapp", via_parts: [{ text: "x" }] }), false, "a joined channel message keeps its parts");
  assert.equal(Q.memberQueued({ id: "a", text: "x", by: { kind: "hub" } }), false);
  assert.equal(Q.ownMessage, undefined, "never the timeline's ownMessage(from, me) by another meaning");
});

test("a queued message is retargeted only once the hub keeps it, and only the member's own", () => {
  const block = 'Look\n\nAttached:\n- The picture “a.heic” (att_1), image/heic, goes with this message.\n\n```pill-attached\n{"v":1,"notes":[],"refs":[],"events":[],"attachments":[]}\n```';
  assert.equal(Q.canRetarget({ id: "q1", text: "x" }), true);
  assert.equal(Q.canRetarget({ id: "q1", text: "x", by: { kind: "member", member: "mem_1" } }), true);
  assert.equal(Q.canRetarget({ id: "q1", text: "x", local: true }), false, "a local row not yet confirmed: a plain chip, never a refusal toast");
  assert.equal(Q.canRetarget({ id: "q1", text: "x", local: false }), true);
  assert.equal(Q.canRetarget({ id: "", text: "x" }), false, "no id to name it by");
  assert.equal(Q.canRetarget({ text: "x" }), false);
  assert.equal(Q.canRetarget({ id: 7, text: "x" }), false);
  assert.equal(Q.canRetarget({ id: "q1", text: "x", via: "telegram" }), false, "a channel's");
  assert.equal(Q.canRetarget({ id: "q1", text: "x", by: { kind: "routine", routine: "rtn_1" } }), false);
  assert.equal(Q.canRetarget({ id: "q1", text: block }), false, "words that hold their block go as they are");
  assert.equal(Q.canRetarget({ id: "q1" }), true, "no words: nothing to carry");
});

test("a staged pick stamps what is sent next, and queues it rather than steering", () => {
  // Nothing staged: nothing stamped, Send steers.
  assert.equal(H.stampOf(null, CC_OPUS, CC_OPUS), null);
  assert.equal(H.steersInto(null, CC_OPUS), true);
  // Staged for Pi while Claude Code runs: stamped, queued.
  assert.deepEqual(H.stampOf(PI_OPUS, CC_OPUS, CC_OPUS), { harness: "pi", model: "Opus 5.5", effort: "High" });
  assert.equal(H.steersInto(PI_OPUS, CC_OPUS), false);
  // Staged back to the running target after the queue switched to Pi: stamped, so it does not inherit Pi.
  assert.deepEqual(H.stampOf(CC_OPUS, CC_OPUS, PI_OPUS), { harness: "claude-code", model: "Opus 5.5", effort: "High" });
  // Staged where both the turn and the queue run: nothing to say.
  assert.equal(H.stampOf(CC_OPUS, CC_OPUS, CC_OPUS), null);
  // A harness named two ways is one harness; an effort in another case the same effort.
  assert.equal(H.sameTarget({ ...CC_OPUS, harness: "Claude Code", effort: "high" }, CC_OPUS), true);
  assert.deepEqual(H.wireTarget(PI_DS), { harness: "pi", model: "DeepSeek v4.1" }, "an unknown half is left out");
  // A pick of no effort after a line that has one says none, never inheriting it.
  assert.deepEqual(H.stampOf({ harness: "claude-code", model: "Haiku 5.5", effort: null }, CC_OPUS, { ...CC_OPUS, effort: "Low" }), { harness: "claude-code", model: "Haiku 5.5", effort: "" });
  assert.deepEqual(H.stampOf(PI_DS, CC_OPUS, { ...CC_OPUS, effort: null }), { harness: "pi", model: "DeepSeek v4.1" }, "none after none: left out");
});

test("the queue says where its line switches target, and nowhere else", () => {
  const items = [
    { id: "a", text: "one" },
    { id: "b", text: "two", execution_target: { harness: "pi", model: "Opus 5.5" } },
    { id: "c", text: "three", execution_target: { harness: "pi", model: "Opus 5.5" } },
    { id: "d", text: "four", execution_target: { harness: "codex", model: "GPT 6.3 Astra", effort: "High" } },
  ];
  const plan = H.queuePlan(CC_OPUS, items);
  assert.deepEqual(
    plan.map((s) => s.switches),
    [false, true, false, true],
  );
  assert.equal(H.switchLabel(plan[1].prev, plan[1].at), "Switches to Pi · Opus 5.5", "the effort kept is not said");
  assert.equal(H.switchLabel(plan[3].prev, plan[3].at), "Switches to Codex · GPT 6.3 Astra", "nor an effort the same as before");
  assert.equal(H.switchLabel(CC_OPUS, { ...CC_OPUS, effort: "max" }), "Switches to Claude Code · Opus 5.5 · Max", "an effort that changes is said");
  // The row's chip says only what changes.
  assert.equal(short(CC_OPUS, { ...CC_OPUS, model: "Sonnet 5.5" }), "Sonnet 5.5");
  assert.equal(short(CC_OPUS, { ...CC_OPUS, model: "Haiku 5.5", effort: "Low" }), "Haiku 5.5 · Low");
  assert.equal(short(CC_OPUS, { ...CC_OPUS, effort: "max" }), "Max");
  assert.equal(short(CC_OPUS, PI_OPUS), "Pi", "the model stays: the harness is the change");
  assert.equal(short(CC_OPUS, PI_DS), "DeepSeek v4.1", "a new model too: the harness is the chip's mark");
  assert.equal(H.switchChip(CC_OPUS, PI_DS).harness, "pi");
  assert.equal(short(CC_OPUS, { ...PI_DS, effort: "Low" }), "DeepSeek v4.1 · Low", "an effort changed with the harness is said too");
  // An effort cleared on the same harness and model: said as the default, never the bare target it already runs.
  const cleared = H.applied(CC_OPUS, { effort: "" });
  assert.deepEqual(cleared, { ...CC_OPUS, effort: null });
  assert.equal(short(CC_OPUS, cleared), "Default effort");
  assert.equal(H.switchLabel(CC_OPUS, cleared), "Switches to Claude Code · Opus 5.5 · Default effort");
  assert.equal(short({ ...CC_OPUS, harness: null }, { ...CC_OPUS, harness: null, effort: null }), "Default effort");
  assert.equal(H.switchLabel({ ...CC_OPUS, harness: null }, { ...CC_OPUS, harness: null, effort: null }), "Switches to Opus 5.5 · Default effort");
  // A new model with no effort: the model is the change, the effort left to the hub, never said as the default.
  const haiku = H.applied(CC_OPUS, { model: "Haiku 5.5" });
  assert.deepEqual(haiku, { ...CC_OPUS, model: "Haiku 5.5", effort: null });
  assert.equal(short(CC_OPUS, haiku), "Haiku 5.5");
  assert.equal(H.switchLabel(CC_OPUS, haiku), "Switches to Claude Code · Haiku 5.5");
  assert.equal(short(CC_OPUS, { ...PI_OPUS, effort: null }), "Pi", "another harness, its effort left to the hub");
  assert.equal(short({ ...CC_OPUS, effort: null }, { ...CC_OPUS, effort: null }), "Claude Code · Opus 5.5", "no effort before: nothing cleared");
  assert.deepEqual(H.tailTarget(CC_OPUS, items), { harness: "codex", model: "GPT 6.3 Astra", effort: "High" });
  // A harness alone keeps the model; a new model with no effort leaves it to the hub.
  assert.deepEqual(H.applied(CC_OPUS, { harness: "pi" }), { harness: "pi", model: "Opus 5.5", effort: "High" });
  assert.deepEqual(H.applied(CC_OPUS, { model: "Fable 5.2" }), { harness: "claude-code", model: "Fable 5.2", effort: null });
  assert.deepEqual(H.queueSwitches(CC_OPUS, items), [null, { harness: "pi", model: "Opus 5.5", effort: "High" }, null, { harness: "codex", model: "GPT 6.3 Astra", effort: "High" }]);
});

test("a retarget an older hub dropped is told apart from one it kept", () => {
  assert.equal(H.targetTook({ harness: "pi", model: "Opus 5.5" }, { harness: "pi", model: "Opus 5.5" }), true);
  assert.equal(H.targetTook(null, { harness: "pi" }), false, "the words kept, the target dropped");
  assert.equal(H.targetTook(null, null), true, "cleared");
  assert.equal(H.targetOf({ execution_target: { harness: " ", model: "" } }), null, "names nothing");
  assert.deepEqual(H.targetOf({ execution_target: { effort: "" } }), { effort: "" }, "an empty effort clears the thread's own");
});

test("a \"Run on\" pick a hub update made stale moves nothing, never clearing the row's target", async () => {
  // Movable, and somewhere else: the pick.
  assert.deepEqual(H.runOnPick(PI_OPUS, CC_OPUS, true), PI_OPUS);
  // The hub moved the row there while the menu was open: nothing left to pick.
  assert.equal(H.runOnPick(PI_OPUS, { harness: "Pi", model: "opus 5.5", effort: "high" }, true), null, "already runs there");
  assert.equal(H.runOnPick(PI_OPUS, CC_OPUS, false), null, "no longer the member's to move");
  assert.equal(H.runOnPick(PI_OPUS, undefined, true), null, "gone from the line");
  assert.equal(H.runOnPick(null, CC_OPUS, true), null, "nothing staged");
  // Both menus' pick goes through the guard: never `retarget(m, pickFor(m))`, which would send a pick of none as a clear.
  const { readFile } = await import("node:fs/promises");
  const src = await readFile(new URL("../src/thread/Composer.tsx", import.meta.url), "utf8");
  assert.doesNotMatch(src, /retarget\(\s*m\(\)\s*,\s*pickFor\(/, "a pick reads its target again and moves only to one");
  assert.match(src, /const t = pickFor\(m\);\s*if \(t\) void retarget\(m, t\);/);
  assert.equal((src.match(/v === "pick"\) pickInto\(m\(\)\)/g) ?? []).length, 2, "the chip's menu and the row's menu");
});

test("token counts and targets are said in the app's own words", () => {
  assert.equal(H.tokens(128_000), "128K");
  assert.equal(H.tokens(1_000_000), "1M");
  assert.equal(H.tokens(1_500_000), "1.5M");
  assert.equal(H.tokens(240_400), "240K");
  assert.equal(H.tokens(999_600), "1M", "never 1000K");
  assert.equal(H.tokens(999_400), "999K");
  // The app's own effort word.
  assert.equal(H.targetLabel({ harness: "codex", model: "GPT 6.3 Astra", effort: "xhigh" }), "Codex · GPT 6.3 Astra · Extra high");
  // A model kept by its id (pill-router names each so) is said in words, as the composer's own chip says it.
  const byId = { harness: "claude-code", model: "claude-opus-5-5", effort: null };
  assert.equal(H.targetLabel(byId), "Claude Code · Claude Opus 5.5");
  assert.equal(H.switchLabel(PI_DS, byId), "Switches to Claude Code · Claude Opus 5.5");
  assert.equal(short(PI_DS, byId), "Claude Opus 5.5");
  assert.equal(H.wireTarget(byId).model, "claude-opus-5-5", "never on the wire");
});

// A transcript as the hub tells it: a turn's start and end, a member's message, the handoff entry (said running, then
// settled under the same block), the reply.
const MEM = { kind: "member", member: "mem_01M9AX91NZB0A1F9YKNHDAQZE9" };
const start = (seq, harness = "claude-code", model = "Opus 5.5") => ({ seq, at: seq, block: 0, turn: { mark: "started", harness, model } });
const end = (seq) => ({ seq, at: seq, block: 0, turn: { mark: "ended", outcome: "completed" } });
const msg = (seq, text) => ({ seq, at: seq, block: seq, entry: { kind: "message", from: MEM, text } });
const say = (seq, text) => ({ seq, at: seq, block: seq, entry: { kind: "text", text } });
const HAND = {
  kind: "handoff",
  from: { kind: "model", model: "Opus 5.5", harness: "claude-code", effort: "high" },
  to: { kind: "model", model: "Opus 5.5", harness: "pi" },
  carried: [],
  left_out: ["older tool output"],
  mode: "verbatim",
  carried_tokens: 412_000,
  target_window: 1_000_000,
  generation: 3,
  to_slot: "fg-3",
};
const hand = (seq, state, more = {}) => ({ seq, at: seq, block: 50, entry: { ...HAND, state, ...more } });

test("a handoff is a seam of its own between turns, never a note inside one", () => {
  const turns = B.read([start(1), msg(2, "plan the migration"), say(3, "Here is the plan."), end(4), start(5, "pi"), msg(6, "now do it in Pi"), hand(7, "running"), say(8, "On it."), end(9)]);
  const kinds = turns.map((t) => t.kind);
  assert.deepEqual(kinds, ["me", "ag", "handoff", "me", "ag"], "drawn before the message its turn took");
  const seam = turns[2];
  assert.equal(seam.state, "running");
  assert.equal(seam.mode, "verbatim");
  assert.equal(seam.carriedTokens, 412_000);
  assert.deepEqual(seam.leftOut, ["older tool output"]);
  assert.deepEqual(seam.from, { kind: "model", model: "Opus 5.5", harness: "claude-code", effort: "high" });
  assert.ok(!turns.some((t) => t.kind === "ag" && t.blocks.some((b) => b.kind === "note")), "no Handed off note");
  assert.ok(B.isSeam(seam));
  assert.deepEqual([...B.taggedModels(turns, turns[4])], [], "a seam tags no one");
});

test("a handoff said again as it settles changes in place, under its first key", () => {
  const base = [start(1), msg(2, "go"), say(3, "ok"), end(4), start(5, "pi"), msg(6, "next"), hand(7, "running")];
  const running = B.read(base).find((t) => t.kind === "handoff");
  for (const state of ["done", "failed"]) {
    const turns = B.read([...base, say(8, "On it."), hand(9, state)]);
    const seams = turns.filter((t) => t.kind === "handoff");
    assert.equal(seams.length, 1, `${state}: drawn once`);
    assert.equal(seams[0].key, running.key, `${state}: the same key`);
    assert.equal(seams[0].state, state);
    assert.equal(turns.indexOf(seams[0]), 2, `${state}: where it was first drawn`);
  }
  // Said again under another block, the same generation is the same seam.
  const moved = B.read([...base, { ...hand(9, "done"), block: 77 }]).filter((t) => t.kind === "handoff");
  assert.equal(moved.length, 1);
  assert.equal(moved[0].state, "done");
});

test("an older hub's handoff entry is read whole, its missing facts unknown", () => {
  const old = { seq: 7, at: 7, block: 51, entry: { kind: "handoff", from: { kind: "model", model: "Sonnet 5.5" }, to: { kind: "model", model: "Opus 5.5" }, state: "done", carried: ["the plan"] } };
  const seam = B.read([start(1), msg(2, "go"), say(3, "ok"), end(4), old]).find((t) => t.kind === "handoff");
  assert.deepEqual(seam.to, { kind: "model", model: "Opus 5.5", harness: null, effort: null });
  assert.equal(seam.mode, null);
  assert.equal(seam.carriedTokens, null);
  assert.equal(seam.generation, null);
  assert.deepEqual(seam.carried, ["the plan"]);
  assert.equal(H.seamLine(seam), "Opus 5.5", "no mode said");
  assert.deepEqual(H.seamDetail(seam), ["From Sonnet 5.5"], "no counts, no history said");
  const place = { ...old, entry: { kind: "handoff", from: { kind: "place", place: "plc_01M9AX91NZB0A1F9YKNHDAQZE1" }, to: { kind: "place", place: "plc_01M9AX91NZB0A1F9YKNHDAQZE2" }, state: "done" } };
  const moved = B.read([place])[0];
  assert.equal(H.seamTarget(moved), "Place move");
  // Its raw ids are never said: each end by the name given, else its kind.
  assert.deepEqual(H.seamDetail(moved), ["From Another place → Another place"]);
  assert.deepEqual(H.seamDetail(moved, { from: { place: "MacBook" }, to: { place: "Home Sandbox" } }), ["From MacBook → Home Sandbox"]);
});

test("the seam folds to one line, where it went and how, and opens on one more", () => {
  const seam = (more) => ({ ...B.handoffOf({ ...HAND, state: "done" }), kind: "handoff", key: "h1", seq: 1, at: 1_797_620_000_000, end: 1, ...more });
  const model = (m, harness = null, effort = null) => ({ kind: "model", model: m, harness, effort });
  // Folded: the destination and one mode word, never a count, never where it came from.
  assert.equal(H.seamLine(seam({})), "Pi Opus 5.5 · Full context");
  assert.equal(H.seamMode(seam({ state: "running" })), "Switching…");
  assert.equal(H.seamMode(seam({ state: "failed" })), "Failed");
  const words = { compacted: "Condensed", pruned: "Pruned", verbatim: "Full context", resumed_delta: "Resumed", in_place: "In place", recovery: "Recovery" };
  for (const [mode, word] of Object.entries(words)) assert.equal(H.seamMode(seam({ mode, carriedTokens: 64_000, targetWindow: 128_000 })), word, mode);
  assert.equal(H.seamMode(seam({ mode: null })), "");
  const condensed = seam({ from: model("GPT 6.3 Astra", "codex"), to: model("DeepSeek v4.1", "pi"), mode: "compacted", carriedTokens: 64_000, targetWindow: 128_000 });
  assert.equal(H.seamLine(condensed), "Pi DeepSeek v4.1 · Condensed");
  assert.equal(H.seamLine(seam({ from: model("Opus 5.5", "pi"), to: model("GPT 6.3 Astra", "codex", "high"), mode: "pruned", carriedTokens: 380_000 })), "Codex GPT 6.3 Astra · Pruned");
  assert.equal(H.seamLine(seam({ from: model("DeepSeek v4.1", "pi"), to: model("Opus 5.5", "claude-code", "high"), mode: "resumed_delta" })), "Claude Code Opus 5.5 · Resumed");
  assert.equal(H.seamLine(seam({ from: model("Fable 5.2", "claude-code"), to: model("GPT 6.3 Astra", "codex"), state: "failed", mode: "verbatim" })), "Codex GPT 6.3 Astra · Failed");
  // The same harness: the model alone; the same model too: its effort, or `Default effort` where it was cleared.
  assert.equal(H.seamLine(seam({ from: model("Opus 5.5", "claude-code", "high"), to: model("Fable 5.2", "claude-code", "high"), mode: "in_place" })), "Fable 5.2 · In place");
  assert.equal(H.seamLine(seam({ from: model("Opus 5.5", "claude-code", "high"), to: model("Opus 5.5", "claude-code", "low"), mode: "in_place" })), "Opus 5.5 · Low · In place");
  assert.equal(H.seamTarget(seam({ from: model("Opus 5.5", "claude-code", "high"), to: model("Opus 5.5", null, null) })), "Opus 5.5 · Default effort");
  assert.equal(H.seamTarget(seam({ from: { kind: "account", account: "acc_x" }, to: { kind: "account", account: "acc_y" } })), "Account switch");
  assert.equal(H.seamTarget(seam({ from: model("Opus 5.5"), to: { kind: "unknown" } })), "Handoff");
  // Opened: where it came from (no middot inside it), the context against the new window, the history where it was cut.
  assert.deepEqual(H.seamDetail(condensed), ["From Codex GPT 6.3 Astra", "64K / 128K", "Full history kept"]);
  assert.deepEqual(H.seamDetail(seam({})), ["From Claude Code Opus 5.5 (High)", "412K / 1M"]);
  assert.deepEqual(H.seamDetail(seam({ mode: "pruned", carriedTokens: 380_000, targetWindow: null })), ["From Claude Code Opus 5.5 (High)", "380K", "Full history kept"]);
  assert.deepEqual(H.seamDetail(seam({ from: { kind: "account", account: "acc_x" }, to: { kind: "account", account: "acc_y" }, mode: null, carriedTokens: null, targetWindow: null }), { from: { account: "Work" }, to: { account: "Personal" } }), ["From Work → Personal"]);
  for (const mode of ["verbatim", "resumed_delta", "in_place", "recovery"]) assert.ok(!H.seamDetail(seam({ mode })).includes("Full history kept"), mode);
  // Tokens, never sentences: no token ends on a stop, and none holds the line's own divider.
  const all = [condensed, seam({}), seam({ mode: "pruned" })].flatMap((t) => [H.seamLine(t), ...H.seamDetail(t)]);
  for (const w of all) assert.ok(!/[.!?]$/.test(w), w);
  for (const t of [condensed, seam({})]) for (const w of H.seamDetail(t)) assert.ok(!w.includes("·"), w);
  // The folded line never says what only the opened one does.
  for (const t of [condensed, seam({}), seam({ mode: "pruned", carriedTokens: 380_000, targetWindow: 400_000 })]) assert.ok(!/Full history kept|\dK|\dM|→|From /.test(H.seamLine(t)), H.seamLine(t));
});

test("whether a send has something to run on goes by where it goes: the running turn, a pick, the queue's end, else the thread's own", () => {
  // The Assistant's thread, its row a copy of a model that cannot run, no default set.
  const gone = { harness: "claude-code", model: "gone", effort: "high", speed: null };
  const works = { harness: "codex", model: "works", effort: null, speed: null };
  const by = { role: null, assistant: false, anything: false, start: true, runsAlone: () => false };
  const runs = (how, o = {}) => H.sendRuns(how, { running: false, staged: null, thread: gone, tail: gone, by, ...o });
  const queued = H.tailTarget(gone, [{ id: "q1", text: "on the other", execution_target: { harness: "codex", model: "works" } }]);
  // A turn runs.
  assert.equal(runs("send", { running: true }), true, "given to the turn that runs");
  assert.equal(runs("queue", { running: true }), false, "Queue is a turn of its own, on the model that is gone");
  const effort = { ...gone, effort: "low" };
  assert.equal(runs("send", { running: true, staged: effort }), false, "another effort is a turn of its own, on the same model");
  assert.equal(runs("queue", { running: true, staged: effort }), false);
  assert.equal(runs("send", { running: true, staged: { ...gone, speed: "fast" } }), false, "as another speed is");
  assert.equal(runs("send", { running: true, staged: works }), true, "a model picked for the next message");
  assert.equal(runs("queue", { running: true, staged: works }), true);
  // It is over.
  assert.equal(runs("send"), false, "nothing else to run on");
  assert.equal(runs("send", { staged: works, tail: queued }), true, "one for a model that works still queued, and still picked");
  assert.equal(runs("send", { tail: queued }), true, "the same after a reload: it goes on where the queue leaves the thread");
  assert.equal(runs("send", { staged: gone, tail: queued }), false, "picked back to the one that is gone");
  assert.equal(runs("send", { staged: { ...gone, harness: "pi" } }), true, "the same model picked in another harness");
  // Any other thread is judged as it was.
  assert.equal(runs("queue", { running: true, by: { ...by, assistant: null } }), true, "a model of its own");
  const bare = { harness: "claude-code", model: null, effort: null };
  assert.equal(runs("queue", { running: true, thread: bare, tail: bare, by: { ...by, assistant: null } }), false, "a harness alone that needs a model");
  assert.equal(runs("send", { running: true, thread: bare, tail: bare, by: { ...by, assistant: null } }), true);
});
