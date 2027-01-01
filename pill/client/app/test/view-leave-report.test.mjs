// When a View's own `leave` is told against it (views/leaveReport.ts): held `UNLOAD_SETTLE_MS`, never sent if the app's
// window is going by then or the View's screen was left, and sent all the same from a tab that is only hidden. In a real
// browser, with the hub's record of it: view-close-leave-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";
import { FakeEvent, Target, fakeClock } from "./sidebar-pages-dom.mjs";

const [{ makeLeaveReport }, { UNLOAD_SETTLE_MS }] = await loadMany(["views/leaveReport", "shell/frameGuard"]);
const HEARD = ["beforeunload", "pagehide", "pageshow", "focus"];

function setup(clock = fakeClock()) {
  const ear = new Target();
  ear.document = new Target();
  ear.document.visibilityState = "visible";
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
    /** The app's document is `v` from now on, and says so. */
    show: (v) => {
      ear.document.visibilityState = v;
      ear.document.dispatchEvent(new FakeEvent("visibilitychange"));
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

test("pagehide heard before the leave: dropped at once, a second leave too", () => {
  const s = setup();
  s.fire("pagehide");
  s.schedule("first");
  s.schedule("second");
  assert.equal(s.clock.pending, 0, "nothing waits");
  s.clock.advance(10 * UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, []);
});

test("beforeunload, leaves, then pagehide, at once or later: the app went, and none is told", () => {
  for (const wait of [[], [0], [0, UNLOAD_SETTLE_MS - 1]]) {
    const s = setup();
    s.fire("beforeunload");
    s.schedule("first");
    s.schedule("second");
    for (const ms of wait) s.clock.advance(ms);
    s.fire("pagehide");
    assert.equal(s.clock.pending, 0);
    s.clock.advance(10 * UNLOAD_SETTLE_MS);
    assert.deepEqual(s.sent, [], `pagehide after ${wait}`);
  }
});

test("a cancelled beforeunload: a leave right after it is told, once, counted from the app's next turn", () => {
  const s = setup();
  s.fire("beforeunload");
  s.schedule("in its turn");
  // A "Leave site?" dialog holds the timers: however long it was open, the wait starts as it closes.
  s.clock.advance(60_000);
  s.schedule("as it closes");
  s.clock.advance(UNLOAD_SETTLE_MS - 1);
  assert.deepEqual(s.sent, [], "not while the app may still go");
  s.clock.advance(1);
  assert.deepEqual(s.sent, ["in its turn", "as it closes"]);
  s.schedule("later");
  s.clock.advance(UNLOAD_SETTLE_MS);
  s.clock.advance(10 * UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["in its turn", "as it closes", "later"]);
  assert.equal(s.clock.pending, 0);
});

test("a second beforeunload drops what the first held, and holds anew", () => {
  const s = setup();
  s.fire("beforeunload");
  s.schedule("before it");
  s.clock.advance(0);
  s.clock.advance(UNLOAD_SETTLE_MS - 1);
  s.fire("beforeunload");
  s.schedule("after it");
  s.clock.advance(0);
  s.clock.advance(UNLOAD_SETTLE_MS - 1);
  assert.deepEqual(s.sent, []);
  s.clock.advance(1);
  assert.deepEqual(s.sent, ["after it"]);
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

// iOS Safari and a home-screen app may say a return with one of these alone.
const RETURNS = {
  pageshow: (s) => s.fire("pageshow"),
  "visibilitychange alone": (s) => s.show("visible"),
  "focus alone": (s) => {
    s.ear.document.visibilityState = "visible";
    s.fire("focus", s.ear);
  },
};
for (const [how, back] of Object.entries(RETURNS)) {
  test(`put away, then back by ${how}: quiet until it has settled, then told again`, () => {
    const s = setup();
    s.show("hidden");
    s.fire("pagehide");
    s.clock.advance(60_000);
    back(s);
    s.schedule("said as it was put away");
    s.clock.advance(0);
    s.clock.advance(UNLOAD_SETTLE_MS - 1);
    s.schedule("just back");
    // Said again by another event: the settling is not begun anew.
    s.fire("focus", s.ear);
    s.show("visible");
    s.clock.advance(1);
    assert.equal(s.clock.pending, 0, "settled, and nothing held");
    s.schedule("settled");
    s.clock.advance(UNLOAD_SETTLE_MS);
    assert.deepEqual(s.sent, ["settled"]);
  });
}

test("put away: no return while the page says it is hidden, as it hides, or by an element's focus", () => {
  const s = setup();
  s.fire("pagehide");
  s.show("hidden");
  s.fire("focus", s.ear);
  assert.equal(s.clock.pending, 0);
  s.ear.document.visibilityState = "visible";
  s.fire("focus", new Target());
  assert.equal(s.clock.pending, 0);
  s.schedule("away");
  s.clock.advance(10 * UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, []);
});

test("focus and being seen again, with the app never put away, hold nothing back and settle nothing early", () => {
  const s = setup();
  s.schedule("a");
  s.show("hidden");
  s.show("visible");
  s.fire("focus", s.ear);
  assert.equal(s.clock.pending, 1, "only the report waits");
  s.clock.advance(UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["a"]);
});

test("a clock that runs at once what it is given: each told once, nothing kept as still to run, and it settles", () => {
  const cleared = [];
  const s = setup({ set: (fn) => (fn(), "ran"), clear: (t) => cleared.push(t) });
  s.schedule("a");
  s.fire("beforeunload");
  s.schedule("after a beforeunload");
  s.fire("pagehide");
  s.schedule("away");
  s.fire("pageshow");
  s.schedule("back");
  s.report.stop();
  assert.deepEqual(s.sent, ["a", "after a beforeunload", "back"]);
  assert.deepEqual(cleared, []);
});

for (const [what, act] of Object.entries({ "stops the report": (s) => s.report.stop(), "puts the app away": (s) => s.fire("pagehide") })) {
  test(`a clock that runs its waits at once: a send that ${what} is the last of those heard since beforeunload`, () => {
    // The app's next turn is the test's to run; a wait of any length is over as it is set.
    const turns = [];
    const s = setup({ set: (fn, ms) => (ms ? fn() : turns.push(fn), "set"), clear: () => {} });
    s.fire("beforeunload");
    s.report.schedule(() => {
      s.sent.push("first");
      act(s);
    });
    s.schedule("second");
    assert.deepEqual(s.sent, [], "both held until the app's next turn");
    assert.equal(turns.length, 1);
    turns[0]();
    assert.deepEqual(s.sent, ["first"]);
  });
}

test("the page's first pageshow holds nothing back", () => {
  const s = setup();
  s.schedule();
  s.fire("pageshow");
  s.clock.advance(UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["a"]);
});

test("a tab only hidden is still told on", () => {
  const s = setup();
  s.schedule("then hidden");
  s.show("hidden");
  s.schedule("while hidden");
  s.clock.advance(UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, ["then hidden", "while hidden"]);
});

test("stop: what waits is never sent, nothing is listened for or timed, and nothing is taken after", () => {
  const s = setup();
  for (const type of HEARD) assert.equal(s.ear.count(type), 1, type);
  assert.equal(s.ear.document.count("visibilitychange"), 1);
  s.schedule("one");
  s.schedule("two");
  s.report.stop();
  assert.equal(s.clock.pending, 0);
  for (const type of HEARD) assert.equal(s.ear.count(type), 0, type);
  assert.equal(s.ear.document.count("visibilitychange"), 0);
  s.schedule("after");
  assert.equal(s.clock.pending, 0);
  s.clock.advance(10 * UNLOAD_SETTLE_MS);
  assert.deepEqual(s.sent, []);

  const settling = setup();
  settling.fire("beforeunload");
  settling.schedule();
  settling.report.stop();
  assert.equal(settling.clock.pending, 0, "the settling ends too");
  settling.clock.advance(10 * UNLOAD_SETTLE_MS);
  assert.deepEqual(settling.sent, []);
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
