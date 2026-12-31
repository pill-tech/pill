// A machine's At once (settings/atOnce, Places' node page): what a typed field keeps, how far a press or a key steps
// it, and the sends out to the hub (PlaceAtOnceSends), one at a time with the latest step held and only its own echo
// let through; and the press both steppers share (StepPress), whose release may be heard late. No browser and no hub, so
// the PR CI's no-browser lane runs it; places.test.mjs and roles.test.mjs drive the steppers themselves.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const J = JSON.stringify;

test("At once: what a typed field keeps, and how far a press or a key steps it from the kept number", async (t) => {
  const { keptNumber, stepOf, steppedFrom } = await load("settings/atOnce");
  await t.test("a typed field keeps a whole number from 1 to 999, else nothing", () => {
    for (const [raw, want] of [["7", 7], [" 12 ", 12], ["1", 1], ["999", 999], ["", null], ["0", null], ["1000", null], ["1.5", null], ["-3", null], ["1e2", null], ["abc", null]]) assert.equal(keptNumber(raw), want, J(raw));
  });
  await t.test("a press or a step key steps by 1, by 10 with Shift or a page key", () => {
    assert.equal(stepOf("increment-press"), 1);
    assert.equal(stepOf("decrement-press"), -1);
    assert.equal(stepOf("increment-press", { shiftKey: true }), 10);
    assert.equal(stepOf("step-key", { key: "ArrowUp" }), 1);
    assert.equal(stepOf("step-key", { key: "ArrowDown", shiftKey: true }), -10);
    assert.equal(stepOf("step-key", { key: "PageUp" }), 10);
    assert.equal(stepOf("step-key", { key: "PageDown" }), -10);
  });
  await t.test("Home, End and the rest step nothing, so never 1 or 999", () => {
    // Home and End move the caret: no step.
    for (const key of ["Home", "End", "Enter", undefined]) assert.equal(stepOf("step-key", { key }), 0, String(key));
    assert.equal(stepOf("input-change"), 0);
  });
  await t.test("a step from the kept number stays within 1 to 999", () => {
    assert.equal(steppedFrom(8, 1), 9);
    assert.equal(steppedFrom(1, -1), 1);
    assert.equal(steppedFrom(995, 10), 999);
  });
});

test("At once: the sends out to the hub, one at a time with the latest step held, and only its own echo let through (PlaceAtOnceSends)", async (t) => {
  const { PlaceAtOnceSends } = await load("settings/atOnce");

  await t.test("one send: drawn ahead at the row's old revision, its echo only at or past the revision it was applied at", () => {
    const s = new PlaceAtOnceSends(4);
    const m = s.send(5);
    assert.ok(m, "the first send goes");
    assert.equal(s.meant(4), 5);
    assert.deepEqual(s.seen(5, 8), { kind: "ahead" }, "drawn ahead before the answer");
    assert.equal(s.answered(m, true, 10), "answered");
    assert.deepEqual(s.seen(5, 9), { kind: "ahead" }, "answered, the row short of the revision it was applied at");
    assert.deepEqual(s.seen(5, 10), { kind: "echo" });
    assert.deepEqual(s.out, { sent: undefined, held: undefined });
    assert.equal(s.meant(5), 5);
  });

  await t.test("its echo is seen once: the same number again, a later revision, is nothing new", () => {
    const s = new PlaceAtOnceSends(4);
    const m = s.send(5);
    s.answered(m, true, 10);
    assert.deepEqual(s.seen(5, 10), { kind: "echo" });
    assert.deepEqual(s.seen(5, 11), { kind: "same" });
  });

  await t.test("the echo in before the answer: not its echo yet, then let through on the answer", () => {
    const s = new PlaceAtOnceSends(4);
    const early = s.send(5);
    assert.deepEqual(s.seen(5, 10), { kind: "ahead" });
    assert.equal(s.answered(early, true, 10), "answered");
    assert.deepEqual(s.seen(5, 10), { kind: "echo" });
  });

  await t.test("steps while one is out: only the latest is held, and it goes once that echo is in", () => {
    const s = new PlaceAtOnceSends(4);
    const first = s.send(5);
    assert.equal(s.send(6), undefined, "a second send while one is out");
    assert.equal(s.send(7), undefined);
    assert.deepEqual(s.out, { sent: 5, held: 7 });
    assert.equal(s.meant(4), 7, "the row means the held step");
    s.answered(first, true, 3);
    assert.deepEqual(s.seen(5, 3), { kind: "echo", send: 7 });
    assert.ok(s.send(7), "the held step goes as a send of its own");
    assert.deepEqual(s.out, { sent: 7, held: undefined });
  });

  await t.test("+ − + while the first is out: the held step is the echo's own number, so nothing more goes", () => {
    const s = new PlaceAtOnceSends(4);
    const back = s.send(5);
    s.send(4);
    s.send(5);
    s.answered(back, true, 2);
    assert.deepEqual(s.seen(5, 2), { kind: "echo" });
    assert.equal(s.meant(5), 5);
  });

  await t.test("changed elsewhere with a step held: the step is dropped (and said), the given-up send's answer changes nothing", () => {
    const s = new PlaceAtOnceSends(4);
    const lost = s.send(5);
    s.send(6);
    assert.deepEqual(s.seen(9, 4), { kind: "elsewhere", dropped: true });
    assert.equal(s.meant(9), 9);
    const after = s.send(10);
    assert.equal(s.answered(lost, false, 0), "stale", "the given-up send's refusal");
    assert.deepEqual(s.out, { sent: 10, held: undefined });
    assert.equal(s.answered(after, true, 7), "answered");
    assert.deepEqual(s.seen(10, 7), { kind: "echo" });
  });

  await t.test("changed elsewhere with nothing held: nothing dropped", () => {
    const s = new PlaceAtOnceSends(4);
    s.send(5);
    assert.deepEqual(s.seen(8, 2), { kind: "elsewhere", dropped: false });
  });

  await t.test("an echo folded into a later change: that change is elsewhere's, and the number sent, set again, is a change too", () => {
    // The sync hands on only a row's latest value.
    const s = new PlaceAtOnceSends(4);
    const folded = s.send(5);
    s.answered(folded, true, 10);
    assert.deepEqual(s.seen(7, 11), { kind: "elsewhere", dropped: false });
    assert.deepEqual(s.seen(5, 12), { kind: "elsewhere", dropped: false });
  });

  await t.test("refused: the send and the step held behind it go, and the row means the place's own again", () => {
    const s = new PlaceAtOnceSends(4);
    const no = s.send(5);
    s.send(6);
    assert.equal(s.answered(no, false, 0), "refused");
    assert.deepEqual(s.out, { sent: undefined, held: undefined });
    assert.equal(s.meant(4), 4);
    assert.equal(s.answered(no, true, 9), "stale", "an answer again after the refusal");
  });

  await t.test("only the revision moved, nothing out: nothing to do", () => {
    const s = new PlaceAtOnceSends(4);
    assert.deepEqual(s.seen(4, 20), { kind: "same" });
  });

  await t.test("only the revision moved while its own is out: still only same", () => {
    const s = new PlaceAtOnceSends(4);
    s.send(5);
    assert.deepEqual(s.seen(4, 21), { kind: "same" }, "its own out, At once unmoved");
    assert.deepEqual(s.out, { sent: 5, held: undefined });
  });
});

test("At once: a press on − or + whose release is heard late (StepPress), in the Roles stepper and in Places", async (t) => {
  const { HOLD_MS, StepPress, steppedFrom } = await load("settings/atOnce");
  /** A window that only keeps its listeners, and events on it: `at` is when the finger did it, not when it was heard. */
  const page = () => {
    // Each type's listeners, as many as are added: two fingers down are two presses followed at once.
    const on = new Map();
    const view = {
      addEventListener: (type, f) => on.set(type, (on.get(type) ?? new Set()).add(f)),
      removeEventListener: (type, f) => on.get(type)?.delete(f) && !on.get(type).size && on.delete(type),
    };
    /** The − or + pressed: 44 × 44 round where the finger goes down, so 22 px from there is its edge. */
    const currentTarget = { getBoundingClientRect: () => ({ left: 28, right: 72, top: 28, bottom: 72 }) };
    const ev = (type, at, pointerId = 1, y = 0) => ({ type, timeStamp: 1000 + at, pointerId, pointerType: "touch", clientX: 50, clientY: 50 + y, view, currentTarget });
    return { on, ev, hear: (e) => [...(on.get(e.type) ?? [])].forEach((f) => f(e)) };
  };
  /** A press on a stepper that `next` steps, from `before`, stepped `times` before its release is heard. */
  const held = (before, next, times, kept = false) => {
    const missed = [];
    const p = page();
    // Its moves are heard only as its release is, 700 ms after the press.
    const press = new StepPress((late) => missed.push(late), () => 1700);
    const down = p.ev("pointerdown", 0);
    let v = before;
    for (let i = 0; i < times; i++) {
      const to = next(v);
      assert.equal(press.stepped(down, v, to, kept), i === 0, "only the first step is the press's first");
      v = to;
    }
    return { ...p, press, down, missed, v };
  };
  // The Roles stepper: under 1 is no limit (null), or its floor where it has one. Places: 1 to 999, never no limit.
  const roles = (by) => (v) => ((v ?? 0) + by < 1 ? null : (v ?? 0) + by);
  const floored = (by) => (v) => Math.max(1, v + by);
  const places = (by) => (v) => steppedFrom(v, by);
  const cases = [
    ["Roles − from 3, on to no limit", 3, roles(-1), 3, null, 2],
    ["Roles + from 2", 2, roles(1), 3, 5, 3],
    ["Roles − from 1, no limit at once", 1, roles(-1), 1, null, null],
    ["a floor of 1, − from 3", 3, floored(-1), 4, 1, 2],
    ["Places − from 3, on to 1", 3, places(-1), 5, 1, 2],
    ["Places + from 998, on to 999", 998, places(1), 3, 999, 999],
    ["Places Shift + from 5", 5, places(10), 2, 25, 15],
  ];
  for (const [name, before, next, times, last, first] of cases) {
    await t.test(name, () => {
      const run = () => {
        const h = held(before, next, times);
        assert.equal(h.v, last, "where the repeated steps had got to");
        return h;
      };
      const tap = run();
      assert.deepEqual(tap.press.ended(tap.ev("pointerup", 60)), { value: first, cancelled: false }, "a tap: its first step");
      const swipe = run();
      assert.deepEqual(swipe.press.ended(swipe.ev("pointercancel", 60)), { value: before, cancelled: true }, "a swipe: the number from before it");
      for (const type of ["pointerup", "pointercancel"]) {
        const hold = run();
        assert.equal(hold.press.ended(hold.ev(type, HOLD_MS)), undefined, `a real hold's ${type}: the committed number stands`);
      }
      // ui-sdk commits a blur or Escape as the press's own `pointerdown`.
      const blur = run();
      assert.equal(blur.press.ended(blur.down), undefined, "a blur or Escape: the committed number stands");
      assert.equal(blur.press.ended(blur.ev("pointerup", 60)), undefined, "and the press is over");
    });
  }

  await t.test("a cancel stamped late, as Chrome stamps a scroll's: the finger's last move says when it left", () => {
    const after = (...moves) => {
      const h = held(3, roles(-1), 3);
      for (const [at, y, pointer = 1] of moves) h.hear(h.ev("pointermove", at, pointer, y));
      return h.press.ended(h.ev("pointercancel", 700));
    };
    const swipe = { value: 3, cancelled: true };
    assert.deepEqual(after([16, 12], [32, 24]), swipe, "a swipe");
    assert.equal(after(), undefined, "no move heard: its own stamp");
    assert.equal(after([100, 3]), undefined, "an unsteady finger, then a real hold");
    assert.equal(after([16, 40, 2]), undefined, "another finger's move");
    assert.equal(after([600, 12], [616, 24]), undefined, "a real hold, then a swipe");
    const tap = held(3, roles(-1), 3);
    tap.hear(tap.ev("pointermove", 16, 1, 12));
    assert.equal(tap.press.ended(tap.ev("pointerup", 700)), undefined, "a lift is timed by its own stamp");
  });

  /** A press on − from 3, its `moves` heard before its first step (`early`) or after its last (`late`), then its
   *  release: each `[at, y, heard]`, when the finger did it, how far down it was, and when the page heard it. */
  const moved = ({ early = [], late = [], end, pointerType = "touch" }) => {
    const p = page();
    let clock = 0;
    const press = new StepPress(() => assert.fail("nothing was missed"), () => 1000 + clock);
    const down = { ...p.ev("pointerdown", 0), pointerType };
    const go = (moves) => {
      for (const [at, y, heard = at] of moves) {
        clock = heard;
        p.hear(p.ev("pointermove", at, 1, y));
      }
    };
    press.pressed(down);
    go(early);
    for (let v = 3; v > 0; v--) press.stepped(down, v, v > 1 ? v - 1 : null);
    go(late);
    return press.ended(p.ev(...end));
  };
  const before = { value: 3, cancelled: true };

  await t.test("moves heard in time, before the first step, and only the cancel late: a swipe, not a hold", () => {
    assert.deepEqual(moved({ early: [[50, 14], [66, 18]], end: ["pointercancel", 700] }), before, "still on the button");
    assert.deepEqual(moved({ early: [[50, 14], [66, 40]], end: ["pointercancel", 700] }), before, "off it");
    assert.equal(moved({ early: [[50, 4]], end: ["pointercancel", 700] }), undefined, "an unsteady finger, then a real hold");
  });

  await t.test("a finger that slides off the button and lifts there keeps nothing, however late it lifts", () => {
    assert.deepEqual(moved({ late: [[60, 30, 700]], end: ["pointerup", 90] }), before, "off and lifted at once");
    assert.deepEqual(moved({ late: [[60, 30, 700], [650, 90, 700]], end: ["pointerup", 690] }), before, "off, still moving, lifted later");
    assert.deepEqual(moved({ late: [[60, 30, 700]], end: ["pointerup", 1900] }), before, "off, resting there, lifted much later");
    assert.equal(moved({ late: [[600, 30]], end: ["pointerup", 650] }), undefined, "a real hold, then off: the committed number stands");
    assert.deepEqual(moved({ late: [[60, 30, 700], [80, 5, 700]], end: ["pointerup", 90] }), { value: 2, cancelled: false }, "off and back on: a tap");
    assert.equal(moved({ late: [[60, 30, 700], [80, 5, 700]], end: ["pointerup", 900] }), undefined, "off and back on, then held");
    assert.deepEqual(moved({ early: [[60, 30]], end: ["pointerup", 90], pointerType: "mouse" }), { value: 2, cancelled: false }, "a mouse keeps the step it made going down");
  });

  await t.test("a finger that drifted on the button, then rested there: a real hold, though a cancel ends it", () => {
    assert.equal(moved({ late: [[100, 12, 500]], end: ["pointercancel", 1600] }), undefined, "its drift heard late, then over 1 s still");
    assert.deepEqual(moved({ late: [[100, 12, 500]], end: ["pointercancel", 1400] }), before, "under 1 s: it may be a swipe's late cancel");
    assert.deepEqual(moved({ late: [[100, 12, 1900]], end: ["pointercancel", 1910] }), before, "a swipe heard very late, its cancel right behind: when it was heard counts");
    assert.deepEqual(moved({ late: [[100, 12, 500], [116, 60, 500]], end: ["pointercancel", 1600] }), before, "never one that left the button");
  });

  await t.test("a press is followed once, from its pointerdown, and lets go of the page with no step made", () => {
    const { on, ev, hear } = page();
    const press = new StepPress(() => assert.fail("nothing was missed"));
    const down = ev("pointerdown", 0);
    press.pressed(down);
    press.pressed(down);
    press.stepped(down, 3, 2);
    for (const type of ["pointermove", "pointerup", "pointercancel"]) assert.equal(on.get(type)?.size, 1, `one ${type} listener`);
    press.dropped();
    hear(ev("pointerup", 60));
    assert.equal(on.size, 0, "gone at its release");
    const tap = ev("pointerdown", 0);
    press.pressed(tap);
    hear(ev("pointerup", 60));
    assert.equal(on.size, 0, "gone after a tap heard in time");
  });

  /** A press on − from `from`, stepped `times`, with a second finger down on the stepper from `at` to `up`. ui-sdk steps
   *  only for the first, but both go down on a − or +, so both are followed; the second's lift is heard first. */
  const twoFingers = ({ from, times, moves = [], at, up }) => {
    const p = page();
    const missed = [];
    const press = new StepPress((late) => missed.push(late), () => 1700);
    const first = p.ev("pointerdown", 0);
    press.pressed(first);
    for (const [when, y] of moves) p.hear(p.ev("pointermove", when, 1, y));
    for (let i = 0, v = from; i < times; i++) {
      const to = roles(-1)(v);
      press.stepped(first, v, to);
      v = to;
    }
    press.pressed(p.ev("pointerdown", at, 2));
    assert.equal(p.on.get("pointerup").size, 2, "both fingers followed");
    p.hear(p.ev("pointerup", up, 2));
    assert.equal(p.on.get("pointerup").size, 1, "the first finger still followed");
    assert.deepEqual(missed, [], "the second finger's lift tells nothing");
    return { ...p, press, missed };
  };

  await t.test("a second finger's tap during a swipe heard late: the swipe still puts its number back", () => {
    const h = twoFingers({ from: 3, times: 3, moves: [[16, 12], [32, 24]], at: 450, up: 500 });
    assert.deepEqual(h.press.ended(h.ev("pointercancel", 700)), { value: 3, cancelled: true }, "as ui-sdk commits it");
    const missed = twoFingers({ from: 3, times: 3, moves: [[16, 12], [32, 24]], at: 450, up: 500 });
    missed.hear(missed.ev("pointercancel", 700));
    assert.deepEqual(missed.missed, [{ value: 3, cancelled: true }], "or as the page hears it, with nothing committed");
    assert.equal(missed.on.size, 0, "no listeners left");
  });

  await t.test("a second finger's tap during a real hold: the hold's number stands, and its first step is not told", () => {
    const h = twoFingers({ from: 10, times: 5, at: 100, up: 200 });
    h.hear(h.ev("pointerup", 2000));
    assert.deepEqual(h.missed, [], "nor at its own release");
    assert.equal(h.on.size, 0, "no listeners left");
  });

  await t.test("a tap heard in time, a click with no pointer and a key open no press", () => {
    const { ev } = page();
    const press = new StepPress(() => assert.fail("nothing was missed"));
    for (const type of ["pointerup", "click", "keydown"]) {
      assert.equal(press.stepped(ev(type, 0), 3, 2), false, type);
      assert.equal(press.ended(ev("pointerup", 0)), undefined, type);
    }
    assert.equal(press.stepped(undefined, 3, 2), false);
    assert.equal(press.ended(undefined), undefined);
  });

  await t.test("a commit of typing or a key leaves the press as it is", () => {
    const h = held(3, roles(-1), 3);
    for (const type of ["input", "focusout", "keyup"]) assert.equal(h.press.ended(h.ev(type, 60)), undefined, type);
    assert.deepEqual(h.press.ended(h.ev("pointerup", 60)), { value: 2, cancelled: false });
  });

  await t.test("a release ui-sdk committed nothing for is told as missed, once, and only its own pointer's", () => {
    // 4 typed over no limit, then a tap on − stepped back to no limit: no change to commit.
    const h = held(4, roles(-1), 4);
    h.hear(h.ev("pointerup", 60, 2));
    assert.deepEqual(h.missed, [], "another finger's");
    h.hear(h.ev("pointerup", 60));
    assert.deepEqual(h.missed, [{ value: 3, cancelled: false }]);
    assert.equal(h.on.size, 0, "its listeners are gone");
    const told = held(3, roles(-1), 3);
    told.press.ended(told.ev("pointercancel", 60));
    told.hear(told.ev("pointercancel", 60));
    assert.deepEqual(told.missed, [], "one that was committed is not missed");
  });

  await t.test("a step its caller kept as it landed (+ from no limit): only a swipe takes it back", () => {
    const up = held(null, () => 1, 1, true);
    up.hear(up.ev("pointerup", 60));
    assert.deepEqual(up.missed, []);
    const swipe = held(null, () => 1, 1, true);
    swipe.hear(swipe.ev("pointercancel", 60));
    assert.deepEqual(swipe.missed, [{ value: null, cancelled: true }]);
  });

  await t.test("the field put back under the press: what it came from is gone, and the next step starts it anew", () => {
    const h = held(3, roles(-1), 2);
    h.press.dropped();
    assert.equal(h.press.ended(h.ev("pointercancel", 60)), undefined, "never the number from before a change elsewhere");
    const again = held(3, roles(-1), 2);
    again.press.dropped();
    assert.equal(again.press.stepped(again.down, 9, 8), true);
    assert.deepEqual(again.press.ended(again.ev("pointercancel", 60)), { value: 9, cancelled: true });
  });
});
