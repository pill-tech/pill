// Settings' counts, searches and fields in proportion (waves/active #26945, itm_01MA59VER0SYFA4QN213KPSX9P), as the
// stylesheets and the parts say it: under a finger and on the phone each paints a 36px pill inside a 44px box (a
// clear 4px border above and below, the fill kept off it, as #19458's buttons), a count's −, number and + each a 44 square side by
// side; the number drawn at rest in the interface's 13px over a box that keeps iOS's 16px (app.css, untouched); the
// placeholders in 13px; the warm bases' search no wider than Settings' own; the disabled pager press outlined by an
// inset hairline, never a border's side arcs. The page's own readings are input-counter-sizing-live.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const read = (p) => readFileSync(join(src, p), "utf8");
const s2 = read("design/settings2.css");
const stepper = read("design/stepper.css");
const places2 = read("design/places2.css");
const unified = read("design/unified.css");
const app = read("design/app.css");

/** The body of the first rule whose selector is exactly `sel`, after `from`. */
const body = (css, sel, from = 0) => {
  const at = css.indexOf(`${sel} {`, from);
  assert.ok(at >= 0, `no rule ${sel}`);
  return css.slice(at + sel.length + 2, css.indexOf("}", at));
};
/** The text of the first `@media (pointer: coarse) {` block that holds `needle`. */
const coarseWith = (css, needle) => {
  let at = -1;
  for (let i = css.indexOf("@media (pointer: coarse) {"); i >= 0; i = css.indexOf("@media (pointer: coarse) {", i + 1)) {
    let depth = 0;
    let j = css.indexOf("{", i);
    for (; j < css.length; j++) {
      if (css[j] === "{") depth++;
      else if (css[j] === "}" && --depth === 0) break;
    }
    const block = css.slice(i, j + 1);
    if (block.includes(needle)) return block;
    at = j;
  }
  assert.fail(`no coarse block with ${needle} (${at})`);
};
// A clear 4px border above and below only (`border-block`, as stepper.css's `.nst`, `.u-btn`, `.u-search`, `.fld`): no side
// border and no negative inline margin, so the painted pill ends flush on the column's edge, never 4px past the row
// (sandbox-lifecycle-ui: nothing runs past the phone's width; itm_01MADZNWNMW0VQ8HEWBYQ4ZFF2).
const PILL = /box-sizing: border-box;\s*height: 44px;\s*border-block: 4px solid transparent;\s*border-radius: 18px\/22px;\s*background-clip: padding-box;\s*\}/;
/** The coarse and phone rules that would push a count past its row: none may set a negative inline margin. */
const NO_OVERHANG = (css, sel) => {
  const esc = sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  assert.doesNotMatch(css, new RegExp(`${esc}(?: > \\.u-ib(?::first-child|:last-child)?)? \\{[^}]*margin-inline(?:-start|-end)?: -4px`), `${sel}: no negative inline margin`);
  assert.doesNotMatch(css, new RegExp(`${esc} \\{[^}]*\\bborder: 4px solid transparent`), `${sel}: no side border`);
};

test("app.css's iOS zoom guard stays as it was: every field 16px under a finger", () => {
  assert.match(app, /@media \(pointer:coarse\)\{\n  :is\(input:not\(\[type=checkbox\],\[type=radio\],\[type=range\],\[type=color\],\[type=file\]\),textarea,select,\[contenteditable=true\]\)\{font-size:16px !important\}\n\}/);
});

test("LCount (.us-step): a mouse's count as wide as what it holds, 14px glyphs, no drawing over it", () => {
  assert.match(body(s2, ".us-step"), /position: relative;[\s\S]*height: var\(--u-tap\);/);
  assert.match(body(s2, ".us-step > .u-ib > .u-ic"), /width: 14px;\s*height: 14px;/);
  assert.match(body(s2, ".us-step > .us-step-n"), /width: calc\(5ch \+ 4px\);\s*min-width: 36px;[\s\S]*padding: 0 2px;[\s\S]*font: var\(--u-t-ui\);\s*font-variant-numeric: tabular-nums;/);
  assert.match(s2, /@supports \(field-sizing: content\) \{\s*\.us-step > \.us-step-n \{\s*width: auto;\s*min-width: 3ch;\s*max-width: 7ch;\s*field-sizing: content;/);
  assert.match(body(s2, ".us-step > .us-step-v"), /display: none;/);
  assert.doesNotMatch(s2, /\.us-step > \.us-step-n \{[^}]*width: 6ch/, "never the old fixed 6ch box");
  // Without field-sizing (iOS 17-26.1, Firefox before 152) five digits and "1,500" still fit, never 4.5ch (#26945 P2-2).
  assert.doesNotMatch(s2 + stepper, /width: ?4\.5ch/, "no fallback narrower than five digits");
});

test("LCount under a finger: 36 painted in 44, presses into the clear border, the number drawn at 13px at rest", () => {
  const c = coarseWith(s2, ".us-step > .us-step-v");
  assert.match(c, new RegExp(`\\.us-step \\{\\s*${PILL.source}`));
  // A held press's fill kept to its middle 36, inside the pill (#26945 M3); its box still the 44 that takes the tap.
  assert.match(c, /:root \.us-step > \.u-ib \{\s*box-sizing: border-box;\s*width: 44px;\s*height: 44px;\s*margin-block: -4px;\s*padding: 4px;\s*background-clip: content-box;/);
  // The kit's `.u-ib:active:not(:disabled)` / `:hover` (0,3,0) `background` shorthand resets the clip, and the bundle's
  // sheet order is not to be counted on: the clip is said again on those states at (0,5,0) (#26945 Review 2 P2-1).
  assert.match(c, /:root \.us-step > \.u-ib:is\(:hover, :active\):not\(:disabled\) \{\s*background-clip: content-box;\s*\}/);
  assert.match(s2, /html\[data-u-at="phone"\] \.us-step > \.u-ib \{\s*box-sizing: border-box;\s*width: 44px;\s*height: 44px;\s*margin-block: -4px;\s*padding: 4px;\s*background-clip: content-box;/);
  // The presses sit inside the pill's own width, never reaching 4px past it (itm_01MADZNWNMW0VQ8HEWBYQ4ZFF2).
  assert.doesNotMatch(s2, /\.us-step > \.u-ib:(?:first|last)-child \{/);
  NO_OVERHANG(c, ".us-step");
  NO_OVERHANG(s2, '.us-step');
  // A held press on the phone under a mouse keeps its clip too, as under a finger.
  assert.match(s2, /html\[data-u-at="phone"\] \.us-step > \.u-ib:is\(:hover, :active\):not\(:disabled\) \{\s*background-clip: content-box;\s*\}/);
  assert.match(c, /\.us-step > \.us-step-n \{\s*box-sizing: border-box;\s*width: calc\(5ch \+ 4px\);\s*min-width: 44px;\s*height: 44px;\s*margin-block: -4px;/);
  assert.match(c, /\.us-step > \.us-step-n:not\(:focus\) \{\s*-webkit-text-fill-color: transparent;/);
  const v = c.slice(c.indexOf(".us-step > .us-step-v {"));
  assert.match(v, /position: absolute;\s*inset: 0 44px;\s*display: grid;\s*place-items: center;/, "over the number's slot: between the two 44 presses (as `.nst-v`)");
  assert.match(v, /font: var\(--u-t-ui\);\s*font-variant-numeric: tabular-nums;[\s\S]*pointer-events: none;/);
  assert.match(c, /\.us-step > \.us-step-n:focus \+ \.us-step-v \{\s*display: none;/);
  assert.ok(!/font-size/.test(c), "the box's own size is app.css's 16px, never set here");
  // The phone takes the same pill under any pointer.
  assert.match(s2, new RegExp(`html\\[data-u-at="phone"\\] \\.us-step \\{\\s*${PILL.source}`));
});

test("LCount and At once draw what the box holds, aria-hidden, right after it", () => {
  const form = read("settings/Form.tsx");
  const lcount = form.slice(form.indexOf("export function LCount("), form.indexOf("export function", form.indexOf("export function LCount(") + 10));
  assert.match(lcount, /class="u-input us-step-n"[\s\S]*?\/>\s*\{\/\*[^*]*\*\/\}\s*<span class="us-step-v" aria-hidden="true">\s*\{String\(props\.value\)\}\s*<\/span>\s*<button type="button" class="u-ib" aria-label="One more"/);
  const kit = read("kit/AtOnceStepper.tsx");
  // At once draws the number as ui-sdk's box writes it ("1,500"), its placeholder (the floor, or "No limit") when empty.
  assert.match(kit, /const countFormat = new Intl\.NumberFormat\(\);\s*export const countText = \(n: number\): string => countFormat\.format\(n\);/);
  assert.match(kit, /const empty = \(\) => \(props\.floor \? String\(props\.floor\) : "No limit"\);\s*const atRest = \(\) => \{\s*const n = shown\(\);\s*return n === null \? empty\(\) : countText\(n\);/);
  assert.match(kit, /placeholder=\{empty\(\)\} \/>\s*\{\/\*[^*]*\*\/\}\s*<span class="nst-v" aria-hidden="true" data-empty=\{shown\(\) === null \? "" : undefined\}>\s*\{atRest\(\)\}\s*<\/span>\s*<NumberInputIncrement/);
  const places = read("settings/Places.tsx");
  assert.match(places, /import \{ countText \} from "\.\.\/kit\/AtOnceStepper";/);
  assert.match(places, /<span class="nst-v" aria-hidden="true">\s*\{shown\(\) === null \? "" : countText\(shown\(\)!\)\}\s*<\/span>\s*<NumberInputIncrement class="nst-b" onPointerDown=\{\(e: PointerEvent\) => press\.pressed\(e\)\} aria-label=\{`More threads at once on/);
});

test("At once in a ledger row (.nst): the count's own proportions, mouse and finger", () => {
  assert.match(body(s2, ".us-rows .us-row > .us-row-e > .nst .nst-b > .u-ic"), /width: 14px;\s*height: 14px;/);
  assert.match(s2, /@supports \(field-sizing: content\) \{\s*\.us-rows \.us-row > \.us-row-e > \.nst input \{\s*width: auto;\s*min-width: 3ch;\s*max-width: 7ch;\s*field-sizing: content;/);
  const c = coarseWith(s2, ".us-rows .us-row > .us-row-e > .nst .nst-v");
  assert.match(c, new RegExp(`\\.us-rows \\.us-row > \\.us-row-e > \\.nst \\{\\s*${PILL.source}`));
  assert.match(c, /\.nst \.nst-g \{\s*margin-block: -4px;/, "the group the whole 44 tall, its presses and number 44 squares");
  assert.match(s2, /html\[data-u-at="phone"\] \.us-rows \.us-row > \.us-row-e > \.nst \.nst-g \{\s*margin-block: -4px;/);
  assert.doesNotMatch(s2, /\.nst \.nst-g \{\s*margin: -4px;/, "never a negative inline margin on the group");
  NO_OVERHANG(s2, ".us-rows .us-row > .us-row-e > .nst");
  assert.match(c, /\.nst \.nst-b \{\s*box-sizing: border-box;\s*width: 44px;\s*height: 44px;\s*padding: 4px;\s*background-clip: content-box;/);
  // Its hover fill's `background` shorthand would reset the clip: said again on hover, a finger's and the phone's.
  assert.match(c, /\.nst \.nst-b:hover:not\(\[data-disabled\]\) \{\s*background-clip: content-box;/);
  assert.match(s2, /html\[data-u-at="phone"\] \.us-rows \.us-row > \.us-row-e > \.nst \.nst-b:hover:not\(\[data-disabled\]\) \{\s*background-clip: content-box;/);
  assert.match(c, /\.nst input \{\s*box-sizing: border-box;\s*width: calc\(5ch \+ 4px\);/);
  assert.match(c, /\.nst input:not\(:focus\) \{\s*-webkit-text-fill-color: transparent;/);
  assert.match(c, /\.nst \.nst-v \{\s*position: absolute;\s*inset: 0 44px;[\s\S]*font: var\(--u-t-ui\);\s*font-variant-numeric: tabular-nums;[\s\S]*pointer-events: none;/);
  assert.match(c, /\.nst-g:has\(input:focus\) > \.nst-v \{\s*display: none;/);
});

test("stepper.css (Roles, New project): 36 painted in 44 under a finger, 14px glyphs, the number or No limit drawn at rest", () => {
  // An ask's proposed role (`.aki-ctl`, asks/ProposalEditor.tsx) draws the same stepper, so its overlay too.
  // Places' ledger row sizes its own glyphs (settings2.css): no `.plc` rule lays out the kit's `.u-ic` (uux-wave5-c P1-4).
  assert.match(stepper, /:is\(\.rlp,\.np-sh,\.rl-sh,\.aki-ctl\) \.nst-b>:is\(\.ic,\.u-ic\)\{width:14px;height:14px\}/);
  assert.match(s2, /\.us-rows \.us-row > \.us-row-e > \.nst \.nst-b > \.u-ic \{\s*width: 14px;\s*height: 14px;/);
  assert.match(stepper, /:is\(\.rlp,\.plc,\.np-sh,\.rl-sh,\.aki-ctl\) \.nst-v\{display:none\}/);
  assert.doesNotMatch(stepper, /:is\(\.rlp,\.plc,\.np-sh\) /, "every rule names the ask's stepper too");
  const coarse = stepper.slice(stepper.indexOf("@media (pointer:coarse){\n  :is(.rlp,.plc,.np-sh,.rl-sh,.aki-ctl) .nst{"));
  assert.match(coarse, /\.nst\{box-sizing:border-box;height:44px;border-block:4px solid transparent;border-radius:18px\/22px;background-clip:padding-box\}/);
  assert.match(coarse, /\.nst-g\{margin-block:-4px\}/);
  assert.match(coarse, /\.nst input\{box-sizing:border-box;width:calc\(5ch \+ 4px\);height:44px;min-width:44px;padding:0\}/);
  assert.match(coarse, /\.nst input:not\(:focus\)\{-webkit-text-fill-color:transparent\}/);
  assert.match(coarse, /\.nst input:not\(:focus\)::placeholder\{color:transparent\}/);
  assert.match(coarse, /\.nst-v\{position:absolute;inset:0 44px;display:grid;place-items:center;color:var\(--text\);font:var\(--t-ui\);font-variant-numeric:tabular-nums;white-space:nowrap;pointer-events:none\}/);
  assert.match(coarse, /\.nst-v\[data-empty\]\{color:var\(--text-2\)\}/);
  // The phone's frame under a mouse: the app's frame (`.phn`, `.phw`) for the page, and `html[data-u-at]` for the Roles
  // sheet, a portal outside the frame (Review 1 Minor 5): no `.phn`/`.phw` rule names the sheet it never reaches.
  assert.match(stepper, /:is\(\.phn,\.phw\) :is\(\.rlp,\.plc,\.np-sh,\.aki-ctl\) \.nst,html\[data-u-at="phone"\] \.rl-sh \.nst\{box-sizing:border-box;height:44px;border-block:4px solid transparent;border-radius:18px\/22px;background-clip:padding-box\}/);
  assert.doesNotMatch(stepper, /:is\(\.phn,\.phw\) :is\([^)]*\.rl-sh[^)]*\)/, "no app-frame rule names the portalled sheet");
  // Its suffix and room by the words' direction, never a physical side (Minor 12).
  assert.match(stepper, /\.nst:has\(>\.q\)\{padding-inline-end:10px\}/);
  assert.match(stepper, /\.nst>\.q\{margin-inline-start:2px;/);
  assert.doesNotMatch(stepper, /padding-right|margin-left/);
});

test("the disabled pager press: an inset hairline round its painted pill, never a coloured border", () => {
  const ghost = body(s2, '.us-page .ppg .ppn:is([aria-disabled="true"], [data-disabled], :disabled)');
  assert.match(ghost, /border-color: transparent;/);
  assert.match(ghost, /box-shadow: inset 0 0 0 1px var\(--u-rule\);/);
  assert.doesNotMatch(ghost, /border-color: var\(--u-rule\)/, "a coloured border is what #19458's clear border-block cut to \"( < )\"");
  assert.doesNotMatch(s2, /\.us-page \.ppg \.ppn \{\s*border: 1px solid transparent;\s*\}/, "no 1px border left to colour");
  // In forced colours it is an older button like any other (forms.css `.btn`: opted out, its hairline GrayText). An outline
  // of its own (#26945 M1) stood round the whole 44 under a finger, a second line outside the pill's.
  assert.match(read("settings/Overlay.tsx"), /<PaginationPrevious class="btn ton ppn">/);
  assert.match(read("design/forms.css"), /\.btn\.btn:is\(:disabled, \[aria-disabled="true"\]\) \{\s*--_edge: GrayText;/);
  assert.doesNotMatch(s2, /outline: 1px solid GrayText/);
});

test("Warm bases' and the Active list's search: no wider than Settings' own, 36 in 44 under a finger, the row on the phone", () => {
  assert.match(places2, /\.sbxf>\.fld\.srch\{flex:0 1 260px;max-width:280px;height:var\(--u-tap\);min-height:var\(--u-tap\);box-sizing:border-box;gap:8px;padding-inline:12px;background:var\(--u-step\)\}/);
  assert.match(places2, /\.sbxf>\.fld\.srch>\.ic\{flex:none;width:16px;height:16px;color:var\(--u-text-2\)\}/);
  assert.match(places2, /@media \(pointer:coarse\)\{\n  \.sbxf>\.fld\.srch\.srch\{height:44px;min-height:44px;border-block:4px solid transparent;border-radius:18px\/22px;background-clip:padding-box\}\n  \.sbxf>\.fld\.srch\.srch input\{height:44px;margin-block:-4px\}\n\}/);
  assert.match(places2, /html\[data-u-at="phone"\] \.sbxf>\.fld\.srch\.srch\{height:44px;min-height:44px;border-block:4px solid transparent;border-radius:18px\/22px;background-clip:padding-box\}/);
  assert.match(places2, /html\[data-u-at="phone"\] \.sbxf>:is\(\.fld\.srch,\.sel\)\{flex:1 1 100%;max-width:none\}/);
  assert.doesNotMatch(places2, /max-width:360px/);
});

test("the kit's search and one-line fields: 36 in 44 under a finger, placeholders in 13px, a text area untouched", () => {
  // Settings' searches only: Files' filter, Move to's find and the Deliverables search sit beside their own 44px pills and keep theirs (P2-3).
  const S = String.raw`\.u-search:not\(\.fx-find, \.mvt-find, \.dlx-q\)`;
  const c = coarseWith(unified, ".u-search:not(.fx-find, .mvt-find, .dlx-q) > .u-search-in {\n    height: 44px;");
  assert.match(c, new RegExp(`${S} \\{\\s*box-sizing: border-box;\\s*height: 44px;\\s*border-block: 4px solid transparent;\\s*border-radius: 18px\\/22px;\\s*background-clip: padding-box;`));
  assert.match(c, new RegExp(`${S} > \\.u-search-in \\{\\s*height: 44px;\\s*margin-block: -4px;`));
  assert.match(unified, new RegExp(`html\\[data-u-at="phone"\\] ${S} \\{\\s*box-sizing: border-box;\\s*height: 44px;\\s*border-block: 4px solid transparent;`));
  assert.match(unified, new RegExp(`\\n${S} > \\.u-search-in::placeholder \\{\\s*font: var\\(--u-t-ui\\);\\s*\\}`));
  assert.doesNotMatch(unified, /\n\s*\.u-search \{\s*box-sizing: border-box;\s*height: 44px;/, "no unscoped 36-in-44 search");
  // A one-line kit field's placeholder at 13px only where its words are 16px (a finger, the phone): a mouse's fields keep
  // their own. A code field, New project's name (its title's size) and a field inside a pill of its own (Assistant's
  // Fresh after: it sizes to its placeholder) keep theirs.
  const ph = String.raw`input\.u-input:not\(\.mono, \.np-name, \.lnnum > \.u-input\)::placeholder \{\s*font: var\(--u-t-ui\);\s*\}`;
  assert.match(coarseWith(unified, "input.u-input:not(.mono, .np-name, .lnnum > .u-input)::placeholder"), new RegExp(ph));
  assert.match(unified, new RegExp(`html\\[data-u-at="phone"\\] ${ph}`));
  assert.doesNotMatch(unified, /\ninput\.u-input:not\([^)]*\)::placeholder/, "never at the top level, for every pointer");
  // New project's name keeps its one height with its icon tile (new-project.css): never the 36-in-44 (P1-1).
  assert.match(s2, /@media \(pointer:coarse\)\{\n  :is\(\.us-page,\.u-sheet,\.pjp,\.rlp\) input\.u-input:not\(\.us-step-n,\.np-name,\.lnnum>\.u-input\)\{box-sizing:border-box;height:44px;min-height:44px;border-block:4px solid transparent;border-radius:18px\/22px;background-clip:padding-box\}/);
  assert.match(s2, /html\[data-u-at="phone"\] :is\(\.us-page,\.u-sheet,\.pjp,\.rlp\) input\.u-input:not\(\.us-step-n,\.np-name,\.lnnum>\.u-input\)\{/);
  assert.match(s2, /:is\(\.us-page,\.plc,\.pjp,\.rlp\) \.fld > input:not\(textarea\)\{height:44px;margin-block:-4px\}/);
  // A code field's placeholder stays in the code face (M2).
  assert.match(s2, /:is\(\.us-page,\.plc,\.pjp,\.rlp\) \.fld:not\(\.cd\) input::placeholder\{font:var\(--u-t-ui,var\(--t-ui\)\)\}/);
  assert.ok(!/textarea\.u-input[^{]*\{[^}]*border-block/.test(unified + s2), "a text area keeps its own box");
  // The sticky search of a long choice's sheet: its step a 36px pill, a true 18 round; its band over the clear border.
  const sticky = coarseWith(s2, ".u-sheet-b > .u-search::after {\n    border-radius: 18px;");
  assert.match(sticky, /\.u-sheet-b > \.u-search::before \{\s*inset: -8px 0;/);
  assert.match(s2, /html\[data-u-at="phone"\] \.u-sheet-b > \.u-search::after \{\s*border-radius: 18px;/);
});

test("a sheet's foot: 36 in 44 under a finger beside its 36px fields, 40 in 44 on the phone (Hive's ruling, #26945 P2-3)", () => {
  const coarse = /@media \(pointer:coarse\)\{\n  :root :is\(\.u-sheet-f,\.pcf \.pcfb\)>:is\(\.u-btn,\.btn\)\{box-sizing:border-box;height:44px;min-height:44px;border-block:4px solid transparent;border-radius:18px\/22px;background-clip:padding-box\}\n\}/;
  const phone = /html\[data-u-at="phone"\] :is\(\.u-sheet-f,\.pcf \.pcfb\)>:is\(\.u-btn,\.btn\)\{box-sizing:border-box;height:44px;min-height:44px;border-block:2px solid transparent;border-radius:20px\/22px;background-clip:padding-box\}/;
  assert.match(s2, coarse);
  assert.match(s2, phone);
  assert.ok(s2.search(coarse) < s2.search(phone), "the phone's 40 comes after the finger's 36");
});
