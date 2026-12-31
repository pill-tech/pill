// A web page's zoom in its Preview (#59658): the steps and keys (`adapters/htmlZoom.ts`), how the view draws it
// (`viz/zoomFit.ts`), and what must never change for it (the view's one frame, its sandbox, its page). What it looks like
// and how it feels is checked in a real browser, on the real app: deliverables-expand-keeps-browser.test.mjs.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { loadMany } from "./ts.mjs";

const read = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
const [Z, F] = await loadMany(["deliverables/adapters/htmlZoom", "viz/zoomFit"]);
const near = (a, b, msg) => assert.ok(Math.abs(a - b) < 1e-6, `${msg ?? ""} ${a} ≈ ${b}`);

describe("the zoom's steps and bounds", () => {
  test("50% to 400%, and no number is 100%", () => {
    assert.equal(Z.htmlZoomOf(0.1), 0.5);
    assert.equal(Z.htmlZoomOf(9), 4);
    assert.equal(Z.htmlZoomOf(NaN), 1);
    assert.equal(Z.htmlZoomOf(Infinity), 1);
    assert.equal(Z.htmlZoomOf(1.01), 1, "a hair off 100% is 100%");
    assert.equal(Z.htmlZoomOf(1.75), 1.75);
  });
  test("steps of 1.25 reach both ends, and every way back stops on 100%", () => {
    const walk = (z, way) => {
      const out = [z];
      for (let i = 0; i < 20 && out.at(-1) !== Z.htmlZoomStep(out.at(-1), way); i++) out.push(Z.htmlZoomStep(out.at(-1), way));
      return out;
    };
    near(Z.htmlZoomStep(1, 1), 1.25);
    near(Z.htmlZoomStep(1, -1), 0.8);
    assert.equal(walk(1, 1).at(-1), 4);
    assert.equal(walk(1, -1).at(-1), 0.5);
    assert.ok(walk(4, -1).includes(1), "from 400% down");
    assert.ok(walk(0.5, 1).includes(1), "from 50% up");
    assert.ok(walk(1.13, -1).includes(1), "from wherever a pinch left it");
  });
  test("the keys: + and = in, - out, 0 back; any other is not its own", () => {
    near(Z.htmlZoomKey("+", 1), 1.25);
    near(Z.htmlZoomKey("=", 1), 1.25);
    near(Z.htmlZoomKey("-", 1), 0.8);
    assert.equal(Z.htmlZoomKey("0", 3), 1);
    assert.equal(Z.htmlZoomKey("a", 1), null);
    assert.equal(Z.htmlZoomKey("Escape", 2), null);
  });
});

describe("the line under a page", () => {
  const src = read("deliverables/adapters/CodeAndDocsAdapter.tsx");
  const css = read("deliverables/adapters/adapters.css").replace(/\/\*[\s\S]*?\*\//g, "");
  test("the line holds the zoom and nothing else, and is drawn only where a rule for the zoom draws it", () => {
    const foot = /function PageFoot\([\s\S]*?\n\}\n/.exec(src)[0];
    assert.match(foot, /<div class="dla-page-foot">\s*<ZoomTool zoom=\{props\.zoom\} class="dla-zoom-foot" \/>\s*<\/div>/);
    assert.match(src, /<PageFoot zoom=\{props\.zoom\} \/>/);
  });
  test("where it is the surface's last line it keeps clear of the home bar; in an ask or a notice, mid-page, it never does", () => {
    const room = /([^{}]*)\{min-height:calc\(44px \+ 1px \+ var\(--u-safe-b,0px\)\);padding-bottom:var\(--u-safe-b,0px\)\}/.exec(css)[1];
    for (const p of ["fullpage", "compare", "panel"]) assert.ok(room.includes(`[data-placement=${p}]`), p);
    assert.ok(room.includes("[data-placement=panel]:not([data-context=ask],[data-context=notice])"), room);
  });
  test("nothing of the app's is placed over the page: the line is the frame's sibling, in the flow, and never shrinks", () => {
    const live = /function LivePage\([\s\S]*?\n\}\n/.exec(src)[0];
    assert.ok(live.indexOf("<PageFoot") > live.indexOf("<InteractiveHtmlView"), "after the page");
    assert.doesNotMatch(live, /<ZoomTool/, "its zoom is in the line, nowhere else");
    assert.match(css, /\.dla-html-live\{position:relative;display:flex;flex-direction:column;/);
    assert.match(css, /\.dla-page-foot\{display:none;flex:none;/);
    for (const [, sel, body] of css.matchAll(/([^{}]*(?:dla-page-foot|dla-zoom-foot)[^{}]*)\{([^{}]*)\}/g)) {
      assert.doesNotMatch(body, /position:(?:absolute|fixed|sticky)|margin(?:-block|-top|-block-start)?:-|transform:|z-index|box-shadow|border:1px/, sel.trim());
    }
    // Wherever the zoom is in the line, the line is drawn: one rule for both.
    const shown = css.match(/[^{}]*dla-zoom-foot[^{}]*\{display:flex\}/g);
    assert.equal(shown.length, 7);
    for (const r of shown) assert.match(r, /:is\(\.dla-page-foot,\.dla-zoomer\.dla-zoom-foot\)\{display:flex\}/);
  });
});

describe("how a zoomed page is drawn", () => {
  const room = 800;
  test("at 100%, or in a room not measured yet, as it is fitted", () => {
    assert.equal(F.zoomFit({ width: 0, scale: 1 }, room, 1, false), null);
    assert.equal(F.zoomFit({ width: 0, scale: 1 }, 0, 2, false), null);
    assert.equal(F.zoomFit({ width: 0, scale: 1 }, room, NaN, false), null);
  });
  test("larger: laid out at the width it had, drawn that much wider, whatever it was fitted at", () => {
    assert.deepEqual(F.zoomFit({ width: 0, scale: 1 }, room, 2, false), { width: 800, scale: 2, drawn: 1600, hold: "200%" });
    // A desktop's page made smaller to its room: 200% is twice as large as it was drawn.
    const d = F.zoomFit({ width: 1024, scale: room / 1024 }, room, 2, false);
    assert.equal(d.width, 1024);
    near(d.drawn, 1600);
  });
  test("held as a share of its room, so a room that changes never clamps its pan before it is measured", () => {
    assert.equal(F.zoomFit({ width: 1024, scale: room / 1024 }, room, 1.953125, false).hold, "195.3125%");
    assert.match(read("viz/HtmlView.tsx"), /zoomIn\(inFull\) \? \{ width: zoomIn\(inFull\)!\.hold \}/);
  });
  test("smaller: laid out wider, and still as wide as its room", () => {
    const f = F.zoomFit({ width: 0, scale: 1 }, room, 0.5, false);
    assert.deepEqual(f, { width: 1600, scale: 0.5, drawn: 800, hold: "100%" });
    near(F.zoomFit({ width: 1024, scale: room / 1024 }, room, 0.8, false).drawn, room);
  });
  test("a phone on its stage keeps a phone's width, larger and smaller", () => {
    assert.deepEqual(F.zoomFit({ width: 390, scale: 1 }, room, 0.5, true), { width: 390, scale: 0.5, drawn: 195, hold: "195px" });
    assert.deepEqual(F.zoomFit({ width: 390, scale: 1 }, room, 3, true), { width: 390, scale: 3, drawn: 1170, hold: "1170px" });
  });
});

describe("where a zoomed page stands as its room changes", () => {
  test("the middle of the view is a share of the page, put back in any room, for good", () => {
    const share = F.middleOf(330, 550, 1074);
    near(share, 605 / 1074);
    let at = share;
    // Expand, Back, a sidebar: as many rooms as it likes, the same share.
    for (const room of [1440, 550, 358, 834, 550]) {
      const all = room * 1.953125;
      at = F.middleOf(F.panTo(at, room, all), room, all);
      near(at, share, `${room}px`);
    }
  });
  test("never past either end, and nothing to pan is no pan", () => {
    assert.equal(F.panTo(0, 500, 1000), 0);
    assert.equal(F.panTo(1, 500, 1000), 500);
    assert.equal(F.panTo(0.7, 500, 500), 0);
    assert.equal(F.panTo(0.7, 500, 195), 0);
    assert.equal(F.middleOf(0, 500, 0), 0.5);
    assert.equal(F.middleOf(-40, 20, 1000), 0, "a scroll sprung past its end");
  });
  test("its own pan is never read back as the person's, nor one made while the room changes", () => {
    const view = read("viz/HtmlView.tsx");
    assert.match(view, /if \(stageEl && stageEl\.scrollLeft !== placedAt\) keepMiddle\(\);/);
    assert.match(view, /if \(!el\?\.clientWidth \|\| el\.clientWidth !== steadyW \|\| untrack\(full\)\) return;/);
  });
});

describe("one pinch is one zoom", () => {
  test("WebKit's Ctrl+wheel for a pinch its gesture already zooms is cancelled and zooms nothing", () => {
    const src = read("deliverables/adapters/CodeAndDocsAdapter.tsx");
    assert.match(src, /e\.preventDefault\(\);\s*if \(zoom\.gesturing\(\)\) return;\s*zoom\.to\(untrack\(zoom\.z\) \* pinchWheelFactor/);
    assert.match(src, /gesturing: \(\) => !!pinch\?\.gesturing\(\)/);
  });
});

describe("what a zoom never touches", () => {
  const view = read("viz/HtmlView.tsx");
  const src = read("deliverables/adapters/CodeAndDocsAdapter.tsx");
  const css = read("deliverables/adapters/adapters.css").replace(/\/\*[\s\S]*?\*\//g, "");
  test("the frame: its sandbox, its address and its page are the view's own, made again for no zoom", () => {
    const frame = view.match(/<iframe[\s\S]*?\/>/g);
    assert.equal(frame.length, 1);
    assert.match(frame[0], /sandbox="allow-scripts"\s*referrerpolicy="no-referrer"\s*src=\{frameSrc\(m\.channel\)\}/);
    const made = view.slice(view.indexOf("const docBasis = createMemo"), view.indexOf("let built = false"));
    assert.ok(made.length > 100);
    assert.doesNotMatch(made, /zoom/i, "what a page is made from says nothing of the zoom");
    // Only its box and its scale: the page is told nothing, over no channel.
    assert.equal((view.match(/props\.zoom/g) ?? []).length, 1);
    assert.doesNotMatch(read("viz/view.ts") + read("shell/sandboxFrame.ts"), /zoomFit|props\.zoom/);
    const live = /function LivePage\([\s\S]*?\n\}\n/.exec(src)[0];
    assert.doesNotMatch(live, /<iframe|srcdoc|contentWindow|contentDocument|postMessage/);
  });
  test("full screen is always as it fits, and the width of a page zoomed out says nothing of its room (zoomed in, it does)", () => {
    assert.match(view, /const zoomIn = \(inFull: boolean\) => \(inFull \? null : zoomed\(\)\);/);
    assert.match(view, /if \(m\.t === "width" && props\.tools && \(zoomed\(\)\?\.scale \?\? 1\) >= 1 && !scaled\(\)/);
  });
  test("the keys are seen on its capsule by a tone: the app draws no outline", () => {
    assert.match(css, /\.dlv \.dla-zoomer>:is\(\.dlv-tool\.is-icon,\.dla-zoomer-n\):focus-visible:not\(:disabled\)\{background-color:var\(--dlv-over\)/);
    assert.match(css, /\.dlv \.dla-zoomer\.has-keys::before\{background:var\(--dlv-over\)\}/, "on the page, the whole of it");
    assert.match(src, /onFocus=\{\(e\) => props\.zoom\.setKeys\(e\.currentTarget\.matches\(":focus-visible"\)\)\}\s*onBlur=\{\(\) => props\.zoom\.setKeys\(false\)\}/);
    assert.doesNotMatch(css, /\.dla-zoomer[^{}]*focus[^{}]*\{[^}]*outline/);
  });
  test("one scroll each way: the stage pans sideways, the frame scrolls down", () => {
    assert.match(css, /\.vpw\[data-zoomed\]\{overflow-x:auto;scrollbar-width:thin;direction:ltr\}/);
    assert.match(css, /\.dla-html-live>\.viz\.vhv:not\(\.vfull\)>\.vpw\{[^}]*overflow:hidden/, "overflow-y stays the stage's own: hidden");
    assert.match(view, /height: `\$\{100 \/ z\.scale\}%`, transform: `scale\(\$\{z\.scale\}\)`/);
  });
});
