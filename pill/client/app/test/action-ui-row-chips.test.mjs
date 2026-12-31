// A folded action's chip (thread/actionUi/chip.ts) is its entry's own hint (`row_hint`), so a folded line asks the hub
// for nothing. The node writes the hint (crates/node/src/row_hint.rs) and the drawer reads the same call here: one table
// of cases, the node's own, holds the two alike. And what a chip may never say, whoever sent it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_FRAMES, loadMany } from "./ts.mjs";

delete process.env.PILL_DEMO_NATIVE_REPO;
const HERE = dirname(fileURLToPath(import.meta.url));
const source = (path) => readFileSync(resolve(HERE, "../src", path), "utf8");
const [H, R, B, C] = await loadMany(["thread/actionUi/chip", "thread/actionUi/registry", "thread/blocks", "thread/codeMode"], SYNC_FRAMES);
const { nativeActionsWork } = await import("../demo/nativeActions.mjs");

const { cases: CASES, refused: REFUSED, sayable: SAYABLE } = JSON.parse(readFileSync(resolve(HERE, "../../../crates/node/src/row_hint_cases.json"), "utf8"));
/** The hint an entry carrying `row_hint` is read into. */
const hintOf = (row_hint) => B.actionMeta({ kind: "action", row_hint }).rowHint;

test("the node's hint and the drawer's own reading say one chip, case by case", () => {
  assert.ok(CASES.length >= 70);
  for (const c of CASES) {
    const read = R.present({ state: "done", integration: c.integration }, { input: c.call, output: c.output, exit_code: c.exit_code });
    assert.deepEqual(read?.chip ?? null, H.chipOf(hintOf(c.hint)), c.name);
  }
});

test("the showcase turn's hints are what its details say, its script's steps' too", () => {
  let n = 0;
  for (const s of nativeActionsWork("x", "mem_1", Date.parse("2026-12-30T12:00:00Z"))) {
    if (s.entry.kind !== "action" || s.entry.subagent) continue;
    const { entry, detail } = s;
    if (entry.inner_calls) {
      for (const step of C.readInnerCalls(entry.inner_calls)) {
        const own = B.stepDetailOf(detail, { codeModeStepId: step.id });
        assert.deepEqual(H.chipOf(step.rowHint), R.present({ state: "done", integration: step.integration }, own, R.STEP_BYTES).chip, step.label);
        n++;
      }
      continue;
    }
    assert.deepEqual(H.chipOf(hintOf(entry.row_hint)), R.present({ state: entry.state, integration: entry.integration }, detail).chip, entry.label);
    n++;
  }
  assert.ok(n >= 17, `${n} read`);
});

test("a hint is read part by part: odd ones, a newer node's and none at all draw what they can", () => {
  const chip = (h) => H.chipOf(hintOf(h));
  assert.equal(hintOf(undefined), undefined, "an older node's entry");
  for (const none of [null, "x", 7, [], {}, { target: 7, count: "3", unit: 4 }, { count: -1 }, { count: 1.5, unit: "pr" }, { added: 3 }, { target: "   " }, { unit: "PR<b>" }]) assert.equal(chip(none), null, JSON.stringify(none));
  assert.deepEqual(chip({ target: "staging", count: "3", unit: "zone" }), { target: "staging" });
  assert.deepEqual(chip({ count: 3, unit: "zone", tone: "calm" }), { count: "3 zones" }, "what a newer node adds is passed over");
  assert.deepEqual(chip({ count: 0, unit: "zone" }), null);
  assert.deepEqual(chip({ added: 0, removed: 4 }), { delta: { added: 0, removed: 4 } });
  assert.deepEqual([chip({ count: 1, unit: "policy" }), chip({ count: 2, unit: "policy" }), chip({ count: 1204, unit: "address" })], [{ count: "1 policy" }, { count: "2 policies" }, { count: "1,204 addresses" }]);
  assert.deepEqual([chip({ count: 1, unit: "wiki" }), chip({ count: 2, unit: "wiki" })], [{ count: "1 Wiki doc" }, { count: "2 Wiki docs" }], "by the app's own name for one");
  assert.deepEqual([chip({ count: 1001, unit: "exit" }), chip({ count: 4182, unit: "post" })], [{ count: "Exit 1001" }, { count: "#4182" }], "a code and a post's number are names");
});

test("a chip never says a phone number, an address, an id, a key, a path or a pair, whatever sent it: the node's own table", () => {
  assert.ok(REFUSED.length >= 40 && SAYABLE.length >= 10);
  const read = (target) => R.present({ state: "done", integration: "aws" }, { input: { kind: "mcp", server: "pill", tool: "integration_exec", input: { integration: "aws", args: ["x", "y", "--profile", target] } }, output: "" }).chip;
  for (const target of REFUSED) {
    assert.equal(H.chipOf(hintOf({ target })), null, target);
    assert.deepEqual(H.chipOf(hintOf({ target, count: 2, unit: "zone" })), { count: "2 zones" }, target);
    assert.equal(read(target), null, `${target}: read from the call, as a subagent's step is`);
  }
  for (const target of [...SAYABLE, "Maya Lindqvist"]) assert.deepEqual([H.chipOf(hintOf({ target })), read(target)], [{ target }, { target }], target);
});

test("a chip is said in the app's language, a command's own noun as it is", async () => {
  // The app's own modules, as a member's hub has them speak.
  const { load } = await import("./appearance-lib.mjs");
  const { inLocale } = await import("./i18n-switch.mjs");
  const own = await load("thread/actionUi/chip.ts");
  const said = (locale, h) => inLocale(locale, () => own.chipOf(hintOf(h)));
  assert.deepEqual(await said("zh-CN", { target: "trading-core", count: 14, unit: "pr" }), { target: "trading-core", count: "14 个 PR" });
  assert.deepEqual(await said("zh-TW", { count: 6, unit: "match" }), { count: "6 處符合" });
  assert.deepEqual(await said("zh-CN", { count: 6, unit: "record" }), { count: "6 records" });
  assert.deepEqual(await said("zh-CN", { target: "large", unit: "sandbox" }), { target: "large 沙箱" });
});

test("a script's step carries its own hint, and an action said again takes the newer one", () => {
  const [step] = C.readInnerCalls([{ id: "s1", toolId: "integration_exec", label: "Listed zones", rowHint: { count: 3, unit: "zone" } }]);
  assert.deepEqual(step.rowHint, { count: 3, unit: "zone" });
  const at = (seq, entry) => ({ seq, at: seq, block: 5, entry: { kind: "action", label: "Listed zones", tool_id: "integration_exec", integration: "cloudflare", ...entry } });
  const start = { seq: 1, at: 1, block: 0, turn: { mark: "started", harness: "pi", model: "m" } };
  const item = (pieces) => B.read([start, ...pieces]).find((t) => t.kind === "ag").blocks[0].items[0];
  assert.deepEqual(item([at(5, { state: "running", row_hint: { target: "a.example" } })]).rowHint, { target: "a.example" });
  assert.deepEqual(item([at(5, { state: "running", row_hint: { target: "a.example" } }), at(6, { state: "done", row_hint: { target: "a.example", count: 3, unit: "zone" } })]).rowHint, { target: "a.example", count: 3, unit: "zone" });
  assert.equal(item([at(5, { state: "running", row_hint: { target: "a.example" } }), at(6, { state: "failed" })]).rowHint, undefined, "one that failed says none");
});

test("a folded line reads no detail for its chip, and nothing is drawn natively but where the hub offers it", () => {
  const thread = source("thread/Thread.tsx");
  const line = thread.slice(thread.indexOf("function WorkLine("), thread.indexOf("function Work("));
  assert.match(line, /hasFeature\("native_action_ui"\)/);
  assert.match(line, /chipOf\(props\.item\.rowHint\) \?\? native\(\)\?\.chip/, "the entry's hint first, a detail only where one was read");
  // The file chip's press and the drawer's own opening are all that read it.
  assert.equal((line.match(/\bensure\(\)/g) ?? []).length, 1, "openFile alone");
  assert.equal((line.match(/\bload\(\)/g) ?? []).length, 1, "toggle alone");
  const step = thread.slice(thread.indexOf("function RunStep("), thread.indexOf("function runLineage("));
  assert.match(step, /hasFeature\("native_action_ui"\)/);
  assert.doesNotMatch(step, /\.detail\(/, "a run's step reads what the run already holds");
  assert.doesNotMatch(thread, /__PILL_NATIVE_ACTIONS__|actionUi\/gate/);
});
