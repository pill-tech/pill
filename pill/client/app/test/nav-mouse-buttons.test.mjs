// A mouse's fourth and fifth buttons (`shell/navKeys.ts`): the app's one Back and its Forward, one step a press whether the
// browser says it by `mouseup`, by `auxclick` or by both; under a sheet or a menu neither the app nor the browser moves; left
// to the browser while the app is covered, with a key held, or when there is nowhere to go. In a real Chrome: test/crumbs-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

globalThis.location = { hash: "#/" };
globalThis.history = { state: null, length: 1, pushState() {}, replaceState() {}, go() {} };
globalThis.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
const K = await load("shell/navKeys", { "../sync": "const the = () => ({});", "./sync": "const the = () => ({ view() {} }), warm = () => {};" });

function rig({ back = () => true, forward = () => true, paused = () => false, over = [] } = {}) {
  const on = {};
  const win = { addEventListener: (t, f) => void (on[t] = f), removeEventListener: (t, f) => void (on[t] === f && delete on[t]) };
  const doc = { activeElement: null, querySelectorAll: (sel) => (String(sel).includes("popover") ? over : []) };
  const went = [];
  const stop = K.installNavKeys(win, doc, { back: () => back() && !!went.push("back"), forward: () => forward() && !!went.push("forward"), paused });
  const say = (type, button, more = {}) => {
    const e = { type, button, defaultPrevented: false, ...more, preventDefault: () => void (e.defaultPrevented = true) };
    on[type]?.(e);
    return e.defaultPrevented;
  };
  return { went, say, on, stop };
}

test("each button goes its way once a press, whichever of the two events says it", () => {
  const r = rig();
  r.say("mousedown", 3);
  assert.deepEqual([r.say("mouseup", 3), r.say("auxclick", 3)], [true, true], "both taken from the browser");
  assert.deepEqual(r.went, ["back"], "one step");
  r.say("mousedown", 3);
  r.say("mouseup", 3);
  r.say("auxclick", 3);
  assert.deepEqual(r.went, ["back", "back"], "a second press, a second step");
  r.say("mousedown", 4);
  assert.equal(r.say("auxclick", 4), true, "the click alone is the press");
  assert.deepEqual(r.went, ["back", "back", "forward"]);
  for (const b of [0, 1, 2]) assert.deepEqual([r.say("mouseup", b), r.say("auxclick", b)], [false, false], `button ${b}`);
  assert.equal(r.went.length, 3);
});

test("nowhere to go, or the app covered: the browser's, and nothing moves", () => {
  let tried = 0;
  const none = rig({ back: () => (tried++, false) });
  assert.deepEqual([none.say("mouseup", 3), none.say("auxclick", 3)], [false, false]);
  assert.deepEqual([none.went, tried], [[], 1], "one press, asked once");
  assert.equal(rig({ paused: () => true }).say("mouseup", 3), false);
});

test("under a sheet, a dialog or a menu: nothing moves, not the browser's page behind it either", () => {
  const menu = { matches: () => false, getClientRects: () => [1], closest: () => null };
  const over = [menu];
  const r = rig({ over });
  for (const b of [3, 4]) assert.deepEqual([r.say("mousedown", b), r.say("mouseup", b), r.say("auxclick", b)].slice(1), [true, true], `button ${b}`);
  assert.equal(r.say("mouseup", 0), false, "any other button is the page's");
  // Closed by that very press: its own click is no second press.
  r.say("mouseup", 3);
  over.length = 0;
  assert.equal(r.say("auxclick", 3), true);
  assert.deepEqual(r.went, []);
});

test("a press something nearer took, or made with a key held, is not the app's", () => {
  const r = rig();
  r.say("mousedown", 3);
  assert.equal(r.say("mouseup", 3, { defaultPrevented: true }), true);
  assert.equal(r.say("auxclick", 3), true, "the same press");
  assert.deepEqual(r.went, []);
  for (const held of ["metaKey", "ctrlKey", "altKey", "shiftKey"]) {
    r.say("mousedown", 3);
    assert.deepEqual([r.say("mouseup", 3, { [held]: true }), r.say("auxclick", 3, { [held]: true })], [false, false], held);
  }
  assert.deepEqual(r.went, []);
  r.say("mousedown", 3);
  r.say("mouseup", 3);
  assert.deepEqual(r.went, ["back"], "the next one is");
});

test("stopped, it listens for none of them", () => {
  const r = rig();
  r.stop();
  assert.deepEqual(Object.keys(r.on), []);
});
