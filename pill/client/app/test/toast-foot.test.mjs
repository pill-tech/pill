// Where a toast about an answer stands while an ask is open (`kit/toastFoot.ts`), with no page: in the answer bar's own
// room, or a pill over the page clear of what is pressed there; and which of its actions give way as it narrows.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const { footPlace, lineRanks, FOOT_GAP, FOOT_OFF, FOOT_PILL, FOOT_CARD } = await load("kit/toastFoot");

const box = (left, top, right, bottom) => ({ left, top, right, bottom });
/** The reading pane beside the Inbox's list at 1440 x 900, its bar docked on its foot. */
const beside = (more = {}) => ({ pane: box(722, 0, 1440, 900), measure: 752, side: 16, lead: 10, bar: box(722, 846, 1440, 900), had: 0, holds: true, clear: [], ...more });

test("in the bar: on the column, in the room the bar makes at its top, its foot where it was", () => {
  const at = footPlace(beside(), 32);
  assert.deepEqual(at, { on: "bar", left: 738, top: 846 - 40 + 10, width: 686, room: 32 + FOOT_GAP, bare: false });
  // The room made: the bar's top is 40 higher, and the toast has not moved.
  assert.deepEqual(footPlace(beside({ bar: box(722, 806, 1440, 900), had: 40 }), 32), at);
  // A taller one (a fault on two lines) takes more room, upward.
  const two = footPlace(beside({ bar: box(722, 806, 1440, 900), had: 40 }), 44);
  assert.equal(two.room, 52);
  assert.equal(two.top, 846 - 52 + 10);
});

test("in a wide pane it keeps the ask's own column", () => {
  const at = footPlace(beside({ pane: box(340, 0, 1440, 900), bar: box(340, 846, 1440, 900) }), 32);
  assert.equal(at.width, 752);
  assert.equal(at.left, 340 + (1100 - 752) / 2);
});

test("over the page: a pill in the middle, on the foot, one width whatever it says", () => {
  const at = footPlace(beside({ bar: null, holds: false }), 44);
  assert.deepEqual(at, { on: "page", left: 738 + (686 - FOOT_PILL) / 2, top: 900 - FOOT_OFF - 44, width: FOOT_PILL, room: 0, bare: true });
  const phone = footPlace(beside({ pane: box(0, 0, 390, 844), bar: null, holds: false }), 44);
  assert.deepEqual([phone.left, phone.width], [16, 358]);
});

test("over the page it stands clear of a bar that comes into view, and of each main button", () => {
  const phone = { pane: box(0, 0, 390, 844), holds: false };
  // Below the fold: nothing to clear. Coming into view: over it.
  assert.equal(footPlace(beside({ ...phone, bar: box(0, 900, 390, 970) }), 44).top, 844 - 12 - 44);
  const over = footPlace(beside({ ...phone, bar: box(0, 800, 390, 870) }), 44);
  assert.equal(over.top + 44, 800 - FOOT_OFF);
  assert.equal(over.bare, false);
  // One button on the foot and one just over it: past both, in whatever order they are said.
  const [a, b] = [box(100, 790, 200, 834), box(100, 720, 200, 764)];
  for (const clear of [[a, b], [b, a]]) assert.equal(footPlace(beside({ ...phone, bar: null, clear }), 44).top + 44, 720 - FOOT_OFF);
  // One beside it, off its own width, is left alone.
  assert.equal(footPlace(beside({ bar: null, holds: false, clear: [box(722, 850, 800, 890)] }), 44).bare, true);
});

test("its Details open it is a card over the page, at the column's end, and the bar makes no room", () => {
  const at = footPlace(beside(), 200, { card: true });
  assert.deepEqual([at.on, at.room, at.width], ["page", 0, FOOT_CARD]);
  assert.equal(at.left + at.width, 738 + 686);
  assert.equal(at.top + 200, 846 - FOOT_OFF);
  assert.equal(footPlace(beside(), 200, { card: true, rtl: true }).left, 738);
  // Taller than the page: its top is still on it.
  assert.equal(footPlace(beside(), 1200, { card: true }).top, FOOT_OFF);
});

test("Undo keeps its place at every width; then a quiet link, then the rest", () => {
  assert.deepEqual(lineRanks([{}, { quiet: true }, { undo: true }]), [3, 2, 1]);
  assert.deepEqual(lineRanks([{ undo: true }]), [1]);
  assert.deepEqual(lineRanks([{}, { undo: true }]), [2, 1]);
  // Nothing to take back (dismissed, a fault): what it offers first is what it is for.
  assert.deepEqual(lineRanks([{}, { quiet: true }]), [1, 2]);
  assert.deepEqual(lineRanks([]), []);
});

/** A page with one ask on it: its bar, whose height is `rows` and the room made in it, on the pane's foot or `below` it. */
function askPage({ phone = false, below: at = 0, controls = true, rows = 54 } = {}) {
  let below = at;
  const el = (rect) => ({
    dataset: {},
    vars: {},
    style: { setProperty(k, v) { this.of.vars[k] = v; }, removeProperty(k) { delete this.of.vars[k]; } },
    getBoundingClientRect: rect,
  });
  const box = (left, top, right, bottom) => ({ left, top, right, bottom, width: right - left, height: bottom - top });
  const wide = phone ? 390 : 718;
  const room = () => (bar.dataset.said === undefined ? 0 : parseInt(bar.vars["--akb-said"] ?? "32", 10) + FOOT_GAP);
  const bar = el(() => (phone ? box(0, 844 + below - rows, wide, 844 + below + room()) : box(0, 900 - rows - room(), wide, 900)));
  bar.style.of = bar;
  bar.firstElementChild = controls ? {} : null;
  bar.parentElement = { getBoundingClientRect: () => box(16, 100, wide - 16, 828 + below + room()) };
  const pane = { clientLeft: 0, offsetWidth: wide, clientWidth: wide, getBoundingClientRect: () => box(0, 0, wide, phone ? 844 : 900), querySelector: (s) => (s.startsWith(":scope>.akv-a>:is") ? bar : null), querySelectorAll: () => [] };
  return { bar, pane, phone, grow: (by) => (below += by) };
}
const show = (p) => (globalThis.document = { querySelector: () => p?.pane ?? null, documentElement: { dataset: p?.phone ? { uAt: "phone" } : {} } });

test("the bar an answer brings has its room before anything is measured, once, and one that is not to hold it is as it was", async () => {
  const { ASK_FOOT } = await load("asks/askFoot");
  try {
    const one = askPage();
    show(one);
    ASK_FOOT.ready();
    assert.equal(one.bar.dataset.said, "");
    // A line's own height is the style's (`--akb-said`'s fallback): written, all that is in the bar would be styled again.
    assert.equal(one.bar.vars["--akb-said"], undefined);
    // Measured with the room in it, it says the same place, and nothing is written again.
    const at = footPlace(ASK_FOOT.read(), 32);
    assert.deepEqual([at.on, at.room, at.top], ["bar", 40, 900 - 54 - 40 + 10]);
    ASK_FOOT.room(at.room);
    // The next ask's bar takes it over, and the last one's is as it was.
    const two = askPage();
    show(two);
    ASK_FOOT.ready();
    assert.deepEqual([one.bar.dataset.said, one.bar.vars["--akb-said"], two.bar.dataset.said], [undefined, undefined, ""]);
    assert.equal(ASK_FOOT.read().had, 40);
    ASK_FOOT.room(40);
    // Given back, it eases, and the same bar is not made ready again behind it.
    ASK_FOOT.room(0);
    assert.equal(two.bar.dataset.said, "out");
    ASK_FOOT.ready();
    assert.equal(two.bar.dataset.said, "out");
    // Another raised on the same ask meanwhile stands where the first did: what was still being given back is not counted.
    const again = footPlace(ASK_FOOT.read(), 32);
    assert.deepEqual([again.on, again.room, again.top], ["bar", 40, at.top]);
    ASK_FOOT.room(again.room);
    assert.equal(two.bar.dataset.said, "");
    // Two asks' bars given back one right after the other: neither keeps any of it.
    ASK_FOOT.room(0);
    const three = askPage();
    show(three);
    ASK_FOOT.ready();
    ASK_FOOT.read();
    ASK_FOOT.room(40);
    ASK_FOOT.room(0);
    assert.deepEqual([two.bar.dataset.said, three.bar.dataset.said], [undefined, "out"]);

    // A phone's long ask: its bar is below the fold, so the room goes in the frame it was made in, with nothing to ease.
    const long = askPage({ phone: true, below: 600 });
    show(long);
    ASK_FOOT.ready();
    const page = ASK_FOOT.read();
    assert.equal(page.holds, false);
    ASK_FOOT.room(footPlace(page, 44).room);
    assert.equal(long.bar.dataset.said, undefined);
    // One that ends on the page's foot holds it, the room in it or not.
    const short = askPage({ phone: true });
    show(short);
    assert.equal(ASK_FOOT.read().holds, true);
    ASK_FOOT.ready();
    assert.equal(ASK_FOOT.read().holds, true);
    ASK_FOOT.room(40);
    // Its file drawn, it ends far below: the bar goes with it at once, and is measured where it is now.
    short.grow(500);
    const grown = ASK_FOOT.read();
    assert.deepEqual([grown.holds, grown.had, grown.bar.bottom, short.bar.dataset.said], [false, 0, 1344, undefined]);
    assert.equal(footPlace(grown, 44).top, 844 - FOOT_OFF - 44);

    // A bar with nothing in it yet, and no ask at all.
    const bare = askPage({ controls: false });
    show(bare);
    ASK_FOOT.ready();
    assert.equal(bare.bar.dataset.said, undefined);
    show(null);
    ASK_FOOT.ready();
    assert.equal(ASK_FOOT.read(), null);
    ASK_FOOT.room(0);
  } finally {
    delete globalThis.document;
  }
});

test("placing a toast at the foot styles the card and the bar again, never all that is in them", () => {
  const read = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), "utf8");
  const sheet = read("kit/toast-foot.css");
  for (const p of ["fx", "fy", "fw"]) assert.match(sheet, new RegExp(`@property --u-toast-${p} \\{\\n {2}syntax: "\\*";\\n {2}inherits: false;\\n\\}`), p);
  // The bar's room for a line's own height is the sheet's, so nothing its rows inherit is written for it.
  const line = /const LINE = (\d+);/.exec(read("asks/askFoot.ts"))[1];
  assert.ok(read("asks/ask-view.css").includes(`height:var(--akb-said,${line}px)`));
  assert.ok(sheet.includes(`min-height: ${line}px;`));
});

test("the bar gives its room back once the line has faded, and is as it was once that is over", () => {
  const read = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), "utf8");
  const fade = Number(/\[data-dock\]\[data-leaving\] \{[^}]*opacity (\d+)ms/.exec(read("kit/toast-foot.css"))[1]);
  const [, height, margin] = /\[data-said=out\]::before\{height:0;margin-bottom:-8px;transition:height var\(--u-move\) var\(--u-ease\) (\d+)ms,margin-bottom var\(--u-move\) var\(--u-ease\) (\d+)ms\}/.exec(read("asks/ask-view.css"));
  assert.deepEqual([Number(height), Number(margin)], [fade, fade]);
  const move = Number(/--u-move: (\d+)ms;/.exec(read("design/unified.css"))[1]);
  assert.ok(Number(/const EASE_MS = (\d+);/.exec(read("asks/askFoot.ts"))[1]) > fade + move);
});
