// A reply read flat and whole (md/Words.tsx, design/thread-reading.css): the pure parts, with no page. `isFigure` says
// which cells hold a figure; `markFigures` marks a table's columns of them (never the first, never a column of one);
// `foldCode` cuts a long code block at its height with "Show all N lines" under it, shows one a few lines over whole
// with nothing to press, keeps a block shown whole across a repaint, reads the same however often it is run, and holds
// off while the words are still arriving. The DOM here is the least each helper reads.
// The real app's drawing of them is test/thread-reading-browser.test.mjs.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { loadMany } from "./ts.mjs";

// Everything Words.tsx imports that needs a page or the app's store, stood in for: only its plain functions are read.
const STUBS = {
  "solid-js": "const createEffect = () => {}, createMemo = (f) => f, createSignal = (v) => [() => v, () => {}], getOwner = () => null, onSettled = () => {}, runWithOwner = (_o, f) => f();",
  "@solidjs/web": "const render = () => () => {};",
  "../files/threadFile": "const FILE_HASH = '#/files', fileHref = (u) => u, filesHashOf = () => '', filesPlaceOf = () => null, isFileHref = () => false, isPillFileHref = () => false, parseFileHash = () => null;",
  "./imageRef": "const imageRef = () => null, imageSrc = () => null, imgHook = () => '', mayDraw = () => false;",
  "./lists": "const markLists = () => {};",
  "./LocalImage": "const hubWikiReader = () => null, imageCacheState = () => ({}), inlineImages = () => null, resetImageCache = () => {}, setAttachmentReader = () => {}, setWikiAssetReader = () => {};",
  "../attach/entityMarks": "const hashRefLinks = () => {}, markEntities = () => {}, refreshChip = () => {};",
  "../attach/entities": "const entityLeft = () => false;",
  "../sync": "const the = () => null;",
  "../appearance/store": "const prefsInForce = () => ({});",
  "../kit/Code": "const CopyButton = () => null, WrapButton = () => null;",
  "../shell/Announcer": "const announce = () => {};",
};

const [words, ends] = await loadMany(["md/Words", "thread/heldEnd"], STUBS);

test("a figure: a number with its sign, currency, unit or percent; never an address, a version, a date or a word", () => {
  for (const yes of ["$45.00", "-3%", "−3%", "1.2 s", "14/18", "1,234", "(12)", "  42  ", "100 req", "~5 min", "12:30", "1.5", "1.234.567", "1.234.567,89", "€9", "≈ 40 ms"]) {
    assert.equal(words.isFigure(yes), true, `${JSON.stringify(yes)} is a figure`);
  }
  for (const no of ["", "done", "v1.2", "P1", "#1", "10.20.4.7", "83.110.12.9", "1.2.3", "2026-12-22", "100 requests", "Frankfurt", "n/a"]) {
    assert.equal(words.isFigure(no), false, `${JSON.stringify(no)} is no figure`);
  }
});

/**
 * How often the page is laid out: a write that changes something leaves its layout stale, and the next measure read lays
 * it out again (`block`'s measures, the line height).
 */
const page = {
  stale: false,
  layouts: 0,
  wrote: () => void (page.stale = true),
  read: () => {
    if (page.stale) page.layouts++;
    page.stale = false;
  },
};

/** The least of an element `markFigures` and `foldCode` read: text, attributes, and the children they ask for. */
class El {
  constructor(tag, text = "") {
    this.tagName = tag.toUpperCase();
    this.textContent = text;
    this.attrs = new Map();
    this.children = [];
    this.parent = null;
    this.listeners = {};
    this.style = new Proxy({}, { set: (s, k, v) => ((s[k] ?? "") !== v && page.wrote(), (s[k] = v), true) });
  }
  hasAttribute(n) {
    return this.attrs.has(n);
  }
  getAttribute(n) {
    return this.attrs.has(n) ? this.attrs.get(n) : null;
  }
  setAttribute(n, v) {
    if (this.attrs.get(n) !== String(v)) page.wrote();
    this.attrs.set(n, String(v));
  }
  removeAttribute(n) {
    if (this.attrs.delete(n)) page.wrote();
  }
  toggleAttribute(n, force) {
    const on = force === undefined ? !this.attrs.has(n) : !!force;
    if (on !== this.attrs.has(n)) page.wrote();
    if (on) this.attrs.set(n, "");
    else this.attrs.delete(n);
    return on;
  }
  append(...kids) {
    page.wrote();
    for (const k of kids) {
      k.parent = this;
      this.children.push(k);
    }
  }
  remove() {
    page.wrote();
    if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this);
    this.parent = null;
  }
  addEventListener(type, f) {
    (this.listeners[type] ??= []).push(f);
  }
  click() {
    for (const f of this.listeners.click ?? []) f();
  }
  /** What it was told to say, and whether that reaches what it stands in. */
  dispatchEvent(e) {
    (this.said ??= []).push([e.type, e.bubbles]);
    return true;
  }
  get className() {
    return this.getAttribute("class") ?? "";
  }
  set className(v) {
    this.setAttribute("class", v);
  }
  /** The selectors the helpers ask for, and no others: an unknown one fails the test rather than reading as none. */
  querySelectorAll(sel) {
    const all = [];
    const walk = (e) => {
      for (const c of e.children) {
        all.push(c);
        walk(c);
      }
    };
    walk(this);
    switch (sel) {
      case ".pz-tw table":
        return all.filter((e) => e.tagName === "TABLE" && e.parent?.className === "pz-tw");
      case "tbody > tr":
        return all.filter((e) => e.tagName === "TR" && e.parent?.tagName === "TBODY");
      case "thead th":
        return all.filter((e) => e.tagName === "TH");
      case '[data-markdown="code-block"]':
        return all.filter((e) => e.getAttribute("data-markdown") === "code-block");
      default:
        throw new Error(`no stand-in for querySelectorAll(${sel})`);
    }
  }
  querySelector(sel) {
    switch (sel) {
      case ":scope > pre":
        return this.children.find((c) => c.tagName === "PRE") ?? null;
      case ":scope > .pz-more":
        return this.children.find((c) => c.className === "pz-more") ?? null;
      case "code":
        return this.children.find((c) => c.tagName === "CODE") ?? null;
      default:
        throw new Error(`no stand-in for querySelector(${sel})`);
    }
  }
}

/** A table under its `.pz-tw` box, from a heading row and body rows of cell texts. */
function table(head, body) {
  const root = new El("div"), box = new El("div"), t = new El("table"), thead = new El("thead"), hr = new El("tr"), tbody = new El("tbody");
  box.className = "pz-tw";
  hr.append(...head.map((h) => new El("th", h)));
  thead.append(hr);
  for (const row of body) {
    const tr = new El("tr");
    tr.append(...row.map((c) => new El("td", c)));
    tr.cells = tr.children;
    tbody.append(tr);
  }
  t.append(thead, tbody);
  box.append(t);
  root.append(box);
  const col = (i) => [hr.children[i], ...tbody.children.map((tr) => tr.children[i])].map((c) => c.hasAttribute("data-fig"));
  return { root, col };
}

test("a table's columns of figures are marked, heading and all; the first column, words and a column of one are not", () => {
  const { root, col } = table(
    ["Figure", "Item", "Cost", "Share", "Where", "Mixed"],
    [
      ["12", "Hosting", "$45.00", "-3%", "10.20.4.7", "14"],
      ["13", "Domains", "$9.50", "12%", "83.110.12.9", "n/a"],
      ["14", "Mail", "", "1.2%", "10.20.4.8", "3"],
    ],
  );
  words.markFigures(root);
  assert.deepEqual(col(0), [false, false, false, false], "the first column names its rows: never set to the end");
  assert.deepEqual(col(1), [false, false, false, false], "words");
  assert.deepEqual(col(2), [true, true, true, true], "money, an empty cell among them, marked with its heading");
  assert.deepEqual(col(3), [true, true, true, true], "percents");
  assert.deepEqual(col(4), [false, false, false, false], "addresses are no amounts");
  assert.deepEqual(col(5), [false, false, false, false], "one word among figures unmarks the column");

  const one = table(["Name", "Cost"], [["Hosting", "$45.00"]]);
  words.markFigures(one.root);
  assert.deepEqual(one.col(1), [false, false], "one figure is no column of them");
});

test("marks follow the cells as they change, and come off when a word arrives", () => {
  const t = table(["Name", "Cost"], [["a", "$1"], ["b", "$2"]]);
  words.markFigures(t.root);
  assert.deepEqual(t.col(1), [true, true, true]);
  // A streamed cell changes to words: the column is unmarked on the next paint.
  t.root.children[0].children[0].children[1].children[1].children[1].textContent = "free";
  words.markFigures(t.root);
  assert.deepEqual(t.col(1), [false, false, false]);
});

// ---- foldCode: a page's measures, stood in for ----
const LINE = 20;
let saved;
before(() => {
  saved = { document: globalThis.document, getComputedStyle: globalThis.getComputedStyle };
  globalThis.document = { createElement: (tag) => new El(tag) };
  globalThis.getComputedStyle = () => (page.read(), { lineHeight: `${LINE}px` });
});
after(() => {
  globalThis.document = saved.document;
  globalThis.getComputedStyle = saved.getComputedStyle;
});

/**
 * A fenced block of `lines` lines, drawn `shown` lines tall: what it hides is what its `pre` scrolls past. `pad`: the
 * room under its lines, which a cut block draws none of (thread-reading.css). `rows`: how many rows its lines take, as
 * it is wrapped or its pane resized (`b.rows`). `b.hidden`: in a pane that is not laid out.
 */
function block(lines, shown, pad = 0) {
  const b = new El("div"), pre = new El("pre"), code = new El("code", Array.from({ length: lines }, (_, i) => `line ${i}`).join("\n") + "\n");
  b.setAttribute("data-markdown", "code-block");
  pre.append(code);
  b.rows = lines;
  const tall = () => (page.read(), b.hidden ? 0 : b.rows * LINE + (b.hasAttribute("data-cut") ? 0 : pad));
  // Shown whole (`data-whole`, the stylesheet's `max-height:none`): as tall as its lines.
  Object.defineProperty(pre, "clientHeight", { get: () => (b.hasAttribute("data-whole") ? tall() : Math.min(tall(), shown * LINE)) });
  Object.defineProperty(pre, "scrollHeight", { get: tall, configurable: true });
  // The least it stands, as the page would lay it out: never under what it is held at.
  Object.defineProperty(b, "offsetHeight", { get: () => Math.max(pre.clientHeight, parseFloat(b.style.minHeight || "0")) });
  b.append(pre);
  return b;
}
/** How many times the page is laid out for what `f` reads. */
const layouts = (f) => {
  page.stale = true;
  page.layouts = 0;
  f();
  return page.layouts;
};
const more = (b) => b.children.find((c) => c.className === "pz-more") ?? null;
const state = (b) => ({ cut: b.hasAttribute("data-cut"), whole: b.hasAttribute("data-whole"), says: more(b)?.textContent ?? null, expanded: more(b)?.getAttribute("aria-expanded") ?? null });

test("a long block is cut with Show all N lines; one a few lines over is whole with nothing to press; one that fits is left be", () => {
  const root = new El("div");
  const long = block(120, 24), over = block(30, 24), fits = block(6, 24), bare = new El("div");
  bare.setAttribute("data-markdown", "code-block");
  root.append(long, over, bare, fits);
  const whole = new Set();
  words.foldCode(root, whole);
  assert.deepEqual(state(long), { cut: true, whole: false, says: "Show all 120 lines", expanded: "false" });
  assert.equal(more(long).type, "button");
  assert.deepEqual(state(over), { cut: false, whole: true, says: null, expanded: null }, "6 lines over: shown whole");
  assert.deepEqual(state(fits), { cut: false, whole: false, says: null, expanded: null });
  assert.deepEqual(state(bare), { cut: false, whole: false, says: null, expanded: null }, "a block with no pre is passed over");

  // Painted again: one button, never a second.
  words.foldCode(root, whole);
  assert.equal(long.children.filter((c) => c.className === "pz-more").length, 1);
});

test("the edge: 7 hidden lines are shown whole, 8 are cut", () => {
  const root = new El("div");
  const seven = block(31, 24), eight = block(32, 24);
  root.append(seven, eight);
  words.foldCode(root, new Set());
  assert.deepEqual(state(seven), { cut: false, whole: true, says: null, expanded: null });
  assert.deepEqual(state(eight), { cut: true, whole: false, says: "Show all 32 lines", expanded: "false" });
});

test("Show all opens a block whole and Show less cuts it again; a repaint keeps it open by its place", () => {
  const root = new El("div");
  const first = block(4, 24), long = block(90, 24);
  root.append(first, long);
  const whole = new Set();
  words.foldCode(root, whole);
  more(long).click();
  assert.deepEqual([...whole], [1], "kept by its place among the blocks");
  assert.deepEqual(state(long), { cut: false, whole: true, says: "Show less", expanded: "true" });

  // A repaint (more words streaming in, the highlighter arriving) draws new blocks: the second stays open.
  const again = new El("div");
  const first2 = block(4, 24), long2 = block(90, 24), added = block(90, 24);
  again.append(first2, long2, added);
  words.foldCode(again, whole);
  assert.deepEqual(state(long2), { cut: false, whole: true, says: "Show less", expanded: "true" });
  assert.deepEqual(state(added), { cut: true, whole: false, says: "Show all 90 lines", expanded: "false" }, "a new block opens cut");

  more(long2).click();
  assert.deepEqual([...whole], []);
  assert.deepEqual(state(long2), { cut: true, whole: false, says: "Show all 90 lines", expanded: "false" });
});

test("Show all opens its own block when a block was added above it since (its place read on the press)", () => {
  const root = new El("div");
  const long = block(90, 24);
  root.append(long);
  const whole = new Set();
  words.foldCode(root, whole);
  // A block streams in above it: the long one is second now.
  const added = block(4, 24);
  added.parent = root;
  root.children.unshift(added);
  more(long).click();
  assert.deepEqual([...whole], [1], "its place now, never the one it had when its button was made");
  assert.deepEqual(state(long), { cut: false, whole: true, says: "Show less", expanded: "true" });
  assert.deepEqual(state(added), { cut: false, whole: false, says: null, expanded: null }, "the block above is left be");
});

test("folded again with nothing changed, a block on the edge stays as it was: read neither cut nor whole", () => {
  const root = new El("div");
  // 31 lines and 12px under them, 24 shown: 7.6 lines over, so cut; read as cut (no room under it) it would be 7.
  const edge = block(31, 24, 12);
  root.append(edge);
  for (let i = 0; i < 4; i++) {
    words.foldCode(root, new Set());
    assert.deepEqual(state(edge), { cut: true, whole: false, says: "Show all 31 lines", expanded: "false" }, `fold ${i}`);
  }
});

test("wrapped or in a narrower pane, a block grown past its height is cut; back again, its cut and button go", () => {
  const root = new El("div");
  const b = block(20, 24);
  root.append(b);
  words.foldCode(root, new Set());
  assert.deepEqual(state(b), { cut: false, whole: false, says: null, expanded: null });
  b.rows = 60;
  words.foldCode(root, new Set());
  assert.deepEqual(state(b), { cut: true, whole: false, says: "Show all 20 lines", expanded: "false" }, "its lines counted as written, not as wrapped");
  b.rows = 27;
  words.foldCode(root, new Set());
  assert.deepEqual(state(b), { cut: false, whole: true, says: null, expanded: null }, "a few rows over: whole");
  b.rows = 20;
  words.foldCode(root, new Set());
  assert.deepEqual(state(b), { cut: false, whole: false, says: null, expanded: null });
});

test("a whole block is held as tall as it is while it is read, and let go of after", () => {
  const root = new El("div");
  const b = block(27, 24);
  root.append(b);
  words.foldCode(root, new Set());
  assert.equal(b.offsetHeight, 27 * LINE);
  // Each height the block has as its `pre` is read again.
  const seen = [];
  const pre = b.children[0], was = Object.getOwnPropertyDescriptor(pre, "scrollHeight").get;
  Object.defineProperty(pre, "scrollHeight", { get: () => (seen.push(b.offsetHeight), was()) });
  words.foldCode(root, new Set());
  assert.deepEqual(seen, [27 * LINE], "never shorter for the reading, which would clamp a thread's scroll at its end");
  assert.equal(b.style.minHeight, "");
});

test("however many blocks, the page is laid out once to measure them, once more where some were folded before", () => {
  for (const many of [1, 5, 40]) {
    const root = new El("div");
    // Long, a few lines over, and short, in turn.
    const all = Array.from({ length: many }, (_, i) => block([90, 27, 6][i % 3], 24, 12));
    root.append(...all);
    const whole = new Set();
    assert.equal(layouts(() => words.foldCode(root, whole)), 1, `${many} blocks, just drawn`);
    const first = all.map(state);
    assert.equal(first.filter((s) => s.cut).length, Math.ceil(many / 3));
    assert.equal(layouts(() => words.foldCode(root, whole)), 2, `${many} blocks, folded again: as they are, then neither cut nor whole`);
    assert.deepEqual(all.map(state), first);
    assert.ok(all.every((b) => !b.style.minHeight), "every one let go of");
    // Drawn anew and still arriving: said whole, with nothing measured.
    for (const b of all) for (const mark of ["data-cut", "data-whole"]) b.removeAttribute(mark);
    assert.equal(layouts(() => words.foldCode(root, whole, true)), 0, `${many} blocks, still arriving`);
    assert.ok(all.every((b) => b.hasAttribute("data-whole")));
    // All in, the first being read past its cut: kept open, the rest folded as before.
    assert.equal(layouts(() => words.foldCode(root, whole, false, new Map([[0, 60 * LINE]]))), 2, `${many} blocks, all in`);
    assert.deepEqual(all.map((b) => state(b).says), ["Show less", ...first.slice(1).map((s) => s.says)]);
    assert.ok(all.every((b) => !b.style.minHeight), "every one let go of, the one kept open too");
  }
});

test("still arriving, a block is whole as it grows, with nothing to press; it is cut once, when the words are all in", () => {
  const root = new El("div");
  const b = block(4, 24);
  root.append(b);
  const whole = new Set();
  for (const rows of [4, 25, 31, 32, 90]) {
    b.rows = rows;
    words.foldCode(root, whole, true);
    assert.deepEqual(state(b), { cut: false, whole: true, says: null, expanded: null }, `${rows} rows in`);
  }
  words.foldCode(root, whole, false);
  assert.equal(state(b).cut, true, "all in: cut");
  assert.equal(state(b).whole, false);
  // A short one is left be once the words are in.
  const short = block(4, 24);
  root.append(short);
  words.foldCode(root, whole, true);
  words.foldCode(root, whole);
  assert.deepEqual(state(short), { cut: false, whole: false, says: null, expanded: null });
});

test("all in, a block whose lines past the cut are being read stays whole, with Show less; one read only above it is cut", () => {
  const root = new El("div");
  const below = block(90, 24), above = block(90, 24), short = block(27, 24);
  root.append(below, above, short);
  const whole = new Set();
  words.foldCode(root, whole, true);
  // On screen: down to the first's 40th line, the second's 20th, and all of the third (a few lines over).
  words.foldCode(root, whole, false, new Map([[0, 40 * LINE], [1, 20 * LINE], [2, 27 * LINE]]));
  assert.deepEqual(state(below), { cut: false, whole: true, says: "Show less", expanded: "true" });
  assert.deepEqual(state(above), { cut: true, whole: false, says: "Show all 90 lines", expanded: "false" });
  assert.deepEqual(state(short), { cut: false, whole: true, says: null, expanded: null }, "nothing to press for a few lines");
  // Kept so by its place, and Show less cuts it as ever.
  words.foldCode(root, whole);
  assert.equal(state(below).says, "Show less");
  more(below).click();
  assert.deepEqual(state(below), { cut: true, whole: false, says: "Show all 90 lines", expanded: "false" });
});

test("all in, a block read down into the fade of its cut stays whole; read only above the fade, it is cut", () => {
  // Cut at 480px, its last 56 fading out (thread-reading.css): whole down to 424.
  const css = readFileSync(new URL("../src/design/thread-reading.css", import.meta.url), "utf8");
  assert.match(css, /\[data-cut\]>pre\{[^}]*mask-image:linear-gradient\(to bottom,#000 calc\(100% - 56px\),transparent\)/, "the fade foldCode counts (CUT_FADE)");
  for (const [seen, says] of [[424, "Show all 90 lines"], [425, "Show less"], [480, "Show less"], [481, "Show less"]]) {
    const root = new El("div");
    const b = block(90, 24);
    root.append(b);
    words.foldCode(root, new Set(), false, new Map([[0, seen]]));
    assert.equal(state(b).says, says, `${seen}px of it on screen`);
  }
});

test("Show less tells the thread the block stands in that it was cut (thread/follow.ts hears it by the same name); Show all does not", () => {
  const root = new El("div");
  const b = block(90, 24);
  root.append(b);
  words.foldCode(root, new Set());
  more(b).click();
  assert.equal(b.said, undefined, "opened: nothing said");
  more(b).click();
  assert.equal(state(b).cut, true);
  assert.deepEqual(b.said, [["pill:folded", true]]);
  const follow = readFileSync(new URL("../src/thread/follow.ts", import.meta.url), "utf8");
  assert.match(follow, /el\.addEventListener\("pill:folded", folded\)/);
  assert.match(follow, /el\.removeEventListener\("pill:folded", folded\)/);
});

test("Show less on a block that no longer reaches past the cut (Wrap turned off since it was opened): left whole, nothing to press, nothing said", () => {
  const root = new El("div");
  const b = block(28, 24);
  b.rows = 60;
  root.append(b);
  words.foldCode(root, new Set());
  const button = more(b);
  button.click();
  assert.equal(state(b).says, "Show less");
  b.rows = 28;
  button.click();
  assert.deepEqual(state(b), { cut: false, whole: true, says: null, expanded: null });
  assert.equal(b.said, undefined, "no block was cut: the thread is not moved for it");
});

test("a block in a hidden pane keeps its fold; it is read once it is shown", () => {
  const root = new El("div");
  const b = block(90, 24);
  root.append(b);
  words.foldCode(root, new Set());
  const cut = state(b);
  b.hidden = true;
  words.foldCode(root, new Set());
  assert.deepEqual(state(b), cut);
  b.hidden = false;
  words.foldCode(root, new Set());
  assert.deepEqual(state(b), cut);
});

test("who reads back up as a reply ends is asked of the thread's follow, never of the gap a slow frame leaves", () => {
  /** A reply's one block, 900px of it above the pane's bottom edge, in a pane `gap` short of its end. */
  const at = (gap) => {
    const pane = { scrollHeight: 2000, clientHeight: 500, scrollTop: 1500 - gap, getBoundingClientRect: () => ({ top: 0, bottom: 500 }) };
    const pre = { getBoundingClientRect: () => ({ top: -400, bottom: 520 }) };
    return { pane, root: { closest: () => pane, querySelectorAll: () => [{ querySelector: () => pre }] } };
  };
  const slow = at(72);
  ends.sayHeldEnd(slow.pane, () => true);
  assert.equal(words.readBlocks(slow.root).size, 0, "followed, a piece not caught up with yet: nobody reads back up");
  const near = at(3);
  ends.sayHeldEnd(near.pane, () => false);
  assert.deepEqual([...words.readBlocks(near.root)], [[0, 900]], "let go of, however near the end: the lines on screen are read");
  assert.equal(words.readBlocks(at(3).root).size, 0, "a pane no follow holds: at its end by its gap");
  assert.deepEqual([...words.readBlocks(at(72).root)], [[0, 900]]);
  let held = true;
  ends.sayHeldEnd(near.pane, () => held);
  assert.equal(ends.heldEnd(near.pane), true, "the latest follow of a pane counts");
  held = false;
  assert.equal(ends.heldEnd(near.pane), false, "read as it is now");
  assert.equal(ends.heldEnd({}), undefined);
});

test("a block the renderer drew again is drawn as it was until it is measured; one it left alone is left be", () => {
  const block = (...on) => {
    const has = new Set(on);
    return { has, hasAttribute: (n) => has.has(n), setAttribute: (n) => has.add(n) };
  };
  const blocks = [block("data-whole"), block(), block(), block("data-cut")];
  const root = { querySelectorAll: () => blocks };
  const was = words.foldsOf(root);
  assert.deepEqual(was, ["data-whole", undefined, undefined, "data-cut"]);
  blocks[0].has.clear();
  blocks[3].has.clear();
  blocks[3].has.add("data-whole");
  blocks.push(block());
  words.putFolds(root, was, new Set());
  assert.deepEqual(blocks.map((b) => [...b.has]), [["data-whole"], [], [], ["data-whole"], []]);
});

test("a block the renderer drew again has its button back in the same paint, with no layout read", () => {
  const root = new El("div");
  const cut = block(120, 24), open = block(60, 24), over = block(30, 24), fits = block(6, 24);
  root.append(cut, open, over, fits);
  const whole = new Set([1]);
  words.foldCode(root, whole);
  const was = words.foldsOf(root), drawn = [cut, open, over, fits].map(state);
  // The renderer takes off what it did not write: the marks and the button.
  const again = () => {
    for (const b of [cut, open, over, fits]) {
      b.removeAttribute("data-cut");
      b.removeAttribute("data-whole");
      more(b)?.remove();
    }
  };
  again();
  assert.equal(layouts(() => words.putFolds(root, was, whole)), 0, "no layout is read in a paint");
  assert.deepEqual([cut, open, over, fits].map(state), drawn, "as they were, before any frame");
  assert.deepEqual(drawn.map((d) => d.says), ["Show all 120 lines", "Show less", null, null]);

  // Measured in the next frame: the same button, never a second.
  const put = more(cut);
  words.foldCode(root, whole);
  assert.equal(more(cut), put);
  assert.equal(cut.children.filter((c) => c.className === "pz-more").length, 1);

  // And it is a button that works: Show all, then (drawn again) Show less.
  again();
  words.putFolds(root, was, whole);
  more(cut).click();
  assert.deepEqual([state(cut).whole, state(cut).says, whole.has(0)], [true, "Show less", true]);
  const opened = words.foldsOf(root);
  again();
  words.putFolds(root, opened, whole);
  more(cut).click();
  assert.deepEqual([state(cut).cut, state(cut).says, whole.has(0)], [true, "Show all 120 lines", false]);
});

test("a reply in a thread's turns reads flat and whole; words anywhere else (the wiki, a notice, a page beside) do not", () => {
  const at = (sel) => ({ closest: (s) => (s === sel ? {} : null) });
  assert.equal(words.inReply(at(".th .msgs")), true);
  assert.equal(words.inReply(at(".th")), false, "a thread's pane outside its turns: a page beside it, the Terminal");
  assert.equal(words.inReply({ closest: () => null }), false, "the wiki, a notice, an ask's own screen");
  // The words' renderer marks figures and folds code only there, and never for the wiki.
  const src = readFileSync(new URL("../src/md/Words.tsx", import.meta.url), "utf8");
  // In the component (the helpers' own calls, a press folding again, are theirs).
  const from = src.indexOf("export function Words(");
  assert.ok(from > 0);
  const figures = [...src.matchAll(/^(.*)\bmarkFigures\(root\);/gm)].filter((m) => m.index > from);
  assert.equal(figures.length, 2, JSON.stringify(figures.map((m) => m[0])));
  for (const m of figures) assert.match(m[1], /if \(!told\.wiki && inReply\(root\)\)/, `gated: ${m[0].trim()}`);
  // Code is folded in one place, gated the same: laid out, on each press of Wrap and on a resize alike.
  const folds = [...src.matchAll(/\bfoldCode\(/g)].filter((m) => m.index > from);
  assert.equal(folds.length, 1);
  assert.match(src, /const folds = \(\) => !told\.wiki && inReply\(root\);/);
  assert.match(src, /const fold = \(\) => \{\s*if \(gone \|\| !root \|\| !folds\(\)\) return;\s*foldCode\(root, whole, told\.live, reading\);/);
});
