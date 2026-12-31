// The pinned Edit | Pages switch, held in the stylesheets (no browser). What `docs-view-switch-pin-browser.test.mjs`
// measures as it is drawn rests on things written in three files; each is held here, so a change to one says which
// other to change with it.
//
//   - office/css/document.css pins the switch once: under a mouse, on a surface wide enough for the desktop strip, in
//     the document's head band, in either direction of writing, by the numbers the browser test measures (the room after it, the
//     fade before it).
//   - The band's ground is the colour the pin paints behind the switch, and the strip's own padding is the room after
//     it (office/docs-parity.css).
//   - The strip's far-end fade is the variable the pin sets to nothing, and as long as the fade that stands in for it
//     (deliverables.css).
//   - It is pinned inside the block the tools stand in, never as the scroller's own child (WebKit misplaces such a pin
//     right to left), and that block lays them out as the strip does.
//   - The switch is the last of the strip's tools: office/DocumentEditor.tsx draws the host's eye before it, and document.css
//     leads the two to the strip's end together.
//   - The room the keys are kept clear of is the most the switch can take: its words (DocumentEditor.tsx), a full em a
//     letter in the interface's size (design/unified.css), in the tools' padding.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { AFTER_EYE, EDGE, FADE, ROOM } from "./docs-view-switch-pin-probe.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { saidAtOnce } from "./said-late.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src/deliverables");
const css = (name) => readFileSync(resolve(SRC, name), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
const DOCUMENT = css("office/css/document.css");
const DOCS = css("office/docs-parity.css");
const SURFACE = css("deliverables.css");
const UNIFIED = css("../design/unified.css");
const EDITOR = saidAtOnce(asEnglish(readFileSync(resolve(SRC, "office/DocumentEditor.tsx"), "utf8"), { tr: "" }));

/** The rules of a compact sheet (one to a line, no nesting inside one): each selector with its declarations. */
const rules = (sheet) => [...sheet.matchAll(/([^{}\n]+)\{([^{}]*)\}/g)].map((m) => ({ sel: m[1].trim(), body: m[2] }));
/** A declaration's whole pixels in a rule's body. */
const n = (body, prop) => Number(new RegExp(`(?:^|;)${prop}:(\\d+)px`).exec(body)?.[1]);

const WRAP = /@media not \(pointer:coarse\)\{@container \(min-width:(\d+)px\)\{\n([\s\S]*?)\n\}\}/;
const HEAD = ".dlv-office-docwrap[data-docs] .dlv-docs-head [data-strip]";
/** Right to left: the layer's own compound (css-dir-lowering.test.mjs). It weighs one attribute. */
const RTL = ":is([dir=rtl],[dir=rtl] *)";
/** The switch in the block the tools stand in. */
const SWITCH = ">.dlv-strip-run>.dlv-office-viewswitch";
/** A selector's weight by its classes, attributes and pseudo-classes (none here has an id or an element name that counts). */
const weight = (sel) => (sel.includes(RTL) ? 1 : 0) + (sel.replace(RTL, "").replace(/::[\w-]+/g, "").match(/\.[\w-]+|\[[^\]]+\]|:(?!is\b|where\b|not\b)[\w-]+/g) ?? []).length;

test("the switch is pinned once: under a mouse, on a surface as wide as the desktop strip, in the document's head band, in either direction", () => {
  const sticky = rules(DOCUMENT).filter((r) => /viewswitch/.test(r.sel) && /position:sticky/.test(r.body));
  assert.equal(sticky.length, 1, "one rule pins the switch");
  const wrap = WRAP.exec(DOCUMENT);
  assert.ok(wrap, "the pin is written for a mouse (no finger: the layer's own word for it) and by the surface's own width");
  const inside = rules(wrap[2]);
  assert.deepEqual(inside.map((r) => r.sel), [HEAD, `${HEAD}${SWITCH}`, `${HEAD}[data-more]${SWITCH}`, `${HEAD}${SWITCH}::after`, `${HEAD}${RTL}${SWITCH}::after`], "the strip, the switch, its ground's reach while there is more, the ground behind it, and that ground right to left: the pin itself is the same in both directions");
  assert.equal(inside[1].body, `--_pin:${EDGE}px;position:sticky;inset-inline-end:0;z-index:1`, "pinned at the end of the strip's content box (its padding from its edge), over the tools; its ground a pixel before it");
  assert.equal(inside[2].body, `--_pin:${FADE}px`, "while there is more, the ground reaches the fade's length before the switch");
  // The narrow surface is Docs' own phone layout, with another padding: the pin starts where that layout ends.
  const narrow = /@container \(max-width: (\d+)px\)\{\n\s*\.dlv-office-docwrap\[data-docs\] \.dlv-docs-head \.dlv-office-tools\{[^}]*padding:/.exec(DOCS);
  assert.ok(narrow, "docs-parity.css gives a narrow surface's strip its own padding");
  assert.equal(Number(wrap[1]), Number(narrow[1]) + 1, "the pin starts where the narrow layout ends");
});

test("behind the switch is the band's own ground, and after it the strip's own padding", () => {
  const [, , , ground, mirrored] = rules(WRAP.exec(DOCUMENT)[2]);
  const band = /\.dlv-office-docwrap\[data-docs\] \.dlv-docs-head\{[^}]*background:var\((--[\w-]+)\)/.exec(DOCS);
  assert.ok(band, "the head band names its ground");
  // Always there, whatever the strip's marks say (a tool must never show through the switch), and always a fade, never
  // one flat fill (the switch's words would be drawn another way).
  assert.equal(ground.body, `content:"";position:absolute;z-index:-2;inset-block:0;inset-inline:calc(0px - var(--_pin)) -${ROOM}px;background:linear-gradient(to right,transparent,var(${band[1]}) var(--_pin));pointer-events:none`, "the band's ground under the switch and on to the strip's edge, fading in over its reach before the switch, under its words and never in a press's way");
  assert.equal(mirrored.body, `background-image:linear-gradient(to left,transparent,var(${band[1]}) var(--_pin))`, "right to left the same fade, the other way: only its direction is written again");
  assert.ok(weight(mirrored.sel) > weight(ground.sel), "it outweighs the left-to-right one");
  const pad = /\.dlv-office-docwrap\[data-docs\] \.dlv-docs-head \.dlv-office-tools\{[^}]*padding:(\d+)px (\d+)px[;}]/.exec(DOCS);
  assert.ok(pad, "the strip's padding in the head band");
  assert.equal(Number(pad[2]), ROOM, "the room after the pinned switch is the strip's own padding: where the switch rests when everything fits");
});

test("in Windows' High Contrast the ground stays: a gradient is dropped there unless its box opts out, and it is the page's own colour, as the band is", () => {
  const forced = [...DOCUMENT.matchAll(/@media \(forced-colors:active\)\{([^{}\n]*viewswitch[^{}\n]*)\{([^{}]*)\}\}/g)];
  assert.deepEqual(forced.map((m) => [m[1], m[2]]), [[".dlv-office-docwrap[data-docs] .dlv-docs-head .dlv-office-viewswitch::after", "forced-color-adjust:none;--u-panel:Canvas"]], "one rule, for both directions: the ground keeps its fade, in Canvas");
  assert.match(rules(WRAP.exec(DOCUMENT)[2])[3].body, /var\(--u-panel\)/, "by the name the ground is drawn with");
});

test("the strip's far-end fade gives way to the switch's, as long, and a tool the keys take stops clear of both", () => {
  const [strip] = rules(WRAP.exec(DOCUMENT)[2]);
  const pad = /^--_fade-r:0px;scroll-padding-inline-end:(\d+)px$/.exec(strip.body);
  assert.ok(pad, "the strip's own far-end fade is set to nothing, and the keys are kept clear of the pinned end");
  // deliverables.css: the fade the pin stands in for, by the variable the pin sets.
  assert.match(SURFACE, /\.dlv \[data-strip\]\{--_fade-l:0px;--_fade-r:0px;[^}]*mask-image:linear-gradient\(to right,transparent,#000 var\(--_fade-l\),#000 calc\(100% - var\(--_fade-r\)\),transparent\)/, "the strip fades its far end by --_fade-r");
  const more = rules(SURFACE).find((r) => r.sel === ".dlv [data-strip][data-more]");
  assert.equal(more?.body, `--_fade-r:${FADE}px`, "while there is more, the strip's fade is as long as the switch's");
  assert.ok(weight(strip.sel) > weight(more.sel), `the pin's rule outweighs it (${weight(strip.sel)} over ${weight(more.sel)})`);
  // The most the switch can take, from its rules and its words: each of its two words a full em a letter (no letter of
  // the interface's face is wider) in the tools' padding, never under a word's least width; the gap between the two;
  // the track's padding. The flow word is Edit or Text, whichever is in force.
  const track = rules(DOCUMENT).find((r) => r.sel === ".dlv-office-viewswitch");
  const word = rules(DOCUMENT).find((r) => r.sel === ".dlv-office-tools .dlv-office-viewswitch .dlv-tool" && /min-width/.test(r.body));
  const tool = rules(DOCUMENT).find((r) => r.sel === ".dlv-office-tools .dlv-tool:not(.is-icon)");
  const padX = Number(/(?:^|;)padding:0 (\d+)px(?:;|$)/.exec(tool?.body ?? "")?.[1]);
  assert.ok(padX > 0, `a word tool's padding is read from its rule (${tool?.body})`);
  const em = Math.max(...["--u-t-ui", "--u-t-name"].map((t) => Number(new RegExp(`${t}:\\s*\\d+ (\\d+)px/`).exec(UNIFIED)?.[1])));
  assert.ok(em >= 12 && em <= 16, `the interface's size is read from its tokens (${em})`);
  const words = /export const VIEW_WORDS = \{([\s\S]*?)\n\}/.exec(EDITOR)?.[1] ?? "";
  const said = (key) => new RegExp(`\\b${key}: "([^"]+)"`).exec(words)?.[1] ?? "";
  assert.ok(said("edit") && said("text") && said("pages"), "the switch's words are read from the editor");
  const seg = (w) => Math.max(n(word.body, "min-width"), 2 * padX + w.length * em);
  const most = Math.max(seg(said("edit")), seg(said("text"))) + seg(said("pages")) + n(track.body, "gap") + 2 * n(track.body, "padding");
  assert.ok(most > 100, `the most the switch can take is worked out from its rules and words (${most})`);
  assert.ok(Number(pad[1]) >= most + ROOM + FADE, `a tool the keys take stops before the fade: ${pad[1]}px is at least the most the switch can take (${most}), the room after it (${ROOM}) and the fade (${FADE})`);
});

test("the switch is pinned inside the tools' own block, never as the scroller's child, and the block lays them out as the strip does", () => {
  // The strip's one child is the block; every tool is in it.
  const strip = EDITOR.slice(EDITOR.indexOf('<div class="dlv-office-tools" role="toolbar" aria-label="Document tools"'), EDITOR.indexOf("{viewSwitch()}"));
  assert.match(strip, /\n    >\s*(?:\{\/\*(?:(?!\*\/)[\s\S])*\*\/\}\s*)?<div class="dlv-strip-run">/, "the block is the first thing in the strip");
  const all = rules(DOCUMENT);
  const block = all.find((r) => r.sel === ".dlv-strip-run");
  assert.equal(block?.body, "display:flex;align-items:center;gap:inherit;min-width:100%", "one line, centred, the strip's own gap, never narrower than the strip (so what leads to the end has the room to)");
  assert.equal(all.find((r) => r.sel === ".dlv-strip-run>*")?.body, "flex:none", "no tool shrinks in it, as none does in the strip");
  assert.match(DOCUMENT, /\n\.dlv-office-tools\{[^}]*display:flex;[^}]*align-items:center;/, "as the strip lays out its own");
});

test("the switch ends the strip: the host's eye is drawn before it, and the two are led to the strip's end together", () => {
  // The editor draws the trail (the eye and its rule), then the switch, then closes the strip.
  assert.match(EDITOR, /<Show when=\{!reviewInBar\(\)\}>\{props\.strip\?\.trail\(\)\}<\/Show>\s*\{viewSwitch\(\)\}\s*<\/div>\s*<\/div>\s*<\/StripHome>/, "the trail, then the switch, then the end of the tools' block and the strip's");
  // Where a Word file's review stands at the menu bar's end, the eye stands there with it: in one of the two, never both.
  assert.equal((EDITOR.match(/props\.strip\?\.trail\(\)/g) ?? []).length, 2);
  assert.match(EDITOR, /const reviewBar = \(\) => \([\s\S]{0,700}?\{props\.strip\?\.trail\(\)\}\s*\{reviewTools\(true\)\}/);
  assert.match(EDITOR, /<Show when=\{reviewInBar\(\)\}>\{reviewBar\(\)\}<\/Show>/);
  assert.equal((EDITOR.match(/\{viewSwitch\(\)\}/g) ?? []).length, 1, "the switch is drawn once");
  const all = rules(DOCUMENT);
  assert.equal(all.find((r) => r.sel === ".dlv-office-viewswitch+.dlv-tool-sep"), undefined, "no rule left for a rule after the switch");
  const lead = all.find((r) => r.sel === ".dlv-office-docwrap[data-docs] .dlv-strip-run>:not(.dlv-view-only)+.dlv-tool-sep:has(+.dlv-cap-pill)");
  assert.equal(lead?.body, "box-sizing:content-box;margin-inline-start:auto;padding-inline-start:6px;background-clip:content-box", "the eye's rule leads the two to the strip's far end, its room before it kept as padding");
  // That padding is the rule's own room on its other side, so the rule stands midway where the strip is full.
  assert.match(SURFACE, /\.dlv-tool-sep\{[^}]*width:1px;[^}]*margin:0 6px;/, "a rule's room either side is 6px");
  // By `~`: the eye's list, while open, is a child of the strip between the eye and the switch (ui-sdk draws a list in
  // place), and a rule for the very next sibling would let go of the switch for as long as the list is shown.
  assert.equal(all.find((r) => /\.dlv-cap-pill\+\.dlv-office-viewswitch/.test(r.sel)), undefined, "no rule takes the switch for the eye's very next sibling");
  const after = all.find((r) => r.sel === ".dlv-office-docwrap[data-docs] .dlv-cap-pill~.dlv-office-viewswitch");
  const gap = /\.dlv-office-tools\{[^}]*gap:\d+px (\d+)px[;}]/.exec(DOCUMENT);
  assert.ok(after && gap, "the switch's room after the eye, and the strip's gap");
  assert.equal(n(after.body, "margin-inline-start") + Number(gap[1]), AFTER_EYE, `the switch follows the eye by its own room and the strip's gap (${AFTER_EYE}px)`);
  // It outweighs the rule that sends a switch with no eye before it to the strip's end by itself.
  const alone = rules(DOCS).find((r) => r.sel === ".dlv-office-docwrap[data-docs] .dlv-office-viewswitch");
  assert.match(alone?.body ?? "", /^margin-inline-start:auto$/, "with no eye the switch goes to the strip's end by itself");
  assert.ok(weight(after.sel) > weight(alone.sel), `the room after the eye outweighs it (${weight(after.sel)} over ${weight(alone.sel)})`);
});
