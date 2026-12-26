// Routines: a same-thread wake's context ceiling (`settings.max_context_tokens`) in the form and on the page, and the
// one line under "Check before each run". The pure rules run here
// (`runs/target`, `runs/words`); what only the form draws is checked in its source. Browser-free: CI's selection runs it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const RUNS = readFileSync(resolve(SRC, "runs/Runs.tsx"), "utf8");
const T = await load("runs/target");
const W = await load("runs/words");

const draft = (over = {}) => ({ ...T.draftOf(null), name: "Inbox watch", says: "Look for new mail.", ...over });
const SAME = { kind: "same_thread" };
const NEW = { kind: "new_thread" };
const turn = (to) => ({ kind: "turn", text: "", to });

test("tokens as typed: digits, grouped digits, K and M; anything else is not a number of tokens", () => {
  for (const [typed, n] of [
    ["80000", 80_000], ["80,000", 80_000], ["80_000", 80_000], ["80K", 80_000], [" 80k ", 80_000], ["1.5M", 1_500_000], ["1.5k", 1_500], ["999", 999],
    // Exact, never a float's multiply (16.1 * 1000 is 16100.000000000002).
    ["16.1K", 16_100], ["2.01K", 2_010], ["2.03K", 2_030], ["4.1M", 4_100_000], ["8.2M", 8_200_000], ["16.4M", 16_400_000], ["1.000k", 1_000], ["1,234,567", 1_234_567],
    // As the page says it.
    ["64,000 tokens", 64_000], ["64K tokens", 64_000], ["64k Tokens", 64_000], ["1 token", 1],
  ]) assert.equal(T.tokensOf(typed), n, typed);
  for (const typed of ["", " ", "K", "-5", "80 000 tokens", "1.0001k", "eighty", "1e5", "1e400", "80,5K", "8,0000", ",80", "80,", "1.5", "0.0000001M", "tokens", "99999999999999999999"]) assert.equal(T.tokensOf(typed), null, typed);
  assert.equal(T.tokensText(80_000), "80K");
  assert.equal(T.tokensText(1_000), "1K");
  assert.equal(T.tokensText(80_500), "80,500");
  assert.equal(T.tokensText(999), "999");
  assert.equal(T.tokensText(1_000_000), "1M");
  assert.equal(T.tokensText(1_500_000), "1.5M");
  assert.equal(T.tokensText(4_100_000), "4.1M");
  assert.equal(T.tokensText(1_050_000), "1050K");
  // What the field shows reads back as the same number.
  for (const n of [1_000, 16_100, 64_500, 999_000, 1_000_000, 1_500_000, 4_100_000, 1_050_000]) assert.equal(T.tokensOf(T.tokensText(n)), n, String(n));
});

test("the field applies only to a wake that keeps one thread", () => {
  assert.equal(T.rotates(draft(), SAME), true);
  assert.equal(T.rotates(draft(), NEW), false);
  assert.equal(T.rotates(draft(), { kind: "thread", thread: "t1" }), false);
  assert.equal(T.rotates(draft(), null), false);
  assert.equal(T.rotates(draft({ wake: false, script: true }), SAME), false, "no wake: nothing rotates");
  assert.equal(T.rotates(draft({ script: true }), SAME), false, "a script's wake on failure goes where the hub says");
});

test("a ceiling below 1,000 or not a number is refused at its field; empty is the default and not refused", () => {
  const said = (d, target) => T.refusals(d, { target }).find((r) => r.field === "maxContext")?.text;
  assert.equal(said(draft({ maxContext: "" }), SAME), undefined);
  assert.equal(said(draft({ maxContext: "64K" }), SAME), undefined);
  assert.equal(said(draft({ maxContext: "1000" }), SAME), undefined, "the hub's least is allowed");
  for (const typed of ["999", "0", "lots", "-1"]) assert.equal(said(draft({ maxContext: typed }), SAME), "Write it in tokens, like 80K. 1,000 at least", typed);
  assert.equal(said(draft({ maxContext: "lots" }), NEW), undefined, "a field not drawn is never refused");
  // Its place in the form's order: under "Goes to" in Wakes, so before the day's limit in Limits (focus goes to it first).
  const order = T.refusals(draft({ perDay: "0", maxContext: "5" }), { target: SAME }).map((r) => r.field);
  assert.deepEqual(order, ["maxContext", "perDay"]);
});

test("the draft to the wire and back: set for a same-thread wake, left out otherwise, other settings kept", () => {
  const was = { ends: { kind: "never" }, look_back: 3_600_000, limits: { per_day: 4 } };
  const set = T.draftArgs(draft({ maxContext: "64K", perDay: "4" }), turn(SAME), was, null);
  assert.equal(set.settings.max_context_tokens, 64_000);
  assert.equal(set.settings.look_back, 3_600_000, "the rest of the settings stay");
  assert.deepEqual(set.settings.limits, { per_day: 4 });
  // Emptied, or moved to a new thread each run, or a script: the routine goes back to the hub's default.
  const kept = { ...was, max_context_tokens: 64_000 };
  assert.equal("max_context_tokens" in T.draftArgs(draft({ maxContext: "" }), turn(SAME), kept, null).settings, false);
  assert.equal("max_context_tokens" in T.draftArgs(draft({ maxContext: "64K" }), turn(NEW), kept, null).settings, false);
  assert.equal("max_context_tokens" in T.draftArgs(draft({ maxContext: "64K", script: true, prog: { ...T.blankProg(), content: "echo" } }), turn(SAME), kept, null).settings, false);
  assert.equal("max_context_tokens" in T.draftArgs(draft({ maxContext: "12" }), turn(SAME), kept, null).settings, false, "a refused value is never sent");
  assert.equal("max_context_tokens" in T.draftArgs(draft({ maxContext: "64K", wake: false }), turn(SAME), kept, null).settings, false, "no wake: no ceiling");
  assert.equal(T.draftArgs(draft({ maxContext: "16.1K" }), turn(SAME), was, null).settings.max_context_tokens, 16_100);
  assert.equal(T.draftArgs(draft({ maxContext: "64,000 tokens" }), turn(SAME), was, null).settings.max_context_tokens, 64_000);
  // A routine's own ceiling reads back as the field shows it.
  const routine = { name: "Inbox watch", when: { kind: "every", interval: 900_000 }, does: { kind: "turn", text: "Look.", to: SAME }, settings: { ends: { kind: "never" }, max_context_tokens: 50_000 } };
  assert.equal(T.draftOf(routine).maxContext, "50K");
  assert.equal(T.draftOf({ ...routine, settings: { ends: { kind: "never" }, max_context_tokens: 64_500 } }).maxContext, "64,500");
  assert.equal(T.draftOf({ ...routine, settings: { ends: { kind: "never" } } }).maxContext, "");
  assert.equal(T.draftOf({ ...routine, settings: { ends: { kind: "never" }, max_context_tokens: 1_500_000 } }).maxContext, "1.5M");
  assert.equal(T.draftOf(null).maxContext, "", "a new routine starts on the default");
});

test("the form draws the field under Goes to, in and out of a project, only while it applies, named as Goes to names it", () => {
  const form = RUNS.slice(RUNS.indexOf("function RoutineForm"), RUNS.indexOf("function Review("));
  const field = (inProject) => new RegExp(`<Show when=\\{rotates\\(d\\(\\), target\\(\\)\\)\\}>\\s*<TextField ctx=\\{ctx\\} fid="maxContext" label=\\{rotateLabel\\(${inProject}\\)\\}[^\\n]*hint=\\{rotateHint\\(${inProject}\\)\\} placeholder="Automatic" narrow \\/>`, "g");
  assert.equal((form.match(field(false)) ?? []).length, 1, "the workspace's wake");
  assert.equal((form.match(field(true)) ?? []).length, 1, "a project's wake");
  // The project's field sits in the project's branch, after its own "Goes to" (which says "The same discussion").
  assert.ok(form.indexOf('fid="goes" label="Goes to"') < form.search(field(true)), "the project's field is in the project's branch");
  assert.equal(T.CONTEXT_DEFAULT, 120_000, "the hub's ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT");
  assert.equal(T.LIMITS.contextTokens, 1_000, "the hub's ROUTINE_MAX_CONTEXT_MIN");
  assert.equal(T.rotateLabel(false), "Clear context\u00a0at", "UX-34: \"at\" held to its word");
  assert.equal(T.rotateLabel(true), "Clear discussion context\u00a0at");
  assert.equal(T.rotateHint(false), "Tokens. Empty is Automatic: up to 120K, or the model's limit if lower.");
  assert.equal(T.rotateHint(true), "Tokens. Empty is Automatic: up to 120K, or the model's limit if lower.");
  // The hint names the default, never the least (a limit is said only in its refusal).
  for (const p of [false, true]) assert.doesNotMatch(T.rotateHint(p), /\b1,?000\b/);
});

test("the page says the ceiling under Wakes for a same-thread wake: its own, or the default", () => {
  const routine = (to, settings, scope = { kind: "workspace" }) => ({ id: "r1", scope, name: "Inbox watch", state: "on", when: { kind: "every", interval: 900_000 }, does: { kind: "turn", text: "Look.", to }, settings, runs: 0 });
  const wakes = (r) => W.pageSections(r, { goesTo: () => "The same thread" })[3];
  const own = wakes(routine(SAME, { ends: { kind: "never" }, max_context_tokens: 64_000 }));
  const labels = own.rows.map((r) => r.label);
  assert.equal(labels[labels.indexOf("Goes to") + 1], "Clear context\u00a0at", "right under Goes to");
  const row = own.rows.find((r) => r.label === "Clear context\u00a0at");
  assert.deepEqual(row.value, { kind: "text", text: "64,000 tokens" });
  assert.equal(row.help, undefined, "UX-34: the label says what passing it does; no caption restates it");
  // Unset: "Automatic" (never a bare "Default", the copy floor), never a number the client can't know (a model with a lower long-context limit lowers it).
  const unset = wakes(routine(SAME, { ends: { kind: "never" } })).rows.find((r) => r.label === "Clear context\u00a0at");
  assert.equal(unset.value.text, "Automatic");
  assert.equal(unset.help, "Up to 120,000 tokens, or the model's limit if lower");
  // In a project it is a discussion, as "Goes to" says "The same discussion".
  const PROJ = { kind: "project", project: "p1" };
  const inProj = wakes(routine(SAME, { ends: { kind: "never" }, max_context_tokens: 64_000 }, PROJ));
  assert.equal(inProj.rows.some((r) => r.label === "Clear context\u00a0at"), false, "a project names its own");
  const pRow = inProj.rows.find((r) => r.label === "Clear discussion context\u00a0at");
  assert.deepEqual(pRow.value, { kind: "text", text: "64,000 tokens" });
  assert.equal(pRow.help, undefined);
  const pUnset = wakes(routine(SAME, { ends: { kind: "never" } }, PROJ)).rows.find((r) => r.label === "Clear discussion context\u00a0at");
  assert.equal(pUnset.value.text, "Automatic");
  assert.equal(pUnset.help, "Up to 120,000 tokens, or the model's limit if lower");
  assert.equal(W.rotateRow({ kind: "turn", to: SAME }, {}, true).label, "Clear discussion context\u00a0at");
  assert.equal(W.rotateRow({ kind: "turn", to: SAME }, {}).label, "Clear context\u00a0at", "outside a project by default");
  // Any other wake, or a script, has no such row: a ceiling set there is not said.
  assert.equal(wakes(routine(NEW, { ends: { kind: "never" }, max_context_tokens: 64_000 })).rows.some((r) => r.label === "Clear context\u00a0at"), false);
  assert.equal(W.rotateRow({ kind: "script" }, { max_context_tokens: 64_000 }), null);
  assert.equal(W.rotateRow(null, null), null);
});

test("a wake on a thread it names keeps a ceiling set another way: never dropped on save, never carried over from its own thread, said read-only on its page", () => {
  const NAMED = { kind: "thread", thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1" };
  const kept = { ends: { kind: "never" }, max_context_tokens: 80_000 };
  const named = { name: "Journal", when: { kind: "every", interval: 86_400_000 }, does: { kind: "turn", text: "Write.", to: NAMED }, settings: kept };
  // Saved with its schedule changed (the form has no field for it here): the ceiling stays as it was.
  assert.equal(T.draftArgs(draft({ maxContext: "" }), turn(NAMED), kept, named).settings.max_context_tokens, 80_000);
  // Moved from keeping its own thread to a thread it names: its own thread's ceiling is never carried over, nor is
  // one on a new routine's draft.
  const keptOwn = { ...named, does: { kind: "turn", text: "Write.", to: SAME } };
  assert.equal("max_context_tokens" in T.draftArgs(draft({ maxContext: "80K" }), turn(NAMED), kept, keptOwn).settings, false);
  assert.equal("max_context_tokens" in T.draftArgs(draft(), turn(NAMED), kept, null).settings, false);
  assert.equal(T.rotates(draft(), NAMED), false, "no field to set it in the form");
  // None set: none sent. Moved to a new thread each run, or a script, or no wake: dropped, as before.
  assert.equal("max_context_tokens" in T.draftArgs(draft(), turn(NAMED), { ends: { kind: "never" } }, named).settings, false);
  assert.equal("max_context_tokens" in T.draftArgs(draft(), turn(NEW), kept, named).settings, false);
  assert.equal("max_context_tokens" in T.draftArgs(draft({ script: true, prog: { ...T.blankProg(), content: "echo" } }), turn(NAMED), kept, named).settings, false);
  assert.equal("max_context_tokens" in T.draftArgs(draft({ wake: false }), turn(NAMED), kept, named).settings, false);
  // Its page says it, read-only, under Goes to; unset, nothing (a thread it names has no default ceiling).
  const routine = (settings, scope = { kind: "workspace" }) => ({ id: "r1", scope, name: "Journal", state: "on", when: { kind: "every", interval: 86_400_000 }, does: { kind: "turn", text: "Write.", to: NAMED }, settings, runs: 0 });
  const wakes = (r) => W.pageSections(r, { goesTo: () => "Journal" })[3];
  const own = wakes(routine(kept)).rows.find((r) => r.label === "Clear context\u00a0at");
  assert.deepEqual(own.value, { kind: "text", text: "80,000 tokens" });
  assert.equal(own.help, undefined);
  assert.equal(wakes(routine({ ends: { kind: "never" } })).rows.some((r) => /context\s+at$/.test(r.label)), false);
  assert.equal(W.rotateRow({ kind: "turn", to: NAMED }, {}), null);
  assert.equal(W.rotateRow({ kind: "turn", to: NAMED }, kept, true).label, "Clear discussion context\u00a0at");
});

test("gate first: what a check saves is said once, under its switch, for every way a routine starts", () => {
  assert.equal(T.CHECK_HINT, "A small program skips runs with nothing new, so they use no tokens.");
  const sec = RUNS.slice(RUNS.indexOf('<FormSec title="Check first"'), RUNS.indexOf('<FormSec title="Limits"'));
  assert.match(sec, /<Toggle label="Check before each run" hint=\{CHECK_HINT\}/);
  assert.equal((sec.match(/CHECK_HINT/g) ?? []).length, 1);
  assert.doesNotMatch(sec, /<Note|tokens/, "no second line that says it again");
});
