// `itm_01MAD3RBFCTNT72P7EQA34ZCQ3`: one watch for what moves a sideways strip's ends with no scroll (`kit/stripBoxes`
// `watchStripBoxes`), shared by the strips that mark their ends: ChromeTools' `watchScrollEnds` (the PDF editor's
// `ScrollRow` marks through it too) and the hive's `moreEnds`. Before, the PDF bar watched only its own box and never a
// tool's words, and the hive's strip never a chip's box: a tool or a chip growing in place (a late web font) left a
// stale fade. Checked here, with stand-in observers: each child's border box is watched, a boxless (`display: contents`)
// child's own children in its place, words changing are heard, a size and a mutation each reach the caller's own
// callback, and every strip uses it (each keeping its own marks and timing).
//
// `itm_01MADHKFXEHRZ2PM096W8CXVXA`: the PDF bar's `ScrollRow` kept a copy of `watchScrollEnds`' marks on a signed
// `scrollLeft`, so right to left (where it runs 0 down to negative) `data-scrolled` never set and `data-more` never
// cleared at the end; and `pdf-editor.css` faded only left to right. It now calls `watchScrollEnds` (whose right-to-left
// marks `deliverables-strip-fade-resize.test.mjs` runs), and its rows mirror their fades as the surface's strips do.
//
// `itm_01MADQ4AVB4013JYNZD083XEPW`: which ends have more past them is now one reading (`stripEnds`) for every strip:
// the hive's `moreEnds` read a signed `scrollLeft` as left to right only (its fades stuck on the wrong side right to
// left), and `watchScrollEnds`' `Math.abs` let a rubber-band bounce past the start (WebKit's overshoot) flash the near
// fade. It reads the strip's direction as the stylesheets mirror by, and holds the position to the strip's run.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
/** Comment and code alike as one line of words: a reflowed docstring wraps anywhere and still says the same. */
const flat = (text) => text.replace(/\s*\n\s*(?:\*(?!\/)|\/\/)?\s*/g, " ").replace(/\s+/g, " ");

const { stripEnds, watchStripBoxes } = await load("kit/stripBoxes");

const node = (display = "flex", children = []) => ({ display, children });

/** Stand-in observers and computed style for one test; what each was asked kept to be read back. */
function stage(t, { style = true } = {}) {
  const saved = { ResizeObserver: globalThis.ResizeObserver, MutationObserver: globalThis.MutationObserver, getComputedStyle: globalThis.getComputedStyle };
  const ros = [];
  const mos = [];
  let reads = 0;
  globalThis.ResizeObserver = class {
    constructor(cb) {
      this.cb = cb;
      this.boxes = new Map();
      this.disconnected = false;
      ros.push(this);
    }
    observe(el, options) {
      this.boxes.set(el, options?.box ?? "content-box");
    }
    unobserve(el) {
      this.boxes.delete(el);
    }
    disconnect() {
      this.boxes.clear();
      this.disconnected = true;
    }
    resized(el) {
      if (this.boxes.has(el)) this.cb([{ target: el }], this);
    }
  };
  globalThis.MutationObserver = class {
    constructor(cb) {
      this.cb = cb;
      this.disconnected = false;
      mos.push(this);
    }
    observe(el, options) {
      this.target = el;
      this.options = options;
    }
    disconnect() {
      this.disconnected = true;
    }
    fire(records) {
      if (!this.disconnected) this.cb(records, this);
    }
  };
  if (style) globalThis.getComputedStyle = (el) => (reads++, { display: el.display });
  else delete globalThis.getComputedStyle;
  t.after(() => {
    for (const [k, v] of Object.entries(saved)) {
      if (v === undefined) delete globalThis[k];
      else globalThis[k] = v;
    }
  });
  return { ros, mos, reads: () => reads };
}

describe("watchStripBoxes", () => {
  test("the strip's own box, and each child's border box (a padding or border changing is heard too)", (t) => {
    const s = stage(t);
    const a = node();
    const b = node("inline-flex");
    const row = node("flex", [a, b]);
    const stop = watchStripBoxes(row, () => {});
    const [ro] = s.ros;
    assert.equal(ro.boxes.get(row), "content-box", "the strip as before");
    assert.equal(ro.boxes.get(a), "border-box");
    assert.equal(ro.boxes.get(b), "border-box");
    assert.equal(ro.boxes.size, 3);
    stop();
  });

  test("a boxless (display: contents) child's own children stand in its place, nested deep; its childList resyncs", (t) => {
    const s = stage(t);
    const deep = node();
    const inner = node("contents", [deep]);
    const leaf = node();
    const wrap = node("contents", [leaf, inner]);
    const row = node("flex", [node(), wrap]);
    const stop = watchStripBoxes(row, () => {});
    const [ro] = s.ros;
    const [mo] = s.mos;
    assert.ok(ro.boxes.has(leaf) && ro.boxes.has(deep), "the boxes inside it are watched");
    assert.ok(!ro.boxes.has(wrap) && !ro.boxes.has(inner), "a boxless child has no box to watch");
    const late = node();
    inner.children = [late];
    mo.fire([{ type: "childList", target: inner }]);
    assert.ok(ro.boxes.has(late), "a child that comes into a boxless one is watched");
    assert.ok(!ro.boxes.has(deep), "the one that left it is let go");
    // A child of a boxed tool coming or going: the tool's box stands for it already, so no style is read.
    const before = s.reads();
    mo.fire([{ type: "childList", target: leaf }]);
    assert.equal(s.reads(), before, "a nested change reads no style");
    stop();
  });

  test("words changing in place are heard (characterData), as nodes coming and going are, below the strip", (t) => {
    const s = stage(t);
    const row = node("flex", [node()]);
    let mutated = 0;
    let resized = 0;
    const stop = watchStripBoxes(
      row,
      () => resized++,
      () => mutated++,
    );
    const [mo] = s.mos;
    assert.equal(mo.target, row);
    assert.deepEqual(mo.options, { childList: true, subtree: true, characterData: true });
    mo.fire([{ type: "characterData", target: {} }]);
    assert.equal(mutated, 1, "a mutation reaches the caller's own callback");
    assert.equal(resized, 0, "and not its size callback");
    s.ros[0].resized(row.children[0]);
    assert.equal(resized, 1, "a child's box changing reaches its size callback");
    assert.equal(mutated, 1);
    stop();
  });

  test("one callback serves both when the caller marks a size and a mutation alike", (t) => {
    const s = stage(t);
    const row = node("flex", [node()]);
    let n = 0;
    const stop = watchStripBoxes(row, () => n++);
    s.ros[0].resized(row);
    s.mos[0].fire([{ type: "characterData", target: {} }]);
    assert.equal(n, 2);
    stop();
  });

  test("the cleanup lets go of every box and the mutations; nothing is heard after", (t) => {
    const s = stage(t);
    const a = node();
    const row = node("flex", [a]);
    let n = 0;
    const stop = watchStripBoxes(row, () => n++);
    stop();
    assert.ok(s.ros[0].disconnected && s.ros[0].boxes.size === 0);
    assert.ok(s.mos[0].disconnected);
    s.ros[0].resized(a);
    s.mos[0].fire([{ type: "characterData", target: {} }]);
    assert.equal(n, 0);
  });

  test("with no observers or computed style (an old engine, a server render) it neither throws nor calls", (t) => {
    stage(t, { style: false });
    delete globalThis.ResizeObserver;
    delete globalThis.MutationObserver;
    let n = 0;
    const stop = watchStripBoxes(node("flex", [node("contents", [node()])]), () => n++);
    stop();
    assert.equal(n, 0);
  });

  test("with observers but no computed style, every child is taken as boxed", (t) => {
    const s = stage(t, { style: false });
    const wrap = node("contents", [node()]);
    const row = node("flex", [wrap]);
    const stop = watchStripBoxes(row, () => {});
    assert.equal(s.ros[0].boxes.get(wrap), "border-box");
    stop();
  });
});

describe("the strips share it, each with its own marks and timing", () => {
  const chrome = source("deliverables/ChromeTools.tsx");
  const pdf = source("deliverables/pdf/PdfEditToolbar.tsx");
  const hive = source("hive/moreEnds.ts");
  const kit = source("kit/stripBoxes.ts");

  test("the shared watch: border boxes, display: contents walk, characterData", () => {
    assert.match(kit, /ro\.observe\(el, \{ box: "border-box" \}\)/);
    assert.match(kit, /getComputedStyle\(el\)\.display === "contents"/);
    assert.match(kit, /mo\?\.observe\(row, \{ childList: true, subtree: true, characterData: true \}\)/);
  });

  test("ChromeTools' watchScrollEnds: marks at once on a size and a mutation alike", () => {
    assert.match(chrome, /import \{ stripEnds, watchStripBoxes \} from "\.\.\/kit\/stripBoxes";/);
    assert.match(chrome, /const unwatch = watchStripBoxes\(row, update\);/);
    assert.doesNotMatch(chrome, /new (Resize|Mutation)Observer/, "no observer of its own beside the shared one");
    // m2, m3: the docstring agrees with its ends and says when boxless children are read again.
    const doc = flat(chrome.slice(chrome.lastIndexOf("/**", chrome.indexOf("export function watchScrollEnds(")), chrome.indexOf("export function watchScrollEnds(")));
    assert.match(doc, /have more past them \(`data-more`/);
    assert.match(doc, /in either direction of writing/);
    assert.ok(doc.includes("read again as children come and go (`childList`)"), "boxless children are read again as children come and go");
    assert.ok(doc.includes("not as a class or a container query turns `display: contents` on or off in place"), "and not on a style turning it in place");
  });

  test("the PDF editor's ScrollRow marks through watchScrollEnds (either direction), with no copy of its own", () => {
    assert.match(pdf, /import \{[^}]*\bwatchScrollEnds\b[^}]*\} from "\.\.\/ChromeTools";/);
    assert.doesNotMatch(pdf, /from "\.\.\/\.\.\/kit\/stripBoxes"/, "the shared watch reached through watchScrollEnds alone");
    const row = pdf.slice(pdf.indexOf("function ScrollRow("), pdf.indexOf("function BarTool("));
    assert.match(row, /onSettled\(\(\) => \(el \? watchScrollEnds\(el\) : undefined\)\);/, "its cleanup is watchScrollEnds', returned to onSettled");
    assert.doesNotMatch(row, /toggleAttribute|scrollLeft|addEventListener|watchStripBoxes|new (Resize|Mutation)Observer/, "no marks or listeners of its own");
    // Still the bar's two rows, each a ScrollRow.
    assert.match(pdf, /<ScrollRow class="pdfe-groups"/);
    assert.match(pdf, /<ScrollRow class="pdfe-sub"/);
  });

  test("the hive's moreEnds: a size marks at once, a mutation a frame later", () => {
    assert.match(hive, /import \{ stripEnds, watchStripBoxes \} from "\.\.\/kit\/stripBoxes";/);
    assert.match(hive, /const unwatch = watchStripBoxes\(el, mark, later\);/);
    assert.doesNotMatch(hive, /new (Resize|Mutation)Observer|from "solid-js"/);
  });
});

describe("the PDF bar's rows fade right to left as the surface's strips do", () => {
  const css = source("deliverables/pdf/pdf-editor.css");
  const surface = source("deliverables/deliverables.css");
  const rule = (sheet, selector) => {
    const at = sheet.indexOf(`${selector}{`);
    assert.ok(at >= 0, `${selector} is in the sheet`);
    return sheet.slice(at + selector.length + 1, sheet.indexOf("}", at));
  };
  const LTR = ".pdfe-groups,.pdfe-sub{-webkit-mask-image";
  const RTL = ":is(.pdfe-groups,.pdfe-sub):is([dir=rtl],[dir=rtl] *)";

  test("the surface's convention: one rule for a right-to-left strip or one inside a right-to-left frame", () => {
    assert.match(surface, /\.dlv \[data-strip\]:is\(\[dir=rtl\],\[dir=rtl\] \*\)\{-webkit-mask-image:linear-gradient\(to left,/);
  });

  test("the mirrored rule is the left-to-right mask turned (to left), same fades and their marks, prefixed too", () => {
    const ltr = css.slice(css.indexOf(LTR) + ".pdfe-groups,.pdfe-sub{".length, css.indexOf("}", css.indexOf(LTR)));
    const rtl = rule(css, RTL);
    assert.match(ltr, /linear-gradient\(to right,/);
    assert.equal(rtl, ltr.replaceAll("linear-gradient(to right,", "linear-gradient(to left,"), "the same gradient, mirrored");
    assert.match(rtl, /^-webkit-mask-image:linear-gradient\(to left,[^;]+;mask-image:linear-gradient\(to left,/);
    assert.match(rtl, /var\(--pdfe-fade-l,0px\)/);
    assert.match(rtl, /var\(--pdfe-fade-r,0px\)/);
    // The marks keep their meaning: far end (data-more) and near end (data-scrolled), whichever way the row runs.
    assert.match(css, /:is\(\.pdfe-groups,\.pdfe-sub\)\[data-more\]\{--pdfe-fade-r:40px\}/);
    assert.match(css, /:is\(\.pdfe-groups,\.pdfe-sub\)\[data-scrolled\]\{--pdfe-fade-l:24px\}/);
    // Its added `:is([dir=rtl],[dir=rtl] *)` already outweighs the left-to-right rule ((0,2,0) to (0,1,0)); the order
    // only keeps it ahead should that ever change.
    assert.ok(css.indexOf(RTL) > css.indexOf(LTR), "after the left-to-right rule as well as heavier than it");
  });
});

describe("stripEnds: which ends have more past them, in either direction of writing", () => {
  const RTL_SEL = ":is([dir=rtl],[dir=rtl] *)";
  const row = (scrollLeft, dir) => ({
    scrollLeft,
    clientWidth: 100,
    scrollWidth: 300,
    ...(dir ? { matches: (sel) => sel === RTL_SEL && dir === "rtl" } : {}),
  });
  const ends = (r) => {
    const { near, far } = stripEnds(r);
    return [near, far];
  };

  test("left to right: 0 up to its run", () => {
    assert.deepEqual(ends(row(0, "ltr")), [false, true], "at the start");
    assert.deepEqual(ends(row(100, "ltr")), [true, true], "in the middle");
    assert.deepEqual(ends(row(200, "ltr")), [true, false], "at the end");
  });

  test("right to left: 0 down to minus its run", () => {
    assert.deepEqual(ends(row(0, "rtl")), [false, true], "at the start (its right edge)");
    assert.deepEqual(ends(row(-100, "rtl")), [true, true], "in the middle");
    assert.deepEqual(ends(row(-200, "rtl")), [true, false], "at the end");
  });

  test("a bounce past either edge is held to the run: no end marked that is not there", () => {
    assert.deepEqual(ends(row(-24, "ltr")), [false, true], "left to right, before the start");
    assert.deepEqual(ends(row(224, "ltr")), [true, false], "left to right, past the end");
    assert.deepEqual(ends(row(24, "rtl")), [false, true], "right to left, before the start");
    assert.deepEqual(ends(row(-224, "rtl")), [true, false], "right to left, past the end");
  });

  test("a strip that fits has neither end; one that cannot say its direction reads it from the sign", () => {
    assert.deepEqual(ends({ scrollLeft: 0, clientWidth: 300, scrollWidth: 300 }), [false, false]);
    assert.deepEqual(ends(row(-100)), [true, true], "negative: right to left");
    assert.deepEqual(ends(row(-200)), [true, false]);
    assert.deepEqual(ends(row(200)), [true, false], "positive: left to right");
  });

  test("every strip that marks its ends reads them through it, never `scrollLeft` itself", () => {
    const kit = source("kit/stripBoxes.ts");
    assert.match(kit, /row\.matches\(":is\(\[dir=rtl\],\[dir=rtl\] \*\)"\)/, "the stylesheets' own right-to-left test");
    for (const path of ["deliverables/ChromeTools.tsx", "hive/moreEnds.ts"]) {
      const src = source(path);
      assert.match(src, /import \{[^}]*\bstripEnds\b[^}]*\} from "\.\.\/kit\/stripBoxes";/, path);
      assert.match(src, /stripEnds\((row|el)\)/, path);
      assert.doesNotMatch(src, /scrollLeft/, `${path}: no position read of its own`);
    }
  });
});
