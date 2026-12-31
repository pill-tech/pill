// `itm_01MAFPWJTX50W8YDHXYQSZP3G9` (board `#53101`): a picture's canvas in the panel opens it big on a click; a laptop's
// or an iPad's trackpad pinch zooms a picture and a PDF, in the panel and Expanded, by every way a browser or the iPad
// app says one happened; a trackpad's sideways swipe turns a PDF's page. Checked by behaviour:
//
//   - with no page: `zoomPanFor` (the point under the pointer held), `pinchWheelFactor`, `attachPinch` (WebKit's
//     gestures, Safari's Ctrl+wheel for the same pinch never zoomed twice, fingers that pinch by pointer events, the
//     shell's `pill:trackpad-pinch`, a card left to the page, all let go), and `pdfSwipe` (one flick one page, its
//     momentum spent, a pause, a reverse and a second flick, the first and last page cancelled, a zoomed page's
//     sideways scroll kept, vertical scrolls left alone);
//   - the contracts: the host's Expand only where the bar has one, the picture's wheel not passive, its cursor, the
//     PDF view's overscroll, and the iPad shell's indirect-pointer pinch bridge;
//   - in a real headless Chrome on the Deliverable Surface built by Vite, under the app's CSS: a click on the picture
//     in the panel opens it Expanded (the surface's own `onPlacementChange`), while a drag, a pin, Notes and Expanded
//     itself never do; Ctrl+wheel, Safari's gestures and `pill:trackpad-pinch` zoom a picture and a PDF on the pointer,
//     in the panel and Expanded, every one cancelled; a sideways swipe with its momentum turns one page, the first and
//     last cancelled, a zoomed page scrolls sideways instead; what is typed on a page is kept when a swipe turns it;
//   - in Playwright's WebKit (Safari, the iPad app and the Mac app), with `PILL_WEBKIT=1`: the same typing and swipes.
//     WebKit sends no `blur` when a focused field goes with its page, and Chrome does, so only WebKit can lose the words:
//     `npx playwright-core install --with-deps webkit`, then PILL_WEBKIT=1 node --test (this file).

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";
import { loadMany } from "./ts.mjs";
import { reportPdf } from "./pdf-fixture.mjs";
import { pageDrawn } from "./pdf-page-drawn.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));

const [FIT, PINCH, SWIPE] = await loadMany(["deliverables/adapters/imageFit", "deliverables/pinch", "deliverables/pdf/pdfSwipe"]);

// ------------------------------------------------------------------------------------------------ pure rules

describe("zoom held on the pointer (imageFit)", () => {
  test("zoomPanFor keeps the picture's point under the pointer where it was, any zoom, any pan", () => {
    // A point of the picture at (o - pan) / z from the stage's centre is drawn at pan + z * s.
    for (const [pan, z0, z1, ox, oy] of [
      [{ x: 0, y: 0 }, 1, 2, 100, -50],
      [{ x: 30, y: -12 }, 0.4, 1.7, -220, 140],
      [{ x: -400, y: 260 }, 3, 0.5, 10, 10],
    ]) {
      const s = { x: (ox - pan.x) / z0, y: (oy - pan.y) / z0 };
      const p = FIT.zoomPanFor(pan, z0, z1, ox, oy);
      assert.ok(Math.abs(p.x + z1 * s.x - ox) < 1e-9 && Math.abs(p.y + z1 * s.y - oy) < 1e-9, J({ pan, z0, z1, p }));
    }
    // At the centre, a zoom leaves an unpanned picture where it is; the same zoom changes nothing.
    assert.deepEqual(FIT.zoomPanFor({ x: 0, y: 0 }, 1, 3, 0, 0), { x: 0, y: 0 });
    assert.deepEqual(FIT.zoomPanFor({ x: 5, y: 6 }, 2, 2, 80, 90), { x: 5, y: 6 });
    // Nonsense in, the pan kept: never NaN.
    assert.deepEqual(FIT.zoomPanFor({ x: 5, y: 6 }, 0, 2, 1, 1), { x: 5, y: 6 });
    assert.deepEqual(FIT.zoomPanFor({ x: 5, y: 6 }, 1, Number.NaN, 1, 1), { x: 5, y: 6 });
  });

  test("clampPan: at its edge a picture keeps the fit's 12px, larger than the view or smaller; each way by itself", () => {
    const n = { w: 1000, h: 400 };
    const v = { w: 500, h: 500 };
    // At 1: 500px more than the view across (250 each side, and 12 past its edge), 100px less down (50 each side, 12 short).
    assert.deepEqual(FIT.clampPan({ x: 9999, y: -9999 }, 1, n, v), { x: 262, y: -38 });
    assert.deepEqual(FIT.clampPan({ x: -120, y: 30 }, 1, n, v), { x: -120, y: 30 }, "within: untouched");
    assert.deepEqual(FIT.clampPan({ x: Number.NaN, y: 10 }, 1, n, v), { x: 0, y: 10 }, "never NaN");
    // A card's crop keeps no margin: its edges meet the view's.
    assert.deepEqual(FIT.clampPan({ x: 9999, y: -9999 }, 1, n, v, 0), { x: 250, y: -50 });
    // Fitted, the way that limits it has no room at all (a rounding is none), so a drag leaves it where it is.
    for (const size of [{ w: 1344, h: 756 }, { w: 3024, h: 4032 }, { w: 1000, h: 400 }]) {
      const p = FIT.clampPan({ x: 300, y: 300 }, FIT.fitZoomFor(size, 481, 533), size, { w: 481, h: 533 });
      assert.equal(p[size.w / size.h > 1 ? "x" : "y"], 0, J({ size, p }));
    }
    assert.deepEqual(FIT.clampPan({ x: 5, y: 5 }, 1, n, { w: 0, h: 0 }).x, 5, "a view with no room yet: no nonsense");
  });

  test("in at one point and out at another, over and over: the picture is never pushed out of its view (Review 1 P2-4)", () => {
    const n = { w: 1344, h: 756 };
    const v = { w: 480, h: 700 };
    const fit = FIT.fitZoomFor(n, v.w, v.h);
    let z = fit;
    let pan = { x: 0, y: 0 };
    const to = (f, ox) => {
      const z1 = FIT.zoomStep(z, f, fit);
      pan = FIT.clampPan(FIT.zoomPanFor(pan, z, z1, ox, 0), z1, n, v);
      z = z1;
      const left = v.w / 2 + pan.x - (n.w * z) / 2;
      const shown = Math.min(v.w, left + n.w * z) - Math.max(0, left);
      assert.ok(shown >= Math.min(v.w - FIT.FIT_PAD / 2, n.w * z) - 1e-6, `all that can show does, but the margin: ${J({ z, pan, shown })}`);
    };
    for (let round = 0; round < 3; round++) {
      for (let i = 0; i < 9; i++) to(6 ** (1 / 9), -200);
      for (let i = 0; i < 9; i++) to(6 ** (-1 / 9), 200);
    }
  });

  test("backToFit: a zoom out that comes to the fit is the fit; a zoom in, or a picture smaller than its fit, never is", () => {
    assert.equal(FIT.backToFit(1, 0.4, 0.4), true);
    assert.equal(FIT.backToFit(1, 0.2, 0.4), true, "past it");
    assert.equal(FIT.backToFit(1, 0.403, 0.4), true, "a hair above it");
    assert.equal(FIT.backToFit(1, 0.5, 0.4), false, "not there yet");
    assert.equal(FIT.backToFit(0.4, 0.402, 0.4), false, "a slow pinch in from the fit is never held at it");
    assert.equal(FIT.backToFit(0.2, 0.15, 0.4), false, "zooming out never makes it bigger (#19502)");
  });
});

describe("pinch.ts", () => {
  test("pinchWheelFactor: a pinch's few pixels follow it, a mouse's notch is one bounded step, lines are 16px", () => {
    assert.ok(Math.abs(PINCH.pinchWheelFactor(-4) - Math.exp(0.04)) < 1e-12, "4px in: 4%");
    assert.ok(PINCH.pinchWheelFactor(-4) > 1 && PINCH.pinchWheelFactor(4) < 1);
    assert.equal(PINCH.pinchWheelFactor(-100), Math.exp(0.25), "a notch: bounded");
    assert.equal(PINCH.pinchWheelFactor(1000), Math.exp(-0.25));
    assert.equal(PINCH.pinchWheelFactor(-1, 1), PINCH.pinchWheelFactor(-16));
    assert.equal(PINCH.wheelPx(1, 2), 400);
  });

  /** An element as the page has one: events, attributes. */
  const fakeEl = () => {
    const t = new EventTarget();
    const attrs = new Map();
    return Object.assign(t, { setAttribute: (k, v) => attrs.set(k, v), removeAttribute: (k) => attrs.delete(k), hasAttribute: (k) => attrs.has(k) });
  };
  const ev = (type, props = {}) => Object.assign(new Event(type, { cancelable: true, bubbles: true }), props);
  const tp = (phase, scale, x = 10, y = 20) => new CustomEvent(PINCH.TRACKPAD_PINCH_EVENT, { cancelable: true, bubbles: true, detail: { phase, scale, clientX: x, clientY: y } });
  const rig = (o = {}) => {
    const el = fakeEl();
    const win = new EventTarget();
    let z = o.z ?? 1;
    const calls = [];
    let pinches = 0;
    const p = PINCH.attachPinch(el, { zoom: () => z, zoomAt: (n, x, y) => (calls.push([n, x, y]), (z = n)), enabled: o.enabled, touchPinching: o.touch, onPinch: () => pinches++ }, win);
    return { el, win, p, calls, z: () => z, pinches: () => pinches };
  };

  test("WebKit's gestures zoom from the start's zoom by `scale`, on the point; every one is cancelled; the mark comes and goes", () => {
    const r = rig({ z: 0.5 });
    assert.equal(r.el.hasAttribute("data-pinch-zoom"), true);
    const s = ev("gesturestart", { scale: 1, clientX: 40, clientY: 50 });
    r.el.dispatchEvent(s);
    assert.equal(s.defaultPrevented, true);
    assert.equal(r.p.gesturing(), true, "Safari's Ctrl+wheel for the same pinch is the gesture's");
    assert.equal(r.pinches(), 1);
    for (const scale of [1.5, 2, 3]) {
      const c = ev("gesturechange", { scale, clientX: 40, clientY: 50 });
      r.el.dispatchEvent(c);
      assert.equal(c.defaultPrevented, true);
    }
    // From the start's zoom, never compounded.
    assert.deepEqual(r.calls, [[0.75, 40, 50], [1, 40, 50], [1.5, 40, 50]]);
    const e = ev("gestureend", { scale: 3 });
    r.el.dispatchEvent(e);
    assert.equal(e.defaultPrevented, true);
    assert.equal(r.p.gesturing(), false);
    r.p.detach();
    assert.equal(r.el.hasAttribute("data-pinch-zoom"), false);
    r.el.dispatchEvent(ev("gesturechange", { scale: 9 }));
    assert.equal(r.calls.length, 3, "let go: heard no more");
  });

  test("two fingers that only rest or scroll (a scale of 1 or so) zoom nothing; past the dead zone it is followed, back through 1 too (P2-3)", () => {
    const r = rig({ z: 0.5 });
    r.el.dispatchEvent(ev("gesturestart", { scale: 1 }));
    for (const scale of [1, 1.005, 0.99, 1.015]) {
      const c = ev("gesturechange", { scale });
      r.el.dispatchEvent(c);
      assert.equal(c.defaultPrevented, true, "the page never zooms");
    }
    assert.deepEqual(r.calls, []);
    r.el.dispatchEvent(ev("gesturechange", { scale: 1.1 }));
    r.el.dispatchEvent(ev("gesturechange", { scale: 1 }));
    assert.deepEqual(r.calls.map((c) => c[0]), [0.55, 0.5]);
    r.el.dispatchEvent(ev("gestureend"));
    r.el.dispatchEvent(tp("start", 1));
    r.el.dispatchEvent(tp("change", 1.01));
    assert.equal(r.calls.length, 2, "the iPad's trackpad alike");
    r.el.dispatchEvent(tp("change", 0.9));
    assert.equal(r.calls.length, 3);
  });

  test("a gesture that ends while the element no longer pinches is over (Review 1 Minor 1)", () => {
    let on = true;
    const r = rig({ z: 2, enabled: () => on });
    r.el.dispatchEvent(ev("gesturestart", { scale: 1 }));
    r.el.dispatchEvent(tp("start", 1));
    on = false;
    const e = ev("gestureend", { scale: 1 });
    r.el.dispatchEvent(e);
    r.el.dispatchEvent(tp("end", 1));
    assert.equal(e.defaultPrevented, false, "left to the page");
    assert.equal(r.p.gesturing(), false, "Ctrl+wheel zooms again");
  });

  test("a lost focus ends a gesture never ended (Safari's Ctrl+wheel zooms again)", () => {
    const r = rig();
    r.el.dispatchEvent(ev("gesturestart", { scale: 1 }));
    assert.equal(r.p.gesturing(), true);
    r.win.dispatchEvent(new Event("blur"));
    assert.equal(r.p.gesturing(), false);
  });

  test("fingers on glass pinch by pointer events already: the gesture is cancelled and zooms nothing (never twice)", () => {
    let fingers = 2;
    const r = rig({ touch: () => fingers >= 2 });
    r.el.dispatchEvent(ev("gesturestart", { scale: 1 }));
    const c = ev("gesturechange", { scale: 2 });
    r.el.dispatchEvent(c);
    assert.equal(c.defaultPrevented, true, "the page never zooms");
    assert.deepEqual(r.calls, [], "the pointer events' pinch zooms it, once");
    fingers = 0;
    r.el.dispatchEvent(ev("gesturechange", { scale: 2 }));
    assert.equal(r.calls.length, 1, "a trackpad's gesture (no fingers down) zooms");
  });

  test("the iPad app's `pill:trackpad-pinch`: start, change (from the start's zoom), end; each cancelled", () => {
    const r = rig({ z: 2 });
    const s = tp("start", 1);
    r.el.dispatchEvent(s);
    assert.equal(s.defaultPrevented, true, "the shell holds the web view's own zoom off");
    assert.equal(r.pinches(), 1);
    r.el.dispatchEvent(tp("change", 1.25, 300, 400));
    r.el.dispatchEvent(tp("change", 0.5, 310, 410));
    const e = tp("end", 0.5);
    r.el.dispatchEvent(e);
    assert.equal(e.defaultPrevented, true);
    assert.deepEqual(r.calls, [[2.5, 300, 400], [1, 310, 410]]);
    // A change with no start (the start went elsewhere): from the zoom now.
    r.el.dispatchEvent(tp("change", 2));
    assert.deepEqual(r.calls.at(-1), [2, 10, 20]);
    // A bad scale is no zoom change.
    r.el.dispatchEvent(tp("start", 1));
    r.el.dispatchEvent(tp("change", Number.NaN));
    assert.deepEqual(r.calls.at(-1), [2, 10, 20]);
  });

  test("not enabled (a card's crop): every event is left to the page, uncancelled, nothing zoomed", () => {
    const r = rig({ enabled: () => false });
    for (const e of [ev("gesturestart", { scale: 1 }), ev("gesturechange", { scale: 2 }), ev("gestureend"), tp("start", 1), tp("change", 2), tp("end", 2)]) {
      r.el.dispatchEvent(e);
      assert.equal(e.defaultPrevented, false, e.type);
    }
    assert.deepEqual(r.calls, []);
    assert.equal(r.p.gesturing(), false);
  });
});

describe("pdfSwipe.ts", () => {
  const base = { deltaY: 0, canScrollLeft: false, canScrollRight: false, canPrevPage: true, canNextPage: true };
  /** Wheels `dxs` at `step` ms apart from `t0`: the actions and whether each was cancelled. */
  const run = (sw, dxs, { t0 = 1000, step = 16, ...o } = {}) => dxs.map((dx, i) => sw.feed({ ...base, ...o, deltaX: dx, timeStamp: t0 + i * step }));
  const flick = [4, 10, 18, 28, 22]; // 60px, one turn, on the 4th wheel
  const tail = [16, 12, 9, 7, 5, 4, 3, 2, 2, 1, 1, 1];

  test("one flick with its momentum tail is one page; every wheel of it is cancelled", () => {
    const sw = SWIPE.createPdfSwipe();
    const r = run(sw, [...flick, ...tail]);
    assert.deepEqual(r.map((x) => x.action).filter((a) => a !== "none"), ["next"]);
    assert.equal(r.findIndex((x) => x.action === "next"), 3, "at 60px");
    assert.ok(r.every((x) => x.prevent), "never Back or Forward");
    assert.equal(sw.state().mode, "locked");
  });

  test("to the left: the previous page; a line-mode wheel counts 16px a line", () => {
    const sw = SWIPE.createPdfSwipe();
    assert.deepEqual(run(sw, [-30, -35]).map((x) => x.action), ["none", "prev"]);
    const lines = SWIPE.createPdfSwipe();
    assert.deepEqual(run(lines, [2, 2], { deltaMode: 1 }).map((x) => x.action), ["none", "next"]);
  });

  test("a pause unlocks; a second flick after the tail decayed turns again; a reverse turns back at once", () => {
    const sw = SWIPE.createPdfSwipe();
    run(sw, [...flick, ...tail], { t0: 0 });
    // After a pause longer than SWIPE_IDLE_MS: a new gesture.
    assert.deepEqual(run(sw, flick, { t0: 2000 }).map((x) => x.action).filter((a) => a !== "none"), ["next"]);
    // Momentum still coming, decayed to 1px, then a new strong push 200ms after the turn: a second page.
    const t = 4000;
    const a = run(sw, [...flick, 10, 6, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1], { t0: t });
    assert.deepEqual(a.map((x) => x.action).filter((x) => x !== "none"), ["next"]);
    const b = run(sw, [30, 40], { t0: t + 16 * 17 });
    assert.deepEqual(b.map((x) => x.action), ["none", "next"], "a distinct second flick");
    // Straight back the other way, still within the gesture: unlocked at once.
    const c = run(sw, [-20, -30, -25], { t0: t + 16 * 19 });
    assert.deepEqual(c.map((x) => x.action), ["none", "none", "prev"]);
  });

  test("a wobble the wrong way at the edge of a zoomed page leaves the pan after it a pan (Review 1 P2-1)", () => {
    const sw = SWIPE.createPdfSwipe();
    const r = run(sw, [-1, 10, 25, 30, 20], { canScrollRight: true });
    assert.deepEqual(r.map((x) => x.action), ["none", "none", "none", "none", "none"]);
    assert.deepEqual(r.map((x) => x.prevent), [true, false, false, false, false], "the view scrolls from the turn on");
    // A pan's own wobble at the far edge is still that pan, never a page turn.
    const pan = SWIPE.createPdfSwipe();
    run(pan, [20, 30], { canScrollRight: true });
    const s = run(pan, [-1, 10, 30, 40], { t0: 1032, canScrollLeft: true });
    assert.ok(s.every((x) => x.action === "none" && !x.prevent));
  });

  test("a page turned at the right edge, then panned back at once: a pan, the page stays (Review 1 P2-1)", () => {
    const sw = SWIPE.createPdfSwipe();
    assert.ok(run(sw, flick, { canScrollLeft: true }).some((x) => x.action === "next"));
    const back = run(sw, [-12, -30, -40, -30], { t0: 1000 + 16 * 8, canScrollLeft: true });
    assert.ok(back.every((x) => x.action === "none" && !x.prevent), J(back));
  });

  test("one swipe that starts slowly and speeds up is one page (Review 1 P2-2); so is a slow one that wobbles first", () => {
    const rising = Array.from({ length: 26 }, (_, i) => 5 + (17 * i) / 25);
    const falling = [20, 16, 12, 9, 6, 4, 2, 1, 1];
    const one = (dxs) => {
      const sw = SWIPE.createPdfSwipe();
      return run(sw, dxs).map((x) => x.action).filter((a) => a !== "none");
    };
    assert.deepEqual(one([...rising, ...falling]), ["next"]);
    assert.deepEqual(one([...Array.from({ length: 30 }, (_, i) => [2, 3, 1][i % 3]), 6, 12, 18, 24, 26, 20, 12, 5, 2]), ["next"], "3px, 1px, 3px is a slow hand, not a decayed flick");
    // The same swipe, its momentum run down, then a clear second flick: the second page.
    assert.deepEqual(one([...rising, ...falling, 30, 45]), ["next", "next"]);
  });

  test("a long scroll down the page that drifts sideways never adds up to a turn (Review 1 Minor 3)", () => {
    const sw = SWIPE.createPdfSwipe();
    const seen = [];
    for (let t = 0; t < 8000; t += 16) seen.push(sw.feed({ ...base, deltaX: t % 352 === 0 ? 6 : 0, deltaY: t % 352 === 0 ? 0 : 12, timeStamp: 1000 + t }).action);
    assert.ok(seen.every((a) => a === "none"));
  });

  test("the tail never re-flicks: still-strong momentum soon after the turn turns nothing", () => {
    const sw = SWIPE.createPdfSwipe();
    const r = run(sw, [20, 30, 40, 38, 36, 34, 30, 28, 26, 22, 20, 18, 14, 10, 6]);
    assert.deepEqual(r.map((x) => x.action).filter((a) => a !== "none"), ["next"]);
  });

  test("at the first and the last page: nothing turns, and every wheel is still cancelled (never Back or Forward)", () => {
    const first = SWIPE.createPdfSwipe();
    const r = run(first, [-20, -30, -40, -20, -10, -5], { canPrevPage: false });
    assert.ok(r.every((x) => x.action === "none" && x.prevent));
    const last = SWIPE.createPdfSwipe();
    const s = run(last, [20, 30, 40, 20, 10, 5], { canNextPage: false });
    assert.ok(s.every((x) => x.action === "none" && x.prevent));
  });

  test("a page zoomed past the view scrolls sideways for the whole gesture, even past the scroll's edge; the next swipe turns", () => {
    const sw = SWIPE.createPdfSwipe();
    const r = run(sw, [20, 30, 40], { canScrollRight: true });
    assert.ok(r.every((x) => x.action === "none" && !x.prevent), "the view's own scroll");
    // The scroll met its edge mid-swipe: still the same gesture, still a scroll.
    const s = run(sw, [40, 30, 20, 10], { t0: 1048, canScrollRight: false });
    assert.ok(s.every((x) => x.action === "none" && !x.prevent));
    // A new swipe from the edge turns the page.
    assert.ok(run(sw, flick, { t0: 2000, canScrollRight: false }).some((x) => x.action === "next"));
    // Room to scroll only the other way: a swipe this way turns.
    const other = SWIPE.createPdfSwipe();
    assert.ok(run(other, flick, { canScrollLeft: true }).some((x) => x.action === "next"));
  });

  test("a scroll down the page (even drifting sideways) is never a swipe, nor cancelled; a turn back mid-swipe starts over", () => {
    const sw = SWIPE.createPdfSwipe();
    const r = [10, 20, 30, 40].map((dy, i) => sw.feed({ ...base, deltaX: dy * 0.6, deltaY: dy, timeStamp: 1000 + i * 16 }));
    assert.ok(r.every((x) => x.action === "none" && !x.prevent));
    assert.equal(sw.state().mode, "idle");
    const back = SWIPE.createPdfSwipe();
    assert.ok(run(back, [30, -25, 20, -25, 30]).every((x) => x.action === "none"), "back and forth never adds up to a turn");
  });

  test("sidewaysRoom: left to right and right to left, and a view that does not overflow", () => {
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: 0, scrollWidth: 500, clientWidth: 500 }), { left: false, right: false });
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: 0, scrollWidth: 900, clientWidth: 500 }), { left: false, right: true });
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: 400, scrollWidth: 900, clientWidth: 500 }), { left: true, right: false });
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: 200, scrollWidth: 900, clientWidth: 500 }), { left: true, right: true });
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: 0, scrollWidth: 900, clientWidth: 500 }, true), { left: true, right: false });
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: -400, scrollWidth: 900, clientWidth: 500 }, true), { left: false, right: true });
    // Gutters of 15px at both edges, as Chrome measured them: 406px said, 391px scrolled at most.
    const gutters = { scrollWidth: 856, clientWidth: 450, offsetWidth: 480 };
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: 391, ...gutters }), { left: true, right: false }, "the right edge is the edge");
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: 380, ...gutters }), { left: true, right: true });
    // Right to left the spare gutter is at the right edge still: from -15 (never 0) to -406 (Review 2 N1).
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: -15, ...gutters }, true), { left: true, right: false }, "the right edge is the edge");
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: -26, ...gutters }, true), { left: true, right: true });
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: -391, ...gutters }, true), { left: true, right: true }, "a gutter still to go");
    assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: -406, ...gutters }, true), { left: false, right: true });
    // A page that fits scrolls nowhere, though Chrome says a gutter's worth.
    for (const rtl of [false, true]) assert.deepEqual(SWIPE.sidewaysRoom({ scrollLeft: 0, scrollWidth: 465, clientWidth: 450, offsetWidth: 480 }, rtl), { left: false, right: false });
  });
});

// ------------------------------------------------------------------------------------------------ contracts

describe("the contracts", () => {
  test("the host's Expand: optional, only where the bar offers Expand and the surface can move; Compare's other side has none", () => {
    assert.match(read("deliverables/hostContext.ts"), /\n  expand\?: \(\) => void;\n/);
    const s = read("deliverables/DeliverableSurface.tsx");
    assert.match(s, /get expand\(\) \{\s*return chrome\(\)\.right\.includes\("expand"\) && !!props\.onPlacementChange \? \(\) => void movePlacement\("fullpage"\) : undefined;\s*\}/);
    assert.match(s, /const beforeHost = Object\.create\(host, \{[^\n]*expand: \{ value: undefined, enumerable: true \}/);
  });

  test("the picture: its wheel not passive (no JSX onWheel), every pinch through pinch.ts, a click (not a press) opens it, its cursor", () => {
    const img = read("deliverables/adapters/ImageAdapter.tsx");
    assert.doesNotMatch(img, /onWheel=\{/, "a JSX wheel is passive: a pinch would zoom the whole app");
    assert.match(img, /el\.addEventListener\("wheel", onWheel, \{ passive: false \}\);/);
    assert.match(img, /el\.removeEventListener\("wheel", onWheel\);/);
    assert.match(img, /const p = attachPinch\(el, \{/);
    assert.match(img, /touchPinching: \(\) => fingers\.size >= 2,/);
    assert.match(img, /if \(pinchCtl\?\.gesturing\(\)\) return;/);
    assert.match(img, /zoomAround\(untrack\(zoom\) \* f, e\.clientX, e\.clientY\);/);
    assert.match(img, /const canExpand = \(\) => !!host\?\.expand && !annotating\(\) && !broken\(\) && drawable\(\) && !!natural\(\);/);
    assert.match(img, /onClick=\{onClick\}/);
    assert.match(img, /data-expandable=\{canExpand\(\) \? "" : undefined\}/);
    assert.match(img, /\.dla-pin, \.dla-notice, button, a, input, textarea, \[role='button'\]/);
    // The invariants other suites hold, untouched.
    assert.match(img, /if \(!e\.ctrlKey && !e\.metaKey && !free\) return;/);
    assert.match(img, /class="dla-viewport"[\s\S]{0,260}?data-no-swipe-back=\{props\.placement === "inline" \? undefined : ""\}/);
    const css = read("deliverables/adapters/adapters.css");
    assert.ok(css.includes(".dla-viewport[data-expandable][data-fitted]:not([data-annotating]){cursor:zoom-in}"));
    assert.ok(css.includes('.akp-file[data-placement="panel"] .dla-viewport[data-fitted]:not([data-annotating]){touch-action:pan-y}'));
  });

  test("the PDF: its pinch through pinch.ts, Safari's Ctrl+wheel never twice, a swipe's wheel not passive, no overscroll", () => {
    const pdf = read("deliverables/adapters/PdfAdapter.tsx");
    assert.match(pdf, /el\.addEventListener\("wheel", onWheel, \{ passive: false \}\)/);
    assert.match(pdf, /if \(!\(e\.ctrlKey \|\| e\.metaKey\) \|\| !view/);
    assert.match(pdf, /if \(pinchCtl\?\.gesturing\(\)\) return;/);
    assert.match(pdf, /el\.addEventListener\("wheel", onSwipe, \{ passive: false \}\);/);
    assert.match(pdf, /const p = attachPinch\(el, \{\s*zoom: /);
    assert.match(pdf, /if \(r\.prevent\) e\.preventDefault\(\);/);
    assert.match(read("deliverables/pdf/pdfEditModel.ts"), /export const WHEEL_ZOOM_PER_PX = 0\.0025;/);
    assert.match(read("deliverables/adapters/adapters.css"), /\n\.dla-pdf-view\{[^}]*overscroll-behavior-x:contain/);
  });

  test("a swipe puts down what is typed before it turns the page, and turns nothing while a text box stays open (Review 1 P1-1, Review 2 N2)", () => {
    // Chrome blurs a field that goes with its page, WebKit does not: only a WebKit run (PILL_WEBKIT=1) loses the words
    // without this, so its order is held here too, where every run looks.
    const pdf = read("deliverables/adapters/PdfAdapter.tsx").replace(/^\s*(?:\/\/|\*|\/\*).*$/gm, "");
    const fn = (name) => {
      const at = pdf.indexOf(`const ${name} = (`);
      assert.ok(at >= 0, name);
      return pdf.slice(at, pdf.indexOf("\n  };\n", at));
    };
    const swipe = fn("onSwipe");
    assert.equal(swipe.split("typingDown()").length - 1, 1);
    assert.equal(swipe.match(/\bgo\(/g)?.length, 1, "one way to turn the page");
    assert.match(swipe, /if \(r\.action === "none" \|\| !typingDown\(\)\) return;/, "asked, and its no is heard");
    assert.ok(swipe.indexOf("typingDown()") < swipe.search(/\bgo\(/), "before the page turns");
    assert.doesNotMatch(swipe, /setPage\(/, "never round it");
    const down = fn("typingDown");
    const order = [/\.blur\(\)/, /\bflush\(\)/, /return !untrack\(edit\.typing\)/].map((re) => down.search(re));
    assert.ok(order.every((i) => i >= 0) && order[0] < order[1] && order[1] < order[2], `blurred, landed, then asked: ${order}`);
  });

  test("the iPad shell: a trackpad's pinch alone (indirect pointer), handed to the page, the web view's own zoom held off when taken", () => {
    const sw = readFileSync(resolve(APP, "../../mobile/ios/App/App/MainViewController.swift"), "utf8");
    assert.match(sw, /final class TrackpadPinchBridge: NSObject, UIGestureRecognizerDelegate/);
    // A trackpad's alone unless said: `TrackpadPinchBridge()` never hears a finger on the glass.
    assert.match(sw, /recognizer\.allowedTouchTypes = \[NSNumber\(value: touches\.rawValue\)\]/);
    assert.match(sw, /init\(touches: UITouch\.TouchType = \.indirectPointer, within: String\? = nil\)/);
    assert.match(sw, /let pinch = TrackpadPinchBridge\(\)\s*pinch\.install/);
    assert.match(sw, /static let eventName = "pill:trackpad-pinch"/);
    assert.ok(sw.includes(String.raw`new CustomEvent(\"\(eventName)\",{bubbles:true,cancelable:true,detail:{phase:p,scale:\(s),clientX:x,clientY:y}});`));
    assert.match(sw, /document\.elementFromPoint\(x,y\)/);
    assert.match(sw, /return ev\.defaultPrevented;/);
    assert.match(sw, /webView\?\.scrollView\.pinchGestureRecognizer/);
    // Held off, then back as it was: Capacitor turns it off for good, and the hold never turns it on again (Minor 2).
    assert.match(sw, /if hold \{\s*pageZoomWasEnabled = zoom\.isEnabled\s*zoom\.isEnabled = false\s*\} else \{\s*zoom\.isEnabled = pageZoomWasEnabled\s*\}/);
    assert.match(sw, /if phase == "end" \{ holdPageZoom\(false\) \}/);
    assert.match(sw, /pinch\.install\(on: webView\)\s*trackpadPinch = pinch/);
    // Before iOS 17 a trackpad's pinch is simulated finger touches unless the app says it takes indirect input.
    assert.match(readFileSync(resolve(APP, "../../mobile/ios/App/App/Info.plist"), "utf8"), /<key>UIApplicationSupportsIndirectInputEvents<\/key>\s*<true\/>/);
    assert.equal(PINCH.TRACKPAD_PINCH_EVENT, "pill:trackpad-pinch");
  });

  test("two fingers on the glass: handed on by the iOS and Android shells over an HTML file's frame alone (#59658)", () => {
    const sw = readFileSync(resolve(APP, "../../mobile/ios/App/App/MainViewController.swift"), "utf8");
    assert.match(sw, /let frame = TrackpadPinchBridge\(touches: \.direct, within: TrackpadPinchBridge\.frameSelector\)\s*frame\.install\(on: webView\)\s*framePinch = frame/);
    assert.equal((sw.match(/touches: \.direct/g) ?? []).length, 2, "one such bridge (and the words on it)");
    assert.ok(sw.includes(`static let frameSelector = "[${PINCH.PINCH_FRAME_ATTR}]"`));
    // Refused where it did not start on the frame, so a picture's or a PDF's own fingers are never sent a second pinch.
    assert.match(sw, /self\.refused = self\.within != nil/);
    assert.match(sw, /guard !refused \|\| phase == "end" else \{ return \}/);
    const kt = readFileSync(resolve(APP, "../../mobile/android/app/src/main/java/dev/pill/app/FramePinchBridge.kt"), "utf8");
    assert.ok(kt.includes(`FRAME_PINCH_EVENT = "${PINCH.TRACKPAD_PINCH_EVENT}"`));
    assert.ok(kt.includes(`FRAME_PINCH_SELECTOR = "[${PINCH.PINCH_FRAME_ATTR}]"`));
    assert.match(kt, /detector\.onTouchEvent\(event\)\s*false/, "it only watches: every touch is still the WebView's");
    assert.match(readFileSync(resolve(APP, "../../mobile/android/app/src/main/java/dev/pill/app/MainActivity.kt"), "utf8"), /webView\?\.let \{ FramePinchBridge\(it\)\.install\(\) \}/);
    // The two shells' scripts are one script: the Swift literals unescaped, each figure's place left as a mark.
    const swift = sw.slice(sw.indexOf("static func script("));
    const line = (name) => JSON.parse(`"${new RegExp(`let ${name} = "((?:[^"\\\\]|\\\\.|\\\\\\((?:[^()]|\\([^()]*\\))*\\))*)"`).exec(swift)[1].replace(/\\\((?:[^()]|\([^()]*\))*\)/g, "@")}"`);
    const ios = line("open") + line("start") + line("held") + line("fire") + line("send");
    const body = kt.slice(kt.indexOf("return \"(function()"), kt.indexOf("})()\"") + 5);
    const android = [...body.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => JSON.parse(`"${m[1].replace(/\$\{[^}]*\}|\$\w+/g, "@")}"`)).join("");
    assert.equal(android, ios);
  });
});

// ------------------------------------------------------------------------------------------------ in Chrome

/** A headless Chrome on one page, spoken to over its debugging protocol: real mouse, wheel and touch input. */
async function openChrome(url, flags = []) {
  const chrome = process.env.CHROME;
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1440,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), ...flags, "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Page.enable", {}, sessionId);
  const size = async (width, height, touch = false) => {
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: touch && width < 600 }, sessionId);
    await send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false }, sessionId);
  };
  await size(1440, 900);
  await send("Page.navigate", { url }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 20_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  const mouse = (type, x, y, extra = {}) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", ...extra }, sessionId);
  const drag = async (points) => {
    const [first, ...rest] = points;
    await mouse("mouseMoved", first.x, first.y, { button: "none" });
    await mouse("mousePressed", first.x, first.y, { buttons: 1, clickCount: 1 });
    for (const p of rest) await mouse("mouseMoved", p.x, p.y, { buttons: 1 });
    const last = rest.at(-1) ?? first;
    await mouse("mouseReleased", last.x, last.y, { buttons: 0, clickCount: 1 });
  };
  const click = (p) => drag([p]);
  /** A press held: pressed, moved and let go as separate steps. */
  const press = async (p) => {
    await mouse("mouseMoved", p.x, p.y, { button: "none" });
    await mouse("mousePressed", p.x, p.y, { buttons: 1, clickCount: 1 });
  };
  const moveTo = (p) => mouse("mouseMoved", p.x, p.y, { buttons: 1 });
  const release = (p) => mouse("mouseReleased", p.x, p.y, { buttons: 0, clickCount: 1 });
  const type = (text) => send("Input.insertText", { text }, sessionId);
  const tap = async (p) => {
    await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: p.x, y: p.y }] }, sessionId);
    await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }, sessionId);
  };
  /** A wheel at `p` (a trackpad's pinch is a wheel with Ctrl held, `modifiers` 2; its swipe a wheel with `deltaX`). */
  const wheel = (p, deltaX, deltaY, modifiers = 0) => send("Input.dispatchMouseEvent", { type: "mouseWheel", x: p.x, y: p.y, deltaX, deltaY, modifiers, button: "none" }, sessionId);
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, until, click, drag, press, moveTo, release, type, tap, wheel, size, close, said };
}

/** A finger's Chrome (`pointer: coarse`), as an iPad and a phone report it: a pin has its finger reach there alone. */
const COARSE_FLAGS = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

/** Playwright's WebKit on one page, by the names `openChrome` gives: a real mouse, keyboard and wheel. */
async function openWebKit(url) {
  const { webkit } = await import("playwright-core");
  const browser = await webkit.launch();
  const p = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const said = [];
  p.on("pageerror", (e) => said.push(String(e?.stack ?? e)));
  p.on("console", (m) => m.type() === "error" && said.push(m.text()));
  await p.goto(url);
  const run = (expression) => p.evaluate(expression);
  const until = async (expression, ms = 20_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  const wheel = async (at, deltaX, deltaY) => {
    await p.mouse.move(at.x, at.y);
    await p.mouse.wheel(deltaX, deltaY);
  };
  return { run, until, click: (at) => p.mouse.click(at.x, at.y), type: (text) => p.keyboard.type(text), wheel, close: () => browser.close(), said, version: browser.version() };
}

const ENTRY = `import { render } from "@solidjs/web";
import { For, createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { DeliverableHostContext } from ${J(resolve(SRC, "deliverables/hostContext.ts"))};
import { imageAdapter } from ${J(resolve(SRC, "deliverables/adapters/ImageAdapter.tsx"))};
import { pdfAdapter } from ${J(resolve(SRC, "deliverables/adapters/PdfAdapter.tsx"))};
import sprite from ${J(`${resolve(SRC, "design/sprite.svg")}?raw`)};
import ${J(resolve(SRC, "design/no-focus-outline.css"))};

const AGENT = { kind: "thread", thread: "thr_a" };
const ME = { kind: "member", member: "mem_1" };

/** The surface as the app stands it: the Side Panel beside a thread (480px), or Expanded (the whole window). */
function surface(o: any) {
  const el = document.createElement("div");
  el.className = "t-shot";
  el.style.cssText = "position:fixed;inset:0;display:flex;justify-content:flex-end;background:var(--u-ground);color:var(--u-text)";
  const host = document.createElement("div");
  el.append(host);
  document.body.append(el);
  const [placement, setPlacement] = createSignal<any>(o.placement);
  const fit = (p = o.placement) => (host.style.cssText = "display:grid;min-width:0;height:100%;" + (p === "panel" ? "width:480px;flex:none" : "flex:1"));
  fit();
  const moves: string[] = [];
  const pdf = o.kind === "pdf";
  const d = { id: "del_z", name: pdf ? "Quarterly report.pdf" : "Hero photo.jpg", media_type: pdf ? "application/pdf" : "image/jpeg", source: { kind: "artifact", attachment: "att_z" }, scope: "owner", revision_count: 1, head_revision: "rev_z", thread: "thr_a", archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_z", deliverable: "del_z", seq: 1, state: "committed", parents: [], actor: AGENT, summary: "First cut", created_at: 0, byte_size: 1000 };
  // o.save: a file that can be edited; each save is kept as the hub would keep it.
  const saved: string[] = [];
  const saveSink = {
    save: async (blob: Blob) => {
      const b = new Uint8Array(await blob.arrayBuffer());
      let s = "";
      for (let i = 0; i < b.length; i++) s += String.fromCharCode(b[i]);
      saved.push(btoa(s));
      return { version: "rev_s" + saved.length };
    },
  };
  const dispose = render(
    // remount: Expanded is another mount, as an ask's and a notice's is (Notes then opens by itself on a wide view).
    () => (
      <For each={[o.remount ? placement() : "one"]}>{() => (
      <DeliverableSurface
        deliverable={d}
        revision={r}
        fileUrl={o.fileUrl}
        placement={placement()}
        theme="dark"
        me={ME}
        notes={[]}
        sendCommand={async () => ({})}
        adapter={(pdf ? pdfAdapter : imageAdapter) as any}
        saveSink={o.save ? saveSink : undefined}
        confirmDiscard={() => true}
        onPlacementChange={(p: string) => {
          moves.push(p);
          setPlacement(p);
          fit(p);
        }}
        onClose={() => {}}
        notesOpen={o.remount ? undefined : false}
        authorName={() => "Agent"}
      />
      )}</For>
    ),
    host,
  );
  return { moves, placement, saved, width: (px: number) => void ((host.style.flex = "none"), (host.style.width = px + "px")), dispose: () => (dispose(), el.remove()) };
}

/** The picture alone, with a host whose Expand is counted: for notes (pins, marking), which the surface draws from the hub. */
function bare(o: any) {
  const el = document.createElement("div");
  el.className = "t-shot";
  el.style.cssText = "position:fixed;top:0;right:0;width:480px;height:600px;display:flex;flex-direction:column;background:var(--u-ground)";
  document.body.append(el);
  const moves: string[] = [];
  const anchors: any[] = [];
  const selects: any[] = [];
  const [notesOpen, setNotesOpen] = createSignal(!!o.notesOpen);
  const [fileUrl, setFileUrl] = createSignal<string>(o.fileUrl);
  const d = { id: "del_b", name: "Hero photo.jpg", media_type: "image/jpeg", source: { kind: "artifact", attachment: "att_b" }, scope: "owner", revision_count: 1, archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_b", deliverable: "del_b", seq: 1, state: "committed", parents: [], actor: AGENT, created_at: 0, byte_size: 1000 };
  const host: any = { toolsMount: () => null, saveSink: null, expand: () => moves.push("fullpage") };
  const A: any = imageAdapter.Component;
  const dispose = render(
    () => (
      <DeliverableHostContext value={host}>
        <A deliverable={d} revision={r} fileUrl={fileUrl()} placement="panel" theme="dark" dimPaper={false} readOnly={false} notes={o.notes ?? []} selectedNoteId={null} activeSelection={null} notesOpen={notesOpen()} onSelectAnchor={(s: any) => anchors.push(s)} onNoteSelect={(id: any) => selects.push(id)} onSaveStateChange={() => {}} />
      </DeliverableHostContext>
    ),
    el,
  );
  return { moves, anchors, selects, setNotesOpen, setFileUrl, dispose: () => (dispose(), el.remove()) };
}

document.body.insertAdjacentHTML("afterbegin", sprite);
(window as any).__t = { surface, bare };
(window as any).__ready = true;
`;

const HELPERS = `
  window.__sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  window.__make = (w, h) => new Promise((res) => {
    const c = document.createElement("canvas");
    c.width = w; c.height = h;
    const g = c.getContext("2d");
    const gr = g.createLinearGradient(0, 0, w, h);
    gr.addColorStop(0, "#0f2a4a"); gr.addColorStop(1, "#d9a441");
    g.fillStyle = gr; g.fillRect(0, 0, w, h);
    g.fillStyle = "#e5484d"; g.beginPath(); g.arc(w / 2, h / 2, Math.min(w, h) / 3, 0, Math.PI * 2); g.fill();
    c.toBlob((b) => res(URL.createObjectURL(b)), "image/jpeg", 0.9);
  });
  window.__box = (sel) => { const r = document.querySelector(sel)?.getBoundingClientRect(); return r ? { x: r.left, y: r.top, w: r.width, h: r.height } : null; };
  window.__mid = (sel) => { const b = __box(sel); return b ? { x: Math.round(b.x + b.w / 2), y: Math.round(b.y + b.h / 2) } : null; };
  /** Where the client point is on the picture, as fractions of its drawn box. */
  window.__on = (x, y) => { const r = document.querySelector("img.dla-img").getBoundingClientRect(); return [(x - r.left) / r.width, (y - r.top) / r.height]; };
  window.__onPage = (x, y) => { const r = document.querySelector(".dla-pdf-page").getBoundingClientRect(); return [(x - r.left) / r.width, (y - r.top) / r.height]; };
  window.__zoom = () => parseInt(document.querySelector(".dla-image .dla-zoom, .pdfe-zoom-val")?.textContent ?? "0", 10);
  window.__page = () => document.querySelector(".dla-pageno input")?.value;
  /** Every wheel and pinch heard at the document, once its listeners ran: was it cancelled? */
  window.__heard = [];
  for (const type of ["wheel", "gesturestart", "gesturechange", "gestureend", "pill:trackpad-pinch"]) document.addEventListener(type, (e) => window.__heard.push({ type, dx: e.deltaX ?? 0, dy: e.deltaY ?? 0, ctrl: !!e.ctrlKey, prevented: e.defaultPrevented }), { passive: true });
  /** A WebKit gesture (Chrome has none, so made as Safari's are: an Event with its scale and point). */
  window.__gesture = (type, scale, x, y) => { const e = new Event(type, { bubbles: true, cancelable: true }); Object.assign(e, { scale, clientX: x, clientY: y }); document.elementFromPoint(x, y).dispatchEvent(e); return e.defaultPrevented; };
  /** The iPad shell's event, as MainViewController.swift's script sends it. */
  window.__trackpad = (phase, scale, x, y) => { const e = new CustomEvent("pill:trackpad-pinch", { bubbles: true, cancelable: true, detail: { phase, scale, clientX: x, clientY: y } }); document.elementFromPoint(x, y).dispatchEvent(e); return e.defaultPrevented; };
  window.__clear = () => { try { window.__m?.dispose?.(); } catch {} window.__m = null; document.querySelectorAll(".t-shot").forEach((e) => e.remove()); window.__heard = []; return true; };
  true;
`;

/** Three pages, the first with a text field (`applicant`), written by hand. */
function formPdf() {
  const text = (words) => `BT /F1 20 Tf 72 740 Td (${words}) Tj ET`;
  const stream = (s) => `<</Length ${s.length}>>stream\n${s}\nendstream`;
  const page = (contents, extra = "") => `<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents ${contents} 0 R${extra}>>`;
  const objs = [
    "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[10 0 R]/DA(/Helv 12 Tf 0 g)/DR<</Font<</Helv 3 0 R>>>>>>>>",
    "<</Type/Pages/Kids[4 0 R 5 0 R 6 0 R]/Count 3>>",
    "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    page(7, "/Annots[10 0 R]"),
    page(8),
    page(9),
    stream(text("Application form")),
    stream(text("Chapter two")),
    stream(text("Appendix")),
    "<</Type/Annot/Subtype/Widget/FT/Tx/T(applicant)/Rect[72 640 360 664]/P 4 0 R/DA(/Helv 12 Tf 0 g)/F 4>>",
  ];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/** Whether a saved PDF holds `words`: in its bytes or a stream of it (a Flate one opened), as Latin-1, UTF-16 or hex. */
function pdfHolds(b64, words) {
  const b = Buffer.from(b64, "base64");
  const raw = b.toString("latin1");
  const texts = [raw];
  for (const m of raw.matchAll(/stream\r?\n/g)) {
    const start = m.index + m[0].length;
    const end = raw.indexOf("endstream", start);
    try {
      if (end > 0) texts.push(inflateSync(b.subarray(start, end)).toString("latin1"));
    } catch {
      // Not a Flate stream: in the raw bytes already.
    }
  }
  const hex = Buffer.from(words, "latin1").toString("hex");
  const wide = [...words].map((c) => `\0${c}`).join("");
  return texts.some((t) => t.includes(words) || t.includes(wide) || t.toLowerCase().includes(hex));
}

const FILES = { "/f/report.pdf": new Uint8Array(reportPdf({ pages: 5, pad: 64, title: "Quarterly report" })), "/f/long.pdf": new Uint8Array(reportPdf({ pages: 120, pad: 1, title: "Annual filing" })), "/f/huge.pdf": new Uint8Array(reportPdf({ pages: 2219, pad: 1, title: "Every filing" })), "/f/form.pdf": formPdf() };

async function harness(opener = openChrome) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlzoom-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlzoom-out-"));
  let server;
  let page;
  const opened = [];
  /** The harness's page in another browser (or another kind of pointer), let go with it. */
  const open = async (as, flags) => {
    const p = await as(`http://127.0.0.1:${server.address().port}/`, flags);
    opened.push(p);
    await p.until("window.__ready === true", 30_000);
    await p.run(HELPERS);
    return p;
  };
  const close = async () => {
    for (const p of opened) await p.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    // With the app's own reset (board9a.css) and face (index.html), so a pin, a tool and a figure are the size they are there.
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html data-mode="ink"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>*,*::before,*::after{box-sizing:border-box}@font-face{font-family:"Instrument Sans";src:url(/fonts/InstrumentSans-latin.woff2) format("woff2");font-weight:400 700;font-stretch:75% 100%;font-display:block}</style></head><body style="margin:0;background:var(--u-ground)"><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      worker: { format: "es" },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      const pdf = FILES[path];
      if (pdf) return void res.writeHead(200, { "content-type": "application/pdf", "content-length": pdf.length }).end(Buffer.from(pdf));
      if (path === "/fonts/InstrumentSans-latin.woff2") return void res.writeHead(200, { "content-type": "font/woff2" }).end(readFileSync(join(APP, "public/fonts/InstrumentSans-latin.woff2")));
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await open(opener);
  } catch (e) {
    await close();
    throw e;
  }
  return { page, open, close };
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const CTRL = 2;

// ------------------------------------------------------------------------------------------------ typing, then a swipe

const wordsOnPage = (words) => `(document.querySelector(".textLayer")?.textContent ?? "").includes(${J(words)})`;
const button = (label) => `[...document.querySelectorAll("button")].find((b) => b.offsetParent !== null && b.getAttribute("aria-label") === ${J(label)})`;
/** The form's PDF, Expanded, being edited. */
async function editing(page) {
  await page.run(`__clear()`);
  await page.run(`(sessionStorage.clear(), window.__m = __t.surface(${J({ kind: "pdf", placement: "fullpage", fileUrl: "/f/form.pdf", save: true })}), true)`);
  await page.until(`${pageDrawn()} && ${wordsOnPage("Application form")} && !!document.querySelector(".pdfe-toggle")`, 30_000);
  await page.run(`(document.querySelector(".pdfe-toggle").click(), true)`);
  await page.until(`!!document.querySelector(".pdfe-bar") && !!document.querySelector(".pdfe-overlay") && !document.querySelector(".pdfe-opening") && !!${button("Text box")}`, 30_000);
}
const tool = (page, label) => page.run(`(${button(label)}.click(), true)`);
const swipeBy = async (page, dxs) => {
  const at = await page.run(`__mid(".dla-pdf-view")`);
  for (const dx of dxs) await page.wheel(at, dx, 0);
};
const FORWARD = [15, 25, 30, 20, 10, 4, 1];
const BACK = FORWARD.map((d) => -d);

/** What is typed on page 1 and never left (no Enter, no Tab, no click elsewhere), then swiped off it, is kept and saved. */
function typingCases(pageOf) {
  test("a form's field typed in, then a swipe to page 2: the words are saved, and there on the way back (Review 1 P1-1)", async () => {
    const page = pageOf();
    await editing(page);
    await tool(page, "Fill form");
    await page.until(`!!document.querySelector('.pdfe-overlay [data-field="applicant"]')`);
    await page.click(await page.run(`__mid('.pdfe-overlay [data-field="applicant"]')`));
    await page.until(`document.activeElement?.dataset.field === "applicant"`);
    await page.type("Ada Lovelace");
    assert.equal(await page.run(`document.activeElement.value`), "Ada Lovelace", "typed, not yet put down");
    await swipeBy(page, FORWARD);
    await page.until(`__page() === "2" && ${wordsOnPage("Chapter two")}`);
    await page.until(`__m.saved.length > 0`);
    assert.ok(pdfHolds(await page.run(`__m.saved.at(-1)`), "Ada Lovelace"), "the saved file holds the field's words");
    await sleep(350);
    await swipeBy(page, BACK);
    await page.until(`__page() === "1" && document.querySelector('.pdfe-overlay [data-field="applicant"]')?.value === "Ada Lovelace"`);
    assert.deepEqual(page.said, []);
  });

  test("a text box typed in, then a swipe to page 2: the words are saved, and there on the way back (Review 1 P1-1)", async () => {
    const page = pageOf();
    await editing(page);
    await tool(page, "Text box");
    await page.click(await page.run(`(() => { const b = __box(".dla-pdf-page"); return { x: Math.round(b.x + b.w * 0.3), y: Math.round(b.y + b.h * 0.3) }; })()`));
    await page.until(`document.activeElement?.classList.contains("pdfe-typing")`);
    await page.type("Approved by Ada");
    await swipeBy(page, FORWARD);
    await page.until(`__page() === "2" && ${wordsOnPage("Chapter two")}`);
    await page.until(`__m.saved.length > 0`);
    assert.ok(pdfHolds(await page.run(`__m.saved.at(-1)`), "Approved by Ada"), "the saved file holds the text box");
    await sleep(350);
    await swipeBy(page, BACK);
    await page.until(`__page() === "1" && document.querySelector(".pdfe-o-text")?.textContent === "Approved by Ada"`);
    assert.deepEqual(page.said, []);
  });

  test("a text box holding a character it can't set stays open, and the page with it: nothing typed is lost (Review 1 P1-1)", async () => {
    const page = pageOf();
    await editing(page);
    await tool(page, "Text box");
    await page.click(await page.run(`(() => { const b = __box(".dla-pdf-page"); return { x: Math.round(b.x + b.w * 0.3), y: Math.round(b.y + b.h * 0.3) }; })()`));
    await page.until(`document.activeElement?.classList.contains("pdfe-typing")`);
    await page.type("Total 漢");
    for (let n = 0; n < 2; n++) {
      await swipeBy(page, FORWARD);
      await sleep(400);
      assert.equal(await page.run(`__page()`), "1", "the page stays");
      assert.equal(await page.run(`document.querySelector(".pdfe-typing")?.value`), "Total 漢", "the box stays open with its words");
      assert.equal(await page.run(`[...document.querySelectorAll(".pdfe-notice")].some((e) => e.textContent.includes("漢"))`), true, "and says why");
    }
    assert.deepEqual(page.said, []);
  });

  test("one swipe that starts slowly and speeds up turns one page (Review 1 P2-2)", async () => {
    const page = pageOf();
    await page.run(`__clear()`);
    await page.run(`(window.__m = __t.surface(${J({ kind: "pdf", placement: "fullpage", fileUrl: "/f/report.pdf" })}), true)`);
    await page.until(`${pageDrawn()} && document.querySelectorAll(".textLayer span").length > 0`, 30_000);
    const at = await page.run(`__mid(".dla-pdf-view")`);
    for (let i = 0; i < 26; i++) {
      await page.wheel(at, 5 + (17 * i) / 25, 0);
      await sleep(12);
    }
    await page.until(`__page() === "2"`);
    await sleep(400);
    assert.equal(await page.run(`__page()`), "2");
  });
}

describe("in WebKit: what is typed on a PDF's page outlives a swipe off it", { skip: process.env.PILL_WEBKIT !== "1" && "PILL_WEBKIT is not 1 (npx playwright-core install --with-deps webkit)" }, () => {
  let h;
  before(async () => {
    h = await harness(openWebKit);
    console.log(`webkit ${h.page.version}`);
  });
  after(async () => {
    await h?.close();
  });
  typingCases(() => h.page);
});

describe("in Chrome: a click opens the picture big; a pinch zooms pictures and PDFs; a swipe turns a PDF's page", { skip: !process.env.CHROME && "CHROME is not set" }, () => {
  let h;
  let page;
  before(async () => {
    h = await harness();
    page = h.page;
    await page.run(`(async () => { window.__jpg = await __make(1344, 756); return true; })()`);
  });
  after(async () => {
    await h?.close();
  });

  const picture = async (o) => {
    await page.run(`__clear()`);
    await page.run(`(window.__m = __t.${o.bare ? "bare" : "surface"}({ ...${J(o)}, fileUrl: window.__jpg }), true)`);
    await page.until(`(() => { const i = document.querySelector("img.dla-img"); return !!i && i.naturalWidth > 0 && !document.querySelector(".dla-img-wait"); })()`);
    await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
  };
  const pdf = async (placement) => {
    await page.run(`__clear()`);
    await page.run(`(window.__m = __t.surface(${J({ kind: "pdf", placement, fileUrl: "/f/report.pdf" })}), true)`);
    await page.until(`${pageDrawn()} && document.querySelectorAll(".textLayer span").length > 0`, 30_000);
  };

  /** The page at rest: its zoom and its box the same for 300ms (every wheel's frame and draw landed). */
  const settled = async () => {
    const look = () => page.run(`JSON.stringify([__zoom(), __box(".dla-pdf-page"), document.querySelector(".dla-pdf-view").scrollTop])`);
    let was = await look();
    for (let same = 0, n = 0; same < 3 && n < 100; n++) {
      await sleep(100);
      const now = await look();
      same = now === was ? same + 1 : 0;
      was = now;
    }
  };
  /** A PDF zooms to 400% at most. */
  const most = (z) => Math.min(400, Math.round(z));

  test("panel: the canvas says it opens (zoom-in pointer), a click opens it Expanded through the surface; Expanded has no such click", async () => {
    await picture({ placement: "panel" });
    assert.equal(await page.run(`document.querySelector(".dla-viewport").hasAttribute("data-expandable")`), true);
    assert.equal(await page.run(`getComputedStyle(document.querySelector(".dla-viewport")).cursor`), "zoom-in");
    await page.click(await page.run(`__mid(".dla-viewport")`));
    await page.until(`__m.placement() === "fullpage"`);
    assert.deepEqual(await page.run(`__m.moves`), ["fullpage"]);
    // Expanded: the same picture, no Expand of its own; a click there is nothing.
    await page.until(`!!document.querySelector("img.dla-img") && !document.querySelector(".dla-viewport").hasAttribute("data-expandable")`);
    assert.equal(await page.run(`getComputedStyle(document.querySelector(".dla-viewport")).cursor`), "grab");
    await page.click(await page.run(`__mid(".dla-viewport")`));
    await sleep(200);
    assert.deepEqual(await page.run(`__m.moves`), ["fullpage"]);
    assert.deepEqual(page.said, []);
  });

  test("panel: a drag that pans never opens it; zoomed in, a clean click still does; the tools never do", async () => {
    await picture({ placement: "panel" });
    await page.click(await page.run(`(() => { const b = [...document.querySelectorAll("button.dla-tool")].find((x) => x.getAttribute("aria-label") === "Zoom in"); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`));
    await sleep(100);
    assert.deepEqual(await page.run(`__m.moves`), [], "a tool is no click on the canvas");
    const v = await page.run(`__mid(".dla-viewport")`);
    await page.drag([v, { x: v.x - 20, y: v.y - 10 }, { x: v.x - 60, y: v.y - 30 }]);
    await sleep(150);
    assert.deepEqual(await page.run(`__m.moves`), [], "a pan is no click");
    assert.equal(await page.run(`getComputedStyle(document.querySelector(".dla-viewport")).cursor`), "grab", "zoomed in: the hand, not zoom-in");
    // Under the slop: still a click.
    await page.drag([v, { x: v.x + 3, y: v.y + 2 }]);
    await page.until(`__m.placement() === "fullpage"`);
    // Opened whole and centred: the panel's zoom and pan are left behind.
    await page.until(`document.querySelector(".dla-viewport").hasAttribute("data-fitted")`);
    await page.until(`(() => { const v = __box(".dla-viewport"), i = __box("img.dla-img"); return Math.abs(v.x + v.w / 2 - i.x - i.w / 2) < 2 && Math.abs(v.y + v.h / 2 - i.y - i.h / 2) < 2 && i.w > 600; })()`);
  });

  test("a double-click on the panel's picture opens it once and marks nothing where Notes is ready; a later click marks", async () => {
    await picture({ placement: "panel", remount: true });
    const v = await page.run(`__mid(".dla-viewport")`);
    await page.click(v);
    await page.until(`document.querySelector(".dla-viewport").hasAttribute("data-annotating")`);
    const on = `(() => { const b = __box("img.dla-img"); return { x: Math.round(b.x + b.w * 0.4), y: Math.round(b.y + b.h * 0.4) }; })()`;
    // The second press, as soon as Expanded stands (well inside a double-click's time).
    await page.run(`(() => { const p = ${on}; const el = document.querySelector(".dla-viewport"); for (const type of ["pointerdown", "pointerup"]) el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, pointerType: "mouse", isPrimary: true, button: 0, buttons: type === "pointerdown" ? 1 : 0, clientX: p.x, clientY: p.y })); return true; })()`);
    await sleep(100);
    assert.equal(await page.run(`document.querySelectorAll(".dla-sel").length`), 0, "no note begun by the double-click");
    assert.deepEqual(await page.run(`__m.moves`), ["fullpage"], "opened once");
    await sleep(600);
    await page.click(await page.run(on));
    await page.until(`document.querySelectorAll(".dla-sel").length === 1`);
  });

  test("a pin, and Notes marking, never open it; a finger's tap does", async () => {
    const note = { id: "dnt_1", deliverable: "del_b", revision: "rev_b", selector: { kind: "geometry", x: 0.5, y: 0.5, w: 0, h: 0 }, body: "Here", author: { kind: "member", member: "mem_1" }, batch_state: "sent", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, number: 1 };
    await picture({ bare: true, notes: [note] });
    const pin = await page.run(`__mid(".dla-pin-n")`);
    assert.ok(pin, "the pin is drawn");
    await page.click(pin);
    await sleep(100);
    assert.deepEqual(await page.run(`__m.selects`), ["dnt_1"], "a pin opens its note");
    assert.deepEqual(await page.run(`__m.moves`), [], "never the file");
    await page.run(`(__m.setNotesOpen(true), true)`);
    await page.until(`document.querySelector(".dla-viewport").hasAttribute("data-annotating") && !document.querySelector(".dla-viewport").hasAttribute("data-expandable")`);
    await page.click(await page.run(`(() => { const b = __box("img.dla-img"); return { x: Math.round(b.x + b.w * 0.25), y: Math.round(b.y + b.h * 0.3) }; })()`));
    await sleep(100);
    assert.deepEqual(await page.run(`__m.moves`), [], "marking is a point, never Expand");
    assert.equal(await page.run(`__m.anchors.length`), 1, "the point was marked");
    await page.run(`(__m.setNotesOpen(false), true)`);
    await page.until(`document.querySelector(".dla-viewport").hasAttribute("data-expandable")`);
    // A finger's tap (the iPad's, the phone's): the click it makes opens it.
    await page.size(834, 1194, true);
    // Clear of the pin at the picture's middle, whose tap is its note's.
    await page.tap(await page.run(`(() => { const b = __box("img.dla-img"); return { x: Math.round(b.x + b.w * 0.2), y: Math.round(b.y + b.h * 0.25) }; })()`));
    await page.until(`__m.moves.length === 1`);
    await page.size(1440, 900, false);
  });

  test("a press on a pin that slides off it and lets go on the picture opens nothing; the next click on the picture does (delta review M1)", async () => {
    const note = { id: "dnt_1", deliverable: "del_b", revision: "rev_b", selector: { kind: "geometry", x: 0.5, y: 0.5, w: 0, h: 0 }, body: "Here", author: { kind: "member", member: "mem_1" }, batch_state: "sent", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, number: 1 };
    await picture({ bare: true, notes: [note] });
    const pin = await page.run(`__mid(".dla-pin-n")`);
    // The first press on this picture, so none before it is there to be measured from.
    await page.drag([pin, { x: pin.x + 40, y: pin.y + 30 }, { x: pin.x + 120, y: pin.y + 60 }]);
    await sleep(150);
    assert.deepEqual(await page.run(`__m.moves`), [], "never the file");
    await page.click({ x: pin.x + 120, y: pin.y + 60 });
    await page.until(`__m.moves.length === 1`);
  });

  test("under a finger's pointer, a press just beside a pin (its 44px reach) opens its note and never the file, by a finger or a mouse", async () => {
    const note = { id: "dnt_1", deliverable: "del_b", revision: "rev_b", selector: { kind: "geometry", x: 0.5, y: 0.5, w: 0, h: 0 }, body: "Here", author: { kind: "member", member: "mem_1" }, batch_state: "sent", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, number: 1 };
    const finger = await h.open(openChrome, COARSE_FLAGS);
    await finger.size(834, 1194, true);
    assert.equal(await finger.run(`matchMedia("(pointer: coarse)").matches`), true, "a finger's page");
    await finger.run(`(async () => { window.__m = __t.bare({ notes: ${J([note])}, fileUrl: await __make(1344, 756) }); return true; })()`);
    await finger.until(`!!document.querySelector(".dla-pin-n") && !document.querySelector(".dla-img-wait") && document.querySelector(".dla-viewport").hasAttribute("data-expandable")`);
    const REACH = `(() => { const r = document.querySelector(".dla-pin-n").getBoundingClientRect(); for (let d = 1; d < 24; d++) { const x = Math.round(r.right + d), y = Math.round(r.top + r.height / 2); if (document.elementFromPoint(x, y)?.classList.contains("dla-pin")) return { x, y }; } return null; })()`;
    for (const how of ["click", "tap"]) {
      const reach = await finger.run(REACH);
      assert.ok(reach, "the pin has a reach past its number");
      await finger.run(`(__m.selects.length = 0, true)`);
      await finger[how](reach);
      await finger.until(`__m.selects.length > 0`);
      await sleep(150);
      assert.ok((await finger.run(`__m.selects`)).every((id) => id === "dnt_1"), `${how}: its note`);
      assert.deepEqual(await finger.run(`__m.moves`), [], `${how}: and only the note`);
    }
    // Clear of the reach, the same page's tap does open the file.
    await finger.tap(await finger.run(`(() => { const b = __box("img.dla-img"); return { x: Math.round(b.x + b.w * 0.2), y: Math.round(b.y + b.h * 0.25) }; })()`));
    await finger.until(`__m.moves.length === 1`);
  });

  test("a picture zoomed in at one side and out at the other stays in its view, and is fitted again at the fit (Review 1 P2-4)", async () => {
    await picture({ placement: "panel" });
    const SHOWN = `(() => { const v = __box(".dla-viewport"), i = __box("img.dla-img"); const w = Math.min(v.x + v.w, i.x + i.w) - Math.max(v.x, i.x), h = Math.min(v.y + v.h, i.y + i.h) - Math.max(v.y, i.y); return { across: w / Math.min(v.w - 12, i.w), down: h / Math.min(v.h - 12, i.h), off: [i.x + i.w / 2 - v.x - v.w / 2, i.y + i.h / 2 - v.y - v.h / 2] }; })()`;
    const whole = async (when) => {
      const s = await page.run(SHOWN);
      assert.ok(s.across > 0.99 && s.down > 0.99, `${when}: as much of it as can show does: ${J(s)}`);
      return s;
    };
    const FITTED = `document.querySelector(".dla-viewport").hasAttribute("data-fitted")`;
    const b = await page.run(`__box("img.dla-img")`);
    const y = Math.round(b.y + b.h / 2);
    const left = { x: Math.round(b.x + b.w * 0.1), y };
    const right = { x: Math.round(b.x + b.w * 0.9), y };
    for (let round = 0; round < 2; round++) {
      for (let i = 0; i < 8; i++) await page.wheel(left, 0, -25, CTRL);
      await page.until(`!${FITTED} && __zoom() > 150`);
      await whole("zoomed in");
      for (let i = 0; i < 5; i++) await page.wheel(right, 0, 25, CTRL);
      await sleep(100);
      await whole("part of the way out");
      for (let i = 0; i < 6; i++) await page.wheel(right, 0, 25, CTRL);
      await page.until(FITTED);
      const s = await whole("back at the fit");
      assert.ok(Math.abs(s.off[0]) < 1.5 && Math.abs(s.off[1]) < 1.5, `centred: ${J(s)}`);
    }
    // Dragged as far as a hand can: its edge stops the fit's margin inside the view's, never past it.
    for (let i = 0; i < 6; i++) await page.wheel(left, 0, -25, CTRL);
    await page.until(`!${FITTED}`);
    const v = await page.run(`__mid(".dla-viewport")`);
    await page.drag([v, { x: v.x - 400, y: v.y - 300 }, { x: v.x - 900, y: v.y - 440 }]);
    await sleep(100);
    await whole("dragged away");
  });

  test("a pin on the picture's edge shows its whole number, zoomed in and dragged there, at every edge (Review 2 N5)", async () => {
    const note = (n, x, y) => ({ id: `dnt_${n}`, deliverable: "del_b", revision: "rev_b", selector: { kind: "geometry", x, y, w: 0, h: 0 }, body: "Here", author: { kind: "member", member: "mem_1" }, batch_state: "sent", status: "open", remap_state: "exact", created_at: n, updated_at: n, number: n });
    await picture({ bare: true, notes: [note(1, 0, 0), note(2, 1, 0), note(3, 0, 1), note(4, 1, 1)] });
    // Fitted, a drag along the way that limits it goes nowhere, and it stays fitted.
    const v = await page.run(`__mid(".dla-viewport")`);
    await page.drag([v, { x: v.x + 30, y: v.y }, { x: v.x + 90, y: v.y }]);
    assert.equal(await page.run(`document.querySelector(".dla-viewport").hasAttribute("data-fitted")`), true, "fitted still");
    for (let i = 0; i < 6; i++) await page.wheel(v, 0, -25, CTRL);
    await page.until(`__zoom() > 100`);
    const CUT = (n) => `(() => { const v = __box(".dla-viewport"), p = [...document.querySelectorAll(".dla-pin-n")].find((e) => e.textContent === "${n}").getBoundingClientRect(); return { left: p.left - v.x, top: p.top - v.y, right: v.x + v.w - p.right, bottom: v.y + v.h - p.bottom }; })()`;
    for (const [n, dx, dy] of [[1, 1, 1], [2, -1, 1], [3, 1, -1], [4, -1, -1]]) {
      // Far enough from any corner to any other, in strokes that begin clear of the pins.
      for (let i = 0; i < 9; i++) await page.drag([v, { x: v.x + dx * 60, y: v.y + dy * 60 }, { x: v.x + dx * 230, y: v.y + dy * 230 }]);
      await sleep(60);
      const cut = await page.run(CUT(n));
      assert.ok(Object.values(cut).every((d) => d >= 0.5), `note ${n} is whole: ${J(cut)}`);
      const near = [dx > 0 ? cut.left : cut.right, dy > 0 ? cut.top : cut.bottom];
      assert.ok(near.every((d) => d < 4), `and it is at the edge: ${J(cut)}`);
    }
    assert.deepEqual(await page.run(`__m.moves`), [], "dragged, never opened");
  });

  test("under a finger the tool rows are one line on every phone, at rest and zoomed: nothing wraps, nothing under 44px (a pin's 326px to 406px)", async () => {
    const finger = await h.open(openChrome, COARSE_FLAGS);
    await finger.size(834, 1194, true);
    assert.equal(await finger.run(`document.fonts.load('600 14px "Instrument Sans"').then((f) => f.length)`), 1, "the app's face: its figures' own widths");
    const ROW = `(() => {
      const t = document.querySelector(".dla-tools"), r = t.getBoundingClientRect();
      const seen = [...t.querySelectorAll("button, input")].filter((e) => e.offsetWidth);
      const label = (e) => e.getAttribute("aria-label") ?? "Page";
      return { h: Math.round(r.height), over: t.scrollWidth - t.clientWidth, names: seen.map(label), size: !!t.querySelector(".dla-tools-end")?.offsetWidth, small: seen.filter((e) => { const b = e.getBoundingClientRect(); return b.width < 43.9 || b.height < 43.9; }).map(label) };
    })()`;
    const twoFrames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;
    const zoomIn = async () => {
      await finger.run(`(${button("Zoom in")}.click(), true)`);
      await finger.until(`!!document.querySelector(".dla-viewport:not([data-fitted])") || [...document.querySelectorAll('[aria-label="Fit width"]')].some((b) => b.getAttribute("aria-pressed") === "false")`);
      await sleep(120);
    };
    // Every phone's pin (its width less 34px: 368 is a 402px iPhone's, 406 a 440px one's), and the widths a rule turns at.
    const WIDTHS = [326, 341, 356, 360, 367, 368, 375, 378, 383, 384, 390, 396, 400, 406, 409, 410];
    // A phone's photo, whose size takes more room than most.
    for (const w of WIDTHS) {
      await finger.run(`__clear()`);
      await finger.run(`(async () => { window.__m = __t.surface({ kind: "image", placement: "panel", fileUrl: (window.__big ??= await __make(4032, 3024)) }); __m.width(${w}); return true; })()`);
      await finger.until(`!!document.querySelector("img.dla-img")?.naturalWidth && !document.querySelector(".dla-img-wait")`);
      for (const state of ["at rest", "zoomed"]) {
        if (state === "zoomed") await zoomIn();
        await finger.run(twoFrames);
        const row = await finger.run(ROW);
        assert.deepEqual([row.h, row.over, row.small], [56, 0, []], `picture, ${w}px, ${state}: ${J(row)}`);
        assert.deepEqual(row.names, ["Zoom out", "Zoom in", "Fit", "Actual size", "Checkerboard"], `${w}px, ${state}: every tool`);
        assert.equal(row.size, w > 367, `${w}px: its size where there is room`);
      }
    }
    for (const file of ["/f/report.pdf", "/f/long.pdf", "/f/huge.pdf"]) {
      for (const w of WIDTHS) {
        await finger.run(`__clear()`);
        await finger.run(`(window.__m = __t.surface({ kind: "pdf", placement: "panel", fileUrl: ${J(file)} }), __m.width(${w}), true)`);
        await finger.until(`${pageDrawn()} && document.querySelectorAll(".textLayer span").length > 0`, 30_000);
        const STEPS = ["Previous page", "Page", "Next page", "Zoom out", "Zoom in"];
        await finger.run(twoFrames);
        // Four figures of pages on the narrowest phone (360px) are two lines, zoomed or not: the page never moves there either.
        const h = file === "/f/huge.pdf" && w < 332 ? 104 : 56;
        const rest = await finger.run(ROW);
        assert.deepEqual([rest.h, rest.over, rest.small], [h, 0, []], `${file}, ${w}px, at rest: ${J(rest)}`);
        assert.deepEqual(rest.names, w > 409 ? [...STEPS, "Fit width", "Find"] : [...STEPS, "Find"], `${file}, ${w}px, fitted: Fit width has nothing to do`);
        await zoomIn();
        const zoomed = await finger.run(ROW);
        assert.deepEqual([zoomed.h, zoomed.over, zoomed.small], [h, 0, []], `${file}, ${w}px, zoomed: ${J(zoomed)}`);
        assert.deepEqual(zoomed.names, w > 383 ? [...STEPS, "Fit width", "Find"] : [...STEPS, "Fit width"], `${file}, ${w}px, zoomed`);
      }
    }
    // In a pin, zoomed: back at Fit width, Find is back; asked for, it keeps its place through a zoom, to be put away by.
    await finger.run(`(__m.width(356), true)`);
    await finger.run(twoFrames);
    await finger.run(`(${button("Fit width")}.click(), true)`);
    await finger.until(`!!${button("Find")} && !${button("Fit width")}`);
    await finger.run(`(${button("Find")}.click(), true)`);
    await finger.until(`!!document.querySelector(".dla-search input")`);
    await zoomIn();
    assert.equal(await finger.run(`!!${button("Find")} && !${button("Fit width")}`), true, "Find stays while it is open");
    await finger.run(`(${button("Find")}.click(), true)`);
    await finger.until(`!document.querySelector(".dla-search input") && !!${button("Fit width")} && !${button("Find")}`);
    // Put away by its glyph or by Escape, the keys are never lost: with the page where Fit width took the glyph's place
    // (up to 383px), with the glyph where it is drawn.
    const KEYS = `(() => { const e = document.activeElement; return e?.classList.contains("dla-pdf-view") ? "page" : e?.getAttribute("aria-label") ?? e?.tagName; })()`;
    for (const [w, by, to] of [[356, "glyph", "page"], [356, "Escape", "page"], [383, "Escape", "page"], [396, "Escape", "Find"]]) {
      await finger.run(`(__m.width(${w}), true)`);
      await finger.run(twoFrames);
      // Back at the fit, where Find is drawn at every width; opened there, then zoomed.
      await finger.run(`(${button("Fit width")}?.click(), true)`);
      await finger.until(`!!${button("Find")} && !${button("Fit width")}`);
      await finger.run(`(${button("Find")}.click(), true)`);
      await finger.until(`document.activeElement === document.querySelector(".dla-search input")`);
      await zoomIn();
      if (by === "glyph") await finger.run(`(${button("Find")}.focus(), ${button("Find")}.click(), true)`);
      else await finger.run(`(document.querySelector(".dla-search input").focus(), document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })), true)`);
      await finger.until(`!document.querySelector(".dla-search input")`);
      await finger.run(twoFrames);
      assert.equal(await finger.run(KEYS), to, `${w}px, put away by ${by}`);
    }
    assert.deepEqual(finger.said, []);
  });

  test("a smaller revision that comes in while the picture is zoomed and panned is in view at once (Review 2 N3)", async () => {
    await picture({ bare: true });
    const at = await page.run(`(() => { const b = __box("img.dla-img"); return { x: Math.round(b.x + 4), y: Math.round(b.y + 4) }; })()`);
    for (let i = 0; i < 10; i++) await page.wheel(at, 0, -25, CTRL);
    await page.until(`__zoom() > 300`);
    const z = await page.run(`__zoom()`);
    await page.run(`(async () => { __m.setFileUrl(await __make(160, 90)); return true; })()`);
    await page.until(`document.querySelector("img.dla-img")?.naturalWidth === 160 && !document.querySelector(".dla-img-wait")`);
    await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    const s = await page.run(`(() => { const v = __box(".dla-viewport"), i = __box("img.dla-img"); return { left: i.x - v.x, top: i.y - v.y, right: v.x + v.w - i.x - i.w, bottom: v.y + v.h - i.y - i.h, w: i.w, vw: v.w }; })()`);
    assert.equal(await page.run(`__zoom()`), z, "its zoom is the person's still");
    assert.ok(Math.max(s.left, s.right) <= Math.max(12, s.vw - s.w - 12) + 0.5 && s.top >= 11.5 && s.bottom >= 11.5, `in view with no gesture: ${J(s)}`);
  });

  test("a zoomed picture held by a drag shows a closed hand; a fitted one that opens keeps zoom-in", async () => {
    await picture({ placement: "panel" });
    const v = await page.run(`__mid(".dla-viewport")`);
    const CURSOR = `getComputedStyle(document.querySelector(".dla-viewport")).cursor`;
    await page.press(v);
    assert.equal(await page.run(CURSOR), "zoom-in");
    await page.moveTo({ x: v.x + 40, y: v.y });
    await page.release({ x: v.x + 40, y: v.y });
    for (let i = 0; i < 4; i++) await page.wheel(v, 0, -25, CTRL);
    await page.until(`!document.querySelector(".dla-viewport").hasAttribute("data-fitted")`);
    assert.equal(await page.run(CURSOR), "grab");
    await page.press(v);
    await page.moveTo({ x: v.x + 20, y: v.y });
    assert.equal(await page.run(CURSOR), "grabbing");
    await page.release({ x: v.x + 20, y: v.y });
    assert.equal(await page.run(CURSOR), "grab");
    assert.deepEqual(await page.run(`__m.moves`), []);
  });

  test("a pinch begun mid-stroke drops the stroke; one with no pinch is kept (Review 1 P2-3)", async () => {
    const at = (fx, fy) => `(() => { const b = __box(".dla-pdf-page"); return { x: Math.round(b.x + b.w * ${fx}), y: Math.round(b.y + b.h * ${fy}) }; })()`;
    await editing(page);
    await tool(page, "Draw");
    await page.until(`!!${button("Pen")}`);
    await tool(page, "Pen");
    const z0 = await page.run(`__zoom()`);
    const p = await page.run(at(0.3, 0.3));
    await page.press(p);
    for (let i = 1; i <= 5; i++) await page.moveTo({ x: p.x + i * 15, y: p.y + (i % 2) * 12 });
    await page.until(`!!document.querySelector(".pdfe-live .pdfe-ink")`);
    await page.run(`(__gesture("gesturestart", 1, ${p.x}, ${p.y}), true)`);
    await page.until(`!document.querySelector(".pdfe-live .pdfe-ink")`);
    await page.run(`(__gesture("gesturechange", 1.4, ${p.x}, ${p.y}), true)`);
    await page.moveTo({ x: p.x + 120, y: p.y + 40 });
    await page.run(`(__gesture("gestureend", 1.4, ${p.x}, ${p.y}), true)`);
    await page.release({ x: p.x + 120, y: p.y + 40 });
    await page.until(`__zoom() > ${z0}`);
    await settled();
    await sleep(900);
    assert.equal(await page.run(`document.querySelectorAll(".pdfe-o-ink").length`), 0, "no stroke");
    assert.equal(await page.run(`${button("Undo")}.disabled`), true, "nothing staged");
    assert.equal(await page.run(`__m.saved.length`), 0, "nothing saved");
    const q = await page.run(`__mid(".dla-pdf-view")`);
    await page.drag([q, { x: q.x + 20, y: q.y + 10 }, { x: q.x + 50, y: q.y }, { x: q.x + 80, y: q.y + 15 }]);
    await page.until(`document.querySelectorAll(".pdfe-o-ink").length === 1`);
  });

  test("two fingers that only scroll leave a PDF at Fit width: narrowed, it still fits (Review 1 P2-3)", async () => {
    await pdf("fullpage");
    const FITS = `${button("Fit width")}.getAttribute("aria-pressed") === "true"`;
    assert.equal(await page.run(FITS), true);
    const at = await page.run(`__mid(".dla-pdf-view")`);
    for (const [start, change, end] of [["gesturestart", "gesturechange", "gestureend"], ["start", "change", "end"]]) {
      const fire = start === "start" ? "__trackpad" : "__gesture";
      await page.run(`(${fire}(${J(start)}, 1, ${at.x}, ${at.y}), ${fire}(${J(change)}, 1, ${at.x}, ${at.y}), ${fire}(${J(change)}, 1.01, ${at.x}, ${at.y}), ${fire}(${J(end)}, 1.01, ${at.x}, ${at.y}), true)`);
      await sleep(100);
      assert.equal(await page.run(FITS), true, `${change}: still Fit width`);
    }
    await page.run(`(__m.width(700), true)`);
    await page.until(`(() => { const v = document.querySelector(".dla-pdf-view"), p = __box(".dla-pdf-page"); return v.clientWidth <= 700 && p.w <= v.clientWidth && p.w > v.clientWidth - 80; })()`);
  });

  test("a swipe from down the page: the old page never jumps to its top; the new one is read from its top (Review 1 Minor 4)", async () => {
    await pdf("panel");
    for (let i = 0; i < 3; i++) await page.run(`(${button("Zoom in")}.click(), true)`).then(() => sleep(150));
    await settled();
    const down = await page.run(`(() => { const v = document.querySelector(".dla-pdf-view"); v.scrollTop = 120; v.scrollLeft = v.scrollWidth; return v.scrollTop; })()`);
    assert.ok(down > 60, `the page scrolls: ${down}`);
    await sleep(300);
    const first = await page.run(`document.querySelector(".textLayer").textContent`);
    // Every wheel's own handler run whole, before the next page can be drawn: the old page is where it was.
    const after = await page.run(`(() => { const v = document.querySelector(".dla-pdf-view"); v.dispatchEvent(new WheelEvent("wheel", { deltaX: 80, bubbles: true, cancelable: true })); return v.scrollTop; })()`);
    assert.equal(after, down);
    await page.until(`__page() === "2" && document.querySelector(".textLayer").textContent.length > 0 && document.querySelector(".textLayer").textContent !== ${J(first)} && document.querySelector(".dla-pdf-view").scrollTop === 0`);
  });

  typingCases(() => page);

  for (const placement of ["panel", "fullpage"]) {
    test(`picture, ${placement}: Ctrl+wheel (Chrome's pinch) zooms on the pointer and is cancelled; never opens it`, async () => {
      await picture({ placement });
      const b = await page.run(`__box("img.dla-img")`);
      const at = { x: Math.round(b.x + b.w * 0.3), y: Math.round(b.y + b.h * 0.35) };
      const z0 = await page.run(`__zoom()`);
      const f0 = await page.run(`__on(${at.x}, ${at.y})`);
      for (let i = 0; i < 12; i++) await page.wheel(at, 0, -8, CTRL);
      await page.until(`__zoom() > ${z0} * 2`);
      const f1 = await page.run(`__on(${at.x}, ${at.y})`);
      assert.ok(Math.abs(f1[0] - f0[0]) < 0.01 && Math.abs(f1[1] - f0[1]) < 0.01, `the point stays under the pointer: ${J(f0)} → ${J(f1)}`);
      const heard = await page.run(`__heard.filter((e) => e.type === "wheel")`);
      assert.equal(heard.length, 12);
      assert.ok(heard.every((e) => e.prevented && e.ctrl), "every pinch's wheel cancelled: the app never zooms");
      assert.deepEqual(await page.run(`__m.moves`), []);
    });

    test(`picture, ${placement}: Safari's gestures and the iPad's pill:trackpad-pinch zoom on the point; Safari's Ctrl+wheel inside a gesture is not a second zoom`, async () => {
      await picture({ placement });
      const b = await page.run(`__box("img.dla-img")`);
      const at = { x: Math.round(b.x + b.w * 0.7), y: Math.round(b.y + b.h * 0.6) };
      const z0 = await page.run(`__zoom()`);
      const f0 = await page.run(`__on(${at.x}, ${at.y})`);
      assert.equal(await page.run(`__gesture("gesturestart", 1, ${at.x}, ${at.y})`), true);
      assert.equal(await page.run(`__gesture("gesturechange", 2, ${at.x}, ${at.y})`), true);
      await page.until(`Math.abs(__zoom() - ${z0} * 2) <= 1`);
      // Safari's own Ctrl+wheel for the same pinch: cancelled, zooms nothing.
      await page.wheel(at, 0, -20, CTRL);
      await sleep(80);
      assert.ok(Math.abs((await page.run(`__zoom()`)) - z0 * 2) <= 1, "one pinch, one zoom");
      assert.equal(await page.run(`__heard.filter((e) => e.type === "wheel").at(-1).prevented`), true);
      assert.equal(await page.run(`__gesture("gestureend", 2, ${at.x}, ${at.y})`), true);
      const f1 = await page.run(`__on(${at.x}, ${at.y})`);
      assert.ok(Math.abs(f1[0] - f0[0]) < 0.01 && Math.abs(f1[1] - f0[1]) < 0.01, `gesture held on the point: ${J(f0)} → ${J(f1)}`);
      // The iPad app's trackpad: from the zoom now, by its scale, on its point.
      const z1 = await page.run(`__zoom()`);
      assert.equal(await page.run(`__trackpad("start", 1, ${at.x}, ${at.y})`), true, "taken: the shell holds the web view's zoom off");
      assert.equal(await page.run(`__trackpad("change", 0.75, ${at.x}, ${at.y})`), true);
      await page.until(`Math.abs(__zoom() - ${z1} * 0.75) <= 1`);
      assert.equal(await page.run(`__trackpad("end", 0.75, ${at.x}, ${at.y})`), true);
      const f2 = await page.run(`__on(${at.x}, ${at.y})`);
      assert.ok(Math.abs(f2[0] - f0[0]) < 0.01 && Math.abs(f2[1] - f0[1]) < 0.01, `trackpad held on the point: ${J(f2)}`);
      assert.equal(await page.run(`document.querySelector(".dla-viewport").hasAttribute("data-pinch-zoom")`), true);
      assert.deepEqual(await page.run(`__m.moves`), [], "a pinch never opens it");
      assert.deepEqual(page.said, []);
    });

    test(`PDF, ${placement}: Ctrl+wheel, Safari's gestures and pill:trackpad-pinch zoom on the pointer, every one cancelled`, async () => {
      await pdf(placement);
      const at = await page.run(`(() => { const r = document.querySelector(".dla-pdf-page").getBoundingClientRect(); return { x: Math.round(r.left + r.width * 0.4), y: Math.round(r.top + Math.min(r.height, innerHeight - r.top) * 0.3) }; })()`);
      const z0 = await page.run(`__zoom()`);
      for (let i = 0; i < 10; i++) await page.wheel(at, 0, -10, CTRL);
      await page.until(`__zoom() > ${z0}`);
      assert.ok((await page.run(`__heard.filter((e) => e.type === "wheel")`)).every((e) => e.prevented));
      await settled();
      const z1 = await page.run(`__zoom()`);
      const f1 = await page.run(`__onPage(${at.x}, ${at.y})`);
      assert.equal(await page.run(`__gesture("gesturestart", 1, ${at.x}, ${at.y})`), true);
      assert.equal(await page.run(`__gesture("gesturechange", 1.5, ${at.x}, ${at.y})`), true);
      await page.wheel(at, 0, -40, CTRL);
      assert.equal(await page.run(`__gesture("gestureend", 1.5, ${at.x}, ${at.y})`), true);
      await page.until(`Math.abs(__zoom() - ${most(z1 * 1.5)}) <= 2`);
      await settled();
      const f2 = await page.run(`__onPage(${at.x}, ${at.y})`);
      assert.ok(Math.abs(f2[1] - f1[1]) < 0.03, `gesture held on the point down the page: ${J(f1)} → ${J(f2)} ${J(await page.run(`(() => { const v = document.querySelector(".dla-pdf-view"), r = document.querySelector(".dla-pdf-page").getBoundingClientRect(); return { top: v.scrollTop, sh: v.scrollHeight, ch: v.clientHeight, pageTop: r.top, pageH: r.height, zoom: __zoom() }; })()`))} at ${J(at)}`);
      const z2 = await page.run(`__zoom()`);
      assert.equal(await page.run(`__trackpad("start", 1, ${at.x}, ${at.y})`), true);
      assert.equal(await page.run(`__trackpad("change", 0.5, ${at.x}, ${at.y})`), true);
      assert.equal(await page.run(`__trackpad("end", 0.5, ${at.x}, ${at.y})`), true);
      await page.until(`Math.abs(__zoom() - ${Math.round(z2 * 0.5)}) <= 2`);
      assert.deepEqual(page.said, []);
    });

    test(`PDF, ${placement}: a sideways flick with its momentum turns one page; each wheel cancelled, at the first and last page too`, async () => {
      await pdf(placement);
      await page.run(`(document.querySelector(".dla-pdf-view").scrollLeft = 0, true)`);
      const at = await page.run(`__mid(".dla-pdf-view")`);
      assert.equal(await page.run(`__page()`), "1");
      // At the first page, a swipe back: nothing turns, nothing goes Back.
      for (const dx of [-10, -20, -30, -20, -10]) await page.wheel(at, dx, 0);
      await sleep(350);
      assert.equal(await page.run(`__page()`), "1");
      const back = await page.run(`__heard.filter((e) => e.type === "wheel" && e.dx < 0)`);
      assert.equal(back.length, 5);
      assert.ok(back.every((e) => e.prevented), "never the browser's Back");
      // A flick forward and its momentum: one page.
      for (const dx of [6, 14, 22, 26, 20, 15, 11, 8, 6, 4, 3, 2, 1, 1]) await page.wheel(at, dx, 0);
      await page.until(`__page() === "2"`);
      await sleep(350);
      assert.equal(await page.run(`__page()`), "2", "one flick, one page");
      // Another flick after a pause: the next page; then straight back: the one before.
      for (const dx of [10, 25, 30, 10]) await page.wheel(at, dx, 0);
      await page.until(`__page() === "3"`);
      await sleep(350);
      for (const dx of [-10, -25, -30, -10]) await page.wheel(at, dx, 0);
      await page.until(`__page() === "2"`);
      await sleep(350);
      // To the last page and past it: cancelled there too.
      for (let n = 0; n < 4; n++) {
        for (const dx of [20, 30, 30]) await page.wheel(at, dx, 0);
        await sleep(330);
      }
      assert.equal(await page.run(`__page()`), "5");
      await page.run(`(__heard = [], true)`);
      for (const dx of [20, 30, 30, 20]) await page.wheel(at, dx, 0);
      await sleep(200);
      assert.equal(await page.run(`__page()`), "5");
      assert.ok((await page.run(`__heard.filter((e) => e.type === "wheel")`)).every((e) => e.prevented), "never the browser's Forward");
      // A scroll down the page is still a scroll.
      await sleep(300);
      await page.run(`(__heard = [], true)`);
      await page.wheel(at, 0, 120);
      await sleep(100);
      assert.equal(await page.run(`__heard.at(-1).prevented`), false);
      assert.deepEqual(page.said, []);
    });

    test(`PDF, ${placement}: zoomed past the view's width, a sideways swipe scrolls across the page and never turns it`, async () => {
      await pdf(placement);
      await page.run(`(document.querySelector(".dla-pdf-view").focus(), true)`);
      for (let i = 0; i < 3; i++) await page.click(await page.run(`(() => { const b = [...document.querySelectorAll("button")].find((x) => x.offsetParent && x.getAttribute("aria-label") === "Zoom in"); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`));
      await page.until(`(() => { const v = document.querySelector(".dla-pdf-view"); return v.scrollWidth > v.clientWidth + 40; })()`);
      await page.run(`(document.querySelector(".dla-pdf-view").scrollLeft = 0, __heard = [], true)`);
      await sleep(300);
      const at = await page.run(`__mid(".dla-pdf-view")`);
      for (const dx of [10, 20, 30, 30, 20, 10]) await page.wheel(at, dx, 0);
      await page.until(`document.querySelector(".dla-pdf-view").scrollLeft > 20`);
      await sleep(300);
      assert.equal(await page.run(`__page()`), "1", "a pan across the zoomed page");
      assert.ok((await page.run(`__heard.filter((e) => e.type === "wheel")`)).every((e) => !e.prevented), "the view's own scroll");
      // A wobble the wrong way at the left edge first: the pan after it is still a pan (Review 1 P2-1).
      await page.run(`(document.querySelector(".dla-pdf-view").scrollLeft = 0, true)`);
      await sleep(300);
      for (const dx of [-1, 10, 25, 30, 20]) await page.wheel(at, dx, 0);
      await page.until(`document.querySelector(".dla-pdf-view").scrollLeft > 20`);
      await sleep(300);
      assert.equal(await page.run(`__page()`), "1", "the wobble turned nothing");
      // At the right edge a swipe on turns the page; straight back, the view has room that way again: a pan, no turn back.
      const edge = await page.run(`(() => { const v = document.querySelector(".dla-pdf-view"); v.scrollLeft = v.scrollWidth; return v.scrollLeft; })()`);
      await sleep(300);
      for (const dx of [20, 30, 30]) await page.wheel(at, dx, 0);
      for (const dx of [-12, -30, -40, -20]) await page.wheel(at, dx, 0);
      await page.until(`__page() === "2" && document.querySelector(".dla-pdf-view").scrollLeft < ${edge} - 20`);
      await sleep(300);
      assert.equal(await page.run(`__page()`), "2", "panned back, not turned back");
      assert.deepEqual(page.said, []);
    });
  }
});
