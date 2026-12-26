// A cell's edit, a pick or a key's move in a spreadsheet wakes only the rows it changes (itm_01MABYYDRNVQC5D73V7B4M1SZN,
// waves/active #48442). Every one of the grid's cells (40 rows by 18 columns beside a thread, more at a wider zoom)
// used to read the grid's own state (the selection, the cell typed in, the fill handle's, the list's, the refused
// one, the cell map) and the engine's lists read again after every edit, so a commit re-ran every cell's bindings
// several times over: 50-280 ms of script a commit in Chromium and WebKit, 30-300 ms for an arrow key's move.
//
// The source half needs no browser. `test/webkit-qa/sheet-cell-edit-perf.mjs` measures the frames (bench), and its
// `--mode dom` with `sheet-cell-edit-dom-diff.mjs` shows the grid drawn the same as before at every step.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const src = readFileSync(resolve(here, "../src/deliverables/office/SpreadsheetEditor.tsx"), "utf8");

/** The body of the drawn rows' `<For>`: from the row's callback to the For that closes it, just before `</tbody>`. */
const rowsBody = () => {
  const at = src.indexOf("<For each={drawnRows()}>");
  assert.ok(at > 0, "the grid's rows are drawn from drawnRows()");
  const tail = /<\/For>\s*<\/tbody>/.exec(src.slice(at));
  assert.ok(tail, "the rows' <For> closes just before </tbody>");
  return src.slice(at, at + tail.index);
};
/** One cell's body: from its column's `<For>` to the end of its `<td>`. */
const cellBody = () => {
  const rows = rowsBody();
  const at = rows.indexOf("{(c) => {");
  assert.ok(at > 0, "each row draws its cells in a <For> of columns");
  return rows.slice(at, rows.indexOf("</td>", at));
};

test("each drawn row folds the grid's state to its own marks, kept while they are the same", () => {
  const rows = rowsBody();
  assert.match(rows, /const marks = createMemo\(\s*\(\): RowMarks => \{/, "a row's marks are one memo");
  assert.match(rows, /\{ equals: sameMarks \}/, "kept while they are the same");
  assert.match(rows, /const rowCells = createMemo\(\(\) => cellsOf\(r\), \{ equals: sameRowCells \}\);/, "a row's cells kept while the engine draws them the same");
  for (const read of ["range()", "focusCell()", "inline()", "rule()", "fillCorner()", "invalid()", "fillPreview()"]) assert.ok(rows.slice(0, rows.indexOf("return (")).includes(read), `the row's marks read ${read}`);
});

test("a cell reads its row's marks and cells, never the grid's own state", () => {
  const whole = cellBody();
  // Its helpers and the <td>'s own bindings: what every cell runs (handlers run only when pressed).
  const cell = whole.slice(0, whole.indexOf("onMouseDown="));
  // The list's menu reads the rule itself, drawn in the one cell that has it.
  const list = whole.indexOf("<Show when={listHere()}>");
  assert.ok(list > 0 && whole.indexOf("rule()") > list, "rule() is read only inside the list cell's own menu");
  for (const global of ["range()", "focusCell()", "inline()", "rule()", "fillCorner()", "invalid()", "fillPreview()", "typable()", "cellAt(", "cells()"]) {
    assert.ok(!cell.includes(global), `a cell never reads ${global} itself: every cell would run again on its every change`);
  }
  assert.match(cell, /const cell = \(\) => rowCells\(\)\?\.get\(c\);/);
  assert.match(cell, /const editingHere = \(\) => marks\(\)\.e === c;/);
  assert.match(cell, /const cornerHere = \(\) => marks\(\)\.k === c;/);
  assert.match(cell, /const badHere = \(\) => marks\(\)\.b === c;/);
  assert.match(cell, /tabindex=\{marks\(\)\.f === c \? 0 : -1\}/);
});

/** The options object a signal or memo's declaration ends with (`{ … }` before its closing `);`), for its fields in any order. */
const optionsOf = (decl) => {
  const m = /\{([^{}]*)\}\s*\);\s*$/.exec(decl);
  return m ? m[1].split(",").map((x) => x.trim().replace(/\s+/g, " ")).filter(Boolean) : [];
};
/** The declaration (to its first `;` at a line's end) that starts with `head`. */
const declOf = (head) => {
  const at = src.search(head);
  assert.ok(at >= 0, `declared: ${head}`);
  return src.slice(at, src.indexOf(";\n", at) + 1);
};

test("what the engine reads again after every edit is kept while it says the same", () => {
  for (const name of ["allNames", "sheets", "styles", "formats", "baseFont"]) {
    const opts = optionsOf(declOf(new RegExp(`const \\[${name}, set\\w+\\] = createSignal<`)));
    assert.ok(opts.includes("ownedWrite: true") && opts.includes("equals: sameData"), `${name} is kept while equal (${opts.join(", ")})`);
  }
  assert.match(src, /const merges = createMemo\(\(\) => mergesOf\(facts\(\)\), \{ equals: sameData \}\);/);
  assert.match(src, /const frozen = createMemo\(\(\) => freezeOf\(facts\(\)\), \{ equals: \(a, b\) => a\.rows === b\.rows && a\.cols === b\.cols \}\);/);
  assert.match(src, /const liveMerges = createMemo\(\(\) => drawnMerges\(merges\(\), \(r\) => !skipRow\(r\)\), \{ equals: sameData \}\);/);
  assert.match(src, /const markers = createMemo\(\(\) => sheetMarkers\(props\.notes, sheet\(\)\.name, props\.revision\?\.id\), \{\n\s+equals: /);
});

// The equality helpers, lifted out of the source and run: what a row's marks and cells call the same.
const lift = (name) => {
  const at = src.indexOf(`const ${name} = `);
  assert.ok(at >= 0, `${name} is defined`);
  let end = src.indexOf(";\n", at);
  if (src.slice(at, end).includes("=> {")) end = src.indexOf("\n};\n", at) + 2;
  return src.slice(at, end + 1).replace(/: ReadonlyMap<number, EngineCell> \| undefined/g, "").replace(/\(a: RowMarks, b: RowMarks\)/, "(a, b)").replace(/<T,>\(a: T, b: T\)/, "(a, b)");
};
const helpers = new Function(`${lift("sameMarks")}\n${lift("sameRowCells")}\n${lift("sameData")}\nreturn { sameMarks, sameRowCells, sameData };`)();

test("sameMarks: every field counts", () => {
  const m = { s0: 1, s1: 0, f: -1, e: -1, l: -1, k: -1, b: -1, p0: 1, p1: 0 };
  assert.equal(helpers.sameMarks(m, { ...m }), true);
  for (const k of Object.keys(m)) assert.equal(helpers.sameMarks(m, { ...m, [k]: m[k] + 3 }), false, k);
});

test("sameRowCells: the same cells drawn the same are the same row; a value, a style or a cell more is not", () => {
  const row = (cells) => new Map(cells.map((c) => [c[0], c]));
  const a = row([[0, "Gulf", 0, 1], [1, "42000", 2, 0, "42000", [1, 2]]]);
  assert.equal(helpers.sameRowCells(a, row([[0, "Gulf", 0, 1], [1, "42000", 2, 0, "42000", [1, 2]]])), true);
  assert.equal(helpers.sameRowCells(a, row([[0, "Gulf", 0, 1], [1, "42001", 2, 0, "42000", [1, 2]]])), false, "a value");
  assert.equal(helpers.sameRowCells(a, row([[0, "Gulf", 3, 1], [1, "42000", 2, 0, "42000", [1, 2]]])), false, "a style");
  assert.equal(helpers.sameRowCells(a, row([[0, "Gulf", 0, 1], [1, "42000", 2, 0, "42000", [1, 3]]])), false, "its extras");
  assert.equal(helpers.sameRowCells(a, row([[0, "Gulf", 0, 1]])), false, "a cell fewer");
  assert.equal(helpers.sameRowCells(undefined, undefined), true);
  assert.equal(helpers.sameRowCells(a, undefined), false);
});

test("sameData: equal data is the same, a changed field is not", () => {
  assert.equal(helpers.sameData([{ b: 1, i: "x" }], [{ b: 1, i: "x" }]), true);
  assert.equal(helpers.sameData([{ b: 1 }], [{ b: 2 }]), false);
  assert.equal(helpers.sameData([{ index: 0, name: "Q4" }], [{ index: 0, name: "Q5" }]), false);
});

// ------------------------------------------------------------------------------------------ N1b: a cell brought into view
// An Enter's commit (and every move) focused the next cell with a focus that scrolls and scrolled it with an
// unconditional scrollIntoView: two layouts of the whole page forced in the key's task (8-30 ms each), though the cell
// is nearly always in view (itm_01MAE693WA3VB7Z38T7QAKXXJN, waves/active #48947). The focus no longer scrolls; where the
// cell is is read from the frame drawn anyway (IntersectionObserver), and only a cell out of view is scrolled, as before.

/** The source from `start` to just before `end`. */
const span = (start, end) => {
  const a = src.indexOf(start);
  const b = src.indexOf(end, a);
  assert.ok(a >= 0 && b > a, `${start.slice(0, 40)}… is in the source`);
  return src.slice(a, b);
};
const revealBlock = () => span("  const cellEl = ", "  /** Selects a stretch made from");

/**
 * A helper's own source in the reveal block (`  const name = ` or `  function name(`), up to the next line at its
 * indentation that is not its closing brace: what a refactor inside it keeps.
 */
const helper = (name) => {
  const block = revealBlock();
  const m = new RegExp(`\\n  (?:const ${name} = |function ${name}\\()`).exec(block);
  assert.ok(m, `${name} is in the reveal block`);
  const rest = block.slice(m.index + 1);
  const end = /\n  (?![\s})])/.exec(rest);
  return end ? rest.slice(0, end.index) : rest;
};
/** The lines of `code` holding `needle`. */
const linesWith = (code, needle) => code.split("\n").filter((l) => l.includes(needle));
const FOCUS_QUIET = /\.focus\(\{\s*preventScroll:\s*true\s*\}\)/;

test("N1b: the grid's focus never scrolls, and nothing scrolls or reads geometry in the key's own task", () => {
  const block = revealBlock();
  // Every focus in the reveal is quiet and its reveal watched, but for the old call kept where nothing can be watched, on a
  // touch screen (the editor's) and in a frozen pane (a cell's): the grid's cells (focusGridCell) and the inline editor's
  // input (focusEditor).
  for (const [name, how, before] of [["focusGridCell", "focus", /if \(asBefore\(\s*r,\s*c\s*\)\)/], ["focusEditor", "field", /const atOnce = fingers \|\| !canWatchReveal\(\);/]]) {
    const f = helper(name);
    const quiet = f.search(FOCUS_QUIET);
    const watched = f.search(new RegExp(`watchReveal\\(\\s*el,\\s*"${how}"\\s*[,)]`));
    assert.ok(quiet >= 0 && watched > quiet, `${name}: focused without a scroll, then its reveal watched`);
    assert.match(f, before, `${name}: the old call where it is kept`);
  }
  const old = /const atOnce = fingers \|\| !canWatchReveal\(\);\s*if \(atOnce\) \{\s*revealNow\(el, "field"\);\s*holding\(el, \(\) => el\.focus\(\)\);\s*\} else/;
  assert.match(helper("focusEditor"), old);
  for (const l of linesWith(block.replace(old, ""), ".focus(")) assert.ok(FOCUS_QUIET.test(l) || (/\.focus\(\)/.test(l) && l.includes("asBefore(")), `a scrolling focus() only behind asBefore: ${l.trim()}`);
  assert.equal(block.split("scrollIfNeeded(").length - 1, 2, "called in revealNow alone (and where it is defined)");
  assert.equal((block.match(new RegExp(FOCUS_QUIET.source, "g")) ?? []).length, (block.match(/watchReveal\(\s*el,\s*"(?:focus|field)"\s*[,)]/g) ?? []).length, "each quiet focus has its reveal watched");
  assert.ok(/watchReveal\(\s*el,\s*"nearest"\s*\)/.test(helper("scrollToCell")), "a scroll to a cell is watched, never run at once");
  const before = helper("asBefore");
  assert.ok(/!canWatchReveal\(\)/.test(before) && /r < f\.rows/.test(before) && /c < f\.cols/.test(before), "no observer, or a frozen pane's cell: as before");
  assert.ok(!/\.focus\(|scrollIntoView/.test(before), "asBefore only decides");
  // Where the scrollers stand is read by `standOf` and `scrolledSince` alone (itm_01MAPWC0J5QK2HVFD3XDRTXSAG): in the
  // resize observer, just after the frame's own layout; after a scroll of the grid's own; and as a cell is about to be
  // scrolled to, which lays the page out itself. Never in the key's task, nor for a cell in view. Whether an editor lies
  // under what sticks (`underPanes`, by `editorOffset`) is read as its frame is, else only with a scroll, or once a grid
  // that coasted has come to rest (`stillAt`).
  const reads = ["standOf", "scrolledSince", "cutOff", "holding", "stillAt"];
  const quiet = reads.reduce((code, name) => code.replace(helper(name), ""), block);
  for (const read of ["getBoundingClientRect", "getComputedStyle", "offsetTop", "offsetHeight", "clientHeight", "scrollTop", "scrollLeft", "getClientRects"]) assert.ok(!quiet.includes(read), `no ${read} read in the reveal`);
  const watch = helper("watchReveal");
  const inFrame = watch.slice(watch.indexOf("new ResizeObserver("), watch.indexOf("revealIos.add(ro)"));
  assert.match(inFrame, /batch\.at = standOf\(wrap\);/, "the frame's own stand, read in its resize observer");
  // The browser's own scrolls to a cell, and its focuses that scroll, are held along the axes the cell sticks on.
  for (const name of ["focusGridCell", "scrollToCell", "focusEditor", "revealNow"]) assert.match(helper(name), /\bholding\(el, \(\) =>/, `${name}: held`);
  // One way alone clears a cell of what sticks over it.
  assert.equal((src.match(/\beditorOffset\(/g) ?? []).length, 2, "editorOffset: defined, and called by underPanes");
  assert.equal(quiet.split("standOf(").length - 1, 2, "read there, and after a scroll of the grid's own");
  assert.match(helper("markOwnScroll"), /standOf\(/);
  // Any call of it, whatever it is passed: one in settleReveal (#72595 M4), and one in the frame's resize observer.
  assert.equal(quiet.split(/\bscrolledSince\s*\(/).length - 1, 2, "scrolledSince is called twice");
  assert.match(inFrame, /batch\.unsure && scrolledSince\(batch\)/, "there only where an event may tell of two scrolls");
  assert.equal(block.split(/\bscrolledSince\b/).length - 1 - (block.match(/`scrolledSince`/g) ?? []).length, 3, "and never handed on by its name");
  const settle = helper("settleReveal");
  assert.match(settle, /if \(first < 0\) \{\s*waiting\.delete\(b\);\s*return;\s*\}\s*requestAnimationFrame\(\(\) => \{[\s\S]*if \(b\.scrolled \|\| scrolledSince\(b\)\) \{[\s\S]*\}\s*for [^\n]*\{\s*revealNow\(now, how\);\s*if \(how === "field"\) clearOfPanes\(now\);\s*\}/, "asked only once a cell is out of view, or an editor's under a head or a pane, before either is scrolled to");
  assert.equal(quiet.split(/\bcutOff\b/).length - 1, 1);
  assert.match(settle, /if \(b\.scrolled \|\| scrolledSince\(b\)\) \{(?:(?!\n      \})[\s\S])*cutOff\(/, "a field's box is read only once the grid has moved");
  // scrollIntoView runs only behind asBefore and in revealNow (a cell known out of view, or a stale read).
  const now = helper("revealNow");
  for (const l of linesWith(block.replace(now, ""), "scrollIntoView(")) assert.ok(l.includes("asBefore("), `scrollIntoView outside revealNow only behind asBefore: ${l.trim()}`);
  assert.match(settle, /cellInView\([^;]*scrollMargins\([^;]*;/, "a cell in view is left as it is");
  assert.match(settle, /now === el && inView\(el\) && !\(how === "field" && underPanes\(now\)\)/, "but an editor's under a head or a pane");
  // Where a scroll of the grid's own left it is noted once made: noted before, the next reveal takes it for someone's.
  assert.match(helper("clearOfPanes"), /scrollBy\([^;]*;\s*markOwnScroll\(\);/);
});

test("N1b: the inline editor's input is focused through focusEditor, its caret at the end", () => {
  assert.ok(/const atOnce = fingers \|\| !canWatchReveal\(\);\s*if \(atOnce\) \{[^}]*\(\) => el\.focus\(\)\);\s*\} else/.test(helper("focusEditor")), "a touch screen keeps the focus that scrolls (iOS lifts the field above its keyboard)");
  assert.match(src, /const fingers = typeof matchMedia === "function" && matchMedia\("\(pointer: coarse\)"\)\.matches;/, "fingers: a coarse pointer");
  assert.match(helper("focusEditor"), /el\.setSelectionRange\(end, end\);\s*if \(atOnce\) clearOfPanes\(el\);/, "there it is moved clear of the heads and the panes at once; else once its frame is read");
  const input = span('class="dlv-cell-input"', "onFocus=");
  const ref = /ref=\{([\s\S]*?)\}\s*\n\s*role=/.exec(input)?.[1] ?? "";
  assert.ok(/queueMicrotask\(/.test(ref) && /focusEditor\(\s*el,\s*r,\s*c\s*\)/.test(ref), "the ref focuses through focusEditor, once the input is in the page");
  assert.ok(!/\.focus\(|setSelectionRange/.test(ref), "no focus or caret of its own");
  const f = helper("focusEditor");
  assert.ok(f.search(/setSelectionRange\(/) > f.search(/watchReveal\(/), "the caret is put at the end once focused");
});

test("N1b: every call site still goes through focusGridCell and scrollToCell", () => {
  const rest = src.replace(revealBlock(), "");
  assert.ok(!/data-cell[^;\n]*\)\??\.(focus\(\)|scrollIntoView\()/.test(rest), "no cell is focused with a scrolling focus(), nor scrolled, past focusGridCell and scrollToCell");
  for (const site of [/void pick\(t\);\s*focusGridCell\(t\.r0, t\.c0\);/, /if \(scrollTo\) scrollToCell\(scrollTo\.r, scrollTo\.c\);/, /void commitBar\(\);\s*const a = activeAt\(\);\s*if \(a\) focusGridCell\(a\.r, a\.c\);/]) assert.match(src, site);
});

// The pure test and the machinery, lifted out of the source (TypeScript taken off) and run against a fake observer.
const ts = (await import("typescript")).default;
const stripped = new Map();
const strip = (code) => {
  if (!stripped.has(code)) stripped.set(code, ts.transpileModule(code, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText);
  return stripped.get(code);
};
const pure = strip(span("type RevealHow = ", "/** A cell read from the engine:"));
const { cellInView, scrollMargins } = new Function(`${pure}\nreturn { cellInView, scrollMargins };`)();

test("cellInView: in view only when the cell and its scroll margins sit inside the scrollport and it shows whole", () => {
  const port = { top: 100, left: 50, bottom: 600, right: 1000 };
  const m0 = { top: 0, right: 0, bottom: 0, left: 0 };
  const m = { top: 0, right: 24, bottom: 24, left: 48 };
  const cell = { top: 200, left: 300, bottom: 222, right: 400 };
  assert.equal(cellInView(cell, port, m, 1), true);
  assert.equal(cellInView(cell, null, m, 1), false, "no scrollport read");
  assert.equal(cellInView(cell, port, m, 0.5), false, "half hidden by a scroller around it, or the window");
  assert.equal(cellInView({ ...cell, top: 590, bottom: 612 }, port, m, 1), false, "past the bottom fold");
  assert.equal(cellInView({ ...cell, top: 560, bottom: 582 }, port, m, 1), false, "inside the bottom scroll margin");
  assert.equal(cellInView({ ...cell, top: 560, bottom: 582 }, port, m0, 1), true, "the same cell with no margin");
  assert.equal(cellInView({ ...cell, left: 960, right: 1060 }, port, m, 1), false, "past the right fold");
  assert.equal(cellInView({ ...cell, left: 70, right: 170 }, port, m, 1), false, "under the row heads' margin");
  assert.equal(cellInView({ ...cell, top: 80, bottom: 102 }, port, m, 1), false, "above the top fold");
  assert.equal(cellInView({ ...cell, top: 99.6, bottom: 121.6 }, port, m, 1), true, "half a pixel spared for rounding");
});

test("scrollMargins: the cell's computed scroll margins, at the zoom drawn", () => {
  globalThis.getComputedStyle = () => ({ scrollMarginTop: "0px", scrollMarginRight: "24px", scrollMarginBottom: "24px", scrollMarginLeft: "48px" });
  try {
    assert.deepEqual(scrollMargins({}, 1), { top: 0, right: 24, bottom: 24, left: 48 });
    assert.deepEqual(scrollMargins({}, 1.5), { top: 0, right: 36, bottom: 36, left: 72 });
  } finally {
    delete globalThis.getComputedStyle;
  }
});

/** Where a cell is drawn unless a test says otherwise: well in view. */
const SEEN = { box: { top: 100, left: 100, bottom: 122, right: 200 }, shown: 1 };
/** A grid of fake cells and a fake IntersectionObserver that answers once a test says the frame was drawn. */
function revealRig({ io = true, frozen = { rows: 0, cols: 0 }, fingers = false, loose = {}, offset = null, bars = 0 } = {}) {
  const calls = [];
  // The page's nodes: the grid's scroller, a panel around it, and a scroller elsewhere (a thread's list).
  class FakeNode {
    constructor(kids = []) {
      this.kids = kids;
      for (const k of kids) k.parentElement = this;
      this.top = 0;
      this.left = 0;
    }
    parentElement = null;
    /** Taken out of the page: it stands at 0, wherever it was scrolled. */
    gone = false;
    get isConnected() { return !this.gone; }
    get scrollLeft() { rig.reads++; return this.gone ? 0 : this.left; }
    get scrollTop() { rig.reads++; return this.gone ? 0 : this.top; }
    scrollTo(left, top) { this.left = left; this.top = top; }
    // Its box, scrollbars that take up space (`bars`) along its bottom and right in it, and what it shows without them.
    getBoundingClientRect() { return { ...port, right: port.right + bars, bottom: port.bottom + bars }; }
    clientLeft = 0;
    clientTop = 0;
    get clientWidth() { return port.right - port.left; }
    get clientHeight() { return port.bottom - port.top; }
    contains(n) { return n === this || (this === grid.parentElement && (n === grid || !!n?.dataset)) || this.kids.some((k) => k.contains(n)); }
  }
  const wrap = new FakeNode();
  wrap.scrollBy = (o) => {
    calls.push(["scrollBy", o.left, o.top]);
    wrap.left += o.left;
    wrap.top += o.top;
  };
  const panel = new FakeNode([wrap]);
  const elsewhere = new FakeNode();
  const listeners = new Map();
  let timers = [], timerId = 0;
  /** `ms` gone by: the timers due then run, in their order. */
  const wait = (ms) => {
    rig.now += ms;
    const due = timers.filter((t) => t.at <= rig.now);
    timers = timers.filter((t) => t.at > rig.now);
    for (const t of due) t.f();
  };
  const win = {
    innerWidth: 1440,
    innerHeight: 900,
    // The rig's own clock: a timer due once `rig.wait` has let that long go by.
    setTimeout: (f, ms) => (timers.push({ id: ++timerId, f, at: rig.now + ms }), timerId),
    clearTimeout: (id) => (timers = timers.filter((t) => t.id !== id)),
    addEventListener: (type, f, o) => (type === "scroll" || type === "wheel") && (o === true || o?.capture) && listeners.set(f, type),
    removeEventListener: (type, f) => listeners.get(f) === type && listeners.delete(f),
  };
  const doc = {};
  /** A scroll event on `target`, as the frame dispatches it. */
  const scroll = (target, type = "scroll") => { for (const [f, on] of listeners) if (on === type) f({ target }); };
  const at = new Map();
  const cell = (r, c) => {
    const k = `${r}:${c}`;
    if (!at.has(k)) {
      at.set(k, {
        dataset: { cell: k },
        isConnected: true,
        closest() { return this; },
        contains(n) { return n === this; },
        getBoundingClientRect: () => boxNow(k, r, c),
        focus: (o) => calls.push(["focus", k, o ?? null]),
        scrollIntoView(o) {
          calls.push(["scrollIntoView", k, o]);
          rig.last = this;
          if (rig.lands !== null) grid.parentElement.top = rig.lands;
        },
        scrollIntoViewIfNeeded: (c) => {
          calls.push(["scrollIntoViewIfNeeded", k, c]);
          if (rig.lands !== null) grid.parentElement.top = rig.lands;
        },
      });
    }
    return at.get(k);
  };
  /** The inline editor's input in cell `r`:`c` (no `data-cell` of its own), holding `value`. */
  const input = (r, c, value = "") => {
    const k = `in:${r}:${c}`;
    return {
      key: k,
      value,
      dataset: {},
      isConnected: true,
      focus: (o) => calls.push(["focus", k, o ?? null]),
      closest: () => cell(r, c),
      getBoundingClientRect: () => boxNow(k, r, c),
      setSelectionRange: (a, b) => calls.push(["caret", k, a, b]),
      scrollIntoView: (o) => (calls.push(["scrollIntoView", k, o]), toEdge(k, r, c)),
      scrollIntoViewIfNeeded: (o) => (calls.push(["scrollIntoViewIfNeeded", k, o]), toEdge(k, r, c)),
    };
  };
  /** A box where it was drawn as read, moved by what the grid's scroller moved since, but along an axis it sticks on. */
  const boxNow = (k, r, c) => {
    // A cell is where its editor is, unless it is said itself.
    const { box } = where.get(k) ?? where.get(`in:${k}`) ?? SEEN;
    const from = rig.readAt ?? { top: 0, left: 0 };
    const dy = r < frozen.rows && !loose.top ? 0 : grid.parentElement.top - from.top;
    const dx = c < frozen.cols && !loose.left ? 0 : grid.parentElement.left - from.left;
    return { top: box.top - dy, bottom: box.bottom - dy, left: box.left - dx, right: box.right - dx, width: box.right - box.left, height: box.bottom - box.top };
  };
  /** The browser's own scroll to a field: to the scroller's nearest edge, the heads and panes unknown to it, and along an
   *  axis it sticks on to where it would sit unstuck, the sheet's start. */
  const toEdge = (k, r, c) => {
    const w = grid.parentElement, b = boxNow(k, r, c);
    rig.from = [w.top, w.left];
    w.top += b.top < port.top ? b.top - port.top : Math.max(0, b.bottom - port.bottom);
    w.left += b.left < port.left ? b.left - port.left : Math.max(0, b.right - port.right);
    if (r < frozen.rows && !loose.top) w.top = 0;
    if (c < frozen.cols && !loose.left) w.left = 0;
  };
  // The heads (24 high, 40 wide) and the panes' rows and columns past them (rows 24 high, columns 100 wide).
  const headBox = (left, top, right, bottom) => ({ left, top, right, bottom, width: right - left, height: bottom - top });
  const sticks = (s) => {
    if (s === "thead th.dlv-corner") return headBox(0, 0, 40, 24);
    const row = /^tbody tr\[data-r="(\d+)"\]>th$/.exec(s), col = /^thead th\[data-col="(\d+)"\]$/.exec(s);
    if (row) return rig.filtered.has(+row[1]) ? headBox(0, 0, 0, 0) : headBox(0, 24 + 24 * row[1], 40, 48 + 24 * row[1]);
    return col ? headBox(40 + 100 * col[1], 0, 140 + 100 * col[1], 24) : null;
  };
  const grid = {
    parentElement: wrap,
    querySelector: (s) => {
      const m = /data-cell="(\d+):(\d+)"/.exec(s);
      if (m) return cell(+m[1], +m[2]);
      const box = sticks(s);
      return box && { getBoundingClientRect: () => box };
    },
  };
  // Where each cell is drawn: its box, the scrollport's, and how much of it shows; in view unless a test says not.
  const port = { top: 0, left: 0, bottom: 500, right: 800 };
  const where = new Map();
  const observers = [];
  class FakeIO {
    constructor(cb, opts) { this.cb = cb; this.root = opts?.root ?? null; this.targets = []; this.live = true; observers.push(this); }
    observe(t) { this.targets.push(t); }
    disconnect() { this.live = false; }
  }
  const sizes = [];
  class FakeRO {
    constructor(cb) { this.cb = cb; this.live = false; sizes.push(this); }
    observe() { this.live = true; }
    disconnect() { this.live = false; }
  }
  const cleanups = [];
  let rafs = [];
  /** A frame's callbacks, those asked for before it. */
  const frame = () => {
    const due = rafs;
    rafs = [];
    for (const f of due) f();
  };
  const env = {
    grid,
    zoom: () => 100,
    frozen: () => frozen,
    fingers,
    // Read off the rig's own boxes, unless a test says how far the cell is from clear.
    ...(offset ? { editorOffset: () => offset } : {}),
    liveMerges: () => [],
    // The panes stick at the flush it asks for.
    measureFreeze: () => (rig.measured++, queueMicrotask(() => (rig.stuck = true))),
    active: () => 1,
    activeAt: () => rig.active,
    untrack: (f) => f(),
    onCleanup: (f) => cleanups.push(f),
    IntersectionObserver: io ? FakeIO : undefined,
    ResizeObserver: FakeRO,
    // A cell's own, and how it sticks in the panes; the editor's input has none.
    getComputedStyle: (el) => {
      if (!el.dataset.cell) return {};
      const [r, c] = el.dataset.cell.split(":").map(Number);
      const down = r < frozen.rows && !loose.top, across = c < frozen.cols && !loose.left;
      return { scrollMarginTop: "0px", scrollMarginRight: "24px", scrollMarginBottom: "24px", scrollMarginLeft: "48px", position: down || across ? "sticky" : "relative", top: down ? "24px" : "auto", left: across ? "40px" : "auto" };
    },
    window: win,
    document: doc,
    getSelection: () => rig.selection,
    Node: FakeNode,
    requestAnimationFrame: (f) => rafs.push(f),
  };
  // With the landings (a note's jump, Find's onto another sheet, a zoom), the rows drawn those of the sheet in view.
  const landings = span("  let jumpScroll: ", "  /**\n   * The note last gone to");
  const body = `${strip(`${span("type RevealHow = ", "/** A cell read from the engine:")}\n${span("function clientBox(", "const VALIGNS = [").replace("function editorOffset(", offset ? "function itsOwn(" : "$&")}\n${revealBlock()}\n${landings}`)}\nrowsDrawn(1);\nreturn { focusGridCell, scrollToCell, focusEditor, dropCaret, revealIos, scrollJumpTo };`;
  const api = new Function(...Object.keys(env), body)(...Object.values(env));
  /** A frame laid out: the resize observers told, where the scrollers stand read. */
  const layout = () => {
    for (const o of sizes.filter((x) => x.live)) o.cb([], o);
  };
  /**
   * The frame drawn: the resize observers told just after its layout, then every live observer where its cells are, as
   * read then. `late` runs between that read and its telling (a task of its own): what a busy page does meanwhile. Then
   * the next frame begins: its scroll events (`events`), then its callbacks.
   */
  const draw = (late, events) => {
    layout();
    const read = [];
    rig.readAt = { top: grid.parentElement.top, left: grid.parentElement.left };
    for (const o of observers.filter((x) => x.live && x.targets.length)) {
      const entries = o.targets.map((t) => {
        const w = where.get(t.dataset.cell ?? t.key) ?? SEEN;
        return { target: t, boundingClientRect: w.box, rootBounds: o.root ? port : { top: 0, left: 0, bottom: 900, right: 1440 }, intersectionRatio: w.shown };
      });
      read.push([o, entries]);
    }
    late?.();
    for (const [o, entries] of read) if (o.live) o.cb(entries, o);
    events?.();
    frame();
  };
  /** The grid's scroller drawn anew: the old one out of the page, the grid in another, at its start. */
  const replaceWrap = () => {
    rig.wrap.gone = true;
    rig.wrap = grid.parentElement = new FakeNode();
    rig.wrap.parentElement = panel;
    panel.kids = [rig.wrap];
    return rig.wrap;
  };
  const tick = () => new Promise((r) => setTimeout(r, 0));
  /** The cell drawn again (its row redrawn): the old one gone from the page, a new one in its place. */
  const redraw = (r, c) => {
    const k = `${r}:${c}`;
    at.get(k).isConnected = false;
    at.delete(k);
    return cell(r, c);
  };
  const rig = { api, calls, cell, input, redraw, replaceWrap, where, draw, layout, frame, tick, observers, sizes, cleanups, last: null, lands: null, readAt: null, from: null, selection: null, filtered: new Set(), active: null, measured: 0, stuck: false, now: 0, wait, reads: 0, scroll, wrap, panel, elsewhere, doc, listeners };
  return rig;
}

test("N1b: a cell in view is focused without a scroll, and never scrolled", async () => {
  const g = revealRig();
  g.api.scrollToCell(3, 2);
  g.api.focusGridCell(3, 2);
  await g.tick();
  assert.deepEqual(g.calls, [["focus", "3:2", { preventScroll: true }]]);
  g.draw();
  assert.deepEqual(g.calls, [["focus", "3:2", { preventScroll: true }]], "in view: nothing scrolls");
  assert.equal(g.observers.length, 2, "one batch: the scroller's observer and the window's");
  assert.ok(g.observers.every((o) => !o.live), "both observers are let go once read");
});

test("N1b: past the bottom fold, Enter's next cell is scrolled to its nearest edge, as before", async () => {
  const g = revealRig();
  g.where.set("12:2", { box: { top: 490, left: 100, bottom: 512, right: 200 }, shown: 0.4 });
  g.api.scrollToCell(12, 2);
  g.api.focusGridCell(12, 2);
  await g.tick();
  g.draw();
  assert.deepEqual(g.calls, [
    ["focus", "12:2", { preventScroll: true }],
    ["scrollIntoView", "12:2", { block: "nearest", inline: "nearest" }],
    // After a scroll the frame read is stale: the focus's own reveal runs as the browser's (a no-op once in view).
    ["scrollIntoViewIfNeeded", "12:2", true],
  ]);
});

test("N1b: a focus alone brings a hidden cell back the way focus() did (centered if hidden)", async () => {
  const g = revealRig();
  g.where.set("2:2", { box: { top: -900, left: 100, bottom: -878, right: 200 }, shown: 0 });
  g.api.focusGridCell(2, 2);
  await g.tick();
  g.draw();
  assert.deepEqual(g.calls, [["focus", "2:2", { preventScroll: true }], ["scrollIntoViewIfNeeded", "2:2", true]]);
});

test("N1b: a cell inside a scroll margin (under the row heads) is still scrolled", async () => {
  const g = revealRig();
  g.where.set("4:0", { box: { top: 100, left: 10, bottom: 122, right: 90 }, shown: 1 });
  g.api.scrollToCell(4, 0);
  await g.tick();
  g.draw();
  assert.deepEqual(g.calls, [["scrollIntoView", "4:0", { block: "nearest", inline: "nearest" }]]);
});

test("N1b: a batch read before another batch's scroll is stale, and reveals as before", async () => {
  const g = revealRig();
  g.where.set("30:2", { box: { top: 900, left: 100, bottom: 922, right: 200 }, shown: 0 });
  g.api.scrollToCell(30, 2);
  await g.tick();
  const [port, view] = g.observers;
  const entry = (o, t) => ({ target: t, boundingClientRect: g.where.get(t.dataset.cell).box, rootBounds: o.root ? { top: 0, left: 0, bottom: 500, right: 800 } : { top: 0, left: 0, bottom: 900, right: 1440 }, intersectionRatio: 0 });
  // The first batch's scroller read arrives: the batch is closed, so a cell asked for now opens a second one.
  port.cb(port.targets.map((t) => entry(port, t)), port);
  g.api.scrollToCell(5, 2);
  await g.tick();
  assert.equal(g.observers.length, 4, "a second batch");
  assert.ok(!port.targets.some((t) => t.dataset.cell === "5:2"), "never added to a batch already read");
  // The second's frame is read, then the first batch settles (30:2 is out of view: scrolled as the next frame begins).
  // The second is told after that scroll of what was read before it: stale.
  g.layout();
  view.cb(view.targets.map((t) => entry(view, t)), view);
  g.frame();
  g.draw();
  assert.deepEqual(g.calls, [
    ["scrollIntoView", "30:2", { block: "nearest", inline: "nearest" }],
    ["scrollIntoView", "5:2", { block: "nearest", inline: "nearest" }],
  ]);
});

test("N1b: keys to cells in view, asked for between a reveal's read and its scroll, scroll nothing", async () => {
  const g = revealRig();
  g.where.set("30:2", PAST);
  g.api.scrollToCell(30, 2);
  await g.tick();
  // Each frame: its callbacks (the reveal due), its layout and read, the observers told, then the next key.
  const tell = () => {
    g.layout();
    for (const o of g.observers.filter((x) => x.live && x.targets.length)) {
      o.cb(o.targets.map((t) => {
        const { box, shown } = g.where.get(t.dataset.cell) ?? { box: { top: 100, left: 100, bottom: 122, right: 200 }, shown: 1 };
        return { target: t, boundingClientRect: box, rootBounds: { top: 0, left: 0, bottom: 500, right: 800 }, intersectionRatio: shown };
      }), o);
    }
  };
  const scrolls = [];
  for (let i = 0; i < 5; i++) {
    tell();
    g.api.scrollToCell(29 - i, 2);
    await g.tick();
    g.frame();
    scrolls.push(g.calls.length);
  }
  assert.deepEqual(scrolls, [1, 1, 1, 1, 1], "the reveal's own scroll alone");
  assert.equal(g.calls[0][1], "30:2");
});

test("N1b: a cell drawn again before the frame is read: the one drawn now is revealed, as the old call would", async () => {
  const g = revealRig();
  g.api.scrollToCell(3, 2);
  await g.tick();
  const old = g.cell(3, 2);
  const fresh = g.redraw(3, 2);
  assert.notEqual(old, fresh);
  g.draw();
  assert.deepEqual(g.calls, [["scrollIntoView", "3:2", { block: "nearest", inline: "nearest" }]]);
  assert.equal(g.calls.length, 1);
  assert.equal(g.last, fresh, "on the cell drawn now");
});

test("N1b: a frozen pane's cell keeps the old calls, at once (the browser scrolls and focuses it unstuck)", async () => {
  const g = revealRig({ frozen: { rows: 2, cols: 2 } });
  g.api.scrollToCell(5, 1);
  g.api.focusGridCell(5, 1);
  g.api.scrollToCell(1, 6);
  await g.tick();
  assert.deepEqual(g.calls, [
    ["scrollIntoView", "5:1", { block: "nearest", inline: "nearest" }],
    ["focus", "5:1", null],
    ["scrollIntoView", "1:6", { block: "nearest", inline: "nearest" }],
  ]);
  assert.equal(g.observers.length, 0, "never watched");
  const h = revealRig({ frozen: { rows: 2, cols: 2 } });
  h.api.scrollToCell(5, 4);
  await h.tick();
  h.draw();
  assert.deepEqual(h.calls, [], "a cell past the panes, in view, is left as it is");
});

test("N1b: a scroll of the grid (or around it) after the ask stands: the old call had already run, so it is dropped", async () => {
  for (const at of ["wrap", "panel", "doc"]) {
    const g = revealRig();
    g.api.focusGridCell(3, 2);
    await g.tick();
    // The cell showed when asked (Escape in its editor); the grid is then scrolled to its top before the frame.
    g.scroll(g[at]);
    g.where.set("3:2", { box: { top: -400, left: 100, bottom: -378, right: 200 }, shown: 0 });
    g.draw();
    assert.deepEqual(g.calls, [["focus", "3:2", { preventScroll: true }]], `${at}: never scrolled back to the cell`);
  }
});

test("N1b: a scroll elsewhere (a thread's list) or the reveal's own drops nothing", async () => {
  const g = revealRig();
  g.where.set("30:2", { box: { top: 900, left: 100, bottom: 922, right: 200 }, shown: 0 });
  g.api.scrollToCell(30, 2);
  await g.tick();
  g.scroll(g.elsewhere);
  g.draw();
  assert.deepEqual(g.calls, [["scrollIntoView", "30:2", { block: "nearest", inline: "nearest" }]]);
  // The next key's cell, asked before the frame that tells of the reveal's own scroll.
  g.where.set("31:2", { box: { top: 930, left: 100, bottom: 952, right: 200 }, shown: 0 });
  g.api.scrollToCell(31, 2);
  await g.tick();
  g.scroll(g.wrap);
  g.draw();
  assert.deepEqual(g.calls.at(-1), ["scrollIntoView", "31:2", { block: "nearest", inline: "nearest" }], "the reveal's own scroll is not a later one");
  await new Promise((r) => setTimeout(r, 5));
  for (const f of g.cleanups) f();
  assert.equal(g.listeners.size, 0, "the scroll listener goes with the grid");
});

// A scroll made right after Escape, undone (itm_01MAPWC0J5QK2HVFD3XDRTXSAG): the reveal asked for as the cell's editor
// closes ran after it, and brought the grid back to the cell just left. Two ways, each with the cell drawn again or not.
const AWAY = { box: { top: -400, left: 100, bottom: -378, right: 200 }, shown: 0 };
const PAST = { box: { top: 490, left: 100, bottom: 512, right: 200 }, shown: 0.4 };

test("N1b: a scroll told of in the frames after a reveal's own stands: one event tells of both", async () => {
  for (const at of ["wrap", "panel"]) {
    const g = revealRig();
    // The editor opens on a cell half under the fold: revealed, the grid left at 385.
    const el = g.input(39, 20);
    g.where.set(el.key, PAST);
    g.lands = 385;
    g.wrap.top = 385;
    g.api.focusEditor(el, 39, 20);
    await g.tick();
    g.draw();
    assert.equal(g.calls.filter((c) => c[0] === "scrollIntoViewIfNeeded").length, 1);
    // Escape, then a scroll to the top, its event sent while the reveal's own is still due.
    g.api.focusGridCell(39, 20);
    await Promise.resolve();
    if (at === "wrap") g.wrap.top = 0;
    else g.panel.top = 120;
    g.scroll(g[at]);
    g.where.set("39:20", AWAY);
    const before = g.calls.length;
    g.draw();
    assert.equal(g.calls.length, before, `${at}: never scrolled back to the cell`);
  }
});

test("N1b: the reveal's own event alone drops nothing: the grid is where it left it", async () => {
  const g = revealRig();
  g.where.set("30:2", PAST);
  g.lands = 40;
  g.api.scrollToCell(30, 2);
  await g.tick();
  g.draw();
  g.where.set("31:2", PAST);
  g.lands = 62;
  g.api.scrollToCell(31, 2);
  await Promise.resolve();
  g.scroll(g.wrap);
  g.draw();
  assert.deepEqual(g.calls.at(-1), ["scrollIntoView", "31:2", { block: "nearest", inline: "nearest" }]);
  assert.equal(g.wrap.top, 62);
});

test("N1b: a scroll made between the frame read and the reveal stands, though its event is not sent yet", async () => {
  for (const at of ["wrap", "panel"]) {
    for (const redrawn of [false, true]) {
      const g = revealRig();
      g.wrap.top = 388;
      g.where.set("39:20", PAST);
      g.api.focusGridCell(39, 20);
      await g.tick();
      if (redrawn) g.redraw(39, 20);
      g.draw(() => (g[at].top = at === "wrap" ? 0 : 120));
      assert.deepEqual(g.calls, [["focus", "39:20", { preventScroll: true }]], `${at}${redrawn ? ", the cell drawn again" : ""}: never scrolled back to the cell`);
      // With no scroll made, the same cell is revealed.
      const h = revealRig();
      h.wrap.top = 388;
      h.where.set("39:20", PAST);
      h.api.focusGridCell(39, 20);
      await h.tick();
      if (redrawn) h.redraw(39, 20);
      h.draw();
      assert.deepEqual(h.calls.at(-1), ["scrollIntoViewIfNeeded", "39:20", true]);
    }
  }
});

test("N1b: a scroll made after the grid's own, both after the ask, stands; the grid's own alone does not", async () => {
  // The second batch told of its frame before the first scrolls, or after.
  for (const [scrolled, first] of [[false, false], [true, false], [false, true]]) {
    const g = revealRig();
    g.where.set("30:2", PAST);
    g.where.set("31:2", PAST);
    g.api.scrollToCell(30, 2);
    await g.tick();
    const [port, view] = g.observers;
    const tell = (o) => o.cb(o.targets.map((t) => ({ target: t, boundingClientRect: PAST.box, rootBounds: null, intersectionRatio: PAST.shown })), o);
    // The first batch closed by its first answer, a second is asked for and its frame read, the grid at 0; the first
    // scrolls, to 40, as the next frame begins: where the second was read is no longer where the grid's own scroll left it.
    tell(port);
    g.api.scrollToCell(31, 2);
    await Promise.resolve();
    g.layout();
    g.lands = 40;
    tell(view);
    if (first) for (const o of g.observers.slice(2)) tell(o);
    g.frame();
    assert.equal(g.wrap.top, 40);
    if (!first) {
      g.draw(() => {
        if (scrolled) g.wrap.top = 0;
      });
    }
    assert.deepEqual(g.calls.map((c) => c[1]), scrolled ? ["30:2"] : ["30:2", "31:2"]);
  }
});

// #72595 M1-M5 (itm_01MAQ4JQYHXBWYJG4Q64RH2ZYW).
test("N1b: a script's scroll in the very frame read stands: its event comes as the next one begins", async () => {
  for (const at of ["wrap", "panel", "doc"]) {
    const g = revealRig();
    g.where.set("39:20", PAST);
    g.api.scrollToCell(39, 20);
    g.api.focusGridCell(39, 20);
    await g.tick();
    // In its requestAnimationFrame, before the layout read: where the scrollers stand then already has it.
    if (at !== "doc") g[at].top = 700;
    g.draw(undefined, () => g.scroll(g[at]));
    assert.deepEqual(g.calls, [["focus", "39:20", { preventScroll: true }]], `${at}: never scrolled back to the cell`);
    g.where.set("40:20", PAST);
    g.api.scrollToCell(40, 20);
    await g.tick();
    g.draw();
    assert.equal(g.calls.at(-1)[1], "40:20", `${at}: the next cell asked for is revealed`);
  }
});

test("N1b: WebKit's own scroll to a field's caret drops no editor's reveal, whenever it comes; a scroll away does", async () => {
  // The field is wholly past the top and the left in the frame read, or already cut off at the edge by that scroll.
  const FAR = { box: { top: -1416, left: -1210, bottom: -1380, right: -1089 }, shown: 0 };
  const CUT = { box: { top: -7, left: -35, bottom: 29, right: 86 }, shown: 0.57 };
  const open = async (where, top, left) => {
    const g = revealRig();
    const el = g.input(4, 3, "451");
    g.where.set(el.key, where);
    g.wrap.top = top;
    g.wrap.left = left;
    g.api.focusEditor(el, 4, 3);
    await g.tick();
    fields.set(g, el);
    return g;
  };
  const fields = new Map();
  const el = (g) => fields.get(g);
  // After the read (as it comes in Safari): the grid put back where it was read, then the whole field's own scroll.
  for (const told of [true, false]) {
    const g = await open(FAR, 1596, 1588);
    g.draw(undefined, () => {
      g.wrap.scrollTo(413, 187);
      if (told) g.scroll(g.wrap);
    });
    assert.deepEqual(g.calls.at(-2), ["scrollIntoViewIfNeeded", "in:4:3", true], `its event ${told ? "sent" : "still due"}`);
    assert.deepEqual(g.calls.at(-1), ["scrollBy", -40, -24], "then clear of the heads");
    assert.deepEqual(g.from, [1596, 1588], "from where it was read, never from the caret's edge");
    const { top, left } = el(g).getBoundingClientRect();
    assert.deepEqual([top, left], [24, 40], "and clear of the heads");
  }
  // Before it: read cut off at the edge, its event a frame later.
  const h = await open(CUT, 187, 413);
  h.draw(undefined, () => h.scroll(h.wrap));
  assert.deepEqual(h.calls.at(-2), ["scrollIntoViewIfNeeded", "in:4:3", true]);
  // Someone else's, to where the field shows nowhere: it stands, made in the frame read or after it.
  const k = await open(FAR, 1596, 1588);
  k.draw(undefined, () => k.scroll(k.wrap));
  assert.deepEqual(k.calls.map((c) => c[0]), ["focus", "caret"]);
  const n = await open(CUT, 187, 413);
  n.draw(() => (n.wrap.top = 900), () => n.scroll(n.wrap));
  assert.deepEqual(n.calls.map((c) => c[0]), ["focus", "caret"]);
  assert.equal(n.wrap.top, 900);
  // A cell in part in view is no field: a script's scroll in the frame read stands.
  const c = revealRig();
  c.where.set("4:3", CUT);
  c.api.focusGridCell(4, 3);
  await c.tick();
  c.wrap.top = 187;
  c.draw(undefined, () => c.scroll(c.wrap));
  assert.deepEqual(c.calls.map((x) => x[0]), ["focus"]);
});

test("N1b: a cell out of view is scrolled to as the next frame begins, never before; one in view asks for no frame", async () => {
  const g = revealRig();
  g.where.set("39:20", PAST);
  g.api.scrollToCell(39, 20);
  await g.tick();
  g.draw(undefined, () => assert.equal(g.calls.length, 0, "read and told, not scrolled to yet"));
  assert.equal(g.calls.length, 1);
  // The grid gone meanwhile: nothing scrolls.
  const h = revealRig();
  h.where.set("39:20", PAST);
  h.api.scrollToCell(39, 20);
  await h.tick();
  h.draw(undefined, () => h.cleanups.forEach((f) => f()));
  assert.equal(h.calls.length, 0);
});

test("N1b: a sideways scroll stands as one up or down does, on each way it is told", async () => {
  for (const at of ["wrap", "panel"]) {
    // Made after the frame read, no event sent yet.
    const g = revealRig();
    g.wrap.left = 90;
    g.where.set("39:20", PAST);
    g.api.focusGridCell(39, 20);
    await g.tick();
    g.draw(() => (g[at].left = 300));
    assert.deepEqual(g.calls, [["focus", "39:20", { preventScroll: true }]], `${at}: after the frame read`);
    // Told by the event that tells of the reveal's own.
    const h = revealRig();
    h.where.set("30:2", PAST);
    h.where.set("31:2", PAST);
    h.api.scrollToCell(30, 2);
    await h.tick();
    h.draw();
    h.api.scrollToCell(31, 2);
    await h.tick();
    h[at].left = 300;
    h.scroll(h[at]);
    h.draw();
    assert.deepEqual(h.calls.map((c) => c[1]), ["30:2"], `${at}: with the reveal's own event`);
  }
});

test("N1b: the grid's scroller drawn anew after a reveal: the old one, out of the page at 0, drops nothing", async () => {
  // The next cell, asked for in the new scroller while the last reveal's event is due (a panel's, told of the same frame).
  const g = revealRig();
  g.where.set("30:2", PAST);
  g.where.set("31:2", PAST);
  g.lands = 385;
  g.api.scrollToCell(30, 2);
  await g.tick();
  g.draw();
  assert.equal(g.wrap.top, 385);
  g.replaceWrap();
  g.api.scrollToCell(31, 2);
  await g.tick();
  g.scroll(g.panel);
  g.draw();
  assert.deepEqual(g.calls.map((c) => c[1]), ["30:2", "31:2"]);
  // Drawn anew between the frame read and the reveal: the cell drawn now is revealed.
  const h = revealRig();
  h.wrap.top = 385;
  h.where.set("30:2", PAST);
  h.api.scrollToCell(30, 2);
  await h.tick();
  h.draw(() => {
    h.replaceWrap();
    h.redraw(30, 2);
  });
  assert.deepEqual(h.calls.map((c) => c[1]), ["30:2"]);
  // The new one scrolled after the frame read, no event sent yet: it stands, whatever the last reveal left the old at.
  const n = revealRig();
  n.where.set("30:2", PAST);
  n.where.set("31:2", PAST);
  n.api.scrollToCell(30, 2);
  await n.tick();
  n.draw();
  n.replaceWrap();
  n.api.scrollToCell(31, 2);
  await n.tick();
  n.scroll(n.panel);
  n.draw(() => (n.wrap.top = 200));
  assert.deepEqual(n.calls.map((c) => c[1]), ["30:2"]);
  // A scroll of the new one is never the last reveal's: it stands.
  const k = revealRig();
  k.where.set("30:2", PAST);
  k.where.set("31:2", PAST);
  k.api.scrollToCell(30, 2);
  await k.tick();
  k.draw();
  k.replaceWrap();
  k.api.scrollToCell(31, 2);
  await k.tick();
  k.wrap.top = 200;
  k.scroll(k.wrap);
  k.draw();
  assert.deepEqual(k.calls.map((c) => c[1]), ["30:2"]);
});

test("N1b: where the grid stands is read in the frame's resize observer, never in the key's task nor for a cell in view", async () => {
  const g = revealRig();
  g.api.scrollToCell(3, 2);
  g.api.focusGridCell(3, 2);
  await g.tick();
  assert.equal(g.reads, 0, "nothing read in the key's task");
  assert.equal(g.sizes.length, 1);
  let read = 0;
  g.draw(() => (read = g.reads));
  assert.equal(read, 4, "once each way, the grid's scroller and what is around it, in the resize observer");
  assert.equal(g.reads, read, "in view: read no more");
  assert.ok(g.sizes.every((o) => !o.live) && g.api.revealIos.size === 0, "and let go");
});

test("N1b: with no IntersectionObserver, the old calls run as they did", async () => {
  const g = revealRig({ io: false });
  g.api.scrollToCell(3, 2);
  g.api.focusGridCell(3, 2);
  await g.tick();
  assert.deepEqual(g.calls, [["scrollIntoView", "3:2", { block: "nearest", inline: "nearest" }], ["focus", "3:2", null]]);
});

test("N1b: the observers still waiting are let go when the grid goes", async () => {
  const g = revealRig();
  g.api.scrollToCell(3, 2);
  await g.tick();
  assert.ok(g.observers.some((o) => o.live));
  for (const f of g.cleanups) f();
  assert.ok(g.observers.every((o) => !o.live));
  assert.equal(g.api.revealIos.size, 0);
});

// The inline editor's input as it opens (itm_01MAETNKARZCHDNQ5V1MTN9JRF): its focus forced style and layout (~15 ms).
test("N1b: an editor opening on a cell in view is focused without a scroll, its caret at the end", async () => {
  const g = revealRig();
  const el = g.input(3, 2, "4321");
  g.api.focusEditor(el, 3, 2);
  assert.deepEqual(g.calls, [["focus", "in:3:2", { preventScroll: true }], ["caret", "in:3:2", 4, 4]], "focused and its caret put, at once");
  await g.tick();
  g.draw();
  assert.equal(g.calls.length, 2, "in view: nothing scrolls");
  assert.ok(g.observers.every((o) => !o.live));
});

test("N1b: an editor opening on a cell scrolled away is brought back as its focus did", async () => {
  const g = revealRig();
  const el = g.input(2, 2);
  g.where.set(el.key, { box: { top: -900, left: 100, bottom: -878, right: 220 }, shown: 0 });
  g.api.focusEditor(el, 2, 2);
  await g.tick();
  g.draw();
  assert.deepEqual(g.calls.slice(2), [["scrollIntoViewIfNeeded", "in:2:2", true], ["scrollBy", 0, -24]], "and out from under the column heads");
  // Half under the bottom fold (no scroll margins of its own: its own box decides).
  const h = revealRig();
  const half = h.input(9, 2);
  h.where.set(half.key, { box: { top: 490, left: 100, bottom: 512, right: 220 }, shown: 0.4 });
  h.api.focusEditor(half, 9, 2);
  await h.tick();
  h.draw();
  assert.deepEqual(h.calls.at(-1), ["scrollIntoViewIfNeeded", "in:9:2", true]);
});

test("N1b: an editor in a frozen pane's cell in view is focused without a scroll too; with no observer, the old focus", async () => {
  const g = revealRig({ frozen: { rows: 2, cols: 2 } });
  g.where.set("in:1:5", { box: { top: 48, left: 300, bottom: 72, right: 420 }, shown: 1 });
  g.where.set("in:6:0", { box: { top: 200, left: 40, bottom: 224, right: 160 }, shown: 1 });
  g.api.focusEditor(g.input(1, 5, "x"), 1, 5);
  g.api.focusEditor(g.input(6, 0), 6, 0);
  await g.tick();
  g.draw();
  assert.deepEqual(g.calls, ["in:1:5", "in:6:0"].flatMap((k, i) => [["focus", k, { preventScroll: true }], ["caret", k, 1 - i, 1 - i]]), "nothing scrolls");
  const h = revealRig({ io: false });
  h.api.focusEditor(h.input(3, 2), 3, 2);
  assert.deepEqual(h.calls, [["scrollIntoViewIfNeeded", "in:3:2", true], ["focus", "in:3:2", null], ["caret", "in:3:2", 0, 0]]);
});

test("N1b: an editor closed before the frame is read reveals nothing", async () => {
  const g = revealRig();
  const el = g.input(2, 2);
  g.where.set(el.key, { box: { top: -900, left: 100, bottom: -878, right: 220 }, shown: 0 });
  g.api.focusEditor(el, 2, 2);
  await g.tick();
  el.isConnected = false;
  g.draw();
  assert.deepEqual(g.calls.map((c) => c[0]), ["focus", "caret"]);
});

test("N1b: where scrollIntoViewIfNeeded is missing (Gecko), a focus's reveal goes to the nearest edge", async () => {
  const g = revealRig();
  delete g.cell(2, 2).scrollIntoViewIfNeeded;
  g.where.set("2:2", { box: { top: -900, left: 100, bottom: -878, right: 200 }, shown: 0 });
  g.api.focusGridCell(2, 2);
  await g.tick();
  g.draw();
  assert.deepEqual(g.calls, [["focus", "2:2", { preventScroll: true }], ["scrollIntoView", "2:2", { block: "nearest", inline: "nearest" }]]);
});

test("N1b: on a touch screen (a coarse pointer) the cell is shown, then the editor keeps the focus that scrolls, so iOS lifts it above its keyboard", async () => {
  const g = revealRig({ fingers: true });
  const el = g.input(9, 2, "12");
  g.where.set(el.key, { box: { top: 490, left: 100, bottom: 512, right: 220 }, shown: 0.4 });
  g.api.focusEditor(el, 9, 2);
  await g.tick();
  g.draw();
  // Scrolled to first: WebKit's own focus brings its caret alone to the edge, a frame later, and cuts the cell off.
  assert.deepEqual(g.calls, [["scrollIntoViewIfNeeded", "in:9:2", true], ["focus", "in:9:2", null], ["caret", "in:9:2", 2, 2]], "at once; nothing watched");
  assert.equal(g.observers.length, 0);
  // The grid's own cells are focused quietly still: no keyboard comes up for a cell.
  g.api.focusGridCell(3, 2);
  await g.tick();
  assert.deepEqual(g.calls.at(-1), ["focus", "3:2", { preventScroll: true }]);
  // Where the call is missing (Gecko), to its nearest edge first all the same: its focus leaves a field that shows in part
  // as it is (#73720 Minor 4).
  const h = revealRig({ fingers: true });
  const gecko = h.input(9, 2);
  h.where.set(gecko.key, { box: { top: 490, left: 100, bottom: 512, right: 220 }, shown: 0.4 });
  delete gecko.scrollIntoViewIfNeeded;
  h.api.focusEditor(gecko, 9, 2);
  assert.deepEqual(h.calls, [["scrollIntoView", "in:9:2", { block: "nearest", inline: "nearest" }], ["focus", "in:9:2", null], ["caret", "in:9:2", 0, 0]]);
  assert.equal(gecko.getBoundingClientRect().bottom, 500, "whole, before its focus");
});

// An editor covered by what sticks over the grid (itm_01MAQMME27AZVFRMBRD5ZWSMJR): the heads are over the scroller's top and
// left, the frozen rows and columns past them, so a field inside the scroller may lie under them, whole or in part.
const PANES = { rows: 2, cols: 2 };
const at = (top, left) => ({ box: { top, left, bottom: top + 24, right: left + 120 }, shown: 1 });
/** Each way an editor opens: watched (a mouse), and at once (a touch screen). */
const opened = async (rig, r, c, where) => {
  const el = rig.input(r, c);
  rig.where.set(el.key, where);
  rig.wrap.top = 600;
  rig.wrap.left = 700;
  rig.readAt = { top: 600, left: 700 };
  rig.api.focusEditor(el, r, c);
  await rig.tick();
  // By touch it is done already, nothing watched.
  if (rig.observers.length) rig.draw();
  const b = el.getBoundingClientRect();
  return { top: b.top, left: b.left, scroll: [rig.wrap.top - 600, rig.wrap.left - 700] };
};

test("an editor opens clear of the heads and of the frozen panes its cell scrolls under, by mouse and by touch", async () => {
  for (const fingers of [false, true]) {
    const by = fingers ? "touch" : "mouse";
    const none = { rows: 0, cols: 0 };
    for (const [what, frozen, r, c, from, to] of [
      ["under the column heads", none, 9, 5, at(10, 300), [24, 300]],
      ["under the row heads", none, 9, 5, at(200, 5), [200, 40]],
      ["under both", none, 9, 5, at(0, 0), [24, 40]],
      ["past the top and the left", none, 9, 5, at(-300, -200), [24, 40]],
      ["cut off by half a pixel's rounding", none, 9, 5, at(23.6, 39.6), [23.6, 39.6]],
      ["under the frozen rows", PANES, 9, 5, at(50, 300), [72, 300]],
      ["under the frozen columns", PANES, 9, 5, at(200, 100), [200, 240]],
      ["past the top and the left, with panes", PANES, 9, 5, at(-300, -200), [72, 240]],
      ["a frozen row's, scrolled under the frozen columns", PANES, 1, 5, at(48, 100), [48, 240]],
      ["a frozen column's, scrolled under the frozen rows", PANES, 9, 1, at(50, 140), [72, 140]],
    ]) {
      const g = revealRig({ frozen, fingers });
      const end = await opened(g, r, c, from);
      assert.deepEqual([end.top, end.left], to, `${by}: ${what}`);
      // A frozen cell's own axis is never scrolled: it shows there wherever the sheet is.
      if (r < frozen.rows) assert.equal(end.scroll[0], 0, `${by}: ${what}: not up or down`);
      if (c < frozen.cols) assert.equal(end.scroll[1], 0, `${by}: ${what}: not sideways`);
    }
    // In both panes: nothing over it, nothing scrolled, whatever the browser's own calls would do.
    const g = revealRig({ frozen: PANES, fingers });
    assert.deepEqual((await opened(g, 1, 1, at(48, 140))).scroll, [0, 0], `${by}: in both panes`);
    // One frozen way only: the other head alone is over the cells past it.
    const rows = revealRig({ frozen: { rows: 2, cols: 0 }, fingers });
    const past = await opened(rows, 9, 5, at(50, 20));
    assert.deepEqual([past.top, past.left], [72, 40], `${by}: rows alone frozen`);
    // The last frozen row a filter hides is not drawn: the one over it is what covers.
    const hid = revealRig({ frozen: PANES, fingers });
    hid.filtered.add(1);
    assert.equal((await opened(hid, 9, 5, at(30, 300))).top, 48, `${by}: the last frozen row hidden`);
    // A merge that runs past the panes scrolls with the rest: under the heads, it is brought out past the panes.
    const run = revealRig({ frozen: PANES, fingers, loose: { at: "1:1", top: true, left: false } });
    const m = await opened(run, 1, 1, at(-40, 140));
    assert.deepEqual([m.top, m.scroll[1]], [72, 0], `${by}: a merge past the frozen rows`);
    const wide = revealRig({ frozen: PANES, fingers, loose: { at: "1:1", top: false, left: true } });
    const w = await opened(wide, 1, 1, at(48, -40));
    assert.deepEqual([w.left, w.scroll[0]], [240, 0], `${by}: a merge past the frozen columns`);
    // Past the far edges, too: brought back along the axis it scrolls on, as any cell is.
    const foot = revealRig({ frozen: PANES, fingers, loose: { at: "1:1", top: true, left: false } });
    assert.equal((await opened(foot, 1, 1, at(520, 140))).top, 476, `${by}: a merge past the frozen rows, below the fold`);
    const far = revealRig({ frozen: PANES, fingers, loose: { at: "1:1", top: false, left: true } });
    assert.equal((await opened(far, 1, 1, at(48, 900))).left, 680, `${by}: a merge past the frozen columns, past the right fold`);
  }
});

test("an editor in view and clear of what sticks scrolls nothing, and reads nothing more", async () => {
  const g = revealRig({ frozen: PANES });
  const end = await opened(g, 9, 5, at(72, 240));
  assert.deepEqual([end.scroll, g.calls.map((c) => c[0])], [[0, 0], ["focus", "caret"]]);
});

test("a touch focus that scrolls a frozen pane's field by where it would sit unstuck is put back; the keyboard's lift is kept", async () => {
  const g = revealRig({ frozen: PANES, fingers: true });
  const el = g.input(1, 5);
  g.where.set(el.key, at(48, 300));
  g.wrap.top = 600;
  g.readAt = { top: 600, left: 0 };
  el.focus = (o) => {
    g.calls.push(["focus", el.key, o ?? null]);
    g.wrap.top = 0;
  };
  g.api.focusEditor(el, 1, 5);
  assert.equal(g.wrap.top, 600);
  assert.deepEqual(g.calls.at(-2), ["focus", el.key, null], "a focus that scrolls: never preventScroll");
});

// The browser's own move of the scroller as the grid is drawn at another size (itm_01MAQMMDFRREKKQBZS0Z7EFQH3): its scroll
// event says no more than a person's does, so what brings a cell into view there never waits on a frame.
test("a zoom and Find's jump onto another sheet reveal at once: the browser's move to fit the new size drops nothing", async () => {
  // As it was, left to the next frame: the sheet shorter, the scroller moved to its end, its event dropping the reveal.
  const old = revealRig();
  old.wrap.top = 4093;
  old.where.set("2:1", AWAY);
  old.api.scrollToCell(2, 1);
  await old.tick();
  old.wrap.top = 2894;
  old.draw(undefined, () => old.scroll(old.wrap));
  assert.deepEqual(old.calls, [], "a watched reveal cannot tell that move from someone's");
  const g = revealRig();
  g.active = { r: 2, c: 1 };
  g.wrap.top = 2894;
  g.readAt = { top: 2894, left: 0 };
  g.where.set("2:1", AWAY);
  g.lands = 2446;
  g.api.scrollJumpTo(2, 1);
  for (let i = 0; i < 4; i++) await Promise.resolve();
  assert.deepEqual(g.calls, [["scrollIntoView", "2:1", { block: "nearest", inline: "nearest" }]], "in the task that drew it, no frame waited for");
  // The menu's focus, asked for in the next frame, takes that scroll's event for the grid's own; someone's after it stands.
  for (const someone of [false, true]) {
    g.api.focusGridCell(2, 1);
    await Promise.resolve();
    if (someone) g.wrap.top = 1200;
    g.scroll(g.wrap);
    g.where.set("2:1", someone ? AWAY : SEEN);
    g.draw();
    assert.equal(g.calls.filter((c) => c[0] !== "focus").length, 1);
    if (someone) assert.equal(g.wrap.top, 1200);
  }
});

test("a landing ends clear of the heads and panes", async () => {
  for (const [frozen, left, top] of [[{ rows: 0, cols: 0 }, 40, 24], [PANES, 240, 72]]) {
    const g = revealRig({ frozen });
    g.active = { r: 9, c: 5 };
    // As the browser leaves it: at the scroller's very edge, under them.
    g.where.set("9:5", at(0, 0));
    g.wrap.top = g.wrap.left = 500;
    g.readAt = { top: 500, left: 500 };
    g.api.scrollJumpTo(9, 5);
    await g.tick();
    const b = g.cell(9, 5).getBoundingClientRect();
    assert.deepEqual([b.top, b.left], [top, left]);
    // All of it the grid's own scroll: its event drops no reveal asked for next.
    g.where.set("30:5", PAST);
    g.api.scrollToCell(30, 5);
    await g.tick();
    g.scroll(g.wrap);
    g.draw();
    assert.equal(g.calls.at(-1)[1], "30:5");
  }
});

test("a zoom and Find's jump onto another sheet go through the landing, never a watched reveal", () => {
  assert.match(src, /setZoom\(Number\(cmd\.slice\(5\)\)\);\s*(?:\/\/[^\n]*\s*)*const a = activeAt\(\);\s*if \(a\) scrollJumpTo\(a\.r, a\.c\);\s*return;/);
  // The menu's focus, a frame later, never scrolls: a scroll made since the zoom is someone's.
  assert.match(src, /if \(id\.startsWith\("zoom-"\)\) requestAnimationFrame\(\(\) => cellEl\(a\.r, a\.c\)\?\.focus\(\{ preventScroll: true \}\)\);\s*else requestAnimationFrame\(\(\) => focusGridCell\(a\.r, a\.c\)\);/);
  const find = span("  async function runFind(", "  /**\n   * The workbook searched for");
  assert.match(find, /const redrawn = m\.sheet !== active\(\) \|\| growTo !== null;/);
  assert.match(find, /if \(redrawn\) \{\s*(?:\/\/[^\n]*\s*)*const cell = anchorToMerge\(at, untrack\(liveMerges\)\);\s*const picked = pick\(at, null\);\s*scrollJumpTo\(cell\.r0, cell\.c0\);\s*return picked;\s*\}\s*await pick\(at\);\s*scrollToCell\(m\.r, m\.c\);/, "the pick scrolls to nothing of its own, and the jump comes after it (a pick forgets one)");
});

// WebKit's late scroll to the caret of an editor closed within a frame of opening (itm_01MAQT0S9YFMEPY934HK71W0BP, #73974).
const CLOSED_CUT = { box: { top: 490, left: 100, bottom: 512, right: 200 }, shown: 0.4 };
test("an editor closed within a frame of opening: WebKit's late scroll to its caret never leaves the cell cut off", async () => {
  // Asked for in the editor's own batch, or in one of its own once that was read; its cell, or the next (Enter).
  for (const own of [false, true]) {
    for (const next of [false, true]) {
      // The caret's scroll before the cell's read, its event before or after it; or after the read, its event sent or not.
      for (const late of ["before, told before", "before, told after", "after, told", "after, not told"]) {
        const g = revealRig();
        const el = g.input(39, 5, "42");
        g.where.set(el.key, CLOSED_CUT);
        g.where.set("39:5", CLOSED_CUT);
        g.where.set("40:5", { box: { top: 512, left: 100, bottom: 534, right: 200 }, shown: 0 });
        g.wrap.top = 300;
        g.api.focusEditor(el, 39, 5);
        await g.tick();
        if (own) {
          // Read and told: its reveal waits for the next frame, which has not begun.
          g.layout();
          for (const o of g.observers) o.cb(o.targets.map((t) => ({ target: t, boundingClientRect: CLOSED_CUT.box, rootBounds: { top: 0, left: 0, bottom: 500, right: 800 }, intersectionRatio: 0.4 })), o);
        }
        el.isConnected = false;
        g.api.focusGridCell(next ? 40 : 39, 5);
        await Promise.resolve();
        // To the caret: the cell a few pixels off the edge still.
        const caret = () => (g.wrap.top = 307);
        if (late.startsWith("before")) caret();
        if (late === "before, told before") g.scroll(g.wrap);
        g.draw(undefined, () => {
          if (late.startsWith("after")) caret();
          if (late === "before, told after" || late === "after, told") g.scroll(g.wrap);
        });
        const name = `${own ? "its own batch" : "the editor's"}, ${next ? "Enter" : "Escape"}, ${late}`;
        assert.deepEqual(g.calls.at(-1), ["scrollIntoViewIfNeeded", next ? "40:5" : "39:5", true], name);
        assert.equal(g.wrap.top, late.startsWith("after") ? 300 : 307, `${name}: from where it was read`);
      }
    }
  }
});

test("a scroll someone makes after Escape stands, the editor closed within a frame or not", async () => {
  const AWAY_NOW = { box: { top: -400, left: 100, bottom: -378, right: 200 }, shown: 0 };
  for (const told of ["before", "after", "not yet"]) {
    // Away; back to where the cell shows whole; and, the editor long closed, to where it shows in part.
    for (const [to, box, soon] of [[1400, AWAY_NOW, true], [900, CLOSED_CUT, false]]) {
      const g = revealRig();
      const el = g.input(39, 5, "42");
      g.where.set(el.key, SEEN);
      g.api.focusEditor(el, 39, 5);
      await g.tick();
      if (!soon) g.draw();
      el.isConnected = false;
      g.api.focusGridCell(39, 5);
      await Promise.resolve();
      if (told !== "not yet") {
        g.wrap.top = to;
        g.where.set("39:5", box);
        if (told === "before") g.scroll(g.wrap);
        g.draw(undefined, () => told === "after" && g.scroll(g.wrap));
      } else {
        g.where.set("39:5", CLOSED_CUT);
        g.draw(() => (g.wrap.top = to));
      }
      assert.equal(g.wrap.top, to, `${told}, ${soon ? "at once" : "later"}`);
      assert.ok(!g.calls.some((c) => /^scroll/.test(c[0])), `${told}, ${soon ? "at once" : "later"}: nothing scrolled`);
    }
  }
  // Closed at once and scrolled to where its cell shows whole and clear: nothing is cut off, so it is not the caret's.
  const g = revealRig();
  const el = g.input(39, 5, "42");
  g.where.set(el.key, CLOSED_CUT);
  g.where.set("39:5", CLOSED_CUT);
  g.api.focusEditor(el, 39, 5);
  await g.tick();
  el.isConnected = false;
  g.api.focusGridCell(39, 5);
  await Promise.resolve();
  g.draw(() => (g.wrap.top = 60));
  assert.equal(g.wrap.top, 60);
});

test("Escape lets go of the caret its editor left in the cell, once the cell has the focus; never a selection elsewhere", async () => {
  assert.match(src, /if \(!at\) return;\s*focusGridCell\(at\.r, at\.c\);\s*dropCaret\(at\.r, at\.c\);/, "as Escape closes it");
  const g = revealRig();
  for (const [anchorNode, dropped] of [[g.cell(3, 2), true], [g.cell(4, 2), false], [null, false]]) {
    g.calls.length = 0;
    g.selection = { anchorNode, removeAllRanges: () => g.calls.push(["dropped"]) };
    g.api.focusGridCell(3, 2);
    g.api.dropCaret(3, 2);
    await g.tick();
    assert.deepEqual(g.calls.map((c) => c[0]), dropped ? ["focus", "dropped"] : ["focus"]);
  }
  g.selection = null;
  g.api.dropCaret(3, 2);
  await g.tick();
});

test("a caret's scroll is looked for only by what is asked while its editor's reveal waits, never by what comes after", async () => {
  const g = revealRig();
  const tell = (os) => { for (const o of os) if (o.live) o.cb(o.targets.map((t) => { const w = g.where.get(t.dataset.cell ?? t.key) ?? SEEN; return { target: t, boundingClientRect: w.box, rootBounds: { top: 0, left: 0, bottom: 500, right: 800 }, intersectionRatio: w.shown }; }), o); };
  const el = g.input(39, 5, "42");
  g.where.set(el.key, CLOSED_CUT);
  g.api.focusEditor(el, 39, 5);
  await g.tick();
  g.layout();
  tell(g.observers);
  // Closed: its cell's own reveal, asked while the editor's waits for the next frame, comes under the caret's scroll.
  el.isConnected = false;
  g.where.set("39:5", CLOSED_CUT);
  g.api.focusGridCell(39, 5);
  await Promise.resolve();
  g.frame();
  // The editor's done with, and that one half read: the next asked for has nothing to do with the caret.
  g.layout();
  tell([g.observers[2]]);
  g.api.scrollToCell(39, 5);
  await Promise.resolve();
  assert.equal(g.observers.length, 6, "a batch of its own");
  g.layout();
  tell(g.observers.slice(4));
  g.wrap.top += 7;
  g.frame();
  assert.ok(!g.calls.some((c) => /^scroll/.test(c[0])), "someone's scroll, the cell cut off by it: it stands");
});

// #73720 Minor 2: what no test failed on when changed.
test("a document's scroll event while the grid's own is due may be both: where the scrollers stand decides", async () => {
  const g = revealRig();
  g.where.set("30:2", PAST);
  g.where.set("31:2", PAST);
  g.api.scrollToCell(30, 2);
  await g.tick();
  g.draw();
  g.api.scrollToCell(31, 2);
  await g.tick();
  g.scroll(g.doc);
  g.draw();
  assert.deepEqual(g.calls.map((c) => c[1]), ["30:2", "31:2"], "no scroller moved: revealed");
});

test("a batch out of view from its second cell on reveals from that one; once stale, all of it", async () => {
  // Fresh: the first cell is in view, and is left alone; the two after it follow.
  const g = revealRig();
  g.where.set("31:2", PAST);
  for (const r of [3, 31, 32]) g.api.scrollToCell(r, 2);
  await g.tick();
  g.draw();
  assert.deepEqual(g.calls.map((c) => c[1]), ["31:2", "32:2"]);
  // Stale: the same three, a reveal of an earlier batch scrolling between their read and their own.
  const h = revealRig();
  h.where.set("50:2", PAST);
  h.where.set("31:2", PAST);
  h.api.scrollToCell(50, 2);
  await h.tick();
  const tell = (os) => { for (const o of os) if (o.live) o.cb(o.targets.map((t) => { const w = h.where.get(t.dataset.cell) ?? SEEN; return { target: t, boundingClientRect: w.box, rootBounds: { top: 0, left: 0, bottom: 500, right: 800 }, intersectionRatio: w.shown }; }), o); };
  h.layout();
  tell(h.observers);
  for (const r of [3, 31, 32]) h.api.scrollToCell(r, 2);
  await h.tick();
  h.layout();
  tell(h.observers.slice(2));
  h.frame();
  assert.deepEqual(h.calls.map((c) => c[1]), ["50:2", "3:2", "31:2", "32:2"]);
});

test("a field scrolled out sideways alone shows nowhere: that scroll is no caret's, and stands", async () => {
  // In line with the scroller up and down, wholly past its right edge, then its left.
  for (const [left, x] of [[790, 0], [10, 900]]) {
    const g = revealRig();
    const el = g.input(4, 3, "451");
    g.where.set(el.key, { box: { top: 200, left, bottom: 224, right: left + 120 }, shown: 0.1 });
    g.wrap.left = 400;
    g.api.focusEditor(el, 4, 3);
    await g.tick();
    g.draw(undefined, () => {
      g.wrap.left = x;
      g.scroll(g.wrap);
    });
    assert.deepEqual([g.wrap.left, g.calls.map((c) => c[0])], [x, ["focus", "caret"]]);
  }
});

test("WebKit's scroll to a caret undone, every scroller around the grid goes back to where it was read", async () => {
  const g = revealRig();
  const el = g.input(4, 3, "451");
  g.where.set(el.key, { box: { top: 490, left: 100, bottom: 526, right: 220 }, shown: 0.3 });
  g.panel.top = 50;
  g.panel.left = 9;
  g.api.focusEditor(el, 4, 3);
  await g.tick();
  g.draw(undefined, () => {
    g.panel.scrollTo(12, 57);
    g.wrap.top = 6;
    g.scroll(g.wrap);
  });
  assert.deepEqual([g.panel.top, g.panel.left], [50, 9]);
  assert.deepEqual(g.from, [0, 0]);
});

// Clear of what sticks over the grid (itm_01MAFZT0C8DFHAABD1X10AA3FV): the heads and the frozen panes lie over the
// scroller's own box, so a cell under them is in view to the browser.
test("an editor opening under a head or a pane is moved clear of it: at once under a finger, from the frame with a mouse", async () => {
  const under = { x: -31, y: -7 };
  const touch = revealRig({ fingers: true, offset: under });
  touch.api.focusEditor(touch.input(4, 3, "9"), 4, 3);
  assert.deepEqual(touch.calls.map((c) => c[0]), ["scrollIntoViewIfNeeded", "focus", "caret", "scrollBy"]);
  assert.deepEqual(touch.calls.at(-1), ["scrollBy", -31, -7]);
  const mouse = revealRig({ offset: under });
  mouse.api.focusEditor(mouse.input(4, 3, "9"), 4, 3);
  await mouse.tick();
  assert.deepEqual(mouse.calls.map((c) => c[0]), ["focus", "caret"], "nothing scrolls in the key's own task");
  mouse.draw();
  assert.deepEqual(mouse.calls.at(-1), ["scrollBy", -31, -7], "in view to the browser, yet moved out from under");
  // A cell of the grid (no editor) keeps the reveal it had.
  mouse.api.focusGridCell(5, 3);
  await mouse.tick();
  mouse.draw();
  assert.deepEqual(mouse.calls.at(-1), ["focus", "5:3", { preventScroll: true }]);
  // A cell in a frozen row, its column scrolled under the frozen ones: clear across, each way.
  const pane = revealRig({ frozen: { rows: 2, cols: 2 }, offset: { x: -40, y: 0 }, fingers: true });
  pane.api.focusEditor(pane.input(1, 5), 1, 5);
  assert.deepEqual(pane.calls, [["scrollIntoViewIfNeeded", "in:1:5", true], ["focus", "in:1:5", null], ["caret", "in:1:5", 0, 0], ["scrollBy", -40, 0]]);
  const quiet = revealRig({ frozen: { rows: 2, cols: 2 }, offset: { x: -40, y: 0 } });
  quiet.api.focusEditor(quiet.input(1, 5), 1, 5);
  await quiet.tick();
  assert.deepEqual(quiet.calls.map((c) => c[0]), ["focus", "caret"]);
  quiet.draw();
  assert.deepEqual(quiet.calls.at(-1), ["scrollBy", -40, 0]);
});

test("a scroll made before an open editor is moved clear of the panes stands", async () => {
  for (const at of ["wrap", "panel"]) {
    for (const scrolled of [false, true]) {
      const g = revealRig({ offset: { x: 0, y: -18 } });
      g.wrap.top = 388;
      g.api.focusEditor(g.input(4, 3, "9"), 4, 3);
      await g.tick();
      // In view in the frame read, under a pane; scrolled (or not) before the answer, with no event sent yet.
      g.draw(() => {
        if (scrolled) g[at].top = at === "wrap" ? 200 : 120;
      });
      assert.deepEqual(g.calls.filter((c) => c[0] === "scrollBy"), scrolled ? [] : [["scrollBy", 0, -18]], `${at}, ${scrolled ? "scrolled" : "not scrolled"}`);
      assert.equal(g.wrap.top, !scrolled ? 370 : at === "wrap" ? 200 : 388);
    }
  }
});

test("a scroll told of as the next frame begins stands over an editor in view under a pane: WebKit makes none to its caret", async () => {
  const g = revealRig({ offset: { x: 0, y: -18 } });
  g.wrap.top = 388;
  g.api.focusEditor(g.input(4, 3, "9"), 4, 3);
  await g.tick();
  // The field still shows after it, as after WebKit's own scroll to a caret: only a field read out of view had that one.
  g.draw(undefined, () => {
    g.wrap.top = 350;
    g.scroll(g.wrap);
  });
  assert.deepEqual(g.calls.map((c) => c[0]), ["focus", "caret"]);
  assert.equal(g.wrap.top, 350, "never put back");
});

test("a scroll made before an editor opens, told of only after, never leaves it hidden: under a pane or out of view", async () => {
  for (const [what, box, offset, want] of [
    ["under a pane", undefined, { x: 0, y: -18 }, ["focus", "caret", "scrollIntoViewIfNeeded", "scrollBy"]],
    ["out of view", { top: -90, left: 100, bottom: -68, right: 200 }, { x: 0, y: 0 }, ["focus", "caret", "scrollIntoViewIfNeeded"]],
  ]) {
    const g = revealRig({ offset });
    const el = g.input(4, 3, "9");
    if (box) g.where.set(el.key, { box, shown: 0 });
    // Scrolled, then F2 on a slow frame: the scroll's event is sent as the next one begins, ahead of its layout and read.
    g.wrap.top = 388;
    g.api.focusEditor(el, 4, 3);
    await g.tick();
    g.scroll(g.wrap);
    g.draw();
    assert.deepEqual(g.calls.map((c) => c[0]), want, what);
  }
  // A grid cell's reveal is dropped for it still: the next key, or its editor opening, brings it back.
  const c = revealRig();
  c.where.set("30:2", PAST);
  c.api.scrollToCell(30, 2);
  await c.tick();
  c.scroll(c.wrap);
  c.draw();
  assert.deepEqual(c.calls, []);
  // So is the cell's of an editor closed again before that frame (Escape at once), out of view: nothing is typed there any
  // more. (One left showing in part is brought in whole: WebKit's late scroll to the closed editor's caret does that.)
  const e = revealRig();
  const shut = e.input(30, 2, "9");
  e.where.set("30:2", AWAY);
  e.api.focusEditor(shut, 30, 2);
  shut.isConnected = false;
  e.api.focusGridCell(30, 2);
  await e.tick();
  e.scroll(e.wrap);
  e.draw();
  assert.deepEqual(e.calls.map((x) => x[0]), ["focus", "caret", "focus"]);
});

test("an editor asked for once a cell's batch has read its frame, not told yet, is read from the next in one of its own", async () => {
  for (const [what, scrolled] of [["scrolled between", true], ["not scrolled", false]]) {
    const g = revealRig({ offset: { x: 0, y: -18 } });
    // A click on the cell; the frame laid out and read, its answers still on their way.
    g.api.focusGridCell(4, 3);
    await g.tick();
    g.layout();
    // Then a scroll and F2, before those answers; the scroll's event as the next frame begins.
    if (scrolled) g.wrap.top = 388;
    g.api.focusEditor(g.input(4, 3, "9"), 4, 3);
    await g.tick();
    assert.equal(g.observers.length, 4, `${what}: a batch of its own`);
    if (scrolled) g.scroll(g.wrap);
    g.draw();
    assert.deepEqual(g.calls.at(-1), ["scrollBy", 0, -18], `${what}: brought out from under the pane`);
    assert.equal(g.calls.filter((c) => c[0] === "scrollBy").length, 1, what);
  }
});

test("an editor read out of view is scrolled to whole, then clear of the panes, WebKit's scroll to its caret undone first", async () => {
  for (const caret of [false, true]) {
    const g = revealRig({ offset: { x: -31, y: -18 } });
    const el = g.input(4, 3, "451");
    g.where.set(el.key, { box: { top: -1416, left: -1210, bottom: -1380, right: -1089 }, shown: 0 });
    g.wrap.top = 1596;
    g.wrap.left = 1588;
    g.api.focusEditor(el, 4, 3);
    await g.tick();
    g.draw(undefined, () => {
      assert.deepEqual(g.calls.map((c) => c[0]), ["focus", "caret"], "nothing scrolls before the next frame");
      if (!caret) return;
      g.wrap.scrollTo(413, 187);
      g.scroll(g.wrap);
    });
    assert.deepEqual(g.calls.slice(2), [["scrollIntoViewIfNeeded", "in:4:3", true], ["scrollBy", -31, -18]]);
    assert.deepEqual(g.from, [1596, 1588], "from where it was read");
  }
});

test("moving an open editor clear of the panes is the grid's own scroll: the next reveal still runs", async () => {
  for (const fingers of [false, true]) {
    const g = revealRig({ fingers, offset: { x: -31, y: -18 } });
    g.wrap.top = 388;
    g.api.focusEditor(g.input(4, 3, "9"), 4, 3);
    await g.tick();
    g.draw();
    assert.deepEqual(g.calls.at(-1), ["scrollBy", -31, -18]);
    // Asked for while that scroll's event is still due, which then comes.
    g.where.set("31:2", PAST);
    g.api.scrollToCell(31, 2);
    await Promise.resolve();
    g.scroll(g.wrap);
    g.draw();
    assert.deepEqual(g.calls.at(-1), ["scrollIntoView", "31:2", { block: "nearest", inline: "nearest" }], fingers ? "under a finger" : "with a mouse");
  }
});

test("editorOffset: clear of the corner, the frozen rows and columns and the window; a cell that sticks never moves its axis", () => {
  const code = strip(`${span("type RevealHow = ", "/** A cell read from the engine:")}\n${span("function clientBox(", "const VALIGNS = [")}`);
  const box = (left, top, right, bottom) => ({ left, top, right, bottom, width: right - left, height: bottom - top });
  const at = (cell, { frozen = { rows: 0, cols: 0 }, style = {}, hidden = [], innerHeight = 900 } = {}) => {
    // The scroller at 100,50 to 900,650; a head row 30 tall and row heads 40 wide; frozen rows 24 tall, columns 80 wide.
    const table = {
      parentElement: { getBoundingClientRect: () => box(100, 50, 900, 650), clientLeft: 0, clientTop: 0, clientWidth: 800, clientHeight: 600 },
      querySelector: (s) => {
        const row = /tr\[data-r="(\d+)"\]>th/.exec(s);
        const col = /th\[data-col="(\d+)"\]/.exec(s);
        const b = row ? (hidden.includes(+row[1]) ? box(0, 0, 0, 0) : box(100, 80 + 24 * row[1], 140, 104 + 24 * row[1])) : col ? box(140 + 80 * col[1], 50, 220 + 80 * col[1], 80) : box(100, 50, 140, 80);
        return { getBoundingClientRect: () => b };
      },
    };
    const el = { closest: () => ({ getBoundingClientRect: () => cell }) };
    const run = new Function("window", "getComputedStyle", `${code}\nreturn editorOffset;`)({ innerWidth: 1440, innerHeight }, () => ({ position: "relative", left: "auto", top: "auto", ...style }));
    return run(el, table, frozen);
  };
  assert.deepEqual(at(box(300, 200, 380, 224)), { x: 0, y: 0 }, "clear already");
  assert.deepEqual(at(box(120, 60, 200, 84)), { x: -20, y: -20 }, "under both heads");
  assert.deepEqual(at(box(300, 640, 380, 664)), { x: 0, y: 14 }, "past the bottom edge");
  assert.deepEqual(at(box(300, 600, 380, 624), { innerHeight: 610 }), { x: 0, y: 14 }, "past the window's");
  assert.deepEqual(at(box(300, 79.7, 380, 103.7)), { x: 0, y: 0 }, "half a pixel spared for rounding");
  const frozen = { rows: 2, cols: 1 };
  assert.deepEqual(at(box(200, 110, 280, 134), { frozen }), { x: -20, y: -18 }, "under a frozen row and column");
  assert.deepEqual(at(box(200, 80, 280, 104), { frozen, style: { position: "sticky", top: "30px" } }), { x: -20, y: 0 }, "a frozen row's cell moves across only");
  assert.deepEqual(at(box(140, 110, 220, 134), { frozen, style: { position: "sticky", left: "40px" } }), { x: 0, y: -18 }, "a frozen column's moves down only");
  assert.deepEqual(at(box(300, 104, 380, 128), { frozen, hidden: [1] }), { x: 0, y: 0 }, "a frozen row a filter hides covers nothing");
  assert.deepEqual(at(box(100, 200, 1000, 224)), { x: -40, y: 0 }, "wider than the room: its start shows");
  assert.deepEqual(at(box(300, 400, 380, 424), { frozen: { rows: 30, cols: 0 } }), { x: 0, y: 0 }, "panes that fill the scroller leave nowhere to move it");
});

// #74425 P2-1: scrollbars that take up space lie inside the scroller's box, and over nothing it shows.
test("a field, or a closed editor's cell, cut off by no more than a scrollbar's width is cut off all the same", async () => {
  for (const closed of [false, true]) {
    const g = revealRig({ bars: 15 });
    // Half past the visible foot as its frame is read; WebKit's scroll to its caret then leaves it 3px past it.
    const box = { box: { top: 488, left: 100, bottom: 512, right: 220 }, shown: 0.5 };
    const el = g.input(39, 5, "42");
    g.where.set(el.key, box);
    g.wrap.top = 300;
    g.api.focusEditor(el, 39, 5);
    await g.tick();
    if (closed) {
      el.isConnected = false;
      g.where.set("39:5", box);
      g.cell(39, 5).scrollIntoViewIfNeeded = () => {
        g.from = [g.wrap.top, g.wrap.left];
        g.wrap.top += 12;
      };
      g.api.focusGridCell(39, 5);
      await Promise.resolve();
    }
    g.draw(undefined, () => {
      g.wrap.top = 309;
      g.scroll(g.wrap);
    });
    assert.deepEqual(g.from, [300, 0], `${closed ? "closed" : "open"}: put back where it was read, then revealed`);
    assert.ok((closed ? g.cell(39, 5) : el).getBoundingClientRect().bottom <= 500, "whole, above the scrollbar");
  }
  // Wholly behind the scrollbar it shows nowhere: a scroll to there is someone's.
  const k = revealRig({ bars: 15 });
  const el = k.input(39, 5, "42");
  k.where.set(el.key, { box: { top: 488, left: 100, bottom: 512, right: 220 }, shown: 0.5 });
  k.wrap.top = 300;
  k.api.focusEditor(el, 39, 5);
  await k.tick();
  k.draw(undefined, () => {
    k.wrap.top = 286;
    k.scroll(k.wrap);
  });
  assert.equal(k.wrap.top, 286);
});

// #76480: the browser scrolls to a frozen pane's cell by where it would sit unstuck, past its scroll margins (48px, the row
// heads 40), so each focus, scroll or editor there moved the grid 8px sideways.
test("a frozen pane's cell never moves the grid along the axis it sticks on: focused, scrolled to, landed on or typed in", async () => {
  for (const [r, c, sideways, down] of [[14, 1, false, true], [1, 7, true, false], [1, 1, false, false]]) {
    for (const how of ["focusGridCell", "scrollToCell", "scrollJumpTo", "focusEditor", "focusEditor by touch"]) {
      const g = revealRig({ frozen: PANES, fingers: how.endsWith("touch") });
      g.active = { r, c };
      const start = { top: 260, left: 150 };
      Object.assign(g.wrap, start);
      const cell = g.cell(r, c);
      const el = g.input(r, c, "7");
      // Both of its axes moved by the browser, whatever the call.
      const nudge = () => {
        g.wrap.left -= 8;
        g.wrap.top -= 5;
      };
      const focus = (o) => o?.preventScroll || nudge();
      for (const e of [cell, el]) Object.assign(e, { focus, scrollIntoView: nudge, scrollIntoViewIfNeeded: nudge });
      // Out of view as read, so that the watched editor is scrolled to as well.
      g.where.set(el.key, { box: { top: 100, left: 300, bottom: 124, right: 420 }, shown: 0.4 });
      for (let i = 0; i < 3; i++) {
        if (how.startsWith("focusEditor")) g.api.focusEditor(el, r, c);
        else g.api[how](r, c);
        await g.tick();
        if (g.observers.some((o) => o.live)) g.draw();
        g.where.set(el.key, { box: { top: 100, left: 300, bottom: 124, right: 420 }, shown: 0.4 });
      }
      assert.equal(g.wrap.left === start.left, !sideways, `${r}:${c} ${how}: sideways ${g.wrap.left}`);
      assert.equal(g.wrap.top === start.top, !down, `${r}:${c} ${how}: up and down ${g.wrap.top}`);
    }
  }
});

// #74425 Minor 1: the panes stick only once measured, in the frame after their sheet is drawn.
test("a landing on a sheet with frozen panes measures them first, and scrolls only once they stick", async () => {
  for (const [frozen, measured] of [[PANES, 1], [{ rows: 0, cols: 0 }, 0]]) {
    const g = revealRig({ frozen });
    g.active = { r: 9, c: 5 };
    g.cell(9, 5).scrollIntoView = () => g.calls.push(["landed", g.stuck]);
    g.api.scrollJumpTo(9, 5);
    await g.tick();
    assert.equal(g.measured, measured);
    assert.deepEqual(g.calls[0], ["landed", measured === 1]);
  }
});

// itm_01MAS7NS8S82T7JSZFSHSDTTAP, 4a: one event tells of the reveal's own scroll and of the user's after it.
test("a user's scroll after a reveal's own, then F2: the editor is shown, though one event told of both", async () => {
  const g = revealRig();
  g.where.set("30:2", PAST);
  g.lands = 385;
  g.api.scrollToCell(30, 2);
  await g.tick();
  g.draw();
  g.lands = null;
  assert.equal(g.wrap.top, 385, "the reveal's own scroll, its event still due");
  g.wrap.top = 900;
  const el = g.input(4, 3, "9");
  g.where.set(el.key, { box: { top: -300, left: 100, bottom: -276, right: 220 }, shown: 0 });
  g.api.focusEditor(el, 4, 3);
  await g.tick();
  // Its frame begins with the event that tells of both, then is read; nothing scrolls after it.
  g.scroll(g.wrap);
  g.draw();
  assert.ok(g.calls.some((c) => c[0] === "scrollIntoViewIfNeeded" && c[1] === "in:4:3"), "revealed");
  assert.equal(el.getBoundingClientRect().top, 24, "clear of the heads");
});

// 4b: a wheel's or a trackpad's scroll still coasting as F2 opens the editor.
/** `ms` gone by, then the two frames a grid is looked at in before it is taken to be at rest. */
const restFor = (g, ms) => {
  g.wait(ms);
  g.frame();
  g.frame();
};
/** An editor opened at `box` with the grid `coasting` (a scroll told of before its frame is read) or at rest. */
const opening = async (box, coasting, frozen, fingers = false) => {
  const g = revealRig({ frozen, fingers });
  const el = g.input(9, 5, "9");
  g.where.set(el.key, box);
  g.wrap.top = 600;
  g.api.focusEditor(el, 9, 5);
  await g.tick();
  if (coasting) g.scroll(g.wrap);
  return { g, el };
};
const UNDER = at(30, 300);
const GONE = { ...at(-300, 300), shown: 0 };
test("an editor opened while the grid still coasts is shown once it comes to rest, wherever the scroll left it", async () => {
  for (const [what, box] of [["under a pane", UNDER], ["out of view", GONE], ["in view", at(200, 300)]]) {
    const { g, el } = await opening(box, true, PANES);
    const step = (by) => {
      g.wrap.top += by;
      g.scroll(g.wrap);
    };
    g.draw(undefined, () => step(40));
    // On for longer than the wait, no gap between its events as long: left alone meanwhile.
    let at = g.wrap.top;
    for (const by of [120, 80, 40, 20]) {
      g.wait(60);
      step(by);
      g.frame();
      at += by;
      assert.equal(g.wrap.top, at, `${what}: never fought while it goes on`);
    }
    assert.ok(el.getBoundingClientRect().top < 72, `${what}: covered or gone by then`);
    // A page too slow to say so in time: the event that comes with the next frame puts it off again.
    g.wait(120);
    step(6);
    g.frame();
    g.frame();
    assert.equal(g.wrap.top, at + 6, `${what}: still coasting`);
    // Or that comes later still (WebKit's): the grid has moved from one frame to the next.
    g.wait(120);
    g.frame();
    g.wrap.top += 6;
    g.frame();
    g.frame();
    assert.equal(g.wrap.top, at + 12, `${what}: still coasting, told of or not`);
    restFor(g, 120);
    assert.equal(el.getBoundingClientRect().top, 72, `${what}: at rest, clear of the panes`);
    // Once: whatever is scrolled after that is someone's.
    g.scroll(g.wrap);
    g.wrap.top = 1500;
    g.scroll(g.wrap);
    restFor(g, 1000);
    assert.equal(g.wrap.top, 1500, `${what}: a scroll after it rests stands`);
  }
});

test("a scroll begun once the editor has opened is someone's, not a coast: never undone", async () => {
  for (const [what, box] of [["under a pane", UNDER], ["out of view", GONE], ["in view", at(200, 300)]]) {
    const { g } = await opening(box, false, PANES);
    g.draw(undefined, () => {
      g.wrap.top = 1500;
      g.scroll(g.wrap);
    });
    restFor(g, 1000);
    assert.equal(g.wrap.top, 1500, what);
  }
  // Nor is the grid's own scroll taken for one: a reveal, its event told of before F2 or after it, then someone's scroll.
  for (const before of [true, false]) {
    const g = revealRig();
    g.where.set("30:2", PAST);
    g.lands = 385;
    g.api.scrollToCell(30, 2);
    await g.tick();
    g.draw();
    g.lands = null;
    const el = g.input(4, 3, "9");
    g.where.set(el.key, SEEN);
    if (before) g.scroll(g.wrap);
    g.api.focusEditor(el, 4, 3);
    await g.tick();
    if (!before) g.scroll(g.wrap);
    g.draw();
    g.wrap.top = 1500;
    g.scroll(g.wrap);
    restFor(g, 1000);
    assert.equal(g.wrap.top, 1500, `the grid's own, told of ${before ? "before" : "after"} F2`);
  }
});

test("a coast is known by a scroll told of just before F2 too: by touch, whose editor waits for no frame, and at a sheet's end", async () => {
  for (const fingers of [false, true]) {
    for (const [ago, follows] of [[0, true], [119, true], [400, true], [120, false]]) {
      const g = revealRig({ frozen: PANES, fingers });
      const el = g.input(9, 5, "9");
      g.where.set(el.key, at(200, 300));
      g.wrap.top = 600;
      g.readAt = { top: 600, left: 0 };
      g.scroll(g.wrap);
      // Long gone by, yet no frame drawn since: a page too slow to say whether it rests, never one that does.
      g.wait(ago);
      if (!follows) {
        g.frame();
        g.frame();
      }
      g.api.focusEditor(el, 9, 5);
      await g.tick();
      // No event as its frame is read (the scroll at the sheet's end already, say), then more of it.
      if (!fingers) g.draw();
      g.wait(60);
      g.wrap.top = 900;
      g.scroll(g.wrap);
      restFor(g, 120);
      const name = `${fingers ? "touch" : "mouse"}, ${ago}ms before`;
      if (follows) assert.equal(el.getBoundingClientRect().top, 72, `${name}: shown at rest`);
      else assert.equal(g.wrap.top, 900, `${name}: at rest by then, so someone's scroll: it stands`);
    }
  }
});

test("a coast is followed for its open editor alone: closed, or the grid gone, nothing scrolls", async () => {
  for (const end of ["closed", "gone", "elsewhere"]) {
    const { g, el } = await opening(at(200, 300), true, PANES);
    g.draw();
    if (end === "closed") el.isConnected = false;
    if (end === "gone") for (const f of g.cleanups) f();
    g.wrap.top = 1500;
    // A thread's list scrolling on is no part of it: the wait is not put off for it.
    g.wait(60);
    if (end === "elsewhere") g.scroll(g.elsewhere);
    restFor(g, 60);
    if (end === "elsewhere") assert.equal(el.getBoundingClientRect().top, 72);
    else assert.equal(g.wrap.top, 1500, end);
  }
});

test("a coast that leaves its editor whole and clear scrolls nothing; one told of with the grid's own is followed too", async () => {
  const { g } = await opening(at(200, 300), true, PANES);
  g.draw();
  g.wrap.top += 20;
  g.scroll(g.wrap);
  restFor(g, 120);
  assert.deepEqual(g.calls.map((c) => c[0]), ["focus", "caret"]);
  // A reveal's own scroll, a wheel turned after it, then F2: one event tells of both, and the wheel's go on.
  const h = revealRig();
  h.where.set("30:2", PAST);
  h.lands = 385;
  h.api.scrollToCell(30, 2);
  await h.tick();
  h.draw();
  h.lands = null;
  h.wrap.top = 420;
  const el = h.input(4, 3, "9");
  h.where.set(el.key, SEEN);
  h.api.focusEditor(el, 4, 3);
  await h.tick();
  h.scroll(h.wrap);
  h.draw(undefined, () => {
    h.wrap.top = 900;
    h.scroll(h.wrap);
  });
  assert.equal(h.wrap.top, 900);
  restFor(h, 120);
  assert.equal(el.getBoundingClientRect().top, 24, "shown at rest");
});

test("a wheel still turning at the sheet's end, with nothing left to scroll, is a coast too; one over another list is not", async () => {
  for (const over of ["cell", "elsewhere"]) {
    const { g, el } = await opening(at(200, 300), true, PANES);
    g.draw();
    g.wrap.top = 900;
    for (let i = 0; i < 4; i++) {
      g.wait(60);
      g.scroll(over === "cell" ? g.wrap : g.elsewhere, "wheel");
      g.frame();
      g.frame();
    }
    assert.equal(g.wrap.top === 900, over === "cell", `over ${over}: ${over === "cell" ? "left alone while it turns" : "no part of it"}`);
    restFor(g, 120);
    assert.equal(el.getBoundingClientRect().top, 72);
  }
  // Turned just before F2, too: no scroll event has come for long.
  const h = revealRig({ frozen: PANES, fingers: true });
  const el = h.input(9, 5, "9");
  h.where.set(el.key, at(200, 300));
  h.readAt = { top: 0, left: 0 };
  h.wait(5000);
  h.scroll(h.wrap, "wheel");
  h.api.focusEditor(el, 9, 5);
  h.wrap.top = 300;
  restFor(h, 120);
  assert.equal(el.getBoundingClientRect().top, 72);
});

test("each event starts the wait for rest over; with no editor open, no layout is read to tell the grid is at rest", async () => {
  const { g } = await opening(at(200, 300), true, PANES);
  g.draw();
  g.wrap.top = 900;
  g.wait(60);
  g.scroll(g.wrap);
  // As long since the first event as a rest takes, not since the last.
  restFor(g, 60);
  assert.equal(g.wrap.top, 900, "not at rest yet");
  restFor(g, 60);
  assert.notEqual(g.wrap.top, 900, "at rest, and shown");
  const h = revealRig({ frozen: PANES });
  h.scroll(h.wrap);
  restFor(h, 120);
  assert.equal(h.reads, 0);
});

test("a cell a part of a pixel short is moved by a whole one: WebKit scrolls by no part of one", async () => {
  for (const [offset, by] of [[{ x: 0.98, y: -0.6 }, [1, -1]], [{ x: -31.3, y: 18.002 }, [-32, 18]]]) {
    const g = revealRig({ fingers: true, offset });
    g.api.focusEditor(g.input(4, 3, "9"), 4, 3);
    await g.tick();
    assert.deepEqual(g.calls.at(-1), ["scrollBy", ...by]);
  }
});
