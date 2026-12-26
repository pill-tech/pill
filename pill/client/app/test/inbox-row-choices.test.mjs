// The answers an ask's row offers in place (asks/rowChoices.ts): which asks offer them, which never do, and that a pick
// is only held, printed as the member's and sent by the tick alone.

import assert from "node:assert/strict";
import { test } from "node:test";
import { load } from "./ts.mjs";

const R = await load("asks/rowChoices");
const A = await load("asks/rowAnswer");
const G = await load("asks/gist");
const none = () => ({});
const choices = (a, held = none, ...more) => R.rowChoices(a, A.rowAnswer(a, held, ...more));
const choice = (more = {}, spec = {}) => ({ id: "p", required: true, recommended: "b", spec: { kind: "choice", question: "Which?", options: [{ id: "a", label: "A", consequence: "Does a" }, { id: "b", label: "B (Recommended)", consequence: "Does b" }], ...spec }, ...more });
const ask = (...parts) => ({ id: "ask", title: "T", state: "open", parts });

test("one choice offers its options, the recommended one picked until the member picks", () => {
  const c = choices(ask(choice()), none);
  assert.deepEqual(c.options, [
    { id: "a", label: "A", says: "Does a", recommended: false, picked: false },
    { id: "b", label: "B", says: "Does b", recommended: true, picked: true },
  ]);
  const mine = choices(ask(choice()), () => ({ picked: ["a"] }));
  assert.deepEqual(mine.options.map((o) => o.picked), [true, false]);
});

test("a pick is what the row prints and what the tick sends, and nothing beside it says so again", () => {
  const r = A.rowAnswer(ask(choice()), () => ({ picked: ["a"] }));
  assert.equal(r.ok, true);
  assert.deepEqual(r.says, ["A"]);
  assert.deepEqual([r.own, r.parts[0].mine], ["", "pick"]);
  assert.deepEqual(r.parts[0].step.value, { kind: "chosen", options: ["a"] });
});

test("nothing recommended: the row offers its answers, none picked, and no tick until one is", () => {
  const c = choices(ask(choice({ recommended: undefined })));
  assert.equal(c.says, null);
  assert.deepEqual(c.options.map((o) => o.picked), [false, false]);
  assert.equal(choices(ask(choice({ recommended: undefined })), () => ({ picked: ["a"] })).says, "A");
});

test("an approval with nothing recommended says Approve, as its tick sends, never Choose", () => {
  const a = ask({ id: "p", spec: { kind: "approve", action: "Restart the worker", does: "One service, briefly.", where: "staging", undo: "Start it" } });
  const tick = A.rowAnswer(a, none);
  const c = choices(a);
  assert.deepEqual([tick.ok, tick.says[0], c.says], [true, "Approve", "Approve"]);
  assert.deepEqual(c.options.map((o) => [o.label, o.says, o.picked]), [["Approve", "One service, briefly.", true], ["Decline", "", false]]);
  const no = A.rowAnswer(a, () => ({ picked: ["no"] }));
  assert.deepEqual([no.says[0], no.own, no.parts[0].step.value, choices(a, () => ({ picked: ["no"] })).says], ["Decline", "", { kind: "no" }, "Decline"]);
});

test("whatever is held, the pill says exactly what the tick sends, or is not there", () => {
  const asks = [ask(choice()), ask(choice({ recommended: undefined })), ask({ id: "p", recommended: "no", spec: { kind: "approve", action: "Ship it", does: "Ships", where: "prod", undo: "Revert" } }), ask({ id: "p", spec: { kind: "sign_off", what: "The plan", proofs: [] } }), ask({ id: "p", recommended: "Ana", spec: { kind: "pick", question: "Who?", from: ["Ana", "Ben"], at_most: 1 } })];
  const helds = [{}, { picked: ["a"] }, { picked: [] }, { picked: ["no"] }, { picked: ["Ben"] }, { note: "Careful" }, { changed: true }, { open: true }, { open: true, words: "Neither" }];
  let offered = 0;
  for (const a of asks)
    for (const h of helds)
      for (const notes of [0, 2]) {
        const tick = A.rowAnswer(a, () => h, () => 0, () => notes);
        const c = R.rowChoices(a, tick);
        if (!c) continue;
        offered++;
        assert.equal(c.says, tick.ok ? tick.says[0] : null, JSON.stringify([a.parts[0].spec.kind, h, notes]));
        assert.equal(c.options.filter((o) => o.picked).length, tick.ok ? 1 : 0);
        assert.ok(!tick.ok || !tick.parts[0].sendsNotes, "never over notes waiting to go");
      }
  assert.ok(offered > 20, String(offered));
});

test("an answer that would bring a follow-up in is read on the ask, whichever option it hangs on", () => {
  for (const on of ["a", "b"]) {
    const a = ask(choice(), { id: "f", spec: { kind: "text", question: "Why?" }, when: { selected: { part: "p", option: on } } });
    const c = choices(a);
    assert.equal(c, null, `on ${on}`);
  }
});

/** A routine whose turn is a script: read on its own ask (`neverSwept`). */
const SCRIPTED = { name: "Sort", when: { kind: "every", interval: 60000 }, does: { kind: "script", script: { kind: "inline", interpreter: "/bin/sh", content: "echo hi\n" } } };

test("a gate that neither spends, goes outside nor is irreversible leaves the row its answers", () => {
  for (const more of [{ gate: "rules" }, { gate: "rules", gates: ["rules", "deploy"] }, { gates: [] }, { gate: null, gates: null }]) assert.ok(choices({ ...ask(choice()), ...more }), JSON.stringify(more));
});

test("an ask that proposes a routine running a program offers none, even while that part is not asked yet", () => {
  // One question open; the routine would be asked only after another answer to one already answered.
  const with_ = (routine) => ask({ id: "how", answer: { value: { kind: "chosen", options: ["x"] } }, spec: { kind: "choice", question: "How?", options: [{ id: "x", label: "X" }, { id: "y", label: "Y" }] } }, choice(), { id: "r", spec: { kind: "change", of: { kind: "routine", routine }, before: "", after: "…" }, when: { selected: { part: "how", option: "y" } } });
  assert.ok(choices(with_({ name: "Say hi", when: { kind: "every", interval: 60000 }, does: { kind: "turn", text: "hi" } })), "one that runs no program leaves the row its answers");
  assert.equal(choices(with_(SCRIPTED)), null);
});

test("never from the row: what is read on its own ask, goes outside, deletes, spends or asks several things", () => {
  const p = (spec, more = {}) => ask({ id: "p", spec, ...more });
  for (const [what, a] of [
    ["a draft", p({ kind: "draft", recipient: "Alex", text: "Hi" })],
    ["an outward draft", p({ kind: "outward_draft", to: ["a@example.com"], subject: "S", body: "B" })],
    ["a pre-flight approval", p({ kind: "preflight_approval", action: "Deploy", target: "prod", undo: "Roll back" })],
    ["a secret lease", p({ kind: "secret_lease", item_name: "Token" })],
    ["a secret", p({ kind: "secret", name: "T", what: "A token" })],
    ["computer use", p({ kind: "computer_use", what: "Click" })],
    ["a spend", p({ kind: "spend", vendor: "V", item: "I", amount: 1, currency: "USD", how_often: "once" })],
    ["a deletion", p({ kind: "approve", action: "Delete the bucket", does: "Deletes it", where: "S3", undo: "None" })],
    ["an outside gate", { ...ask(choice()), gate: "outside" }],
    ["an irreversible gate", { ...ask(choice()), gate: "irreversible" }],
    ["the spends gate on a choice", { ...ask(choice()), gate: "spends" }],
    ["the spends gate on an approval", { ...p({ kind: "approve", action: "Renew the plan", does: "Charges the card", where: "Billing", undo: "Refund" }), gate: "spends" }],
    ["several gates, one irreversible", { ...ask(choice()), gate: "spends", gates: ["spends", "irreversible"] }],
    ["several gates, the outside one last", { ...ask(choice()), gate: "rules", gates: ["rules", "outside"] }],
    ["several gates, the spends one last", { ...ask(choice()), gate: "rules", gates: ["rules", "spends"] }],
    ["gates with no first one named", { ...ask(choice()), gates: ["rules", "outside"] }],
    ["a routine that runs a program", p({ kind: "change", of: { kind: "routine", routine: SCRIPTED }, before: "", after: "…" })],
    ["two questions", ask(choice(), choice({ id: "q" }))],
    ["several picks", ask(choice({}, { several: true }))],
    ["a list to pick many of", p({ kind: "pick", question: "Who?", from: ["A", "B"] })],
    ["words", p({ kind: "text", question: "What?" })],
  ])
    assert.equal(choices(a), null, what);
});

test("a question rewritten since it was read, or being answered in words, is changed on the ask", () => {
  assert.equal(choices(ask(choice()), () => ({ changed: true })), null);
  assert.equal(choices(ask(choice()), () => ({ open: true })), null);
  assert.equal(choices(ask(choice()), () => ({ open: true, words: "Neither" })), null);
  // Words written, then folded away: the tick sends the recommendation again, and so the pill says.
  assert.equal(choices(ask(choice()), () => ({ words: "Neither" })).says, "B");
});

test("the line under the title follows the pick: never what the answer passed over would have done", () => {
  assert.equal(R.pickSays(choices(ask(choice()))), null, "the recommended stands: the row's own line");
  assert.equal(R.pickSays(choices(ask(choice()), () => ({ picked: ["a"] }))), "Does a");
  assert.equal(R.pickSays(choices(ask(choice({ recommended: undefined })))), null, "nothing picked");
  assert.equal(R.pickSays(null), null);
});

/** The line under the title, as both lists print it (`NeedsYou.tsx`, `MobileInbox.tsx`). */
const line = (a, held) => R.pickSays(choices(a, held)) ?? G.gistOf(a);

test("a pick with nothing to say leaves no line, never the passed-over answer's", () => {
  const approve = { ...ask({ id: "p", spec: { kind: "approve", action: "Publish 0.1.2", does: "Publishes 0.1.2 to everyone.", where: "npm", undo: "Yank it" } }), brief: { context: "The release is built." } };
  assert.equal(line(approve), "Publishes 0.1.2 to everyone.", "offered: what the yes does");
  assert.equal(line(approve, () => ({ picked: ["yes"] })), "Publishes 0.1.2 to everyone.", "picked, the same");
  assert.equal(line(approve, () => ({ picked: ["no"] })), "", "Decline publishes nothing");
  const when = ask(choice({ recommended: "now" }, { options: [{ id: "now", label: "Now", consequence: "Deploys to everyone tonight." }, { id: "wait", label: "Wait" }] }));
  assert.equal(line(when), "Deploys to everyone tonight.");
  assert.equal(line(when, () => ({ picked: ["wait"] })), "", "Wait deploys nothing");
});

test("the row's own line stands where no described answer was passed over", () => {
  const signOff = { ...ask({ id: "p", spec: { kind: "sign_off", what: "The plan", proofs: [] } }), brief: { context: "The plan is ready to read." } };
  assert.equal(line(signOff), "The plan is ready to read.", "nobody has picked: the yes the row offers by itself keeps its line");
  const plain = { ...ask(choice({ recommended: undefined }, { options: [{ id: "a", label: "A" }, { id: "b", label: "B" }] })), brief: { context: "Either works." } };
  assert.equal(line(plain), "Either works.");
  assert.equal(line(plain, () => ({ picked: ["a"] })), "Either works.", "nothing recommended, so nothing is described that was passed over");
});

test("a choice whose options are called yes and no is a choice: nothing recommended, a pick says what it does", () => {
  const ship = { ...ask(choice({ recommended: undefined }, { question: "Ship it?", options: [{ id: "yes", label: "Yes, ship", consequence: "Publishes to everyone." }, { id: "no", label: "Not yet", consequence: "Holds it a week." }] })), brief: { context: "The release is built." } };
  assert.equal(line(ship), "The release is built.", "nothing picked: the row's own line");
  assert.equal(line(ship, () => ({ picked: ["yes"] })), "Publishes to everyone.");
  assert.equal(line(ship, () => ({ picked: ["no"] })), "Holds it a week.");
  // With nothing of its own to say, no offered answer was passed over: the row's own line stands.
  const bare = { ...ask(choice({ recommended: undefined }, { options: [{ id: "yes", label: "Yes" }, { id: "no", label: "No" }] })), brief: { context: "Either works." } };
  for (const id of ["yes", "no"]) assert.equal(line(bare, () => ({ picked: [id] })), "Either works.", id);
  // Recommended, its yes is the offered answer by that alone, as any option's is.
  const rec = ask(choice({ recommended: "yes" }, { options: [{ id: "yes", label: "Yes", consequence: "Publishes to everyone." }, { id: "no", label: "No" }] }));
  assert.equal(line(rec, () => ({ picked: ["no"] })), "", "never what the recommended yes would have done");
  // An approval's yes is the row's own offer, recommended or not.
  const approve = ask({ id: "p", spec: { kind: "approve", action: "Publish", does: "Publishes to everyone.", where: "npm", undo: "Yank it" } });
  assert.equal(line(approve, () => ({ picked: ["no"] })), "", "Decline publishes nothing");
});

test("who asked: a project's Hive goes unsaid beside its project, any other role is named", () => {
  assert.equal(R.rowWho("Hive", true), "");
  assert.equal(R.rowWho("Reviewer", true), "Reviewer");
  assert.equal(R.rowWho("Hive", false), "Hive");
});
