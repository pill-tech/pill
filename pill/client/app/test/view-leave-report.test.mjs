// When a View's own `leave` is told against it (views/leaveReport.ts): held `UNLOAD_SETTLE_MS`, never sent if the app's
// window is going by then or the View's screen was left, and sent all the same from a tab that is only hidden. In a real
// browser, with the hub's record of it: view-close-leave-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";
import { FakeEvent, Target, fakeClock } from "./sidebar-pages-dom.mjs";

const [{ makeLeaveReport }, { UNLOAD_SETTLE_MS }] = await loadMany(["views/leaveReport", "shell/frameGuard"]);
const HEARD = ["beforeunload", "pagehide", "pageshow"];

function setup() {
  const ear = new Target();
  ear.document = new Target();
  ear.document.visibilityState = "visible";
  const clock = fakeClock();
  const sent = [];
  const report = makeLeaveReport({ ear, clock });
  return {
    ear,
    clock,
    sent,
    report,
    /** The app's window hears `type`, dispatched at `target` (its own document unless another is named). */
    fire: (type, target = ear.document) => {
      const e = new FakeEvent(type);
      e.target = target;
      ear.dispatchEvent(e);
    },
    schedule: (name = "a") => report.schedule(() => sent.push(name)),
  };
}

test("the app stays: told once, UNLOAD_SETTLE_MS on", () => {
  const s = setup();
  s.schedule();
  s.clock.advance(UNLOAD_SETTLE_MS - 1);
  assert.deepEqual(s.sent, []);
  s.clock.advance(1);
  assert.deepEqual(s.sent, ["a"]);
  s.clock.advance(10 * UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["a"]);
  assert.equal(s.clock.pending, 0);
});

for (const type of ["beforeunload", "pagehide"]) {
  test(`${type} heard after the leave, before it is told: never told`, () => {
    const s = setup();
    s.schedule();
    s.clock.advance(UNLOAD_SETTLE_MS - 1);
    s.fire(type);
    s.clock.advance(10 * UNLOAD_SETTLE_MS);
    assert.deepEqual(s.sent, []);
  });

  test(`${type} heard before the leave: dropped at once, a second leave too`, () => {
    const s = setup();
    s.fire(type);
    const was = s.clock.pending;
    s.schedule("first");
    s.schedule("second");
    assert.equal(s.clock.pending, was, "nothing waits");
    s.clock.advance(10 * UNLOAD_SETTLE_MS);
    assert.deepEqual(s.sent, []);
  });

  test(`${type} dispatched at an element in the page is not the app's window going`, () => {
    const s = setup();
    s.fire(type, new Target());
    s.schedule("before");
    s.fire(type, new Target());
    s.clock.advance(UNLOAD_SETTLE_MS);
    assert.deepEqual(s.sent, ["before"]);
  });

  test(`${type} with the window itself as its target counts`, () => {
    const s = setup();
    s.schedule();
    s.fire(type, s.ear);
    s.clock.advance(10 * UNLOAD_SETTLE_MS);
    assert.deepEqual(s.sent, []);
  });
}

test("a cancelled beforeunload: a leave is told again once it has settled, counted from the app's next turn", () => {
  const s = setup();
  s.fire("beforeunload");
  // A "Leave site?" dialog holds the timers: however long it was open, the wait starts as it closes.
  s.clock.advance(60_000);
  s.schedule("as it closes");
  s.clock.advance(UNLOAD_SETTLE_MS - 1);
  s.schedule("too soon");
  s.clock.advance(1);
  s.schedule("settled");
  s.clock.advance(UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["settled"]);
});

test("a second beforeunload starts the settling anew", () => {
  const s = setup();
  s.fire("beforeunload");
  s.clock.advance(0);
  s.clock.advance(UNLOAD_SETTLE_MS - 1);
  s.fire("beforeunload");
  s.clock.advance(0);
  s.clock.advance(UNLOAD_SETTLE_MS - 1);
  s.schedule("too soon");
  s.clock.advance(1);
  s.schedule("settled");
  s.clock.advance(UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["settled"]);
});

test("put away (pagehide): quiet however long, then told again once settled after pageshow", () => {
  const s = setup();
  s.fire("beforeunload");
  s.fire("pagehide");
  assert.equal(s.clock.pending, 0, "nothing settles while it is away");
  s.clock.advance(60_000);
  s.schedule("away");
  s.fire("pageshow", new Target());
  assert.equal(s.clock.pending, 0, "an element's pageshow is not the window's");
  s.fire("pageshow");
  s.clock.advance(0);
  s.schedule("just back");
  s.clock.advance(UNLOAD_SETTLE_MS);
  s.schedule("settled");
  s.clock.advance(UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["settled"]);
});

test("the page's first pageshow holds nothing back", () => {
  const s = setup();
  s.schedule();
  s.fire("pageshow");
  s.clock.advance(UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["a"]);
});

test("a tab only hidden is still told on", () => {
  const s = setup();
  const hide = () => {
    s.ear.document.visibilityState = "hidden";
    s.ear.document.dispatchEvent(new FakeEvent("visibilitychange"));
    s.fire("visibilitychange");
  };
  s.schedule("then hidden");
  hide();
  s.schedule("while hidden");
  s.clock.advance(UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["then hidden", "while hidden"]);
});

test("stop: what waits is never sent, nothing is listened for or timed, and nothing is taken after", () => {
  const s = setup();
  for (const type of HEARD) assert.equal(s.ear.count(type), 1, type);
  s.schedule("one");
  s.schedule("two");
  s.report.stop();
  assert.equal(s.clock.pending, 0);
  for (const type of HEARD) assert.equal(s.ear.count(type), 0, type);
  s.schedule("after");
  assert.equal(s.clock.pending, 0);
  s.clock.advance(10 * UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, []);

  const settling = setup();
  settling.fire("beforeunload");
  settling.report.stop();
  assert.equal(settling.clock.pending, 0, "the settling ends too");
});

test("several held at once: each told in its turn, or all dropped together", () => {
  const s = setup();
  s.schedule("a");
  s.clock.advance(400);
  s.schedule("b");
  s.clock.advance(UNLOAD_SETTLE_MS - 400);
  assert.deepEqual(s.sent, ["a"], "one told leaves the other waiting");
  s.schedule("c");
  s.fire("pagehide");
  assert.equal(s.clock.pending, 0);
  s.clock.advance(10 * UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["a"]);
});
