// What comes after the first screen, and when (`shell/ahead.ts`): one part at a time with the page let go between two,
// never while the member types or presses, not before the launch is over; and what they reach for sooner, by itself.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const A = await load("shell/ahead");
const tick = () => new Promise((r) => setImmediate(r));

/** Parts that say when each is asked for; `fails` names the ones that never come. */
function parts(names, said, fails = []) {
  return names.map((name) => {
    let here = false;
    return { name, here: () => here, preload: async () => (said.push(name), await tick(), fails.includes(name) ? Promise.reject(new Error(name)) : (here = true)) };
  });
}

/** The clock by hand: timers fire only as `pass` moves it, what they set off run in between. */
function clock(t) {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  return async (ms) => {
    for (let left = ms; left > 0; left -= 10) {
      for (let i = 0; i < 6; i++) await tick();
      t.mock.timers.tick(Math.min(10, left));
    }
    for (let i = 0; i < 6; i++) await tick();
  };
}

test("in the app: nothing until the launch is over and the sync has settled, then each in turn, then the rest", async (t) => {
  const pass = clock(t);
  const said = [];
  let settled = false;
  const a = A.ahead({ soon: () => parts(["thread", "search"], said), later: () => parts(["board"], said), test: false, settled: () => settled, painted: async () => {} });
  let soon = false, all = false;
  void a.soonIn.then(() => (soon = true));
  void a.allIn.then(() => (all = true));
  a.start();
  await pass(A.LAUNCH_MS + 500);
  assert.deepEqual(said, [], "the sync still on");
  settled = true;
  await pass(150);
  assert.deepEqual(said, ["thread", "search"]);
  assert.deepEqual([soon, all], [true, false]);
  await pass(1600);
  assert.deepEqual([said, all], [["thread", "search", "board"], true]);
});

test("a sync that never settles holds them back only so long", async (t) => {
  const pass = clock(t);
  const said = [];
  A.ahead({ soon: () => parts(["thread"], said), later: () => [], test: false, settled: () => false, painted: async () => {} }).start();
  await pass(A.LAUNCH_MS + A.SETTLE_MOST - 200);
  assert.deepEqual(said, []);
  await pass(400);
  assert.deepEqual(said, ["thread"]);
});

test("under the tests: a moment after the first paint, one after another, one that fails holding up none", async (t) => {
  const pass = clock(t);
  const said = [];
  const a = A.ahead({ soon: () => parts(["thread", "search", "menu"], said, ["search"]), later: () => parts(["board"], said), test: true, settled: () => false, painted: async () => {} });
  let all = false;
  void a.allIn.then(() => (all = true));
  a.start();
  await pass(A.TEST_MS - 20);
  assert.deepEqual(said, []);
  await pass(120);
  assert.deepEqual([said, all], [["thread", "search", "menu", "board"], true]);
});

test("while the member types the next part waits, and comes once they pause; typing on and on, only so long", async (t) => {
  const pass = clock(t);
  const said = [];
  const a = A.ahead({ soon: () => parts(["thread"], said), later: () => [], test: true, settled: () => true, painted: async () => {} });
  a.start();
  for (let i = 0; i < 20; i++) (a.busy(), await pass(50));
  assert.deepEqual(said, []);
  await pass(A.QUIET_MS + 100);
  assert.deepEqual(said, ["thread"]);

  const on = [];
  const b = A.ahead({ soon: () => parts(["thread"], on), later: () => [], test: true, settled: () => true, painted: async () => {} });
  b.start();
  for (let i = 0; i < (A.QUIET_MOST + 400) / 50; i++) (b.busy(), await pass(50));
  assert.deepEqual(on, ["thread"]);
});

test("rushed: at once, still one after another, whatever it was waiting on", async (t) => {
  const pass = clock(t);
  const said = [];
  const a = A.ahead({ soon: () => parts(["thread", "search"], said), later: () => parts(["board"], said), test: false, settled: () => false, painted: async () => {} });
  a.start();
  await pass(100);
  a.busy();
  a.rush();
  await pass(30);
  assert.deepEqual(said, ["thread", "search"]);
});

test("one already here is not asked for again", async (t) => {
  const pass = clock(t);
  const said = [];
  const [thread, search] = parts(["thread", "search"], said);
  await thread.preload();
  A.ahead({ soon: () => [thread, search], later: () => [], test: true, settled: () => true, painted: async () => {} }).start();
  await pass(A.TEST_MS + 100);
  assert.deepEqual(said, ["thread", "search"]);
});

// ── What the member does ──────────────────────────────────────────────────────────────────────────────────────────

/** A page as far as `wakeOn` reads one: elements that answer `closest` by the selectors they stand for. */
class El {
  constructor(is, parent = null) {
    Object.assign(this, { is, parent, isConnected: true, got: [] });
  }
  closest(sel) {
    for (let e = this; e; e = e.parent) if (e.is.some((s) => sel.split(", ").includes(s))) return e;
    return null;
  }
  dispatchEvent(e) {
    this.got.push(e);
    return true;
  }
}
class Ev {
  constructor(type, o) {
    Object.assign(this, { type }, o);
  }
}
function page(t) {
  const was = [globalThis.Element, globalThis.PointerEvent];
  Object.assign(globalThis, { Element: El, PointerEvent: Ev });
  t.after(() => Object.assign(globalThis, { Element: was[0], PointerEvent: was[1] }));
  const heard = new Map();
  let selection = [];
  const doc = {
    defaultView: null,
    addEventListener: (k, f) => heard.set(k, f),
    removeEventListener: (k) => heard.delete(k),
    getSelection: () => ({ isCollapsed: !selection.length, rangeCount: selection.length, getRangeAt: (i) => ({ cloneRange: () => selection[i] }), removeAllRanges: () => (selection = []), addRange: (r) => selection.push(r) }),
  };
  const said = [];
  const [thread, hover, menu] = parts(["thread", "hover", "menu"], said);
  const did = [];
  const stop = A.wakeOn(doc, { rush: () => did.push("rush"), busy: () => did.push("busy") }, { thread, hover, menu });
  const fire = (type, target, o = {}) => {
    const e = { type, target, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, button: 0, ...o };
    heard.get(type)?.(e);
    return e;
  };
  return { said, did, fire, stop, heard, select: (r) => (selection = r), selected: () => selection, settle: async () => { for (let i = 0; i < 4; i++) await new Promise((r) => setTimeout(r, 1)); } };
}

test("typing in the composer, or pressing it, asks for nothing; sending asks for the thread's pane alone", (t) => {
  const p = page(t);
  const words = new El(["div"], new El([".cmp"]));
  p.fire("pointerdown", words);
  for (const key of ["h", "i", "Backspace", "Tab", "Shift"]) p.fire("keydown", words, { key });
  p.fire("keydown", words, { key: "Enter", shiftKey: true });
  assert.deepEqual([p.said, new Set(p.did)], [[], new Set(["busy"])]);
  p.fire("keydown", words, { key: "Enter" });
  assert.deepEqual([p.said, p.did.includes("rush")], [["thread"], false]);
});

test("a press or a walk of the keys anywhere else asks for the rest; a letter or a modifier alone does not", (t) => {
  const p = page(t);
  const body = new El(["body"]);
  for (const key of ["a", "Shift", "Meta"]) p.fire("keydown", body, { key });
  assert.ok(!p.did.includes("rush"));
  p.fire("keydown", body, { key: "Tab" });
  p.fire("pointerdown", body);
  assert.equal(p.did.filter((d) => d === "rush").length, 2);
  assert.deepEqual(p.said, []);
});

test("pointing at a thread asks for its pane; at a chip, for its card, which hears the pointer once it is in", async (t) => {
  const p = page(t);
  p.fire("pointerover", new El(["div"], new El(["li.trw"])), { pointerType: "mouse" });
  assert.deepEqual(p.said, ["thread"]);
  const chip = new El(["[data-entity]"]);
  p.fire("pointerover", chip, { pointerType: "touch" });
  assert.deepEqual(p.said, ["thread"], "a finger hovers over nothing");
  p.fire("pointerover", chip, { pointerType: "mouse", clientX: 4, clientY: 5 });
  await p.settle();
  assert.deepEqual([p.said, chip.got.map((e) => [e.type, e.clientX])], [["thread", "hover"], [["pointerover", 4]]]);
  const left = new El(["[data-entity]"]);
  const q = page(t);
  q.fire("pointerover", left, { pointerType: "mouse" });
  q.fire("pointerover", new El(["div"]), { pointerType: "mouse" });
  await q.settle();
  assert.deepEqual(left.got, [], "gone from it meanwhile");
});

test("a right click before the menu is in: the browser's stays away, and ours opens there as it lands", async (t) => {
  const p = page(t);
  const row = new El(["li.trw[data-row-id]"]);
  const word = { startContainer: { isConnected: true }, intersectsNode: () => true };
  p.fire("pointerdown", row, { button: 2 });
  // A Mac has picked the word under the pointer by the time it sends the menu.
  p.select([word]);
  const e = p.fire("contextmenu", row, { button: 2, clientX: 7, clientY: 8, pointerType: "mouse" });
  assert.ok(e.defaultPrevented);
  await p.settle();
  assert.deepEqual(row.got.map((x) => [x.type, x.button, x.clientX, x.clientY, x.cancelable]), [["contextmenu", 2, 7, 8, true]]);
  assert.deepEqual(p.selected(), [], "that word is let go of");
  p.fire("contextmenu", row, { button: 2 });
  assert.equal(row.got.length, 1, "in, it hears its own");
});

test("the browser's own menu stands where ours never would: a field, a link in a message, chosen words, Shift, a finger, nothing of ours", async (t) => {
  const row = () => new El(["li.trw[data-row-id]"]);
  const word = { startContainer: { isConnected: true }, intersectsNode: () => true };
  for (const [why, target, o, before] of [
    ["a field", new El(["input"], row())],
    ["a link in a message", new El(["a[href]"], new El(["article.ag[data-k]"]))],
    ["Shift", row(), { shiftKey: true }],
    ["a finger", row(), { pointerType: "touch" }],
    ["chosen words", row(), {}, [word]],
    ["nothing of ours", new El(["div"])],
  ]) {
    const p = page(t);
    if (before) p.select(before);
    p.fire("pointerdown", target, { button: 2 });
    const e = p.fire("contextmenu", target, { button: 2, ...o });
    await p.settle();
    assert.deepEqual([e.defaultPrevented, target.got.length, p.said.includes("menu")], [false, 0, false], why);
  }
});

test("a menu asked for and then left (a press, a key) does not open; stopped, nothing is heard", async (t) => {
  const p = page(t);
  const row = new El(["li.trw[data-row-id]"]);
  p.fire("contextmenu", row, { button: 2 });
  p.fire("keydown", new El(["body"]), { key: "Escape" });
  await p.settle();
  assert.deepEqual(row.got, []);
  p.stop();
  assert.equal(p.heard.size, 0);
});
