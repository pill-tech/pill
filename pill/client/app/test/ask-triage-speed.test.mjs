// Instant ask answering (30 Dec 2026), as pure modules: the panes the Inbox keeps drawn (asks/askPanesModel.ts), the asks
// whose answer is given and still to be sent (asks/leaving.ts, asks/sendRow.ts `answerBehind`), the visit that opens the
// first thing that waits (asks/inboxVisit.ts), and which of a part's own answers move on at once (asks/ownParts.ts). In
// the real app: ask-triage-speed-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const P = await load("asks/askPanesModel");
const V = await load("asks/inboxVisit");
const O = await load("asks/ownParts");

const ids = (s) => s.order.map((p) => p.id);

test("the ask that comes next is shown as it was drawn ahead, never made again", () => {
  let s = P.openPane(P.NO_ASK_PANES, "a");
  assert.deepEqual([ids(s), s.live.id], [["a"], "a"]);
  s = P.readyPanes(s, ["b", "c", "d"], 2);
  assert.deepEqual(ids(s), ["a", "b", "c"]);
  const b = s.order[1];
  const next = P.openPane(s, "b");
  assert.equal(next.live, b, "the very pane drawn ahead");
  assert.equal(next.order, s.order, "no pane moves in the page, none is made or let go in that step");
  // At rest: the one left goes, and another is drawn ahead.
  const rested = P.readyPanes(next, ["c", "d"], 2);
  assert.deepEqual(ids(rested), ["b", "c", "d"]);
  assert.equal(rested.order[0], b);
  assert.equal(P.readyPanes(rested, ["c", "d"], 2), rested, "nothing changed: the same object");
});

test("an ask left is drawn afresh when it is opened again, even before the page rested", () => {
  const a = P.openPane(P.NO_ASK_PANES, "a");
  const b = P.openPane(P.readyPanes(a, ["b"], 1), "b");
  const back = P.openPane(b, "a");
  assert.notEqual(back.live, a.live, "another visit");
  assert.equal(back.live.id, "a");
  assert.equal(back.order[0], back.live, "a pane made for the screen comes first in the page");
  assert.deepEqual(ids(P.readyPanes(back, ["b"], 1)), ["a", "b"], "the two left are gone, and the next is drawn again");
});

test("nothing open keeps nothing; none asked for draws none ahead", () => {
  const a = P.readyPanes(P.openPane(P.NO_ASK_PANES, "a"), ["b"], 1);
  assert.deepEqual(ids(P.openPane(a, null)), []);
  assert.deepEqual(ids(P.readyPanes(a, [], 2)), ["a"]);
  assert.deepEqual(ids(P.readyPanes(a, ["a", "b"], 1)), ["a", "b"], "never the one on screen twice");
  assert.equal(P.readyPanes(P.NO_ASK_PANES, ["a"], 1), P.NO_ASK_PANES);
});

test("a visit to the Inbox opens the first thing once: closed, it stays closed until the Inbox is come back to or another is turned to", () => {
  V.visiting("away");
  V.visiting({ scope: null, open: false });
  assert.equal(V.mayOpenFirst(null), true);
  V.visitDecided(null);
  V.visiting({ scope: null, open: true });
  V.visiting({ scope: null, open: false });
  assert.equal(V.mayOpenFirst(null), false, "closed, or left with Escape");
  V.visiting({ scope: "prj_1", open: false });
  assert.equal(V.mayOpenFirst("prj_1"), true, "another Inbox is another visit");
  V.visiting({ scope: "prj_1", open: true });
  V.visiting({ scope: "prj_1", open: false });
  assert.equal(V.mayOpenFirst("prj_1"), false, "something was opened there by hand");
  V.visiting("away");
  V.visiting({ scope: null, open: false });
  assert.equal(V.mayOpenFirst(null), true, "come back to");
});

test("a part's own answer moves on at once only where nothing is done until the hub says so", () => {
  const part = (kind) => ({ spec: { kind } });
  const no = { kind: "no" };
  const yes = { kind: "yes" };
  for (const k of ["preflight_approval", "outward_draft", "computer_use", "connect"]) assert.equal(O.ownGoesAtOnce(part(k), no), true, `${k}: a no`);
  assert.equal(O.ownGoesAtOnce(part("preflight_approval"), yes), true);
  assert.equal(O.ownGoesAtOnce(part("outward_draft"), yes), false, "a message is out only once the hub says it is");
  for (const k of ["secret", "secret_lease", "vault_unlock", "card_save"]) for (const v of [yes, no]) assert.equal(O.ownGoesAtOnce(part(k), v), false, `${k}: never drawn ahead (predict.ts)`);
  assert.equal(O.ownGoesAtOnce(part("choice"), { kind: "chosen", options: ["allow_once"] }), false, "a link shared");
});
