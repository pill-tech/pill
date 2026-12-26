// Sidebar Pages: the native kit's segmented control (`.u-seg`, sidebar-pages/kit.css) in a View's frame under a finger.
// On the phone's frame (html[data-frame=phone]) and wherever the pointer is coarse (html[data-pointer=coarse], a tablet
// on the desk frame) each choice's own box is a whole --u-tap high, 44px (WCAG 2.5.5), not 4 under it; to a mouse it
// stays 4 under its 32px track. Track and choice are pills (--u-r-pill), as the app's own (design/unified.css) and
// every control (rules: Pill geometry). Read from the stylesheet itself; test/sidebar-pages-kit-seg-shots.mjs measures
// it drawn in a View (itm_01MACTN3ERJWAY4KTTMH33Q3MY). A choice is a button, a tab or a radio (a `<span role="radio">`
// too); the one made is cut from its track in the tone under it, as the app's own; a list's row that takes a tone is a pill, as the app's
// (itm_01MAFH2YCCRBNDA284FCWW9TKR).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const KIT = readFileSync(resolve(HERE, "../src/sidebar-pages/kit.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
/** The sheet without its at-rules (`@container`, `@media`, `@keyframes`), each cut whole by its own braces: one on a
 * single line must not swallow the rules after it. */
function topLevel(css) {
  let out = "";
  for (let i = 0; i < css.length; ) {
    if (css[i] !== "@") { out += css[i++]; continue; }
    const open = css.indexOf("{", i);
    const semi = css.indexOf(";", i);
    if (semi !== -1 && (open === -1 || semi < open)) { i = semi + 1; continue; }
    let depth = 0, j = open;
    for (; j < css.length; j++) if (css[j] === "{") depth++; else if (css[j] === "}" && --depth === 0) break;
    i = j + 1;
  }
  return out;
}
/** Splits a selector list on its own commas, not those inside `:is(…)` or `:has(…)`. */
const parts = (list) => {
  const out = [""];
  let depth = 0;
  for (const ch of list) {
    if (ch === "(") depth++;
    else if (ch === ")") depth--;
    if (ch === "," && depth === 0) out.push("");
    else out[out.length - 1] += ch;
  }
  return out.map((s) => s.trim().replace(/\s+/g, " "));
};
/** Every rule outside an at-rule (or in one for anywhere but High Contrast), as [selector parts, declarations]. */
const RULES = [...topLevel(KIT.replace(/@media \(forced-colors: none\) \{([\s\S]*?)\n\}/g, "$1")).matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => [parts(m[1]), m[2]]);
/** Each value `prop` takes in a rule naming `sel`, in the stylesheet's order. */
const valuesOf = (sel, prop) =>
  RULES.filter(([sels]) => sels.includes(sel))
    .map(([, body]) => body.match(new RegExp(`(?:^|;|\\s)${prop}:\\s*([^;]+);`))?.[1]?.trim())
    .filter(Boolean);
const CHOICES = [".u-seg > button", '.u-seg > [role="tab"]', '.u-seg > [role="radio"]'];
const MADE = ['[aria-pressed="true"]', '[aria-selected="true"]', '[aria-checked="true"]', '[data-on="true"]'];
/** A custom property as the frame starts with it, in Dark (`:root`) or Light. */
const tokenOf = (sel, name) => valuesOf(sel, name.replace(/[-]/g, "\\-"));
const FINGER = ['html[data-frame="phone"]', 'html[data-pointer="coarse"]'];
const tapOf = (sel) => valuesOf(sel, "--u-tap");

test("to a mouse a choice is 4 under its track: --u-tap is 32px on the frame's start", () => {
  assert.deepEqual(tapOf(":root"), ["32px"]);
  for (const c of CHOICES) assert.deepEqual(valuesOf(c, "min-height"), ["calc(var(--u-tap) - 4px)"], c);
});

test("on the phone's frame and under a coarse pointer a choice is a whole --u-tap high, and --u-tap is 44px there", () => {
  for (const f of FINGER) {
    assert.deepEqual(tapOf(f), ["44px"], `${f} --u-tap`);
    for (const c of CHOICES) assert.deepEqual(valuesOf(`${f} ${c}`, "min-height"), ["var(--u-tap)"], `${f} ${c}`);
  }
  // After the mouse's rule, so it wins whatever a finger's selector weighs.
  const at = (sel) => RULES.findIndex(([sels]) => sels.includes(sel));
  for (const f of FINGER) for (const c of CHOICES) assert.ok(at(`${f} ${c}`) > at(c), `${f} ${c} after ${c}`);
  // Nothing sets a choice's height outright, which a min-height could not lift.
  for (const [sels, body] of RULES) if (sels.some((s) => /\.u-seg > /.test(s))) assert.doesNotMatch(body, /(?:^|;|\s)height:/, sels.join(", "));
});

test("the track and every choice are pills, flat: no square radius, no ring, no shadow", () => {
  assert.deepEqual(valuesOf(".u-seg", "border-radius"), ["var(--u-r-pill)"]);
  for (const c of CHOICES) assert.deepEqual(valuesOf(c, "border-radius"), ["var(--u-r-pill)"], c);
  assert.match(KIT, /--u-r-pill:\s*999px;/);
  for (const [sels, body] of RULES) {
    if (!sels.some((s) => /\.u-seg\b/.test(s))) continue;
    assert.doesNotMatch(body, /box-shadow|outline:(?!\s*none)|(?:^|;|\s)border:(?!\s*(?:0|none)\s*;)/, sels.join(", "));
  }
});

test("the choice made is drawn however a View says it: pressed, selected, checked or data-on", () => {
  // A tab list says aria-selected, a row of toggles aria-pressed, a radiogroup aria-checked: one not named here would
  // show no choice at all.
  for (const said of MADE) {
    assert.deepEqual(valuesOf(`.u-seg > ${said}`, "background"), ["var(--_surf)"], said);
    assert.deepEqual(valuesOf(`.u-seg > ${said}`, "color"), ["var(--u-text)"], said);
  }
});

test("a radio is a whole choice however it is written: a span with role=radio takes the pill, the padding and 44px", () => {
  // The selected rule names aria-checked; a radio that is not a <button> must get the same box as one that is, or it
  // draws as an unpadded square of tone.
  const radio = '.u-seg > [role="radio"]';
  assert.deepEqual(valuesOf(radio, "padding"), ["0 12px"]);
  assert.deepEqual(valuesOf(radio, "display"), ["inline-flex"]);
  assert.deepEqual(valuesOf(radio, "cursor"), ["pointer"]);
  assert.deepEqual(valuesOf(radio, "color"), ["var(--u-text-2)"]);
  assert.ok(RULES.some(([sels, body]) => sels.includes(`${radio}:hover`) && /color:\s*var\(--u-text\)/.test(body)), "a radio lights under the pointer as a button does");
});

test("the tones are the app's own (design/unified.css .u-seg): track a step off the surface, the choice made cut back to it", () => {
  // The control reads its surface: the track is the step up from it (--_up), the choice made the surface itself (--_surf).
  assert.deepEqual(valuesOf(".u-seg", "background"), ["var(--_up)"]);
  // Each surface says the two once. On the page: the ground, and the panel's tone (the app's --u-surf, --u-control-g).
  const said = (sel) => [tokenOf(sel, "--_surf"), tokenOf(sel, "--_up")];
  assert.deepEqual(said(":root"), [["var(--u-ground)"], ["var(--u-panel)"]]);
  // In a panel and a board's column (both the panel's tone): the panel, and --_ctl (the app's --u-control: a step up in
  // Dark, the paper in Light), so neither the track nor the choice is lost. A board's card is the ground again.
  for (const sel of [".u-panel", ".u-kcol"]) assert.deepEqual(said(sel), [["var(--u-panel)"], ["var(--_ctl)"]], sel);
  assert.deepEqual(said(".u-kcard"), [["var(--u-ground)"], ["var(--u-panel)"]]);
  assert.deepEqual(tokenOf(":root", "--_ctl"), ["var(--u-step)"]);
  assert.deepEqual(tokenOf('html[data-mode="light"]', "--_ctl"), ["var(--u-ground)"]);
  // The tones said are the tones painted: a surface that changes its fill changes these with it.
  for (const [sel, fill] of [[".u-panel", "var(--u-panel)"], [".u-kcol", "var(--u-panel)"], [".u-kcard", "var(--u-ground)"]]) assert.deepEqual(valuesOf(sel, "background"), [fill], sel);
  // No surface paints a control of its own: that is how one was missed.
  for (const [sels, body] of RULES) assert.ok(!(/(?:^|;|\s)(?:background|color)\s*:/.test(body) && sels.some((x) => /\.u-(?:panel|kcol|kcard)\b.*\.u-seg\b/.test(x))), sels.join(", "));
  // A choice not made reads in the quieter ink, as the app's: never the full ink at rest.
  for (const c of CHOICES) assert.deepEqual(valuesOf(c, "color"), ["var(--u-text-2)"], c);
});

const TONED = '.u-row:where(a, button, [role="button"], [role="option"], [tabindex], [data-on])';

test("a row that takes a tone is a pill, 12px once it holds two lines; a plain one has no shape for a Page's line to follow", () => {
  assert.deepEqual(valuesOf(TONED, "border-radius"), ["var(--u-r-pill)"]);
  // The `:has()` sits in a `:where()`, so on two lines too a Page's own one class wins (Review 2 m2, #54103).
  assert.deepEqual(valuesOf(`${TONED}:where(:has(> .u-two))`, "border-radius"), ["12px"]);
  for (const [sels] of RULES) for (const x of sels) if (/\.u-row/.test(x)) assert.doesNotMatch(x.replace(/:where\((?:[^()]|\([^()]*\))*\)/g, ""), /:has\(/, x);
  // A plain row's own `border-bottom` would climb a radius at both ends (Review 1 P2, #53665).
  assert.deepEqual(valuesOf(".u-row", "border-radius"), []);
  assert.deepEqual(valuesOf(".u-row:where(:has(> .u-two))", "border-radius"), []);
  // Two lines have air over and under them.
  assert.deepEqual(valuesOf(".u-row:where(:has(> .u-two))", "padding-block"), ["6px"]);
  // A panel is soft too (Pill geometry: 12 to 16px).
  assert.deepEqual(tokenOf(":root", "--u-r"), ["12px"]);
});

const PRESSED = '.u-row:where(a, button, [role="button"], [role="option"], [tabindex])';
const CHOSEN = ['.u-row[data-on="true"]', '.u-dgrid tr[aria-selected="true"]'];
const at = (sel) => RULES.findIndex(([sels, body]) => sels.includes(sel) && /(?:^|;|\s)background:/.test(body));

test("the row chosen is one step up from its surface and keeps it under the pointer; focus shows on every row, over both", () => {
  for (const sel of [CHOSEN[0], `${CHOSEN[0]}:hover`]) assert.deepEqual(valuesOf(sel, "background"), ["var(--_surf)"], sel);
  assert.deepEqual(valuesOf(".u-row:where(a, button):hover", "background"), ["color-mix(in srgb, var(--_up) 60%, transparent)"]);
  // Every row that can take the focus says so, not an <a> and a <button> alone (m3).
  assert.deepEqual(valuesOf(`${PRESSED}:focus-visible`, "background"), ["var(--_lit)"]);
  assert.ok(at(`${PRESSED}:focus-visible`) > at(".u-row:where(a, button):hover"), "of one weight: focus is the later");
  // Chosen and in focus: as heavy as chosen and pointed at, and later, so it shows under the pointer. One tone for every
  // row, past --u-step in Dark, which is a chosen row's own on a panel there: the two are never one.
  assert.deepEqual(valuesOf(`${CHOSEN[0]}:focus-visible`, "background"), ["var(--_lit)"]);
  assert.ok(at(`${CHOSEN[0]}:focus-visible`) > at(`${CHOSEN[0]}:hover`));
  assert.deepEqual(tokenOf(":root", "--_lit"), ["color-mix(in srgb, var(--u-text) 6%, var(--u-step))"]);
  // In Light too it is past --u-step, the tone of the controls on a row, or a chosen row in focus would swallow them.
  assert.deepEqual(tokenOf('html[data-mode="light"]', "--_lit"), ["color-mix(in srgb, var(--u-text) 4%, var(--u-step))"]);
});

test("the row chosen is a surface: what stands on it steps again, so no control loses its shape there (m1)", () => {
  const said = (sel) => [tokenOf(sel, "--_surf"), tokenOf(sel, "--_up")];
  const onPanel = `:is(.u-panel, .u-kcol) :is(${CHOSEN.join(", ")}):not(.u-kcard *)`;
  for (const sel of CHOSEN) assert.deepEqual(said(sel), [["var(--u-panel)"], ["var(--_ctl)"]], sel);
  assert.deepEqual(said(onPanel), [["var(--_ctl)"], ["var(--u-panel)"]]);
  // In a Dark panel the row is --u-step itself: what is filled with that is cut back to the panel.
  assert.deepEqual(tokenOf(`${onPanel} > *`, "--u-step"), ["var(--_cut)"]);
  assert.deepEqual([tokenOf(":root", "--_cut"), tokenOf('html[data-mode="light"]', "--_cut")], [["var(--u-panel)"], ["var(--u-step)"]]);
  // Every fill that is the panel's tone at rest is a step on a panel and on a row chosen alike.
  // And on a row pointed at, a list's, a table's or a long table's, or a button there would recede as it is neared
  // (#57893 1); not once it has the focus too, whose own stronger tone they already stand off (#59099 m6). Each beside the panel in a `:where()`, so none weighs more than the panel's one class.
  const on = ':is(.u-panel, .u-row:where([data-on="true"], a:hover:not(:focus-visible), button:hover:not(:focus-visible)), .u-dgrid :where(tr[aria-selected="true"]), .u-table :where(tbody tr:hover:not(:focus-visible)), .u-vt-row:where(:hover:not(:focus-visible)))';
  // A field steps less under the pointer than a button, for its placeholder to read (#59099 P2-1).
  assert.deepEqual(valuesOf(`${on} :is(.u-input, .u-select):hover`, "background"), ["color-mix(in srgb, var(--u-text) var(--_hov-f), var(--u-step))"]);
  for (const sel of ['.u-chip[data-tone="outline"]', ":is(.u-input, .u-select)", '.u-btn:is(.soft, .line, .danger, [data-kind="soft"], [data-kind="line"], [data-kind="danger"])']) assert.deepEqual(valuesOf(`${on} ${sel}`, "background"), ["var(--u-step)"], sel);
});

test("tables, grids and long tables take a list row's tones, soft at the ends; a grid's chosen row has no stripe", () => {
  const tone = (sel) => valuesOf(sel, "--_tone");
  // A row's own ::before would be given a cell, and push every column along: the first cell draws the tone.
  for (const [sels] of RULES) for (const x of sels) assert.doesNotMatch(x, /\btr(?:[:[][^\s>]*)?::(?:before|after)/, x);
  for (const [row, by] of [[".u-table tbody tr", ".u-table tbody td:first-of-type"], [".u-vt-row", ".u-vt-row"]]) {
    assert.deepEqual(valuesOf(`${by}::before`, "border-radius"), ["12px"], row);
    assert.deepEqual(valuesOf(`${by}::before`, "background"), ["var(--_tone)"], row);
    for (const s of [":hover", ":focus-visible"]) assert.deepEqual(valuesOf(`${row}${s}`, "--_line"), ["transparent"], `${row}${s}`);
    assert.deepEqual(tone(row), ["transparent"], row);
    assert.deepEqual(tone(`${row}:hover`), ["var(--_row, color-mix(in srgb, var(--_up) 60%, var(--_surf)))"], row);
    assert.deepEqual(tone(`${row}:focus-visible`), ["var(--_lit)"], row);
  }
  assert.deepEqual(tone('.u-dgrid tbody tr[aria-selected="true"]'), ["var(--_surf)"]);
  assert.deepEqual(tone('.u-dgrid tbody tr[aria-selected="true"]:focus-visible'), ["var(--_lit)"]);
  for (const [sels, body] of RULES) if (sels.some((x) => /\.u-dgrid\b/.test(x))) assert.doesNotMatch(body, /border-inline-start/, sels.join(", "));
  // The head stands on what the table does, so on a panel it is no band of the ground.
  for (const sel of [".u-table th", ".u-vt-head"]) assert.ok(valuesOf(sel, "background").includes("var(--_surf)"), sel);
});

test("a list's and a table's words line up with the heading, straight on the page or a panel alone", () => {
  assert.deepEqual(valuesOf(".u-row", "padding"), ["0 var(--_in)"]);
  // A plain list alone: one with a class or a style of its own may be a card, or a box that scrolls (#57109 m1). The tone
  // reaches 8px, so on the 16px gutter it stops 8px from the page's edge (#57064).
  const plain = ':where(:is(.u-page, .u-page > .u-sec, .u-panel, .u-panel > .u-sec) > .u-list[class="u-list"]:not([style])) > .u-row';
  assert.deepEqual([valuesOf(plain, "margin-inline"), tokenOf(plain, "--_in")], [["calc(-1 * var(--_in))"], ["8px"]]);
  const straight = ".u-table:where(.u-page > *, .u-page > .u-sec > *)";
  assert.deepEqual([".u-table", straight].map((s) => [tokenOf(s, "--_out"), tokenOf(s, "--_pad")]), [[["0px"], ["12px"]], [["8px"], ["0px"]]]);
  // On a panel too, unless it has a class or a style of its own: it may have no padding to line up with.
  // An empty style is none: `style.display` set and cleared leaves one.
  const bare = '[class="u-panel"]:is(:not([style]), [style=""])';
  const held = `.u-table:where(${bare} > *, ${bare} > .u-sec > *)`;
  assert.deepEqual([tokenOf(held, "--_out"), tokenOf(held, "--_pad")], [["8px"], ["0px"]]);
  // The list itself keeps its box.
  assert.deepEqual([valuesOf(".u-list", "margin"), valuesOf(".u-list", "margin-inline")], [["0"], []]);
});

test("a control stands clear of its row's edges: under a finger the row grows round it, to a mouse a button is 28px", () => {
  const finger = ':where(html[data-pointer="coarse"], html[data-frame="phone"])';
  const holds = ":where(:has(.u-btn, .u-seg, .u-input, .u-select))";
  for (const sel of [`.u-row${holds}`, `.u-table td${holds}`]) assert.deepEqual(valuesOf(`${finger} ${sel}`, "padding-block"), ["4px"], sel);
  // Of one weight with the two-line row's 6px, and before it.
  const i = (sel) => RULES.findIndex(([sels]) => sels.includes(sel));
  assert.ok(i(`${finger} .u-row${holds}`) < i(".u-row:where(:has(> .u-two))"));
  // A button, a field and a switch's track, in a list's row, a table's and a long table's (#57911 2).
  const mouse = ':where(html[data-frame="desk"]:not([data-pointer="coarse"]) :is(.u-row, .u-table td, .u-vt-cell))';
  assert.deepEqual(valuesOf(`${mouse} .u-btn`, "min-height"), ["calc(var(--u-tap) - 4px)"]);
  assert.deepEqual(valuesOf(`${mouse} :is(.u-input, .u-select)`, "min-height"), ["calc(var(--u-tap) - 4px)"]);
  for (const c of CHOICES) assert.deepEqual(valuesOf(`${mouse} ${c}`, "min-height"), ["calc(var(--u-tap) - 8px)"], c);
  // Of one weight with what they shorten, so each comes after it.
  assert.ok(i(`${mouse} :is(.u-input, .u-select)`) > i(".u-input"));
  for (const c of CHOICES) assert.ok(i(`${mouse} ${c}`) > i(c), c);
  // A long table's rows are one height, read by its script as a plain number: a calc() there would read as none.
  const held = ':where(html[data-pointer="coarse"][data-frame="desk"]) .u-vt:where([data-held])';
  assert.deepEqual(valuesOf(held, "--u-row"), ["52px"]);
  // One with a switch: its 48px track and 4px over and under it, on a phone too, whose head keeps its own 52 (#59099 m2).
  const seg = `${finger} .u-vt:where([data-held="seg"])`;
  assert.deepEqual(valuesOf(seg, "--u-row"), ["56px"]);
  assert.ok(i(seg) > i(held), "of one weight: the taller is the later");
  assert.deepEqual([valuesOf(':where(html[data-frame="phone"] .u-vt[data-held="seg"]) > .u-vt-head', "height"), tokenOf('html[data-frame="phone"]', "--u-row")], [["52px"], ["52px"]]);
});

test("a table's last row hangs nothing under itself and has no line, as a list's", () => {
  assert.deepEqual(valuesOf(".u-table tbody tr:last-child td:first-of-type::before", "bottom"), ["0"]);
  assert.deepEqual(valuesOf(".u-vt-row:last-child::before", "bottom"), ["0"]);
  // The last of the last group: a line between two groups of rows stays.
  for (const sel of [".u-table tbody:last-child > tr:last-child", ".u-vt-row:last-child"]) assert.deepEqual(valuesOf(sel, "--_line"), ["transparent"], sel);
});

test("on a board a switch keeps its own width and a card is as soft as its column", () => {
  assert.deepEqual(valuesOf(":where(.u-page, .u-sec, .u-kcol) > .u-seg", "align-self"), ["flex-start"]);
  assert.deepEqual([valuesOf(".u-kcard", "border-radius"), valuesOf(".u-kcol", "border-radius")], [["var(--u-r)"], ["var(--u-r)"]]);
});

test("a list's hairline is inset and never a row's edge", () => {
  for (const [sels, body] of RULES) if (sels.some((x) => /\.u-row\b/.test(x))) assert.doesNotMatch(body, /(?:^|;|\s)border(?:-top|-bottom)?:\s*1px/, sels.join(", "));
  const hair = RULES.find(([sels]) => sels.includes(".u-list > .u-row + .u-row::before"));
  assert.ok(hair, "a list's hairline is drawn by the row after it");
  assert.match(hair[1], /inset-inline:\s*var\(--_in\);/);
  assert.match(hair[1], /height:\s*1px;/);
  assert.match(hair[1], /background:\s*var\(--_hair\);/);
});

test("a switch too wide for the page has no bar in its track; a choice is a finger wide, and never under its words", () => {
  assert.deepEqual([valuesOf(".u-seg", "overflow-x"), valuesOf(".u-seg", "scrollbar-width")], [["auto"], ["none"]]);
  for (const c of CHOICES) {
    assert.deepEqual(valuesOf(c, "min-width"), ["var(--u-tap)"], c);
    // A min-width takes the place of the words' own: without this a full track would squeeze its choices, not scroll.
    assert.deepEqual(valuesOf(c, "flex-shrink"), ["0"], c);
  }
});

test("the line over a row that takes a tone stands aside, a table's and a long table's (#57893 2)", () => {
  assert.deepEqual(valuesOf('.u-table tbody tr:has(+ :is(tr:hover, tr:focus-visible, .u-dgrid tr[aria-selected="true"]))', "--_line"), ["transparent"]);
  assert.deepEqual(valuesOf(".u-vt-row:has(+ .u-vt-row:is(:hover, :focus-visible))", "--_line"), ["transparent"]);
});

test("in a panel what stands on a row pointed at goes past that row's tone in Dark; a row in focus or chosen keeps its own", () => {
  const over = ':is(.u-panel, .u-kcol) :is(.u-row:where(a, button), .u-table tbody tr, .u-vt-row):hover:not(:focus-visible, [data-on="true"], [aria-selected="true"], .u-kcard *) > *';
  assert.deepEqual(tokenOf(over, "--u-step"), ["var(--_over)"]);
  // A fault's ink is lifted with the tone under it, or a danger button there would read at 4.24.
  assert.deepEqual(tokenOf(over, "--u-fault"), ["var(--_over-fault)"]);
  assert.deepEqual([tokenOf(":root", "--_over-fault"), tokenOf('html[data-mode="light"]', "--_over-fault")], [["color-mix(in srgb, var(--u-fault) 80%, var(--u-text))"], ["var(--u-fault)"]]);
  assert.deepEqual([tokenOf(":root", "--_over"), tokenOf('html[data-mode="light"]', "--_over")], [["color-mix(in srgb, var(--u-text) 4%, var(--u-step))"], ["var(--u-step)"]]);
});

test("a quiet button that starts a line has its words on the text's edge, its tone 8px past them, where the kit knows it leads", () => {
  const rule = RULES.find(([sels]) => sels.length === 1 && sels[0].startsWith('.u-btn:where(.quiet, [data-kind="quiet"]):where('));
  assert.ok(rule);
  assert.match(rule[1], /margin-inline-start:\s*-8px;/);
  // 7px and the button's own 1px edge: the same at both ends, so the pill stays a pill.
  assert.match(rule[1], /padding-inline:\s*7px;/);
  assert.match(rule[1], /min-width:\s*var\(--u-tap\);/);
  // One shorter than a finger's width starts there too, not in the middle of it (#59099 m7).
  assert.match(rule[1], /justify-content:\s*flex-start;/);
  // One class's weight, as `.u-btn` itself, so a Page's own padding still wins.
  assert.doesNotMatch(rule[0][0].replace(/:where\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\)/g, ""), /[ :[]/);
  // Each place said whole: `A > :is(B > *)` would ask one element to be both A and B, and match nothing.
  const straight = ":is(.u-page, .u-page > .u-sec, .u-panel, .u-panel > .u-sec)";
  for (const at of [".u-insp-acts > :first-child", ".u-split > .u-split-back", `${straight} > .u-empty > *`]) assert.ok(rule[0][0].includes(at), at);
  // Never by its place in a Page's own row: bare words before it are no element, so it would be pulled onto them (#59099 P2-2).
  assert.doesNotMatch(rule[0][0], /\bdiv\b/);
});

test("a split pane's detail stands 24px clear of the seam, unless a Page says otherwise; not where the panes stack", () => {
  // Less what one wrapper of the Page's own pads already, as the script says (--_lead, #59099 m9, #67664 P2-2).
  const sel = ':where(html:not([data-frame="phone"]) .u-split:not([data-stack]) > .u-split-detail)';
  assert.deepEqual(valuesOf(sel, "padding-inline-start"), ["var(--_lead, 24px)"]);
  // And the list 12px on its side, or a chosen row's tone and the head's line would end on the seam (#59074 2).
  assert.deepEqual(valuesOf(sel.replace("-detail", "-list"), "padding-inline-end"), ["12px"]);
});

test("a grid's or a long table's own element keeps its tone in once it has a class or a style: it may be the box that scrolls", () => {
  const plain = (c) => `:where(:is(.u-page, .u-page > .u-sec) > [class="${c}"]:where(:not([style]), [style=""]))`;
  assert.deepEqual(tokenOf(`.u-dgrid-wrap${plain("u-dgrid-wrap")} > .u-table`, "--_out"), ["8px"]);
  assert.deepEqual(tokenOf(`.u-vt${plain("u-vt")}`, "--_out"), ["8px"]);
});

test("a fault's ink is lifted on a red button pointed at or in focus, on the page and a panel, in Dark and Light (#59099 P2-1)", () => {
  for (const sel of [".u-btn.danger:hover", '.u-btn:is(.danger, [data-kind="danger"]):focus-visible']) assert.deepEqual(valuesOf(sel, "color"), ["var(--_fault-hov)"], sel);
  assert.deepEqual([tokenOf(":root", "--_fault-hov"), tokenOf('html[data-mode="light"]', "--_fault-hov")], [["color-mix(in srgb, var(--u-fault) 60%, var(--u-text))"], ["color-mix(in srgb, var(--u-fault) 80%, var(--u-text))"]]);
  // The system's own in High Contrast, disabled or not.
  const forced = KIT.match(/@media \(forced-colors: active\) \{[\s\S]*?\n\}/g).join("\n");
  assert.match(forced, /--_fault-hov: ButtonText;/);
  assert.match(forced, /--_fault-hov: GrayText;/);
});

test("in High Contrast a row in a panel hands its buttons none of the app's tones (#59099 m4)", () => {
  const none = KIT.match(/@media \(forced-colors: none\) \{[\s\S]*?\n\}/g).join("\n");
  for (const t of ["--_cut", "--_over", "--_over-fault"]) {
    assert.ok(none.includes(`var(${t})`), t);
    assert.ok(!KIT.replace(none, "").includes(`var(${t})`), `${t} elsewhere`);
  }
});

test("a switch's end fades while there is more past it: at the end marked alone, mirrored right to left, never in High Contrast", () => {
  const both = ".u-seg:is([data-more], [data-scrolled])";
  assert.match(valuesOf(both, "mask-image")[0], /^linear-gradient\(to right, transparent, black var\(--_fade-l\)/);
  // By the control's own direction, which the script says, never by a parent's (#60664 n5).
  const rtl = ".u-seg[data-rtl]:is([data-more], [data-scrolled])";
  assert.match(valuesOf(rtl, "mask-image")[0], /^linear-gradient\(to left/);
  for (const [sels] of RULES) for (const x of sels) if (/\.u-seg/.test(x)) assert.doesNotMatch(x, /\[dir=/, x);
  // As the app's own strips (deliverables.css `[data-strip]`).
  assert.deepEqual([tokenOf(".u-seg[data-more]", "--_fade-r"), tokenOf(".u-seg[data-scrolled]", "--_fade-l")], [["32px"], ["24px"]]);
  assert.deepEqual(valuesOf(".u-seg", "mask-image"), [], "one that fits has no mask");
  // Both ways of writing: the mirrored fade's selector weighs more, so High Contrast names it too (#60664 n3).
  const off = KIT.match(/@media \(forced-colors: active\) \{[\s\S]*?\n\}/g).flatMap((b) => [...b.slice(b.indexOf("{") + 1).matchAll(/([^{}]+)\{([^{}]*)\}/g)]).filter((m) => /(?:^|\s)mask-image: none;/.test(m[2]) && /-webkit-mask-image: none;/.test(m[2])).flatMap((m) => parts(m[1]));
  assert.deepEqual(off, [both, rtl]);
});

test("on a row pointed at a switch's track is the step a soft button is there, and no Page's own class loses to it (#59099 m5)", () => {
  const sel = ':where(:is(.u-row:where(a, button), .u-table tbody tr, .u-vt-row):hover:not(:focus-visible, [data-on="true"], [aria-selected="true"])) .u-seg';
  assert.deepEqual(valuesOf(sel, "background"), ["var(--_seg, var(--u-step))"]);
  // Of the one weight `.u-seg` has, and after it.
  const i = (s) => RULES.findIndex(([sels]) => sels.includes(s));
  assert.ok(i(sel) > i(".u-seg"));
});

test("in Light, a panel's table that holds a switch steps its row down and leaves the switch its tones at rest (#67707 1)", () => {
  const sel = 'html[data-mode="light"] :is(.u-panel, .u-kcol) :is(.u-table, .u-vt):not(.u-kcard *):has(.u-seg)';
  const said = (name) => tokenOf(sel, name);
  assert.deepEqual(said("--_row"), ["color-mix(in srgb, var(--u-step) 50%, var(--_surf))"]);
  assert.deepEqual(said("--_over"), ["color-mix(in srgb, var(--u-text) 3%, var(--u-step))"]);
  assert.deepEqual([said("--_over-f"), said("--_seg")], [["1%"], ["var(--_up)"]]);
  // Said there alone: every other table, and Dark, reads what follows the comma.
  for (const t of ["_row", "_over-f", "_seg"]) assert.equal(KIT.match(new RegExp(`--${t}:`, "g")).length, 1, t);
});

test("a split pane's Back is a chevron and where it goes, at the page's own 16px; it turns round right to left (#67707 2)", () => {
  const mark = ".u-split > .u-split-back::before";
  assert.deepEqual([valuesOf(mark, "width"), valuesOf(mark, "height"), valuesOf(mark, "transform")], [["7px"], ["7px"], ["rotate(135deg)"]]);
  assert.deepEqual(valuesOf(".u-split > .u-split-back:is([dir=rtl] *)::before", "transform"), ["rotate(-45deg)"]);
  for (const [sels, body] of RULES) if (sels.some((x) => /\.u-split-back$/.test(x))) assert.doesNotMatch(body, /margin-block/, sels.join(", "));
});
