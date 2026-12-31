// Where a toast about an answer stands while an ask is open (`kit/toastFoot.ts`), with no page: in the answer bar's own
// room, or a pill over the page clear of what is pressed there; and which of its actions give way as it narrows.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const { footPlace, lineRanks, FOOT_GAP, FOOT_OFF, FOOT_PILL, FOOT_CARD } = await load("kit/toastFoot");

const box = (left, top, right, bottom) => ({ left, top, right, bottom });
/** The reading pane beside the Inbox's list at 1440 x 900, its bar docked on its foot. */
const beside = (more = {}) => ({ pane: box(722, 0, 1440, 900), measure: 752, side: 16, lead: 10, bar: box(722, 846, 1440, 900), had: 0, holds: true, clear: [], ...more });

test("in the bar: on the column, in the room the bar makes at its top, its foot where it was", () => {
  const at = footPlace(beside(), 32);
  assert.deepEqual(at, { on: "bar", left: 738, top: 846 - 40 + 10, width: 686, room: 32 + FOOT_GAP, bare: false });
  // The room made: the bar's top is 40 higher, and the toast has not moved.
  assert.deepEqual(footPlace(beside({ bar: box(722, 806, 1440, 900), had: 40 }), 32), at);
  // A taller one (a fault on two lines) takes more room, upward.
  const two = footPlace(beside({ bar: box(722, 806, 1440, 900), had: 40 }), 44);
  assert.equal(two.room, 52);
  assert.equal(two.top, 846 - 52 + 10);
});

test("in a wide pane it keeps the ask's own column", () => {
  const at = footPlace(beside({ pane: box(340, 0, 1440, 900), bar: box(340, 846, 1440, 900) }), 32);
  assert.equal(at.width, 752);
  assert.equal(at.left, 340 + (1100 - 752) / 2);
});

test("over the page: a pill in the middle, on the foot, one width whatever it says", () => {
  const at = footPlace(beside({ bar: null, holds: false }), 44);
  assert.deepEqual(at, { on: "page", left: 738 + (686 - FOOT_PILL) / 2, top: 900 - FOOT_OFF - 44, width: FOOT_PILL, room: 0, bare: true });
  const phone = footPlace(beside({ pane: box(0, 0, 390, 844), bar: null, holds: false }), 44);
  assert.deepEqual([phone.left, phone.width], [16, 358]);
});

test("over the page it stands clear of a bar that comes into view, and of each main button", () => {
  const phone = { pane: box(0, 0, 390, 844), holds: false };
  // Below the fold: nothing to clear. Coming into view: over it.
  assert.equal(footPlace(beside({ ...phone, bar: box(0, 900, 390, 970) }), 44).top, 844 - 12 - 44);
  const over = footPlace(beside({ ...phone, bar: box(0, 800, 390, 870) }), 44);
  assert.equal(over.top + 44, 800 - FOOT_OFF);
  assert.equal(over.bare, false);
  // One button on the foot and one just over it: past both, in whatever order they are said.
  const [a, b] = [box(100, 790, 200, 834), box(100, 720, 200, 764)];
  for (const clear of [[a, b], [b, a]]) assert.equal(footPlace(beside({ ...phone, bar: null, clear }), 44).top + 44, 720 - FOOT_OFF);
  // One beside it, off its own width, is left alone.
  assert.equal(footPlace(beside({ bar: null, holds: false, clear: [box(722, 850, 800, 890)] }), 44).bare, true);
});

test("its Details open it is a card over the page, at the column's end, and the bar makes no room", () => {
  const at = footPlace(beside(), 200, { card: true });
  assert.deepEqual([at.on, at.room, at.width], ["page", 0, FOOT_CARD]);
  assert.equal(at.left + at.width, 738 + 686);
  assert.equal(at.top + 200, 846 - FOOT_OFF);
  assert.equal(footPlace(beside(), 200, { card: true, rtl: true }).left, 738);
  // Taller than the page: its top is still on it.
  assert.equal(footPlace(beside(), 1200, { card: true }).top, FOOT_OFF);
});

test("Undo keeps its place at every width; then a quiet link, then the rest", () => {
  assert.deepEqual(lineRanks([{}, { quiet: true }, { undo: true }]), [3, 2, 1]);
  assert.deepEqual(lineRanks([{ undo: true }]), [1]);
  assert.deepEqual(lineRanks([{}, { undo: true }]), [2, 1]);
  // Nothing to take back (dismissed, a fault): what it offers first is what it is for.
  assert.deepEqual(lineRanks([{}, { quiet: true }]), [1, 2]);
  assert.deepEqual(lineRanks([]), []);
});
