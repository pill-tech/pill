// UI/UX Audit Wave F1 (waves/active #33839): the rules each fix rests on, read from the source. What the rules draw is
// measured in a browser by ux-audit-wave-f1-shots.mjs (every surface, Ink and Paper, desktop, iPad and phone) and by
// coarse-board-tree.test.mjs (a narrow board's targets under a finger).

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { atRuleHolding } from "./css-selectors.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const flat = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ");
const APP = flat(source("design/app.css"));

/** The body of the at-rule block whose head is exactly `head` (its first, or its `nth`). */
function block(css, head, nth = 0) {
  let i = -1;
  for (let k = 0; k <= nth; k++) i = css.indexOf(head + "{", i + 1);
  assert.ok(i >= 0, `a block ${head}`);
  let depth = 0;
  for (let j = i + head.length; j < css.length; j++) {
    if (css[j] === "{") depth++;
    else if (css[j] === "}" && --depth === 0) return css.slice(i + head.length + 1, j);
  }
  throw new Error(`unclosed ${head}`);
}

// ------------------------------------------------------------------ UX-11

test("UX-11 app.css: no raw bottom safe-area inset left; the keys-up zeroing (--u-safe-b) reaches all three", () => {
  assert.doesNotMatch(APP, /env\(safe-area-inset-bottom/);
  assert.match(APP, /\.dlw\.phw \.db\{padding:4px 12px calc\(24px \+ var\(--u-safe-b,0px\)\)\}/);
  assert.match(APP, /\.bd \.dlw\.phw \.dp\.prd\{[^}]*padding:12px 16px calc\(20px \+ var\(--u-safe-b,0px\)\)\}/);
  // The Board's foot: the wide frame's rule holds the indicator's room (a phone's dock holds it there; #35520 m5).
  assert.match(APP, /\.app\.r27:not\(\.phn\)>\.main\.s10m \.ab-foot\{padding-bottom:calc\(10px \+ var\(--u-safe-b,0px\)\)\}/);
});

// ------------------------------------------------------------------ UX-03

test("UX-03: a narrow board under a finger draws each row as a 44 line over its words, author and replies 44 each way", () => {
  const head = "@media (pointer:coarse){@container board (max-width:639px)";
  const i = APP.indexOf(head + "{");
  assert.ok(i >= 0, "a coarse block for the narrow board");
  // After the narrow board's own block, so it wins over the flowing line's `display:inline; padding:0`.
  assert.ok(i > APP.indexOf("@container board (max-width:639px){"), "written after the flowing line");
  const b = block(APP, "@media (pointer:coarse)", APP.slice(0, i).split("@media (pointer:coarse){").length - 1);
  assert.match(b, /\.s10m \.ab-stream \.ab-row\{display:grid;grid-template-columns:minmax\(0,1fr\) auto;/);
  assert.match(b, /\.s10m \.ab-stream \.ab-row \.ab-who\{display:inline-block;[^}]*min-width:44px;[^}]*line-height:44px\}/);
  assert.match(b, /\.s10m \.ab-stream \.ab-row \.ab-rep\{[^}]*min-width:44px;min-height:44px;/);
  // The words under the line, never pulled up under the author's box (a tap there is the author's).
  assert.match(b, /\.s10m \.ab-stream \.ab-row \.ab-body\{display:block;grid-column:1\/-1;grid-row:2\}/);
  // A mouse on a narrow board keeps the flowing line.
  assert.match(block(APP, "@container board (max-width:639px)"), /\.s10m \.ab-stream \.ab-row \.ab-who\{display:inline;/);
});

test("UX-03 Row.tsx: a still row's #channel is words (its tap opens the thread, where it is a link); the inspector keeps links", () => {
  const row = source("board/Row.tsx");
  assert.match(row, /export function Words\(props: \{ b: BoardCtx; body: string; still\?: boolean \}\)/);
  assert.match(row, /<Show when=\{!props\.still\} fallback=\{<span class="ab-chl" translate="no">#\{p\.s\}<\/span>\}>/);
  assert.match(row, /<Body b=\{props\.b\} m=\{m\(\)\} full=\{props\.root\} still=\{still\(\)\} \/>/);
  assert.match(APP, /\.s10m a\.ab-chl\{[^}]*text-decoration:underline/);
  assert.match(APP, /\.s10m span\.ab-chl\{color:var\(--text-2\)\}/);
  // Only a link brightens under a pointer (Review 1 m4): a still row's #channel is words.
  assert.match(APP, /\.s10m \.ab-chn:hover,\.s10m a\.ab-chl:hover\{color:var\(--text\)\}/);
});

// ------------------------------------------------------------------ UX-17

test("UX-17: the rail's open button carries a bar at the rail's edge (a desktop, an iPad) or under it (a phone), never a dot", () => {
  assert.match(APP, /\.bd \.app\.r27>\.rail>button\[aria-current\]\{color:var\(--text\);background:var\(--control-g\)\}/);
  // Said once for the tile and for its mark on the way to another (Wave N9d-2, kit/motion.ts `glideMark`).
  const bar = /\.bd \.app\.r27>\.rail>:is\(button\[aria-current\]:not\(\.dpb\),\[data-u-mark=mark\]\)::before\{([^}]*)\}/.exec(APP)?.[1];
  assert.ok(bar, "the bar");
  assert.match(bar, /left:calc\(\(100% - var\(--u-rail,52px\)\) \/ 2\)/);
  assert.match(bar, /width:3px;height:20px/);
  const phone = /\.bd \.app\.r27\.phn>\.rail>:is\(button\[aria-current\]:not\(\.dpb\),\[data-u-mark=mark\]\)::before\{([^}]*)\}/.exec(APP)?.[1];
  assert.ok(phone, "the phone's bar");
  assert.match(phone, /bottom:1px;left:50%;width:16px;height:3px/);
  // Never a circle: no 50% radius, no equal small width and height.
  for (const b of [bar, phone]) assert.doesNotMatch(b, /border-radius:50%/);
  // A drag's before-mark keeps its pseudo-element (sidebar-reorder.css is not touched).
  assert.match(readFileSync(resolve(SRC, "shell/sidebar-reorder.css"), "utf8"), /\.rail>button\.dpb::before/);
});

// ------------------------------------------------------------------ UX-45

test("UX-45 wiki.css: a short trail part's press area is the tap's width too, reaching half a chevron each way", () => {
  const css = flat(source("wiki/wiki.css"));
  const { text: coarse } = atRuleHolding(css, "@media (pointer:coarse)", ".wk .wk-tl::before{");
  assert.match(coarse, /\.wk \.wk-trail ol\{row-gap:calc\(var\(--u-tap\) - 24px\)\}/);
  assert.match(coarse, /\.wk \.wk-tl\{position:relative;z-index:1;min-width:calc\(var\(--u-tap\) - 16px\)\}/);
  assert.match(coarse, /\.wk \.wk-tl::before\{content:"";position:absolute;inset:calc\(\(24px - var\(--u-tap\)\) \/ 2\) -8px\}/);
  // The first part reaches no chevron before it (the column's edge clips there): its box is 8 wider instead.
  assert.match(coarse, /\.wk \.wk-tp:first-child>\.wk-tl\{min-width:calc\(var\(--u-tap\) - 8px\)\}/);
  assert.match(coarse, /\.wk \.wk-tp:first-child>\.wk-tl::before\{left:0\}/);
  // The chevron between two parts is 16 wide: two areas reaching 8 each meet over it and never cross.
  assert.match(css, /\.wk \.wk-tc\{flex:none;width:14px;height:14px;margin-inline:1px;/);
});

// ------------------------------------------------------------------ the folded residuals

test("Wave A m1: diffs' own bars come back in Chromium only; Firefox keeps Pierre's thin bar colours", () => {
  assert.match(source("md/pierre.ts"), /export const SHADOW_NATIVE_BARS = "@supports not \(-moz-appearance:none\)\{\[data-code\]\{scrollbar-color:auto\}\}";/);
});

test("Wave A N1: ChooseStep's header says where a plugin attached by hand goes when it is not offered: a row to remove", () => {
  const head = source("assistant/setup/ChooseStep.tsx").split("\nimport ")[0];
  assert.doesNotMatch(head, /\(a plugin already attached is a service above\)/);
  // `offered` drops a bare fallback; only the hub folds (folded_plugins): the header no longer says offered() folds.
  assert.doesNotMatch(head, /`offered` \(setupWords\.ts\)\s*\/\/ folds/);
  const flat = head.replace(/\n\/\/ /g, " ");
  assert.match(flat, /A plugin attached by hand is a service above, unless it is not offered: the hub folded it into another entry, or `offered` \(setupWords\.ts\) dropped it as a bare fallback beside named providers\./);
  assert.match(flat, /while no channel runs on it, it is a row under "Custom plugins" with its Remove \(`removableFolded`\)\./);
});

test("Wave B M14: onboarding's Theme reads what the page shows (theme.ts shownTheme), as an address's ?mode= draws it", () => {
  const onb = source("onboarding/Onboarding.tsx");
  assert.match(onb, /import \{ THEMES, setTheme, shownTheme \} from "\.\.\/theme";/);
  assert.equal(onb.match(/<Seg label="Theme" value=\{shownTheme\(\)\}/g)?.length, 2);
  assert.doesNotMatch(onb, /value=\{theme\(\)\}/);
  const theme = source("theme.ts");
  // The rule lives once, in themeChoice.ts (no page); theme.ts feeds it the kept theme, the drawn mode and the device's.
  assert.match(theme, /import \{ type Mode, type Theme, resolveMode, shownThemeFor \} from "\.\/themeChoice";/);
  assert.match(theme, /export const shownTheme = \(\): Theme => shownThemeFor\(theme\(\), mode\(\), systemMode\(\)\);/);
  // The device's scheme is a signal: a picker's System reads true when the device flips under an address's ?mode=.
  assert.match(theme, /light\.addEventListener\("change", \(\) => \{\s*syncDeviceMode\(\);/);
  assert.ok(!existsSync(resolve(SRC, "settings/appearance.ts")), "the second copy is gone");
});

// ------------------------------------------------------------------ UX-16

test("UX-16: the turns' scroller spans the pane (its bar on the pane's edge); the column's centring moves to what is in it", () => {
  const base = /html \.bd \.app\.r27:not\(\.phn\)>\.th\{([^}]*)\}/.exec(APP)?.[1];
  assert.ok(base, "the pane's rule");
  assert.match(base, /--th-col:768px;--th-x:max\(var\(--th-g\),calc\(\(100% - var\(--th-col\)\) \/ 2\)\)/);
  assert.match(base, /padding-inline:0 var\(--th-pe\)/);
  // The lineage and a Deliverable beside the pane keep their panel's room at its end, as sidebar-ux.css and
  // thread-lineage.css size it, and are outranked (`html` first) whatever the order the sheets load in.
  assert.match(APP, /html \.bd \.app\.r27:not\(\.phn\)>\.th\.pane\[data-lin="beside"\]\{--th-pe:var\(--u-ctx,320px\);padding-inline:0 var\(--th-pe\)\}/);
  assert.match(APP, /html \.bd \.app\.r27:not\(\.phn\)>\.th\.pane\[data-dl="beside"\]\{--th-pe:var\(--dl-w,440px\);padding-inline:0 var\(--th-pe\)\}/);
  assert.match(source("design/sidebar-ux.css"), /\.bd \.app\.r27:not\(\.phn\)>\.th\.pane\[data-lin="beside"\]\{padding-inline:max\(var\(--u-gutter,16px\),calc\(\(100% - var\(--u-ctx,320px\) - 768px\) \/ 2\)\)/);
  assert.match(source("thread/thread-lineage.css"), /\.th\.pane\[data-dl="beside"\]\{padding-inline:max\(var\(--u-gutter,16px\),calc\(\(100% - var\(--dl-w,440px\) - 768px\) \/ 2\)\)/);
  // What is in the pane stands in by the same amount; the scroller pads by it (one rail, no 8px of its own); positioned
  // layers don't. The header's title stands on the rail too (board9a's physical 8px left padding cancelled off the phone, in either direction).
  // Only the rows that stand in the column, by name (Review 1 P1-1): a sheet, its scrim and the selection's menu, drawn
  // in place in the pane but fixed over the window, keep their own boxes; the Terminal keeps its 12px inside the column.
  assert.match(APP, /html \.bd \.app\.r27:not\(\.phn\)>\.th>:is\(\.tf-strip,\.tf-dock,\.sy-off:not\(\.sy-fix\),\.hv-chips,\.th-slot,\.tf-foot,\.desk,\.th-foot,\.cmp\)\{margin-inline:var\(--th-x\)\}/);
  assert.doesNotMatch(APP, /,\.comp\)\{margin-inline:var\(--th-x\)\}/, "no dead .comp: the composer's root is .cmp");
  assert.match(APP, /html \.bd \.app\.r27:not\(\.phn\)>\.th>\.term\{margin-inline:calc\(var\(--th-x\) \+ 12px\)\}/);
  assert.doesNotMatch(APP, /\.th>:not\([^)]*\)\{margin-inline/);
  assert.match(source("design/canvas.css"), /\.term\{[^}]*margin:0 12px 8px;/);
  assert.match(APP, /html \.bd \.app\.r27:not\(\.phn\)>\.th>:is\(\.msgs,\.home-msgs\)\{padding-inline:var\(--th-x\)\}/);
  // The header spans the whole pane (its hairline with it) on the 16px gutter, out of the column's list.
  assert.match(APP, /html \.bd \.app\.r27:not\(\.phn\)>\.th>\.thh\{margin-inline:0;padding-inline:var\(--th-g\)\}/);
  assert.doesNotMatch(APP, /:is\(\.thh,[^)]*\)\{margin-inline:var\(--th-x\)\}/, "the header is out of the column's list");
  assert.match(APP, /html \.bd \.app\.r27:not\(\.phn\)>\.th>\.th-unl\{max-width:min\(var\(--th-col,768px\),calc\(100% - 2 \* var\(--th-x\)\)\)\}/);
  // The 768 column's words (#52462): the user's bubble keeps board9a's min(88%, 560px) (no wide override of its own),
  // the agent's prose runs to the column's edge. Only the turns' own words, by child (#45964 Review 1 P2-1): an Ask in
  // the turns (`.th-ask`, or one an agent's turn holds), a Deliverable read in the pane (`.dlp`) and the lineage
  // (`.lnp`) keep their 68ch.
  assert.doesNotMatch(APP, /\.th>\.msgs>\.me\{max-width/, "no wide bubble: board9a's 560px cap holds");
  assert.doesNotMatch(APP, /min\(88%,760px\)/);
  assert.match(source("design/board9a.css"), /\.me\{[^}]*max-width:min\(88%,\s*560px\)/);
  assert.match(APP, /html \.bd \.app\.r27:not\(\.phn\)>\.th>\.msgs>\.ag>:is\(p,\.tnote\),html \.bd \.app\.r27:not\(\.phn\)>\.th>\.msgs>\.ag>\.txb>\.pz-w>p\{max-width:none\}/);
  assert.doesNotMatch(APP, /min\(85%,760px\)/);
  // No wide rule reaches past the turns: every selector widening a bubble or prose under the thread is a chain of
  // children from the pane through `.msgs` to a turn (`.me` or `.ag`), never a descendant that could find `.th-ask`,
  // `.dlp`, `.lnp` or an Ask inside a turn.
  const wide = [...APP.matchAll(/([^{}]*)\{max-width:none\}/g)].map((m) => m[1]).filter((s) => /\.app\.r27:not\(\.phn\)>\.th/.test(s));
  assert.ok(wide.length >= 1, JSON.stringify(wide));
  for (const sel of wide.flatMap((s) => s.split(/,(?![^(]*\))/))) {
    const tail = sel.slice(sel.indexOf(">.th"));
    assert.match(tail, /^>\.th>\.msgs>(?:\.ag>:is\(p,\.tnote\)$|\.ag>\.txb>\.pz-w>p$)/, sel);
    assert.doesNotMatch(tail, / |th-ask|\.dlp|\.lnp|\.ask/, sel);
  }
  // Never the phone's thread.
  for (const r of APP.match(/html \.bd \.app\.r27[^{]*>\.th[^{]*\{/g) ?? []) assert.match(r, /:not\(\.phn\)/, r);
});

// ------------------------------------------------------------------ UX-29

test("UX-29: a mascot mounted in a popover not yet shown is looked at again as its box gets a size; the @ list an opaque layer", () => {
  const av = source("board/RoleBotAvatar.tsx");
  const settled = av.slice(av.indexOf("onSettled(() => {"), av.indexOf("// What the picture is drawn from"));
  assert.match(settled, /const ro = typeof ResizeObserver === "undefined" \? null : new ResizeObserver\(\(\) => look\(\)\);\s*ro\?\.observe\(el\);/);
  // Let go once seen, and with the avatar.
  assert.equal(settled.match(/ro\?\.disconnect\(\);/g)?.length, 2);
  const css = flat(source("design/mentions.css"));
  const mnp = /\.mnp\{([^}]*)\}/.exec(css)?.[1];
  assert.match(mnp, /^z-index:30;isolation:isolate;/);
  assert.match(mnp, /background:var\(--panel\)/);
});

// ------------------------------------------------------------------ UX-37(1)

test("UX-37(1): the picker is the height of the view it shows, the dock's room held only while the dock shows", () => {
  const mp = source("kit/ModelPicker.tsx");
  assert.match(mp, /let n = viewRows\(rs, view, stars, !!props\.clear\);/);
  assert.match(mp, /box\.style\.setProperty\("--u-mp-rows", String\(n\)\);/);
  // The dock's room by what it holds (Slice 4 speed tiers, kit/modelPick.ts `dockKind`/`DOCK_ROOM`): the stylesheet's own
  // room while it shows the slider alone, the speed control's row added only for a model offered at two speeds or more,
  // and 0px while it does not show.
  assert.match(mp, /const room = DOCK_ROOM\[docked \?\? dockKind\(rs, rowOf\(rs, untrack\(value\)\), speeds\(\)\)\];\s*if \(room === null\) box\.style\.removeProperty\("--u-mp-dock"\);\s*else box\.style\.setProperty\("--u-mp-dock", room\);/);
  assert.match(source("kit/modelPick.ts"), /export const DOCK_ROOM: Readonly<Record<DockKind, string \| null>> = \{\s*none: "0px",\s*base: null,/);
  assert.match(mp, /const show = \(id: string\) => \{\s*setView\(id\);\s*props\.onView\?\.\(id\);/);
  // A block body: the effect's return is its cleanup (Solid 2.0; uux-stage3-lockstep.test.mjs), never the prop's value.
  assert.match(mp, /createEffect\(dock, \(kind\) => \{\s*props\.onDock\?\.\(kind\);\s*\}\);/);
});

test("UX-37(1) Review 1 P2-1: a search grows the box to its results (up to the longest view), never shrinks it while typing", () => {
  const mp = source("kit/ModelPicker.tsx");
  // The panel says what the search found across every harness, or null with no text.
  assert.match(mp, /createEffect\(\s*\(\) => \(q\(\)\.trim\(\) \? shown\(\)\.length : null\),\s*\(n\) => \{\s*props\.onFind\?\.\(n\);\s*\},\s*\);/);
  // Grow only: the most rows reached for this search, at least the view's, at most the longest view's.
  assert.match(mp, /if \(found !== null\) n = grown = Math\.max\(grown, n, Math\.min\(found, mostRows\(rs, stars, !!props\.clear\)\)\);/);
  // Cleared, or another view: the view's height again.
  assert.match(mp, /onView=\{\(id\) => \{\s*at = id;\s*grown = 0;\s*size\(\);\s*\}\}/);
  assert.match(mp, /onFind=\{\(n\) => \{\s*if \(n === found\) return;\s*if \(n === null\) grown = 0;\s*found = n;\s*size\(\);\s*\}\}/);
});

test("UX-37(1) Review 1 P2-2: switching a twin's harness from the dock takes the new harness's height, as the strip does", () => {
  const mp = source("kit/ModelPicker.tsx");
  const swap = mp.slice(mp.indexOf("const swap = (r: PickRow) => {"), mp.indexOf("// ---- the strip"));
  assert.match(swap, /if \(follow\) \{\s*setView\(r\.harness\);[\s\S]*?props\.onView\?\.\(r\.harness\);\s*\}/);
});
