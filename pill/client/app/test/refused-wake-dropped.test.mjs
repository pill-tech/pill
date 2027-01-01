// A wake drawn ahead of the hub (thread/pending.ts `inlinePendingFor`) goes at once when the hub refuses the command that
// drew it, even while a turn runs on the thread it was drawn on: each sender of an ask's answer or dismissal, and of a
// deliverable's notes, says the refusal by the command's id (`droppedHere`). Taken, the wake stays a beat for the hub's
// own copy.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");

// One stand-in for the app's line, for asks/* and deliverables/* alike: every command sent, its answer held.
globalThis.__sent = [];
const SYNC =
  "const read = () => Promise.reject(new Error('no line')); const link = () => 1; const status = () => ({}); const lineTakesBytes = () => false; const mayCrossRelay = () => true; const isSlowRelay = () => false; const the = () => ({ row: () => null, watchRow: () => () => undefined });" +
  " const send = (name, args) => { let res; const answer = new Promise((r) => (res = r)); const id = 'cmd_rw' + (globalThis.__sent.length + 1); globalThis.__sent.push({ id, name, args, res }); return { id, answer }; };";
const [pending, askRow, felt, row, withdraw, bridge] = await loadMany(
  ["thread/pending", "asks/askRow", "asks/answerFelt", "asks/sendRow", "asks/withdrawAsk", "deliverables/hubBridge"],
  {
    "../sync": SYNC,
    "../ui": "const str = (v) => (typeof v === 'string' ? v : '');",
    "./answerSend": "const answered = async () => null; const joinNotes = (_a, _p, value) => ({ value });",
    "./Draft": "const sendDraft = async () => true;",
    "./askNotes": "const clearAskNotes = () => {};",
    "./ShownOnce": "const withOnce = (x) => x;",
    "./setupPush": "const otherAnswer = () => {};",
    "../attach/transfer": "const uploadFile = () => Promise.reject(new Error('no upload'));",
    "../md/imageRef": "const SVG_MOST = 4 << 20;",
    "../files/threadFile": "const readKept = async () => null; const readWholeBlob = async () => null;",
  },
);
const { inlinePendingFor, forget } = pending;

const D = "del_01ARZ3NDEKTSV4RRFFQ69G5FA1";
const REFUSED = { ok: false, reason: "the ask is not open", rejected: { why: "state" } };
const TAKEN = { ok: true, rev: 9, output: {} };
const last = () => globalThis.__sent.at(-1);

/**
 * What a running thread still draws of the wake the last command drew on it, once the hub answered `answer`: the sync
 * layer posts the answer first and the queue without the wake in the message after it (`setTimeout`).
 */
async function drawnAfter(answer, told) {
  const { id, res } = last();
  const thread = `thr_${id}`;
  const now = Date.now();
  const heads = [told ? "The member answered your ask" : `(${D}) came from a person's review:`];
  const wake = { id: `${id}:${thread}`, text: told ? `What happened:\n- ${heads[0]}` : `1 note on deliverable ${heads[0]}\n1. Fix it`, by: { kind: "hub" }, at: now, local: true, cmd: id, heads };
  assert.equal(inlinePendingFor(thread, [], [wake], "running", now).length, 1, "drawn at once");
  res(answer);
  await new Promise((r) => setTimeout(r, 0));
  const left = inlinePendingFor(thread, [], [], "running", now + 50);
  forget(thread);
  return left.length;
}

/** Each sender: the command it sends, whether its wake is a told one, and its own end, which stays as it was. */
const SENDERS = [
  ["answering (AskCard, AskView, Draft)", "ask.answer", true, () => askRow.answering(["ask_1"], globalThis.__send("ask.answer", {})).answer],
  ["answerFelt", "ask.answer", true, () => felt.answerFelt("ask_1", "a", { kind: "yes" }, {})],
  ["answerManyNow", "ask.answer_many", true, () => row.answerManyNow("ask_1", [{ part: "a", value: { kind: "yes" } }]).settle],
  ["sendWithdraw", "ask.withdraw", true, () => withdraw.sendWithdraw("ask_1", "Not now.")],
  ["note_send_batch", "deliverable.note_send_batch", false, () => bridge.sendDeliverableCommand("deliverable.note_send_batch", { deliverable: D, thread: "thr_x", notes: ["dnt_1"] })],
  ["note_add, sent at once", "deliverable.note_add", false, () => bridge.sendDeliverableCommand("deliverable.note_add", { deliverable: D, thread: "thr_x", body: "Fix it", selector: { kind: "whole" }, send: true })],
];
globalThis.__send = (name, args) => {
  let res;
  const answer = new Promise((r) => (res = r));
  const id = `cmd_rw${globalThis.__sent.length + 1}`;
  globalThis.__sent.push({ id, name, args, res });
  return { id, answer };
};

for (const [who, name, told, go] of SENDERS) {
  test(`${who}: refused, its wake goes at once while a turn runs`, async () => {
    const end = Promise.resolve(go()).then(
      (v) => v,
      (e) => ({ ok: false, reason: e.message }),
    );
    assert.equal(last().name, name);
    assert.equal(await drawnAfter(REFUSED, told), 0, "no ghost held for a copy that will not come");
    assert.equal((await end).ok, false, "the caller still hears the refusal");
  });

  test(`${who}: taken, its wake stays a beat for the hub's copy`, async () => {
    const end = go();
    assert.equal(await drawnAfter(TAKEN, told), 1);
    await end;
  });
}

test("every answer sent from src/ goes through `answering`, which says its refusal", () => {
  const from = new Set();
  let sends = 0;
  for (const f of readdirSync(SRC, { recursive: true }).filter((x) => /\.tsx?$/.test(x))) {
    const text = readFileSync(resolve(SRC, f), "utf8");
    // Any call given the command, not `send` alone: a helper that sends it (`save("ask.answer", …)`) hides its id.
    for (const m of text.matchAll(/([\w.]+)\(\s*["'`]ask\.answer(?:_many)?["'`]/g)) {
      // Told that the member let the ask go, for an answer on its way behind a check: nothing is sent by it (`byHand.ts`).
      if (m[1] === "sentByHand") continue;
      sends++;
      from.add(f.replaceAll("\\", "/"));
      assert.equal(m[1], "send", `${f}: sent by \`send\` itself`);
      assert.match(text.slice(0, m.index), /answering\(\[[\w.]+\], $/, `${f}: sent inside answering(…)`);
    }
  }
  assert.ok(sends >= 8, `found ${sends}`);
  for (const f of ["shell/BridgeRuntime.tsx", "settings/ProjectParts.tsx"]) assert.ok(from.has(f), `${f} is read`);
});
