// A row's words and what it ends with share one line, on every surface (itm_01MA5ACWNSHNSHREE8HKRKZEK4; the owner's
// iPad at 1376x1032 under a finger: Routines' and the Wiki's counts, the discussions' times and running marks ~6px over
// their words). A grid row stretches its one track to its min-height (`align-content: normal` is stretch), so a row
// that grows to a finger's 44 (or to --u-row / --u-row-2) while keeping a mouse's 6px padding put its words on the 44's
// middle and what it ends with (`align-self: start`, the first line's) 6px above them; an overlay drawn 32px tall from
// the row's top (the time, the actions) the same.
//
// Read from the stylesheets alone, with no page (the CI's browser-free set): the rules that keep one line are said where
// the rows are drawn, the one-line track is centred, and a finger's 44 keeps 12px above and below. The same rows
// measured in a headless Chrome on the desktop, both iPads and the phone are `uux-row-alignment-live.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { splitList } from "./css-selectors.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const strip = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");

/** A selector written one way: no space around combinators, commas or parentheses, attribute values unquoted. */
const norm = (sel) =>
  sel
    .replace(/\s+/g, " ")
    .replace(/\s*([>+~,()])\s*/g, "$1")
    .replace(/\[([\w-]+)=(["'])([^"']*)\2\]/g, "[$1=$3]")
    .trim();

/** Every rule that holds declarations: its selectors (as `norm` writes them), `{ prop: value }`, and what it sits in. */
function rulesOf(source) {
  const css = strip(source);
  const out = [];
  const stack = [];
  let start = 0;
  for (let i = 0; i < css.length; i++) {
    const ch = css[i];
    if (ch === "{") {
      stack.push({ prelude: css.slice(start, i).trim(), open: i, nested: false });
      if (stack.length > 1) stack[stack.length - 2].nested = true;
      start = i + 1;
    } else if (ch === "}") {
      const block = stack.pop();
      if (!block) continue;
      const body = css.slice(block.open + 1, i);
      const own = block.nested ? body.replace(/[^{};]*\{[^{}]*\}/g, "") : body;
      const decls = Object.fromEntries(
        own
          .split(";")
          .map((d) => d.trim())
          .filter((d) => d.includes(":") && !d.startsWith("@"))
          .map((d) => [d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim().replace(/\s+/g, " ")]),
      );
      if (!block.prelude.startsWith("@") && Object.keys(decls).length) {
        out.push({ selectors: splitList(block.prelude).map(norm), decls, within: stack.map((b) => b.prelude.replace(/\s+/g, " ")) });
      }
      start = i + 1;
    } else if (ch === ";") {
      start = i + 1;
    }
  }
  return out;
}
const rulesFor = (rules, sel) => rules.filter((r) => r.selectors.includes(norm(sel)));
/** Whether one of `sel`'s rules declares each of `want`, inside an at-rule matching `within` (none: at the top). */
function declares(rules, sel, want, within) {
  return rulesFor(rules, sel).some(
    (r) => Object.entries(want).every(([p, v]) => r.decls[p] === v) && (within ? r.within.some((w) => within.test(w)) : r.within.length === 0),
  );
}
const COARSE = /^@media \(pointer:\s*coarse\)$/;
const NO_HOVER = /^@media \(any-hover:\s*none\)$/;
// board9c.css is generated inside `@scope (.bd) to (…)`.
const BOARD = /^@scope \(\.bd\)/;

const sidebar = rulesOf(read("design/sidebar-ux.css"));
const board9c = rulesOf(read("design/board9c.css"));
const app = rulesOf(read("design/app.css"));
const settle = rulesOf(read("design/settle-touch.css"));
const reorder = rulesOf(read("shell/sidebar-reorder.css"));
const runs = rulesOf(read("runs/runs2.css"));
const asksFixes = rulesOf(read("design/asks-fixes.css"));
const asksFocus = rulesOf(read("design/asks-focus.css"));
const integrations = rulesOf(read("design/integrations.css"));
const places = rulesOf(read("design/places2.css"));
const settings2 = rulesOf(read("design/settings2.css"));

test("the reader reads a rule's selectors, declarations and the at-rule it sits in", () => {
  const rules = rulesOf(`@media (pointer:coarse){ .a  >  .b , .c{ height : 44px ; align-content:center } }\n.d{color:red}`);
  assert.ok(declares(rules, ".a>.b", { height: "44px", "align-content": "center" }, COARSE));
  assert.ok(declares(rules, ".c", { height: "44px" }, COARSE));
  assert.ok(!declares(rules, ".a>.b", { height: "44px" }), "a rule in a media query is not a top-level one");
  assert.ok(declares(rules, ".d", { color: "red" }));
});

// What the sidebar's first line takes from the member's text size (board9c.css), both 0 at 100%: its boxes grow by the
// one with a taller line, its words keep their middle by the other under a shorter one (sidebar-text-scale.test.mjs).
const LEAD = "var(--row-lead,0px)";
const tall = (px) => `calc(${px}px + var(--row-grow,0px))`;

test("what made the rows top-heavy is still there, so the rules below stay needed", () => {
  // board9c.css: a sidebar row is a grid at a mouse's 6px, what it ends with on its first line (align-self: start).
  assert.ok(declares(board9c, ":is(.col,.srl) li>.row:has(>.one)", { "min-height": "32px", "padding-block": `calc(6px + ${LEAD})` }, BOARD));
  assert.ok(declares(board9c, ":is(.col,.srl) li>.row>:is(.rc,.np,.mk)", { "align-self": "start" }, BOARD));
  assert.ok(declares(board9c, ":is(.col,.srl) li>.row", { display: "grid" }, BOARD));
  // And a finger's row grows to 44 (sidebar-ux.css, settle-touch.css).
  assert.ok(declares(sidebar, ".bd .app.r27:not(.phn)>.col button.row", { "min-height": "44px" }, COARSE));
  assert.ok(declares(settle, ".bd .app .col li.trw>.row", { "min-height": "44px" }, COARSE));
  // The phone's own 44 already keeps 12px above and below: the finger's desktop frame now says the same.
  assert.ok(declares(board9c, ".phn :is(.col,.srl) li>.row:has(>.one)", { "min-height": "44px", "padding-block": `calc(12px + ${LEAD})` }, BOARD));
});

test("sidebar: a row's one track is centred, and a finger's 44 row keeps 12px above and below its words", () => {
  assert.ok(declares(sidebar, ":is(.col,.srl) li>.row", { "align-content": "center" }), "sidebar-ux.css: :is(.col,.srl) li>.row { align-content: center }");
  for (const sel of [".bd .app.r27:not(.phn)>.col li>.row:has(>.one)", ".bd .app.r27:not(.phn) .srl li>.row:has(>.one)"]) {
    assert.ok(declares(sidebar, sel, { "min-height": "44px", "padding-block": `calc(12px + ${LEAD})` }, COARSE), `${sel}: 44 with 12px above and below, to a finger`);
  }
  // A new discussion's draft row, where nothing hovers: its 44 the same.
  assert.ok(declares(app, ".col li.ndr>.row:has(>.one)", { "padding-block": `calc(12px + ${LEAD})` }, NO_HOVER), "app.css: a draft row's 12px where nothing hovers");
  // Kept out of the generated board sheet: board9c.css never says align-content on these rows.
  assert.equal(rulesFor(board9c, ":is(.col,.srl) li>.row").filter((r) => "align-content" in r.decls).length, 0);
});

test("sidebar: the time, the wake time and the row's actions stand 44 tall from a finger's row's top, on its first line", () => {
  // A mouse's: 32 from the row's top (its first line's middle, 16).
  assert.ok(declares(sidebar, ".bd .app .col li.trw>.tr-at", { height: tall(32), top: "0" }));
  assert.ok(declares(sidebar, ".bd .app .col li.trw>.wk", { bottom: "auto", height: tall(32) }), "the wake time stands on the first line, never a wrapped row's middle");
  // A finger's: 44 (its first line's middle, 22), on the desktop frame and on the phone.
  assert.ok(declares(sidebar, ".bd .app .col li.trw>:is(.tr-at,.wk)", { height: tall(44) }, COARSE));
  assert.ok(declares(sidebar, ".bd .app .col li.trw>.ra", { height: tall(44) }, COARSE));
  assert.ok(declares(sidebar, ".bd .app.phn .col li.trw>.tr-at", { height: tall(44) }));
  assert.ok(declares(sidebar, ".bd .app.phn .col li.trw>.wk", { height: tall(44) }));
  assert.ok(declares(sidebar, ".bd .app.phn .col li.trw>.ra", { height: tall(44) }), "a phone-width window's hover actions, as tall as its row");
  // The actions a keyboard reveals where nothing hovers (settle-touch.css): 44 under a finger and on the phone.
  const focused = ".bd .app .col li.trw:not([data-sw]):has(>.ra :focus-visible)>.ra.ra.ra.ra";
  assert.ok(declares(settle, focused, { height: tall(32) }, NO_HOVER));
  assert.ok(declares(settle, focused, { height: tall(44) }, COARSE));
  assert.ok(declares(settle, ".bd .app.phn .col li.trw:not([data-sw]):has(>.ra :focus-visible)>.ra.ra.ra.ra", { height: tall(44) }, NO_HOVER));
  // Less, beside Show more's 44 row; and a half's head's Less, the finger's 44 too.
  assert.ok(declares(reorder, ".og-pg>.og-less", { height: "44px", "padding-inline": "10px 12px" }, COARSE));
  assert.ok(declares(reorder, ".hh-less", { "min-height": "44px", padding: "0 10px" }, COARSE));
});

test("Routines: a routine's row and a run's row centre their one track; a run's padding is --u-row's", () => {
  assert.ok(declares(runs, ".rt-row", { "align-items": "start", "align-content": "center", "min-height": "var(--u-row-2)", "padding-block": "6px" }));
  assert.ok(declares(runs, ".rt-run", { "align-items": "start", "align-content": "center", "min-height": "var(--u-row)", padding: "calc((var(--u-row) - 20px) / 2) 12px" }));
});

test("Asks, access choices, notices and the phone's machines centre their one track", () => {
  // An ask's option is a flex line from its top (itm_01MAADSR3VMQVW4WFWB29MN8QV: a grid fieldset's centred track spilled
  // a wrapped option over the question and the next option in a narrowed WebKit pane): its one 20px line sits 10/10 in a
  // mouse's 40 and 12/12 in a finger's 44 by its padding alone, and a wrapped one grows down.
  assert.ok(declares(asksFixes, ".aop.aop", { display: "block", "min-inline-size": "0" }), "asks-fixes.css: the fieldset stays a block");
  assert.ok(declares(asksFixes, ".aop .aop-list", { display: "flex", "flex-direction": "column", gap: "2px" }));
  assert.ok(declares(asksFixes, ".aop .aop-o", { display: "flex", "align-items": "flex-start", "min-height": "40px", padding: "10px 12px" }), "asks-fixes.css: .aop .aop-o");
  assert.ok(!rulesFor(asksFixes, ".aop .aop-o").some((r) => r.decls["align-content"] === "center"), "no centred track left to spill a wrapped option");
  assert.ok(declares(asksFixes, ".aop .aop-o", { "min-height": "44px", "padding-block": "12px" }, COARSE));
  assert.ok(declares(asksFixes, ".phn .aop .aop-o", { "min-height": "44px", "padding-block": "12px" }));
  assert.ok(declares(asksFocus, ".bd .akq .aop-m", { "margin-top": "3px" }), "the Inbox ask page's 24px option line: its mark on that line's middle");
  assert.ok(declares(asksFocus, ".bd .akq .aop .aop-o>input:where([type]):checked~:where(.aop-t) .aop-l>b", { font: "var(--u-t-read)", "font-weight": "600" }), "a chosen option keeps the page's 15/24 face, so its mark stays on its line");
  // An access request's three answers are an ask's own options, no list of its own.
  assert.match(read("settings/integrations/AccessRequestCard.tsx"), /<Options\s+name=\{group\}/);
  assert.doesNotMatch(read("design/integrations.css"), /\.um-int-pick/);
  assert.ok(declares(asksFocus, ".bd .app ul.al.akrl>li.akno>.ar.akno-face", { "align-content": "center" }));
  assert.ok(declares(places, 'html[data-u-at=phone] .plc2 .pls-nodes .nds>li.ndr-p .pnm-p>.an', { "align-content": "center" }));
});

test("a notice's Dismiss stands on its first line's middle, whatever the tap measure", () => {
  // The face's 4px margin, its 6px padding and half its 20px line: 20 from the row's top (the phone draws MobileInbox).
  assert.ok(declares(asksFocus, ".bd .akno>.akno-x", { "align-self": "start", "margin-top": "calc(20px - var(--u-tap) / 2)", height: "var(--u-tap)" }));
  // The phone draws its own Inbox (MobileInbox.tsx, `.mbi-r`): no phone `.akno` rule is left to say what is never drawn.
  assert.doesNotMatch(read("design/asks-focus.css"), /\.phn \.akno>\.akno-x/);
  assert.ok(declares(asksFocus, ".bd .akno>.akno-x", { "margin-top": "calc(4px + var(--u-row) / 2 - var(--u-tap) / 2)" }, /^@container um-needs \(min-width:\s*900px\)$/), "a wide pane's one line on the row's middle");
  assert.ok(declares(asksFocus, ".bd .app ul.al.akrl>li.akno>.ar.akno-face", { "min-height": "var(--u-row)", "padding-block": "4px" }, /^@container um-needs \(min-width:\s*900px\)$/), "a wide row stays compact");
  assert.ok(declares(asksFocus, ".bd .akno:has(>.ar :is(.akno-pv,.akno-att))>.akno-x", { "margin-top": "calc(18px - var(--u-tap) / 2)" }, /^@container um-needs \(min-width:\s*900px\)$/), "a wide row with a preview or a file: Dismiss on its title at 18");
  // asks-focus.css reads the unified tokens alone (inbox-spacing.test.mjs, desktop-notices.test.mjs): no custom property of its own.
  assert.doesNotMatch(read("design/asks-focus.css"), /--akno-/);
});

// The owner's iPad (1376x1032, a finger with a trackpad, 20 Dec 2026): a finger's 44 Dismiss rises 2px (4 on a wide row
// with a preview) over the notice's top edge, and the kit's hover and press fill painted the whole 44, a circle over the
// hairline between two notices. The target stays 44; what is painted is the mouse's 32 at its middle (the padding's ring
// left bare), 4px under the hairline (2 on a wide row with a preview), and the row's other buttons paint the same 32.
test("a notice's Dismiss and a row's buttons paint a 32 circle in their 44, clear of the hairline above", () => {
  const PAD = "calc((var(--u-tap) - 32px) / 2)";
  assert.ok(declares(asksFocus, ".bd .akno>.akno-x", { "box-sizing": "border-box", width: "var(--u-tap)", height: "var(--u-tap)", padding: PAD, "background-clip": "content-box" }));
  // The kit's hover and press say `background` (a shorthand: its clip back to the border box); said again, heavier.
  assert.ok(declares(asksFocus, ".bd .akno>.akno-x:is(:hover,:active,:focus-visible):not(:disabled)", { "background-clip": "content-box" }));
  assert.ok(declares(rulesOf(read("design/unified.css")), ".u-ib:active:not(:disabled)", { background: "var(--u-step)" }), "the kit's press still paints with the shorthand, so the override stays needed");
  // A finger's 44 floor (where `--u-tap` may still be a mouse's 32) keeps the same 6px ring.
  const FINGER = /^@media \(any-hover:\s*none\),\s*\(pointer:\s*coarse\)$/;
  assert.ok(declares(asksFocus, ".bd .akno>.akno-x", { "min-width": "44px", "min-height": "44px", padding: "6px" }, FINGER));
  // That floor can outgrow a mouse's 32 track (no hover anywhere, a fine pointer): centred in its column, as the tick is,
  // it spills 6px each side into the row's 8px hang, never 12 past the pane's edge (itm_01MAAK5DSNMP0ED6YXR3X5HRY3).
  assert.ok(declares(asksFocus, ".bd .akno>.akno-x", { "justify-self": "center" }), "Dismiss centred in its column");
  assert.ok(declares(asksFocus, ".bd .app ul.al.akrl>li.akr>.apr", { "grid-column": "3", "justify-self": "center" }), "as the tick is");
  // And its middle is put on the first line from the 44 it draws, never from a mouse's 32 (6 under the line), as the
  // tick's is: under 900 at 20; from 900 a one-line row's on the row's middle (as the tick), a preview's or a file's at 18.
  assert.ok(declares(asksFocus, ".bd .akno>.akno-x", { "margin-top": "calc(20px - max(var(--u-tap),44px) / 2)" }, FINGER), "the floor's 44 on the first line");
  assert.ok(declares(asksFocus, ".bd .app ul.al.akrl>li.akr>:is(.apr,.akd-more)", { "margin-top": "calc(22px - max(var(--u-tap),44px) / 2)" }, FINGER), "as the tick's is");
  const WIDE = /^@container um-needs \(min-width:\s*900px\)$/;
  const wideFinger = (sel, want) => rulesFor(asksFocus, sel).some((r) => Object.entries(want).every(([p, v]) => r.decls[p] === v) && r.within.length === 2 && FINGER.test(r.within[0]) && WIDE.test(r.within[1]));
  assert.ok(wideFinger(".bd .akno>.akno-x", { "align-self": "center", "margin-top": "0" }), "a wide one-line row: on its middle, as the tick");
  assert.ok(declares(asksFocus, ".bd .app ul.al.akrl>li.akr", { "align-items": "center" }, WIDE), "a wide row centres its cells");
  assert.ok(wideFinger(".bd .akno:has(>.ar :is(.akno-pv,.akno-att))>.akno-x", { "align-self": "start", "margin-top": "calc(18px - max(var(--u-tap),44px) / 2)" }), "a wide row with a preview or a file: on its title at 18");
  // Those finger rules stand after the wide ones, so they outweigh them by order (the one-line rule weighs the same):
  // their places in the parsed rules (`rulesOf` keeps the source's order), each found first, so a reformatted rule
  // fails here rather than comparing against a -1; and every wide rule (a second one added later included) stands
  // before the first finger rule.
  const places = (sel, within) => asksFocus.flatMap((r, i) => (r.selectors.includes(norm(sel)) && "margin-top" in r.decls && r.within.length === within.length && within.every((re, j) => re.test(r.within[j])) ? [i] : []));
  for (const [sel, what] of [
    [".bd .akno>.akno-x", "one line"],
    [".bd .akno:has(>.ar :is(.akno-pv,.akno-att))>.akno-x", "a preview or a file"],
  ]) {
    const wide = places(sel, [WIDE]);
    const finger = places(sel, [FINGER, WIDE]);
    assert.ok(wide.length > 0, `${what}: the wide rule is found (${sel})`);
    assert.ok(finger.length > 0, `${what}: the wide finger rule is found (${sel})`);
    assert.ok(Math.min(...finger) > Math.max(...wide), `${what}: the wide finger rule (#${finger}) after every wide rule (#${wide})`);
  }
  for (const sel of [".bd .app ul.al.akrl>li.akr:not(.akd-st,[data-sw])>.ra :is(button,[role=button])", ".bd .app ul.al.akrl>li.akr>:is(.apr,.akd-more)"]) {
    assert.ok(declares(asksFocus, sel, { "box-sizing": "border-box", padding: PAD, "background-clip": "content-box" }), sel);
    assert.ok(declares(asksFocus, `${sel}:is(:hover,:active,:focus-visible,[aria-expanded=true]):not(:disabled)`, { "background-clip": "content-box" }), `${sel}: the states keep the clip`);
  }
  assert.ok(declares(asksFocus, ".bd .app ul.al.akrl>li.akr>:is(.apr,.akd-more)", { "min-width": "44px", "min-height": "44px", padding: "6px" }, FINGER));
  // Under a finger alone, settle-touch.css's swipe rule (a `.swr` row's buttons, padding 0) outweighs the ring above;
  // the rule that puts Snooze back in its column on a tablet says it again, heavier, so its fill is the same 32.
  assert.ok(declares(settle, ".bd .app li.swr:not([data-sw])>.ra.ra.ra.ra:not(:focus-within) :is(button,[role=button])", { padding: "0" }, NO_HOVER), "the swipe's rule still zeroes it");
  assert.ok(declares(asksFocus, ".bd .app:not(.phn,.phn *) ul.al.akrl>li.akr:not(.akd-st,[data-sw])>.ra.ra.ra :is(button,[role=button])", { width: "var(--u-tap)", height: "var(--u-tap)", padding: PAD }, NO_HOVER));
  // A swept tick is the same 32 circle under a finger (its clip-path), so the ring changes nothing there; a mouse's is
  // 24, 4px inside the band's edge.
  assert.ok(declares(asksFocus, ".bd .app ul.al.akrl>li.akr.swept>.apr", { "clip-path": "circle(min(16px,var(--u-tap)/2 - 4px))" }));
});

test("the phone's rows with words grow with them: a wrapped title is 64, never held to the 44 it ran out of", () => {
  assert.ok(declares(app, ".bd .app.r27.phn .col .row", { height: "44px" }), "the phone's other column rows keep 44");
  assert.ok(declares(app, ".bd .app.r27.phn .col li>.row:has(>.one)", { height: "auto" }));
});

test("Settings: a code line's first line stands on Copy's middle (--u-tap)", () => {
  const code = rulesFor(settings2, ".us-code>code").find((r) => r.within.length === 0);
  assert.equal(code?.decls.padding, "calc((var(--u-tap) - 20px) / 2) 0");
  assert.ok(declares(settings2, ".us-code", { "align-items": "flex-start" }));
});
