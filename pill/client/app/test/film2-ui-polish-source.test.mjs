// The browser-free half of film2-ui-polish.test.mjs: what the Film 2 fixes left in the app's sources (stylesheets, the
// toast, the ask stepper, the sprite), read as text. Nothing here needs Chrome or a hub, so tools/list-unit-tests.mjs
// lists this file for CI's "Web app unit tests (no browser)" step. The five things and why each was fixed are told at
// the top of film2-ui-polish.test.mjs, which holds the same on the drawn page; the numbers here are its numbers.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { splitList } from "./css-selectors.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
const noComments = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
/** The declarations of the rule whose selector list is exactly `sel` (comments out). */
const ruleOf = (css, sel) => {
  for (const m of noComments(css).matchAll(/([^{}]+)\{([^{}]*)\}/g)) if (splitList(m[1]).includes(sel)) return m[2];
  return null;
};

test("1: the origin chip sits on the baseline; its name takes part in baseline alignment", () => {
  const css = source("design/asks-focus.css");
  const chip = ruleOf(css, ".bd .akp");
  assert.ok(chip, ".bd .akp is drawn");
  assert.match(chip, /vertical-align:baseline/);
  assert.doesNotMatch(chip, /vertical-align:middle/);
  assert.match(ruleOf(css, ".bd .akp>.akp-n") ?? "", /align-self:baseline/);
});

test("2: a note marker outranks `.scr button`, white on #121311; a noted cell keeps the marker's corner", () => {
  const css = source("deliverables/deliverables.css");
  const marker = ruleOf(css, ".dlv-marker.dlv-marker");
  assert.ok(marker, "the marker's rule names its class twice (0,2,0 > `.scr button` 0,1,1)");
  assert.match(marker, /background:#121311/);
  assert.match(marker, /color:#FFFFFF/);
  assert.match(source("design/board9c.css"), /\.scr button\{font-family:inherit;color:inherit;cursor:pointer\}/, "the rule this outranks");
  assert.match(marker, /top:2px;inset-inline-end:2px;/, "the end corner, either way the text runs (as the cell's padding)");
  assert.doesNotMatch(marker, /(^|;)right:/);
  assert.match(ruleOf(css, ".dlv-grid td.has-note") ?? "", /padding-inline-end:30px/, "room for a three-digit number");
  // A finger's 28px marker: the corner kept for it grows with it.
  assert.match(noComments(css), /@media \(pointer:coarse\)\{[\s\S]*?\.dlv-marker\.dlv-marker\{min-width:28px;[\s\S]*?\.dlv-grid td\.has-note\{padding-inline-end:39px\}/);
  // The draft's hollow marker keeps its own ink over the doubled class (later, the same 0,2,0), and a selected draft
  // takes the selected ring: is-draft and is-selected weigh the same, is-selected comes after (Review 1 P2-1).
  const draft = ruleOf(css, ".dlv-marker.is-draft"), selected = ruleOf(css, ".dlv-marker.is-selected");
  assert.match(draft ?? "", /background:#FFFFFF;color:#121311/);
  assert.equal(ruleOf(css, ".dlv-marker.dlv-marker.is-draft"), null, "never the draft's class doubled: it would outrank the selected ring");
  const at = (sel) => noComments(css).indexOf(`${sel}{`);
  assert.ok(at(".dlv-marker.dlv-marker") < at(".dlv-marker.is-draft") && at(".dlv-marker.is-draft") < at(".dlv-marker.is-selected"), "base, then draft, then selected");
  assert.match(selected ?? "", /outline:2px solid #3A6DB8;outline-offset:-2px;box-shadow:inset 0 0 0 3px #FFFFFF/, "the ring inside the badge, never out over the cell's gridlines");
  // Focused, no-focus-outline.css puts the ring back (no-focus-outline-static) and writes no offset; a screen's
  // `.scr :focus-visible{outline-offset:2px}` (board9c.css, @scope) weighs as much as the rings' own rules and wins by
  // scope proximity, so deliverables.css keeps the offsets focused with heavier rules (Review 1 P2-2).
  assert.doesNotMatch(noComments(source("design/no-focus-outline.css")), /\.dlv-marker\.is-selected[^{]*\{[^}]*outline-offset/);
  assert.equal(ruleOf(css, ".dlv .dlv-marker.is-draft:is(:focus,:focus-visible)"), "outline-offset:-1.5px");
  assert.equal(ruleOf(css, ".dlv .dlv-marker.is-selected:is(:focus,:focus-visible)"), "outline-offset:-2px");
  // A sheet's rows: 24px, 36px under a finger, so a badge keeps 1px or more inside a noted cell's own 2px ring (P2-3).
  assert.match(ruleOf(css, ".dlv-grid td") ?? "", /height:24px;padding:1px 6px;/);
  assert.match(noComments(css), /@media \(pointer:coarse\)\{[\s\S]*?\n {2}\.dlv-grid td\{height:36px\}/);
  // A number keeps its column's right edge: its marker rides the left corner, the cell keeps that corner instead.
  assert.equal(ruleOf(css, ".dlv-grid td.is-num>.dlv-marker.dlv-marker"), "inset-inline:auto;left:3px");
  // In a cell, centred on the row (its last px is the line it draws, so half a px past the middle of the cell's own box),
  // 3px in from its corner: a mouse's 18px badge and a finger's 28px. A mouse's keeps
  // 3px a side round its number, so a three-digit one clears a right-aligned number in a 76px column (itm_…XKVR8K); a
  // finger's keeps 4px inside its 28px.
  assert.equal(ruleOf(css, ".dlv-grid td>.dlv-marker.dlv-marker"), "top:calc(50% - 8.5px);inset-inline-end:3px;padding:0 3px");
  assert.match(noComments(css), /@media \(pointer:coarse\)\{[\s\S]*?\.dlv-grid td>\.dlv-marker\.dlv-marker\{top:calc\(50% - 13\.5px\);padding:0 4px\}/);
  assert.equal(ruleOf(css, ".dlv-grid td.is-num.has-note"), "padding-inline-end:6px;padding-left:30px");
  assert.match(noComments(css), /@media \(pointer:coarse\)\{[\s\S]*?\n {2}\.dlv-grid td\.is-num\.has-note\{padding-left:39px\}/);
  // A noted number with a list rule keeps the list button's 24px at its end, as an unnoted one does (P2-1), and right
  // to left its marker steps in past the button at the left (M4).
  assert.equal(ruleOf(css, ".dlv-grid td.is-num.has-note.has-list"), "padding-inline-end:24px");
  assert.match(noComments(source("deliverables/office/css/sheet-po2b.css")), /\.dlv-grid td\.has-list\{padding-inline-end:24px\}/, "the list button's corner");
  assert.equal(ruleOf(css, ".dlv-grid td.is-num.has-list[dir=rtl]>.dlv-marker.dlv-marker"), "left:24px");
  assert.equal(ruleOf(css, ":where([dir=rtl]) .dlv-grid td.is-num.has-list>.dlv-marker.dlv-marker"), "left:24px");
  assert.equal(ruleOf(css, ".dlv-grid td.is-num.has-note.has-list[dir=rtl]"), "padding-left:51px");
  // Never `:dir()` on marker/grid rules: the build lowers it to language lists that never match a `dir` attribute (job_01MA8DKFGAEGH9FRF8E8SE8F3S).
  assert.doesNotMatch(noComments(css), /\.dlv-(?:grid|marker)[^{]*:dir\(/);
});

test("2: a sheet's lines are its cells' own, its heads over all a scrolled cell draws; a ring stands inside a file's borders", () => {
  const css = noComments(source("deliverables/deliverables.css")), parity = noComments(source("deliverables/office/sheets-parity.css"));
  // Collapsed, the lines were the table's: they scrolled away from the sticky heads, and cells showed through the 1px left.
  assert.match(ruleOf(css, ".dlv-grid") ?? "", /^isolation:isolate;border-collapse:separate;border-spacing:0;/);
  assert.match(ruleOf(css, ".dlv-grid th") ?? "", /border:solid var\(--sheet-seam-head,#D6D6CF\);border-width:0 1px 1px 0$/);
  assert.match(ruleOf(css, ".dlv-grid td") ?? "", /border:solid #E4E4DE;border-width:0 1px 1px 0;/);
  assert.equal(ruleOf(css, ".dlv-grid thead th::before"), "border-top-width:1px");
  assert.equal(ruleOf(css, ".dlv-grid :is(tbody th,.dlv-corner)::before"), "border-left-width:1px");
  // Over a cell's own borders (1), a finger's marker (2) and the fill handle (3); under frozen panes' levels (from 4, their
  // heads from 9, in heavier rules) and a function's hint (20).
  const z = (sel) => Number(/z-index:(\d+)/.exec(ruleOf(css, sel) ?? "")?.[1]);
  const handle = Number(/\.dlv-fill-handle\{[^}]*z-index:(\d+)/.exec(noComments(source("deliverables/office/css/sheet-po2b.css")))?.[1]);
  assert.ok(handle < z(".dlv-grid tbody th") && z(".dlv-grid tbody th") < z(".dlv-grid th") && z(".dlv-grid th") < z(".dlv-grid .dlv-corner") && z(".dlv-grid .dlv-corner") < 9);
  // The file's borders lie over a cell's own outline: its ring stands inside a medium one (2px). Whole px, as Chromium cuts
  // -2.5px down to -2px; an open cell and a refused one keep their own frame.
  assert.equal(ruleOf(parity, '.dlv-grid td[style*="--cb-"].is-noted:not(.is-editing,.is-invalid)'), "outline-offset:-3px");
  // What is picked has one ring round all of it, accent with a white line inside: over the file's borders (1), under the fill
  // handle (3); a noted cell picked alone, an open one and a refused one keep theirs.
  const ring = ruleOf(parity, ".dlv-sel") ?? "";
  assert.match(ring, /z-index:2;box-sizing:border-box;border:0 solid var\(--sheet-accent\);box-shadow:inset 0 var\(--_t,0px\) var\(--sheet-rim\),/);
  assert.match(ring, /pointer-events:none$/);
  // Its ends are the row's own, right to left too.
  for (const [k, side] of [["t", "top"], ["r", "inline-end"], ["b", "bottom"], ["l", "inline-start"]]) {
    assert.equal(ruleOf(parity, `.dlv-sel[data-ring~=${k}]`), `--_${k}:var(--_rm,1px);--_o${k}:1px;border-${side}-width:2px`);
    // The active cell of a range: that side by its `::after` alone, so a zoom's rounding never sets two of them apart.
    assert.equal(ruleOf(parity, `.dlv-sel[data-ring~=at][data-ring~=${k}]:not([data-ring~=one])`), `--_${k}:0px;--_e${k}:0px;border-${side}-width:0`);
  }
  for (const own of [".dlv-grid td:is(.is-editing,.is-invalid)>.dlv-sel", ".dlv-grid td.is-noted>.dlv-sel[data-ring~=one]"]) assert.equal(ruleOf(parity, own), "display:none", own);
  assert.equal(ruleOf(css, ".dlv-grid td[aria-selected=true]"), "background:#DCE7F7", "tinted, no line of its own");
  // A mouse's alone: 16px in a bordered cell, and no white rim in a picked one, bordered or not (the base rule above keeps
  // it for a finger's 28px and outside a sheet).
  assert.match(parity, /@media not \(pointer:coarse\)\{\s*\.dlv-grid td\[style\*="--cb-"\]>\.dlv-marker\.dlv-marker\{top:calc\(50% - 7\.5px\);min-width:16px;height:16px;line-height:16px\}\s*\.dlv-grid td>\.dlv-marker\.is-selected\{box-shadow:none\}\s*\}/);
  assert.equal([...parity.matchAll(/\.dlv-marker\.is-selected\{/g)].length, 1, "nowhere else");
  // A medium edge at the right or the bottom is centred on the line, as one at the top or the left: 2px shared, not 3.
  for (const [k, side] of [["r", "right"], ["b", "bottom"]]) assert.ok(parity.includes(`.dlv-office-sheet .dlv-grid td:is([style*="--cb-${k}:2px"],[style*="--cb-${k}: 2px"])::before{${side}:-2px}`), side);
  // On white paper in either mode, never the mode's own text colour.
  assert.match(css, /\n\.dlv-paper\{scrollbar-width:thin;scrollbar-color:color-mix\(in srgb,var\(--dlv-ink,#121311\) 36%,transparent\) transparent\}/);
  // A cell's function hint lies inside the paper, on the app's own panel: the app's scrollbar, not the paper's.
  assert.equal(ruleOf(parity, ".dlv-ss-hint"), "scrollbar-color:color-mix(in srgb,var(--u-text) 22%,transparent) transparent");
});

test("3: on the phone a toast with an action drops below the bar, as one that stays does", () => {
  const src = source("kit/Toast.tsx");
  assert.match(src, /if \(items\(\)\.some\(\(t\) => t\.actions\.length > 0 && !atFoot\(t\)\)\) stack\.dataset\.act = "1";\s*else delete stack\.dataset\.act;/);
  const css = source("design/unified.css");
  const below = ruleOf(css, 'html[data-u-at="phone"] .u-toast-stack[data-act="1"]');
  assert.ok(below, "the phone's rule names an action's stack");
  assert.equal(below, ruleOf(css, 'html[data-u-at="phone"] .u-toast-stack[data-persistent="1"]'), "one rule for both");
  // Below the bar, and below the offline banner's foot when one shows (`--u-sy-off-foot`).
  assert.match(below, /top: max\(calc\(max\(12px, var\(--u-safe-t\)\) \+ var\(--u-bar\) \+ 8px\), calc\(var\(--u-sy-off-foot, 0px\) \+ 8px\)\);/);
  // The page under a toast that stays moves for it; on the phone one with an action moves it too, by a mark of its own,
  // as it drops below the bar there (#24074). On the desktop an action's toast keeps the corner and never moves the page.
  assert.match(src, /const phoneAct = stack\.dataset\.act === "1" && document\.documentElement\.dataset\.uAt === "phone";[\s\S]*?syncToastRoot\(persistent, phoneAct, restH\);/);
});

test("4: the ask stepper's Previous and Next are a pair of chevrons", () => {
  // One stepper, an ask's and an access request's (`QueueSteps`).
  const bar = source("asks/ReviewQueueBar.tsx");
  const stepper = bar.slice(bar.indexOf("export function QueueSteps"), bar.indexOf("export function ReviewQueueBar"));
  assert.match(stepper, /aria-label="Previous ask"[\s\S]*?<Ic i="i-upc" class="ic s" \/>/);
  assert.match(stepper, /aria-label="Next ask"[\s\S]*?<Ic i="i-down" class="ic s" \/>/);
  assert.doesNotMatch(stepper, /i="i-up"/);
  const sprite = source("design/sprite.svg");
  // One chevron, turned over (glyphs/upc.svg, glyphs/down.svg).
  assert.match(sprite, /<symbol id="i-upc" viewBox="0 0 24 24"><path d="m6\.5 14\.5 5\.5-5\.5 5\.5 5\.5"\/><\/symbol>/);
  assert.match(sprite, /<symbol id="i-down" viewBox="0 0 24 24"><path d="m6\.5 9\.5 5\.5 5\.5 5\.5-5\.5"\/><\/symbol>/);
});

test("5: a thread's card (helper, made, sub-agent) takes the thread column's whole width", () => {
  const css = source("design/thread-unified.css");
  // Other cards (a second opinion, a question between threads) keep the shell's 640px; a thread's card has none.
  assert.match(ruleOf(css, ".th .mc") ?? "", /max-width:640px/);
  assert.equal(ruleOf(css, '.th .mc:is([data-kind="helper"],[data-kind="made"],[data-kind="subagent"])'), "width:100%;max-width:none;justify-self:stretch");
});
