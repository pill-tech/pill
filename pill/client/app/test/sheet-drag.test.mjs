// A phone sheet pulled down by a finger (kit/sheetDrag.ts; waves/active #26622), with no page: the sheet, its scrim,
// the clock and the timers stood in by hand.
// - it follows the finger 1:1 (`translate`), clears the scrim with it (`--u-pull`), and is `data-settled` while held;
// - let go past min(120px, 28%) it is dismissed once it has left; a short pull springs back and lets go of all it held;
// - a flick faster than 0.5px/ms dismisses from a short pull;
// - never a drag: a press on a field, a sideways or upward start, a list scrolled down, words selected, a cancelled touch;
// - delegated sheets only from their grab (`topOnly`);
// - a sheet with two heights (`stops`): pulled up by its top it grows with the finger (`--u-lift`) and carries on to its
//   taller height, pulled down from that one it goes to its shorter height and never away, and `onStop` is told once it
//   is there; taken by its top it goes both ways under the one finger, and flicked back the other way as it is let go
//   it springs back; a sheet that names no stops is as it was;
// - a sheet taken while still on its way (rising, eased to another height, springing back) stays under the finger, and
//   where it goes next is the finger's own travel: what was left of the motion it cut short never counts;
// - a drag whose finger's lift never came (what it pressed left the page): the sheet stands still under the next lone
//   finger, which takes it from there with no jump, or, whatever else it does, frees it as it lifts: it springs back once
//   the tap's click has landed (`CLICK_MS`), at once from a cancelled touch; a second finger beside the first gives up
//   nothing;
// - an `onStop` that throws leaves the sheet free to be dragged again;
// - a delegated sheet kept in the page and opened again (`toggle`) has all of its last drag taken off, and the way out
//   it was waited on for is waited on no longer;
// - a delegated sheet after its Escape (`stillShown`): one closed (`data-closed`) or on its way out
//   (`data-ending-style`), itself or what holds it, is never read as refused and sprung back into sight;
// - the scrim over one of the library's own phone sheets (ui-sdk's scroll-snap host, as tall as the window,
//   `scrimTouches`): every move of a finger begun on it is cancelled, so the host never scrolls the sheet away; a
//   finger's tap on it (still, or wandering a pixel or two) has its end cancelled and one click sent to the scrim, the
//   library's outside press; a drag past the slop, a second finger, a cancelled touch, an end that cannot be cancelled,
//   a touch in the sheet or on a host with no such sheet shuts nothing; each popover holding such a sheet is listened
//   to (its moves on the document, the rest on it; move and end non-passive, as they cancel) from its opening or its sheet's coming until it closes,
//   loses its sheet, leaves the page (itself or what holds it), or the wiring stops; one with no such sheet never is.
import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const { sheetDrag, wireSheetDrags, scrimTouches, TAP_SLOP, CLICK_MS, dismisses, stillShown, DISMISS_PX, FLICK, BACK_MS, LIFT_PX, DELEGATED } = await load("kit/sheetDrag");

function style() {
  const props = new Map();
  return { props, setProperty: (n, v) => props.set(n, v), removeProperty: (n) => props.delete(n) };
}

/**
 * `away`: how far from where it stands the sheet still is by a motion of its own (its rise, a press's easing, a spring
 * back; px, under where it stands is over 0), until the drag ends that motion (`transition: none`) as it does in a
 * page. `throws`: its `onStop` throws once it has run.
 */
function rig({ height = 400, top = 444, list = null, ignore = () => false, selecting = () => false, topOnly, canDismiss, reduced = false, stops, away = 0, throws = false } = {}) {
  const listeners = new Map();
  const el = {
    dataset: {},
    style: style(),
    addEventListener: (t, fn, opts) => listeners.set(t, { fn, opts }),
    removeEventListener: (t) => listeners.delete(t),
    getBoundingClientRect: () => {
      const px = (v) => Number.parseFloat(v ?? "") || 0;
      const lifted = px(el.style.props.get("--u-lift"));
      const pulled = px(el.style.props.get("translate")?.split(" ")[1]);
      return { top: top + pulled - lifted + (el.style.props.get("transition") === "none" ? 0 : away), height: height + lifted };
    },
    closest: () => null,
  };
  const scrim = { style: style() };
  let clock = 0;
  const timers = [];
  let dismissed = 0;
  /** Each stop the sheet was taken to, with what the drag still held on it as `onStop` ran. */
  const stopped = [];
  const stop = sheetDrag(el, {
    onDismiss: () => dismissed++,
    canDismiss,
    stops: stops === undefined ? undefined : () => stops,
    onStop: (to) => {
      stopped.push({ to, translate: el.style.props.get("translate"), lift: el.style.props.get("--u-lift"), settled: "settled" in el.dataset });
      if (throws) throw new Error("the sheet's own");
    },
    scrim: () => scrim,
    scroller: () => list,
    ignore,
    selecting,
    reduced: () => reduced,
    topOnly,
    now: () => clock,
    timer: (fn, ms) => {
      const t = { fn, ms, cleared: false };
      timers.push(t);
      return t;
    },
    clearTimer: (t) => (t.cleared = true),
  });
  const ev = (type, y, x = 100, more = []) => {
    const one = { clientX: x, clientY: y, identifier: 0 };
    const e = { type, touches: type === "touchend" || type === "touchcancel" ? more : [one, ...more], changedTouches: [one], target: {}, cancelable: true, prevented: false };
    e.preventDefault = () => (e.prevented = true);
    listeners.get(type)?.fn(e);
    return e;
  };
  return {
    el,
    scrim,
    listeners,
    stop,
    timers,
    stopped,
    get dismissed() {
      return dismissed;
    },
    tick: (ms) => (clock += ms),
    /** A finger from y0 down to y1 in `steps` moves `ms` apart, then lifted (or cancelled). */
    pull(y0, y1, { steps = 10, ms = 30, x = 100, end = "touchend", dx = 0 } = {}) {
      ev("touchstart", y0, x);
      const moves = [];
      for (let i = 1; i <= steps; i++) {
        clock += ms;
        moves.push(ev("touchmove", y0 + ((y1 - y0) * i) / steps, x + (dx * i) / steps));
      }
      clock += 4;
      ev(end, y1, x + dx);
      return moves;
    },
    ev,
    flush() {
      for (const t of timers.splice(0)) if (!t.cleared) t.fn();
    },
  };
}

test("the threshold: min(120px, 28% of its height), or a flick faster than 0.5px/ms", () => {
  assert.equal(DISMISS_PX, 120);
  assert.equal(FLICK, 0.5);
  assert.ok(dismisses(120, 1000, 0) && !dismisses(119, 1000, 0), "120px on a tall sheet");
  assert.ok(dismisses(84, 300, 0) && !dismisses(83, 300, 0), "28% of a 300px sheet");
  assert.ok(dismisses(20, 1000, 0.6), "a flick");
  assert.ok(!dismisses(20, 1000, 0.4), "too slow and too short");
  assert.ok(!dismisses(0, 1000, 2) && !dismisses(-40, 1000, 2), "never up, never still");
});

test("it follows the finger, clears the scrim, is settled while held; a long pull dismisses once it has left", () => {
  const r = rig();
  r.listeners.get("touchstart");
  assert.equal(r.listeners.get("touchmove").opts.passive, false, "its move can keep the page from scrolling");
  assert.equal(r.listeners.get("touchstart").opts.passive, true);
  const moves = r.pull(460, 660, { steps: 10, ms: 40 });
  assert.ok(moves.at(-1).prevented, "the drag's moves are its own");
  assert.equal(r.el.dataset.settled, "", "held: settled");
  assert.equal(r.el.style.props.get("animation"), "none", "its way in never runs again under it");
  assert.ok(Number(r.scrim.style.props.get("--u-pull")) > 0, "the scrim clears");
  assert.equal(r.dismissed, 0, "not until it has left");
  assert.match(r.el.style.props.get("translate"), /^0 416px$/, "carried on past its own height");
  assert.equal(r.timers.length, 1);
  assert.ok(r.timers[0].ms >= 120 && r.timers[0].ms <= BACK_MS, `its way out: ${r.timers[0].ms}ms`);
  r.flush();
  assert.equal(r.dismissed, 1);
});

test("a short pull springs back and lets go of all it held", () => {
  const r = rig();
  const moves = r.pull(460, 520, { steps: 10, ms: 40 });
  assert.ok(moves.some((m) => m.prevented));
  assert.equal(r.dismissed, 0);
  assert.equal(r.el.style.props.get("translate"), "0 0px", "back where it stands");
  assert.match(r.el.style.props.get("transition"), /^translate 240ms /);
  r.flush();
  assert.equal(r.dismissed, 0);
  assert.equal(r.el.style.props.has("translate"), false);
  assert.equal(r.el.style.props.has("transition"), false);
  assert.equal("settled" in r.el.dataset, false, "let go: no longer settled");
  assert.equal(r.el.style.props.get("animation"), "none", "its way in still never runs again");
});

test("a quick flick dismisses from a short pull", () => {
  const r = rig();
  r.pull(460, 510, { steps: 5, ms: 10 });
  r.flush();
  assert.equal(r.dismissed, 1);
});

test("never a drag: a field, sideways, upward, a list scrolled down, words selected, a cancelled touch", () => {
  const cases = [
    ["a press on a field", rig({ ignore: () => true }), {}],
    ["a sideways start", rig(), { dx: 400 }],
    ["an upward start", rig(), { y1: 260 }],
    ["over a list scrolled down", rig({ list: { scrollTop: 30 } }), {}],
    ["with words selected", rig({ selecting: () => true }), {}],
  ];
  for (const [what, r, o] of cases) {
    const moves = r.pull(460, o.y1 ?? 700, { dx: o.dx ?? 0 });
    assert.ok(!moves.some((m) => m.prevented), `${what}: the page keeps its gesture`);
    assert.equal(r.el.style.props.has("translate"), false, what);
    r.flush();
    assert.equal(r.dismissed, 0, what);
  }
  const c = rig();
  c.pull(460, 760, { end: "touchcancel" });
  c.flush();
  assert.equal(c.dismissed, 0, "a cancelled touch springs back");
  assert.equal(c.el.style.props.has("translate"), false);
});

test("a list at its top is pulled with the sheet; a delegated sheet only from its grab", () => {
  const atTop = rig({ list: { scrollTop: 0 } });
  atTop.pull(600, 800);
  atTop.flush();
  assert.equal(atTop.dismissed, 1, "a list at its top: the sheet comes down");
  const body = rig({ topOnly: 48 });
  body.pull(444 + 100, 800);
  body.flush();
  assert.equal(body.dismissed, 0, "pressed below its grab: no drag");
  const grab = rig({ topOnly: 48 });
  grab.pull(444 + 10, 700);
  grab.flush();
  assert.equal(grab.dismissed, 1, "pressed on its grab: dismissed");
});

test("its stop takes every listener off", () => {
  const r = rig();
  r.stop();
  assert.equal(r.listeners.size, 0);
});

test("a Confirm whose action is out: no drag starts, and one let go after it went out springs back, free to go again", () => {
  let free = false;
  const busy = rig({ canDismiss: () => free });
  const moves = busy.pull(460, 700);
  assert.ok(!moves.some((m) => m.prevented), "no drag while it may not go");
  busy.flush();
  assert.equal(busy.dismissed, 0);
  // Free as the drag starts, busy by the time it is let go.
  free = true;
  busy.ev("touchstart", 460);
  for (let y = 480; y <= 700; y += 20) busy.tick(30), busy.ev("touchmove", y);
  free = false;
  busy.tick(4);
  busy.ev("touchend", 700);
  assert.equal(busy.el.style.props.get("translate"), "0 0px", "back where it stands, not slid away");
  assert.ok(Number(busy.scrim.style.props.get("--u-pull")) === 0, "the scrim back");
  busy.flush();
  assert.equal(busy.dismissed, 0, "never dismissed while busy");
  assert.equal("settled" in busy.el.dataset, false);
  // Free again: the next drag takes it down (it is not stuck `leaving`).
  free = true;
  busy.pull(460, 700);
  busy.flush();
  assert.equal(busy.dismissed, 1);
});

test("a second finger mid-drag puts it back; another finger lifting never ends the drag", () => {
  const r = rig();
  r.ev("touchstart", 460);
  for (let y = 480; y <= 560; y += 20) r.tick(30), r.ev("touchmove", y);
  r.ev("touchmove", 580, 100, [{ clientX: 200, clientY: 300, identifier: 1 }]);
  assert.equal(r.el.style.props.get("translate"), "0 0px", "two fingers: back");
  r.flush();
  assert.equal(r.dismissed, 0);
  assert.equal("settled" in r.el.dataset, false, "nothing held");
  // A lift of a finger that is not the drag's own leaves the drag as it is.
  const q = rig();
  q.ev("touchstart", 460);
  for (let y = 480; y <= 700; y += 20) q.tick(30), q.ev("touchmove", y);
  const other = { type: "touchend", touches: [{ clientX: 100, clientY: 700, identifier: 0 }], changedTouches: [{ clientX: 50, clientY: 50, identifier: 7 }], target: {}, preventDefault() {} };
  q.listeners.get("touchend").fn(other);
  assert.equal(q.dismissed + q.timers.length, 0, "still held");
  q.ev("touchend", 700);
  q.flush();
  assert.equal(q.dismissed, 1);
});

test("its stop clears its timers and takes off all it put on the sheet and the scrim", () => {
  const r = rig();
  r.pull(460, 700);
  assert.equal(r.timers.length, 1, "on its way out");
  r.stop();
  assert.ok(r.timers.every((t) => t.cleared), "the way out never fires once stopped");
  r.flush();
  assert.equal(r.dismissed, 0);
  for (const p of ["translate", "transition", "animation"]) assert.equal(r.el.style.props.has(p), false, p);
  assert.equal("settled" in r.el.dataset, false);
  assert.equal(r.scrim.style.props.has("--u-pull"), false);
  assert.equal(r.scrim.style.props.has("transition"), false);
});

test("less motion: away and back at once", () => {
  const out = rig({ reduced: true });
  out.pull(460, 700);
  assert.equal(out.timers[0].ms, 1);
  assert.match(out.el.style.props.get("transition"), /^translate 1ms /);
  const back = rig({ reduced: true });
  back.pull(460, 500, { steps: 10, ms: 40 });
  assert.match(back.el.style.props.get("transition"), /^translate 1ms /);
});

test("a delegated sheet after its Escape: closed or on its way out, itself or its holder, it no longer stands", () => {
  /** A sheet in the page, drawn, with these attributes on itself and on its holder (Dismiss ask's dialog in its veil). */
  const sheet = ({ own = [], holder = [], connected = true, rects = 1 } = {}) => {
    const has = (list, sel) => sel.split(",").some((s) => list.includes(s.trim().replace(/^\[|\]$/g, "")));
    return { isConnected: connected, getClientRects: () => ({ length: rects }), closest: (sel) => (has(own, sel) || has(holder, sel) ? {} : null) };
  };
  assert.equal(stillShown(sheet()), true, "open and drawn: it stands (the library refused: it springs back)");
  assert.equal(stillShown(sheet({ own: ["data-ending-style"] })), false, "its own way out running");
  assert.equal(stillShown(sheet({ holder: ["data-ending-style"] })), false, "its veil's way out running");
  // The veil's 200ms fade over: `data-ending-style` is cleared while the dialog is still drawn, closed.
  assert.equal(stillShown(sheet({ own: ["data-closed"] })), false, "closed, still drawn: not sprung back");
  assert.equal(stillShown(sheet({ holder: ["data-closed"] })), false, "its holder closed: not sprung back");
  assert.equal(stillShown(sheet({ connected: false })), false, "out of the page");
  assert.equal(stillShown(sheet({ rects: 0 })), false, "hidden, kept in the page");
});

// ------------------------------------------------------------------------------------- a sheet with two heights

/** A sheet 400px tall whose taller height is 260px more; one 660px tall whose shorter height is 260px less. */
const HALF = { stops: { taller: 260, shorter: 0 } };
const WHOLE = { height: 660, top: 184, stops: { taller: 0, shorter: 260 } };

test("pulled up by its top, a sheet with a taller height grows with the finger and carries on to it", () => {
  assert.equal(LIFT_PX, 48);
  const r = rig(HALF);
  // Pressed 10px under its top edge, 100px up in ten moves: read as a drag at the first (10px, past the 8px slop).
  const moves = r.pull(454, 354, { steps: 10, ms: 40 });
  assert.ok(moves.at(-1).prevented, "the drag's moves are its own");
  assert.equal(r.el.style.props.get("translate"), "0 0px", "it grows, it is never moved");
  assert.equal(r.el.style.props.get("animation"), "none", "its way in never runs again under it");
  assert.equal(r.stopped.length, 0, "not until it is there");
  assert.equal(r.el.style.props.get("--u-lift"), "260px", "let go past the threshold (73px of 260): on to its taller height");
  assert.match(r.el.style.props.get("transition"), /^height \d+ms /);
  assert.equal(r.timers.length, 1);
  assert.ok(r.timers[0].ms >= 120 && r.timers[0].ms <= BACK_MS, `its way there: ${r.timers[0].ms}ms`);
  r.flush();
  assert.deepEqual(r.stopped, [{ to: "taller", translate: "0 0px", lift: "260px", settled: true }], "told once it is there, still held");
  assert.equal(r.dismissed, 0, "never dismissed");
  for (const p of ["--u-lift", "translate", "transition"]) assert.equal(r.el.style.props.has(p), false, `${p} off once it stands at its new height`);
  assert.equal("settled" in r.el.dataset, false);
  assert.equal(r.el.style.props.get("animation"), "none");
});

test("the lift follows the finger, never past the room above the sheet", () => {
  const r = rig(HALF);
  r.ev("touchstart", 454);
  const lifts = [];
  for (let y = 444; y >= 54; y -= 30) {
    r.tick(30);
    r.ev("touchmove", y);
    lifts.push(Number.parseFloat(r.el.style.props.get("--u-lift")));
  }
  assert.equal(lifts[0], 0, "from where it was taken up, not from the press");
  assert.equal(lifts[1], 30);
  assert.ok(lifts.every((h, i) => i === 0 || h >= lifts[i - 1]), `only up: ${lifts}`);
  assert.equal(Math.max(...lifts), 260, "it stops at its taller height, however far the finger goes");
});

test("let go short of the threshold it comes back to its height; a flick up takes it there from a short pull", () => {
  const short = rig(HALF);
  short.pull(454, 404, { steps: 10, ms: 40 });
  assert.equal(short.el.style.props.get("--u-lift"), "0px", "back to the height it stands at");
  assert.match(short.el.style.props.get("transition"), /^height 240ms /);
  short.flush();
  assert.equal(short.stopped.length, 0);
  assert.equal(short.el.style.props.has("--u-lift"), false);
  assert.equal("settled" in short.el.dataset, false);
  const flick = rig(HALF);
  flick.pull(454, 414, { steps: 5, ms: 10 });
  flick.flush();
  assert.deepEqual(flick.stopped.map((x) => x.to), ["taller"]);
  const cancelled = rig(HALF);
  cancelled.pull(454, 254, { end: "touchcancel" });
  cancelled.flush();
  assert.equal(cancelled.stopped.length, 0, "a cancelled touch comes back");
  assert.equal(cancelled.el.style.props.has("--u-lift"), false);
});

test("up only by its top, only with a taller height above it, and never over a sideways start", () => {
  const cases = [
    ["pressed under its grab", rig(HALF), 444 + LIFT_PX + 12, {}],
    ["no taller height", rig({ stops: { taller: 0, shorter: 0 } }), 454, {}],
    ["no stops at all", rig(), 454, {}],
    ["a sideways start", rig(HALF), 454, { dx: 400 }],
    ["with words selected", rig({ ...HALF, selecting: () => true }), 454, {}],
  ];
  for (const [what, r, y0, o] of cases) {
    const moves = r.pull(y0, y0 - 200, { dx: o.dx ?? 0 });
    assert.ok(!moves.some((m) => m.prevented), `${what}: the page keeps its gesture`);
    assert.equal(r.el.style.props.has("--u-lift"), false, what);
    r.flush();
    assert.equal(r.stopped.length + r.dismissed, 0, what);
  }
  // A sheet dragged only by its grab (`topOnly`) is lifted from there too.
  const grab = rig({ ...HALF, topOnly: 24 });
  grab.pull(444 + 10, 300);
  grab.flush();
  assert.deepEqual(grab.stopped.map((x) => x.to), ["taller"]);
});

test("pulled down with a shorter height under it, the sheet goes to that height, never away", () => {
  const r = rig(WHOLE);
  r.pull(300, 500, { steps: 10, ms: 40 });
  assert.equal(r.el.dataset.settled, "", "held: settled");
  assert.equal(r.el.style.props.get("translate"), "0 260px", "down by what its shorter height takes off, not off the screen");
  assert.match(r.el.style.props.get("transition"), /^translate \d+ms /);
  assert.equal(r.dismissed + r.stopped.length, 0, "not until it is there");
  r.flush();
  assert.deepEqual(r.stopped, [{ to: "shorter", translate: "0 260px", lift: undefined, settled: true }], "told there, the pull still on it");
  assert.equal(r.dismissed, 0, "its shorter height, not a dismissal");
  for (const p of ["translate", "transition", "--u-lift"]) assert.equal(r.el.style.props.has(p), false, `${p} off once it stands at its new height`);
  assert.equal("settled" in r.el.dataset, false);
  // The next drag is a drag again (it is not stuck on its way).
  r.pull(300, 500, { steps: 10, ms: 40 });
  r.flush();
  assert.equal(r.stopped.length, 2);
});

test("a pull past its shorter height comes back up to it; a short one springs back; a list scrolled down keeps the drag", () => {
  const far = rig(WHOLE);
  far.pull(200, 640, { steps: 10, ms: 40 });
  assert.equal(far.el.style.props.get("translate"), "0 260px", "back up to its shorter height");
  far.flush();
  assert.deepEqual(far.stopped.map((x) => x.to), ["shorter"]);
  assert.equal(far.dismissed, 0);
  const short = rig(WHOLE);
  short.pull(300, 350, { steps: 10, ms: 40 });
  assert.equal(short.el.style.props.get("translate"), "0 0px");
  short.flush();
  assert.equal(short.stopped.length + short.dismissed, 0);
  assert.equal(short.el.style.props.has("translate"), false);
  const list = rig({ ...WHOLE, list: { scrollTop: 30 } });
  const moves = list.pull(300, 600);
  assert.ok(!moves.some((m) => m.prevented), "the list scrolls back up first");
  list.flush();
  assert.equal(list.stopped.length + list.dismissed, 0);
});

test("with nothing shorter under it a pull down dismisses, as a sheet of one height does; less motion: there at once", () => {
  const half = rig(HALF);
  half.pull(460, 660, { steps: 10, ms: 40 });
  assert.match(half.el.style.props.get("translate"), /^0 416px$/, "carried on past its own height");
  half.flush();
  assert.equal(half.dismissed, 1);
  assert.equal(half.stopped.length, 0);
  const up = rig({ ...HALF, reduced: true });
  up.pull(454, 300);
  assert.equal(up.timers[0].ms, 1);
  assert.match(up.el.style.props.get("transition"), /^height 1ms /);
  const down = rig({ ...WHOLE, reduced: true });
  down.pull(300, 500);
  assert.equal(down.timers[0].ms, 1);
  assert.match(down.el.style.props.get("transition"), /^translate 1ms /);
});

test("taken by its top with a taller height above it, the sheet goes both ways under the one finger", () => {
  const r = rig(HALF);
  /** What the sheet shows of a finger now at `y`, `ms` after its last move: [grown by, moved by]. */
  const at = (y, ms = 30) => {
    r.tick(ms);
    r.ev("touchmove", y);
    return [Number.parseFloat(r.el.style.props.get("--u-lift")), Number.parseFloat(r.el.style.props.get("translate").split(" ")[1])];
  };
  r.ev("touchstart", 454);
  assert.deepEqual(at(444), [0, 0], "a drag from its first move past the slop");
  assert.deepEqual(at(394), [50, 0], "up: it grows, it is not moved");
  assert.deepEqual(at(444), [0, 0], "back where it was taken");
  assert.deepEqual(at(524), [0, 80], "on down under it: pulled, its own height");
  assert.deepEqual(at(354), [90, 0], "and up again over it");
  // Let go there, slowly: by where it is, past the threshold of the room above it (73px of 260).
  r.tick(300);
  r.ev("touchmove", 354);
  r.tick(4);
  r.ev("touchend", 354);
  r.flush();
  assert.deepEqual(r.stopped.map((x) => x.to), ["taller"]);
  assert.equal(r.dismissed, 0);
  // The same drag let go under where it was taken, past its own threshold with nothing shorter under it: away.
  const away = rig(HALF);
  away.ev("touchstart", 454);
  for (const y of [444, 394, 444, 524, 604]) {
    away.tick(30);
    away.ev("touchmove", y);
  }
  away.tick(300);
  away.ev("touchmove", 604);
  away.tick(4);
  away.ev("touchend", 604);
  away.flush();
  assert.equal(away.dismissed, 1, "pulled 160px under where it stood");
  assert.equal(away.stopped.length, 0);
  // Not by its top, a sheet with a taller height is only pulled: a finger back over where it took it moves nothing.
  const body = rig(HALF);
  body.ev("touchstart", 444 + LIFT_PX + 40);
  for (const y of [444 + LIFT_PX + 60, 444 + LIFT_PX - 40]) {
    body.tick(30);
    body.ev("touchmove", y);
  }
  assert.equal(body.el.style.props.has("--u-lift"), false, "never lifted from its body");
  assert.equal(body.el.style.props.get("translate"), "0 0px");
});

test("flicked back the other way as it is let go, a sheet with two heights goes back to where it stood", () => {
  /** A finger from `y0` to `far` in ten slow moves, held there, then back to `y1` in two fast ones and let go. */
  const flickBack = (r, y0, far, y1) => {
    r.ev("touchstart", y0);
    for (let i = 1; i <= 10; i++) {
      r.tick(30);
      r.ev("touchmove", y0 + ((far - y0) * i) / 10);
    }
    r.tick(300);
    r.ev("touchmove", far);
    r.tick(10);
    r.ev("touchmove", (far + y1) / 2);
    r.tick(10);
    r.ev("touchmove", y1);
    r.tick(4);
    r.ev("touchend", y1);
  };
  // (The drag begins at the first move, 22px on: what the sheet goes by is that much less than the finger's way.)
  // Lifted 198px, flicked back down and let go still 98px over where it stood (its threshold is 73px).
  const up = rig(HALF);
  flickBack(up, 454, 234, 334);
  assert.equal(up.el.style.props.get("--u-lift"), "0px", "back to its height");
  assert.match(up.el.style.props.get("transition"), /^height 240ms /);
  up.flush();
  assert.equal(up.stopped.length + up.dismissed, 0, "not on to its taller height");
  assert.equal(up.el.style.props.has("--u-lift"), false);
  // Whole, pulled 180px down, flicked back up and let go still 90px down (its threshold is 73px).
  const down = rig(WHOLE);
  flickBack(down, 300, 500, 410);
  assert.equal(down.el.style.props.get("translate"), "0 0px", "back up to where it stood");
  down.flush();
  assert.equal(down.stopped.length + down.dismissed, 0, "not down to its shorter height");
  // At its shorter height, pulled 180px down by its body, flicked back up, let go 130px down (its threshold is 112px).
  const half = rig(HALF);
  flickBack(half, 560, 760, 710);
  assert.equal(half.el.style.props.get("translate"), "0 0px");
  half.flush();
  assert.equal(half.dismissed + half.stopped.length, 0, "not dismissed");
  // A sheet of one height is as it was: let go past its threshold it is dismissed, whichever way it was moving.
  const plain = rig();
  flickBack(plain, 560, 760, 710);
  plain.flush();
  assert.equal(plain.dismissed, 1);
  // And each of the three, let go where the flick left it but with no flick, goes on by where it is.
  const still = (r, y0, far, y1) => {
    r.ev("touchstart", y0);
    for (const y of [y0 + (far - y0) / 10, far, y1]) {
      r.tick(300);
      r.ev("touchmove", y);
    }
    r.tick(300);
    r.ev("touchend", y1);
    r.flush();
    return r;
  };
  assert.deepEqual(still(rig(HALF), 454, 234, 334).stopped.map((x) => x.to), ["taller"]);
  assert.deepEqual(still(rig(WHOLE), 300, 500, 410).stopped.map((x) => x.to), ["shorter"]);
  assert.equal(still(rig(HALF), 560, 760, 710).dismissed, 1);
});

test("its stop on the way to a height: nothing fires, nothing is left on the sheet", () => {
  const r = rig(HALF);
  r.pull(454, 300);
  assert.equal(r.timers.length, 1, "on its way");
  r.stop();
  assert.ok(r.timers.every((t) => t.cleared));
  r.flush();
  assert.equal(r.stopped.length, 0);
  for (const p of ["--u-lift", "translate", "transition", "animation"]) assert.equal(r.el.style.props.has(p), false, p);
  assert.equal("settled" in r.el.dataset, false);
});

// ------------------------------------------------------------------------------------- a sheet taken on its way

test("taken while a press still eases it up, the sheet stays under the finger and goes on to its shorter height by the finger's own travel", () => {
  // Whole (660px, its shorter height 260px under it), eased there by a press on its grab and still 58px short of it.
  const r = rig({ ...WHOLE, away: 58 });
  r.ev("touchstart", 260);
  r.tick(40);
  r.ev("touchmove", 270);
  assert.equal(r.el.dataset.settled, "", "the finger's from its first move");
  assert.equal(r.el.style.props.get("transition"), "none", "the motion it was on ends there");
  assert.equal(r.el.style.props.get("translate"), "0 58px", "58px under where it stands, as it was: nothing jumps under the finger");
  r.tick(40);
  r.ev("touchmove", 280);
  assert.equal(r.el.style.props.get("translate"), "0 68px", "and from there it follows 1:1");
  for (let y = 290; y <= 360; y += 10) {
    r.tick(40);
    r.ev("touchmove", y);
  }
  r.tick(4);
  r.ev("touchend", 360);
  // The finger took it 90px: past the threshold of the 260px down to its shorter height (73px).
  assert.equal(r.el.style.props.get("translate"), "0 260px", "on to its shorter height, from the 148px it was at");
  assert.equal(r.stopped.length, 0, "not until it is there");
  r.flush();
  assert.deepEqual(r.stopped, [{ to: "shorter", translate: "0 260px", lift: undefined, settled: true }]);
  assert.equal(r.dismissed, 0);
  for (const p of ["translate", "transition", "--u-lift"]) assert.equal(r.el.style.props.has(p), false, `${p} off once it stands at its new height`);
});

test("a sheet barely moved on its way goes on to where it was going: what was left of its motion never sends it away", () => {
  // One height, 400px tall, still 200px under where it stands as it rises: pressed there and moved 10px.
  const rising = rig({ away: 200 });
  rising.ev("touchstart", 660);
  rising.tick(40);
  rising.ev("touchmove", 670);
  assert.equal(rising.el.style.props.get("translate"), "0 200px", "held where it was");
  rising.tick(40);
  rising.ev("touchmove", 680);
  assert.equal(rising.el.style.props.get("translate"), "0 210px");
  rising.tick(4);
  rising.ev("touchend", 680);
  assert.equal(rising.el.style.props.get("translate"), "0 0px", "let go: on up to where it stands");
  assert.match(rising.el.style.props.get("transition"), /^translate \d+ms /);
  rising.flush();
  assert.equal(rising.dismissed, 0, "210px under where it stands, and not dismissed: the finger took it 10px");
  assert.equal("settled" in rising.el.dataset, false);
  // The same sheet pulled on down past its threshold by the finger itself (112px of its 400): dismissed.
  const pulled = rig({ away: 200 });
  pulled.pull(660, 790, { steps: 13, ms: 40 });
  pulled.flush();
  assert.equal(pulled.dismissed, 1);
  // Whole and eased up by a press, 58px short of it, moved 20px: back up to whole (20px is under the 73px threshold),
  // though it was let go 78px under where it stands.
  const eased = rig({ ...WHOLE, away: 58 });
  eased.pull(260, 290, { steps: 3, ms: 40 });
  assert.equal(eased.el.style.props.get("translate"), "0 0px", "on to where the press was taking it");
  eased.flush();
  assert.equal(eased.stopped.length + eased.dismissed, 0);
});

test("taken by its top while a short lift springs back, the sheet is held as tall as it was, and pulled on down is dismissed", () => {
  // At half (its taller height 260px above it), 13px taller than where it stands as its spring back runs.
  const r = rig({ ...HALF, away: -13 });
  r.ev("touchstart", 441);
  r.tick(40);
  r.ev("touchmove", 451);
  assert.equal(r.el.style.props.get("--u-lift"), "13px", "as tall as it was: nothing jumps under the finger");
  assert.equal(r.el.style.props.get("translate"), "0 0px", "taller, not moved");
  r.tick(40);
  r.ev("touchmove", 464);
  assert.equal(r.el.style.props.get("--u-lift"), "0px", "13px on down it is its own height");
  assert.equal(r.el.style.props.get("translate"), "0 0px");
  for (let y = 480; y <= 600; y += 20) {
    r.tick(40);
    r.ev("touchmove", y);
  }
  assert.equal(r.el.style.props.get("translate"), "0 136px", "and on from there it is pulled");
  r.tick(4);
  r.ev("touchend", 600);
  r.flush();
  assert.equal(r.dismissed, 1, "pulled 149px down by the finger: away, as from rest (Review 1 #30808 P2-2, the second case)");
  assert.equal(r.stopped.length, 0, "never carried back up to a height it was only passing");
});

test("over where it stands is a height only a lift shows: taken by its body there, a sheet is where it stands and follows at once", () => {
  const r = rig({ ...HALF, away: -13 });
  // 89px under its top edge: not its grab, so this drag never lifts it.
  r.ev("touchstart", 520);
  r.tick(40);
  r.ev("touchmove", 530);
  assert.equal(r.el.style.props.get("translate"), "0 0px");
  assert.equal(r.el.style.props.has("--u-lift"), false);
  r.tick(40);
  r.ev("touchmove", 540);
  assert.equal(r.el.style.props.get("translate"), "0 10px", "no way lost to a height it could not show");
});

/** A lone finger `id` at `y`, and any `others` on the screen with it. */
const touch = (r, type, id, y, others = []) => {
  const one = { clientX: 100, clientY: y, identifier: id };
  r.listeners.get(type).fn({ type, touches: type === "touchend" ? others : [one, ...others], changedTouches: [one], target: {}, cancelable: true, preventDefault() {} });
};

/** A sheet left `at` px down (or lifted, under 0) by finger 0, whose lift never comes. */
const lost = (o, { from = 460, by = 80 } = {}) => {
  const r = rig(o);
  touch(r, "touchstart", 0, from);
  // Taken at the first move, 20px on: from there it follows.
  for (let i = 0; i <= 4; i++) r.tick(40), touch(r, "touchmove", 0, from + Math.sign(by) * 20 + (by * i) / 4);
  assert.equal(r.el.style.props.get(by < 0 ? "--u-lift" : "translate"), by < 0 ? `${-by}px` : `0 ${by}px`);
  assert.equal(r.el.dataset.settled, "", "part-way, and no lift to come");
  r.tick(3000);
  return r;
};
/** All the drag has on the sheet and its scrim. */
const held = (r) => JSON.stringify([[...r.el.style.props], r.el.dataset, [...r.scrim.style.props]]);
/** Sprung back: its way back runs, and then nothing of the drag is left but its way in held off. */
const springs = (r, what) => {
  assert.equal(r.el.style.props.get("translate") ?? "0 0px", "0 0px", `${what}: springs back`);
  assert.match(r.el.style.props.get("transition"), /^(translate|height) 240ms /, what);
  assert.equal(r.el.dataset.settled, "", `${what}: still the drag's as it does`);
  r.flush();
  for (const p of ["translate", "transition", "--u-lift"]) assert.equal(r.el.style.props.has(p), false, `${what}: ${p} off`);
  assert.equal("settled" in r.el.dataset, false, `${what}: let go of`);
  assert.equal(r.el.style.props.get("animation"), "none", `${what}: its way in never runs again`);
  assert.equal(r.scrim.style.props.has("--u-pull"), false, `${what}: the scrim as it was`);
  assert.equal(r.dismissed + r.stopped.length, 0, what);
};

test("a finger whose lift never came (what it pressed left the page): under the next one the sheet stands still, and springs back once its tap's click has landed", () => {
  // The next finger as iOS names it (a new identifier), and as Chrome may (the same one again).
  for (const next of [7, 0]) {
    const r = lost();
    const was = held(r);
    touch(r, "touchstart", next, 600);
    assert.equal(held(r), was, `finger ${next} down: nothing moves under it`);
    assert.equal(r.timers.length, 0, "nor is about to");
    r.tick(100);
    touch(r, "touchend", next, 600);
    assert.equal(held(r), was, "nor at its lift: the click is still to land on what was pressed");
    assert.deepEqual(r.timers.map((t) => t.ms), [CLICK_MS]);
    r.flush();
    springs(r, `finger ${next}`);
  }
});

test("a finger whose lift never came: the next one takes the sheet from where it was left, with no jump", () => {
  for (const next of [7, 0]) {
    const r = lost();
    touch(r, "touchstart", next, 600);
    r.tick(40);
    touch(r, "touchmove", next, 610);
    assert.equal(r.el.style.props.get("translate"), "0 80px", `finger ${next}: taken where it was`);
    for (let y = 630; y <= 770; y += 20) r.tick(40), touch(r, "touchmove", next, y);
    assert.equal(r.el.style.props.get("translate"), "0 240px", "1:1 from there");
    r.tick(4);
    touch(r, "touchend", next, 770);
    r.flush();
    assert.equal(r.dismissed, 1, "pulled past the threshold by this finger: away");
    // Barely moved, it is let go: back, at its lift, as any drag.
    const short = lost();
    touch(short, "touchstart", next, 600);
    for (let y = 610; y <= 630; y += 10) short.tick(40), touch(short, "touchmove", next, y);
    short.tick(40);
    touch(short, "touchend", next, 630);
    springs(short, `finger ${next}, a short pull`);
  }
});

test("a finger whose lift never came: whatever the next one does but drag it, the sheet stands still until its lift, then springs back", () => {
  let on = false;
  const list = { scrollTop: 0 };
  const cases = [
    ["a press on a field", { ignore: () => on }, []],
    ["a sheet that may not go now", { canDismiss: () => !on }, []],
    ["words selected", { selecting: () => on }, []],
    ["a sideways start", {}, [[600, 160]]],
    ["an upward start", {}, [[540, 100]]],
    ["a list scrolled down", { list }, [[660, 100]], () => (list.scrollTop = 30)],
    ["under its grab, a delegated sheet", { topOnly: 48 }, [[660, 100]]],
  ];
  for (const end of ["touchend", "touchcancel"]) {
    for (const [what, o, moves, then] of cases) {
      on = false;
      list.scrollTop = 0;
      const r = lost(o);
      const was = held(r);
      on = true;
      then?.();
      r.ev("touchstart", 600);
      for (const [y, x] of moves) r.tick(40), assert.equal(r.ev("touchmove", y, x).prevented, false, `${what}: the page keeps its gesture`);
      assert.equal(held(r), was, `${what}: it stands still`);
      r.ev(end, moves.at(-1)?.[0] ?? 600);
      if (end === "touchend") {
        assert.equal(held(r), was, `${what}: and at the lift`);
        r.flush();
      }
      springs(r, `${what}, ${end}`);
    }
  }
});

test("a finger whose lift never came: one down off the sheet is the page's, whatever its number, and moves nothing of the sheet's", () => {
  for (const next of [7, 0]) {
    const r = lost();
    const was = held(r);
    const move = (path) => {
      const one = { clientX: 100, clientY: 700, identifier: next };
      let refused = false;
      r.listeners.get("touchmove").fn({ type: "touchmove", touches: [one], changedTouches: [one], target: path[0], composedPath: () => path, cancelable: true, preventDefault: () => (refused = true) });
      return refused;
    };
    assert.equal(move([{}, {}]), false, `finger ${next}: the page scrolls under it`);
    assert.equal(held(r), was, `finger ${next}: the sheet stands where it was left`);
    touch(r, "touchstart", next, 600);
    assert.equal(move([{}, r.el, {}]), true, `finger ${next}: on the sheet, it takes it`);
  }
});

test("a finger whose lift never came, and fingers after it: each lands on a sheet that stands still, and the last one up frees it", () => {
  const r = lost();
  const was = held(r);
  // Tapped twice at once: the second lands before the first one's click is waited out.
  touch(r, "touchstart", 7, 600);
  touch(r, "touchend", 7, 600);
  touch(r, "touchstart", 8, 600);
  r.flush();
  assert.equal(held(r), was, "the first tap's wait is over: nothing moves under the second");
  // Another lands beside it, and one of the two lifts.
  const other = { clientX: 200, clientY: 620, identifier: 9 };
  touch(r, "touchstart", 9, 620, [{ clientX: 100, clientY: 600, identifier: 8 }]);
  touch(r, "touchend", 8, 600, [other]);
  assert.equal(r.timers.length, 0, "one is still down");
  touch(r, "touchend", 9, 620);
  r.flush();
  springs(r, "the last one up");
  // The next finger's lift lost too: it is freed by the one after.
  const twice = lost();
  touch(twice, "touchstart", 7, 600);
  touch(twice, "touchstart", 8, 600);
  touch(twice, "touchend", 8, 600);
  twice.flush();
  springs(twice, "lost twice");
});

test("a finger whose lift never came, on a sheet pulled up: a tap springs it back down to its height, and a pull takes it as tall as it was", () => {
  const up = () => lost(HALF, { from: 454, by: -40 });
  const r = up();
  const was = held(r);
  touch(r, "touchstart", 7, 420);
  touch(r, "touchend", 7, 420);
  assert.equal(held(r), was);
  r.flush();
  assert.equal(r.el.style.props.get("--u-lift"), "0px");
  assert.match(r.el.style.props.get("transition"), /^height 240ms /);
  springs(r, "tapped");
  // By its grab, and by its body: 40px taller than where it stands either way.
  for (const y0 of [420, 600]) {
    const p = up();
    touch(p, "touchstart", 7, y0);
    p.tick(40);
    touch(p, "touchmove", 7, y0 + 10);
    assert.equal(p.el.style.props.get("--u-lift"), "40px", `from ${y0}: no jump`);
    assert.equal(p.el.style.props.get("translate"), "0 0px");
    p.tick(40);
    touch(p, "touchmove", 7, y0 + 30);
    assert.equal(p.el.style.props.get("--u-lift"), "20px");
    p.tick(40);
    touch(p, "touchmove", 7, y0 + 70);
    assert.equal(p.el.style.props.get("--u-lift"), "0px");
    assert.equal(p.el.style.props.get("translate"), "0 20px", "and on down, 1:1");
  }
});

test("a second finger landing beside the one that holds the sheet gives nothing up", () => {
  const r = rig();
  touch(r, "touchstart", 0, 460);
  for (let y = 480; y <= 560; y += 20) r.tick(40), touch(r, "touchmove", 0, y);
  touch(r, "touchstart", 7, 600, [{ clientX: 100, clientY: 560, identifier: 0 }]);
  assert.equal(r.el.style.props.get("translate"), "0 80px", "where the first finger holds it");
  assert.equal(r.timers.length, 0, "not on its way back");
});

test("an `onStop` that throws leaves the sheet free to be dragged again, with nothing of the drag on it", () => {
  const r = rig({ ...WHOLE, throws: true });
  r.pull(300, 500, { steps: 10, ms: 40 });
  assert.throws(() => r.flush(), /the sheet's own/);
  assert.equal(r.stopped.length, 1);
  for (const p of ["translate", "transition", "--u-lift"]) assert.equal(r.el.style.props.has(p), false, `${p} off all the same`);
  assert.equal("settled" in r.el.dataset, false, "let go of");
  // Not left "on its way" for good: the next finger drags it.
  r.ev("touchstart", 300);
  r.tick(40);
  r.ev("touchmove", 340);
  assert.equal(r.el.dataset.settled, "", "a drag again");
  assert.equal(r.el.style.props.get("translate"), "0 0px");
  r.tick(40);
  r.ev("touchmove", 380);
  assert.equal(r.el.style.props.get("translate"), "0 40px");
});

// ------------------------------------------------------------------------------------- the sheets the kit does not draw

test("the sheets the kit does not draw: Dismiss ask's, the boards' pickers, Health's, and a workbook's filter list", () => {
  assert.equal(DELEGATED, ".akd.akd-ph, .pkp.upop.pksh, .hp.upop.pksh, .dlv-filter-pop.upop.pksh");
});

test("a delegated sheet kept in the page and opened again is as it first was, and is the next finger's from its first move", (t) => {
  // The page stood in by hand: one popover the library keeps in the page (a workbook's filter list), closed by its
  // Escape and opened again by its `toggle`.
  const had = Object.fromEntries(["HTMLElement", "Element", "MutationObserver", "KeyboardEvent", "requestAnimationFrame"].map((k) => [k, globalThis[k]]));
  class El {
    constructor() {
      this.dataset = {};
      this.style = style();
      this.style.props.toJSON = () => Object.fromEntries(this.style.props);
      this.listeners = new Map();
      this.shown = true;
      this.isConnected = true;
      this.firstElementChild = null;
      this.parentElement = null;
      this.keys = [];
    }
    addEventListener(type, fn) {
      this.listeners.set(type, fn);
    }
    removeEventListener(type) {
      this.listeners.delete(type);
    }
    getBoundingClientRect() {
      return { top: 444, height: 400 };
    }
    getClientRects() {
      return { length: this.shown ? 1 : 0 };
    }
    matches(sel) {
      return sel === DELEGATED;
    }
    closest() {
      return null;
    }
    contains(n) {
      return n === this;
    }
    querySelectorAll() {
      return [];
    }
    dispatchEvent(e) {
      // The library closes it on Escape, and keeps it in the page.
      this.keys.push(e.key);
      this.shown = false;
      return true;
    }
  }
  const frames = [];
  const frame = () => {
    for (const fn of frames.splice(0)) fn();
  };
  globalThis.HTMLElement = El;
  globalThis.Element = El;
  globalThis.MutationObserver = class {
    observe() {}
    disconnect() {}
  };
  globalThis.KeyboardEvent = class {
    constructor(type, init) {
      Object.assign(this, { type }, init);
    }
  };
  globalThis.requestAnimationFrame = (fn) => frames.push(fn);
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const sheet = new El();
  const heard = new Map();
  const doc = {
    body: {},
    querySelectorAll: () => [sheet],
    addEventListener: (type, fn) => heard.set(type, fn),
    removeEventListener: (type) => heard.delete(type),
  };
  const touch = (type, y) => {
    const one = { clientX: 100, clientY: y, identifier: 0 };
    sheet.listeners.get(type)?.({ type, touches: type === "touchend" ? [] : [one], changedTouches: [one], target: sheet, cancelable: true, preventDefault() {} });
  };
  const on = () => JSON.stringify({ ...Object.fromEntries(sheet.style.props), settled: "settled" in sheet.dataset });
  const off = wireSheetDrags(doc);
  try {
    assert.ok(sheet.listeners.has("touchmove"), "wired as the page is read");
    // A short pull by its grab springs back: its way in stays switched off (a sheet sprung back never rises again
    // under the finger).
    touch("touchstart", 454);
    touch("touchmove", 474);
    touch("touchmove", 484);
    assert.equal(sheet.style.props.get("translate"), "0 10px");
    sheet.listeners.get("touchmove")({ type: "touchmove", touches: [{ clientX: 100, clientY: 484, identifier: 0 }, { clientX: 200, clientY: 484, identifier: 1 }], target: sheet, cancelable: true, preventDefault() {} });
    t.mock.timers.tick(BACK_MS);
    assert.equal(on(), JSON.stringify({ animation: "none", settled: false }), "sprung back (a second finger): let go of, its way in still off");
    // Closed and opened again: it rises from the foot as it first did.
    heard.get("toggle")({ target: sheet, newState: "closed" });
    assert.equal(sheet.style.props.get("animation"), "none", "its closing takes nothing off");
    heard.get("toggle")({ target: sheet, newState: "open" });
    assert.equal(on(), JSON.stringify({ settled: false }), "opened again: nothing of its last drag on it, so its way in runs");

    // Pulled away by its grab: Escape is sent as it leaves, and it is left down there while its way out runs.
    touch("touchstart", 454);
    touch("touchmove", 474);
    touch("touchmove", 754);
    touch("touchend", 754);
    assert.equal(sheet.style.props.get("translate"), "0 416px", "down and away");
    t.mock.timers.tick(BACK_MS);
    assert.deepEqual(sheet.keys, ["Escape"]);
    frame();
    frame();
    assert.equal(sheet.dataset.settled, "", "closed, kept in the page: still as the drag left it");
    assert.equal(sheet.style.props.get("translate"), "0 416px");
    // Another column's filter, at once: the same popover opens again. All of that drag is off before it shows.
    sheet.shown = true;
    heard.get("toggle")({ target: sheet, newState: "open" });
    assert.equal(on(), JSON.stringify({ settled: false }), "opened again where it stands, not under the screen");
    // And it is the next finger's: the way out it was waited on for (600ms) no longer takes it from that finger.
    touch("touchstart", 454);
    touch("touchmove", 474);
    touch("touchmove", 504);
    assert.equal(sheet.style.props.get("translate"), "0 30px");
    t.mock.timers.tick(700);
    assert.equal(sheet.dataset.settled, "", "still held, 700ms after the pull that closed it");
    assert.equal(sheet.style.props.get("translate"), "0 30px", "and where the finger has it");
  } finally {
    off();
    t.mock.timers.reset();
    for (const [k, v] of Object.entries(had)) {
      if (v === undefined) delete globalThis[k];
      else globalThis[k] = v;
    }
  }
  assert.equal(sheet.listeners.size, 0, "its stop takes every listener off");
});

/** A scrim (a host holding a library sheet, or none) and a finger on it, as `scrimTouches` hears it. */
function scrim({ holds = true } = {}) {
  const sheet = {};
  const host = { querySelector: (sel) => (holds && sel === ':scope > [data-driver="scroll-snap"]' ? sheet : null) };
  const clicks = [];
  const on = scrimTouches((h, x, y) => clicks.push({ h, x, y }));
  const pt = (id, x, y) => ({ identifier: id, clientX: x, clientY: y });
  const fire = (type, { target = host, touches = [], changed = [], cancelable = true } = {}) => {
    let prevented = false;
    on({ type, target, currentTarget: host, cancelable, touches, changedTouches: changed, preventDefault: () => (prevented = true) });
    return prevented;
  };
  const down = (x, y, opts = {}) => fire("touchstart", { touches: [pt(1, x, y)], changed: [pt(1, x, y)], ...opts });
  const move = (x, y, opts = {}) => fire("touchmove", { touches: [pt(1, x, y)], changed: [pt(1, x, y)], ...opts });
  const up = (x, y, opts = {}) => fire("touchend", { touches: [], changed: [pt(1, x, y)], ...opts });
  return { host, sheet, clicks, pt, fire, down, move, up };
}

test("the scrim over a library sheet: every move begun on it is cancelled; in the sheet, over no such sheet, or uncancellable it is left", () => {
  const s = scrim();
  s.down(100, 20);
  assert.equal(s.move(100, 21), true, "begun on the scrim (the host itself): the host does not scroll the sheet away");
  assert.equal(s.move(100, 60), true, "and every move after, a drag past the slop too");
  assert.equal(s.move(100, 30, { cancelable: false }), false, "a move that cannot be cancelled (the page already scrolling)");
  assert.equal(s.move(100, 30, { target: s.sheet }), false, "begun in the sheet: the library's own drag");
  const bare = scrim({ holds: false });
  bare.down(100, 20);
  assert.equal(bare.move(100, 21), false, "a popover with no library sheet in it (a desktop or iPad popover)");
  assert.equal(bare.up(100, 21), false);
  assert.deepEqual(bare.clicks, [], "nor is it tapped shut by the page");
});

test("a finger's tap on the scrim, still or wandering a pixel or two, has its end cancelled and sends one click to the scrim where it came down", () => {
  const still = scrim();
  still.down(195, 24);
  assert.equal(still.up(195, 24), true, "its end cancelled: no click of the browser's own, so none twice and none beneath");
  assert.deepEqual(still.clicks, [{ h: still.host, x: 195, y: 24 }], "one click on the scrim: the library's outside press");
  assert.equal(still.up(195, 24), false, "an end with no finger down on the scrim shuts nothing");
  assert.equal(still.clicks.length, 1);

  const jitter = scrim();
  jitter.down(195, 24);
  assert.equal(jitter.move(197, 26), true, "its wander is cancelled (iOS sends no click after it)");
  assert.equal(jitter.move(198, 22), true);
  assert.equal(jitter.up(197, 27), true);
  assert.deepEqual(jitter.clicks, [{ h: jitter.host, x: 195, y: 24 }], "still a tap: the click is sent all the same, where it came down");

  const edge = scrim();
  edge.down(100, 100);
  edge.move(100 + TAP_SLOP * 0.6, 100 + TAP_SLOP * 0.8);
  edge.up(100 + TAP_SLOP * 0.6, 100 + TAP_SLOP * 0.8);
  assert.equal(edge.clicks.length, 1, `within ${TAP_SLOP}px of where it landed (ui-sdk's own slop): a tap`);
  assert.deepEqual(edge.clicks, [{ h: edge.host, x: 100, y: 100 }], "at the press point, so the library's own 10px from its press holds however its point rounds");
});

test("a drag past the slop, a second finger, a cancelled touch, an uncancellable end, or a touch in the sheet shuts nothing", () => {
  const drag = scrim();
  drag.down(100, 20);
  drag.move(100, 20 + TAP_SLOP + 2);
  drag.move(100, 22);
  assert.equal(drag.up(100, 22), false, "back near where it landed, it was a drag still: its end is the browser's");
  assert.deepEqual(drag.clicks, []);

  const far = scrim();
  far.down(100, 20);
  assert.equal(far.up(100, 20 + TAP_SLOP + 1), false, "lifted past the slop with no move heard");
  assert.deepEqual(far.clicks, []);

  const two = scrim();
  two.down(100, 20);
  two.fire("touchstart", { touches: [two.pt(1, 100, 20), two.pt(2, 200, 300)], changed: [two.pt(2, 200, 300)] });
  two.fire("touchend", { touches: [two.pt(1, 100, 20)], changed: [two.pt(2, 200, 300)] });
  assert.equal(two.up(100, 20), false, "a second finger down: a pinch, never a tap");
  assert.deepEqual(two.clicks, []);

  const twoMove = scrim();
  twoMove.down(100, 20);
  twoMove.fire("touchmove", { touches: [twoMove.pt(1, 100, 21), twoMove.pt(2, 200, 300)], changed: [twoMove.pt(1, 100, 21)] });
  assert.equal(twoMove.up(100, 21), false, "a second finger heard first in a move");
  assert.deepEqual(twoMove.clicks, []);

  const cancelled = scrim();
  cancelled.down(100, 20);
  assert.equal(cancelled.fire("touchcancel", { changed: [cancelled.pt(1, 100, 20)] }), false);
  assert.equal(cancelled.up(100, 20), false, "a touch the browser cancelled");
  assert.deepEqual(cancelled.clicks, []);

  const stuck = scrim();
  stuck.down(100, 20);
  assert.equal(stuck.up(100, 20, { cancelable: false }), false, "an end that cannot be cancelled: the browser's own click is left to it");
  assert.deepEqual(stuck.clicks, []);

  const inSheet = scrim();
  inSheet.down(100, 600, { target: inSheet.sheet });
  assert.equal(inSheet.up(100, 600, { target: inSheet.sheet }), false, "a tap in the sheet is the sheet's");
  assert.deepEqual(inSheet.clicks, []);

  const gone = scrim();
  gone.down(100, 20);
  gone.host.querySelector = () => null;
  assert.equal(gone.up(100, 20), false, "its sheet gone from the host meanwhile");
  assert.deepEqual(gone.clicks, []);
});

const SCRIM_TYPES = ["touchstart", "touchmove", "touchend", "touchcancel"];

test("each popover open with a library sheet is listened to for its scrim, from its opening or its sheet's coming until it closes, loses its sheet, leaves the page, or the wiring stops; one with none never is", () => {
  const had = Object.fromEntries(["HTMLElement", "Element", "MutationObserver", "KeyboardEvent"].map((k) => [k, globalThis[k]]));
  class El {
    constructor(open = true, { sheet = true } = {}) {
      this.open = open;
      this.isConnected = true;
      this.listeners = new Map();
      this.children = [];
      this.parentElement = null;
      this.driver = null;
      if (sheet) this.append(Object.assign(new El(false, { sheet: false }), { driver: "scroll-snap" }));
    }
    append(c) {
      this.children.push(c);
      c.parentElement = this;
      return c;
    }
    get firstElementChild() {
      return this.children[0] ?? null;
    }
    addEventListener(type, fn, opts) {
      this.listeners.set(type, { fn, opts });
    }
    removeEventListener(type, fn) {
      if (this.listeners.get(type)?.fn === fn) this.listeners.delete(type);
    }
    matches(sel) {
      if (sel === ":popover-open") return this.open;
      if (sel === '[data-driver="scroll-snap"]') return this.driver === "scroll-snap";
      return false;
    }
    closest() {
      return null;
    }
    contains(n) {
      return n === this || this.children.some((c) => c.contains(n));
    }
    querySelector(sel) {
      return sel === ':scope > [data-driver="scroll-snap"]' ? (this.children.find((c) => c.driver === "scroll-snap") ?? null) : null;
    }
    querySelectorAll() {
      return [];
    }
  }
  /** The moves are heard on the document (a toast shown, Chromium lets them go past the host): whose, by what they refuse. */
  const moves = new Map();
  const refuses = (el) => {
    let no = false;
    const one = { identifier: 1, clientX: 5, clientY: 5 };
    for (const fn of moves.keys()) fn({ type: "touchmove", target: el, currentTarget: doc, cancelable: true, touches: [one], changedTouches: [one], preventDefault: () => (no = true) });
    return no;
  };
  const listened = (el) => {
    assert.ok(!el.listeners.has("touchmove"), "its moves never on the host");
    return SCRIM_TYPES.filter((t) => (t === "touchmove" ? refuses(el) : el.listeners.has(t)));
  };
  let observed, observing;
  globalThis.HTMLElement = El;
  globalThis.Element = El;
  globalThis.MutationObserver = class {
    constructor(fn) {
      observed = fn;
    }
    observe(_n, opts) {
      observing = opts;
    }
    disconnect() {}
  };
  globalThis.KeyboardEvent = class {};
  const up = new El();
  const popover = new El(true, { sheet: false });
  const heard = new Map();
  const doc = {
    body: {},
    querySelectorAll: (sel) => (sel === ":popover-open" ? [up, popover] : []),
    addEventListener: (type, fn, opts) => (type === "touchmove" ? moves.set(fn, opts) : heard.set(type, fn)),
    removeEventListener: (type, fn) => (type === "touchmove" ? moves.delete(fn) : heard.delete(type)),
  };
  try {
    const off = wireSheetDrags(doc);
    assert.deepEqual(listened(up), SCRIM_TYPES, "one up already as a first touch wires the page: start, move, end and cancel");
    assert.deepEqual([...moves.values()].map((o) => o.passive), [false], "its moves can be cancelled, on the document from its opening");
    assert.equal(up.listeners.get("touchend").opts?.passive, false, "its end can be cancelled (a tap finished by the page)");
    const on = [...moves.keys()][0];
    assert.ok(SCRIM_TYPES.every((t) => t === "touchmove" || up.listeners.get(t).fn === on), "one listener, one finger kept, per host");
    assert.deepEqual(listened(popover), [], "an open popover with no library sheet (an iPad's, the desktop's): never listened to");
    const nonSheet = new El(true, { sheet: false });
    heard.get("toggle")({ target: nonSheet, newState: "open" });
    assert.deepEqual(listened(nonSheet), [], "nor one opened later");

    const later = new El();
    heard.get("toggle")({ target: later, newState: "open" });
    assert.deepEqual(listened(later), SCRIM_TYPES, "opened");
    later.open = false;
    heard.get("toggle")({ target: later, newState: "closed" });
    assert.deepEqual(listened(later), [], "closed: let go of, every listener");
    const shut = new El(false);
    heard.get("toggle")({ target: shut, newState: "open" });
    assert.deepEqual(listened(shut), [], "closed again before its toggle came: never listened to");

    // Its sheet come after its opening (its driver's mark set, or the sheet put in): listened to then.
    assert.deepEqual(observing?.attributeFilter, ["data-driver"], "the driver's mark is watched");
    const slow = new El(true, { sheet: false });
    heard.get("toggle")({ target: slow, newState: "open" });
    assert.deepEqual(listened(slow), []);
    const marked = slow.append(new El(false, { sheet: false }));
    marked.driver = "scroll-snap";
    observed([{ type: "attributes", target: marked, addedNodes: [], removedNodes: [] }]);
    assert.deepEqual(listened(slow), SCRIM_TYPES, "its sheet marked after its toggle: listened to");
    slow.children = [];
    observed([{ type: "childList", target: slow, addedNodes: [], removedNodes: [marked] }]);
    assert.deepEqual(listened(slow), [], "its sheet gone while it stays open: let go of");
    const put = new El(false, { sheet: false });
    put.driver = "scroll-snap";
    slow.append(put);
    observed([{ type: "childList", target: slow, addedNodes: [put], removedNodes: [] }]);
    assert.deepEqual(listened(slow), SCRIM_TYPES, "a sheet put in already marked: listened to");
    marked.driver = null;
    put.driver = null;
    observed([{ type: "attributes", target: put, addedNodes: [], removedNodes: [] }]);
    assert.deepEqual(listened(slow), [], "its driver's mark taken off: let go of");

    const gone = new El();
    heard.get("toggle")({ target: gone, newState: "open" });
    gone.isConnected = false;
    observed([{ type: "childList", target: doc.body, addedNodes: [], removedNodes: [gone] }]);
    assert.deepEqual(listened(gone), [], "out of the page: let go of");
    // Out of the page with what holds it: the removed node is an ancestor, not the host.
    const inner = new El();
    const holder = new El(false, { sheet: false });
    holder.append(inner);
    heard.get("toggle")({ target: inner, newState: "open" });
    assert.deepEqual(listened(inner), SCRIM_TYPES);
    inner.isConnected = holder.isConnected = false;
    observed([{ type: "childList", target: doc.body, addedNodes: [], removedNodes: [holder] }]);
    assert.deepEqual(listened(inner), [], "taken out with what holds it: let go of");
    off();
    assert.deepEqual(listened(up), [], "the wiring's stop lets go of every one");
    assert.equal(moves.size, 0, "and leaves none on the document");
    // A web view with no popovers (no `:popover-open`): wired all the same, nothing held.
    const old = { ...doc, querySelectorAll: (sel) => { if (sel === ":popover-open") throw new SyntaxError(sel); return []; } };
    const off2 = wireSheetDrags(old);
    const odd = new El();
    odd.matches = (sel) => {
      if (sel === ":popover-open") throw new SyntaxError(sel);
      return false;
    };
    heard.get("toggle")({ target: odd, newState: "open" });
    assert.deepEqual(listened(odd), []);
    off2();
  } finally {
    for (const [k, v] of Object.entries(had)) {
      if (v === undefined) delete globalThis[k];
      else globalThis[k] = v;
    }
  }
});

test("a sheet's moves are heard on the document, and only while it is drawn as a sheet; a finger elsewhere is nobody's", () => {
  const had = globalThis.ResizeObserver;
  const seen = new Set();
  globalThis.ResizeObserver = class {
    constructor(fn) {
      this.fn = fn;
    }
    observe(el) {
      this.el = el;
      seen.add(this);
    }
    disconnect() {
      seen.delete(this);
    }
  };
  const sized = () => [...seen].forEach((o) => o.fn([]));
  const on = new Map();
  const moves = new Map();
  let boxes = 1;
  let sheet = true;
  const doc = { addEventListener: (type, fn, opts) => (assert.equal(type, "touchmove"), moves.set(fn, opts)), removeEventListener: (type, fn) => (assert.equal(type, "touchmove"), moves.delete(fn)) };
  const el = { ownerDocument: doc, dataset: {}, style: style(), addEventListener: (t, fn) => on.set(t, fn), removeEventListener: (t) => on.delete(t), getBoundingClientRect: () => ({ top: 444, height: 400 }), getClientRects: () => ({ length: boxes }), closest: () => null };
  const at = (type, y) => {
    let prevented = false;
    const one = { clientX: 100, clientY: y, identifier: 0 };
    const e = { type, touches: type === "touchend" ? [] : [one], changedTouches: [one], target: {}, cancelable: true, preventDefault: () => (prevented = true) };
    if (type === "touchmove") for (const fn of moves.keys()) fn(e);
    else on.get(type)(e);
    return prevented;
  };
  const drag = () => sheetDrag(el, { onDismiss: () => undefined, standing: () => sheet, scrim: () => null, scroller: () => null, ignore: () => false, selecting: () => false, reduced: () => true, now: () => 0, timer: () => 0, clearTimer: () => undefined });
  try {
    const stop = drag();
    assert.deepEqual([...moves.values()].map((o) => o.passive), [false], "drawn: one that can refuse, before any finger");
    assert.ok(!on.has("touchmove"), "and none on the sheet");
    assert.equal(at("touchmove", 500), false, "a finger that came down elsewhere is never refused");
    at("touchstart", 460);
    assert.equal(at("touchmove", 500), true, "its own is");
    assert.equal(el.style.props.get("translate"), "0 0px");
    assert.equal(at("touchmove", 540), true);
    assert.equal(el.style.props.get("translate"), "0 40px", "and it follows");
    at("touchend", 540);
    boxes = 0;
    sized();
    assert.equal(moves.size, 0, "closed and kept in the page: none");
    boxes = 1;
    sized();
    assert.equal(moves.size, 1, "opened again");
    sheet = false;
    sized();
    assert.equal(moves.size, 0, "a rail beside the file: none");
    sheet = true;
    at("touchstart", 460);
    assert.equal(moves.size, 1, "a sheet again, its box as it was: from the finger's press");
    at("touchend", 460);
    stop();
    assert.deepEqual([moves.size, on.size, seen.size], [0, 0, 0], "stopped: nothing left on the document or the sheet, nor watched");
    sized();
    assert.equal(moves.size, 0);
  } finally {
    if (had === undefined) delete globalThis.ResizeObserver;
    else globalThis.ResizeObserver = had;
  }
});
