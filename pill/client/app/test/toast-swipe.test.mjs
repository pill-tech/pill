// A toast card's swipe (`kit/toastSwipe.ts`), run with no page against the real toast model: a touch that starts on
// the card's words (which hold the pointer's capture from `pointerdown`) still dismisses once the drag takes the
// capture to the card, though the words' `lostpointercapture` bubbles up to it (Step 3 QA P2, phone 390x844 coarse);
// the card's own lost capture still ends a drag and lets go of its hold; only the pointer that started a drag moves it,
// and any press keeps the card until it lifts, its release heard on the window (capture phase) wherever it lands, so a
// press let go off the card neither keeps the card from the next pointer nor drags it from where it began (Review 1
// #17155, Minor-1/2); a release the page never hears is caught by a move with no button down, mid-drag too (Minor-3),
// or by that pointer's next press anywhere, heard on the window too (Review 1 #17234, Minor-1), the card included where its
// own press bows out early, on its button or with the right button (Review 1 #17308, Minor-1); every way a press ends
// leaves the window with nothing listening (Minor-2); a short, slow drag goes back in place.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

const [S, M] = await loadMany(["kit/toastSwipe", "kit/toastModel"]);

/** What the window hears, in its capture phase, of a press on the card before the card does. */
const WIN_HEARD = new Set(["pointerdown", "pointerup", "pointercancel"]);

/**
 * A card and the words in it. Taking the capture to the card makes the words lose it, as a browser does with a touch
 * (implicit capture on the element first touched): their `lostpointercapture` bubbles to the card, its target the words.
 */
function card({ low = false } = {}) {
  const listeners = {};
  const words = { closest: () => null };
  const button = { closest: (sel) => (sel.includes("button") ? button : null) };
  const el = {
    dataset: {},
    styles: {},
    captured: [],
    style: { setProperty: (k, v) => (el.styles[k] = v) },
    addEventListener: (type, fn) => (listeners[type] ??= []).push(fn),
    setPointerCapture(id) {
      el.captured.push(id);
      fire("lostpointercapture", { target: words, pointerId: id });
    },
  };
  const ev = (type, e) => ({ type, pointerType: "touch", button: 0, pointerId: 1, clientX: 0, clientY: 0, target: words, ...e });
  /**
   * An event on the card. A press, release or cancel is heard first by the window in its capture phase, as in a page,
   * then by the card. A window listener removed mid-dispatch (`untrack` inside `pressed` or `released`) is not called,
   * as a browser skips a listener removed before its turn.
   */
  const fire = (type, e = {}) => {
    const event = ev(type, e);
    if (WIN_HEARD.has(type)) for (const fn of [...(onWin[type] ?? [])]) if (onWin[type]?.has(fn)) fn(event);
    [...(listeners[type] ?? [])].forEach((fn) => fn(event));
  };
  // The window: only capture-phase listeners, each added once, as `addEventListener` dedupes them.
  const onWin = {};
  const win = {
    addEventListener(type, fn, capture) {
      assert.equal(capture, true, "the window is heard in its capture phase");
      (onWin[type] ??= new Set()).add(fn);
    },
    removeEventListener(type, fn, capture) {
      assert.equal(capture, true);
      onWin[type]?.delete(fn);
    },
  };
  /** A release (or a press) that lands off the card (target elsewhere): the window alone hears it. */
  const fireWin = (type, e = {}) => [...(onWin[type] ?? [])].forEach((fn) => fn(ev(type, { target: {}, ...e })));
  const winCount = () => Object.values(onWin).reduce((n, set) => n + set.size, 0);
  // The real model: a toast that stays, as "Opening…" does, with onDismiss noted.
  const dismissed = [];
  const m = M.createToastModel(() => {}, undefined, { exitMs: 0 });
  m.show({ id: "file-opening", text: "Opening IMG_0454.HEIC…", loading: true, duration: 0, onDismiss: () => dismissed.push("member") });
  const calls = { hold: 0, release: 0, layout: 0 };
  const drop = S.wireSwipe(el, {
    on: () => m.isOpen("file-opening"),
    low: () => low,
    hold: () => (calls.hold++, m.hold("drag")),
    release: () => (calls.release++, m.release("drag")),
    dismiss: () => m.dismiss("file-opening", true),
    layout: () => calls.layout++,
    win,
  });
  return { el, fire, fireWin, winCount, words, button, m, dismissed, calls, drop };
}

test("a swipe that starts on the toast's words dismisses it, though the words' lost capture bubbles to the card", () => {
  const c = card();
  c.fire("pointerdown", { clientX: 10, clientY: 10 });
  c.fire("pointermove", { clientX: 30, clientY: 11 });
  assert.deepEqual(c.el.captured, [1], "the card takes the capture as the drag starts");
  assert.equal(c.el.dataset.dragging, "1", "still dragging after the words' lostpointercapture");
  assert.equal(c.calls.hold, 1);
  c.fire("pointermove", { clientX: 130, clientY: 12 });
  assert.equal(c.el.styles["--u-toast-dx"], "120px", "follows the finger, not snapped back to 0px");
  c.fire("pointerup", { clientX: 130, clientY: 12, target: c.el });
  assert.equal(c.m.isOpen("file-opening"), false, "dismissed past the threshold");
  assert.deepEqual(c.dismissed, ["member"], "onDismiss runs: the member took it down (Cancel's twin)");
  assert.equal(c.calls.release, 1, "the drag's hold let go once");
  assert.equal(c.el.dataset.dragging, undefined);
});

test("the card's own lost capture still ends a drag: back in place, its hold let go, nothing dismissed", () => {
  const c = card();
  c.fire("pointerdown", { clientX: 10, clientY: 10 });
  c.fire("pointermove", { clientX: 60, clientY: 10 });
  c.fire("lostpointercapture", { target: c.el });
  assert.deepEqual([c.calls.release, c.calls.layout, c.el.styles["--u-toast-dx"], c.el.dataset.dragging], [1, 1, "0px", undefined]);
  c.fire("pointerup", { clientX: 200, clientY: 10, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.dismissed.length, c.calls.release], [true, 0, 1], "the drag was over: no dismiss, no second release");
});

test("only the pointer that started the drag moves it, lifts it or loses it", () => {
  const c = card();
  c.fire("pointerdown", { clientX: 10, clientY: 10 });
  c.fire("pointermove", { clientX: 40, clientY: 10 });
  // A second finger: down, moved, lifted and its capture lost, none of it the drag's.
  c.fire("pointerdown", { pointerId: 2, clientX: 300, clientY: 10 });
  c.fire("pointermove", { pointerId: 2, clientX: 0, clientY: 10 });
  c.fire("lostpointercapture", { pointerId: 2, target: c.el });
  c.fire("pointerup", { pointerId: 2, clientX: 0, clientY: 10, target: c.el });
  assert.equal(c.el.dataset.dragging, "1", "the first finger's drag goes on");
  assert.equal(c.el.styles["--u-toast-dx"], "30px");
  c.fire("pointermove", { clientX: 120, clientY: 10 });
  c.fire("pointerup", { clientX: 120, clientY: 10, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.calls.hold, c.calls.release], [false, 1, 1]);
});

test("a press let go off the card before the threshold is heard on the window: a touch then swipes, nothing left listening", () => {
  const c = card();
  // A mouse press, moved under 6px, then let go off the card: the window hears its pointerup, the card never does.
  c.fire("pointerdown", { pointerType: "mouse", pointerId: 7, buttons: 1, clientX: 10, clientY: 10 });
  assert.equal(c.winCount(), 3, "pointerup, pointercancel and pointerdown, while the press is tracked");
  c.fire("pointermove", { pointerType: "mouse", pointerId: 7, buttons: 1, clientX: 13, clientY: 10 });
  c.fireWin("pointerup", { pointerType: "mouse", pointerId: 7, buttons: 0, clientX: 400, clientY: 300 });
  assert.equal(c.winCount(), 0, "untracked: the window listeners go with it");
  // A touch on the same card swipes it away.
  c.fire("pointerdown", { pointerId: 1, clientX: 10, clientY: 10 });
  c.fire("pointermove", { pointerId: 1, clientX: 40, clientY: 10 });
  assert.deepEqual([c.el.captured, c.el.dataset.dragging], [[1], "1"], "the touch takes the drag");
  c.fire("pointermove", { pointerId: 1, clientX: 130, clientY: 10 });
  // Let go on the card: the window hears it first (capture phase), then the card.
  c.fire("pointerup", { pointerId: 1, clientX: 130, clientY: 10, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.dismissed, c.calls.hold, c.calls.release, c.winCount()], [false, ["member"], 1, 1, 0], "the window and the card hear one release: ended once");
});

test("Minor-1: a touch or pen press whose release lands off the card (or is cancelled) no longer keeps the card from the next pointer", () => {
  for (const [pointerType, release] of [["touch", "pointerup"], ["pen", "pointerup"], ["touch", "pointercancel"], ["pen", "pointercancel"]]) {
    const c = card();
    c.fire("pointerdown", { pointerType, pointerId: 3, clientX: 10, clientY: 10 });
    c.fire("pointermove", { pointerType, pointerId: 3, clientX: 12, clientY: 10 });
    // Its captured node swapped out (a spinner that turned into a done mark), the release lands elsewhere.
    c.fireWin(release, { pointerType, pointerId: 3 });
    // A new pointer, a new id: a mouse drag dismisses.
    c.fire("pointerdown", { pointerType: "mouse", pointerId: 8, buttons: 1, clientX: 10, clientY: 10 });
    c.fire("pointermove", { pointerType: "mouse", pointerId: 8, buttons: 1, clientX: 120, clientY: 10 });
    c.fire("pointerup", { pointerType: "mouse", pointerId: 8, buttons: 0, clientX: 120, clientY: 10, target: c.el });
    assert.deepEqual([c.m.isOpen("file-opening"), c.calls.hold, c.calls.release, c.winCount()], [false, 1, 1, 0], `${pointerType} ${release}`);
  }
});

test("Minor-2: a mouse let go off the card, then a press made elsewhere and dragged across it with the button held, never drags it", () => {
  const c = card();
  const mouse = { pointerType: "mouse", pointerId: 7 };
  c.fire("pointerdown", { ...mouse, buttons: 1, clientX: 10, clientY: 10 });
  c.fire("pointermove", { ...mouse, buttons: 1, clientX: 13, clientY: 10 });
  c.fireWin("pointerup", { ...mouse, buttons: 0, clientX: 500, clientY: 10 });
  // A press made off the card (the card hears no pointerdown), dragged across it with the button held.
  c.fire("pointermove", { ...mouse, buttons: 1, clientX: 60, clientY: 10 });
  c.fire("pointermove", { ...mouse, buttons: 1, clientX: 200, clientY: 10 });
  c.fire("pointerup", { ...mouse, buttons: 0, clientX: 200, clientY: 10, target: c.el });
  assert.deepEqual(
    [c.el.dataset.dragging, c.el.styles["--u-toast-dx"], c.el.captured, c.calls.hold, c.m.isOpen("file-opening"), c.dismissed],
    [undefined, undefined, [], 0, true, []],
  );
});

test("a press still down keeps the card: a second pointer before the threshold is refused, whatever its kind", () => {
  for (const pointerType of ["mouse", "touch", "pen"]) {
    const c = card();
    c.fire("pointerdown", { pointerType, pointerId: 1, buttons: 1, clientX: 10, clientY: 10 });
    c.fire("pointerdown", { pointerType: "touch", pointerId: 2, clientX: 10, clientY: 10 });
    c.fire("pointermove", { pointerType: "touch", pointerId: 2, clientX: 200, clientY: 10 });
    assert.deepEqual([c.el.captured, c.calls.hold], [[], 0], `${pointerType}: the second pointer takes nothing`);
    c.fire("pointermove", { pointerType, pointerId: 1, buttons: 1, clientX: 120, clientY: 10 });
    c.fire("pointerup", { pointerType, pointerId: 1, buttons: 0, clientX: 120, clientY: 10, target: c.el });
    assert.deepEqual([c.m.isOpen("file-opening"), c.calls.hold, c.calls.release, c.winCount()], [false, 1, 1, 0], pointerType);
  }
});

test("the same pointer pressed again mid-drag (its release never heard) starts over and lets go of the drag's hold", () => {
  const c = card();
  c.fire("pointerdown", { pointerType: "mouse", pointerId: 7, buttons: 1, clientX: 10, clientY: 10 });
  c.fire("pointermove", { pointerType: "mouse", pointerId: 7, buttons: 1, clientX: 60, clientY: 10 });
  c.fire("pointerdown", { pointerType: "mouse", pointerId: 7, buttons: 1, clientX: 60, clientY: 10 });
  assert.deepEqual([c.calls.hold, c.calls.release, c.el.dataset.dragging, c.el.styles["--u-toast-dx"], c.winCount()], [1, 1, undefined, "0px", 3]);
  c.fire("pointerup", { pointerType: "mouse", pointerId: 7, buttons: 0, clientX: 60, clientY: 10, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.calls.hold, c.calls.release, c.winCount()], [true, 1, 1, 0]);
});

test("#17234 Minor-1: a release never heard, then the same pointer pressed off the card and dragged across it, never drags it", () => {
  const c = card();
  const mouse = { pointerType: "mouse", pointerId: 7 };
  c.fire("pointerdown", { ...mouse, buttons: 1, clientX: 10, clientY: 10 });
  c.fire("pointermove", { ...mouse, buttons: 1, clientX: 13, clientY: 10 });
  // Its release never reached the page (focus lost mid-press). The same mouse is pressed off the card: the window
  // alone hears it, in its capture phase.
  c.fireWin("pointerdown", { ...mouse, buttons: 1, clientX: 500, clientY: 10 });
  assert.equal(c.winCount(), 0, "the stale press is over: nothing left listening");
  // Dragged across the card with the button held, well past the threshold, then let go on it.
  c.fire("pointermove", { ...mouse, buttons: 1, clientX: 60, clientY: 10 });
  c.fire("pointermove", { ...mouse, buttons: 1, clientX: 200, clientY: 10 });
  c.fire("pointerup", { ...mouse, buttons: 0, clientX: 200, clientY: 10, target: c.el });
  assert.deepEqual(
    [c.el.captured, c.calls.hold, c.el.dataset.dragging, c.el.styles["--u-toast-dx"], c.m.isOpen("file-opening"), c.dismissed, c.winCount()],
    [[], 0, undefined, undefined, true, [], 0],
    "no capture, no hold, no dismiss",
  );

  // Mid-drag: the same press off the card lets go of the drag, back in place, its hold released once.
  const d = card();
  d.fire("pointerdown", { ...mouse, buttons: 1, clientX: 10, clientY: 10 });
  d.fire("pointermove", { ...mouse, buttons: 1, clientX: 100, clientY: 10 });
  d.fireWin("pointerdown", { ...mouse, buttons: 1, clientX: 500, clientY: 10 });
  assert.deepEqual([d.calls.release, d.el.dataset.dragging, d.el.styles["--u-toast-dx"], d.m.paused(), d.winCount()], [1, undefined, "0px", false, 0]);
  d.fire("pointermove", { ...mouse, buttons: 1, clientX: 300, clientY: 10 });
  d.fire("pointerup", { ...mouse, buttons: 0, clientX: 300, clientY: 10, target: d.el });
  assert.deepEqual([d.calls.hold, d.calls.release, d.m.isOpen("file-opening"), d.dismissed], [1, 1, true, []]);

  // Another pointer's press off the card is not the tracked one's: the first press keeps the card and swipes it.
  const e = card();
  e.fire("pointerdown", { pointerId: 1, clientX: 10, clientY: 10 });
  e.fireWin("pointerdown", { pointerId: 2, clientX: 500, clientY: 10 });
  assert.equal(e.winCount(), 3, "still tracked");
  e.fire("pointermove", { pointerId: 1, clientX: 130, clientY: 10 });
  e.fire("pointerup", { pointerId: 1, clientX: 130, clientY: 10, target: e.el });
  assert.deepEqual([e.m.isOpen("file-opening"), e.dismissed, e.winCount()], [false, ["member"], 0]);
});

test("#17308 Minor-1: a stale drag ends on its pointer's next press on the card where the card's own pointerdown bows out early", () => {
  const mouse = { pointerType: "mouse", pointerId: 7 };
  // Each press returns before the card's own `drop()` backstop: only the window, in its capture phase, can end the stale drag.
  for (const [what, press] of [
    ["on the card's button", (c) => ({ button: 0, buttons: 1, target: c.button })],
    ["with the right button", () => ({ button: 2, buttons: 2 })],
  ]) {
    const c = card();
    c.fire("pointerdown", { ...mouse, buttons: 1, clientX: 10, clientY: 10 });
    c.fire("pointermove", { ...mouse, buttons: 1, clientX: 100, clientY: 10 });
    assert.deepEqual([c.el.dataset.dragging, c.el.styles["--u-toast-dx"], c.winCount()], ["1", "90px", 3], `${what}: mid-drag`);
    // Its release never reached the page. The same mouse is pressed on the card again.
    const p = press(c);
    c.fire("pointerdown", { ...mouse, clientX: 100, clientY: 10, ...p });
    assert.deepEqual([c.calls.release, c.el.dataset.dragging, c.el.styles["--u-toast-dx"], c.m.paused(), c.winCount()], [1, undefined, "0px", false, 0], `${what}: the stale drag let go`);
    // Moved on past the dismiss threshold and lifted on the card: no drag to end.
    c.fire("pointermove", { ...mouse, buttons: p.buttons, clientX: 310, clientY: 10, ...(p.target && { target: p.target }) });
    c.fire("pointerup", { ...mouse, button: p.button, buttons: 0, clientX: 310, clientY: 10, target: p.target ?? c.el });
    assert.deepEqual(
      [c.calls.hold, c.calls.release, c.el.styles["--u-toast-dx"], c.m.isOpen("file-opening"), c.dismissed, c.winCount()],
      [1, 1, "0px", true, [], 0],
      `${what}: nothing dismissed, nothing left listening`,
    );
  }
});

test("#17234 Minor-2: an off-axis move and the card gone before the threshold leave nothing listening on the window", () => {
  // A downward move past the threshold: not a swipe (down never dismisses), untracked.
  const c = card();
  c.fire("pointerdown", { clientX: 10, clientY: 10 });
  c.fire("pointermove", { clientX: 11, clientY: 40 });
  assert.deepEqual([c.el.captured, c.calls.hold, c.el.dataset.dragging, c.winCount()], [[], 0, undefined, 0]);
  // The card gone before the threshold: nothing held to let go, and the window's ears go with it.
  const d = card();
  d.fire("pointerdown", { clientX: 10, clientY: 10 });
  d.fire("pointermove", { clientX: 13, clientY: 10 });
  d.drop();
  assert.deepEqual([d.calls.release, d.calls.layout, d.el.dataset.dragging, d.winCount()], [0, 0, undefined, 0]);
});

test("Minor-3: a move with no button down mid-drag lets go: back in place, its hold released once, nothing dismissed", () => {
  const c = card();
  const mouse = { pointerType: "mouse", pointerId: 7 };
  c.fire("pointerdown", { ...mouse, buttons: 1, clientX: 10, clientY: 10 });
  c.fire("pointermove", { ...mouse, buttons: 1, clientX: 100, clientY: 10 });
  assert.deepEqual([c.el.dataset.dragging, c.el.styles["--u-toast-dx"], c.m.paused()], ["1", "90px", true]);
  // Its mouseup never reached the page: the next move says no button is down.
  c.fire("pointermove", { ...mouse, buttons: 0, clientX: 140, clientY: 10 });
  assert.deepEqual(
    [c.calls.release, c.el.dataset.dragging, c.el.styles["--u-toast-dx"], c.m.paused(), c.m.isOpen("file-opening"), c.dismissed, c.winCount()],
    [1, undefined, "0px", false, true, [], 0],
  );
  // Its late release (the capture's pointerup) ends nothing more.
  c.fire("pointerup", { ...mouse, buttons: 0, clientX: 140, clientY: 10, target: c.el });
  assert.deepEqual([c.calls.release, c.m.isOpen("file-opening")], [1, true]);
});

test("Minor-3: a pen hovering back (same id, no button down) clears its stale press, so the next pointer swipes", () => {
  const c = card();
  const pen = { pointerType: "pen", pointerId: 4 };
  c.fire("pointerdown", { ...pen, buttons: 1, clientX: 10, clientY: 10 });
  c.fire("pointermove", { ...pen, buttons: 1, clientX: 12, clientY: 10 });
  // Its release never reached the page; it hovers back over the card, tip up.
  c.fire("pointermove", { ...pen, buttons: 0, clientX: 80, clientY: 10 });
  assert.deepEqual([c.el.dataset.dragging, c.el.captured, c.calls.hold, c.winCount()], [undefined, [], 0, 0], "no drag, untracked");
  c.fire("pointerdown", { pointerId: 1, clientX: 10, clientY: 10 });
  c.fire("pointermove", { pointerId: 1, clientX: 130, clientY: 10 });
  c.fire("pointerup", { pointerId: 1, clientX: 130, clientY: 10, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.dismissed, c.calls.hold, c.calls.release], [false, ["member"], 1, 1]);
});

test("before the threshold a touch or pen press keeps the card: a second finger's tap leaves the first one's swipe its own", () => {
  for (const pointerType of ["touch", "pen"]) {
    const c = card();
    c.fire("pointerdown", { pointerType, pointerId: 1, clientX: 10, clientY: 10 });
    // A second finger taps the card before the first has moved 6px.
    c.fire("pointerdown", { pointerId: 2, clientX: 200, clientY: 10 });
    c.fire("pointerup", { pointerId: 2, clientX: 200, clientY: 10, target: c.el });
    // The first finger's 110px swipe still dismisses.
    c.fire("pointermove", { pointerType, pointerId: 1, clientX: 40, clientY: 10 });
    assert.deepEqual([c.el.captured, c.el.dataset.dragging], [[1], "1"], `the first ${pointerType} keeps the drag`);
    c.fire("pointermove", { pointerType, pointerId: 1, clientX: 120, clientY: 10 });
    c.fire("pointerup", { pointerType, pointerId: 1, clientX: 120, clientY: 10, target: c.el });
    assert.deepEqual([c.m.isOpen("file-opening"), c.dismissed, c.calls.hold, c.calls.release], [false, ["member"], 1, 1], pointerType);
  }
});

test("a mouse released off the card never drags it on coming back with no button down, and a click then holds nothing", () => {
  const c = card();
  const mouse = { pointerType: "mouse", pointerId: 7 };
  // A mouse press moved off the card before the threshold, let go outside the browser: the page never hears it.
  c.fire("pointerdown", { ...mouse, buttons: 1, clientX: 10, clientY: 10 });
  c.fire("pointermove", { ...mouse, buttons: 1, clientX: 13, clientY: 10 });
  // Back over the card sideways, no button down, well past the threshold.
  c.fire("pointermove", { ...mouse, buttons: 0, clientX: 60, clientY: 10 });
  c.fire("pointermove", { ...mouse, buttons: 0, clientX: 90, clientY: 10 });
  assert.deepEqual(
    [c.el.dataset.dragging, c.el.styles["--u-toast-dx"], c.el.captured, c.calls.hold, c.m.paused()],
    [undefined, undefined, [], 0, false],
    "no drag, no capture, no hold",
  );
  // A click on the card afterwards: no drag, nothing held, the toast still up.
  c.fire("pointerdown", { ...mouse, buttons: 1, clientX: 90, clientY: 10 });
  c.fire("pointerup", { ...mouse, buttons: 0, clientX: 90, clientY: 10, target: c.el });
  assert.deepEqual(
    [c.el.dataset.dragging, c.calls.hold, c.calls.release, c.m.paused(), c.m.isOpen("file-opening")],
    [undefined, 0, 0, false, true],
  );
  // A real drag with that mouse still dismisses.
  c.fire("pointerdown", { ...mouse, buttons: 1, clientX: 10, clientY: 10 });
  c.fire("pointermove", { ...mouse, buttons: 1, clientX: 120, clientY: 10 });
  c.fire("pointerup", { ...mouse, buttons: 0, clientX: 120, clientY: 10, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.calls.hold, c.calls.release, c.m.paused()], [false, 1, 1, false]);
});

test("a short, slow drag goes back in place, nothing dismissed", (t) => {
  let now = 1000;
  t.mock.method(performance, "now", () => now);
  const c = card();
  c.fire("pointerdown", { clientX: 10, clientY: 10 });
  c.fire("pointermove", { clientX: 20, clientY: 10 });
  assert.equal(c.el.dataset.dragging, "1", "past the 6px threshold: a drag");
  // 10px in 500ms: neither past 76px nor a flick (0.02px/ms against 0.45).
  now += 500;
  c.fire("pointerup", { clientX: 20, clientY: 10, target: c.el });
  assert.equal(c.m.isOpen("file-opening"), true, "still up");
  assert.deepEqual([c.dismissed, c.calls.layout, c.calls.release, c.el.styles["--u-toast-dx"], c.el.dataset.dragging], [[], 1, 1, "0px", undefined]);
});

test("the same 10px, flicked, dismisses", (t) => {
  let now = 1000;
  t.mock.method(performance, "now", () => now);
  const c = card();
  c.fire("pointerdown", { clientX: 10, clientY: 10 });
  c.fire("pointermove", { clientX: 20, clientY: 10 });
  now += 10;
  c.fire("pointerup", { clientX: 20, clientY: 10, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.dismissed], [false, ["member"]], "1px/ms is past the flick's 0.45");
});

test("a swipe up dismisses on every screen, with a mouse, a finger or a pen; a press on a button is no drag; the card gone mid-drag lets go", () => {
  for (const pointerType of ["mouse", "touch", "pen"]) {
    const c = card();
    const p = { pointerType, buttons: 1 };
    c.fire("pointerdown", { ...p, clientX: 100, clientY: 100 });
    c.fire("pointermove", { ...p, clientX: 101, clientY: 93 });
    assert.equal(c.el.dataset.dragging, "1", `${pointerType}: 7px up is a drag, no deadzone past the threshold`);
    c.fire("pointermove", { ...p, clientX: 101, clientY: 40 });
    assert.equal(c.el.styles["--u-toast-dy"], "-60px", `${pointerType}: follows the pointer up`);
    assert.equal(c.el.styles["--u-toast-o"], undefined, `${pointerType}: whole and opaque in the hand, never see-through over the card under it`);
    c.fire("pointerup", { ...p, buttons: 0, clientX: 101, clientY: 40, target: c.el });
    assert.deepEqual([c.m.isOpen("file-opening"), c.dismissed], [false, ["member"]], `${pointerType}: swiped up`);
    assert.deepEqual([c.el.styles["--u-toast-exit-x"], c.el.styles["--u-toast-exit-y"]], ["0px", "-108px"], `${pointerType}: on up from where it was let go`);
  }

  let c = card();
  c.fire("pointerdown", { clientX: 10, clientY: 10, target: c.button });
  c.fire("pointermove", { clientX: 200, clientY: 10, target: c.button });
  assert.deepEqual([c.el.captured, c.calls.hold], [[], 0], "a button's press is the button's");

  c = card();
  c.fire("pointerdown", { clientX: 10, clientY: 10 });
  c.fire("pointermove", { clientX: 50, clientY: 10 });
  c.drop();
  assert.deepEqual([c.calls.release, c.el.dataset.dragging, c.winCount()], [1, undefined, 0], "the hold, and the window's ears, go with the card");
});

test("a short flick up dismisses, at least 64px on up; a slow short drag up goes back; down never dismisses; a swipe right goes straight out", (t) => {
  let now = 0;
  t.mock.method(performance, "now", () => now);
  let c = card();
  c.fire("pointerdown", { clientX: 50, clientY: 50 });
  c.fire("pointermove", { clientX: 50, clientY: 40 });
  now += 10;
  c.fire("pointerup", { clientX: 50, clientY: 40, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.el.styles["--u-toast-exit-y"]], [false, "-64px"], "a flick: out, never less than 64px up");

  c = card();
  c.fire("pointerdown", { clientX: 50, clientY: 50 });
  c.fire("pointermove", { clientX: 50, clientY: 30 });
  now += 1000;
  c.fire("pointerup", { clientX: 50, clientY: 30, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.el.styles["--u-toast-dy"]], [true, "0px"], "slow and short: back in place");

  c = card();
  c.fire("pointerdown", { clientX: 50, clientY: 50 });
  c.fire("pointermove", { clientX: 52, clientY: 200 });
  c.fire("pointerup", { clientX: 52, clientY: 200, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.calls.hold, c.winCount()], [true, 0, 0], "down is never the card's");

  c = card();
  c.fire("pointerdown", { clientX: 10, clientY: 10 });
  c.fire("pointermove", { clientX: 200, clientY: 20 });
  c.fire("pointerup", { clientX: 200, clientY: 20, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.el.styles["--u-toast-exit-y"]], [false, "0px"], "right: no rise left over");
});

test("a pointer the browser already let go of (capturing it throws) is dragged and dismissed all the same", () => {
  const c = card();
  c.el.setPointerCapture = () => {
    throw new DOMException("gone", "NotFoundError");
  };
  c.fire("pointerdown", { clientX: 200, clientY: 80 });
  c.fire("pointermove", { clientX: 200, clientY: 60 });
  assert.deepEqual([c.el.dataset.dragging, c.calls.hold], ["1", 1], "held");
  c.fire("pointermove", { clientX: 200, clientY: 20 });
  c.fire("pointerup", { clientX: 200, clientY: 20 });
  assert.deepEqual([c.m.isOpen("file-opening"), c.calls.release], [false, 1]);
});

test("at an ask's foot a swipe down dismisses, on every screen and fading as it goes, or a swipe right; up is no drag of it", (t) => {
  let now = 0;
  t.mock.method(performance, "now", () => now);
  for (const pointerType of ["mouse", "touch", "pen"]) {
    const c = card({ low: true });
    const p = { pointerType, buttons: 1 };
    c.fire("pointerdown", { ...p, clientX: 100, clientY: 700 });
    c.fire("pointermove", { ...p, clientX: 101, clientY: 760 });
    assert.deepEqual([c.el.dataset.dragging, c.el.styles["--u-toast-dy"], c.el.styles["--u-toast-o"]], ["1", "60px", "0.500"], `${pointerType}: follows the pointer down, fading`);
    now += 1000;
    c.fire("pointerup", { ...p, buttons: 0, clientX: 101, clientY: 760, target: c.el });
    assert.deepEqual([c.m.isOpen("file-opening"), c.dismissed], [false, ["member"]], `${pointerType}: swiped down`);
    assert.deepEqual([c.el.styles["--u-toast-exit-x"], c.el.styles["--u-toast-exit-y"]], ["0px", "108px"], `${pointerType}: on down from where it was let go`);
  }

  let c = card({ low: true });
  c.fire("pointerdown", { clientX: 50, clientY: 700 });
  c.fire("pointermove", { clientX: 52, clientY: 600 });
  c.fire("pointerup", { clientX: 52, clientY: 600, target: c.el });
  assert.deepEqual([c.m.isOpen("file-opening"), c.calls.hold, c.winCount()], [true, 0, 0], "up is not the line's");

  c = card({ low: true });
  c.fire("pointerdown", { clientX: 10, clientY: 700 });
  c.fire("pointermove", { clientX: 120, clientY: 702 });
  assert.equal(c.el.styles["--u-toast-o"], "0.500", "right: it fades too");
  c.fire("pointerup", { clientX: 120, clientY: 702, target: c.el });
  assert.equal(c.m.isOpen("file-opening"), false, "right: it goes");
});
