// Answers sent at once (Wave Instant-Client, waves/active #33256, Step 4): what may go at once, how Undo stops an
// answer still on its way, and how Undo reads the very answer behind its own toast entry. An ask the record answers
// only part by part (outside, irreversible, deleting) never goes in a batch at once: its Undo could reach the hub before
// its parts and be refused, the ask then answered anyway (Review 1 P1-1). Undo pressed while such an answer is still on
// its way stops it before its next part. The answer behind a toast entry is that entry's, never another to the same ask
// (M1): a take-back the hub refuses for another answer is said as refused.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

const settle = () => new Promise((r) => setTimeout(r, 0));
const copyStub = (more = "") =>
  `const the = () => { if (!globalThis.__copy) throw new Error("no engine in a unit test"); return { row: (_k, id) => globalThis.__copy[id] ?? null, watchRow: () => () => undefined }; };${more}`;

/** Every command sent, its answer held until the test settles it. */
const wire = () => {
  globalThis.__sent = [];
  return ` const send = (name, args) => { let settle; const answer = new Promise((res, rej) => (settle = { res, rej })); globalThis.__sent.push({ name, args, ...settle }); return { id: "cmd_" + globalThis.__sent.length, answer }; };`;
};
const [H, S] = await loadMany(["asks/held", "asks/sendRow"], {
  "../sync": copyStub(wire()),
  "./answerSend":
    'const answered = async (ask, part, value) => { globalThis.__answered.push([ask, part, value]); return null; }; const joinNotes = (_a, _p, value) => ({ value });',
  "./Draft": "const sendDraft = async () => true;",
  "./askNotes": "const clearAskNotes = () => {};",
  "./ShownOnce": "const withOnce = (x) => x;",
  "./askRow": "const answering = (_ids, p) => p;",
  "./setupPush": "const otherAnswer = () => {};",
});

const approve = (id, action) => ({ id, required: true, updated_rev: 0, spec: { kind: "approve", action } });
const askRow = (id, parts, extra = {}) => ({ id, state: "open", rev: 3, parts, ...extra });
const plan = (row) => row.parts.map((p) => ({ part: p, says: ["Approve"], step: { how: "answer", value: { kind: "yes" } }, mine: null }));

test("an ask the record answers part by part never goes in a batch at once; an ordinary one does", () => {
  globalThis.__copy = {
    del: askRow("del", [approve("go", "Delete the old bucket")]),
    out: askRow("out", [approve("go", "Ship it")], { gate: "outside" }),
    irr: askRow("irr", [approve("go", "Ship it")], { gate: "irreversible" }),
    ok: askRow("ok", [approve("go", "Ship it")]),
  };
  try {
    for (const id of ["del", "out", "irr"]) {
      assert.equal(S.batchGoesAtOnce(id), false, `${id}: waits for the hub`);
      assert.equal(S.sendRowNow(id, plan(globalThis.__copy[id])), null, `${id}: its row's tick waits too`);
    }
    assert.equal(S.batchGoesAtOnce("ok"), true);
    assert.equal(S.batchGoesAtOnce("missing"), false, "an ask the copy does not hold waits");
    globalThis.__sent = [];
    const now = S.sendRowNow("ok", plan(globalThis.__copy.ok));
    assert.ok(now, "an ordinary approval goes at once");
    assert.deepEqual(globalThis.__sent.map((x) => x.name), ["ask.answer_many"], "in this same call");
    globalThis.__sent[0].res({ ok: true, rev: 4, output: {} });
  } finally {
    delete globalThis.__copy;
  }
});

test("Undo pressed while a batch is on its way stops it before its next part; the end says it was undone", async () => {
  globalThis.__copy = { two: askRow("two", [approve("a", "Ship it"), approve("b", "Tag it")]) };
  globalThis.__answered = [];
  try {
    const now = S.answerManyNow("two", [
      { part: "a", value: { kind: "yes" } },
      { part: "b", value: { kind: "yes" } },
    ]);
    // Undo pressed before the batch's answer: the hub then says it answers this ask only part by part.
    S.markUndone("two");
    globalThis.__sent.at(-1).res({ ok: true, rev: 5, output: { left_asks: ["two"] } });
    const end = await now.settle;
    assert.deepEqual(end, { ok: false, taken: [], why: "", undone: true }, "stopped, nothing more sent");
    assert.deepEqual(globalThis.__answered, [], "not one part answered after the Undo");

    // Answered again later: a new answer is not stopped by the Undo before it.
    const again = S.answerManyNow("two", [{ part: "a", value: { kind: "yes" } }]);
    globalThis.__sent.at(-1).res({ ok: true, rev: 6, output: { left_asks: ["two"] } });
    const end2 = await again.settle;
    assert.equal(end2.ok, true);
    assert.deepEqual(globalThis.__answered.map(([a, p]) => [a, p]), [["two", "a"]]);
  } finally {
    delete globalThis.__copy;
    delete globalThis.__answered;
  }
});

test("sent part by part, an answer goes after the one its question waits on, whichever way the batch goes", async () => {
  const follow = { ...approve("follow", "Tell the team"), when: { answered: { part: "first" } } };
  const row = askRow("seq", [follow, approve("first", "Ship it"), approve("last", "Tag it")]);
  globalThis.__copy = { seq: row };
  globalThis.__answered = [];
  try {
    const now = S.answerManyNow("seq", ["follow", "first", "last"].map((part) => ({ part, value: { kind: "yes" } })));
    // The copy draws the batch as it goes: the order is the one read before that.
    globalThis.__copy = {};
    globalThis.__sent.at(-1).res({ ok: true, rev: 5, output: { left_asks: ["seq"] } });
    assert.equal((await now.settle).ok, true);
    assert.deepEqual(globalThis.__answered.map(([, part]) => part), ["first", "follow", "last"]);
  } finally {
    delete globalThis.__copy;
    delete globalThis.__answered;
  }
});

test("Undo reads the very answer behind its toast entry, never another to the same ask (M1)", async () => {
  globalThis.__copy = { one: askRow("one", [approve("a", "Ship it")]) };
  try {
    const first = S.answerManyNow("one", [{ part: "a", value: { kind: "yes" } }]);
    globalThis.__sent.at(-1).res({ ok: false, reason: "this part was rewritten", rejected: {} });
    const end = await first.settle;
    assert.equal(end.ok, false);
    assert.equal(S.answerInFlight(first.taken[0]), first.settle, "its own entry reads its own end");
    // The same ask answered again (the screen waited this time): its toast entry is a new one, with no answer sent
    // at once behind it, so a take-back the hub refuses for it is a real failure, never masked.
    const later = { ask: "one", part: "a" };
    assert.equal(S.answerInFlight(later), undefined);
    await settle();
  } finally {
    delete globalThis.__copy;
  }
});

test("a refused batch says why on each part and keeps what each held", async () => {
  globalThis.__copy = { r: askRow("r", [approve("a", "Ship it")]) };
  try {
    H.hold("r", "a", { note: "Ship after lunch" });
    const now = S.answerManyNow("r", [{ part: "a", value: { kind: "yes" } }]);
    globalThis.__sent.at(-1).res({ ok: false, reason: "the ask is not open", rejected: {} });
    const end = await now.settle;
    assert.equal(end.ok, false);
    assert.ok(end.why.length > 0, "said in plain words");
    assert.equal(H.heldNow("r", "a").note, "Ship after lunch", "the comment stays, to send again");
    assert.ok((H.heldNow("r", "a").why ?? "").length > 0, "why is said on the part");
  } finally {
    H.release("r", "a");
    delete globalThis.__copy;
  }
});

// Review 2 residuals (waves/active #39948, R4): the guard that keeps a second press from sending an answer again while
// the first sent at once is on its way is held by each send's own token. Undo lets the ask go at once (`markUndone`),
// so the reopened ask takes a press while offline; an earlier send that ends after a newer one began never lets go of
// the newer's guard; and the screen lets go of it however its send ends, a throw too (`.finally`).
test("the at-once guard: one send at a time, let go by Undo at once, never by an earlier send's end (R4)", () => {
  const first = S.beginAtOnce("g");
  assert.ok(first, "the first press holds it");
  assert.equal(S.beginAtOnce("g"), null, "a second press while it is on its way sends nothing");
  assert.equal(S.atOnceNow("g"), true);
  const other = S.beginAtOnce("other");
  assert.ok(other, "another ask's guard is its own");
  // Offline: the answer is still on its way and Undo is pressed. The ask opens again and takes a press at once.
  S.markUndone("g");
  assert.equal(S.atOnceNow("g"), false, "Undo lets the ask go at once");
  const second = S.beginAtOnce("g");
  assert.ok(second && second !== first, "answered again: a guard of its own");
  // The first send ends now (its `.finally`): the newer send's guard stands.
  S.endAtOnce("g", first);
  assert.equal(S.atOnceNow("g"), true, "an earlier send's end never lets go of a newer one's guard");
  assert.equal(S.beginAtOnce("g"), null);
  S.endAtOnce("g", second);
  assert.equal(S.atOnceNow("g"), false, "its own end lets it go");
  S.endAtOnce("other", other);
  assert.equal(S.atOnceNow("other"), false, "the other ask's guard is let go too");
});

test("the ask's screen holds the guard by token and lets go of it however the send ends (R4)", async () => {
  const { readFileSync } = await import("node:fs");
  const src = readFileSync(new URL("../src/asks/AskView.tsx", import.meta.url), "utf8");
  assert.doesNotMatch(src, /\batOnce\.(add|has|delete)\(/, "no bare per-screen set: the guard is sendRow's, by token");
  assert.equal(src.match(/const token = beginAtOnce\(id\);\s*if \(!token\) return dropPlace\(\);/g)?.length, 2, "both at-once paths take a token first, and without one send nothing");
  assert.equal(src.match(/const now = sendOne\([^\n]*\);\s*if \(!now\) return void endAtOnce\(id, token\);/g)?.length, 2, "refused before anything went: let go at once");
  assert.match(src, /return started\.sent \? \{ taken, settle: [^\n]* \} : null;/, "as `sendOne` says it");
  assert.match(src, /\}\)\s*\.finally\(\(\) => \{\s*endAtOnce\(id, token\);\s*stay\(id, token\);\s*\}\);/, "let go in `.finally`, so a throw in what follows never keeps it");
  assert.equal(src.match(/settleLater\(id, token, /g)?.length, 4, "every at-once send hands its token on");

  // How `.finally` lets go when what follows the end throws (as `settleLater` chains it).
  const t = S.beginAtOnce("thrown");
  await Promise.resolve({ ok: false })
    .then(() => {
      throw new Error("unexpected");
    })
    .finally(() => S.endAtOnce("thrown", t))
    .catch(() => undefined);
  assert.equal(S.atOnceNow("thrown"), false, "let go even when what followed threw");
});

// R5: a late fault waits only behind a toast whose Undo the member may still want. A toast whose answers none can be
// taken back (a routine's approval, say: drawn with no Undo) never holds a fault back.
test("a late fault never waits behind a toast with no Undo to offer (R5)", async () => {
  const [U] = await loadMany(["asks/UndoToast"], {
    "../sync": "const send = () => ({ answer: Promise.resolve({ ok: true }) });",
    "../route": "const go = () => {}, place = () => ({ screen: { kind: 'needs' } });",
    "../kit/Toast": "const dismissToast = () => {}, isToastOpen = () => false, toast = () => {};",
    "./focusQueue":
      "const currentToast = () => globalThis.__toast ?? null, dropToast = () => {}, movedAll = () => {}, showToast = (t) => globalThis.__shown.push(t.text), toastText = () => '', watchToastHold = () => {};",
    "./openAsk": "const openAsk = () => {};",
    "./sendRow": "const answerInFlight = () => undefined, markUndone = () => {};",
  });
  const fault = { text: "This was already answered.", taken: [], asks: [], reopen: null, ticks: false, tone: "fault", fault: "answered" };
  const about = (recallable) => [{ kind: "approval", ask: "r", title: "Run it", approve: true, ...(recallable === undefined ? {} : { recallable }) }];
  globalThis.__shown = [];
  try {
    globalThis.__toast = { text: "Approved “Run it”", taken: [{ ask: "r", part: "go" }], asks: ["r"], reopen: null, ticks: false, about: about(false), until: 0 };
    U.sayFault(fault);
    assert.deepEqual(globalThis.__shown, ["This was already answered."], "said at once: nothing there to take back");

    globalThis.__shown = [];
    globalThis.__toast = { ...globalThis.__toast, about: about(undefined) };
    U.sayFault(fault);
    assert.deepEqual(globalThis.__shown, [], "an Undo the member may still want: the fault waits for it");
  } finally {
    delete globalThis.__toast;
    delete globalThis.__shown;
  }
});
