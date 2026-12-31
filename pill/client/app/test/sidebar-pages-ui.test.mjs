// Sidebar Pages (S3): `pill.ui.kanban`'s `Move to…`, the way to move a card with no drag (keys, touch, assistive
// tech: WCAG 2.2 SC 2.5.7). A `[data-kanban-move]` control in a card, or `moveTo(card)`, asks the app's own picker
// (`pill.select`) for one of the other columns and tells `onMove` the way a drag does.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";
import { Doc, El, FakeEvent, flush, Target } from "./sidebar-pages-dom.mjs";

const { makeUi } = await load("sidebar-pages/ui");
const ui = makeUi();

/** One compound selector (`tag.class[attr][attr="v"]`) against one element. */
function compound(el, c) {
  const m = /^([a-z0-9-]*)((?:\.[\w-]+)*)((?:\[[^\]]+\])*)$/i.exec(c);
  if (!m) throw new Error(`the stand-in DOM cannot match ${c}`);
  if (m[1] && el.tagName.toLowerCase() !== m[1].toLowerCase()) return false;
  for (const cls of m[2].split(".").filter(Boolean)) if (!el.classList.contains(cls)) return false;
  for (const a of m[3].match(/\[[^\]]+\]/g) ?? []) {
    const [, name, val] = /^\[([\w-]+)(?:=["']?([^"'\]]*)["']?)?\]$/.exec(a);
    if (!el.hasAttribute(name)) return false;
    if (val !== undefined && el.getAttribute(name) !== val) return false;
  }
  return true;
}

/** Selector lists with descendant parts, as the kanban helper writes them. */
function matchesSel(el, sel) {
  return sel.split(",").some((s) => {
    const parts = s.trim().split(/\s+/);
    if (!compound(el, parts.at(-1))) return false;
    let at = el.parentElement;
    for (let i = parts.length - 2; i >= 0; i--) {
      while (at && !compound(at, parts[i])) at = at.parentElement;
      if (!at) return false;
      at = at.parentElement;
    }
    return true;
  });
}

class RichEl extends El {
  closest(sel) {
    for (let at = this; at; at = at.parentElement) if (matchesSel(at, sel)) return at;
    return null;
  }
  querySelectorAll(sel) {
    const out = [];
    const walk = (n) => n.children.forEach((c) => (matchesSel(c, sel) && out.push(c), walk(c)));
    walk(this);
    return out;
  }
  contains(n) {
    for (let at = n; at; at = at.parentElement) if (at === this) return true;
    return false;
  }
}

function board({ select } = {}) {
  const doc = new Doc();
  doc.createElement = (tag) => new RichEl(doc, tag);
  const asked = [];
  doc.defaultView = select === null ? {} : { pill: { select: (o) => (asked.push(o), select ? select(o) : Promise.resolve(null)) } };
  const el = (tag, attrs = {}, text = "", ...kids) => {
    const e = doc.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) k === "class" ? (e.className = v) : e.setAttribute(k, v);
    if (text) e.textContent = text;
    e.append(...kids);
    return e;
  };
  const moveBtn = el("button", { "data-kanban-move": "" }, "Move");
  const moveSpan = el("span", { "data-kanban-move": "" }, "Move");
  const root = el(
    "div",
    { class: "u-kanban" },
    "",
    el("div", { class: "u-kanban-seg" }, "", el("button", { "data-col": "todo" }, "To do"), el("button", { "data-col": "doing" }, "Doing")),
    el("section", { class: "u-kcol", "data-col": "todo" }, "", el("header", {}, "To do"), el("article", { class: "u-kcard", "data-id": "c1" }, "Fix the build", moveBtn), el("article", { class: "u-kcard", "data-id": "c2" }, "Write notes", moveSpan)),
    el("section", { class: "u-kcol", "data-col": "doing", "data-label": "In progress" }, "", el("header", {}, "Doing")),
    el("section", { class: "u-kcol", "data-col": "done" }, "", el("header", {}, "  Done \n")),
  );
  doc.body.append(root);
  const moves = [];
  const k = ui.kanban(root, { onMove: (...a) => moves.push(a) });
  return { doc, root, k, moves, asked, moveBtn, moveSpan };
}

test("moveTo asks the app's picker for one of the other columns, and tells onMove as a drag does", async () => {
  const b = board({ select: async () => "done" });
  assert.equal(typeof b.k.moveTo, "function");
  assert.equal(await b.k.moveTo("c1"), "done");
  assert.deepEqual(b.asked, [{ title: "Move to", options: [{ id: "doing", label: "Doing" }, { id: "done", label: "Done" }] }], "the card's own column is not offered");
  assert.deepEqual(b.moves, [["c1", "done", null]], "card, column, and null: the end of the column");
});

test("what the picker answers: an id, { id } or a list; nothing, the same column or an unknown one moves nothing", async () => {
  for (const [answer, want] of [
    [{ id: "doing" }, "doing"],
    [["done"], "done"],
    [null, null],
    ["todo", null],
    ["nope", null],
    [{ id: 3 }, null],
  ]) {
    const b = board({ select: async () => answer });
    assert.equal(await b.k.moveTo("c2"), want, JSON.stringify(answer));
    assert.deepEqual(b.moves, want ? [["c2", want, null]] : []);
  }
});

test("a [data-kanban-move] control: a click, or Enter / Space on one that is not a button", async () => {
  const b = board({ select: async () => "doing" });
  const click = new FakeEvent("click", { target: b.moveBtn });
  b.root.dispatchEvent(click);
  assert.ok(click.defaultPrevented);
  await flush();
  assert.deepEqual(b.moves, [["c1", "doing", null]]);

  // A <button> turns Enter into a click itself: its keydown is left alone (no second ask).
  b.root.dispatchEvent(new FakeEvent("keydown", { key: "Enter", target: b.moveBtn }));
  await flush();
  assert.equal(b.asked.length, 1);

  // Any other control is given a role and a tab stop, and the keys.
  assert.equal(b.moveSpan.getAttribute("role"), "button");
  assert.equal(b.moveSpan.getAttribute("tabindex"), "0");
  assert.equal(b.moveBtn.getAttribute("role"), null, "a button is already one");
  for (const key of ["Enter", " "]) {
    const e = new FakeEvent("keydown", { key, target: b.moveSpan });
    b.root.dispatchEvent(e);
    assert.ok(e.defaultPrevented, key);
  }
  b.root.dispatchEvent(new FakeEvent("keydown", { key: "a", target: b.moveSpan }));
  await flush();
  assert.deepEqual(b.moves.slice(1), [["c2", "doing", null], ["c2", "doing", null]]);
  assert.equal(b.asked.length, 3);
});

test("no picker, a closed picker or an unknown card: nothing moves, and a click never throws", async () => {
  const none = board({ select: null });
  await assert.rejects(none.k.moveTo("c1"), /pill\.select/);
  none.root.dispatchEvent(new FakeEvent("click", { target: none.moveBtn }));
  await flush();
  assert.deepEqual(none.moves, []);

  const closed = board({ select: () => Promise.reject(new Error("closed")) });
  closed.root.dispatchEvent(new FakeEvent("click", { target: closed.moveBtn }));
  await flush();
  assert.deepEqual(closed.moves, []);

  const b = board({ select: async () => "done" });
  await assert.rejects(b.k.moveTo("c9"), /no card/);
  assert.equal(b.asked.length, 0);
});

test("the column switcher still switches, and destroy lets go of both", async () => {
  const b = board();
  const seg = b.root.querySelectorAll(".u-kanban-seg [data-col]")[1];
  b.root.dispatchEvent(new FakeEvent("click", { target: seg }));
  const cols = b.root.querySelectorAll(".u-kcol");
  assert.deepEqual(cols.map((c) => c.getAttribute("data-active")), ["false", "true", "false"]);
  assert.equal(seg.getAttribute("aria-pressed"), "true");
  b.k.destroy();
  assert.equal(b.root.count("click"), 0);
  assert.equal(b.root.count("keydown"), 0);
});

// Where the browser starts no drag of its own (iPadOS Safari, its home-screen app, a phone): a card drags on its pointer
// (waves/active #26877). A mouse or a trackpad after 10px, a finger once held still 350ms; the column under the pointer
// is marked as a drag's is, and the release tells `onMove` as a drop does. A drag the browser does start, Escape and a
// cancelled pointer let it go; a quick finger is a scroll; a press on `Move to…` is that control's.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
/** The board with a point-to-column map for `elementFromPoint`: x under 100 is To do, under 200 Doing, else Done. */
function pointerBoard() {
  const b = board();
  const cols = b.root.querySelectorAll(".u-kcol");
  b.doc.elementFromPoint = (x) => (x < 100 ? cols[0] : x < 200 ? cols[1] : cols[2]);
  b.cards = b.root.querySelectorAll(".u-kcard[data-id]");
  b.cols = cols;
  b.drops = () => cols.map((c) => c.getAttribute("data-drop"));
  const at = (type, x, y, more = {}) => new FakeEvent(type, { pointerId: 7, pointerType: "mouse", button: 0, isPrimary: true, clientX: x, clientY: y, ...more });
  b.down = (target, x, y, more) => b.root.dispatchEvent(Object.assign(at("pointerdown", x, y, more), { target }));
  b.move = (x, y, more) => b.doc.dispatchEvent(at("pointermove", x, y, more));
  b.up = (x, y, more) => b.doc.dispatchEvent(at("pointerup", x, y, more));
  return b;
}

test("a card dragged on a trackpad's pointer (no drag of the browser's own) moves to the column it is let go over", async () => {
  const b = pointerBoard();
  b.down(b.cards[0], 50, 30);
  b.move(53, 31);
  assert.equal(b.cards[0].getAttribute("data-dragging"), null, "a 3px wobble is still a press");
  b.move(150, 40);
  assert.equal(b.cards[0].getAttribute("data-dragging"), "true", "lifted past 10px");
  assert.deepEqual(b.drops(), [null, "true", null], "the column under the pointer marked");
  b.move(250, 40);
  assert.deepEqual(b.drops(), [null, null, "true"], "one column marked at a time");
  b.up(250, 100);
  assert.deepEqual(b.moves, [["c1", "done", null]], "told as a drop is: the card, the column, the card it now sits before");
  assert.equal(b.cards[0].getAttribute("data-dragging"), null);
  assert.deepEqual(b.drops(), [null, null, null], "no mark left");
  // Its release is no click on what it ended over.
  const click = new FakeEvent("click", { target: b.cards[1] });
  b.doc.dispatchEvent(click);
  assert.equal(click.defaultPrevented, true, "the click a drag ends in is swallowed");

  step("within its own column, above a card: before it");
  b.down(b.cards[1], 50, 30);
  b.move(50, 60);
  b.up(50, 0);
  assert.deepEqual(b.moves.at(-1), ["c2", "todo", "c1"]);
});

test("a finger held 350ms drags a card; a quick finger scrolls; the browser's own drag, Escape or a cancel let it go", async () => {
  const b = pointerBoard();
  const finger = { pointerType: "touch" };
  step("a quick finger: no drag, nothing moved");
  b.down(b.cards[0], 50, 30, finger);
  b.move(50, 80, finger);
  await sleep(400);
  b.move(150, 80, finger);
  b.up(150, 80, finger);
  assert.equal(b.cards[0].getAttribute("data-dragging"), null);
  assert.deepEqual(b.moves, []);

  step("held, then moved: dragged, and the board is not scrolled under it");
  b.down(b.cards[0], 50, 30, finger);
  await sleep(400);
  const tm = new FakeEvent("touchmove", { cancelable: true });
  b.root.dispatchEvent(tm);
  assert.equal(tm.defaultPrevented, true, "a held finger's move is refused as a pan");
  b.move(150, 40, finger);
  assert.deepEqual(b.drops(), [null, "true", null]);
  b.up(150, 100, finger);
  assert.deepEqual(b.moves, [["c1", "doing", null]]);

  for (const [what, end] of [
    ["the browser's own drag", () => b.doc.dispatchEvent(new FakeEvent("dragstart"))],
    ["Escape", () => b.doc.dispatchEvent(new FakeEvent("keydown", { key: "Escape" }))],
    ["a cancelled pointer", () => b.doc.dispatchEvent(new FakeEvent("pointercancel", { pointerId: 7 }))],
  ]) {
    step(`${what} lets it go`);
    b.down(b.cards[1], 50, 30);
    b.move(250, 40);
    assert.equal(b.cards[1].getAttribute("data-dragging"), "true");
    end();
    assert.equal(b.cards[1].getAttribute("data-dragging"), null);
    assert.deepEqual(b.drops(), [null, null, null]);
    b.up(250, 40);
    assert.equal(b.moves.length, 1, `nothing moved after ${what}`);
  }

  step("a press on Move to… is that control's, never a drag");
  b.down(b.moveBtn, 50, 30);
  b.move(250, 40);
  assert.equal(b.cards[0].getAttribute("data-dragging"), null);
  b.up(250, 40);
  assert.equal(b.moves.length, 1);

  step("destroy lets go of the pointer too");
  b.k.destroy();
  assert.equal(b.root.count("pointerdown"), 0);
  assert.equal(b.root.count("touchmove"), 0);
});

test("a lost mouse release lets the card go; only its own pointer's cancel ends it; a drop never leaves the board's drag stuck", async () => {
  const b = pointerBoard();
  step("a mouse whose release was lost: its next move, no button down, lets go and moves nothing");
  b.down(b.cards[0], 50, 30, { buttons: 1 });
  b.move(150, 40, { buttons: 1 });
  assert.equal(b.cards[0].getAttribute("data-dragging"), "true");
  b.move(250, 40, { buttons: 0 });
  assert.equal(b.cards[0].getAttribute("data-dragging"), null);
  assert.deepEqual(b.drops(), [null, null, null]);
  b.up(250, 40, { buttons: 0 });
  assert.deepEqual(b.moves, []);

  step("another pointer's cancel leaves the drag alone");
  b.down(b.cards[0], 50, 30, { buttons: 1 });
  b.move(150, 40, { buttons: 1 });
  b.doc.dispatchEvent(new FakeEvent("pointercancel", { pointerId: 99 }));
  assert.equal(b.cards[0].getAttribute("data-dragging"), "true");
  b.up(150, 100, { buttons: 0 });
  assert.deepEqual(b.moves, [["c1", "doing", null]]);

  step("an HTML drop whose dragend never reaches the board: the next pointer press still drags");
  b.root.dispatchEvent(new FakeEvent("dragstart", { target: b.cards[1] }));
  b.root.dispatchEvent(new FakeEvent("drop", { target: b.cols[2], clientY: 100 }));
  assert.equal(b.cards[1].getAttribute("data-dragging"), null, "let go on the drop");
  b.down(b.cards[1], 50, 30, { buttons: 1 });
  b.move(150, 40, { buttons: 1 });
  assert.equal(b.cards[1].getAttribute("data-dragging"), "true", "the pointer's drag is not refused");
  b.up(150, 100, { buttons: 0 });
  assert.equal(b.moves.at(-1)[0], "c2");
});

// A board wider than its frame (an iPad's): a card held near a side scrolls the board that way, faster the nearer, until
// it is let go or the board ends.
/** `pointerBoard` in a 600px-wide scroller (1200px of columns, or `wide`) at x 100, its frames run by hand 16ms apart. */
function wideBoard({ wide = 1200, rtl = false, overflowX = "auto", snap = "x proximity" } = {}) {
  const b = pointerBoard();
  const [lo, hi] = rtl ? [600 - wide, 0] : [0, wide - 600];
  let left = 0;
  Object.assign(b.root, { clientWidth: 600, scrollWidth: wide, getBoundingClientRect: () => ({ left: 100, right: 700, top: 0, bottom: 400, width: 600, height: 400 }) });
  Object.defineProperty(b.root, "scrollLeft", { get: () => left });
  b.root.scrollBy = (o) => {
    assert.equal(o.behavior, "instant", "never eased by a Page's own scroll-behavior");
    left = Math.max(lo, Math.min(hi, left + o.left));
  };
  b.root.style.scrollSnapType = snap;
  b.cols.forEach((c, i) => {
    const at = () => (rtl ? 700 - (i + 1) * (wide / 3) : 100 + i * (wide / 3)) - left;
    c.getBoundingClientRect = () => ({ left: at(), right: at() + wide / 3, top: 0, bottom: 400, width: wide / 3, height: 400 });
  });
  b.win = new Target();
  const due = new Map();
  let ids = 0;
  let now = 1000;
  Object.assign(b.doc.defaultView, {
    innerWidth: 800,
    addEventListener: (...a) => b.win.addEventListener(...a),
    removeEventListener: (...a) => b.win.removeEventListener(...a),
    getComputedStyle: (e) => ({ overflowX: e === b.root ? overflowX : "visible", scrollSnapType: e === b.root ? e.style.scrollSnapType : "none" }),
    requestAnimationFrame: (fn) => (due.set(++ids, fn), ids),
    cancelAnimationFrame: (id) => due.delete(id),
  });
  b.due = due;
  /** Runs `n` frames; answers how far the board scrolled in them. */
  b.frames = (n) => {
    const was = left;
    for (let i = 0; i < n; i++) {
      now += 16;
      const fns = [...due.values()];
      due.clear();
      for (const fn of fns) fn(now);
    }
    return left - was;
  };
  return b;
}

test("a card held near a side scrolls a wide board that way, faster the nearer, and stops away from it and at its end", () => {
  const b = wideBoard();
  b.down(b.cards[0], 400, 30);
  b.move(420, 30);
  assert.equal(b.frames(5), 0, "away from the sides: still");
  assert.equal(b.due.size, 0, "and no frame left running");
  b.move(650, 30);
  const slow = b.frames(10);
  b.move(695, 30);
  const fast = b.frames(10);
  assert.ok(slow > 0 && fast > slow * 2, `rising towards the edge: ${slow} then ${fast}`);
  assert.equal(b.root.style.scrollSnapType, "none", "no snapping back while it scrolls");
  b.move(400, 30);
  assert.equal(b.frames(5), 0, "moved away: stops");
  b.move(790, 30);
  b.frames(200);
  assert.equal(b.root.scrollLeft, 600, "past the edge, as far as the board goes");
  assert.equal(b.due.size, 0, "at its end no frame is left running");
  b.move(105, 30);
  assert.ok(b.frames(10) < 0, "and back by the other side");
  b.up(105, 30);
});

test("a right-to-left board scrolls by its left side first, and back by its right", () => {
  const b = wideBoard({ rtl: true });
  b.down(b.cards[0], 400, 30);
  b.move(695, 30);
  assert.equal(b.frames(10), 0, "it starts at its right end");
  b.move(105, 30);
  b.frames(200);
  assert.equal(b.root.scrollLeft, -600);
  b.move(695, 30);
  assert.ok(b.frames(10) > 0);
  b.up(695, 30);
});

test("the column that comes under a still pointer is marked, and the release drops there", () => {
  const b = wideBoard();
  b.doc.elementFromPoint = (x) => b.cols[Math.min(2, Math.floor((x - 100 + b.root.scrollLeft) / 400))];
  b.down(b.cards[0], 300, 30);
  b.move(690, 30);
  assert.deepEqual(b.drops(), [null, "true", null]);
  b.frames(100);
  assert.deepEqual(b.drops(), [null, null, "true"], "marked with no move of the pointer");
  b.up(690, 100);
  assert.deepEqual(b.moves, [["c1", "done", null]]);
});

test("every way a drag ends stops the scroll and gives the board its snapping back", () => {
  for (const [what, end] of [
    ["the release", (b) => b.up(695, 30)],
    ["a cancelled pointer", (b) => b.doc.dispatchEvent(new FakeEvent("pointercancel", { pointerId: 7 }))],
    ["Escape", (b) => b.doc.dispatchEvent(new FakeEvent("keydown", { key: "Escape" }))],
    ["the browser's own drag", (b) => b.doc.dispatchEvent(new FakeEvent("dragstart"))],
    ["the window losing focus", (b) => b.win.dispatchEvent(new FakeEvent("blur"))],
    ["a mouse release that was lost", (b) => b.move(695, 30, { buttons: 0 })],
    ["destroy", (b) => b.k.destroy()],
  ]) {
    const b = wideBoard();
    b.down(b.cards[0], 400, 30);
    b.move(695, 30);
    assert.ok(b.frames(5) > 0, what);
    assert.equal(b.due.size, 1);
    end(b);
    assert.equal(b.due.size, 0, `${what}: its frame called off`);
    assert.equal(b.frames(5), 0, what);
    assert.equal(b.root.style.scrollSnapType, "x proximity", what);
    assert.deepEqual(b.drops(), [null, null, null], what);
    assert.equal(b.win.count("blur"), 0, `${what}: the window heard no more`);
  }
});

test("a column stays marked as the board scrolls under it: written once, and never lost to the gap beside it", () => {
  const b = wideBoard({ snap: "none" });
  let writes = 0;
  for (const c of b.cols) {
    const { setAttribute, removeAttribute } = c;
    c.setAttribute = (k, v) => ((writes += k === "data-drop"), setAttribute.call(c, k, v));
    c.removeAttribute = (k) => ((writes += k === "data-drop"), removeAttribute.call(c, k));
  }
  b.doc.elementFromPoint = () => b.cols[1];
  b.down(b.cards[0], 400, 30);
  b.move(695, 30);
  assert.ok(b.frames(20) > 0);
  assert.equal(writes, 1, "once, for twenty frames over one column");

  step("the 12px between two columns come under the pointer: one of the two, never neither");
  b.doc.elementFromPoint = () => b.root;
  const at = (c, l, r) => (c.getBoundingClientRect = () => ({ left: l, right: r, top: 0, bottom: 400, width: r - l, height: 400 }));
  at(b.cols[0], 100, 380);
  at(b.cols[1], 392, 688);
  at(b.cols[2], 700, 980);
  b.move(694, 30);
  assert.deepEqual(b.drops(), [null, "true", null]);
  step("under a short column, or past the last, is no column");
  b.move(694, 500);
  assert.deepEqual(b.drops(), [null, null, null]);
  b.move(1000, 30);
  assert.deepEqual(b.drops(), [null, null, null]);
  b.move(694, 30);
  b.up(694, 30);
  assert.deepEqual(b.moves, [["c1", "doing", null]], "let go over the gap, it still lands");
});

test("a snapping board let go of part-way brings the column the card went to whole into view; one that does not snap stays put", () => {
  // Three 400px columns in 600px: 60px along, the second one is 60px short of whole at the right.
  const along = (b, x) => {
    b.down(b.cards[0], 400, 30);
    b.move(x, 30);
    while (Math.abs(b.root.scrollLeft) < 60) b.frames(1);
    return b.root.scrollLeft;
  };
  const b = wideBoard();
  b.doc.elementFromPoint = () => b.cols[1];
  assert.ok(along(b, 695) < 200);
  b.up(695, 30);
  assert.equal(b.root.scrollLeft, 200, "its far side at the board's");
  assert.equal(b.root.style.scrollSnapType, "x proximity");

  const rtl = wideBoard({ rtl: true });
  rtl.doc.elementFromPoint = () => rtl.cols[1];
  assert.ok(along(rtl, 105) > -200);
  rtl.up(105, 30);
  assert.equal(rtl.root.scrollLeft, -200);

  const still = wideBoard({ snap: "none" });
  still.doc.elementFromPoint = () => still.cols[1];
  const was = along(still, 695);
  still.up(695, 30);
  assert.equal(still.root.scrollLeft, was);

  step("called off, or let go over no column: nothing to show");
  const off = wideBoard();
  off.doc.elementFromPoint = () => null;
  const left = along(off, 695);
  off.up(695, 30);
  assert.equal(off.root.scrollLeft, left);
});

test("a pressed card is not the browser's to drag under a finger, a pen or on a touch device; a mouse on a desk keeps it", async () => {
  const press = (b, i = 0) => b.cards[i].getAttribute("data-press");
  for (const [what, more, pointer, want] of [
    ["a finger", { pointerType: "touch" }, "fine", "true"],
    ["a pen", { pointerType: "pen" }, "fine", "true"],
    ["an iPad's trackpad", {}, "coarse", "true"],
    ["a mouse on a desk", {}, "fine", null],
  ]) {
    const b = pointerBoard();
    b.doc.documentElement.setAttribute("data-pointer", pointer);
    b.down(b.cards[0], 50, 30, more);
    assert.equal(press(b), want, what);
    assert.equal(press(b, 1), null, `${what}: only the card pressed`);
    b.up(50, 30, more);
    assert.equal(press(b), null, `${what}: given back`);
  }

  const finger = { pointerType: "touch" };
  const b = pointerBoard();
  step("a finger that scrolls gives it back at once");
  b.down(b.cards[0], 50, 30, finger);
  b.move(50, 60, finger);
  assert.equal(press(b), null);

  step("a hold is seen as it takes, before the finger moves; let go there, nothing moved");
  b.down(b.cards[0], 50, 30, finger);
  assert.equal(b.cards[0].getAttribute("data-dragging"), null);
  await sleep(400);
  assert.equal(b.cards[0].getAttribute("data-dragging"), "true");
  b.up(50, 30, finger);
  assert.equal(b.cards[0].getAttribute("data-dragging"), null);
  assert.equal(press(b), null);
  assert.deepEqual(b.moves, []);
});

test("a card picked up beside a side scrolls only once carried towards it, or away and back; a board that fits never does", () => {
  const b = wideBoard();
  b.down(b.cards[0], 680, 30);
  b.move(680, 60);
  assert.equal(b.frames(10), 0, "lifted straight down in the last column on screen");
  b.move(690, 60);
  assert.ok(b.frames(10) > 0, "carried towards the side");
  b.up(690, 60);

  const back = wideBoard();
  back.down(back.cards[0], 696, 30);
  back.move(500, 30);
  back.frames(1);
  back.move(696, 30);
  assert.ok(back.frames(10) > 0, "away, then back to where it was picked up");
  back.up(696, 30);

  for (const still of [wideBoard({ wide: 600 }), wideBoard({ overflowX: "visible" })]) {
    still.down(still.cards[0], 400, 30);
    still.move(695, 30);
    assert.equal(still.due.size, 0, "no frame asked for");
    still.up(695, 30);
  }
});

/* ---- a real browser: the kit's own CSS, both writing directions, a board that snaps ---- */

const LIVE = !!(process.env.CHROME || process.env.PLAYWRIGHT_DIR);
let browser = null;
before(async () => {
  if (LIVE) browser = await (await import("./playwright-launch.mjs")).launchBrowser();
});
after(async () => void (await browser?.close()));

const KIT = readFileSync(new URL("../src/sidebar-pages/kit.css", import.meta.url), "utf8");
/** Six columns of the kit's in a page `width` wide, wired; `own`: cards the browser may drag itself (a finger's test). */
async function livePage({ dir = "ltr", width = 560, css = "", own = false, touch = false }) {
  const col = (i) => `<section class="u-kcol" data-col="s${i}"><header>Stage ${i}</header><article class="u-kcard" data-id="c${i}">Card ${i}</article></section>`;
  const page = await browser.newPage({ viewport: { width, height: 700 }, hasTouch: touch });
  await page.setContent(`<!doctype html><html dir="${dir}" data-frame="tablet"><head><style>${KIT} ${css}</style></head>
    <body><div class="u-kanban">${[0, 1, 2, 3, 4, 5].map(col).join("")}</div></body></html>`);
  await page.evaluate(`window.moves = []; (${makeUi.toString()})().kanban(document.querySelector(".u-kanban"), { onMove: (...a) => moves.push(a) });
    if (!${own}) for (const c of document.querySelectorAll(".u-kcard")) c.draggable = false; // As where a browser starts no drag of its own.
    window.board = document.querySelector(".u-kanban");`);
  const box = await page.locator('[data-id="c0"]').boundingBox();
  return { page, x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

test("browser: a card dragged to a side reaches a column that was off screen, left to right and right to left, snapping or not", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  for (const dir of ["ltr", "rtl"]) {
    for (const snap of ["none", "x proximity", "x mandatory"]) {
      const what = `${dir}, scroll-snap-type ${snap}`;
      const { page, x: from, y } = await livePage({ dir, css: `.u-kanban { scroll-snap-type: ${snap}; scroll-behavior: smooth; } .u-kcol { scroll-snap-align: start; }` });
      await page.evaluate(`window.most = 0;
        let was = board.scrollLeft;
        board.addEventListener("scroll", () => { most = Math.max(most, Math.abs(board.scrollLeft - was)); was = board.scrollLeft; });`);
      await page.mouse.move(from, y);
      await page.mouse.down();
      const x = dir === "rtl" ? 6 : 554;
      await page.mouse.move(x, y, { steps: 6 });
      await page.waitForFunction(() => {
        const b = document.querySelector(".u-kanban");
        return Math.abs(b.scrollLeft) >= b.scrollWidth - b.clientWidth - 1 && document.querySelector('[data-col="s5"]').getAttribute("data-drop") === "true";
      }, null, { timeout: 10000 });
      const most = await page.evaluate(() => window.most);
      assert.ok(most > 0 && most < 140, `${what}: it glides, never a column at a time: ${most}px at most between two scrolls`);
      await page.mouse.up();
      assert.deepEqual(await page.evaluate(() => moves.map((m) => m.slice(0, 2))), [["c0", "s5"]], what);
      const at = () => page.evaluate(() => document.querySelector(".u-kanban").scrollLeft);
      const end = await at();
      assert.ok(dir === "rtl" ? end < -500 : end > 500, `${what}: scrolled to ${end}`);
      await page.waitForTimeout(400);
      assert.ok(Math.abs((await at()) - end) <= 1, `${what}: still once let go`);
      assert.equal(await page.evaluate(() => document.querySelector(".u-kanban").style.scrollSnapType), "", what);
      await page.close();
    }
  }
});

test("browser: a snapping board let go of part-way settles with the column the card went to whole in view", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  // As the Sales Pipeline's: whole columns, two at a time. Let go a quarter of a column along, the nearest place to
  // snap to is back where the column just reached is out of sight.
  const css = ".u-kanban { grid-auto-columns: calc((100% - 8px) / 2); gap: 8px; scroll-snap-type: x proximity; } .u-kcol { min-width: 0; scroll-snap-align: start; }";
  for (const dir of ["ltr", "rtl"]) {
    const { page, x, y } = await livePage({ dir, css });
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(dir === "rtl" ? 30 : 530, y, { steps: 5 });
    await page.waitForFunction(() => Math.abs(board.scrollLeft) > board.clientWidth * 0.62, null, { polling: "raf" });
    await page.mouse.up();
    const seen = () => page.evaluate(() => {
      const b = board.getBoundingClientRect();
      const c = document.querySelector(`[data-col="${moves[0][1]}"]`).getBoundingClientRect();
      return { left: board.scrollLeft, part: (Math.min(b.right, c.right) - Math.max(b.left, c.left)) / c.width };
    });
    const first = await seen();
    assert.ok(first.part > 0.98, `${dir}: ${Math.round(first.part * 100)}% of it in view`);
    await page.waitForTimeout(400);
    assert.ok(Math.abs((await seen()).left - first.left) <= 1, `${dir}: and still from then on`);
    await page.close();
  }
});

test("browser: a finger's long hold carries a card to a column off screen, and the browser may not drag it meanwhile", { skip: !LIVE && "set CHROME for the browser lane" }, async (t) => {
  if ((await import("./playwright-launch.mjs")).BROWSER !== "chromium") return t.skip("fingers are sent over Chromium's own protocol");
  const { page, x, y } = await livePage({ own: true, touch: true });
  const cdp = await page.context().newCDPSession(page);
  const touch = (type, at) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: at === undefined ? [] : [{ x: at, y, id: 1 }] });
  const card = () => page.evaluate(() => {
    const c = document.querySelector('[data-id="c0"]');
    return [getComputedStyle(c).webkitUserDrag, c.dataset.dragging ?? null];
  });
  assert.deepEqual(await card(), ["element", null]);
  await touch("touchStart", x);
  assert.deepEqual(await card(), ["none", null]);
  await page.waitForTimeout(700);
  assert.deepEqual(await card(), ["none", "true"], "lifted while still held in place");
  for (let i = 1; i <= 8; i++) await touch("touchMove", x + ((554 - x) * i) / 8);
  await page.waitForFunction(() => document.querySelector('[data-col="s5"]').getAttribute("data-drop") === "true", null, { timeout: 10000 });
  await touch("touchEnd");
  assert.deepEqual(await page.evaluate(() => moves.map((m) => m.slice(0, 2))), [["c0", "s5"]]);
  assert.deepEqual(await card(), ["element", null], "given back");
  await page.close();
});
