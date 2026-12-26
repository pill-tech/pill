// Asks approved one, a Shift+click range or a sweep of ticks at a time (`asks/sweepApprove`), in Recommended and in
// every other group of Needs you: the rows a sweep or a range passes over that cannot be approved as they stand (no
// quick answer, opened, being answered, words not written) are left out, never the whole range.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const S = await load("asks/sweepApprove");
const Q = await load("asks/quick");
const A = await load("asks/rowAnswer");

const IDS = ["a1", "a2", "a3", "a4", "a5"];

test("a sweep takes the asks between where it began and where it is, forward or backward", () => {
  assert.deepEqual(S.sweepRange(IDS, "a2", "a4"), ["a2", "a3", "a4"]);
  assert.deepEqual(S.sweepRange(IDS, "a4", "a2"), ["a2", "a3", "a4"]);
  assert.deepEqual(S.sweepRange(IDS, "a3", "a3"), ["a3"]);
  assert.deepEqual(S.sweepRange(IDS, "a1", "a5"), IDS);
  assert.deepEqual(S.sweepRange(IDS, "a5", "a1"), IDS);
  // Begun on an ask since gone: only where it is; over one not listed (another group's): nothing.
  assert.deepEqual(S.sweepRange(IDS, "gone", "a3"), ["a3"]);
  assert.deepEqual(S.sweepRange(IDS, "a3", "gone"), []);
});

test("a sweep passes over an ask for several gates when any of them goes outside or cannot be undone", () => {
  const parts = [{ id: "p", spec: { kind: "approve", action: "Ship it", does: "Ships", where: "prod", undo: "Revert" } }];
  const asks = { a1: { parts }, a2: { parts, gate: "spends", gates: ["spends", "irreversible"] }, a3: { parts, gate: "rules", gates: ["rules", "outside"] }, a4: { parts, gate: "rules", gates: ["rules", "deploy"] }, a5: { parts, gate: "outside" } };
  // As the Inbox's one sweep judges a row (`NeedsYou.tsx`, `risky`).
  const risky = (id) => Q.outsideOrDeleting(asks[id]) || S.neverSwept(asks[id]);
  assert.deepEqual(S.bulkSafe(S.sweepRange(IDS, "a1", "a5"), risky), ["a1", "a4"]);
});

test("a sweep's count says what its rows send: never Approve over a no", () => {
  const approve = (id = "p") => ({ id, spec: { kind: "approve", action: "Ship it", does: "Ships", where: "staging", undo: "Revert" } });
  const day = { id: "p", recommended: "fri", spec: { kind: "choice", question: "Which day?", options: [{ id: "fri", label: "Friday" }, { id: "no", label: "No day" }] } };
  const row = (parts, held = () => ({}), notes = () => 0) => A.rowAnswer({ id: "ask", title: "T", state: "open", parts }, held, () => 0, notes);
  const yes = row([approve()]);
  const no = row([approve()], () => ({ picked: ["no"] }));
  const says = (...rows) => A.sweepWords(rows).map((w) => `${w.verb} ${w.n}`).join(" · ");
  assert.equal(says(yes, row([day]), null), "Approve 3", "approvals, a recommended option and an access request");
  assert.equal(says(yes, no, yes), "Approve 2 · Decline 1");
  assert.equal(says(no, no), "Decline 2");
  assert.equal(says(no, row([day], () => ({ picked: ["no"] }))), "Approve 1 · Decline 1", "an option that happens to be called no is a pick, not a no");
  // Notes sent back, and a yes to one part beside a no to another: neither approved nor declined.
  const notes = row([approve()], () => ({}), () => 2);
  assert.equal(notes.ok && notes.parts[0].sendsNotes, true);
  // An approval answered in words approves nothing, whatever the words are.
  const words = row([approve()], () => ({ open: true, words: "Not before the audit is signed" }));
  assert.deepEqual([words.ok, words.says[0], words.parts[0].mine], [true, "Not before the audit is signed", "words"]);
  assert.equal(says(yes, words), "Approve 1 · Answer 1");
  const both = row([approve("a"), approve("b")], (p) => (p === "b" ? { picked: ["no"] } : {}));
  assert.equal(says(yes, no, notes, both), "Approve 1 · Decline 1 · Answer 2");
  assert.equal(says(yes, row([approve("a"), approve("b")], () => ({ picked: ["no"] }))), "Approve 1 · Decline 1", "a no to every part is one row declined");
  assert.equal(says(), "");
});

test("Shift+click takes the asks from the last ticked to the one clicked", () => {
  const at = (id) => S.makeAnchor(IDS, id);
  assert.deepEqual(S.shiftRange(IDS, at("a1"), "a3"), ["a1", "a2", "a3"]);
  assert.deepEqual(S.shiftRange(IDS, at("a5"), "a3"), ["a3", "a4", "a5"]);
  assert.deepEqual(S.shiftRange(IDS, null, "a3"), ["a3"]);
  assert.deepEqual(S.shiftRange(IDS, null, "gone"), []);
  assert.deepEqual(S.makeAnchor(IDS, "a2"), { id: "a2", before: ["a1"], after: ["a3", "a4", "a5"] });
  assert.deepEqual(S.makeAnchor(IDS, "gone"), { id: "gone", before: [], after: [] });
});

// A group of eight, as Needs you holds one: a0 to a7.
const ALL = ["a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7"];
const without = (...gone) => ALL.filter((id) => !gone.includes(id));

test("after a sweep down, the anchor's neighbours bound a Shift+click above and below, never rows it skipped", () => {
  // Swept a1 to a3: the anchor is a3, and all three are answered and gone.
  const anchor = S.makeAnchor(ALL, "a3");
  const left = without("a1", "a2", "a3");
  assert.deepEqual(S.shiftRange(left, anchor, "a0"), ["a0"], "above: a0 alone, never a4 and a5 sliding up");
  assert.deepEqual(S.shiftRange(left, anchor, "a6"), ["a4", "a5", "a6"], "below: from the first after it");
});

test("after a sweep up, the anchor's neighbours bound a Shift+click above and below", () => {
  // Swept a5 up to a3: the anchor is a3; a3, a4 and a5 answered and gone.
  const anchor = S.makeAnchor(ALL, "a3");
  const left = without("a3", "a4", "a5");
  assert.deepEqual(S.shiftRange(left, anchor, "a1"), ["a1", "a2"], "above: up to the last before it");
  assert.deepEqual(S.shiftRange(left, anchor, "a7"), ["a6", "a7"], "below: from the first after it");
});

test("an ask above the anchor withdrawn meanwhile moves nothing onto rows the member did not range over", () => {
  // a4 ticked and answered; a1 withdrawn elsewhere.
  const anchor = S.makeAnchor(ALL, "a4");
  const left = without("a1", "a4");
  assert.deepEqual(S.shiftRange(left, anchor, "a0"), ["a0", "a2", "a3"], "no a5");
  assert.deepEqual(S.shiftRange(left, anchor, "a6"), ["a5", "a6"]);
  // Only five drawn (SHOWN): with a1 gone a row slides in from past the fold, and it still ranges as itself.
  const shown = left.slice(0, 5);
  assert.deepEqual(shown, ["a0", "a2", "a3", "a5", "a6"]);
  assert.deepEqual(S.shiftRange(shown, anchor, "a6"), ["a5", "a6"]);
  assert.deepEqual(S.shiftRange(shown, anchor, "a2"), ["a2", "a3"]);
});

test("the first ask as anchor, gone: a Shift+click below runs from the top", () => {
  const anchor = S.makeAnchor(["a0", "a1", "a2", "a3"], "a0");
  assert.deepEqual(S.shiftRange(["a1", "a2", "a3"], anchor, "a2"), ["a1", "a2"]);
  // And the last as anchor, gone: a Shift+click above runs to the end.
  const last = S.makeAnchor(["a0", "a1", "a2", "a3"], "a3");
  assert.deepEqual(S.shiftRange(["a0", "a1", "a2"], last, "a1"), ["a1", "a2"]);
});

test("a target in the gap, every neighbour gone, or neighbours out of order: the target alone", () => {
  const anchor = S.makeAnchor(ALL, "a3");
  // A new ask raised since lands where a3 stood.
  assert.deepEqual(S.shiftRange(["a0", "a2", "new", "a4", "a5"], anchor, "new"), ["new"]);
  // Every neighbour gone: nothing bounds a range.
  assert.deepEqual(S.shiftRange(["n1", "n2", "n3"], anchor, "n2"), ["n2"]);
  // Before and after now out of their order (the list re-sorted): no range is safe.
  assert.deepEqual(S.shiftRange(["a5", "a0", "a6"], anchor, "a6"), ["a6"]);
});

test("only asks that can be approved as they stand are, each once, in list order", () => {
  const whole = new Set(["a1", "a3", "a4"]);
  const ok = (id) => whole.has(id);
  assert.deepEqual(S.approvable(S.sweepRange(IDS, "a1", "a4"), ok), ["a1", "a3", "a4"]);
  assert.deepEqual(S.approvable(["a3", "a3", "a2"], ok), ["a3"]);
  assert.deepEqual(S.approvable(["a2", "a5"], ok), []);
});

test("a sweep over mixed rows skips the ones with no quick answer, without breaking off", () => {
  // Needs you's Blocking group: a2 has no quick answer (a long form), a4 is opened, a5 is being answered.
  const rows = {
    a1: { quick: true, shut: true, answering: false },
    a2: { quick: false, shut: true, answering: false },
    a3: { quick: true, shut: true, answering: false },
    a4: { quick: true, shut: false, answering: false },
    a5: { quick: true, shut: true, answering: true },
  };
  const ok = (id) => !!rows[id] && rows[id].quick && rows[id].shut && !rows[id].answering;
  // Forward, from a1 over everything: the sweep runs through a2 and a4 and takes a1 and a3.
  assert.deepEqual(S.approvable(S.sweepRange(IDS, "a1", "a5"), ok), ["a1", "a3"]);
  // Backward, from a5 up to a2: a3 alone.
  assert.deepEqual(S.approvable(S.sweepRange(IDS, "a5", "a2"), ok), ["a3"]);
  // Ended on a row that cannot be approved: the rows before it still are.
  assert.deepEqual(S.approvable(S.sweepRange(IDS, "a1", "a2"), ok), ["a1"]);
  // Shift+click from a1 to a4 (opened): a1 and a3.
  assert.deepEqual(S.approvable(S.shiftRange(IDS, S.makeAnchor(IDS, "a1"), "a4"), ok), ["a1", "a3"]);
  // Shift+click with the anchor on a row that cannot be: from there on, the ones that can.
  assert.deepEqual(S.approvable(S.shiftRange(IDS, S.makeAnchor(IDS, "a2"), "a3"), ok), ["a3"]);
  // Nothing approvable in the range: nothing sent.
  assert.deepEqual(S.approvable(S.sweepRange(IDS, "a4", "a5"), ok), []);
});

test("a range of more than one never takes an ask the member answers himself; his single tap does", () => {
  const risky = (id) => id === "a2" || id === "a4";
  assert.deepEqual(S.bulkSafe(IDS, risky), ["a1", "a3", "a5"]);
  assert.deepEqual(S.bulkSafe(["a2", "a3"], risky), ["a3"], "begun on a risky one and dragged on: it is left out");
  assert.deepEqual(S.bulkSafe(["a2"], risky), ["a2"], "a single tick is his own");
  assert.deepEqual(S.bulkSafe([], risky), []);
  // A sweep forward and back, and a Shift range, over mixed rows: never the risky ones, never one with no quick answer.
  const quick = (id) => id !== "a3";
  const take = (range) => S.approvable(S.bulkSafe(range, risky), quick);
  assert.deepEqual(take(S.sweepRange(IDS, "a1", "a5")), ["a1", "a5"]);
  assert.deepEqual(take(S.sweepRange(IDS, "a5", "a2")), ["a5"]);
  assert.deepEqual(take(S.shiftRange(IDS, S.makeAnchor(IDS, "a2"), "a4")), []);
  assert.deepEqual(take(["a4"]), ["a4"]);
});

test("one Undo takes back every answer since its banner showed, each once", () => {
  const a = { ask: "a1", part: "p1" };
  const b = { ask: "a2", part: "p1" };
  const b2 = { ask: "a2", part: "p2" };
  assert.deepEqual(S.mergeAnswers(null, [a]), [a]);
  assert.deepEqual(S.mergeAnswers([a], [b]), [a, b]);
  assert.deepEqual(S.mergeAnswers([a, b], [b, b2]), [a, b, b2]);
  assert.deepEqual(S.mergeAnswers(undefined, []), []);
});

test("a drag across ticks let go off the list's rows answers nothing, as the sidebar's settle sweep does", () => {
  const sw = { current: "a3", ids: ["a1", "a2", "a3", "a4"] };
  // Let go over a row of the list (where it was lit, or past it): it ends where it was last lit.
  assert.equal(S.sweepEnd(sw, "a3", sw.ids), "a3");
  assert.equal(S.sweepEnd(sw, "a4", sw.ids), "a3", "a row under the pointer that was never lit is not where it ends");
  // A row that came under a still pointer since it began (not in `ids`, listed now) is still on the list: no cancel.
  assert.equal(S.sweepEnd(sw, "a9", ["a1", "a3", "a9"]), "a3");
  // A row that left the list meanwhile but was there as it began: on the list as it stood.
  assert.equal(S.sweepEnd(sw, "a2", ["a1", "a3"]), "a3");
  // Off every row (the header, the page's margin, another pane), or over another group's row: nothing.
  assert.equal(S.sweepEnd(sw, null, sw.ids), null);
  assert.equal(S.sweepEnd(sw, undefined, sw.ids), null);
  assert.equal(S.sweepEnd(sw, "b1", sw.ids), null, "another group's row");
});

test("an ask's key and an access request's never meet, and each gives its id back", () => {
  assert.notEqual(S.askKey("x1"), S.reqKey("x1"));
  assert.deepEqual([S.keyId(S.askKey("ask_1")), S.keyId(S.reqKey("irq_1"))], ["ask_1", "irq_1"]);
});

test("the row a sweep has reached: the one under it, or across a group's head the last one crossed", () => {
  // Two groups with a head of 40 between them.
  const rows = [
    { key: "a", top: 100, bottom: 140 },
    { key: "b", top: 140, bottom: 180 },
    { key: "c", top: 220, bottom: 260 },
    { key: "d", top: 260, bottom: 300 },
  ];
  assert.equal(S.rowReached(rows, "a", 150), "b");
  assert.equal(S.rowReached(rows, "a", 140), "b", "an edge is one row's alone");
  assert.equal(S.rowReached(rows, "a", 200), "b", "down over the head: the row above it");
  assert.equal(S.rowReached(rows, "d", 200), "c", "up over the head: the row below it");
  assert.equal(S.rowReached(rows, "a", 900), "d", "past the last row in one move: every row was crossed");
  assert.equal(S.rowReached(rows, "d", 10), "a", "past the first the same");
  assert.equal(S.rowReached(rows, "gone", 200), null, "its first row gone and between rows: nowhere new");
  assert.equal(S.rowReached(rows, "gone", 230), "c");
  assert.equal(S.rowReached([], "a", 200), null);
});

test("one range over access requests and asks keeps their order, and passes over the one that goes by itself", () => {
  const ids = [S.reqKey("1"), S.reqKey("2"), S.askKey("1"), S.askKey("2"), S.askKey("3")];
  const risky = (k) => k === S.askKey("2");
  assert.deepEqual(S.bulkSafe(S.sweepRange(ids, S.reqKey("2"), S.askKey("3")), risky), [S.reqKey("2"), S.askKey("1"), S.askKey("3")]);
  // Shift+click from a request granted since (it left the list) into the asks: from the row that stood after it.
  const anchor = S.makeAnchor(ids, S.reqKey("2"));
  assert.deepEqual(S.shiftRange(ids.filter((k) => k !== S.reqKey("2")), anchor, S.askKey("2")), [S.askKey("1"), S.askKey("2")]);
});
