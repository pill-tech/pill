// A reply read flat and whole (md/Words.tsx, design/thread-reading.css): the pure parts, with no page. `isFigure` says
// which cells hold a figure; `markFigures` marks a table's columns of them (never the first, never a column of one);
// `foldCode` cuts a long code block at its height with "Show all N lines" under it, shows one a few lines over whole
// with nothing to press, and keeps a block shown whole across a repaint. The DOM here is the least each helper reads.
// The real app's drawing of them is test/thread-reading-browser.test.mjs.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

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

const words = await load("md/Words", STUBS);

test("a figure: a number with its sign, currency, unit or percent; never an address, a version, a date or a word", () => {
  for (const yes of ["$45.00", "-3%", "−3%", "1.2 s", "14/18", "1,234", "(12)", "  42  ", "100 req", "~5 min", "12:30", "1.5", "1.234.567", "1.234.567,89", "€9", "≈ 40 ms"]) {
    assert.equal(words.isFigure(yes), true, `${JSON.stringify(yes)} is a figure`);
  }
  for (const no of ["", "done", "v1.2", "P1", "#1", "10.20.4.7", "83.110.12.9", "1.2.3", "2026-12-22", "100 requests", "Frankfurt", "n/a"]) {
    assert.equal(words.isFigure(no), false, `${JSON.stringify(no)} is no figure`);
  }
});

/** The least of an element `markFigures` and `foldCode` read: text, attributes, and the children they ask for. */
class El {
  constructor(tag, text = "") {
    this.tagName = tag.toUpperCase();
    this.textContent = text;
    this.attrs = new Map();
    this.children = [];
    this.parent = null;
    this.listeners = {};
  }
  hasAttribute(n) {
    return this.attrs.has(n);
  }
  getAttribute(n) {
    return this.attrs.has(n) ? this.attrs.get(n) : null;
  }
  setAttribute(n, v) {
    this.attrs.set(n, String(v));
  }
  removeAttribute(n) {
    this.attrs.delete(n);
  }
  toggleAttribute(n, force) {
    const on = force === undefined ? !this.attrs.has(n) : !!force;
    if (on) this.attrs.set(n, "");
    else this.attrs.delete(n);
    return on;
  }
  append(...kids) {
    for (const k of kids) {
      k.parent = this;
      this.children.push(k);
    }
  }
  remove() {
    if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this);
    this.parent = null;
  }
  addEventListener(type, f) {
    (this.listeners[type] ??= []).push(f);
  }
  click() {
    for (const f of this.listeners.click ?? []) f();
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
  globalThis.getComputedStyle = () => ({ lineHeight: `${LINE}px` });
});
after(() => {
  globalThis.document = saved.document;
  globalThis.getComputedStyle = saved.getComputedStyle;
});

/** A fenced block of `lines` lines, drawn `shown` lines tall: what it hides is what its `pre` scrolls past. */
function block(lines, shown) {
  const b = new El("div"), pre = new El("pre"), code = new El("code", Array.from({ length: lines }, (_, i) => `line ${i}`).join("\n") + "\n");
  b.setAttribute("data-markdown", "code-block");
  pre.append(code);
  // Shown whole (`data-whole`, the stylesheet's `max-height:none`): as tall as its lines.
  Object.defineProperty(pre, "clientHeight", { get: () => (b.hasAttribute("data-whole") ? lines : Math.min(lines, shown)) * LINE });
  pre.scrollHeight = lines * LINE;
  b.append(pre);
  return b;
}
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
  const calls = [...src.matchAll(/^(.*)\b(markFigures|foldCode)\(root(?:, whole)?\);/gm)].filter((m) => m.index > from);
  assert.ok(calls.length >= 3, JSON.stringify(calls.map((m) => m[0])));
  for (const m of calls) {
    const before = src.slice(Math.max(0, m.index - 160), m.index + m[0].length);
    assert.match(before, /if \(!props\.wiki && inReply\(root\)\)/, `gated: ${m[0].trim()}`);
  }
});
