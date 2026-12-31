// The long thread's list (thread/virtual.ts), on a pane laid out as a browser lays it out: only the turns the list
// draws are on the page, each its real height (60 to 900, never the 180 guessed before it is measured), between two
// spacers of the heights the list holds. Scrolled up, the turn read never moves on screen as turns are drawn in place
// of a spacer, measured, redrawn taller above it, or rewrapped by another width; and the scroll is written only when
// something above it moved: a turn growing below the top of the screen (a reply streaming) or a look that finds
// nothing to do never touches it.

import { afterEach, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import postcss from "postcss";
import { load, loadMany } from "./ts.mjs";

const J = JSON.stringify;
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const [{ useVirtual, BETWEEN, FIXED_LEADS }, { setMetrics, metricsDrawn }, { DEVICE_DEFAULTS }] = await loadMany(["thread/virtual", "appearance/metrics", "appearance/device"], {
  "solid-js": `import { createEffect, createMemo, createSignal, flush, onCleanup } from ${J(SOLID)};`,
});
globalThis.CSS ??= { escape: (s) => s };
globalThis.requestAnimationFrame ??= (f) => setTimeout(f, 0);
globalThis.cancelAnimationFrame ??= (h) => clearTimeout(h);

const tick = () => new Promise((r) => setTimeout(r, 0));
/** The grid's gap between two children of the thread (board 9a). */
const GAP = 12;
async function settle(n = 12) {
  for (let i = 0; i < n; i++) {
    solid.flush();
    await tick();
  }
}

/** Turns of mixed heights, as a long thread has them: short messages and replies up to 900 tall. */
function mixed(n) {
  const hs = [60, 900, 60, 420, 60, 700, 120, 900, 60, 260];
  return Array.from({ length: n }, (_, i) => ({ k: `t${i}`, h: hs[i % hs.length] }));
}

/** Whether turn `t` has class `c`. */
const is = (t, c) => !!t?.cls?.split(" ").includes(c);
/** The margin either side of a turn that is no message or reply, by its class, at any density. */
const EDGE = { hseam: 2, fsh: 4, tdiv: 8 };
const edge = (t) => EDGE[Object.keys(EDGE).find((c) => is(t, c))] ?? 0;

/**
 * A thread's scroller as the browser lays it out around the list: the spacer above (`above - BETWEEN`, then the gap),
 * the turns drawn, the spacer below. A turn's real height is `h` at a width of 800 and taller as the pane narrows.
 * Every write to the scroll is counted.
 */
function paneFor(turns, { height = 800, width = 800 } = {}) {
  let top = 0;
  const el = { clientHeight: height, clientWidth: width, turns, writes: 0, list: null };
  // Taken off the page (no width), it keeps its last layout here: only the list's reaction to it is under test.
  let laidWidth = width;
  // A turn `exact` keeps the fraction of a pixel it comes to (a box on a screen of 2 or 3 device pixels to one).
  const real = (t) => {
    const h = t.h * (800 / (el.clientWidth ? (laidWidth = el.clientWidth) : laidWidth));
    return t.exact ? h : Math.round(h);
  };
  // As the thread's grid lays it out, from its padding at the top (`el.padTop`): a 12 gap between children, and a reply's
  // or a message's 8 margin unless it is the first child (a quiet row, `sys`, has none). Above the first turn, with it
  // drawn, what `el.head` says is there (Show earlier, an ask); in its place once it is not, the spacer the list says.
  // `el.apart`: between two turns at another density than the one that is the default. A member's message (`me`, on a
  // finger's screen), a handoff line (`hseam`) and a divider (`tdiv`) set the reply or message after them with no margin,
  // at the default density alone (appearance.css's margin outranks theirs at another); a message with versions (`vers`) at any.
  // `cls`: a turn's class, where it says one: a quiet row (`act`) right after another is pulled up the whole gap, no gap
  // left between them; a handoff line, a divider and where the member had read to (`fsh`) have a margin either side
  // (`EDGE`), and a handoff line right after another is pulled up 10 instead.
  // Each turn knows the element before it, as in the page: the spacer (read: `el.spacerReads`), or the turn before.
  el.padTop = 0;
  el.spacerReads = 0;
  // `then`, the page as last laid out: laid out as WebKit's first pass over a `container-type: size` pane has it (see
  // `el.webkit`), every element drawn or resized since then not sized yet (0 tall).
  const laid = (then = null) => {
    const s = el.list.span();
    let above = 0;
    const nodes = [];
    let y = el.padTop;
    let first = true;
    let prev = null;
    if (s.start === 0) el.spacerSet = null;
    if (s.start > 0) {
      // Drawn as the list says (a list that says nothing of it: the turns above, less what one turn adds); or as its height
      // was set on the page itself (inside an effect, the list's own not drawn yet), until the list says another.
      const said = el.oldSpacer ? Math.max(0, s.above - BETWEEN) : (s.spacer ?? Math.max(0, s.above - BETWEEN));
      if (el.spacerSet && el.spacerSet.was !== said) el.spacerSet = null;
      const h = el.spacerSet ? el.spacerSet.px : said;
      prev = { offsetTop: y, dataset: {}, style: {} };
      Object.defineProperty(prev, "offsetHeight", { get: () => (el.spacerReads++, h) });
      Object.defineProperty(prev.style, "height", {
        get: () => `${h}px`,
        set: (v) => (el.spacerSet = { px: parseFloat(v) || 0, was: said }),
      });
      above = h;
      y += then && then.above !== h ? 0 : h;
      first = false;
    } else if (el.head > 0) {
      prev = { offsetTop: y, offsetHeight: el.head };
      y += el.head;
      first = false;
    }
    for (let i = s.start; i < s.end; i++) {
      const t = el.turns[i];
      const body = then && (i < then.start || i >= then.end) ? 0 : real(t) - BETWEEN;
      const before = i > s.start ? el.turns[i - 1] : undefined;
      const closer = before?.vers || (el.apart === undefined && (before?.me || is(before, "hseam") || is(before, "tdiv")));
      const margin = is(t, "act") && is(before, "act") ? -GAP : is(t, "hseam") && is(before, "hseam") ? -10 : edge(t) || (t.sys || closer ? 0 : (el.apart ?? BETWEEN) - GAP);
      if (!first) y += GAP + edge(before) + margin;
      first = false;
      const n = { tagName: "ARTICLE", className: t.cls, classList: { contains: (c) => (c === "me" ? !!t.me : is(t, c)) }, dataset: { k: t.k }, offsetTop: y, offsetHeight: body, sys: t.sys, children: t.children ?? [], previousElementSibling: prev };
      nodes.push(n);
      prev = n;
      y += body;
    }
    const below = s.below > 0 ? Math.max(0, s.below - BETWEEN) + BETWEEN : 0;
    return { nodes, height: y + BETWEEN + (then && then.below !== below ? 0 : below), start: s.start, end: s.end, above, below };
  };
  // WebKit (`el.webkit`, iPhone, iPad, Safari) lays a `container-type: size` pane out in two passes: between them the
  // turns let go of are gone and those drawn or resized in their place not sized yet, and the scroll clamped to that
  // shorter page is not put back once the page is full height again. Taken here at the first read of the page's layout
  // after it changed (`el.clamps` counts them); never otherwise (a Chromium pane only clamps to where the page ends).
  let last = null;
  el.clamps = 0;
  const pass = () => {
    if (!el.list) return;
    const now = laid();
    if (el.webkit && last && (now.start !== last.start || now.end !== last.end || now.above !== last.above || now.below !== last.below)) {
      const mid = Math.max(0, laid(last).height - el.clientHeight);
      if (top > mid + 0.5) {
        top = mid;
        el.clamps++;
      }
    }
    last = now;
  };
  Object.defineProperty(el, "scrollHeight", { get: () => (pass(), laid().height), configurable: true });
  const clamp = (v) => Math.max(0, Math.min(v, el.scrollHeight - el.clientHeight));
  Object.defineProperty(el, "scrollTop", {
    // As a browser does: what was taken away below clamps the scroll to the new end.
    get: () => (pass(), (top = clamp(top))),
    set: (v) => {
      pass();
      el.writes++;
      const was = top;
      top = clamp(v);
      el.log.push({ from: was, want: v, to: top, max: laid().height - el.clientHeight, span: el.list?.span(), bias: el.list?.bias?.(), by: (new Error().stack ?? "").split("\n").slice(2, 7).map((l) => l.trim().slice(0, 70)).join(" < ") });
    },
  });
  el.log = [];
  /** The reader scrolls (not a write by the list). */
  el.scrollBy = (d) => (top = clamp(top + d));
  // `blank`: no turn drawn on the page for the moment (the page not brought up to date with the list yet).
  el.querySelectorAll = () => (el.blank ? [] : laid().nodes);
  // `:scope > [data-k]`: the first turn drawn (the spacer before it is its `previousElementSibling`).
  el.querySelector = (sel) => (el.blank ? null : sel === ":scope > [data-k]" ? (laid().nodes[0] ?? null) : (laid().nodes.find((n) => n.dataset.k === /data-k="([^"]*)"/.exec(sel)?.[1]) ?? null));
  /** Where turn `k` is on screen, if drawn. */
  el.at = (k) => {
    const n = el.querySelector(`[data-k="${k}"]`);
    return n ? n.offsetTop - top : undefined;
  };
  /** The turn at the middle of the screen. */
  el.middle = () => laid().nodes.find((n) => n.offsetTop - top <= el.clientHeight / 2 && n.offsetTop + n.offsetHeight + BETWEEN - top > el.clientHeight / 2)?.dataset.k;
  /** The first turn not wholly above the screen. */
  el.read = () => laid().nodes.find((n) => n.offsetTop + n.offsetHeight > top)?.dataset.k;
  return el;
}

/** A list on the pane, held at its end until `end.set(false)`. */
// Lists a test left running (it failed before disposing of its own): disposed after it, so a list that never comes to
// rest cannot keep the run from ending.
const live = new Set();
afterEach(() => {
  for (const d of [...live]) d();
  setMetrics(DEVICE_DEFAULTS);
  metricsDrawn();
});

async function listOn(el, { atEnd: openAtEnd = true, ...opts } = {}) {
  const [items, setItems] = solid.createSignal(el.turns.map((t) => ({ k: t.k })), { ownedWrite: true });
  let atEnd = openAtEnd;
  let follow = true;
  let v;
  const root = solid.createRoot((d) => {
    // The scroll never rests on its own here (no wait for it to be still): a test says so with `rested()`, or a wait.
    v = useVirtual({ items, key: (t) => t.k, scroller: () => el, atEnd: () => atEnd, follow: () => atEnd && follow, idleMs: Infinity, ...opts });
    return d;
  });
  const dispose = () => {
    if (live.delete(dispose)) root();
  };
  live.add(dispose);
  el.list = v;
  await settle();
  return {
    v,
    dispose,
    end: { set: (b) => (atEnd = b) },
    /** The reader's hand on it (held at the end, but not following). */
    hand: { set: (b) => (follow = !b) },
    setTurns: async (turns) => {
      el.turns = turns;
      setItems(turns.map((t) => ({ k: t.k })));
      await settle();
    },
    /** The turns as a piece streamed in sets them: brought up to date at once, the next frame not yet come. */
    put: (turns) => {
      el.turns = turns;
      setItems(turns.map((t) => ({ k: t.k })));
      solid.flush();
    },
  };
}

/** Opened at its end, measured, then let go of (the reader takes it from here). */
async function openedAtEnd(el, opts) {
  const l = await listOn(el, opts);
  for (let i = 0; i < 6; i++) {
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle();
  }
  l.end.set(false);
  l.v.scrolled();
  await settle();
  return l;
}

test("scrolled up and down through turns never measured, the turn read moves only by the scroll, and the range only one way", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  assert.ok(l.v.span().start > 100, `only the end drawn: ${J(l.v.span())}`);
  const STEP = 400;
  let starts = [l.v.span().start];
  let moves = 0;
  for (let i = 0; i < 1000 && el.scrollTop > 0; i++) {
    const k = el.middle();
    const was = el.at(k);
    const before = el.scrollTop;
    el.scrollBy(-STEP);
    const by = before - el.scrollTop;
    l.v.scrolled();
    await settle();
    assert.notEqual(el.at(k), undefined, `the turn read is still drawn: ${k}`);
    assert.ok(Math.abs(el.at(k) - (was + by)) <= 1, `up, step ${i}: ${k} moved ${el.at(k) - was}, the scroll ${by} (span ${J(l.v.span())})`);
    starts.push(l.v.span().start);
    moves++;
  }
  assert.ok(moves > 50, `scrolled a long way: ${moves}`);
  for (let i = 1; i < starts.length; i++) assert.ok(starts[i] <= starts[i - 1], `the range never moves back down while scrolling up: ${starts.slice(Math.max(0, i - 3), i + 2)}`);
  assert.equal(l.v.span().start, 0, `at the top, the first turn is drawn: ${J({ span: l.v.span(), top: el.scrollTop, h: el.scrollHeight, n: el.querySelectorAll().length })}`);

  starts = [l.v.span().start];
  for (let i = 0; i < 1000 && el.scrollTop < el.scrollHeight - el.clientHeight - 1; i++) {
    const k = el.middle();
    const was = el.at(k);
    const before = el.scrollTop;
    el.scrollBy(STEP);
    const by = el.scrollTop - before;
    l.v.scrolled();
    await settle();
    assert.ok(Math.abs(el.at(k) - (was - by)) <= 1, `down, step ${i}: ${k} moved ${el.at(k) - was}, the scroll ${by}`);
    starts.push(l.v.span().start);
  }
  for (let i = 1; i < starts.length; i++) assert.ok(starts[i] >= starts[i - 1], `the range never moves back up while scrolling down: ${starts.slice(Math.max(0, i - 3), i + 2)}`);

  // At rest: looks asked for again change nothing and write nothing.
  const writes = el.writes;
  const at = el.scrollTop;
  for (let i = 0; i < 5; i++) {
    l.v.scrolled();
    l.v.measure();
    await settle();
  }
  assert.equal(el.writes, writes, "no write at rest");
  assert.equal(el.scrollTop, at);
  l.dispose();
});

test("a turn above the screen redrawn taller keeps the turn read in place; one below the top of the screen growing writes nothing", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  // Somewhere in the middle, rested.
  for (let i = 0; i < 40; i++) {
    el.scrollBy(-200);
    l.v.scrolled();
    await settle();
  }
  const k = el.read();
  const was = el.at(k);
  // A turn drawn wholly above the screen grows by 300 (its code highlighted): told by the thread's resize watch.
  const above = el.querySelectorAll().filter((n) => n.offsetTop + n.offsetHeight < el.scrollTop - 50).at(-1);
  assert.ok(above, "a turn is drawn above the screen");
  const turn = el.turns.find((t) => t.k === above.dataset.k);
  const writes = el.writes;
  const bias0 = l.v.bias();
  turn.h += 300;
  assert.ok(Math.abs(el.at(k) - was - 300) <= 1, "the browser alone moves the turn read down by it");
  l.v.resized();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `put back before the frame is drawn: ${el.at(k) - was}`);
  assert.equal(el.writes, writes, "taken up by the spacer above: the scroll is not written");
  assert.ok(Math.abs(l.v.bias() - bias0 + 300) <= 1, `the spacer drawn 300 shorter: ${bias0} → ${l.v.bias()}`);
  await settle();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `and still there once measured: ${el.at(k) - was}`);
  assert.equal(el.writes, writes, "measuring it moves nothing more");
  // At rest, what the spacer took up is given back: one write, and nothing on screen moves.
  l.v.rested();
  await settle();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `given back, the turn read holds: ${el.at(k) - was}`);
  assert.equal(el.writes, writes + 1, "given back with one write");
  assert.equal(l.v.bias(), 0);

  // The turn read itself and one below it grow at their ends (a reply streaming below the top of the screen).
  const writes2 = el.writes;
  const below = el.querySelectorAll().find((n) => n.offsetTop > el.scrollTop + el.clientHeight / 2);
  for (const key of [k, below.dataset.k]) {
    el.turns.find((t) => t.k === key).h += 500;
    l.v.resized();
    await settle();
  }
  assert.ok(Math.abs(el.at(k) - was) <= 1, `nothing on screen moved: ${el.at(k) - was}`);
  assert.equal(el.writes, writes2, "no write for a turn growing below the top of the screen");

  // A new turn at the end, and the last one growing as it streams, far below: nothing written either.
  const more = [...el.turns, { k: "t-new", h: 200 }];
  await l.setTurns(more);
  for (let i = 0; i < 10; i++) {
    more.at(-1).h += 40;
    await l.setTurns([...more]);
  }
  assert.equal(el.writes, writes2, "streaming far below writes nothing");
  assert.ok(Math.abs(el.at(k) - was) <= 1);
  l.dispose();
});

test("another width: every height is measured again, and the turn read holds still", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  // Up to the top, every turn measured on the way, then back down to the middle.
  for (let i = 0; i < 1000 && el.scrollTop > 0; i++) {
    el.scrollBy(-800);
    l.v.scrolled();
    await settle(4);
  }
  for (let i = 0; i < 40; i++) {
    el.scrollBy(800);
    l.v.scrolled();
    await settle(4);
  }
  await settle();
  const k = el.read();
  const was = el.at(k);
  const above = l.v.span().above;
  // Narrower: every turn wraps taller.
  el.clientWidth = 600;
  l.v.resized();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `held before the frame is drawn: ${el.at(k) - was}`);
  await settle();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `and once measured again: ${el.at(k) - was} ${J({ k, was, span: l.v.span(), top: el.scrollTop, h: el.scrollHeight, drawn: el.querySelectorAll().map((n) => [n.dataset.k, n.offsetTop]) })}`);
  assert.notEqual(l.v.span().above, above, "the turns above are guessed again, not held at their old heights");
  // Back to the first width.
  el.clientWidth = 800;
  l.v.resized();
  await settle();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `and back: ${el.at(k) - was}`);
  // A pane taken off the page (no width) forgets nothing.
  const span = J(l.v.span());
  el.clientWidth = 0;
  l.v.scrolled();
  await settle();
  el.clientWidth = 800;
  l.v.scrolled();
  await settle();
  assert.equal(J(l.v.span()), span, "no width is no other width");
  l.dispose();
});

test("near the end, another width that takes much off the spacer above clamps the scroll, and the turn read is still put back", async () => {
  const el = paneFor(mixed(240));
  // Turns guessed 180 tall, most of them taller once measured.
  const l = await openedAtEnd(el, { estimate: 180 });
  // Up to the top, every turn measured (most taller than guessed), then back down near the end.
  for (let i = 0; i < 1000 && el.scrollTop > 0; i++) {
    el.scrollBy(-800);
    l.v.scrolled();
    await settle(4);
  }
  for (let i = 0; i < 1000 && el.scrollHeight - el.clientHeight - el.scrollTop > 1500; i++) {
    el.scrollBy(400);
    l.v.scrolled();
    await settle(4);
  }
  await settle();
  const k = el.read();
  const was = el.at(k);
  const above = l.v.span().above;
  // Wider: every turn shorter, and those above guessed again: the spacer above loses far more than is left below.
  el.clientWidth = 1000;
  l.v.resized();
  await settle();
  assert.ok(above - l.v.span().above > 2000, `the spacer above took much less room: ${above} → ${l.v.span().above}`);
  assert.ok(el.at(k) !== undefined && Math.abs(el.at(k) - was) <= 1, `the turn read held: ${el.at(k)} vs ${was} (${J(l.v.span())})`);
  l.dispose();
});

test("held at the end with the reader's hand on it: not followed, and the turn read stays put as a turn above grows", async () => {
  const el = paneFor(mixed(60));
  const l = await listOn(el);
  for (let i = 0; i < 4; i++) {
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle();
  }
  // Still held at the end; a finger rests on it. The reply grows below, and a turn above the screen is drawn taller.
  l.hand.set(true);
  l.v.scrolled();
  await settle();
  const k = el.read();
  const was = el.at(k);
  const top = el.scrollTop;
  const above = el.querySelectorAll().filter((n) => n.offsetTop + n.offsetHeight < el.scrollTop - 20).at(-1);
  assert.ok(above, "a turn drawn above the screen");
  el.turns.find((t) => t.k === above.dataset.k).h += 250;
  el.turns.at(-1).h += 400;
  l.v.resized();
  await settle();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `the turn read held: ${el.at(k) - was}`);
  // Taken up by the spacer above (the scroll left where it was), or, with the first turn drawn, by the scroll: never to the end.
  assert.ok(Math.abs(el.scrollTop - top) <= 1 || Math.abs(el.scrollTop - (top + 250)) <= 1, `moved only by what grew above, never to the end: ${el.scrollTop} vs ${top} (+250)`);
  assert.ok(el.scrollHeight - el.clientHeight - el.scrollTop > 300, "not followed to the end");
  // Let go of: followed to the end again.
  l.hand.set(false);
  l.v.scrolled();
  await settle();
  assert.ok(el.scrollHeight - el.clientHeight - el.scrollTop <= 1, "followed to the end once the hand is off");
  l.dispose();
});

test("a wheel tick within the turns drawn reads them once: the screen held as the look began is held, and still holds as a turn above grows", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  for (let i = 0; i < 20; i++) {
    el.scrollBy(-200);
    l.v.scrolled();
    await settle();
  }
  const read = el.querySelectorAll;
  let reads = 0;
  el.querySelectorAll = () => (reads++, read());
  // Ticks that keep the same range (most of them: a tick that brings another turn near draws it, and is read again).
  let same = 0;
  for (let i = 0; i < 24; i++) {
    const span = l.v.span();
    const k = el.read();
    const was = el.at(k);
    reads = 0;
    // A wheel tick of 40px.
    el.scrollBy(-40);
    l.v.scrolled();
    await settle();
    assert.ok(Math.abs(el.at(k) - (was + 40)) <= 1, `tick ${i}: ${k} moved only by the scroll: ${el.at(k) - was}`);
    if (l.v.span() !== span) continue;
    same++;
    assert.equal(reads, 1, `tick ${i}: the turns drawn read once in the look, not again once it found the range unchanged`);
  }
  assert.ok(same >= 8, `most ticks kept the range: ${same} of 24`);
  el.querySelectorAll = read;
  // The screen held by the last tick's look is where the reader is: a turn above growing moves nothing on screen.
  const k = el.read();
  const was = el.at(k);
  const above = el.querySelectorAll().filter((n) => n.offsetTop + n.offsetHeight < el.scrollTop - 50).at(-1);
  assert.ok(above, "a turn is drawn above the screen");
  el.turns.find((t) => t.k === above.dataset.k).h += 300;
  l.v.resized();
  await settle();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `the turn read held still: ${el.at(k) - was}`);
  l.dispose();
});

test("looks that find nothing moved never write the scroll", async () => {
  const el = paneFor(mixed(60));
  const l = await openedAtEnd(el);
  for (let i = 0; i < 6; i++) {
    el.scrollBy(-300);
    l.v.scrolled();
    await settle();
  }
  const writes = el.writes;
  for (let i = 0; i < 20; i++) {
    l.v.scrolled();
    l.v.measure();
    l.v.resized();
  }
  await settle();
  assert.equal(el.writes, writes, "asked for twenty times: one look, nothing written");
  l.dispose();
});

// --- Inside the turn across the top: the element held, as a browser lays it out ----------------------------------------

/**
 * A pane whose turns have parts (paragraphs, rows), each an element of its own with a box on screen, kept from one look
 * to the next until its turn is drawn again (`redraw`): then its parts are new elements and the old ones are gone. A
 * part marked `moving` turns on itself (a running row's orbiting dot): its box shifts each time it is read, with no
 * turn moving. The whole thread is drawn (short enough for the list to draw it all).
 */
function deepPane(turns, { height = 600 } = {}) {
  let top = 0;
  const el = { clientHeight: height, clientWidth: 800, turns, writes: 0, list: null };
  const tall = (t) => t.parts.reduce((a, p) => a + p.h, 0) + BETWEEN;
  const made = new Map();
  const layout = () => {
    const out = [];
    let y = 0;
    for (const t of el.turns) {
      out.push({ t, y });
      y += tall(t);
    }
    return { out, height: y };
  };
  const nodeOf = (t) => {
    let n = made.get(t.k);
    if (n && n.gen === t.gen) return n;
    if (n) for (const c of n.children) c.isConnected = false;
    n = { dataset: { k: t.k }, gen: t.gen, isConnected: true, children: [] };
    n.children = t.parts.map((p, i) => {
      let reads = 0;
      const c = {
        isConnected: true,
        moving: !!p.moving,
        sticky: !!p.sticky,
        children: [],
        getBoundingClientRect: () => {
          const at = layout().out.find((x) => x.t.k === t.k)?.y ?? 0;
          let y = at + t.parts.slice(0, i).reduce((a, q) => a + q.h, 0) - top;
          // Turning on itself: a little higher or lower each time it is read.
          if (c.moving) y += (reads++ % 2 ? 3 : -3);
          // Stuck to the top of the screen while its turn is across it (a diff's header): it stays as the thread scrolls.
          if (c.sticky) y = Math.min(Math.max(y, 0), at + tall(t) - BETWEEN - top - t.parts[i].h);
          return { top: y, bottom: y + t.parts[i].h, height: t.parts[i].h };
        },
      };
      return c;
    });
    Object.defineProperty(n, "offsetTop", { get: () => layout().out.find((x) => x.t.k === t.k).y });
    Object.defineProperty(n, "offsetHeight", { get: () => tall(t) - BETWEEN });
    n.getBoundingClientRect = () => ({ top: n.offsetTop - top, bottom: n.offsetTop + n.offsetHeight - top, height: n.offsetHeight });
    made.set(t.k, n);
    return n;
  };
  Object.defineProperty(el, "scrollHeight", { get: () => layout().height });
  const clamp = (v) => Math.max(0, Math.min(v, el.scrollHeight - el.clientHeight));
  Object.defineProperty(el, "scrollTop", {
    get: () => (top = clamp(top)),
    set: (v) => {
      el.writes++;
      top = clamp(v);
    },
  });
  el.scrollBy = (d) => (top = clamp(top + d));
  /** The reader scrolls to `y`. */
  el.scrollToY = (y) => (top = clamp(y));
  el.getBoundingClientRect = () => ({ top: 0, bottom: el.clientHeight, height: el.clientHeight });
  el.contains = (n) => !!n && n.isConnected !== false;
  el.querySelectorAll = () => el.turns.map(nodeOf);
  el.querySelector = (sel) => el.querySelectorAll().find((n) => n.dataset.k === /data-k="([^"]*)"/.exec(sel)?.[1]) ?? null;
  el.at = (k) => {
    const n = el.querySelector(`[data-k="${k}"]`);
    return n ? n.offsetTop - top : undefined;
  };
  /** Turn `t` drawn again with `parts`: new elements at once, the old ones gone from the page. */
  el.redraw = (t, parts) => {
    t.gen++;
    t.parts = parts;
    nodeOf(t);
  };
  /** Where turn `k` starts, in the thread. */
  el.start = (k) => layout().out.find((x) => x.t.k === k).y;
  return el;
}

/** The computed style a browser would give: a moving part is animated and transformed. Put back after each test. */
function withStyles(run) {
  const had = globalThis.getComputedStyle;
  globalThis.getComputedStyle = (c) => ({ transform: c.moving ? "rotate(90deg)" : "none", animationName: c.moving ? "orbit" : "none", position: c.sticky ? "sticky" : "static" });
  return run().finally(() => {
    if (had) globalThis.getComputedStyle = had;
    else delete globalThis.getComputedStyle;
  });
}

const part = (h, moving = false, sticky = false) => ({ h, moving, sticky });

test("a running row's orbiting dot across the top of the screen is never what holds it: a reply streaming below writes nothing", () =>
  withStyles(async () => {
    // A turn that opens with a running row (its orbiting dot, then its label), then the reply streaming after it.
    const turns = [
      { k: "m1", gen: 0, parts: [part(60)] },
      { k: "t2", gen: 0, parts: [part(32, true), part(32), part(400)] },
      { k: "t3", gen: 0, parts: [part(300)] },
    ];
    const el = deepPane(turns);
    const l = await listOn(el);
    l.end.set(false);
    // The top of the screen across the running row's dot.
    el.scrollToY(el.start("t2") + 10);
    l.v.scrolled();
    await settle();
    assert.ok(el.at("t2") < 0 && el.at("t2") > -32, `the top of the screen is across the running row: ${el.at("t2")}`);
    const writes = el.writes;
    const was = el.at("t2");
    for (let i = 0; i < 12; i++) {
      turns[2].parts[0].h += 24;
      l.v.resized();
      await settle(3);
    }
    assert.equal(el.writes, writes, "nothing written while the reply streams below");
    assert.equal(el.at("t2"), was, "and nothing on screen moved");
    l.dispose();
  }));

test("the turn across the top drawn again (its elements new) and taller above the screen's top: the next turn holds the screen", () =>
  withStyles(async () => {
    const turns = [
      { k: "t1", gen: 0, parts: [part(200), part(200), part(200)] },
      { k: "m2", gen: 0, parts: [part(80)] },
      { k: "t3", gen: 0, parts: [part(600)] },
    ];
    const el = deepPane(turns);
    const l = await listOn(el);
    l.end.set(false);
    // The top of the screen inside t1's last part, m2 on screen below it.
    el.scrollToY(450);
    l.v.scrolled();
    await settle();
    assert.ok(el.at("t1") < 0 && el.at("m2") > 0, `the top of the screen is inside t1, m2 below it: ${el.at("t1")}, ${el.at("m2")}`);
    const was = el.at("m2");
    // t1 drawn again (its words made markdown): new elements, and taller above the screen's top.
    el.redraw(turns[0], [part(320), part(260), part(200)]);
    l.v.resized();
    await settle();
    assert.ok(Math.abs(el.at("m2") - was) <= 1, `the turn after it held the screen: ${el.at("m2")} vs ${was}`);
    l.dispose();
  }));

test("a turn just drawn across the top of the screen, above one already there, may grow: the one below holds the screen", () =>
  withStyles(async () => {
    const turns = [
      { k: "m5", gen: 0, parts: [part(80)] },
      { k: "t6", gen: 0, parts: [part(400)] },
    ];
    const el = deepPane(turns, { height: 400 });
    const l = await listOn(el);
    l.end.set(false);
    el.scrollToY(20);
    l.v.scrolled();
    await settle();
    // An older turn read in above, the screen kept on m5, then the reader scrolls up so the new turn's end is across
    // the top of the screen, m5 on screen below it.
    turns.unshift({ k: "t4", gen: 0, parts: [part(150), part(150)] });
    await l.setTurns([...turns]);
    el.scrollToY(el.start("m5") - 40);
    l.v.scrolled();
    await settle();
    assert.ok(el.at("t4") < 0 && el.at("m5") > 0, `the new turn across the top, m5 below it: ${el.at("t4")}, ${el.at("m5")}`);
    const was = el.at("m5");
    // The new turn grows at its end (its files read in), below the screen's top: m5 stays where it is.
    turns[0].parts[1].h += 300;
    l.v.resized();
    await settle();
    assert.ok(Math.abs(el.at("m5") - was) <= 1, `the turn below held the screen: ${el.at("m5")} vs ${was}`);
    l.dispose();
  }));

test("disposed: a look asked for is never run", async () => {
  const el = paneFor(mixed(20));
  const l = await listOn(el);
  let looked = 0;
  const q = el.querySelectorAll;
  el.querySelectorAll = (...a) => (looked++, q(...a));
  l.v.scrolled();
  l.dispose();
  await settle();
  assert.equal(looked, 0);
});

// --- The first turn and what is above it: Show earlier, an ask, quiet rows ----------------------------------------------

/**
 * A long thread whose first turn is a long reply under Show earlier (and an ask, when `head` says so), then quiet rows
 * (no margin of their own, as the hub's word is drawn): the range's start crossing 0 and 1 is where the list used to go
 * back and forth for ever, the screen written every frame.
 */
function boundaryPane(head) {
  const turns = mixed(240);
  turns[0] = { k: "t0", h: 811 };
  turns[1] = { k: "y1", h: 60, sys: true };
  turns[2] = { k: "y2", h: 60, sys: true };
  turns[3] = { k: "t3", h: 420 };
  turns[4] = { k: "y4", h: 60, sys: true };
  const el = paneFor(turns);
  el.head = head;
  return el;
}

/** The reader scrolls by `step` once; the turn read moves by the scroll alone, and at rest nothing more is written. */
async function stepBy(el, l, step, i) {
  const k = el.middle();
  const was = el.at(k);
  const before = el.scrollTop;
  el.scrollBy(step);
  const by = before - el.scrollTop;
  l.v.scrolled();
  await settle();
  assert.notEqual(el.at(k), undefined, `step ${i}: the turn read is still drawn: ${k}`);
  assert.ok(Math.abs(el.at(k) - (was + by)) <= 1, `step ${i}: ${k} moved ${el.at(k) - was}, the scroll ${by} (span ${J(l.v.span())}, top ${el.scrollTop})`);
  const writes = el.writes;
  for (let j = 0; j < 3; j++) l.v.scrolled();
  await settle(16);
  assert.equal(el.writes, writes, `step ${i}: at rest, nothing is written (span ${J(l.v.span())}, top ${el.scrollTop})`);
  return l.v.span().start;
}

// Each at the overscan shipped (2.25 screens: 1,800 on this 800 pane, the hysteresis 900) and at 1200, where the first
// turn is drawn by the time the screen is 900 down. The steps go on to 480 down, and further back down after.
const OVERSCANS = [
  { name: "the overscan shipped", overscan: undefined, upTo: 480, steps: 160 },
  { name: "an overscan of 1200", overscan: 1200, upTo: 900, steps: 80 },
];
for (const o of OVERSCANS)
for (const [what, head] of [
  ["Show earlier", 32],
  ["an ask and Show earlier", 32 + 12 + 400],
]) {
  test(`scrolled a little at a time across the first turn's edge under ${what}, with quiet rows after it: no back and forth, nothing written at rest (${o.name})`, async () => {
    const el = boundaryPane(head);
    const l = await openedAtEnd(el, { overscan: o.overscan });
    // Up a long way at once, to well below where the first turn is drawn.
    for (let i = 0; i < 200 && el.scrollTop > 7600; i++) {
      el.scrollBy(-400);
      l.v.scrolled();
      await settle(4);
    }
    // At rest there: what the spacer took up on the way is given back.
    l.v.rested();
    await settle();
    assert.ok(l.v.span().start > 1, `the first turns not drawn yet: ${J(l.v.span())}`);

    let starts = [];
    let grown = false;
    // Until the screen is `upTo` from the top and the first turn has been drawn: turns guessed shorter than they are
    // leave the scroll short of the thread's real height above (the spacer holds them as guessed), so more steps.
    for (let i = 0; i < 600 && (el.scrollTop > o.upTo || !starts.includes(0)); i++) {
      starts.push(await stepBy(el, l, -40, i));
      // The first turn, drawn above the screen, grows on its own (its words made markdown): the turn read holds.
      if (!grown && l.v.span().start === 0 && el.at("t0") !== undefined && el.at("t0") + 900 < 0) {
        grown = true;
        const k = el.middle();
        const was = el.at(k);
        el.turns[0].h += 37;
        l.v.resized();
        await settle();
        assert.ok(Math.abs(el.at(k) - was) <= 1, `the first turn grew above the screen: ${k} moved ${el.at(k) - was}`);
      }
    }
    assert.ok(starts.includes(0) && starts.some((s) => s > 0), `crossed the edge: ${J(starts)}`);
    assert.ok(grown, "the first turn grew above the screen");
    for (let i = 1; i < starts.length; i++) assert.ok(starts[i] <= starts[i - 1], `up, the range only goes up: ${J(starts)}`);

    starts = [];
    for (let i = 0; i < o.steps; i++) starts.push(await stepBy(el, l, 40, i));
    assert.ok(starts.includes(0) && starts.some((s) => s > 0), `crossed the edge going down: ${J(starts)}`);
    for (let i = 1; i < starts.length; i++) assert.ok(starts[i] >= starts[i - 1], `down, the range only goes down: ${J(starts)}`);

    // Every turn here measured and the first turn's surroundings read: crossing the edge again writes nothing at all.
    const writes = el.writes;
    starts = [];
    for (let i = 0; i < o.steps; i++) starts.push(await stepBy(el, l, -40, i));
    for (let i = 0; i < o.steps; i++) starts.push(await stepBy(el, l, 40, i));
    assert.ok(starts.includes(0) && starts.some((s) => s > 0), `crossed the edge again: ${J(starts)}`);
    assert.equal(el.writes, writes, "the first turn drawn or let go of moves nothing: no write");
    l.dispose();
  });
}

test("the spacer above is as tall as the turns it stands for and what is above the first, less what the first turn drawn has before it", async () => {
  const el = boundaryPane(32);
  const l = await openedAtEnd(el);
  // Up to the top, a turn at a time, so the first turn and what is above it are read.
  for (let i = 0; i < 400 && el.scrollTop > 0; i++) {
    el.scrollBy(-300);
    l.v.scrolled();
    await settle(4);
  }
  await settle();
  assert.equal(l.v.span().start, 0);
  // Where each of the first turns is with every turn above drawn.
  const full = Object.fromEntries(el.querySelectorAll().slice(0, 5).map((n) => [n.dataset.k, n.offsetTop]));
  assert.equal(full.t0, 32 + 12 + 8, "Show earlier, the gap and the reply's margin above the first turn");
  // Down until each is the first drawn: it is where it was.
  for (let i = 0; i < 400 && l.v.span().start < 4; i++) {
    el.scrollBy(40);
    l.v.scrolled();
    await settle(4);
    const s = l.v.span();
    const k = el.turns[s.start].k;
    if (s.start > 0 && k in full) assert.equal(el.querySelector(`[data-k="${k}"]`).offsetTop, full[k], `${k}, first drawn after the spacer (${J(s)})`);
  }
  l.dispose();
});

test("a diff's sticky header across the top of the screen is never what holds it: a turn above growing keeps what is read in place", () =>
  withStyles(async () => {
    const turns = [
      { k: "t1", gen: 0, parts: [part(300)] },
      // A reply with a diff: its header sticks to the top of the screen while its lines scroll under it.
      { k: "t2", gen: 0, parts: [part(40, false, true), part(600), part(600)] },
      { k: "t3", gen: 0, parts: [part(300)] },
    ];
    const el = deepPane(turns);
    const l = await listOn(el);
    l.end.set(false);
    el.scrollToY(el.start("t2") + 200);
    l.v.scrolled();
    await settle();
    const k = "t2";
    const was = el.at(k);
    // The turn above grows (its code highlighted).
    turns[0].parts[0].h += 120;
    l.v.resized();
    await settle();
    assert.ok(Math.abs(el.at(k) - was) <= 1, `what is read held: ${el.at(k)} vs ${was}`);
    l.dispose();
  }));

test("a pane read another height each time (the range it calls for going back and forth) stops asking for frames", async () => {
  const el = paneFor(mixed(120));
  const l = await openedAtEnd(el);
  for (let i = 0; i < 10; i++) {
    el.scrollBy(-400);
    l.v.scrolled();
    await settle(4);
  }
  await settle();
  // 800 tall, then 2800, then 800 again, read by read: no range ever holds.
  let reads = 0;
  Object.defineProperty(el, "clientHeight", { configurable: true, get: () => (reads++ % 2 ? 2800 : 800) });
  // The scroll above was a fling: the list looks once more as it cools (160ms after its last look, on the real clock),
  // so each wait goes on well past that. The first lets that look come; in the second nothing may ask for another.
  const outwait = async () => {
    await settle(60);
    await new Promise((r) => setTimeout(r, 400));
    await settle(60);
  };
  l.v.scrolled();
  await outwait();
  const after = reads;
  await outwait();
  assert.equal(reads, after, `looks stopped on their own (${reads} reads)`);
  l.dispose();
});

for (const o of OVERSCANS)
test(`a spacer drawn otherwise than the list says (no room for what is above the first turn) never sends it back and forth (${o.name})`, async () => {
  const el = boundaryPane(32 + 12 + 400);
  el.oldSpacer = true;
  const l = await openedAtEnd(el, { overscan: o.overscan });
  for (let i = 0; i < 200 && el.scrollTop > 4200; i++) {
    el.scrollBy(-400);
    l.v.scrolled();
    await settle(4);
  }
  await settle();
  const starts = [];
  for (let i = 0; i < 200 && el.scrollTop > o.upTo; i++) starts.push(await stepBy(el, l, -40, i));
  assert.ok(starts.includes(0) && starts.some((s) => s > 0), `crossed the edge: ${J(starts)}`);
  l.dispose();
});

// --- The three guards on a list that never comes to rest: each with a page that only that guard ends ---
// What these pages do follows what is drawn on them, never how often they are read, so a look that reads them once more or
// once less goes round all the same. Taken out of virtual.ts, a guard fails its own test and neither of the others.
// Each twice: the scroll last moved by the list's own write, and by the reader, with nothing written since (`LAST`).

/** The frames that ran from here on (the list's looks, one a frame), until `stop()`. */
function countFrames() {
  const had = globalThis.requestAnimationFrame;
  const c = { ran: 0, stop: () => (globalThis.requestAnimationFrame = had) };
  globalThis.requestAnimationFrame = (f) => had((t) => (c.ran++, f(t)));
  return c;
}

/** Beyond the screen on each side, said by the caller: no fling is followed then, so no look comes on the clock. */
const SAID = 400;

/** What moved the scroll last, before the page goes round; and how far the reader scrolled then. */
const LAST = [
  { last: "the list wrote the scroll last", nudge: 0 },
  { last: "the reader scrolled last, nothing written since", nudge: 40 },
];

/**
 * A list of `n` short turns (100 each) scrolled `up` from its end and at rest, what the spacer took up given back: the scroll
 * was last put where it is by the list, or by the reader's own scroll by `nudge` after it, looked at and at rest again. All
 * that follows is the list's own doing, none of it the reader's.
 */
async function restedUp(n, up, nudge) {
  const el = paneFor(Array.from({ length: n }, (_, i) => ({ k: `t${i}`, h: 100 })));
  // Guessed shorter than they are: drawn, they take from the spacer what it is given back at rest.
  const l = await openedAtEnd(el, { overscan: SAID, estimate: 60 });
  // Then a little back down: no turn kept from the way up is drawn past where the range ends.
  for (const by of [...Array(up / 400).fill(-400), 400]) {
    el.scrollBy(by);
    l.v.scrolled();
    await settle(4);
  }
  const writes = el.writes;
  l.v.rested();
  await settle();
  assert.equal(el.writes, writes + 1, "given back with one write");
  if (nudge) {
    const top = el.scrollTop;
    el.scrollBy(nudge);
    l.v.scrolled();
    await settle();
    assert.equal(el.scrollTop, top + nudge, "scrolled by the reader");
    assert.equal(el.writes, writes + 1, "and not written since");
  }
  return { el, l };
}

/**
 * Two turns drawn below the screen: `out`, across the edge of what is drawn beyond it, and `above`, a few turns nearer,
 * which is 600 taller with `out` drawn than without. Drawn, `out` is pushed far enough out to be let go of; let go of, it
 * is near enough to be drawn. No range holds.
 */
function pushedOut(el, l) {
  const nodes = [...el.querySelectorAll()];
  // Within a turn's height of the edge, and clear of it by more than the gap the page and the list may differ by.
  const at = nodes.findLastIndex((n) => n.offsetTop < el.scrollTop + el.clientHeight + SAID - BETWEEN);
  const out = nodes[at].dataset.k;
  const above = el.turns.find((t) => t.k === nodes[at - 2].dataset.k);
  assert.ok(el.at(above.k) > el.clientHeight, `below the screen: nothing read there moves, and nothing is written (${el.at(above.k)})`);
  const drawn = () => el.turns.slice(l.v.span().start, l.v.span().end).some((t) => t.k === out);
  assert.ok(drawn(), "drawn to begin with");
  return { above, drawn, tall: () => (drawn() ? 700 : 100) };
}

for (const { last, nudge } of LAST)
test(`a pane as tall as the turns drawn in it (each pass draws more, which makes it taller): a look goes on for 8 frames, then waits to be asked again (${last})`, async () => {
  const { el, l } = await restedUp(1600, 120_000, nudge);
  const writes = el.writes;
  Object.defineProperty(el, "clientHeight", {
    configurable: true,
    get: () => {
      const all = el.querySelectorAll();
      return all.at(-1).offsetTop + all.at(-1).offsetHeight - all[0].offsetTop;
    },
  });
  const frames = countFrames();
  try {
    l.v.measure();
    await settle(60);
    assert.equal(frames.ran, 8, `eight frames in a row, and no more (${J(l.v.span())})`);
    // Stopped by the count alone, not at rest: asked again, it goes on from there for as many.
    const end = l.v.span().end;
    assert.ok(end < el.turns.length, `turns are left to draw: ${end} of ${el.turns.length}`);
    l.v.measure();
    await settle(60);
    assert.equal(frames.ran, 16, "asked again: eight more");
    assert.ok(l.v.span().end > end, `and further on: ${end} → ${l.v.span().end}`);
    assert.equal(el.writes, writes, "the scroll never written");
  } finally {
    frames.stop();
  }
  l.dispose();
});

for (const { last, nudge } of LAST)
test(`a turn drawn pushes itself out of the range, and is drawn again once let go of, all in one look: the range is held, and no other frame asked for (${last})`, async () => {
  const { el, l } = await restedUp(400, 8_000, nudge);
  const { above, drawn, tall } = pushedOut(el, l);
  // As the page is laid out: at once, so each pass of a look finds the other height.
  Object.defineProperty(above, "h", { get: tall });
  const frames = countFrames();
  try {
    l.v.resized();
    await settle(60);
    assert.equal(frames.ran, 1, "one look, not one after another");
    assert.ok(drawn(), "held with the turn drawn");
    // Held, not only stopped: another look changes nothing.
    const held = l.v.span();
    l.v.measure();
    await settle(60);
    assert.equal(frames.ran, 2, "a look asked for is one look");
    assert.deepEqual(l.v.span(), held);
  } finally {
    frames.stop();
  }
  l.dispose();
});

for (const { last, nudge } of LAST)
test(`a turn drawn pushes itself out of the range a frame later, and is drawn again a frame after it is let go of: the range is held, and the page comes to rest (${last})`, async () => {
  const { el, l } = await restedUp(400, 8_000, nudge);
  const { above, drawn, tall } = pushedOut(el, l);
  // Drawn again a frame late (its words made markdown, a picture loaded): each look ends at rest, and the page's own resize
  // asks for the next.
  let resizes = 0;
  const seen = [];
  const goRound = async () => {
    for (let i = 0; i < 40; i++) {
      if (above.h !== tall()) {
        above.h = tall();
        resizes++;
        l.v.resized();
      }
      await settle(4);
      seen.push(drawn());
    }
  };
  await goRound();
  // Taller, let go of; shorter, drawn again (a range the list was at before: held from here); taller, and still drawn.
  assert.equal(resizes, 3, `the page resized three times, then never again: ${J(seen)}`);
  assert.deepEqual(seen.slice(0, 3), [false, true, true]);
  assert.ok(seen.slice(3).every(Boolean), `held with the turn drawn: ${J(seen)}`);

  // Scrolled by the reader, it is held no longer: the turn, still pushed far out, is let go of; and the page going round
  // from there is held again as before.
  const writes = el.writes;
  el.scrollBy(10);
  l.v.scrolled();
  await settle(4);
  assert.ok(!drawn(), "a scroll of the reader's ends the hold: the turn is let go of");
  resizes = 0;
  seen.length = 0;
  await goRound();
  // Drawn again, let go of (the range the reader's scroll came to: held from here), drawn, and still drawn.
  assert.equal(resizes, 4, `resized four times, then never again: ${J(seen)}`);
  assert.deepEqual(seen.slice(0, 4), [true, false, true, true]);
  assert.ok(seen.slice(4).every(Boolean), `held with the turn drawn again: ${J(seen)}`);
  assert.equal(el.writes, writes, "the scroll never written");
  l.dispose();
});

test("the range a reader's scroll moved on from, gone back to once by the list, is no cycle: nothing is held", async () => {
  const { el, l } = await restedUp(400, 8_000, 0);
  const { above, drawn } = pushedOut(el, l);
  const looked = async () => {
    await settle(4);
    return drawn();
  };
  const range = () => [l.v.span().start, l.v.span().end];
  const before = range();
  // Pushed out in the very look that sees the reader's scroll (a pixel up: the turns past `out` no nearer); then back
  // to the very range it was before.
  el.scrollBy(-1);
  above.h = 700;
  l.v.scrolled();
  assert.equal(await looked(), false, "let go of as the reader scrolls");
  above.h = 100;
  l.v.resized();
  assert.equal(await looked(), true, "drawn again");
  assert.deepEqual(range(), before, "the range as it was before the scroll");
  above.h = 700;
  l.v.resized();
  assert.equal(await looked(), false, "and let go of again: the range was not held");
  l.dispose();
});

for (const { by, looks } of [
  { by: 0.25, looks: 3 },
  { by: -0.25, looks: 3 },
  { by: 0.34, looks: 2 },
  { by: 0.5, looks: 2 },
])
test(`a range held is let go of by a scroll too slow for any one look to see (${by}px a look), and by nothing less`, async () => {
  const { el, l } = await restedUp(400, 8_000, 0);
  const { above, drawn, tall } = pushedOut(el, l);
  for (let i = 0; i < 10; i++) {
    above.h = tall();
    l.v.resized();
    await settle(4);
  }
  assert.equal(above.h, 700);
  assert.ok(drawn(), "held with the turn drawn, pushed far out");
  const writes = el.writes;
  const lookedAfter = async (d) => {
    el.scrollBy(d);
    l.v.scrolled();
    await settle(4);
    return drawn();
  };
  // Not scrolled at all, or no further than a look can tell from where it was: held, however many looks.
  for (let i = 0; i < 20; i++) assert.ok(await lookedAfter(0), `no scroll, look ${i}: held`);
  for (let i = 0; i < 20; i++) assert.ok(await lookedAfter(i % 2 ? -by : by), `there and back, look ${i}: held`);
  // One step on, then still: what it crept is kept, never counted again by each look.
  assert.ok(await lookedAfter(by), "one step: held");
  for (let i = 0; i < 20; i++) assert.ok(await lookedAfter(0), `one step on and still, look ${i}: held`);
  for (let i = 2; i < looks; i++) assert.ok(await lookedAfter(by), `step ${i}: held`);
  assert.equal(await lookedAfter(by), false, `let go of at step ${looks}`);
  assert.equal(el.writes, writes, "the scroll never written");
  l.dispose();
});

test("a range going round with the first turn drawn, the scroll written between looks each time (no spacer to take it up): the list's writes are no scroll of the reader's, and the range is held", async () => {
  const el = paneFor(Array.from({ length: 60 }, (_, i) => ({ k: `t${i}`, h: 100 })));
  const l = await listOn(el, { atEnd: false, overscan: SAID });
  el.scrollBy(300);
  l.v.scrolled();
  await settle();
  const { above, drawn, tall } = pushedOut(el, l);
  // Taller and shorter with it, a turn above the screen: what is read moves, and only the scroll can put it back.
  const over = el.turns[1];
  assert.ok(el.at("t2") <= 0, "above the screen");
  const read = el.read();
  const at = el.at(read);
  let resizes = 0;
  const seen = [];
  for (let i = 0; i < 40; i++) {
    if (above.h !== tall()) {
      above.h = tall();
      over.h = drawn() ? 140 : 100;
      resizes++;
      const writes = el.writes;
      l.v.resized();
      assert.equal(el.writes, writes + 1, "put back by a write, before the look");
    }
    await settle(4);
    assert.equal(l.v.span().start, 0, "the first turn drawn");
    assert.ok(Math.abs(el.at(read) - at) <= 1, `the turn read holds: ${at} → ${el.at(read)}`);
    seen.push(drawn());
  }
  assert.ok(resizes >= 3 && resizes <= 5, `resized a few times (${resizes}), then never again: ${J(seen)}`);
  assert.ok(seen.slice(resizes).every(Boolean), `held with the turn drawn: ${J(seen)}`);
  l.dispose();
});

test("scrolled by the reader while a look goes on from frame to frame: the eight frames are counted from there", async () => {
  const { el, l } = await restedUp(1600, 120_000, 0);
  Object.defineProperty(el, "clientHeight", {
    configurable: true,
    get: () => {
      const all = el.querySelectorAll();
      return all.at(-1).offsetTop + all.at(-1).offsetHeight - all[0].offsetTop;
    },
  });
  const frames = countFrames();
  try {
    l.v.measure();
    while (frames.ran < 5) await tick();
    const ran = frames.ran;
    assert.ok(ran < 8, `still going: ${ran}`);
    el.scrollBy(40);
    l.v.scrolled();
    await settle(60);
    assert.equal(frames.ran, ran + 8, "eight more from the scroll on, not what was left of the first eight");
    assert.ok(l.v.span().end < el.turns.length, "stopped by the count, turns left to draw");
  } finally {
    frames.stop();
  }
  l.dispose();
});

// --- Read as the page has it: the spacer before the first turn, padding at the top; and what a cycle held may still do --

/** The computed style a browser gives the pane (`paddingTop`) and the rest (nothing moving). Put back after the test. */
function withPadding(el, run) {
  const had = globalThis.getComputedStyle;
  globalThis.getComputedStyle = (c) => (c === el ? { paddingTop: `${el.padTop}px` } : { transform: "none", animationName: "none", position: "static" });
  return run().finally(() => {
    if (had) globalThis.getComputedStyle = had;
    else delete globalThis.getComputedStyle;
  });
}

test("what the first turn drawn has before it is read from the spacer before it, padding at the top: a quiet row's 12, a reply's 20", () => {
  const el = boundaryPane(32);
  el.padTop = 10;
  return withPadding(el, async () => {
    const l = await openedAtEnd(el);
    for (let i = 0; i < 400 && el.scrollTop > 0; i++) {
      el.scrollBy(-300);
      l.v.scrolled();
      await settle(4);
    }
    await settle();
    assert.equal(l.v.span().start, 0);
    const full = Object.fromEntries(el.querySelectorAll().slice(0, 5).map((n) => [n.dataset.k, n.offsetTop]));
    assert.equal(full.t0, 10 + 32 + 12 + 8, "the padding, Show earlier, the gap and the reply's margin above the first turn");
    const reads = el.spacerReads;
    const firsts = new Set();
    // Down until each of the first turns has been the first drawn: it is where it was with every turn above drawn.
    for (let i = 0; i < 400 && l.v.span().start < 4; i++) {
      el.scrollBy(40);
      l.v.scrolled();
      await settle(4);
      const s = l.v.span();
      const k = el.turns[s.start].k;
      if (s.start > 0 && k in full) {
        firsts.add(k);
        assert.equal(el.querySelector(`[data-k="${k}"]`).offsetTop, full[k], `${k}, first drawn after the spacer (${J(s)})`);
      }
    }
    assert.ok(firsts.has("y1") && firsts.has("t3"), `a quiet row and a reply each drawn first: ${J([...firsts])}`);
    assert.ok(el.spacerReads > reads, "read from the spacer before the first turn, as in the page");
    // Learned: up across the first turn and down again writes nothing.
    const writes = el.writes;
    for (let i = 0; i < 60; i++) await stepBy(el, l, -40, i);
    for (let i = 0; i < 60; i++) await stepBy(el, l, 40, i);
    assert.equal(el.writes, writes, "nothing written once learned");
    l.dispose();
  });
});

for (const at of [800, 2800]) {
  test(`held after going back and forth on its own (the pane come to rest ${at} tall), turns folded below the screen are still drawn in`, async () => {
    const el = paneFor(mixed(120));
    const l = await openedAtEnd(el);
    // Well up from the end: turns below the range are left to draw in.
    for (let i = 0; i < 40; i++) {
      el.scrollBy(-400);
      l.v.scrolled();
      await settle(4);
    }
    await settle();
    // The range made to go back and forth until it is held (a pane read 800 tall, then 2800, then 800 again).
    let reads = 0;
    Object.defineProperty(el, "clientHeight", { configurable: true, get: () => (reads++ % 2 ? 2800 : 800) });
    l.v.scrolled();
    await settle(60);
    Object.defineProperty(el, "clientHeight", { configurable: true, get: () => at });
    assert.ok(l.v.span().end < el.turns.length - 5, `turns below the range: ${J(l.v.span())}`);
    // A long run below the top of the screen folded into a row, with no scroll of the reader's.
    const top = el.scrollTop;
    const k = el.read();
    for (const n of el.querySelectorAll()) if (n.offsetTop > top + 100) el.turns.find((t) => t.k === n.dataset.k).h = 60;
    l.v.resized();
    await settle();
    assert.equal(el.read(), k, "the turn read is still the one at the top");
    const last = el.querySelectorAll().at(-1);
    const s = l.v.span();
    assert.ok(s.end === el.turns.length || last.offsetTop + last.offsetHeight >= el.scrollTop + el.clientHeight, `the turns drawn still reach the bottom of the screen: ${J({ s, last: last.offsetTop + last.offsetHeight, bottom: el.scrollTop + el.clientHeight })}`);
    l.dispose();
  });
}

test("older turns read in above, again and again with no scroll of the reader's, never hold the range: turns far above are let go of", async () => {
  const el = paneFor(mixed(120));
  // Laid out for an overscan of 1200: several turns drawn above the screen.
  const l = await openedAtEnd(el, { overscan: 1200 });
  for (let i = 0; i < 10; i++) {
    el.scrollBy(-400);
    l.v.scrolled();
    await settle(4);
  }
  await settle();
  // Older turns come in above, one at a time, each moving every index by one.
  for (let i = 0; i < 12; i++) await l.setTurns([{ k: `o${i}`, h: [60, 420, 900][i % 3] }, ...el.turns]);
  const k = el.read();
  const was = el.at(k);
  const start = l.v.span().start;
  // The last turn wholly above the screen grows far taller (its code highlighted): the turns drawn before it are now
  // far above the screen.
  const above = el.querySelectorAll().filter((n) => n.offsetTop + n.offsetHeight < el.scrollTop - 50).at(-1);
  assert.ok(above && above.dataset.k !== el.turns[start].k, "a turn drawn above the screen, after the first drawn");
  el.turns.find((t) => t.k === above.dataset.k).h += 9000;
  l.v.resized();
  await settle();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `the turn read held: ${el.at(k)} vs ${was}`);
  assert.ok(l.v.span().start > start, `let go of what is now far above, as before anything was read in: ${start} → ${l.v.span().start}`);
  l.dispose();
});

/**
 * The pane with every layout read counted: how tall it is, and where a turn (or a box in it) is on screen. Each drawn
 * turn has one box inside, as a paragraph is, so a walk for the element at the top of the screen has one to look at.
 */
function counting(el) {
  const reads = { height: 0, rect: 0 };
  const tall = Object.getOwnPropertyDescriptor(el, "scrollHeight");
  Object.defineProperty(el, "scrollHeight", { get: () => (reads.height++, tall.get()) });
  el.getBoundingClientRect = () => (reads.rect++, { top: 0, bottom: el.clientHeight, height: el.clientHeight });
  const rect = (n, top, h) => () => (reads.rect++, { top: top - el.scrollTop, bottom: top + h - el.scrollTop, height: h });
  const boxed = (n) => {
    if (!n) return n;
    n.getBoundingClientRect = rect(n, n.offsetTop, n.offsetHeight);
    const p = { getBoundingClientRect: rect(null, n.offsetTop, n.offsetHeight), children: [] };
    n.children = [p];
    return n;
  };
  const all = el.querySelectorAll;
  const one = el.querySelector;
  el.querySelectorAll = (sel) => all(sel).map(boxed);
  el.querySelector = (sel) => boxed(one(sel));
  return reads;
}

test("following the end as a reply streams in, nothing is laid out where the pieces are set, and no turn's place or style is looked for", async () => {
  const el = paneFor(mixed(400));
  const reads = counting(el);
  const l = await listOn(el);
  for (let i = 0; i < 6; i++) {
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle();
  }
  const gap = () => el.scrollHeight - el.clientHeight - el.scrollTop;
  assert.ok(gap() <= 1, `opened at its end: ${gap()}`);
  const real = globalThis.getComputedStyle;
  let styles = 0;
  globalThis.getComputedStyle = () => (styles++, { transform: "none", animationName: "none" });
  try {
    reads.rect = 0;
    let sync = 0;
    const last = el.turns.at(-1);
    for (let i = 0; i < 60; i++) {
      // A piece streamed in: the reply grows at the end.
      last.h += 24;
      const h = reads.height;
      l.put([...el.turns]);
      sync += reads.height - h;
      // Pieces come faster than frames: a frame every third piece.
      if (i % 3 === 2) await settle(2);
    }
    await settle();
    assert.equal(sync, 0, "how tall the pane is, never read where a piece is set (it is laid out once a frame)");
    assert.equal(reads.rect, 0, "no turn's place on screen read while following the end");
    assert.equal(styles, 0, "no computed style read while following the end");
    assert.ok(gap() <= 1, `still at the end: ${gap()}`);

    // Let go of (the reader scrolled up): what is at the top of the screen is held again, and held in place as the
    // reply goes on streaming below.
    l.end.set(false);
    el.scrollBy(-1500);
    l.v.scrolled();
    await settle();
    assert.ok(reads.rect > 0, "scrolled up, the turn at the top of the screen is found again");
    const k = el.read();
    const was = el.at(k);
    for (let i = 0; i < 10; i++) {
      last.h += 24;
      l.put([...el.turns]);
      await settle(2);
    }
    await settle();
    assert.ok(Math.abs(el.at(k) - was) <= 1, `the turn read stayed where it was: ${el.at(k) - was}`);
    assert.ok(gap() > 1000, "not pulled back to the end");
  } finally {
    if (real) globalThis.getComputedStyle = real;
    else delete globalThis.getComputedStyle;
    l.dispose();
  }
});

test("reading above a live reply: measure a burst once it can paint, but settle a changed turn immediately", async () => {
  const el = paneFor([{ k: "ask", h: 180 }, { k: "reply", h: 2400 }]);
  const l = await listOn(el, { streaming: () => true });
  try {
    l.end.set(false);
    el.scrollBy(-500);
    l.v.capture();
    await settle();
    const where = el.at("reply");
    const height = el.clientHeight;
    let reads = 0;
    Object.defineProperty(el, "clientHeight", { get: () => (reads++, height), configurable: true });
    for (let i = 0; i < 20; i++) {
      l.put([el.turns[0], { k: "reply", h: 2400 + i * 8 }]);
      await Promise.resolve();
    }
    assert.equal(reads, 0, "no forced layout between pieces");
    await settle();
    assert.ok(reads > 0, "the next frame measures the reply");
    assert.equal(el.at("reply"), where, "the reader's line stayed put");
    l.put([{ k: "earlier", h: 300 }, el.turns[1]]);
    assert.equal(el.at("reply"), where, "the changed row above is accounted for before the next frame");
  } finally {
    l.dispose();
  }
});

test("reading near the top while a turn far below, never drawn, streams: its growing guess (the spacer below) forces no layout", async () => {
  const turns = Array.from({ length: 40 }, (_, i) => ({ k: `t${i}`, h: 300 }));
  const el = paneFor(turns);
  const est = new Map(turns.map((t) => [t.k, 300]));
  const l = await listOn(el, { atEnd: false, streaming: () => true, estimateItem: (t) => est.get(t.k) ?? 300 });
  try {
    el.scrollBy(200);
    l.v.scrolled();
    await settle();
    l.v.capture();
    await settle();
    assert.ok(l.v.span().end < 40, `the last turn is not drawn: ${JSON.stringify(l.v.span())}`);
    const below = l.v.span().below;
    const height = el.clientHeight;
    let reads = 0;
    Object.defineProperty(el, "clientHeight", { get: () => (reads++, height), configurable: true });
    for (let i = 1; i <= 20; i++) {
      est.set("t39", 300 + i * 40);
      l.put([...el.turns.slice(0, 39), { k: "t39", h: 300 + i * 40 }]);
      await Promise.resolve();
    }
    assert.ok(l.v.span().below > below, `the spacer below grew with the guess: ${below} -> ${l.v.span().below}`);
    assert.equal(reads, 0, "no forced layout between pieces");
  } finally {
    l.dispose();
  }
});

test("reading above a reply that is not streaming: every update is settled at once", async () => {
  const el = paneFor([{ k: "ask", h: 180 }, { k: "reply", h: 2400 }]);
  const l = await listOn(el, { streaming: () => false });
  try {
    l.end.set(false);
    el.scrollBy(-500);
    l.v.capture();
    await settle();
    const height = el.clientHeight;
    let reads = 0;
    Object.defineProperty(el, "clientHeight", { get: () => (reads++, height), configurable: true });
    l.put([el.turns[0], { k: "reply", h: 2408 }]);
    assert.ok(reads > 0, "settled in the effect, not deferred");
  } finally {
    l.dispose();
  }
});

test("let go of after many turns streamed in at the end (no look between): the next piece keeps the turns on screen drawn", async () => {
  for (const [n, h] of [
    [24, 120],
    [20, 260],
    [3, 900],
  ]) {
    const el = paneFor(mixed(400));
    const reads = counting(el);
    const l = await listOn(el);
    for (let i = 0; i < 6; i++) {
      el.scrollTop = el.scrollHeight;
      l.v.scrolled();
      await settle();
    }
    const real = globalThis.getComputedStyle;
    let styles = 0;
    globalThis.getComputedStyle = () => (styles++, { transform: "none", animationName: "none" });
    try {
      reads.rect = 0;
      // New turns stream in at the end, a frame between each, followed to the end.
      for (let i = 0; i < n; i++) {
        l.put([...el.turns, { k: `new${i}`, h }]);
        await settle(2);
        el.scrollTop = el.scrollHeight;
        l.v.scrolled();
        await settle(2);
      }
      await settle();
      assert.equal(reads.rect, 0, `${n}x${h}: no turn's place read while following`);
      assert.equal(styles, 0, `${n}x${h}: no computed style read while following`);
      const gap = el.scrollHeight - el.clientHeight - el.scrollTop;
      assert.ok(gap <= 1, `${n}x${h}: at the end: ${gap}`);
      const k = el.read();
      const newest = el.turns.at(-1).k;
      // The reader's hand goes on it (a press, a key up) and a piece lands before the next frame's look.
      l.hand.set(true);
      el.turns.at(-1).h += 12;
      l.put([...el.turns]);
      assert.notEqual(el.at(k), undefined, `${n}x${h}: the turn read (${k}) is still drawn: ${J(l.v.span())}`);
      assert.notEqual(el.at(newest), undefined, `${n}x${h}: the newest turn is still drawn`);
    } finally {
      if (real) globalThis.getComputedStyle = real;
      else delete globalThis.getComputedStyle;
      l.dispose();
    }
  }
});

// --- Opening a long thread of short turns, and the screen held by halves ----------------------------------------------

/** `n` short turns, as a run of quick messages has them, each `h` tall. */
const short = (n, h = 50) => Array.from({ length: n }, (_, i) => ({ k: `s${i}`, h }));

/** Every look a list runs while `run` goes on, and how many passes each made (the turns drawn read once a pass). */
async function looksDuring(el, run) {
  const raf = globalThis.requestAnimationFrame;
  const q = el.querySelectorAll;
  const looks = [];
  let inLook = false;
  globalThis.requestAnimationFrame = (f) =>
    raf(() => {
      inLook = true;
      looks.push(0);
      try {
        f(performance.now());
      } finally {
        inLook = false;
      }
    });
  el.querySelectorAll = (...a) => {
    if (inLook) looks[looks.length - 1]++;
    return q(...a);
  };
  try {
    return { out: await run(), looks };
  } finally {
    globalThis.requestAnimationFrame = raf;
    el.querySelectorAll = q;
  }
}

test("2,000 short turns opened at their end: the screen and a little more drawn, in one look of no more than two passes", async () => {
  const el = paneFor(short(2000));
  const { out: l, looks } = await looksDuring(el, () => listOn(el));
  el.scrollTop = el.scrollHeight;
  const s = l.v.span();
  const drawn = s.end - s.start;
  assert.equal(s.end, 2000, "held at the end");
  // The screen (800), the overscan (1,800: 2.25 screens) and, following the end, a screen more (900 at least) of 50-tall
  // turns.
  assert.ok(drawn >= Math.ceil(800 / 50) && drawn <= Math.ceil((800 + 1800 + 900) / 50) + 2, `turns drawn: ${drawn} (${J(s)})`);
  assert.ok(el.querySelector(`[data-k="s${s.start}"]`).offsetTop <= el.scrollTop, "the whole screen is drawn");
  // One look puts it there: its first read, then a pass for the turns guessed (learned 50 tall) and none after.
  assert.equal(looks.length, 1, `looks: ${J(looks)}`);
  assert.ok(looks[0] <= 3, `passes in the look: ${J(looks)}`);
  // Every turn above, not measured, is taken to be as tall as the ones measured.
  assert.equal(s.above, s.start * 50, `the turns above guessed as measured: ${J(s)}`);

  // A caller's own overscan still holds.
  const wide = paneFor(short(2000));
  const w = await listOn(wide, { overscan: 1200 });
  const ws = w.v.span();
  assert.ok(ws.end - ws.start >= Math.ceil((800 + 1200) / 50), `overscan said: ${J(ws)}`);
  w.dispose();
  l.dispose();
});

test("the guess learned on open is learned once: scrolled up through taller turns, or another width, it is kept", async () => {
  // Long replies far up, a run of short messages at the end.
  const turns = [...Array.from({ length: 300 }, (_, i) => ({ k: `r${i}`, h: 300 })), ...short(200)];
  const el = paneFor(turns);
  const l = await openedAtEnd(el);
  assert.equal(l.v.guessed(), 50, "learned from the short turns at the end");
  let steps = 0;
  for (let i = 0; i < 400 && el.scrollTop > 0; i++, steps++) {
    const k = el.middle();
    const was = el.at(k);
    const before = el.scrollTop;
    el.scrollBy(-600);
    const by = before - el.scrollTop;
    l.v.scrolled();
    await settle();
    assert.ok(Math.abs(el.at(k) - (was + by)) <= 1, `up, step ${i}: ${k} moved ${el.at(k) - was}, the scroll ${by}`);
    assert.equal(l.v.guessed(), 50, `step ${i}: the guess is kept while scrolled up`);
  }
  assert.ok(steps > 100, `scrolled up through the long replies: ${steps}`);
  // Another width while scrolled up (every height forgotten and measured again): still kept.
  el.scrollBy(4000);
  el.clientWidth = 640;
  l.v.resized();
  await settle();
  assert.equal(l.v.guessed(), 50, "another width, scrolled up");
  // Back at the end and following it, another width again: still kept.
  l.end.set(true);
  el.scrollTop = el.scrollHeight;
  l.v.scrolled();
  await settle();
  el.clientWidth = 800;
  l.v.resized();
  await settle();
  assert.equal(l.v.guessed(), 50, "another width at the end");
  l.dispose();

  // Opened scrolled up, or at the end with the reader's hand on it: nothing is learned.
  const up = paneFor(short(2000));
  const u = await listOn(up, { atEnd: false });
  assert.equal(u.v.guessed(), 180, "opened scrolled up");
  u.dispose();
  const held = paneFor(short(2000));
  const h = await listOn(held, { follow: () => false });
  assert.equal(h.v.guessed(), 180, "opened at the end, not followed");
  h.dispose();
  // A guess said by the caller is kept.
  const said = paneFor(short(2000));
  const sl = await listOn(said, { estimate: 120 });
  assert.equal(sl.v.guessed(), 120, "the caller's guess kept");
  sl.dispose();
});

test("the screen's top at a turn's top (none across it): the turn holds the screen, and no box inside it is read", () =>
  withStyles(async () => {
    const turns = [
      { k: "t1", gen: 0, parts: [part(300)] },
      { k: "t2", gen: 0, parts: [part(200), part(200)] },
      { k: "t3", gen: 0, parts: [part(600)] },
    ];
    const el = deepPane(turns);
    const l = await listOn(el);
    l.end.set(false);
    el.scrollToY(el.start("t2"));
    l.v.scrolled();
    await settle();
    // Every box inside t2 counted from here.
    const t2 = el.querySelector('[data-k="t2"]');
    let inner = 0;
    for (const c of t2.children) {
      const r = c.getBoundingClientRect;
      c.getBoundingClientRect = () => (inner++, r());
    }
    const was = el.at("t2");
    assert.equal(was, 0, "the top of the screen at t2's top");
    turns[0].parts[0].h += 140;
    l.v.resized();
    await settle();
    assert.ok(Math.abs(el.at("t2") - was) <= 1, `t2 held: ${el.at("t2")} vs ${was}`);
    assert.equal(inner, 0, "no box inside a turn that is not across the top of the screen is read");
    l.dispose();
  }));

test("the turn read is found by halves among many drawn: the same turn a scan from the top finds, held as a turn above grows", async () => {
  // A wide overscan draws many turns of mixed heights; the reader stops at many places among them.
  const el = paneFor(mixed(600));
  const l = await openedAtEnd(el, { overscan: 2400 });
  let held = 0;
  for (let i = 0; i < 40; i++) {
    el.scrollBy(-(137 + 53 * (i % 7)));
    l.v.scrolled();
    await settle();
    const k = el.read();
    assert.notEqual(k, undefined, "a turn at the top of the screen");
    const was = el.at(k);
    // A turn drawn above the screen grows: the turn read stays where it is.
    const above = el.querySelectorAll().filter((n) => n.offsetTop + n.offsetHeight < el.scrollTop).at(-1);
    if (!above) continue;
    el.turns.find((t) => t.k === above.dataset.k).h += 40;
    l.v.resized();
    await settle();
    assert.ok(Math.abs(el.at(k) - was) <= 1, `step ${i}: ${k} held (${el.at(k)} vs ${was})`);
    held++;
  }
  assert.ok(held > 30, `a turn above the screen grew at most stops: ${held}`);
  l.dispose();
});

// --- Let go of the end, and every height read told (thread/follow.ts `stuck` and `lowest`) ---------------------------

test("let go of the end just now (capture): a turn above redrawn taller and a piece streamed in before the next look never move the turn read; nothing is read while following", async () => {
  // Turns of one height: the overscan above the screen always holds turns drawn above the one read.
  const el = paneFor(Array.from({ length: 400 }, (_, i) => ({ k: `t${i}`, h: 150 })));
  const reads = counting(el);
  const l = await listOn(el);
  for (let i = 0; i < 6; i++) {
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle();
  }
  const last = el.turns.at(-1);
  for (let i = 0; i < 6; i++) {
    last.h += 24;
    l.put([...el.turns]);
    await settle(2);
  }
  await settle();
  const gap = () => el.scrollHeight - el.clientHeight - el.scrollTop;
  try {
    assert.ok(gap() <= 1, `following the end: ${gap()}`);
    // Asked while it still follows the end: nothing read, nothing held.
    reads.height = 0;
    reads.rect = 0;
    l.v.capture();
    assert.deepEqual({ height: reads.height, rect: reads.rect }, { height: 0, rect: 0 }, "nothing read while following");

    // The reader scrolls up and the end is let go of: held at once, and the range found from where the screen is now,
    // drawn before any look (the page brought up to date, no frame yet).
    el.scrollBy(-900);
    l.end.set(false);
    const k0 = el.read();
    const was0 = el.at(k0);
    l.v.capture();
    solid.flush();
    assert.ok(Math.abs(el.at(k0) - was0) <= 1, `the range found from the screen moved nothing: ${el.at(k0) - was0}`);
    const k = el.read();
    const was = el.at(k);
    const ki = el.turns.findIndex((t) => t.k === k);
    // A turn drawn above the screen redrawn taller, and a piece streamed in at the end, both before the next look.
    const first = el.querySelectorAll()[0].dataset.k;
    const fi = el.turns.findIndex((t) => t.k === first);
    assert.ok(fi >= 0 && fi < ki, `a turn drawn above the one read: ${first} above ${k}`);
    el.turns[fi].h += 200;
    last.h += 24;
    l.put([...el.turns]);
    assert.ok(Math.abs(el.at(k) - was) <= 1, `the turn read held in the same frame: ${el.at(k) - was}`);
    await settle();
    assert.ok(Math.abs(el.at(k) - was) <= 1, `the turn read held once looked at: ${el.at(k) - was}`);
    assert.ok(gap() >= 900 - 1, `not pulled back to the end: ${gap()}`);
  } finally {
    l.dispose();
  }
});

test("every height the list reads is told (onMeasure), never read for it: a turn shorter for a frame is seen, and following reads no more", async () => {
  // The same stream followed twice, told and not: as many reads either way.
  const run = async (told) => {
    const el = paneFor(mixed(400));
    const reads = counting(el);
    const l = await listOn(el, told ? { onMeasure: (h) => told.push(h) } : {});
    for (let i = 0; i < 6; i++) {
      el.scrollTop = el.scrollHeight;
      l.v.scrolled();
      await settle();
    }
    try {
      reads.height = 0;
      if (told) told.length = 0;
      // The live line folded into the run of work before it (shorter for a frame), then grown back past where it was.
      const last = el.turns.at(-1);
      const base = last.h;
      last.h = base - 200;
      l.put([...el.turns]);
      await settle(2);
      const low = told?.length ? Math.min(...told) : Infinity;
      last.h = base + 200;
      l.put([...el.turns]);
      await settle();
      const n = reads.height;
      return { n, low, high: el.scrollHeight };
    } finally {
      l.dispose();
    }
  };
  const told = [];
  const a = await run(told);
  const b = await run(null);
  assert.ok(told.length > 0, "told while following");
  assert.equal(a.n, b.n, `no read made to tell it: ${a.n} told, ${b.n} not`);
  assert.ok(a.low <= a.high - 300, `the shorter moment seen: ${a.low} against ${a.high}`);
});

// --- A fling up through a long thread: the spacer takes up what moves, the scroll is the reader's alone ----------------

/** The pane's sizes a fling is tried at: a phone, a tablet, a desktop (turns wrap taller as the pane narrows). */
const SCREENS = [
  { name: "phone", width: 390, height: 844 },
  { name: "tablet", width: 834, height: 1194 },
  { name: "desktop", width: 1440, height: 900 },
];

/** Each turn's estimate as a caller's `estimateItem` gives it: its real height at this width, erring 8% tall. */
const estimator = (el) => (item) => {
  const t = el.turns.find((x) => x.k === item.k);
  return Math.round(Math.round(t.h * (800 / el.clientWidth)) * 1.08);
};

for (const sc of SCREENS) {
  test(`a fast fling up through turns never measured (${sc.name} ${sc.width}x${sc.height}): never a write while turns are above the range, the turn read moves by the scroll alone, and the first turn arrives with nothing above it`, async () => {
    const el = paneFor(mixed(300), { width: sc.width, height: sc.height });
    const l = await openedAtEnd(el, { estimateItem: estimator(el) });
    assert.ok(l.v.span().start > 100, `only the end drawn: ${J(l.v.span())}`);
    // A fling: a scroll every frame, far each at first and less as it slows, each frame looked at once.
    let writesAbove = 0;
    let firstAbove = null;
    let starts = [l.v.span().start];
    let v = 260;
    for (let i = 0; i < 20000 && el.scrollTop > 0; i++) {
      const k = el.middle();
      const was = el.at(k);
      const before = el.scrollTop;
      const w0 = el.writes;
      const start0 = l.v.span().start;
      el.scrollBy(-Math.max(80, Math.round(v)));
      v *= 0.998;
      const by = before - el.scrollTop;
      l.v.scrolled();
      await settle(2);
      if (start0 > 0 && l.v.span().start > 0 && el.writes > w0) {
        writesAbove += el.writes - w0;
        firstAbove ??= { frame: i, writes: el.log.slice(w0), top: el.scrollTop };
      }
      assert.notEqual(el.at(k), undefined, `frame ${i}: the turn read is still drawn: ${k}`);
      assert.ok(Math.abs(el.at(k) - (was + by)) <= 1, `frame ${i}: ${k} moved ${el.at(k) - was}, the scroll ${by} (span ${J(l.v.span())}, bias ${l.v.bias()})`);
      starts.push(l.v.span().start);
    }
    assert.equal(writesAbove, 0, `the scroll never written while turns were above the range: ${J(firstAbove)}`);
    for (let i = 1; i < starts.length; i++) assert.ok(starts[i] <= starts[i - 1], `the range never moves back down mid-fling: ${starts.slice(Math.max(0, i - 3), i + 2)}`);
    // At the top: the first turn drawn, at the top of the thread, and nothing held in a spacer.
    await settle();
    assert.equal(l.v.span().start, 0);
    assert.equal(el.scrollTop, 0);
    assert.equal(el.at("t0"), 0, "the first turn at the very top: no blank above it");
    assert.equal(l.v.bias(), 0);
    l.dispose();
  });

  test(`a fling stopped mid-thread (${sc.name}): what the spacer took up is given back once still, with one write and nothing on screen moving; not while a hand is on it`, async () => {
    const el = paneFor(mixed(300), { width: sc.width, height: sc.height });
    let hand = false;
    // Turns guessed short (no estimate): the spacer takes up a good deal.
    const l = await openedAtEnd(el, { estimate: 120, idleMs: 30, hand: () => hand });
    // A finger on it as it is dragged up: nothing given back meanwhile, however slow the run.
    hand = true;
    // Well past the turns measured as it opened (drawn at the end, beyond the screen): into turns never measured.
    for (let i = 0; i < 60; i++) {
      el.scrollBy(-400);
      l.v.scrolled();
      await settle(2);
    }
    await settle();
    assert.ok(l.v.span().start > 0, `turns above the range: ${J(l.v.span())}`);
    assert.notEqual(l.v.bias(), 0, `the spacer took something up: ${J({ span: l.v.span(), top: el.scrollTop, writes: el.log.slice(-4) })}`);
    const k = el.read();
    const was = el.at(k);
    const writes = el.writes;
    // The finger resting on it: nothing given back, however long still.
    l.v.scrolled();
    l.v.rested();
    await new Promise((r) => setTimeout(r, 120));
    await settle();
    assert.equal(el.writes, writes, "not with a hand on it");
    assert.notEqual(l.v.bias(), 0);
    hand = false;
    await new Promise((r) => setTimeout(r, 120));
    await settle();
    assert.equal(l.v.bias(), 0, "given back once still");
    assert.equal(el.writes, writes + 1, "with one write");
    assert.ok(Math.abs(el.at(k) - was) <= 1, `the turn read held: ${el.at(k) - was}`);
    // The spacer drawn as tall as the turns above it, less what the first one drawn has before it.
    const s = l.v.span();
    assert.equal(s.spacer, Math.round(s.above - BETWEEN), `the spacer as the turns above: ${J(s)}`);
    l.dispose();
  });
}

test("a turn above the screen growing by more than the spacer holds: the scroll put back instead, and what the spacer held given back with it", async () => {
  const el = paneFor(mixed(120));
  const l = await openedAtEnd(el);
  for (let i = 0; i < 12; i++) {
    el.scrollBy(-300);
    l.v.scrolled();
    await settle(2);
  }
  await settle();
  const s = l.v.span();
  assert.ok(s.start > 0, `turns above the range: ${J(s)}`);
  const k = el.read();
  const was = el.at(k);
  const above = el.querySelectorAll().filter((n) => n.offsetTop + n.offsetHeight < el.scrollTop - 50).at(-1);
  assert.ok(above, "a turn drawn above the screen");
  const writes = el.writes;
  // Taller by more than the whole spacer: it cannot take it up.
  el.turns.find((t) => t.k === above.dataset.k).h += s.spacer + 2000;
  l.v.resized();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `put back before the frame is drawn: ${el.at(k) - was}`);
  assert.equal(el.writes, writes + 1, "by one write");
  assert.equal(l.v.bias(), 0);
  await settle();
  assert.ok(Math.abs(el.at(k) - was) <= 1, `held once measured: ${el.at(k) - was}`);
  l.dispose();
});

test("older turns read in above while turns are above the range (Show earlier, or on their own): the turn read holds", async () => {
  const el = paneFor(mixed(120));
  const l = await openedAtEnd(el, { estimateItem: estimator(el) });
  for (let i = 0; i < 20; i++) {
    el.scrollBy(-300);
    l.v.scrolled();
    await settle(2);
  }
  await settle();
  assert.ok(l.v.span().start > 0);
  const k = el.read();
  const was = el.at(k);
  for (let i = 0; i < 6; i++) {
    await l.setTurns([{ k: `o${i}`, h: [60, 420, 900][i % 3] }, ...el.turns]);
    assert.ok(Math.abs(el.at(k) - was) <= 1, `read in ${i + 1}: the turn read held: ${el.at(k) - was}`);
  }
  // Scrolled on up to the top through them: arrives at the first with nothing above it.
  for (let i = 0; i < 2000 && el.scrollTop > 0; i++) {
    el.scrollBy(-150);
    l.v.scrolled();
    await settle(2);
  }
  await settle();
  assert.equal(l.v.span().start, 0);
  assert.equal(el.at(el.turns[0].k), 0);
  l.dispose();
});

test("the overscan grows with the screen unless the caller says it: a tall pane draws more than a short one", async () => {
  const shortPane = paneFor(short(2000), { height: 600 });
  const tallPane = paneFor(short(2000), { height: 1600 });
  const a = await listOn(shortPane);
  const b = await listOn(tallPane);
  const da = a.v.span().end - a.v.span().start;
  const db = b.v.span().end - b.v.span().start;
  // Held at the end: 600 + 1600 (the least) and 1600 + 3600 (2.25 screens), of 50-tall turns, and a screen more each
  // (900 at least).
  assert.ok(da >= Math.ceil(3100 / 50) - 1 && da <= Math.ceil(3100 / 50) + 2, `short pane: ${da}`);
  assert.ok(db >= Math.ceil(6800 / 50) - 1 && db <= Math.ceil(6800 / 50) + 2, `tall pane: ${db}`);
  a.dispose();
  b.dispose();
});

test("turns estimated half as tall as they are: the scale is learned as the thread opens at its end, and a fling up to the first turn never writes the scroll while turns are above the range", async () => {
  const el = paneFor(mixed(300), { width: 390, height: 844 });
  const half = (item) => Math.round(Math.round(el.turns.find((x) => x.k === item.k).h * (800 / el.clientWidth)) / 2);
  const l = await openedAtEnd(el, { estimateItem: half });
  // Learned from the turns measured at the end: the spacer above stands for them about as tall as they are, a little taller.
  const s = l.v.span();
  let real = 0;
  for (let i = 0; i < s.start; i++) real += Math.round(el.turns[i].h * (800 / el.clientWidth));
  assert.ok(s.above >= real * 0.98, `the turns above taken about as tall as they are, not half: ${s.above} against ${real}`);
  let writesAbove = 0;
  for (let i = 0; i < 20000 && el.scrollTop > 0; i++) {
    const w0 = el.writes;
    const start0 = l.v.span().start;
    el.scrollBy(-160);
    l.v.scrolled();
    await settle(2);
    if (start0 > 0 && l.v.span().start > 0) writesAbove += el.writes - w0;
  }
  await settle();
  assert.equal(writesAbove, 0, "never written while turns were above the range");
  assert.equal(l.v.span().start, 0);
  assert.equal(el.at("t0"), 0, "the first turn at the very top");
  l.dispose();
});

// --- Step 4 (#26903): the give-back never mid-fling, sub-pixel take-ups, estimates by width steps, the page not drawn --

test("the wait for rest run out just before a fling's late scroll is heard: nothing given back mid-fling, only at the next real rest", async () => {
  const el = paneFor(mixed(300), { width: 390, height: 844 });
  let hand = true;
  const l = await openedAtEnd(el, { estimate: 120, idleMs: 30, hand: () => hand });
  for (let i = 0; i < 60; i++) {
    el.scrollBy(-400);
    l.v.scrolled();
    await settle(2);
  }
  await settle();
  assert.ok(l.v.span().start > 0, `turns above the range: ${J(l.v.span())}`);
  assert.notEqual(l.v.bias(), 0, "the spacer took something up");
  hand = false;
  // Frames run by hand: the wait's end, the scroll and the look come in the order a stalled main thread has them.
  const frames = [];
  const raf = globalThis.requestAnimationFrame;
  const caf = globalThis.cancelAnimationFrame;
  globalThis.requestAnimationFrame = (f) => frames.push(f);
  globalThis.cancelAnimationFrame = () => {};
  const runFrames = () => {
    for (let n = 0; frames.length && n < 50; n++) {
      frames.shift()();
      solid.flush();
    }
  };
  try {
    const writes = el.writes;
    // 1. The wait runs out (the give-back asked for), then the fling's scroll moves the page before its event is heard:
    //    the look finds the scroll moved since, and gives nothing back.
    l.v.scrolled();
    runFrames();
    await new Promise((r) => setTimeout(r, 60));
    assert.ok(frames.length > 0, "the give-back asked for a look");
    el.scrollBy(-240);
    runFrames();
    assert.equal(el.writes, writes, `nothing written with the scroll moved since the wait ran out: ${J(el.log.slice(writes))}`);
    assert.notEqual(l.v.bias(), 0, "nothing given back");
    // 2. The wait runs out again, then the late scroll event comes before the look: the scroll is heard, and the look
    //    that follows gives nothing back either.
    await new Promise((r) => setTimeout(r, 60));
    el.scrollBy(-240);
    l.v.scrolled();
    runFrames();
    assert.equal(el.writes, writes, `nothing written with a scroll heard since the wait ran out: ${J(el.log.slice(writes))}`);
    assert.notEqual(l.v.bias(), 0, "still nothing given back");
  } finally {
    globalThis.requestAnimationFrame = raf;
    globalThis.cancelAnimationFrame = caf;
  }
  // 3. Still at last: given back, once, the turn read in place.
  const k = el.read();
  const was = el.at(k);
  const writes = el.writes;
  await new Promise((r) => setTimeout(r, 120));
  await settle();
  assert.equal(l.v.bias(), 0, "given back once still");
  assert.equal(el.writes, writes + 1, "with one write");
  assert.ok(Math.abs(el.at(k) - was) <= 1, `the turn read held: ${el.at(k) - was}`);
  l.dispose();
});

for (const sc of SCREENS)
  test(`a fling up through turns a fraction of a pixel tall past whole ones (${sc.name}): the spacer's whole pixels take it up, never a write while turns are above the range`, async () => {
    // Every turn 0.5px past a whole height at 800 wide (more fractions narrower): each move above the turn read leaves
    // a fraction the spacer, drawn in whole pixels, cannot take up exactly.
    const turns = mixed(300).map((t) => ({ ...t, h: t.h + 0.5, exact: true }));
    const el = paneFor(turns, { width: sc.width, height: sc.height });
    const l = await openedAtEnd(el, { estimateItem: estimator(el) });
    assert.ok(l.v.span().start > 100, `only the end drawn: ${J(l.v.span())}`);
    let writesAbove = 0;
    let firstAbove = null;
    let fractions = 0;
    for (let i = 0; i < 20000 && el.scrollTop > 0; i++) {
      const k = el.middle();
      const was = el.at(k);
      const before = el.scrollTop;
      const w0 = el.writes;
      const start0 = l.v.span().start;
      el.scrollBy(-170);
      const by = before - el.scrollTop;
      l.v.scrolled();
      await settle(2);
      if (start0 > 0 && l.v.span().start > 0 && el.writes > w0) {
        writesAbove += el.writes - w0;
        firstAbove ??= { frame: i, writes: el.log.slice(w0), top: el.scrollTop };
      }
      if (!Number.isInteger(l.v.bias())) fractions++;
      assert.notEqual(el.at(k), undefined, `frame ${i}: the turn read is still drawn: ${k}`);
      assert.ok(Math.abs(el.at(k) - (was + by)) <= 1, `frame ${i}: ${k} moved ${el.at(k) - was}, the scroll ${by} (span ${J(l.v.span())}, bias ${l.v.bias()})`);
    }
    assert.ok(fractions > 0, "fractions of a pixel were taken up on the way");
    assert.equal(writesAbove, 0, `the scroll never written while turns were above the range: ${J(firstAbove)}`);
    await settle();
    assert.equal(l.v.span().start, 0);
    assert.equal(el.scrollTop, 0);
    assert.ok(Math.abs(el.at("t0")) < 1, `the first turn at the very top: ${el.at("t0")}`);
    l.dispose();
  });

test("a pane resized a pixel at a time asks the turns' estimates again only once it crossed a 16px step; the turn read holds", async () => {
  const el = paneFor(mixed(300), { width: 800, height: 900 });
  let asked = 0;
  const widths = new Set();
  const est = estimator(el);
  const l = await openedAtEnd(el, { estimateItem: (item, w) => (asked++, widths.add(w), est(item)) });
  for (let i = 0; i < 20; i++) {
    el.scrollBy(-400);
    l.v.scrolled();
    await settle(2);
  }
  await settle();
  assert.ok(l.v.span().start > 0, `turns above the range: ${J(l.v.span())}`);
  const k = el.read();
  const was = el.at(k);
  const before = asked;
  // 801 to 807: the same step as 800.
  for (let w = 801; w <= 807; w++) {
    el.clientWidth = w;
    l.v.scrolled();
    await settle();
    assert.ok(el.at(k) !== undefined && Math.abs(el.at(k) - was) <= 1, `${w} wide: the turn read held: ${el.at(k) - was}`);
  }
  assert.equal(asked, before, `not asked again within a step: ${asked - before} more`);
  assert.deepEqual([...widths].filter((w) => w % 16 !== 0), [], `asked only at whole steps: ${J([...widths])}`);
  // 840: another step, asked again.
  el.clientWidth = 840;
  l.v.scrolled();
  await settle();
  assert.ok(asked > before, "asked again at another step");
  // 840 rounds to the 848 step (840 / 16 = 52.5): asked there, never at 840 itself.
  assert.ok(widths.has(848) && !widths.has(840), `at the step it is in: ${J([...widths])}`);
  assert.ok(el.at(k) !== undefined && Math.abs(el.at(k) - was) <= 1, `840 wide: the turn read held: ${el.at(k) - was}`);
  l.dispose();
});

test("no turn drawn on the page for a moment as the end is let go of: the screen is found among the turns less what the spacer took up", async () => {
  const el = paneFor(mixed(300), { width: 800, height: 900 });
  // Every turn guessed far taller than it is: the spacer takes up a great deal (what the turns drawn above came short of).
  const l = await openedAtEnd(el, { estimate: 2000 });
  for (let i = 0; i < 30; i++) {
    el.scrollBy(-400);
    l.v.scrolled();
    await settle(2);
  }
  await settle();
  assert.ok(l.v.span().start > 0, `turns above the range: ${J(l.v.span())}`);
  assert.ok(l.v.bias() > 2000, `the spacer took up a great deal: ${l.v.bias()}`);
  const was = l.v.span();
  el.blank = true;
  l.v.capture();
  solid.flush();
  const now = l.v.span();
  el.blank = false;
  assert.deepEqual({ start: now.start, end: now.end }, { start: was.start, end: was.end }, `the range found where the screen is: ${J({ was, now, bias: l.v.bias() })}`);
  const k = el.read();
  const at = el.at(k);
  const writes = el.writes;
  l.v.scrolled();
  await settle();
  assert.equal(el.writes, writes, "nothing written once drawn");
  assert.ok(Math.abs(el.at(k) - at) <= 1, `the turn read held: ${el.at(k) - at}`);
  l.dispose();
});

test("let go of the end on a short pane (390x300: a phone on its side, a keyboard up), the turn just above the end range guessed 480 taller than it is: a fling off the end never writes the scroll while turns are above the range, and the turn read moves by the scroll alone", async () => {
  const W = 390;
  const H = 300;
  // Short turns (about 100 tall at this width): the range held at the end starts within one of its own edge, so the
  // first turn drawn above once it is let go of comes as soon as the screen is the end's slack from the end.
  const turns = () => Array.from({ length: 300 }, (_, i) => ({ k: `t${i}`, h: 50 }));
  const open = async (el, opts) => {
    const l = await listOn(el, opts);
    for (let i = 0; i < 6; i++) {
      el.scrollTop = el.scrollHeight;
      l.v.scrolled();
      await settle();
    }
    return l;
  };
  // Where the range held at the end starts: the same with any turn above it guessed otherwise (it is found from the end).
  const probe = paneFor(turns(), { width: W, height: H });
  const p = await open(probe, { estimateItem: estimator(probe) });
  const first = p.v.span().start;
  p.dispose();
  assert.ok(first > 1, `turns above the range held at the end: ${first}`);
  const el = paneFor(turns(), { width: W, height: H });
  const est = estimator(el);
  // The first turn drawn above once the end is let go of: its estimate far taller than it comes out (more than a short
  // screen: drawn as the end is a screen away, it takes more off the page than is below the screen).
  const tall = `t${first - 1}`;
  const l = await open(el, { estimateItem: (item, w) => est(item, w) + (item.k === tall ? 480 : 0) });
  assert.equal(l.v.span().start, first, `the same range held at the end: ${J(l.v.span())}`);
  let writesAbove = 0;
  let firstAbove = null;
  let drew = false;
  for (let i = 0; i < 40; i++) {
    const k = el.middle();
    const was = el.at(k);
    const before = el.scrollTop;
    const w0 = el.writes;
    const start0 = l.v.span().start;
    // A fling straight off the end: let go of on its first frame.
    el.scrollBy(-120);
    if (i === 0) l.end.set(false);
    const by = before - el.scrollTop;
    l.v.scrolled();
    await settle(2);
    if (start0 > 0 && l.v.span().start > 0 && el.writes > w0) {
      writesAbove += el.writes - w0;
      firstAbove ??= { frame: i, writes: el.log.slice(w0), top: el.scrollTop };
    }
    drew ||= el.at(tall) !== undefined;
    assert.notEqual(el.at(k), undefined, `frame ${i}: the turn read is still drawn: ${k}`);
    assert.ok(Math.abs(el.at(k) - (was + by)) <= 1, `frame ${i}: ${k} moved ${el.at(k) - was}, the scroll ${by} (span ${J(l.v.span())}, bias ${l.v.bias()}, writes ${J(el.log.slice(w0))})`);
  }
  assert.ok(drew, `the turn guessed tall was drawn on the way: ${J(l.v.span())}`);
  assert.equal(writesAbove, 0, `the scroll never written while turns were above the range: ${J(firstAbove)}`);
  l.dispose();
});

test("older history read in a page at a time while turns are above the range (asked ahead of the window's top): the room made for it takes each page up, never a write while turns are above the range, and the first turn arrives with nothing above it", async () => {
  const H = 800;
  const all = mixed(600);
  const PAGE = 150;
  let held = 2 * PAGE;
  const el = paneFor(all.slice(-held), { width: 800, height: H });
  // As the thread says it: the older history still to read in, as a share of what is held.
  const older = () => (all.length - held) / held;
  const est = estimator(el);
  const l = await openedAtEnd(el, { estimateItem: (item) => est(item), older });
  const r0 = l.v.reserve();
  assert.ok(r0 > 0, `room made for older history while following the end: ${J({ reserve: r0, span: l.v.span() })}`);
  let writesAbove = 0;
  let firstAbove = null;
  let pages = 0;
  let rested = false;
  for (let i = 0; i < 20000 && el.scrollTop > 0; i++) {
    // Asked for ahead of the window's top (autoMore.ts): read in at once, between two frames of the fling.
    if (held < all.length && l.v.span().start > 0 && l.v.span().above < 4 * H) {
      const k = el.middle();
      const was = el.at(k);
      const w0 = el.writes;
      held = Math.min(all.length, held + PAGE);
      l.put(all.slice(-held));
      pages++;
      assert.equal(el.writes, w0, `page ${pages} read in: no write (${J({ span: l.v.span(), bias: l.v.bias(), reserve: l.v.reserve(), log: el.log.slice(w0) })})`);
      assert.ok(Math.abs(el.at(k) - was) <= 1, `page ${pages} read in: the turn read held: ${el.at(k) - was}`);
      if (pages === 1) {
        // Stopped there a moment: what the first page took of the room is made again, by one write, the turn read still.
        await settle(2);
        const k1 = el.middle();
        const y1 = el.at(k1);
        const w1 = el.writes;
        l.v.rested();
        await settle();
        assert.ok(el.writes <= w1 + 1, `one write at most at rest: ${J(el.log.slice(w1))}`);
        assert.equal(l.v.bias(), 0, "what the spacer took up given back");
        assert.ok(l.v.reserve() > 0, "room still made for the older history left");
        assert.ok(Math.abs(el.at(k1) - y1) <= 1, `the turn read held at rest: ${el.at(k1) - y1}`);
        rested = true;
      }
    }
    const k = el.middle();
    const was = el.at(k);
    const before = el.scrollTop;
    const w0 = el.writes;
    const start0 = l.v.span().start;
    el.scrollBy(-240);
    const by = before - el.scrollTop;
    l.v.scrolled();
    await settle(2);
    if (start0 > 0 && l.v.span().start > 0 && el.writes > w0) {
      writesAbove += el.writes - w0;
      firstAbove ??= { frame: i, pages, writes: el.log.slice(w0), top: el.scrollTop };
    }
    assert.notEqual(el.at(k), undefined, `frame ${i}: the turn read is still drawn: ${k}`);
    assert.ok(Math.abs(el.at(k) - (was + by)) <= 1, `frame ${i}: ${k} moved ${el.at(k) - was}, the scroll ${by} (span ${J(l.v.span())}, bias ${l.v.bias()}, reserve ${l.v.reserve()})`);
  }
  assert.ok(rested, "stopped once on the way");
  assert.equal(pages, Math.ceil((all.length - 2 * PAGE) / PAGE), `every older page read in on the way: ${pages}`);
  assert.equal(writesAbove, 0, `the scroll never written while turns were above the range: ${J(firstAbove)}`);
  await settle();
  assert.equal(l.v.span().start, 0);
  assert.equal(el.scrollTop, 0);
  assert.equal(el.at("t0"), 0, "the first turn at the very top: no blank above it");
  assert.equal(l.v.bias(), 0);
  assert.equal(l.v.reserve(), 0, "no room left above the first turn");
  l.dispose();
});

test("a short pane (844x390) flung up through the window's top, all older history read in and a rest on the way, its opening turns drawn taller than estimated: the room kept at rest takes them up, never a write while turns are above the range", async () => {
  // waves/active #46205: a rest on the way up after the last page was read in gave back all the room the spacer held
  // (none wanted for older history); the thread's opening turns, taller than their estimates, were then drawn with too
  // little spacer above them to take that up, and the scroll was written mid-fling with the spacer still drawn.
  const H = 390;
  const W = 844;
  const PAGE = 75;
  const base = mixed(300);
  // As the turns' estimates read them (what each holds); the first four come out half as tall again as that says.
  const said = new Map(base.map((t) => [t.k, t.h]));
  const all = base.map((t, i) => (i < 4 ? { ...t, h: Math.round(t.h * 1.5) } : t));
  let held = 2 * PAGE;
  const el = paneFor(all.slice(-held), { width: W, height: H });
  const older = () => (all.length - held) / held;
  const l = await openedAtEnd(el, { estimateItem: (item) => Math.round(Math.round(said.get(item.k) * (800 / el.clientWidth)) * 1.08), older });
  assert.ok(l.v.reserve() > 0, `room made for older history while following the end: ${l.v.reserve()}`);
  let writesAbove = 0;
  let firstAbove = null;
  let rested = null;
  for (let i = 0; i < 20000 && el.scrollTop > 0; i++) {
    // Older pages asked for ahead of the window's top (autoMore.ts), read in between two frames of the fling.
    if (held < all.length && l.v.span().start > 0 && l.v.span().above < Math.max(3000, 4 * H)) {
      const w0 = el.writes;
      held = Math.min(all.length, held + PAGE);
      l.put(all.slice(-held));
      assert.equal(el.writes, w0, `a page read in: no write (${J({ held, span: l.v.span(), bias: l.v.bias(), reserve: l.v.reserve() })})`);
    }
    // Every older page read in, a few screens from the window's top (turns still above the range, their estimates' error
    // there too little to take the opening turns up): the fling stops a moment and the scroll rests.
    if (!rested && held === all.length && l.v.span().start > 0 && l.v.span().above < 2600 && l.v.span().above > 3 * H) {
      await settle(2);
      const k = el.middle();
      const y = el.at(k);
      const w1 = el.writes;
      l.v.rested();
      await settle();
      assert.ok(el.writes <= w1 + 1, `one write at most at rest: ${J(el.log.slice(w1))}`);
      assert.equal(l.v.bias(), 0, "what the spacer took up given back");
      assert.ok(Math.abs(el.at(k) - y) <= 1, `the turn read held at rest: ${el.at(k) - y}`);
      rested = { reserve: l.v.reserve(), span: l.v.span() };
    }
    const k = el.middle();
    const was = el.at(k);
    const before = el.scrollTop;
    const w0 = el.writes;
    const start0 = l.v.span().start;
    el.scrollBy(-160);
    const by = before - el.scrollTop;
    l.v.scrolled();
    await settle(2);
    if (start0 > 0 && l.v.span().start > 0 && el.writes > w0) {
      writesAbove += el.writes - w0;
      firstAbove ??= { frame: i, rested, writes: el.log.slice(w0).map(({ span, ...w }) => ({ ...w, span: span && { start: span.start, spacer: span.spacer } })), top: el.scrollTop };
    }
    assert.ok(Math.abs(el.at(k) - (was + by)) <= 1, `frame ${i}: ${k} moved ${el.at(k) - was}, the scroll ${by} (span ${J(l.v.span())}, bias ${l.v.bias()}, reserve ${l.v.reserve()})`);
  }
  assert.ok(rested, "stopped once on the way, every older page read in");
  assert.equal(writesAbove, 0, `the scroll never written while turns were above the range: ${J(firstAbove)}`);
  // What took them up: the room the spacer held, kept at rest though none was wanted for older history.
  assert.ok(rested.reserve > 0, `room kept spare above with turns above the range at rest: ${J(rested)}`);
  await settle();
  assert.equal(l.v.span().start, 0);
  assert.equal(el.scrollTop, 0);
  assert.equal(el.at("t0"), 0, "the first turn at the very top: no blank above it");
  assert.equal(l.v.reserve(), 0, "no room left above the first turn");
  l.dispose();
});

// waves/reviews #54222 P2-1: near the window's top, `reserveWant` says no room for older history whether there is none
// left or some still unread. Taken for the first, a rest there made a screen's room, heard its own write, and the next
// rest made all of it (79,000px), dropped again by one write as the first turn was drawn: every time, mid-scroll.
for (const sc of [
  { name: "older history still unread", older: () => 3 },
  { name: "all history read in", older: () => 0 },
]) {
  test(`every turn measured, at rest near the window's top with a turn above grown 40px (${sc.name}): one write of 40 at rest, no room made, and none as the first turn is crossed`, async () => {
    const all = mixed(120);
    const el = paneFor(all, { width: 800, height: 800 });
    // As the thread hears its own writes: each one's scroll event comes after it, and starts the wait for rest again.
    let l;
    l = await openedAtEnd(el, { estimateItem: estimator(el), older: sc.older, idleMs: 60, onAdjust: () => void setTimeout(() => l?.v.scrolled(), 0) });
    const scroll = async (d) => {
      el.scrollBy(d);
      l.v.scrolled();
      await settle(2);
    };
    const rest = async () => {
      // Several waits long: a rest that asks for another (its write heard as a scroll) has had it too.
      await new Promise((r) => setTimeout(r, 400));
      await settle();
    };
    // Up to the first turn once: every turn is measured on the way, and no room is left in the spacer.
    for (let i = 0; i < 2000 && el.scrollTop > 0; i++) await scroll(-400);
    await rest();
    assert.deepEqual([el.scrollTop, l.v.span().start, l.v.reserve(), l.v.bias()], [0, 0, 0, 0], "at the first turn, no spacer and nothing held in it");
    for (let round = 1; round <= 3; round++) {
      const at = `round ${round}`;
      // Down far enough for the first turn to be let go of at rest, then back up to just short of it being drawn again
      // (1,800 drawn beyond the screen here), in one move: flung there, it would be drawn ahead of the screen.
      while (el.scrollTop < 5000) await scroll(200);
      await rest();
      await scroll(2300 - el.scrollTop);
      await rest();
      assert.ok(l.v.span().start > 0 && l.v.span().above < 1000, `${at}: a turn or two above the range, near the window's top: ${J(l.v.span())}`);
      assert.equal(l.v.reserve(), 0, `${at}: no room held before`);
      // A turn drawn above the screen grows 40px (a picture loaded): the spacer takes it up, nothing is written.
      const k = el.read();
      const y = el.at(k);
      const grown = l.v.span().start;
      assert.ok(el.at(all[grown].k) + all[grown].h < 0, `${at}: the turn that grows is wholly above the screen`);
      el.turns = el.turns.map((t, i) => (i === grown ? { ...t, h: t.h + 40 } : t));
      const w0 = el.writes;
      l.v.resized();
      await settle(2);
      assert.equal(el.writes, w0, `${at}: grown, the spacer takes it up: ${J(el.log.slice(w0))}`);
      const h0 = el.scrollHeight;
      await rest();
      const atRest = el.log.slice(w0).map((w) => Math.round(w.to - w.from));
      assert.deepEqual(atRest, [40], `${at}: given back at rest by one write of what it grew: ${J({ atRest, page: [h0, el.scrollHeight], reserve: l.v.reserve() })}`);
      assert.equal(l.v.reserve(), 0, `${at}: no room made: ${l.v.reserve()}`);
      assert.ok(el.scrollHeight - h0 <= 41, `${at}: the page no taller than what grew: ${h0} -> ${el.scrollHeight}`);
      assert.ok(Math.abs(el.at(k) - y) <= 1, `${at}: the turn read held: ${el.at(k) - y}`);
      // On up across the first turn.
      const w1 = el.writes;
      while (el.scrollTop > 0) {
        const m = el.middle();
        const was = el.at(m);
        const before = el.scrollTop;
        el.scrollBy(-80);
        const by = before - el.scrollTop;
        l.v.scrolled();
        await settle(2);
        assert.ok(Math.abs(el.at(m) - (was + by)) <= 1, `${at}: ${m} moved ${el.at(m) - was}, the scroll ${by}`);
      }
      await rest();
      assert.deepEqual(el.log.slice(w1).map((w) => Math.round(w.to - w.from)), [], `${at}: no write as the first turn is crossed`);
      assert.deepEqual([l.v.span().start, el.at("t0")], [0, 0], `${at}: the first turn at the very top`);
    }
    l.dispose();
  });
}

test("the screen jumped into the room made for older history (a scrollbar's track clicked): the window's top put on screen by one write, never the thread's end", async () => {
  const all = mixed(600);
  const held = 300;
  const el = paneFor(all.slice(-held), { width: 800, height: 900 });
  const l = await openedAtEnd(el, { estimateItem: estimator(el), older: () => (all.length - held) / held });
  const room = l.v.reserve();
  assert.ok(room > 0, `room made for older history: ${room}`);
  // A third of the way down the page: inside the room, above every turn held.
  const to = Math.round(el.scrollHeight * 0.3);
  assert.ok(to < room, `the jump lands in the room: ${J({ to, room })}`);
  el.scrollBy(to - el.scrollTop);
  l.v.scrolled();
  await settle();
  const end = el.scrollHeight - el.clientHeight;
  assert.ok(el.scrollTop < end - el.clientHeight, `never put at the thread's end: ${J({ top: el.scrollTop, end, span: l.v.span() })}`);
  assert.equal(el.scrollTop, 0, "the window's top on screen");
  assert.equal(l.v.span().start, 0, "its first turn drawn");
  assert.equal(el.at(all[all.length - held].k), 0, "the window's first turn at the very top: no blank above it");
  assert.equal(l.v.reserve(), 0);
  // And it stays there at rest.
  const writes = el.writes;
  l.v.rested();
  await settle();
  assert.equal(el.writes, writes, "nothing more written at rest");
  assert.equal(el.scrollTop, 0);
  l.dispose();
});

test("the room made for older history is bounded by the window: four times what is held at most (x1.25), and 80,000px at most", async () => {
  const el = paneFor(mixed(300), { width: 800, height: 900 });
  // Ten times as much older history as held.
  const l = await listOn(el, { estimateItem: estimator(el), older: () => 10 });
  for (let i = 0; i < 6; i++) {
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle();
  }
  const room = l.v.reserve();
  const turns = el.scrollHeight - room;
  assert.ok(room > 0, "room made");
  assert.ok(room <= 80_000, `at most 80,000px: ${room}`);
  assert.ok(room <= turns * 4 * 1.25 + 1, `at most four times the window (x1.25): ${J({ room, turns })}`);
  l.dispose();
});

test("a short window (about 4,000px) followed at its end still gets room for older history: a page asked ahead and read in as the reader flings up is taken up with no write while turns are above the range", async () => {
  const older = short(80).map((t, i) => ({ ...t, k: `o${i}` }));
  const window0 = short(80);
  let held = window0.length;
  const el = paneFor(window0, { width: 800, height: 800 });
  // Every turn known 50 tall from the start: the window is short from the first look on.
  const l = await listOn(el, { estimate: 50, older: () => (held === window0.length ? older.length / held : 0) });
  for (let i = 0; i < 6; i++) {
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle();
  }
  assert.ok(l.v.span().start > 0, `turns above the end range: ${J(l.v.span())}`);
  assert.ok(l.v.reserve() > 0, `room made while following, the window short: ${J({ reserve: l.v.reserve(), span: l.v.span() })}`);
  let writesAbove = 0;
  let firstAbove = null;
  for (let i = 0; i < 2000 && el.scrollTop > 0; i++) {
    const w0 = el.writes;
    const start0 = l.v.span().start;
    el.scrollBy(-100);
    if (i === 0) l.end.set(false);
    l.v.scrolled();
    await settle(2);
    // The page asked ahead of the window's top comes in two frames into the fling.
    if (i === 2) {
      const k = el.middle();
      const was = el.at(k);
      held += older.length;
      l.put([...older, ...window0]);
      assert.ok(Math.abs(el.at(k) - was) <= 1, `the page read in: the turn read held: ${el.at(k) - was}`);
    }
    if (start0 > 0 && l.v.span().start > 0 && el.writes > w0) {
      writesAbove += el.writes - w0;
      firstAbove ??= { frame: i, writes: el.log.slice(w0), span: l.v.span(), bias: l.v.bias(), reserve: l.v.reserve() };
    }
  }
  assert.equal(writesAbove, 0, `the scroll never written while turns were above the range: ${J(firstAbove)}`);
  await settle();
  assert.equal(l.v.span().start, 0);
  assert.equal(el.at("o0"), 0, "the first turn at the very top");
  l.dispose();
});

test("the room made for older history is held to four times the window (x1.25), short of the 80,000px most: a 10,000px window with ten times its history", async () => {
  const el = paneFor(short(200), { width: 800, height: 800 });
  const l = await listOn(el, { estimate: 50, older: () => 10 });
  for (let i = 0; i < 6; i++) {
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle();
  }
  const room = l.v.reserve();
  const turns = el.scrollHeight - room;
  assert.ok(turns > 9_000 && turns < 11_000, `a window about 10,000px tall: ${turns}`);
  assert.ok(room < 80_000, `short of the most: ${room}`);
  assert.ok(room > turns * 4.5 && room <= turns * 5 * 1.01, `four times the window (x1.25), not the share of ten nor twice: ${J({ room, turns, times: room / turns })}`);
  l.dispose();
});

test("a short window followed at its end, its first turn drawn as the pane grows (a keyboard put away), then let go of with nothing held: not written, still at its end", async () => {
  const el = paneFor(short(80), { width: 800, height: 800 });
  // Every turn known 50 tall: a 4,000px window, with as much older history again.
  const l = await listOn(el, { estimate: 50, older: () => 1 });
  for (let i = 0; i < 6; i++) {
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle();
  }
  assert.ok(l.v.span().start > 0, `turns above the end range: ${J(l.v.span())}`);
  assert.ok(l.v.reserve() > 0, `room made while following: ${l.v.reserve()}`);
  // The pane grows while following: the end range reaches the window's top, the first turn drawn.
  el.clientHeight = 2_100;
  for (let i = 0; i < 4; i++) {
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle();
  }
  assert.equal(l.v.span().start, 0, `the first turn drawn while following: ${J(l.v.span())}`);
  const end = el.scrollHeight - el.clientHeight;
  assert.ok(end > 1_000 && Math.abs(el.scrollTop - end) <= 1, `at the end, the window still taller than the pane: ${J({ top: el.scrollTop, end })}`);
  // Let go of the end by the app (a row opened in place, a card shown) with no capture: the next resize watch looks.
  const writes = el.writes;
  l.end.set(false);
  l.v.resized();
  await settle();
  assert.equal(el.writes, writes, `nothing written: ${J(el.log.slice(writes))}`);
  assert.ok(Math.abs(el.scrollTop - end) <= 1, `still at the end, never the window's top: ${J({ top: el.scrollTop, end })}`);
  assert.equal(l.v.reserve(), 0, "no room held with the first turn drawn");
  l.dispose();
});

// --- A long thread live at its end (wave thread-scroll-anchor-stability): the follow (thread/follow.ts) as Thread.tsx
// drives it, its baseline kept with the list's own writes, the spacers drawn shorter, a rubber band; and the window's
// oldest turns let go of under a reader scrolled up ------------------------------------------------------------------

const { createThreadFollow, SCROLL_REST_MS } = await load("thread/follow", {
  "solid-js": `import { onCleanup } from ${J(SOLID)};`,
  "../shell/scrollPassThrough": "const isPassedThroughWheel = () => false;",
});

/** A thread's scroller for the follow alone: `bounce` lets the scroll be read past either end (a WebKit rubber band). */
function scrollerFor({ height = 2000, view = 800, top = height - view } = {}) {
  let raw = top;
  const el = { clientHeight: view, scrollHeight: height, bounce: false, isConnected: true };
  const clamp = (v) => Math.max(0, Math.min(v, el.scrollHeight - el.clientHeight));
  Object.defineProperty(el, "scrollTop", {
    configurable: true,
    get: () => (el.bounce ? raw : (raw = clamp(raw))),
    set: (v) => (raw = el.bounce ? v : clamp(v)),
  });
  return el;
}

/** The follow over `el`, opened a while ago (its opening hold over), told nothing of a list. */
function followOn(el, list = { capture() {}, scrolled() {}, resized() {} }) {
  let f;
  const dispose = solid.createRoot((d) => {
    f = createThreadFollow({ scroller: () => el, list: () => list });
    return d;
  });
  live.add(dispose);
  f.opened(0);
  return { f, dispose: () => live.delete(dispose) && dispose() };
}

/** The reader's hand on it just now (a finger resting, a touch that says no way): `own()`, not going up. */
const hand = (f) => {
  f.intent = performance.now();
  f.upAt = -Infinity;
};

test("the list's own write at the end is read with the height it was worked out from: turns shorter after it clamp the scroll, never a scroll up of the reader's", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  f.onScroll();
  assert.equal(f.stuck, true);
  hand(f);
  // A reply grew 300 below; the list put the screen at the end itself (virtual.ts `go`), telling where and from what.
  el.scrollHeight = 2300;
  el.scrollTop = 1500;
  f.noteTop(1500, 2300, 800);
  // A turn shorter for a moment: the end clamps the scroll back up, and its scroll is heard.
  el.scrollHeight = 2000;
  f.onScroll();
  assert.equal(f.stuck, true, "still held at its end: the clamp is the page's");
  dispose();
});

test("the list's own write told with no heights: the follow reads them itself, and a clamp after it is no scroll up", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  f.onScroll();
  hand(f);
  el.scrollHeight = 2300;
  el.scrollTop = 1500;
  f.noteTop(1500);
  el.scrollHeight = 2000;
  f.onScroll();
  assert.equal(f.stuck, true);
  dispose();
});

// An invariant guard, not a repro: it holds on main too (endNow's baseline there already came from the clamp it read).
test("put at the end with the scroll already there (endNow, nothing to write): the baseline is where it is, and a clamp after is no scroll up", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  f.onScroll();
  hand(f);
  // Grown and at its end by a move the follow never heard (no scroll event for it).
  el.scrollHeight = 2300;
  el.scrollTop = 1500;
  f.endNow();
  assert.equal(el.scrollTop, 1500);
  el.scrollHeight = 2000;
  f.onScroll();
  assert.equal(f.stuck, true);
  dispose();
});

// A slow page (a long reply streaming, frames of hundreds of ms): a fling coasting down runs into the end as it was last
// laid out, and more than 40 streams in below before its scroll is heard. Held at the end again all the same (thread-scroll
// keys test: the coast reaching the end at 87 short). Never so for a scroll short of that end, nor against an end as it
// stood long before (no scroll since) with much grown below since.
test("a fling down that ran into the end as last laid out holds it again, however much streamed in below that frame", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  // Let go of, well up the thread: the last scroll heard there, with the turns 2000 tall.
  el.scrollTop = 600;
  f.noteTop(600, 2000, 800);
  f.stuck = false;
  // The fling coasting down (the reader's own, `own()`), the reply grown to 2100 as last laid out (the list measured it).
  hand(f);
  f.noteMeasure(2100);
  // The scroll reaches that end (1300), and 87 more streams in before its scroll is heard.
  el.scrollHeight = 2100;
  el.scrollTop = 1300;
  el.scrollHeight = 2187;
  f.onScroll();
  assert.equal(f.stuck, true, "held at its end again: what is below came after the scroll got there");
  dispose();
});

// A page so slow (a long reply streaming under a software renderer) that a fling's scrolls come over a second apart,
// longer than the reader's input is remembered (`own`): the fling is still theirs while its scrolls come a frame apart,
// and reaching the end holds it (thread-scroll keys test at 1440x900: scrolls 1.3 s apart, the last 36 short of the end).
test("a fling down whose scrolls come further apart than input is remembered, a frame apart all the same, holds the end it reaches", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  el.scrollTop = 600;
  f.noteTop(600, 2000, 800);
  f.stuck = false;
  hand(f);
  // A scroll down of the fling, the reader's: still let go of (far from the end).
  el.scrollTop = 900;
  f.onScroll();
  assert.equal(f.stuck, false);
  // Its next scroll, the next frame, but over a second later: the reader's input forgotten by then.
  f.intent = -Infinity;
  el.scrollTop = 1200;
  f.onScroll();
  assert.equal(f.stuck, true, "the fling's own scroll ran into the end: held there again");
  dispose();
});

test("a scroll down frames after a fling of the reader's stopped, their input forgotten, is no fling of theirs: never held at the end for it", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  el.scrollTop = 600;
  f.noteTop(600, 2000, 800);
  f.stuck = false;
  hand(f);
  el.scrollTop = 900;
  f.onScroll();
  // Frames go by with no scroll (the fling over), and the input is forgotten.
  for (let i = 0; i < 6; i++) await tick();
  f.intent = -Infinity;
  // The page moves it down to the end (find in the page, a screen reader): not the reader's.
  el.scrollTop = 1200;
  f.onScroll();
  assert.equal(f.stuck, false);
  dispose();
});

// The end as last laid out only ever rises between two scrolls: a turn measured shorter for a moment (redrawn, about to
// grow back) is no end, and a scroll down that stops at it, short of the real end, is no reaching it.
test("a turn measured shorter for a moment and grown back: a fling down stopping short of the real end at that dip stays let go of", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  el.scrollTop = 600;
  f.noteTop(600, 2000, 800);
  f.stuck = false;
  hand(f);
  // Grown to 2300, measured; then measured 2100 for a moment (a turn redrawn), grown back before the next look.
  f.noteMeasure(2300);
  f.noteMeasure(2100);
  el.scrollHeight = 2300;
  // The fling stops where the dip's end was: 200 short of the real end.
  el.scrollTop = 1300;
  f.onScroll();
  assert.equal(f.stuck, false, "never held at the end (nor snapped 200 down to it) for an end that was only a moment's");
  dispose();
});

// Turned back up mid-fling: the frames counted for the fling end there, so its last scroll down is no longer the reader's
// once their input is forgotten.
test("a fling turned back up (an up key, a wheel up) is over: a scroll down after it, the reader's input forgotten, never holds the end", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  el.scrollTop = 600;
  f.noteTop(600, 2000, 800);
  f.stuck = false;
  hand(f);
  el.scrollTop = 900;
  f.onScroll();
  // Up, by the reader's own key: the fling is over.
  f.reader({ type: "keydown", key: "ArrowUp", shiftKey: false, target: null });
  // Their input forgotten, and no longer going up (as 1.2 s on): the page moves it down to the end.
  f.intent = -Infinity;
  f.upAt = -Infinity;
  el.scrollTop = 1200;
  f.onScroll();
  assert.equal(f.stuck, false, "no fling of the reader's went on after they turned it back up");
  dispose();
});

test("a fling down short of the end as last laid out, or past an end from long before with much grown since, stays let go of", async () => {
  await tick();
  for (const [what, top, laid, now] of [
    // 20 short of the end as last laid out, 87 more below since: where the reader left it.
    ["short of the end as last laid out", 1280, 2100, 2187],
    // Past the end as it stood at the last scroll (2000), long ago; 5000 grown below since, measured: no yank down to it.
    ["past an end from long before", 1250, 7000, 7000],
  ]) {
    const el = scrollerFor({ height: 2000, view: 800 });
    const { f, dispose } = followOn(el);
    el.scrollTop = 600;
    f.noteTop(600, 2000, 800);
    f.stuck = false;
    hand(f);
    f.noteMeasure(laid);
    el.scrollHeight = now;
    el.scrollTop = top;
    f.onScroll();
    assert.equal(f.stuck, false, what);
    dispose();
  }
});

test("a rubber band past the end (WebKit, iPhone and iPad) springing back is no scroll up: the thread stays held at its end", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  f.onScroll();
  hand(f);
  el.bounce = true;
  for (const top of [1230, 1262, 1240, 1214, 1203, 1200]) {
    el.scrollTop = top;
    f.onScroll();
    assert.equal(f.stuck, true, `held at its end at ${top}`);
  }
  el.bounce = false;
  // A real move up from the end, however small (a trackpad's 3px), still lets go of it.
  hand(f);
  el.scrollTop = 1197;
  f.onScroll();
  assert.equal(f.stuck, false, "a 3px scroll up lets go");
  dispose();
});

// An invariant guard, not a repro: it holds on main too (a re-stick there needs the end within 4px, so a long thread's
// top never reaches it); kept so reading the scroll clamped never makes it one.
test("a rubber band past the top springing back neither lets go of the end nor holds it again", async () => {
  await tick();
  // A short thread (20px to scroll), let go of, at its top: the spring back down to 0 is no scroll down to the end.
  const el = scrollerFor({ height: 820, view: 800, top: 0 });
  const { f, dispose } = followOn(el);
  f.onScroll();
  f.stuck = false;
  hand(f);
  el.bounce = true;
  for (const top of [-30, -18, -6, 0]) {
    el.scrollTop = top;
    f.onScroll();
    assert.equal(f.stuck, false, `not held at ${top}`);
  }
  // And held at the end, a long thread pulled past its top (flung up there) and back.
  const tall = scrollerFor({ height: 4000, view: 800, top: 3200 });
  const g = followOn(tall);
  g.f.onScroll();
  hand(g.f);
  tall.scrollTop = 0;
  g.f.onScroll();
  assert.equal(g.f.stuck, false, "flung up to the top: let go");
  tall.bounce = true;
  for (const top of [-40, -12, 0]) {
    tall.scrollTop = top;
    g.f.onScroll();
    assert.equal(g.f.stuck, false, `still let go at ${top}`);
  }
  g.dispose();
  dispose();
});

test("following the end, the spacer above drawn shorter (the window's oldest turns let go of) is told at once: the clamp before the turns grow back is no scroll up", async () => {
  const el = paneFor(mixed(240));
  const told = [];
  let f;
  let v;
  const [items, setItems] = solid.createSignal(el.turns.map((t) => ({ k: t.k })), { ownedWrite: true });
  const dispose = solid.createRoot((d) => {
    f = createThreadFollow({ scroller: () => el, list: () => v });
    v = useVirtual({ items, key: (t) => t.k, scroller: () => el, atEnd: f.atEnd, follow: f.follows, onAdjust: f.noteTop, onMeasure: (h) => (told.push(h), f.noteMeasure(h)), idleMs: Infinity });
    return d;
  });
  live.add(dispose);
  el.list = v;
  f.opened(0);
  await settle();
  for (let i = 0; i < 6; i++) {
    f.endNow();
    f.onScroll();
    v.scrolled();
    await settle();
  }
  assert.equal(f.stuck, true);
  assert.ok(v.span().start > 0, `turns above the end range: ${J(v.span())}`);
  assert.ok(el.scrollHeight - el.scrollTop - el.clientHeight <= 1, "at the end");
  const spacer = v.span().spacer;
  hand(f);
  told.length = 0;
  // The window's oldest turns let go of as a piece comes (no frame between): the spacer above drawn shorter at once.
  el.turns = el.turns.slice(10);
  setItems(el.turns.map((t) => ({ k: t.k })));
  solid.flush();
  assert.ok(v.span().spacer < spacer, `the spacer drawn shorter: ${spacer} -> ${v.span().spacer}`);
  assert.ok(told.some((h) => h < el.scrollHeight), `told before any frame: ${J(told)}`);
  // The page laid out shorter clamps the scroll; the reply grows back past where it was before the scroll is heard.
  void el.scrollTop;
  const grown = [...el.turns, ...mixed(16).map((t, i) => ({ ...t, k: `n${i}` }))];
  el.turns = grown;
  setItems(grown.map((t) => ({ k: t.k })));
  solid.flush();
  f.onScroll();
  assert.equal(f.stuck, true, "still held at its end: the clamp was the page's");
  await settle();
  f.onScroll();
  await settle();
  assert.equal(f.stuck, true);
  assert.ok(el.scrollHeight - el.scrollTop - el.clientHeight <= 1, `back at the end: ${el.scrollHeight - el.scrollTop - el.clientHeight}`);
  live.delete(dispose);
  dispose();
});

test("scrolled up near the window's top, its oldest turns let go of (`after` rose) with the turns read drawn again: the screen holds, never the window's top", async () => {
  const el = paneFor(mixed(90));
  let after = 1_000;
  const l = await openedAtEnd(el, { older: () => 1, after: () => after });
  assert.ok(l.v.reserve() > 0, `room made for older history while following: ${l.v.reserve()}`);
  // Up until the screen's top is inside t15, 600 into it (t0..t14 above it, 5040 tall).
  for (let i = 0; i < 2000; i++) {
    const at = el.at("t15");
    if (at !== undefined && at <= -560 && at >= -640) break;
    // Not drawn yet (far below it): up a screen at a time; drawn: by as much as puts the screen 600 into it.
    el.scrollBy(at === undefined ? -600 : at + 600);
    l.v.scrolled();
    await settle(2);
  }
  await settle();
  const at15 = el.at("t15");
  assert.ok(at15 !== undefined && at15 <= -560 && at15 >= -640, `the screen 600 into t15: ${at15}`);
  assert.ok(l.v.span().start > 0, `turns above the range: ${J(l.v.span())}`);
  assert.ok(l.v.reserve() + l.v.bias() !== 0, `the spacer holds room: ${J({ reserve: l.v.reserve(), bias: l.v.bias() })}`);
  const wasT19 = el.at("t19");
  assert.ok(wasT19 !== undefined, "t19 drawn below the screen");
  // The run kept to its bound: t0..t14 let go of, and the turns read (t15..t18) drawn again under other keys (their first
  // pieces gone with them). The rest keep theirs.
  after += 15;
  const rekeyed = el.turns.slice(15).map((t, i) => (i < 4 ? { ...t, k: `r${i + 15}` } : t));
  await l.setTurns(rekeyed);
  assert.ok(!el.log.some((w) => w.to === 0), `never written to the window's top: ${J(el.log.slice(-4).map((w) => ({ from: w.from, to: w.to })))}`);
  assert.ok(el.scrollTop > 0, `not at the window's top: ${el.scrollTop}`);
  const nowT19 = el.at("t19");
  assert.ok(nowT19 !== undefined && Math.abs(nowT19 - wasT19) <= 2 * BETWEEN, `what is read below holds: t19 ${wasT19} -> ${nowT19}`);
  l.dispose();
});

// --- P2-1: a turn shorter told (`onMeasure`) is read into the baseline at the next one, not kept for the next scroll --

for (const how of ["endNow", "noteTop"]) {
  test(`told of a turn shorter, then put at its end again (${how}) with no scroll heard: a scroll up after it with no input first is the reader's, never pulled back`, async () => {
    await tick();
    const el = scrollerFor({ height: 5000, view: 800 });
    const { f, dispose } = followOn(el);
    f.onScroll();
    assert.equal(f.stuck, true);
    // A spacer drawn shorter told (virtual.ts), the page come out as tall as it was: no clamp, no scroll.
    f.noteMeasure(0);
    if (how === "endNow") f.endNow();
    else f.noteTop(el.scrollTop, el.scrollHeight, el.clientHeight);
    assert.equal(el.scrollTop, 4200);
    // Find in the page, a screen reader, a wheel the compositor scrolled before its event: the scroll comes first.
    el.scrollTop = 3900;
    f.onScroll();
    assert.equal(f.stuck, false, "let go of the end");
    assert.equal(el.scrollTop, 3900, "left where it went: never put back at the end");
    dispose();
  });
}

test("following the end, a turn shorter told and the list's next look finding it at its end already (nothing to write): the follow is told where it stands, and a scroll up with no input first is the reader's", async () => {
  const el = paneFor(mixed(240));
  let f;
  let v;
  const [items] = solid.createSignal(el.turns.map((t) => ({ k: t.k })), { ownedWrite: true });
  const dispose = solid.createRoot((d) => {
    f = createThreadFollow({ scroller: () => el, list: () => v });
    v = useVirtual({ items, key: (t) => t.k, scroller: () => el, atEnd: f.atEnd, follow: f.follows, onAdjust: f.noteTop, onMeasure: f.noteMeasure, idleMs: Infinity });
    return d;
  });
  live.add(dispose);
  el.list = v;
  f.opened(0);
  await settle();
  for (let i = 0; i < 6; i++) {
    f.endNow();
    f.onScroll();
    v.scrolled();
    await settle();
  }
  const end = el.scrollHeight - el.clientHeight;
  assert.equal(f.stuck, true);
  assert.ok(Math.abs(el.scrollTop - end) <= 1, "at the end");
  // Told of a turn shorter (a spacer drawn shorter that netted out), and a look: at its end already, nothing to write.
  f.noteMeasure(0);
  const writes = el.writes;
  v.measure();
  await settle();
  assert.equal(el.writes, writes, "the look wrote nothing");
  // A scroll up that comes before any input of the reader's.
  el.scrollBy(-300);
  const up = el.scrollTop;
  f.onScroll();
  assert.equal(f.stuck, false, "let go of the end");
  v.scrolled();
  await settle();
  f.onScroll();
  assert.equal(f.stuck, false);
  assert.ok(Math.abs(el.scrollTop - up) <= 1, `left where it went: ${up} -> ${el.scrollTop}`);
  live.delete(dispose);
  dispose();
});

test("scrolled up mid-thread, the window's oldest 60 turns let go of at once (a held live view cut back): the turn read stays drawn and holds", async () => {
  const el = paneFor(mixed(300));
  let after = 5_000;
  const l = await openedAtEnd(el, { after: () => after });
  for (let i = 0; i < 12; i++) {
    el.scrollBy(-500);
    l.v.scrolled();
    await settle(2);
  }
  await settle();
  const k = el.read();
  const at = el.at(k);
  const idx = el.turns.findIndex((t) => t.k === k);
  assert.ok(idx > 100, `read well below the window's top: ${k}`);
  assert.ok(l.v.span().start > 60, `the turns let go of are all above those drawn: ${J(l.v.span())}`);
  const writes = el.writes;
  // The sync engine's cut: 60 turns' pieces gone from the front, `after` risen with them.
  after += 400;
  await l.setTurns(el.turns.slice(60));
  assert.notEqual(el.at(k), undefined, `the turn read is still drawn: ${k} (${J(l.v.span())})`);
  assert.ok(Math.abs(el.at(k) - at) <= 1, `the turn read held: ${at} -> ${el.at(k)} (${J(el.log.slice(writes).map((w) => [Math.round(w.from), Math.round(w.to)]))})`);
  l.v.rested();
  await settle();
  assert.ok(Math.abs(el.at(k) - at) <= 1, `and at rest: ${at} -> ${el.at(k)}`);
  l.dispose();
});

// --- WebKit's two passes over a `container-type: size` pane (bugs/triage #46989) ------------------------------------------
// The thread's pane is a size container (its composer is sized in `cqh`). Drawing another range (a Turn Outline jump, a
// scroll into a spacer) or another spacer height, WebKit lays the pane out twice and clamps the scroll to the page as
// the first pass has it (`el.webkit`): left there, the range is found from the clamped scroll, a turn higher each look,
// up to a blank screen. Each scene is run on a Chromium pane too: the WebKit one comes to the same place.

const UNCLAMP = /\bunclamp\b/;
/** The turn read, where it is on screen, the range, and the scroll. */
const where = (el, l) => {
  const k = el.read();
  const s = l.v.span();
  return { k, at: k === undefined ? undefined : Math.round(el.at(k)), top: Math.round(el.scrollTop), start: s.start, end: s.end };
};
/** The reader (not the list) puts the scroll at `y`: an Outline row's jump, a scrollbar's track clicked. */
const jumpTo = async (el, l, y) => {
  el.scrollBy(y - el.scrollTop);
  l.v.scrolled();
  await settle();
};
/** The top of the last turn drawn. */
const lastDrawn = (el) => {
  const n = el.querySelectorAll();
  return n[n.length - 1].offsetTop;
};

/**
 * Opened at its end, put at `from` (a share of the page's height, 0 its top), then with WebKit's clamp on (or not)
 * jumped to `to(el)`, and looked at four times more with nothing moved. What it came to, each look, and what it wrote.
 */
async function jumped(webkit, sc, from, to, overscan) {
  const el = paneFor(mixed(300), { width: sc.width, height: sc.height });
  const l = await openedAtEnd(el, { estimateItem: estimator(el), overscan });
  await jumpTo(el, l, Math.round(el.scrollHeight * from));
  el.webkit = webkit;
  el.clamps = 0;
  const w0 = el.log.length;
  const target = Math.round(to(el));
  await jumpTo(el, l, target);
  const looks = [where(el, l)];
  for (let i = 0; i < 4; i++) {
    l.v.scrolled();
    await settle();
    looks.push(where(el, l));
  }
  const out = { target, looks, at: looks[0], clamps: el.clamps, writes: el.log.slice(w0), height: el.scrollHeight, view: el.clientHeight };
  l.dispose();
  return out;
}

/** The WebKit pane comes to where the Chromium one did, holds there look after look, and a turn is on screen. */
function sameAsChromium(wk, cr, what, { clamped = true } = {}) {
  const show = J({ webkit: wk.looks, chromium: cr.at, clamps: wk.clamps, writes: wk.writes.map((w) => [Math.round(w.want), Math.round(w.to), w.by.split(" < ")[1]]) });
  if (clamped) assert.ok(wk.clamps > 0, `${what}: WebKit's clamp was met: ${show}`);
  assert.equal(cr.clamps, 0);
  assert.ok(!cr.writes.some((w) => UNCLAMP.test(w.by)), `${what}: nothing put back on Chromium: ${J(cr.writes)}`);
  for (const [i, at] of wk.looks.entries()) {
    assert.notEqual(at.k, undefined, `${what}, look ${i}: a turn on screen, never a blank pane: ${show}`);
    assert.ok(at.at < wk.view && at.at > -wk.height, `${what}, look ${i}: the turn read on screen: ${show}`);
    assert.equal(at.k, cr.at.k, `${what}, look ${i}: the turn read as on Chromium: ${show}`);
    assert.ok(Math.abs(at.at - cr.at.at) <= 1, `${what}, look ${i}: where it is on screen as on Chromium: ${show}`);
    assert.ok(Math.abs(at.top - cr.at.top) <= 1, `${what}, look ${i}: the scroll as on Chromium: ${show}`);
    assert.ok(at.start >= cr.at.start - 1, `${what}, look ${i}: the range never marches up: ${show}`);
  }
}

/**
 * Each at the overscan shipped, and at a little over a screen: with fewer turns drawn, more of them go as the range moves,
 * and the page as WebKit's first pass has it is short enough to clamp. At the one shipped it may not be; it lands and
 * holds as Chromium all the same.
 */
const DRAWN = (sc) => [undefined, Math.max(900, Math.round(sc.height * 1.25))];

for (const sc of SCREENS) {
  test(`WebKit's clamp as the range is drawn again (${sc.name}): a jump into the spacer below from the first turn, and from mid-thread, lands where Chromium does and holds, never marching up to a blank pane`, async () => {
    for (const [from, share] of [
      [0, 0.6],
      [0.3, 0.85],
    ]) {
      const to = (el) => el.scrollHeight * share;
      for (const overscan of DRAWN(sc)) {
        const cr = await jumped(false, sc, from, to, overscan);
        const wk = await jumped(true, sc, from, to, overscan);
        sameAsChromium(wk, cr, `from ${from} to ${share}`, { clamped: overscan !== undefined });
        assert.ok(Math.abs(wk.at.top - wk.target) <= sc.height, `${J({ from, share })}: the screen where it was put: ${J({ target: wk.target, at: wk.at })}`);
      }
    }
  });

  test(`WebKit's clamp with a turn held across the top (${sc.name}): one drawn before and after the jump, and the last turn drawn, the range moving on past it`, async () => {
    // Halfway to the last turn drawn: a turn drawn before the jump across the top, still drawn after it (on a phone's
    // short screen the range may move too little for the page to clamp: it lands as on Chromium all the same).
    const half = (el) => el.scrollTop + (lastDrawn(el) - el.scrollTop) / 2;
    // Just inside the last turn drawn: the range moves on below it, every turn above let go of.
    const edge = (el) => lastDrawn(el) + 10;
    for (const [what, to, clamped] of [
      ["halfway to the last turn drawn", half, sc.name !== "phone"],
      ["into the last turn drawn", edge, true],
    ]) {
      for (const overscan of DRAWN(sc)) {
        const cr = await jumped(false, sc, 0.3, to, overscan);
        const wk = await jumped(true, sc, 0.3, to, overscan);
        assert.equal(wk.target, cr.target, `${what}: the same jump`);
        sameAsChromium(wk, cr, what, { clamped: clamped && overscan !== undefined });
      }
    }
  });
}

test("WebKit's clamp where the page did get shorter (turns below drawn shorter than held): never written past where the page now ends, and nothing put back on Chromium", async () => {
  const run = async (webkit) => {
    const el = paneFor(mixed(300), { width: 800, height: 900 });
    const l = await openedAtEnd(el, { estimateItem: estimator(el) });
    await jumpTo(el, l, 0);
    // The last 40 turns are shorter now than when they were measured: the spacer below holds more than they come to.
    for (const t of el.turns.slice(-40)) t.h = 60;
    el.webkit = webkit;
    el.clamps = 0;
    const w0 = el.log.length;
    const held = el.scrollHeight;
    const target = held - el.clientHeight;
    await jumpTo(el, l, target);
    l.v.rested();
    await settle();
    const out = { el, l, at: where(el, l), target, held, writes: el.log.slice(w0) };
    return out;
  };
  const cr = await run(false);
  const wk = await run(true);
  for (const [name, r] of [
    ["chromium", cr],
    ["webkit", wk],
  ]) {
    const end = r.el.scrollHeight - r.el.clientHeight;
    assert.ok(r.el.scrollHeight < r.held - 1000, `${name}: the page did get shorter: ${J({ held: r.held, now: r.el.scrollHeight })}`);
    assert.ok(r.at.top < r.target, `${name}: the scroll above where it was put (the end came up past it)`);
    assert.ok(Math.abs(r.el.scrollTop - end) <= 1, `${name}: at the page's end: ${J({ top: r.el.scrollTop, end })}`);
    assert.equal(r.at.k !== undefined, true, `${name}: a turn on screen`);
    for (const w of r.writes.filter((x) => UNCLAMP.test(x.by))) assert.ok(w.want <= w.max + 0.5, `${name}: put back no further than the page's end: ${J(w)}`);
    r.l.dispose();
  }
  assert.equal(cr.writes.filter((w) => UNCLAMP.test(w.by)).length, 0, `nothing put back on Chromium: ${J(cr.writes)}`);
  assert.deepEqual(wk.at, cr.at, "WebKit ends where Chromium does");
});

test("WebKit's clamp as a turn above the screen redrawn taller is taken up by the spacer (apply): the turn read held, the scroll put back, and so at rest", async () => {
  const run = async (webkit) => {
    const el = paneFor(mixed(240));
    const l = await openedAtEnd(el);
    for (let i = 0; i < 40; i++) {
      el.scrollBy(-200);
      l.v.scrolled();
      await settle();
    }
    const k = el.read();
    const was = el.at(k);
    // A turn drawn wholly above the screen grows by 300 (its code highlighted): told by the thread's resize watch, the
    // spacer drawn that much shorter (`apply`), which WebKit lays out in two passes.
    const above = el.querySelectorAll().filter((n) => n.offsetTop + n.offsetHeight < el.scrollTop - 50).at(-1);
    assert.ok(above, "a turn is drawn above the screen");
    el.webkit = webkit;
    el.clamps = 0;
    const w0 = el.log.length;
    el.turns.find((t) => t.k === above.dataset.k).h += 300;
    l.v.resized();
    const taken = el.at(k) - was;
    await settle();
    const measured = el.at(k) - was;
    l.v.rested();
    await settle();
    const out = { k, taken, measured, rest: el.at(k) - was, bias: l.v.bias(), clamps: el.clamps, writes: el.log.slice(w0), at: where(el, l) };
    l.dispose();
    return out;
  };
  const cr = await run(false);
  const wk = await run(true);
  const show = J({ wk: { ...wk, writes: wk.writes.map((w) => [Math.round(w.want), Math.round(w.to), w.by]) }, cr: { ...cr, writes: cr.writes.length } });
  assert.ok(wk.clamps > 0, `WebKit's clamp was met: ${show}`);
  assert.ok(wk.writes.some((w) => UNCLAMP.test(w.by) && /\bapply\b/.test(w.by)), `put back after the page was brought up to date: ${show}`);
  assert.ok(!cr.writes.some((w) => UNCLAMP.test(w.by)), `nothing put back on Chromium: ${show}`);
  for (const [name, r] of [
    ["chromium", cr],
    ["webkit", wk],
  ]) {
    assert.ok(Math.abs(r.taken) <= 1, `${name}: put back before the frame is drawn: ${show}`);
    assert.ok(Math.abs(r.measured) <= 1, `${name}: still there once measured: ${show}`);
    assert.ok(Math.abs(r.rest) <= 1, `${name}: given back at rest, the turn read holds: ${show}`);
    assert.equal(r.bias, 0, `${name}: given back`);
  }
  assert.deepEqual(wk.at, cr.at, `WebKit ends where Chromium does: ${show}`);
});

test("Chromium (no clamp): flings, jumps into either spacer, the page's end and give-backs never write a scroll to put one back", async () => {
  for (const sc of SCREENS) {
    const el = paneFor(mixed(300), { width: sc.width, height: sc.height });
    const l = await openedAtEnd(el, { estimate: 120, idleMs: 30 });
    for (let i = 0; i < 30; i++) {
      el.scrollBy(-500);
      l.v.scrolled();
      await settle(2);
    }
    l.v.rested();
    await new Promise((r) => setTimeout(r, 80));
    await settle();
    for (const share of [0, 0.7, 0.2, 1, 0.5]) {
      await jumpTo(el, l, Math.round((el.scrollHeight - el.clientHeight) * share));
      l.v.rested();
      await new Promise((r) => setTimeout(r, 80));
      await settle();
    }
    assert.equal(el.clamps, 0);
    const put = el.log.filter((w) => UNCLAMP.test(w.by));
    assert.equal(put.length, 0, `${sc.name}: no write but the list's own: ${J(put)}`);
    l.dispose();
  }
});

// --- Streaming follow regressions (wave streaming-scroll-follow): a fling's subpixel frames into the end, a piece
// landing as it gets there, a tap's wobble, a finger lifted, a clamp as a reply grows, and a turn streaming under a
// reader scrolled up ---------------------------------------------------------------------------------------------------

// The follow walks an input's target up to the thread (`inner`): no page here, so no element is one.
globalThis.Element ??= class {};

test("a fling's last subpixel frames (under a pixel each, an iPad's or a trackpad's momentum) into the end hold it again", async () => {
  await tick();
  const el = scrollerFor({ height: 4000, view: 800, top: 2000 });
  const { f, dispose } = followOn(el);
  f.stuck = false;
  f.onScroll();
  hand(f);
  el.scrollTop = 3190.5;
  f.onScroll();
  assert.equal(f.stuck, false, "10px short: not yet");
  for (const dy of [0.9, 0.8, 0.7, 0.6, 0.5, 0.5, 0.4, 0.4, 0.3, 0.3, 0.3, 0.2, 0.2, 0.2, 0.1, 0.1, 0.06]) {
    hand(f);
    el.scrollTop += dy;
    f.onScroll();
  }
  assert.equal(f.stuck, true, `held at the end: gap ${el.scrollHeight - el.scrollTop - el.clientHeight}`);
  dispose();
});

test("down to the end as it stood while a 40px-or-more piece lands in that same frame: held again, not left 40px short", async () => {
  await tick();
  for (const piece of [40, 64, 180, 600]) {
    const el = scrollerFor({ height: 4000, view: 800, top: 2000 });
    const { f, dispose } = followOn(el);
    f.stuck = false;
    f.onScroll();
    hand(f);
    el.scrollTop = 2900;
    f.onScroll();
    hand(f);
    el.scrollHeight += piece;
    el.scrollTop = 3200;
    f.onScroll();
    assert.equal(f.stuck, true, `a ${piece}px piece: held`);
    dispose();
  }
});

test("a wheel down within a few pixels of the end holds it at once, before a piece in the next frame can move the end away", async () => {
  await tick();
  const el = scrollerFor({ height: 4000, view: 800, top: 3194 });
  const { f, dispose } = followOn(el);
  f.stuck = false;
  f.onScroll();
  f.reader(Object.assign(new Event("wheel"), { deltaY: 3, ctrlKey: false }));
  assert.equal(f.stuck, true, "held in the input itself");
  el.scrollHeight += 300;
  dispose();
});

test("a tap's wobble on an iPad or iPhone (a finger moving 2px, the thread not scrolled) never lets go of the end", async () => {
  await tick();
  globalThis.getComputedStyle ??= () => ({ overflowY: "visible" });
  const el = scrollerFor({ height: 4000, view: 800 });
  const { f, dispose } = followOn(el);
  f.onScroll();
  const touch = (type, y, identifier = 1) => Object.assign(new Event(type), { touches: y === undefined ? [] : [{ clientX: 200, clientY: y, identifier }] });
  f.reader(touch("touchstart", 400));
  for (const y of [401, 402, 403, 402, 405]) f.reader(touch("touchmove", y));
  await tick();
  assert.equal(f.stuck, true, "a tap: still held");
  assert.equal(f.goingUp(), false);
  // Two fingers, the first lifted: the second's moves are read from where it is, never across the two.
  f.reader(touch("touchmove", 470, 2));
  f.reader(touch("touchmove", 471, 2));
  await tick();
  assert.equal(f.stuck, true, "no 66px drag read across two fingers");
  // A real drag down the screen (the thread scrolling up) lets go at once.
  f.reader(touch("touchmove", 490, 2));
  assert.equal(f.stuck, false, "a drag: let go");
  dispose();
});

test("with no input of the reader's, a scroll pulled back 3px as a reply grows 50px below is no scroll up: still held", async () => {
  await tick();
  const el = scrollerFor({ height: 2000, view: 800 });
  const { f, dispose } = followOn(el);
  f.onScroll();
  f.intent = -Infinity;
  assert.equal(f.own(), false);
  el.scrollHeight = 2050;
  el.scrollTop = 1197;
  f.onScroll();
  assert.equal(f.stuck, true, "held: the gap grew below, the screen moved 3px");
  // Moved up and away by 40 or more with nothing growing (find in the page): let go, as before.
  el.scrollTop = 1100;
  f.onScroll();
  assert.equal(f.stuck, false);
  dispose();
});

/** The follow mounted on a scroller with listeners, a resize watch and a page around it (window, document). */
function mounted(el, list) {
  const page = new EventTarget();
  const doc = new EventTarget();
  const box = new EventTarget();
  const saved = { add: globalThis.addEventListener, remove: globalThis.removeEventListener, doc: globalThis.document, RO: globalThis.ResizeObserver, MO: globalThis.MutationObserver };
  globalThis.addEventListener = page.addEventListener.bind(page);
  globalThis.removeEventListener = page.removeEventListener.bind(page);
  globalThis.document = doc;
  let watch;
  globalThis.ResizeObserver = class {
    constructor(cb) {
      watch = cb;
    }
    observe() {}
    unobserve() {}
    disconnect() {}
  };
  globalThis.MutationObserver = class {
    observe() {}
    disconnect() {}
  };
  Object.assign(el, { children: [], addEventListener: box.addEventListener.bind(box), removeEventListener: box.removeEventListener.bind(box), dispatchEvent: box.dispatchEvent.bind(box) });
  const { f, dispose } = followOn(el, list);
  const unmount = f.mount({ end: false });
  return {
    f,
    page,
    resize: (entries) => watch(entries, null),
    dispose() {
      unmount?.();
      dispose();
      globalThis.addEventListener = saved.add;
      globalThis.removeEventListener = saved.remove;
      if (saved.doc === undefined) delete globalThis.document;
      else globalThis.document = saved.doc;
      if (saved.RO === undefined) delete globalThis.ResizeObserver;
      else globalThis.ResizeObserver = saved.RO;
      if (saved.MO === undefined) delete globalThis.MutationObserver;
      else globalThis.MutationObserver = saved.MO;
    },
  };
}

/** A node of the page as the follow listens on it: its own listeners, and whether it is still in the thread. */
class FakeNode {
  constructor() {
    this.on = new Map();
    this.children = [];
    this.classList = { contains: () => false };
    // Nothing of its own to scroll (the follow looks for a box inside a turn that scrolls a finger's way first).
    this.scrollHeight = 0;
    this.clientHeight = 0;
    this.parentElement = null;
  }
  addEventListener(type, fn) {
    if (!this.on.has(type)) this.on.set(type, new Set());
    this.on.get(type).add(fn);
  }
  removeEventListener(type, fn) {
    this.on.get(type)?.delete(fn);
  }
  /** Told to its own listeners only: a touch's events go to what it first touched, and bubble from there. */
  fire(type, init = {}) {
    for (const fn of [...(this.on.get(type) ?? [])]) fn({ type, ...init });
  }
  listening(type) {
    return this.on.get(type)?.size ?? 0;
  }
}

/** The follow mounted on a thread's scroller (its watches stubbed), with a turn's words in it a finger can land on. */
function mountedFollow({ height = 4000, view = 800, top = height - view } = {}) {
  const saved = { Node: globalThis.Node, Element: globalThis.Element, ResizeObserver: globalThis.ResizeObserver, MutationObserver: globalThis.MutationObserver, document: globalThis.document, addEventListener: globalThis.addEventListener, removeEventListener: globalThis.removeEventListener };
  globalThis.Node = FakeNode;
  globalThis.Element = FakeNode;
  globalThis.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
  globalThis.document = new FakeNode();
  globalThis.addEventListener ??= () => {};
  globalThis.removeEventListener ??= () => {};
  const restore = () => {
    for (const [k, v] of Object.entries(saved)) if (v === undefined) delete globalThis[k];
    else globalThis[k] = v;
  };
  try {
    return mountOn({ height, view, top }, restore);
  } catch (e) {
    restore();
    throw e;
  }
}

/** mountedFollow's mounting, with the page's globals stubbed already: `restore` puts them back once disposed. */
function mountOn({ height, view, top }, restore) {
  const el = Object.assign(new FakeNode(), scrollerFor({ height, view, top }));
  el.parentElement = null;
  // scrollerFor's scrollTop is an accessor on its own object: carried over as one, every write counted.
  let raw = top;
  el.writes = 0;
  Object.defineProperty(el, "scrollTop", {
    get: () => (raw = Math.max(0, Math.min(raw, el.scrollHeight - el.clientHeight))),
    set: (v) => {
      el.writes++;
      raw = Math.max(0, Math.min(v, el.scrollHeight - el.clientHeight));
    },
  });
  const words = new FakeNode();
  const inThread = new Set([words]);
  el.contains = (n) => inThread.has(n);
  const captured = [];
  const list = { capture: () => captured.push(performance.now()), scrolled() {}, resized() {} };
  let f;
  const dispose = solid.createRoot((d) => {
    f = createThreadFollow({ scroller: () => el, list: () => list });
    return d;
  });
  live.add(dispose);
  f.opened(0);
  const unmount = f.mount({ end: false });
  return {
    f,
    el,
    words,
    captured,
    /** The words drawn again: the old node taken off the page (the finger's events still go to it). */
    redraw: () => inThread.delete(words),
    dispose: () => {
      try {
        unmount?.();
        if (live.delete(dispose)) dispose();
      } finally {
        restore();
      }
    },
  };
}

test("every finger lifted lets go of a press (a touch-only iPad or iPhone never left holding the thread)", async () => {
  await tick();
  const el = scrollerFor({ height: 4000, view: 800 });
  const m = mounted(el, { capture() {}, scrolled() {}, resized() {} });
  try {
    m.f.onScroll();
    el.dispatchEvent(Object.assign(new Event("pointerdown"), { button: 0 }));
    assert.equal(m.f.hand(), true, "pressed");
    assert.equal(m.f.follows(), false);
    // No pointerup is told (a card tapped opened a sheet): the finger lifted is, on the thread or anywhere.
    el.dispatchEvent(Object.assign(new Event("touchend"), { touches: [] }));
    assert.equal(m.f.follows(), true, "touchend: let go of");
    el.dispatchEvent(Object.assign(new Event("pointerdown"), { button: 0 }));
    m.page.dispatchEvent(Object.assign(new Event("touchcancel"), { touches: [] }));
    assert.equal(m.f.follows(), true, "touchcancel on the page: let go of");
    // A finger still on the screen keeps it.
    el.dispatchEvent(Object.assign(new Event("pointerdown"), { button: 0 }));
    m.page.dispatchEvent(Object.assign(new Event("touchend"), { touches: [{ clientX: 1, clientY: 1 }] }));
    assert.equal(m.f.follows(), false, "one finger lifted of two: still held");
  } finally {
    m.dispose();
  }
});

test("held at the end, the pane's own box told (Find opened over it: its padding alone, its size the same) reaches the list, which reads its padding again; a turn's never does", async () => {
  await tick();
  const el = scrollerFor({ height: 6000, view: 800 });
  const told = { resized: 0 };
  const m = mounted(el, { capture() {}, scrolled() {}, resized: () => told.resized++ });
  try {
    m.f.onScroll();
    assert.equal(m.f.follows(), true);
    m.resize([{ target: { offsetTop: 5000, offsetParent: el }, contentRect: { width: 800, height: 400 } }]);
    assert.equal(told.resized, 0, "a turn streaming at the end: nothing more to read");
    m.resize([{ target: el, contentRect: { width: 800, height: 730 } }]);
    assert.equal(told.resized, 1, "the pane's own box");
    assert.equal(m.f.stuck, true);
    assert.equal(el.scrollTop, 5200, "at its end");
  } finally {
    m.dispose();
  }
});

test("scrolled up, a turn streaming below the top of the screen is measured in the next look, never settled piece by piece; one above still is", async () => {
  await tick();
  const el = scrollerFor({ height: 6000, view: 800, top: 2000 });
  const told = { resized: 0, measure: 0 };
  const m = mounted(el, { capture() {}, scrolled() {}, resized: () => told.resized++, measure: () => told.measure++ });
  try {
    m.f.stuck = false;
    m.f.onScroll();
    // At rest: longer since the last scroll than a fling's frames come apart.
    await new Promise((r) => setTimeout(r, SCROLL_REST_MS + 30));
    const turn = (offsetTop) => ({ target: { offsetTop, offsetParent: el }, contentRect: { width: 800, height: 400 } });
    const writes = [];
    const d = Object.getOwnPropertyDescriptor(el, "scrollTop");
    Object.defineProperty(el, "scrollTop", { get: d.get, set: (v) => (writes.push(v), d.set(v)), configurable: true });
    for (let i = 0; i < 30; i++) m.resize([turn(2400)]);
    for (let i = 0; i < 10; i++) m.resize([turn(2001), turn(5000)]);
    assert.equal(told.resized, 0, "nothing settled for a turn below the top");
    assert.equal(told.measure, 40, "measured in the look");
    assert.deepEqual(writes, [], "the scroll never written");
    m.resize([turn(1800)]);
    assert.equal(told.resized, 1, "a turn across the top of the screen: settled now");
    m.resize([turn(3000), { target: el, contentRect: { width: 800, height: 700 } }]);
    assert.equal(told.resized, 2, "the pane itself resized: settled now");
    // The reader's input under way (a wheel, a finger, a fling still coasting): measured as it goes, as before.
    hand(m.f);
    m.resize([turn(3000)]);
    assert.equal(told.resized, 3, "input under way: settled now");
  } finally {
    m.dispose();
  }
});

/** Turn `k` out of its place, 16 below the pane's top, by this much (px). */
const outBy = (el) => (turn) => turn.offsetTop - el.scrollTop - 16;
/** The screen covered by the turns drawn, no spacer on it. */
const covered = (el) => {
  const nodes = el.querySelectorAll(":scope > [data-k]");
  const last = nodes.at(-1);
  return nodes[0].offsetTop <= el.scrollTop && last.offsetTop + last.offsetHeight >= Math.min(el.scrollTop + el.clientHeight, el.scrollHeight - 2 * BETWEEN);
};

test("a turn far from the screen, never measured, brought to it is in its place at once, no frame waited for, and stays there; a jump after a jump is no fling", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  // Up, up again, far down, up over turns measured by then: one straight after another, as the keys are held.
  for (const i of [120, 20, 200, 120, 119]) {
    const turn = l.v.bring(i, outBy(el));
    assert.equal(turn?.dataset.k, `t${i}`);
    assert.ok(Math.abs(el.at(`t${i}`) - 16) <= 1, `t${i} in its place before any frame: ${el.at(`t${i}`)}`);
    assert.ok(covered(el), `no spacer on screen at t${i}: ${J(l.v.span())}`);
    assert.equal(l.v.flinging(), false, "never taken for the reader's fling");
    const { start, end } = l.v.span();
    assert.ok(end - start < 40, `only the turns near it drawn: ${J(l.v.span())}`);
  }
  await settle();
  assert.ok(Math.abs(el.at("t119") - 16) <= 1, `and there at rest: ${el.at("t119")}`);
  const writes = el.writes;
  await settle();
  assert.equal(el.writes, writes, "at rest nothing is written");
  l.dispose();
});

test("a turn brought to the screen holds it while the turns drawn with it grow, the one across the top too; a scroll of the reader's ends that", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  // Landed 200 down, so the turn before it is across the top of the screen.
  const turn = l.v.bring(120, (n) => n.offsetTop - el.scrollTop - 200);
  assert.equal(turn?.dataset.k, "t120");
  assert.equal(el.read(), "t119", "the turn before it is across the top");
  const grow = (k, by) => (el.turns.find((t) => t.k === k).h += by);
  // Told by the resize watch, before the frame is drawn; then found by a landing's own look, no watch having told it.
  grow("t119", 152);
  grow("t118", 40);
  l.v.resized();
  assert.ok(Math.abs(el.at("t120") - 200) <= 1, `held before the frame: ${el.at("t120")}`);
  grow("t119", -60);
  l.v.landed();
  assert.ok(Math.abs(el.at("t120") - 200) <= 1, `held by the look: ${el.at("t120")}`);
  await settle();
  assert.ok(Math.abs(el.at("t120") - 200) <= 1, `and at rest: ${el.at("t120")}`);
  // The reader scrolls: from then on the turn across the top is what holds, as ever.
  el.scrollBy(-60);
  l.v.scrolled();
  await settle();
  const k = el.read();
  const at = el.at(k);
  grow(k, 80);
  l.v.resized();
  await settle();
  assert.ok(Math.abs(el.at(k) - at) <= 1, `the turn read holds: ${J({ k, at, now: el.at(k) })}`);
  l.dispose();
});

/** Turn `k`, drawn already, put 16 below the pane's top as a landing does (`landOn`): named, moved, drawn for. */
const landAt = (el, v, k) => {
  v.landed(k);
  for (let n = 0; n < 8 && Math.abs(el.at(k) - 16) > 1; n++) {
    el.scrollTop += el.at(k) - 16;
    v.landed(k);
  }
};

test("a second jump, to a turn drawn already, takes the screen over from the first: what grows in it, or between the two, pushes neither", async () => {
  // The turn above, and two turns up; the turn landed on grows, or the one between. At once, and a moment on.
  for (const [to, grows, wait] of [["t119", "t119", 0], ["t118", "t119", 0], ["t119", "t119", 600], ["t121", "t121", 0]]) {
    const el = paneFor(mixed(240));
    const l = await openedAtEnd(el);
    assert.equal(l.v.bring(120, outBy(el))?.dataset.k, "t120");
    await settle();
    if (wait) await new Promise((r) => setTimeout(r, wait));
    assert.notEqual(el.at(to), undefined, `${to} is drawn already`);
    landAt(el, l.v, to);
    assert.ok(Math.abs(el.at(to) - 16) <= 1, `${to} landed on: ${el.at(to)}`);
    if (to !== "t121") assert.ok(el.at("t120") < el.clientHeight, "the first jump's turn still on screen");
    el.turns.find((t) => t.k === grows).h += 300;
    l.v.resized();
    assert.ok(Math.abs(el.at(to) - 16) <= 1, `${to} held as ${grows} grew (${wait} ms on): ${el.at(to)}`);
    await settle();
    assert.ok(Math.abs(el.at(to) - 16) <= 1, `and at rest: ${el.at(to)}`);
    l.dispose();
  }
});

test("a second jump that moves nothing, its turn in its place already, takes the screen over too", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  // The first jump's turn put lower down, so the one above it stands where a landing would put it.
  const under = 16 + el.turns[119].h;
  assert.equal(l.v.bring(120, (n) => n.offsetTop - el.scrollTop - under)?.dataset.k, "t120");
  await settle();
  const at = el.at("t119");
  assert.ok(at >= 0 && at < 40 && el.at("t120") < el.clientHeight, `both on screen: ${J({ at, first: el.at("t120") })}`);
  const { writes } = el;
  l.v.landed("t119");
  assert.equal(el.writes, writes, "nothing moved");
  el.turns[119].h += 300;
  l.v.resized();
  await settle();
  assert.ok(Math.abs(el.at("t119") - at) <= 1, `held where it stood: ${J({ at, now: el.at("t119") })}`);
  l.dispose();
});

test("a landing outside the turns: the last jump's turn lets go, and the one across the top holds the screen again", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  assert.equal(l.v.bring(120, (n) => n.offsetTop - el.scrollTop - 200)?.dataset.k, "t120");
  await settle();
  // The same landing still (`landed()`): its turn holds. None (`landed(null)`): the turn across the top does.
  l.v.landed();
  el.turns[119].h += 80;
  l.v.resized();
  assert.ok(Math.abs(el.at("t120") - 200) <= 1, `held by its turn: ${el.at("t120")}`);
  l.v.landed(null);
  const k = el.read();
  const at = el.at(k);
  assert.notEqual(k, "t120");
  el.turns.find((t) => t.k === k).h += 80;
  l.v.resized();
  await settle();
  assert.ok(Math.abs(el.at(k) - at) <= 1, `held by the turn across the top: ${J({ k, at, now: el.at(k) })}`);
  l.dispose();
});

test("the first turn and the last brought to the screen: as near as the thread's ends let them; held at the end, nothing is brought", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  assert.equal(l.v.bring(0, outBy(el))?.dataset.k, "t0");
  assert.equal(el.scrollTop, 0, "the thread's top");
  assert.equal(l.v.bring(239, outBy(el))?.dataset.k, "t239");
  assert.ok(Math.abs(el.scrollHeight - el.clientHeight - el.scrollTop) <= 1, "its end");
  assert.ok(covered(el));
  assert.equal(l.v.bring(240, outBy(el)), null, "no such turn");
  l.end.set(true);
  const { writes, scrollTop } = el;
  assert.equal(l.v.bring(20, outBy(el)), null, "following the end");
  assert.equal(el.writes, writes);
  assert.equal(el.scrollTop, scrollTop);
  l.dispose();
});

test("the scroll put somewhere by the page itself is drawn for at once, and the reader's own scroll after it is read as before", async () => {
  const el = paneFor(mixed(240));
  const l = await openedAtEnd(el);
  // Two far writes a moment apart, as a landing corrects itself: read as the reader's they would be a fling.
  for (const by of [-20_000, -3_000]) {
    el.scrollTop = el.scrollTop + by;
    l.v.landed();
    assert.ok(covered(el), `drawn for before the frame: ${J(l.v.span())}`);
    assert.equal(l.v.flinging(), false);
  }
  const k = el.read();
  const at = el.at(k);
  el.scrollBy(-100);
  l.v.scrolled();
  await settle();
  assert.ok(Math.abs(el.at(k) - (at + 100)) <= 1, `the turn read moved by the reader's scroll alone: ${J({ at, now: el.at(k) })}`);
  l.dispose();
});

test("reading above a live reply: a turn added at the tail as it streams waits for the look too, and the line read stays", async () => {
  const el = paneFor([{ k: "ask", h: 180 }, { k: "reply", h: 2400 }]);
  const l = await listOn(el, { streaming: () => true });
  try {
    l.end.set(false);
    el.scrollBy(-500);
    l.v.capture();
    await settle();
    const where = el.at("reply");
    const height = el.clientHeight;
    let reads = 0;
    Object.defineProperty(el, "clientHeight", { get: () => (reads++, height), configurable: true });
    l.put([el.turns[0], { k: "reply", h: 2408 }, { k: "status", h: 40 }]);
    await Promise.resolve();
    l.put([el.turns[0], { k: "reply", h: 2416 }, { k: "status", h: 40 }, { k: "next", h: 120 }]);
    await Promise.resolve();
    assert.equal(reads, 0, "no forced layout for turns added below");
    await settle();
    assert.equal(el.at("reply"), where, "the reader's line stayed put");
  } finally {
    l.dispose();
  }
});

test("scrolled up with no input of the reader's, but the scroll still moving (a fling coasting on past it): turns resized below the top are settled as they come; at rest, measured in the next look", async () => {
  await tick();
  const el = scrollerFor({ height: 6000, view: 800, top: 2000 });
  const told = { resized: 0, measure: 0 };
  const m = mounted(el, { capture() {}, scrolled() {}, resized: () => told.resized++, measure: () => told.measure++ });
  try {
    m.f.stuck = false;
    m.f.intent = -Infinity;
    assert.equal(m.f.own(), false);
    const turn = (offsetTop) => ({ target: { offsetTop, offsetParent: el }, contentRect: { width: 800, height: 400 } });
    // The fling's frames: a scroll just now, with no input counted any more.
    el.scrollTop = 1980;
    m.f.onScroll();
    m.f.intent = -Infinity;
    m.resize([turn(2400)]);
    assert.deepEqual(told, { resized: 1, measure: 0 }, "still moving: settled now");
    await new Promise((r) => setTimeout(r, SCROLL_REST_MS + 30));
    m.resize([turn(2400)]);
    assert.deepEqual(told, { resized: 1, measure: 1 }, "at rest: measured in the next look");
  } finally {
    m.dispose();
  }
});

// --- A finger lifted (M4/N3): the follow's count of fingers on the thread (thread/follow.ts `fingersOn`), as the list
// reads it (`hand`): what the spacer took up is given back only with no finger down. A finger that lands on words drawn
// away while it rests (a streaming reply's words drawn again under it) is lifted where the thread never hears it: it is
// heard lifted on what it touched, at once, never held as a hand until the 4s fallback; scrolled up, its lifting writes
// nothing and holds nothing ---------------------------------------------------------------------------------------------

/** A touch's event as the browser tells it: the fingers still down (`touches`), each aimed at what it first touched. */
const touchOn = (target, down) => ({ target, touches: down ? [{ target, clientX: 100, clientY: 300 }] : [] });

test("a finger lifted from words drawn away under it is heard lifted at once: no hand left on the thread, its listeners dropped", async () => {
  await tick();
  let m;
  try {
    m = mountedFollow();
    assert.equal(m.f.hand(), false, "no finger yet");
    // The finger lands on the words: heard on the thread (it bubbles there) and kept on the words.
    m.el.fire("touchstart", touchOn(m.words, true));
    assert.equal(m.f.hand(), true, "a finger resting on the thread is a hand on it");
    assert.equal(m.words.listening("touchend"), 1, "the finger heard on what it touched");
    // The words drawn again while it rests: from now on its events reach only the old node, never the thread.
    m.redraw();
    m.words.fire("touchmove", touchOn(m.words, true));
    assert.equal(m.f.hand(), true, "still down while it moves");
    m.words.fire("touchend", touchOn(m.words, false));
    assert.equal(m.f.hand(), false, "lifted: heard on the words it touched, at once (not after the 4s fallback)");
    assert.deepEqual([m.words.listening("touchmove"), m.words.listening("touchend"), m.words.listening("touchcancel")], [0, 0, 0], "and no longer listened to");
  } finally {
    m?.dispose();
  }
});

test("a finger cancelled on words drawn away (the browser took the touch for a gesture) is lifted too", async () => {
  await tick();
  let m;
  try {
    m = mountedFollow();
    m.el.fire("touchstart", touchOn(m.words, true));
    m.redraw();
    m.words.fire("touchcancel", touchOn(m.words, false));
    assert.equal(m.f.hand(), false);
    assert.equal(m.words.listening("touchcancel"), 0);
  } finally {
    m?.dispose();
  }
});

test("a finger whose lifting is never heard (the node it touched gone with no event) counts as a hand for 4s at most, and the next touch drops it", async () => {
  await tick();
  // performance.now is the prototype's (Node's Performance): skewed on the instance, and that own property taken away
  // after, never left as a copy of the real one.
  const own = Object.getOwnPropertyDescriptor(performance, "now");
  const realNow = performance.now.bind(performance);
  let skew = 0;
  let m;
  try {
    performance.now = () => realNow() + skew;
    m = mountedFollow();
    m.el.fire("touchstart", touchOn(m.words, true));
    m.redraw();
    assert.equal(m.f.hand(), true);
    skew = 3_900;
    assert.equal(m.f.hand(), true, "within 4s of its last touch, still a hand");
    skew = 4_100;
    assert.equal(m.f.hand(), false, "never a hand stuck on the thread for good");
    // The next touch finds the old finger gone (not among its touches) and drops what listened for it.
    const other = new FakeNode();
    m.el.fire("touchstart", touchOn(other, true));
    assert.equal(m.words.listening("touchend"), 0, "the unheard finger's listeners dropped by the next touch");
    other.fire("touchend", touchOn(other, false));
    assert.equal(m.f.hand(), false);
  } finally {
    if (own) Object.defineProperty(performance, "now", own);
    else delete performance.now;
    m?.dispose();
  }
});

test("scrolled up, a finger lifted from words drawn away neither moves the thread nor holds its end: no yank on lift", async () => {
  await tick();
  // Let go of the end: a long thread read 2000px above its end.
  let m;
  try {
    m = mountedFollow({ height: 6000, view: 800, top: 3200 });
    m.f.stuck = false;
    m.f.onScroll();
    assert.equal(m.f.stuck, false);
    const writes = m.el.writes;
    m.el.fire("touchstart", touchOn(m.words, true));
    m.redraw();
    // The finger's slow drag down the screen (the thread scrolls up), told to the thread from the old node.
    for (let i = 1; i <= 4; i++) m.words.fire("touchmove", { target: m.words, touches: [{ target: m.words, clientX: 100, clientY: 300 + i * 6 }] });
    m.words.fire("touchend", touchOn(m.words, false));
    assert.equal(m.f.hand(), false, "lifted");
    // A frame later (the reader's input is read again then), and once its input no longer counts.
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(m.el.writes, writes, "nothing written on lift");
    assert.equal(m.el.scrollTop, 3200, "the thread where the reader left it");
    assert.equal(m.f.stuck, false, "the end not held again");
    assert.equal(m.f.follows(), false);
  } finally {
    m?.dispose();
  }
});

// --- Long threads flung on a phone (bugs/triage #55512): never a blank screen, never a jump --------------------------------

/** `performance.now` run by hand (`at.t`), as a phone's frames come: the list reads how fast it is scrolled from it. */
async function onClock(fn) {
  const real = performance.now;
  const at = { t: real.call(performance) };
  performance.now = () => at.t;
  try {
    return await fn(at);
  } finally {
    performance.now = real;
  }
}
/** The part of the screen with no turn drawn on it (px): a spacer the reader would see. */
const blankOf = (el) => {
  const nodes = el.querySelectorAll();
  const top = el.scrollTop;
  const first = nodes[0];
  const last = nodes.at(-1);
  if (!first) return el.clientHeight;
  return Math.min(el.clientHeight, Math.max(0, first.offsetTop - top - (first.dataset.k === el.turns[0].k ? Infinity : BETWEEN)) + Math.max(0, top + el.clientHeight - last.offsetTop - last.offsetHeight - BETWEEN));
};

for (const sc of SCREENS) {
  for (const way of [-1, 1]) {
    test(`flung ${way < 0 ? "up" : "down"} at 6px a ms with a frame held up a quarter of a second now and then (${sc.name}): the screen the late frame shows is still drawn`, () =>
      onClock(async (at) => {
        const el = paneFor(mixed(400), { width: sc.width, height: sc.height });
        const l = await openedAtEnd(el, { estimateItem: estimator(el) });
        // Down: from far up, at rest there.
        if (way > 0) {
          el.scrollBy(-90_000);
          l.v.scrolled();
          await settle();
          await new Promise((r) => setTimeout(r, 200));
          await settle();
        }
        const blanks = [];
        for (let i = 1; i <= 220; i++) {
          const held = i % 20 === 0;
          const ms = held ? 250 : 16;
          at.t += ms;
          // The compositor scrolls on while the page is busy: what it shows is what was drawn before.
          el.scrollBy(way * 6 * ms);
          const blank = blankOf(el);
          if (blank > 0) blanks.push({ i, held, blank });
          l.v.scrolled();
          await settle(2);
        }
        assert.deepEqual(blanks, [], `blank px on screen: ${J(blanks.slice(0, 6))}`);
        l.dispose();
      }));
  }
}

test("flung up, the turns behind are kept until it rests, a flick back finds them drawn; at rest they are let go of, and nothing is written", () =>
  onClock(async (at) => {
    const el = paneFor(mixed(400), { width: 390, height: 844 });
    const l = await openedAtEnd(el, { estimateItem: estimator(el) });
    const fling = async (by, frames) => {
      for (let i = 0; i < frames; i++) {
        at.t += 16;
        el.scrollBy(by);
        l.v.scrolled();
        await settle(2);
      }
    };
    await fling(-100, 20);
    assert.ok(l.v.flinging(), "a fling");
    const end = l.v.span().end;
    await fling(-100, 20);
    assert.equal(l.v.span().end, end, "none behind it let go of");
    // Turned round at once: 3,000 down in a frame, onto turns still there.
    at.t += 16;
    el.scrollBy(3000);
    assert.equal(blankOf(el), 0, "the flick back finds them drawn");
    l.v.scrolled();
    await settle(2);
    await fling(-100, 30);
    const k = el.read();
    const was = el.at(k);
    const writes = el.writes;
    const drawn = l.v.span().end - l.v.span().start;
    await new Promise((r) => setTimeout(r, 220));
    await settle();
    assert.equal(l.v.flinging(), false, "at rest");
    assert.ok(l.v.span().end - l.v.span().start < drawn, `let go of at rest: ${drawn} -> ${J(l.v.span())}`);
    assert.ok(Math.abs(el.at(k) - was) <= 1 && el.writes === writes, `the turn read still, nothing written: ${el.at(k) - was}`);
    l.dispose();
  }));

for (const sc of SCREENS) {
  for (const off of [0.6, 1.4]) {
    test(`flung up through turns ${off < 1 ? "taller" : "shorter"} than estimated (${sc.name}): a step a frame however often the range is found again in it, so the spacer takes it all up and the scroll is never written`, () =>
      onClock(async (at) => {
        const el = paneFor(mixed(400), { width: sc.width, height: sc.height });
        const est = estimator(el);
        const l = await openedAtEnd(el, { estimateItem: (item) => Math.round(est(item) * off) });
        const wrote = [];
        for (let i = 0; i < 260 && l.v.span().start > 3; i++) {
          at.t += 16;
          const k = el.middle();
          const was = el.at(k);
          const w = el.writes;
          el.scrollBy(-110);
          l.v.scrolled();
          await settle(2);
          if (el.writes > w) wrote.push([i, ...el.log.slice(w).map((x) => [x.from, x.to])]);
          assert.ok(Math.abs(el.at(k) - was - 110) <= 1, `frame ${i}: ${k} moved ${el.at(k) - was}, flung 110`);
        }
        assert.deepEqual(wrote, [], `writes mid-fling: ${J(wrote.slice(0, 5))}`);
        l.dispose();
      }));
  }
}

for (const sc of SCREENS) {
  for (const off of [0.6, 1.4]) {
    test(`flung up as turns drawn above the screen change height a frame later (${sc.name}, turns ${off < 1 ? "taller" : "shorter"} than estimated): the spacer alone takes it up, no turn drawn with it, and the scroll is never written`, () =>
      onClock(async (at) => {
        const el = paneFor(mixed(400), { width: sc.width, height: sc.height });
        const est = estimator(el);
        const l = await openedAtEnd(el, { estimateItem: (item) => Math.round(est(item) * off) });
        const wrote = [];
        const grown = new Set();
        for (let i = 0; i < 260 && l.v.span().start > 3; i++) {
          at.t += 16;
          const k = el.middle();
          const was = el.at(k);
          const w = el.writes;
          el.scrollBy(-110);
          // Its words coloured, a picture in: the first turn drawn, not on screen yet, is another height by the next look.
          const first = l.v.span().start;
          const t = el.turns[first];
          if (el.at(t.k) + t.h * (800 / sc.width) < 0 && !grown.has(t.k)) {
            grown.add(t.k);
            t.h += i % 2 ? 9 : -9;
          }
          l.v.scrolled();
          await settle(2);
          if (el.writes > w) wrote.push([i, ...el.log.slice(w).map((x) => [x.from, x.to])]);
          assert.ok(Math.abs(el.at(k) - was - 110) <= 1, `frame ${i}: ${k} moved ${el.at(k) - was}, flung 110`);
        }
        assert.ok(grown.size > 20, `turns that changed: ${grown.size}`);
        assert.deepEqual(wrote, [], `writes mid-fling: ${wrote.length} ${J(wrote.slice(0, 5))}`);
        l.dispose();
      }));
  }
}

test("flung through thousands of short turns: never more than a bounded number drawn, however long it goes on", () =>
  onClock(async (at) => {
    const el = paneFor(short(5000), { width: 390, height: 844 });
    const l = await openedAtEnd(el);
    let most = 0;
    for (let i = 0; i < 600; i++) {
      at.t += 16;
      el.scrollBy(-150);
      l.v.scrolled();
      await settle(1);
      most = Math.max(most, l.v.span().end - l.v.span().start);
    }
    // 50 tall each: the screen, 4,000 ahead of it and the band behind (about 1,900 and half as much again) are 155.
    assert.ok(most <= 175, `turns drawn at the most: ${most}`);
    l.dispose();
  }));

test("held at the end of a new thread as its reply grows, the member's message above let go of for the first time: the spacer as tall as it was at once, the reply never set down and put right", async () => {
  // On a finger's screen a reply stands 12 from the message before it, 20 from the spacer. Taken to have there the 12 it has
  // now, the spacer was drawn 8 too tall, the scroll written 8 down for it, and both put right after.
  const el = paneFor([{ k: "m0", h: 84, me: true }, { k: "t1", h: 320 }], { height: 600 });
  const l = await listOn(el);
  const heights = [];
  const watching = solid.createRoot((d) => {
    solid.createEffect(
      () => l.v.span().spacer,
      (h) => void heights.push(h),
    );
    return d;
  });
  const at = () => el.querySelector('[data-k="t1"]').offsetTop;
  await settle();
  const was = at();
  assert.equal(was, 64 + 12, "the reply, 12 under the message");
  const tops = new Set();
  for (let i = 0; i < 60; i++) {
    el.turns[1].h += 150;
    el.scrollTop = el.scrollHeight;
    l.v.scrolled();
    await settle(1);
    tops.add(at());
    await settle(3);
    tops.add(at());
  }
  watching();
  assert.equal(l.v.span().start, 1, `the message let go of: ${J(l.v.span())}`);
  assert.deepEqual([...tops], [was], "the reply stands where it stood");
  assert.deepEqual([...new Set(heights)], [0, was - 20], `the spacer's heights: ${J(heights)}`);
  l.dispose();
});

/** A selector's compounds, left to right, and what joins each to the next (" ", ">", "+", "~"). */
function compoundsOf(selector) {
  const compounds = [];
  const joins = [];
  let depth = 0;
  let join = null;
  for (const c of selector.trim()) {
    if (depth === 0 && /[\s>+~]/.test(c)) {
      join = /\s/.test(c) ? (join ?? " ") : c;
      continue;
    }
    if (compounds.length === 0) compounds.push("");
    else if (join !== null) {
      joins.push(join);
      compounds.push("");
    }
    join = null;
    if (c === "(" || c === "[") depth++;
    if (c === ")" || c === "]") depth--;
    compounds[compounds.length - 1] += c;
  }
  return { compounds, joins };
}

/**
 * Whether `el` (a div, or its `tag`: its `classes`, the attributes it may have, its `parent`, the element before it, `prev`) may be what
 * a selector picks. What is not said of it (its state, what is around the thread) is taken to be as the selector asks, so
 * a rule for one density, one screen or one pane counts too; but one that names nothing of the thread by class (`div`,
 * `.other div`) is another screen's, or a reset any rule here outranks.
 */
function mayPick(selector, el) {
  const known = new Set([el, el.parent, el.parent?.parent].flatMap((e) => e?.classes ?? []));
  return [...selector.matchAll(/\.([\w-]+)/g)].some(([, c]) => known.has(c)) && fits(selector, el);
}
function fits(selector, el) {
  const { compounds, joins } = compoundsOf(selector);
  const from = (i, at) => {
    if (!mayBe(compounds[i], at)) return false;
    if (i === 0 || joins[i - 1] === " ") return true;
    const next = joins[i - 1] === ">" ? at.parent : at.prev;
    return next === undefined || (next !== null && from(i - 1, next));
  };
  return from(compounds.length - 1, el);
}
function mayBe(compound, el) {
  for (const [simple] of compound.matchAll(/::?[\w-]+(?:\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))?|\[[^\]]*\]|[.#]?[\w-]+|[*&]/g)) {
    const [, name, args] = /^:([\w-]+)\((.*)\)$/s.exec(simple) ?? [];
    if (simple.startsWith("::") || simple.startsWith("#") || simple === ":root" || simple === ":first-child") return false;
    if (simple.startsWith(".") && !el.classes.includes(simple.slice(1))) return false;
    if (simple.startsWith("[") && el.attrs && !el.attrs.includes(/^\[\s*([\w-]+)/.exec(simple)[1])) return false;
    if (/^[\w-]/.test(simple) && simple !== (el.tag ?? "div")) return false;
    if ((name === "is" || name === "where") && !postcss.list.comma(args).some((s) => fits(s, el))) return false;
    // Only what is certain of it (its classes) rules it out.
    if (name === "not" && postcss.list.comma(args).some((s) => /^[\w.-]+$/.test(s) && mayBe(s, el))) return false;
  }
  return true;
}

test("what a turn that is no message or reply is taken to have before it (`FIXED_LEADS`) is what the app's stylesheets set", () => {
  const SRC = fileURLToPath(new URL("../src/", import.meta.url));
  const rules = [];
  for (const f of readdirSync(SRC, { recursive: true }).filter((f) => f.endsWith(".css")))
    postcss.parse(readFileSync(SRC + f, "utf8"), { from: SRC + f }).walkRules((r) => void rules.push(r));
  /** Every value the sheets may give `el` for one of `props`, by where each is said. */
  const said = (el, props) =>
    rules
      .filter((r) => r.nodes.some((d) => props.test(d.prop)) && r.selectors.some((s) => mayPick(s, el)))
      .flatMap((r) => r.nodes.filter((d) => props.test(d.prop)).map((d) => ({ prop: d.prop, value: d.value, at: `${r.source.input.from.slice(SRC.length)}:${d.source.start.line}` })));
  const px = (v) => (v === "0" ? 0 : /^-?[\d.]+px$/.test(v) ? parseFloat(v) : NaN);
  /** A margin's top and bottom, those it says. */
  const ends = ({ prop, value }) => {
    const vs = postcss.list.space(value).map(px);
    if (prop === "margin") return [vs[0], vs[2] ?? vs[0]];
    if (prop === "margin-block") return [vs[0], vs[1] ?? vs[0]];
    return /top|start/.test(prop) ? [vs[0]] : [undefined, vs[0]];
  };

  // Where Thread.tsx draws them: in the pane (`.th`), the thread's scroller.
  const msgs = { classes: ["msgs"], attrs: ["class"], parent: { tag: "section", classes: ["pane", "th"] } };
  const gaps = said(msgs, /^(grid-)?(row-)?gap$/);
  assert.ok(gaps.length > 0, "the thread's grid sets a gap");
  assert.deepEqual(gaps.filter((g) => px(postcss.list.space(g.value)[0]) !== GAP), [], `the grid's gap is ${GAP}, wherever it is said`);

  // Each as Thread.tsx and HandoffSeam.tsx draw it, right after the spacer (`.vsp`).
  const DRAWN = { act: ["sys act", "sys sys-ag act"], "me-nil": ["me-nil"], hseam: ["hseam"], fsh: ["fsh num"], tdiv: ["tdiv"] };
  const attrs = ["class", "data-k", "data-open", "data-state", "role", "aria-hidden", "aria-label"];
  assert.deepEqual(Object.keys(DRAWN).sort(), Object.keys(FIXED_LEADS).sort(), "every kind is held to the sheets");
  for (const [kind, drawn] of Object.entries(DRAWN))
    for (const cls of drawn) {
      const margins = said({ classes: cls.split(" "), attrs, parent: msgs, prev: { classes: ["vsp"], attrs: ["class", "style", "aria-hidden"], parent: msgs, prev: null } }, /^margin(-top|-bottom|-block(-start|-end)?)?$/);
      const tops = new Set(margins.map((m) => ends(m)[0]).filter((v) => v !== undefined));
      const bottoms = new Set(margins.map((m) => ends(m)[1]).filter((v) => v !== undefined));
      // One value alone, whatever the screen or the density: a second one means a fixed lead is no longer right for it.
      const where = `.${cls.replaceAll(" ", ".")}: ${J(margins)}`;
      assert.deepEqual([...(tops.size ? tops : [0])].map((m) => GAP + m), [FIXED_LEADS[kind]], `the gap and the margin above ${where}`);
      // And this file's own pane sets it so.
      assert.deepEqual([[...(tops.size ? tops : [0])], [...(bottoms.size ? bottoms : [0])]], [[EDGE[kind] ?? 0], [EDGE[kind] ?? 0]], `the margins either side of ${where}`);
    }
});

// What the page sets closer to the turn before it than to the spacer, or further from it, by thread-unified.css,
// board9a.css, discussions.css and message-actions.css, at each density (`apart`, between two turns there). The heights are
// as `mixed`'s: the 20 between two turns counted in.
const QUIET = { sys: true, cls: "sys act", h: 52 };
const SEAM = { sys: true, cls: "hseam", h: 52 };
const DIVIDER = { sys: true, cls: "tdiv", h: 40 };
const FRESH = { sys: true, cls: "fsh num", h: 40 };
const NIL = { sys: true, cls: "me-nil", h: 20 };
const ME = { me: true, cls: "me", h: 84 };
// Tall enough that the turns above it are let go of as soon as it grows, `GROWS` a look: less than any of them comes to
// (a message with nothing to draw, 14 at Compact), so each is in turn the first one drawn.
const AG = { cls: "ag", h: 2800 };
const GROWS = 10;
const DENSITIES = [
  ["the default density", undefined, DEVICE_DEFAULTS, false],
  ["Compact", 14, { ...DEVICE_DEFAULTS, density: "compact" }, false],
  ["Compact on a finger's screen", 16, { ...DEVICE_DEFAULTS, density: "compact" }, true],
  ["Comfortable", 28, { ...DEVICE_DEFAULTS, density: "comfortable" }, false],
];
for (const [density, apart, device, coarse] of DENSITIES)
  for (const [name, above] of [
    ["quiet rows one after another", [QUIET, QUIET, QUIET]],
    ["a member's message", [ME]],
    ["a member's message with versions", [{ ...ME, vers: true }]],
    ["a member's message, then quiet rows", [ME, QUIET, QUIET]],
    ["a handoff line", [SEAM]],
    ["two handoff lines in a row", [SEAM, SEAM]],
    ["a handoff line, then a quiet row", [SEAM, QUIET]],
    ["a handoff line, then a divider", [SEAM, DIVIDER]],
    ["a member's message, then a handoff line", [ME, SEAM]],
    ["a divider", [DIVIDER]],
    ["two dividers in a row", [DIVIDER, DIVIDER]],
    ["a divider, then a quiet row", [DIVIDER, QUIET]],
    ["a divider, then a handoff line", [DIVIDER, SEAM]],
    ["a member's message, then a divider", [ME, DIVIDER]],
    ["a divider, then where the member had read to", [DIVIDER, FRESH]],
    ["a handoff line, then where the member had read to", [SEAM, FRESH]],
    ["a divider, then a message with nothing to draw", [DIVIDER, NIL]],
  ])
    test(`held at the end as a reply grows under ${name}, at ${density}: each turn let go of leaves the spacer as tall as it was, at once`, async () => {
      setMetrics(device, coarse);
      metricsDrawn();
      const el = paneFor([...above, AG].map((t, i) => ({ ...t, k: `t${i}` })), { height: 600 });
      el.apart = apart;
      const l = await listOn(el);
      const last = `t${above.length}`;
      // Every height the spacer is drawn at, by the first turn drawn after it.
      const drawn = new Map();
      const watching = solid.createRoot((d) => {
        solid.createEffect(
          () => l.v.span(),
          (s) => void drawn.set(s.start, [...new Set([...(drawn.get(s.start) ?? []), s.spacer])]),
        );
        return d;
      });
      const at = () => el.querySelector(`[data-k="${last}"]`).offsetTop;
      await settle();
      const was = at();
      const tops = new Set();
      for (let i = 0; i < 80; i++) {
        el.turns.at(-1).h += GROWS;
        el.scrollTop = el.scrollHeight;
        l.v.scrolled();
        await settle(1);
        tops.add(at());
        await settle(3);
        tops.add(at());
      }
      watching();
      assert.deepEqual([...drawn.keys()], Array.from({ length: above.length + 1 }, (_, i) => i), `each turn the first one drawn, in order, up to the reply: ${J(l.v.span())}`);
      assert.deepEqual([...drawn].filter(([, hs]) => hs.length > 1), [], `drawn again to put it right, by first turn: ${J([...drawn])}`);
      assert.deepEqual([...tops], [was], "the reply stands where it stood");
      l.dispose();
    });

test("scrolled down through measured turns of every kind, the ones above let go of leave the spacer exactly as tall: drawn once a look, never put right after", async () => {
  // Quiet rows sit 12 from the spacer, replies 20: guessed at 20 for all, a quiet row drawn first was 8 off, put right after.
  const el = paneFor(mixed(200).map((t, i) => ({ ...t, sys: i % 3 !== 0 })));
  const l = await openedAtEnd(el);
  for (let i = 0; i < 2000 && el.scrollTop > 0; i++) {
    el.scrollBy(-700);
    l.v.scrolled();
    await settle(3);
  }
  await settle();
  assert.equal(l.v.bias(), 0);
  // Every height the spacer is drawn at, in the order the page is brought up to date with them.
  let drawn = [];
  const watching = solid.createRoot((d) => {
    solid.createEffect(
      () => l.v.span().spacer,
      (h) => void drawn.push(h),
    );
    return d;
  });
  await settle();
  const writes = el.writes;
  const off = [];
  for (let i = 0; i < 400 && el.scrollHeight - el.clientHeight - el.scrollTop > 3000; i++) {
    drawn = [];
    el.scrollBy(130);
    l.v.scrolled();
    await settle(3);
    if (new Set(drawn).size > 1 || l.v.bias() !== 0) off.push([l.v.span().start, drawn, l.v.bias()]);
  }
  watching();
  assert.ok(l.v.span().start > 50, `a long way down: ${J(l.v.span())}`);
  assert.deepEqual(off, [], `looks that drew the spacer again to put it right: ${J(off.slice(0, 4))}`);
  assert.equal(el.writes, writes, "and the scroll never written");
  l.dispose();
});

test("another density chosen: what each kind of turn has before it is learned anew, and scrolled down the spacer is still right at once", async () => {
  const el = paneFor(mixed(200).map((t, i) => ({ ...t, sys: i % 3 !== 0, cls: i % 3 !== 0 ? "act" : "ag" })));
  const l = await openedAtEnd(el);
  try {
    const up = async () => {
      for (let i = 0; i < 2000 && el.scrollTop > 0; i++) {
        el.scrollBy(-700);
        l.v.scrolled();
        await settle(3);
      }
      await settle();
    };
    await up();
    // Down a little, so both kinds were drawn first after the spacer at the density of before; and up again.
    for (let i = 0; i < 400 && l.v.span().start < 12; i++) {
      el.scrollBy(130);
      l.v.scrolled();
      await settle(3);
    }
    assert.ok(l.v.span().start >= 12, `turns let go of above: ${J(l.v.span())}`);
    await up();
    el.apart = 28;
    setMetrics({ ...DEVICE_DEFAULTS, density: "comfortable" });
    metricsDrawn();
    await settle();
    let drawn = [];
    const watching = solid.createRoot((d) => {
      solid.createEffect(
        () => l.v.span().spacer,
        (h) => void drawn.push(h),
      );
      return d;
    });
    await settle();
    const off = [];
    // The first of each kind drawn after the spacer is where it is learned: from then on it is right at once.
    for (let i = 0; i < 400 && el.scrollHeight - el.clientHeight - el.scrollTop > 3000; i++) {
      drawn = [];
      el.scrollBy(130);
      l.v.scrolled();
      await settle(3);
      if (new Set(drawn).size > 1 || l.v.bias() !== 0) off.push([l.v.span().start, drawn, l.v.bias()]);
    }
    watching();
    assert.ok(l.v.span().start > 30, `a long way down: ${J(l.v.span())}`);
    assert.deepEqual(off, [], `looks that drew the spacer again to put it right: ${J(off.slice(0, 4))}`);
  } finally {
    l.dispose();
    setMetrics(DEVICE_DEFAULTS);
    metricsDrawn();
  }
});

test("a fling that outran every turn drawn, the window's first turn come within reach: put where it was flung to among the turns, never at the window's top", async () => {
  const all = mixed(600);
  const held = 300;
  const el = paneFor(all.slice(-held), { width: 800, height: 900 });
  const l = await openedAtEnd(el, { estimateItem: (item) => el.turns.find((t) => t.k === item.k).h, older: () => (all.length - held) / held });
  const room = l.v.reserve();
  assert.ok(room > 0, `room made for older history: ${room}`);
  // 600 below the window's top, past the room: near enough for the first turn to be drawn, none drawn before still is.
  el.scrollBy(room + 600 - el.scrollTop);
  l.v.scrolled();
  await settle();
  assert.equal(l.v.span().start, 0, "the first turn drawn, the room gone");
  assert.ok(Math.abs(el.scrollTop - 600) <= 2 * BETWEEN, `where it was flung to: ${el.scrollTop}`);
  assert.equal(blankOf(el), 0);
  l.dispose();
});

test("the give-back waits for two still frames: a scroll that comes with the second is a fling held up, and nothing is written", async () => {
  const el = paneFor(mixed(300), { width: 390, height: 844 });
  const l = await openedAtEnd(el, { estimate: 120, idleMs: 20 });
  for (let i = 0; i < 60; i++) {
    el.scrollBy(-400);
    l.v.scrolled();
    await settle(2);
  }
  assert.notEqual(l.v.bias(), 0, "the spacer took something up");
  const frames = [];
  const raf = globalThis.requestAnimationFrame;
  const caf = globalThis.cancelAnimationFrame;
  globalThis.requestAnimationFrame = (f) => frames.push(f);
  globalThis.cancelAnimationFrame = () => {};
  try {
    l.v.scrolled();
    while (frames.length) frames.shift()();
    const writes = el.writes;
    await new Promise((r) => setTimeout(r, 50));
    assert.ok(frames.length > 0, "asked for");
    frames.shift()();
    assert.equal(el.writes, writes, "not on the first frame");
    el.scrollBy(-240);
    while (frames.length) frames.shift()();
    assert.equal(el.writes, writes, "nor on the second, the scroll moved since");
    assert.notEqual(l.v.bias(), 0);
  } finally {
    globalThis.requestAnimationFrame = raf;
    globalThis.cancelAnimationFrame = caf;
  }
  l.dispose();
});

test("a scroll over a list that did not change asks no turn its height again", async () => {
  const el = paneFor(mixed(2000), { width: 390, height: 844 });
  let keys = 0;
  const [items] = solid.createSignal(el.turns.map((t) => ({ k: t.k })));
  let v;
  const root = solid.createRoot((d) => {
    v = useVirtual({ items, key: (t) => (keys++, t.k), scroller: () => el, atEnd: () => false, idleMs: Infinity });
    return d;
  });
  el.list = v;
  await settle();
  // Down and up over turns all measured by now.
  for (const by of [300, 300, 300, -300, -300, -300]) {
    el.scrollBy(by);
    v.scrolled();
    await settle(4);
  }
  keys = 0;
  for (let i = 0; i < 20; i++) {
    el.scrollBy(i % 2 ? -200 : 200);
    v.scrolled();
    await settle(3);
  }
  assert.ok(keys < 20 * 60, `keys read for 20 scrolls over 2,000 turns: ${keys}`);
  root();
});

test("older history pending, the window's first turn waits until the screen is near it, however far ahead the rest are drawn; with none pending it is drawn with them", () =>
  onClock(async (at) => {
    for (const pending of [true, false]) {
      const el = paneFor(mixed(120), { width: 390, height: 844 });
      const l = await openedAtEnd(el, { estimateItem: (item) => 2 * el.turns.find((t) => t.k === item.k).h, older: () => (pending ? 1 : 0) });
      let first = null;
      for (let i = 0; i < 2000 && el.scrollTop > 0 && first === null; i++) {
        at.t += 16;
        el.scrollBy(-100);
        l.v.scrolled();
        await settle(2);
        // How far above the screen's top the first turn's end is, the first look that drew it.
        if (l.v.span().start === 0) first = -el.at("t0") - el.turns[0].h;
      }
      if (pending) assert.ok(first <= 1055 + 100, `drawn with the screen near it: ${first}`);
      else assert.ok(first > 1500, `drawn well ahead: ${first}`);
      l.dispose();
    }
  }));
