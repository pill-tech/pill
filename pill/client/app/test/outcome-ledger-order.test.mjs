// How a project's outcomes are put in order by hand on its Overview (outcome/order.ts): where a row held lands, over rows
// of any height, and where the keys and the Move menu take one. Pure.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const O = await load("outcome/order");

/** Rows laid out in `order`, one under another, each as tall as `heights` says. */
const laid = (order, heights) => {
  let top = 0;
  return order.map((id) => ({ id, top, height: heights[id], ...(top += heights[id], {}) }));
};
const IDS = ["a", "b", "c", "d"];
const EVEN = { a: 40, b: 40, c: 40, d: 40 };

test("over itself nothing changes; past a row's middle it goes after it, before it otherwise", () => {
  const rows = laid(IDS, EVEN);
  assert.deepEqual(O.landingAt(rows, "b", 60), IDS, "on itself");
  assert.deepEqual(O.landingAt(rows, "a", 95), ["b", "a", "c", "d"], "short of c's middle: before c");
  assert.deepEqual(O.landingAt(rows, "a", 59), IDS, "short of b's middle");
  assert.deepEqual(O.landingAt(rows, "a", 61), ["b", "a", "c", "d"], "past b's middle");
  assert.deepEqual(O.landingAt(rows, "d", 61), ["a", "b", "d", "c"], "up, past b's middle: after it");
  assert.deepEqual(O.landingAt(rows, "d", 59), ["a", "d", "b", "c"], "up, short of it: before it");
});

test("above the first row is first and below the last is last, however far: Later, Other and the empty page count", () => {
  const rows = laid(IDS, EVEN);
  for (const y of [-1, -900]) assert.deepEqual(O.landingAt(rows, "c", y), ["c", "a", "b", "d"]);
  for (const y of [160, 9_000]) assert.deepEqual(O.landingAt(rows, "b", y), ["a", "c", "d", "b"]);
  assert.deepEqual(O.landingAt(rows, "a", -5), IDS);
  assert.deepEqual(O.landingAt(rows, "d", 500), IDS);
});

test("asked again with the rows it made and the same y, it answers the same, whatever the rows' heights", () => {
  const sizes = [40, 44, 60, 120, 64];
  let looked = 0;
  for (let n = 0; n < sizes.length ** 4; n++) {
    const heights = Object.fromEntries(IDS.map((id, i) => [id, sizes[Math.floor(n / sizes.length ** i) % sizes.length]]));
    const end = IDS.reduce((sum, id) => sum + heights[id], 0);
    for (const moving of IDS)
      for (let y = -10; y <= end + 10; y += 7) {
        const once = O.landingAt(laid(IDS, heights), moving, y);
        assert.deepEqual(O.landingAt(laid(once, heights), moving, y), once, JSON.stringify({ heights, moving, y }));
        looked++;
      }
  }
  assert.ok(looked > 10_000);
});

test("Home and End go to the ends, the arrows one place, and a key with a modifier is not the list's", () => {
  const key = (k, held = {}) => O.moveOfKey({ key: k, altKey: false, ctrlKey: false, metaKey: false, shiftKey: false, ...held });
  assert.deepEqual(["ArrowUp", "ArrowDown", "Home", "End", "Enter", "a"].map((k) => key(k)), ["up", "down", "top", "bottom", null, null]);
  for (const held of ["altKey", "ctrlKey", "metaKey", "shiftKey"]) assert.equal(key("ArrowUp", { [held]: true }), null, held);
});

test("the four moves, and which of them would do nothing at either end", () => {
  const all = (at, of) => O.MOVES.map((m) => O.movedTo(m, at, of));
  assert.deepEqual(O.MOVES, ["top", "up", "down", "bottom"]);
  assert.deepEqual(all(2, 5), [0, 1, 3, 4]);
  assert.deepEqual(all(0, 5), [null, null, 1, 4]);
  assert.deepEqual(all(4, 5), [0, 3, null, null]);
  assert.deepEqual(all(0, 1), [null, null, null, null], "one alone has nowhere to go");
  assert.deepEqual(all(-1, 5), [null, null, null, null], "one that is not there");
  assert.deepEqual(O.moveId(IDS, "d", 0), ["d", "a", "b", "c"]);
  assert.deepEqual(O.moveId(IDS, "a", 99), ["b", "c", "d", "a"]);
  assert.deepEqual(O.moveId(IDS, "x", 0), IDS);
});

test("rows are drawn in the order asked for; one it does not name keeps its place after them, one gone is left out", () => {
  const rows = IDS.map((id) => ({ id }));
  const by = (ids) => O.inOrder(rows, ids, (r) => r.id).map((r) => r.id);
  assert.deepEqual(by(null), IDS);
  assert.deepEqual(by(["d", "b", "gone"]), ["d", "b", "a", "c"]);
});
