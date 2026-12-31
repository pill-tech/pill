// No focus outlines anywhere (owner, 2026-12-15: "Native apps do not get focus outlines"; waves/active #14745). Read as
// source, so it runs on every PR with the web lane's unit tests: no-focus-outline.css loads last and takes every ring
// off, the one on the focused element and each one a sheet draws on another element (a wrapper, the face beside a hidden
// input, a keyboard-only or highlighted item), named one by one so a state outline stays; no sheet draws a focus ring as
// a box-shadow, but in Windows' High Contrast the Turn Scrubber's, the Deliverables and files drawer's filter pills' and
// that drawer's search field's; a Page's frame (kit.css), the desktop's startup page, diffs' shadow root and the Android
// WebView draw none either. The one exception is Windows' High Contrast (owner, ask_01MAMN0HWXV0DAPARJQZ78S5Q1), where
// the keyboard's place is shown: every such rule is inside `@media (forced-colors: active)`, for `:focus-visible` alone.
// The same rules in the page, focused for real, are no-focus-outline.test.mjs and high-contrast-forced-colors.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const PILL = resolve(HERE, "../../..");
const J = JSON.stringify;
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const files = (dir, ext) => readdirSync(dir).flatMap((n) => { const p = join(dir, n); return statSync(p).isDirectory() ? files(p, ext) : p.endsWith(ext) ? [p] : []; });
const noComments = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const OFF = "design/no-focus-outline.css";
/** More of its High Contrast rings, on what no first screen draws: right after it (chunks.ts), and held to all it is. */
const MORE = "design/high-contrast-rings-later.css";

/** A selector list split at its top-level commas. */
function splitTop(list) {
  const out = [];
  let depth = 0, cur = "";
  for (const ch of list) {
    if (ch === "(" || ch === "[") depth++;
    else if (ch === ")" || ch === "]") depth--;
    if (ch === "," && depth === 0) (out.push(cur.trim()), (cur = ""));
    else cur += ch;
  }
  if (cur.trim()) out.push(cur.trim());
  return out;
}

/** The selector's subject: its last compound, past any combinator outside brackets. */
function subject(sel) {
  let depth = 0, last = 0;
  for (let i = 0; i < sel.length; i++) {
    const ch = sel[i];
    if (ch === "(" || ch === "[") depth++;
    else if (ch === ")" || ch === "]") depth--;
    else if (depth === 0 && " >+~".includes(ch)) last = i + 1;
  }
  return sel.slice(last);
}
const outsideBrackets = (s) => { let out = "", d = 0; for (const ch of s) { if (ch === "(" || ch === "[") d++; else if (ch === ")" || ch === "]") { d--; continue; } if (!d) out += ch; } return out; };
/** A rule held to a screen's root (tools/boards.py `hold`) without its root: `:where(.s10e) .x`, `.x:where(.s10e)` and
 *  `.a:where(.s10e) .x` less the root, and a long chain said of its subject, `:where(.s10e) b:is(.a i+:where(b))`, as `.a i+b`. */
const unheld = (s) => {
  const bare = s.replace(/:where\((?:\.s\d+[a-z]|\.th \.ask)\) ?/, "");
  const m = bare === s ? null : /^(\S*?):is\((.*[\s>+~]):where\([^()]*\)\)$/.exec(bare);
  return m ? m[2] + m[1] : bare;
};
/** One way to write a selector, to compare two: the scope's `:where(…)` dropped, combinators spaced alike. */
const norm = (s) => unheld(s).replace(/:where\((?:[^()]|\([^()]*\))*\)$/, "").replace(/\s*([>+~])\s*/g, " $1 ").replace(/\s+/g, " ").trim();

/**
 * Every declaration a sheet holds, each with its full selectors (nesting resolved) and its at-rules. A block's last
 * declaration counts though no `;` ends it (most of the app's blocks are written so); `;`, `{` and `}` inside a string
 * or brackets (a data URL, `content: "{"`) are only text.
 */
function declarations(css) {
  const src = noComments(css);
  const out = [];
  const stack = [];
  let buf = "", quote = "", depth = 0, escaped = false;
  const flush = () => {
    const m = /^\s*(-?[A-Za-z][-\w]*)\s*:([\s\S]*)$/.exec(buf);
    buf = "";
    if (!m) return;
    let sels = [""];
    for (const pre of stack.filter((p) => !p.startsWith("@"))) {
      const parts = splitTop(pre);
      sels = sels.flatMap((p) => parts.map((c) => (c.includes("&") ? c.replaceAll("&", p || ":scope") : p ? `${p} ${c}` : c)));
    }
    out.push({ prop: m[1].toLowerCase(), value: m[2].replace(/\s+/g, " ").trim(), sels, ats: stack.filter((p) => p.startsWith("@")) });
  };
  for (const ch of src) {
    if (escaped) (buf += ch), (escaped = false);
    else if (ch === "\\") (buf += ch), (escaped = true);
    else if (quote) (buf += ch), ch === quote && (quote = "");
    else if (ch === '"' || ch === "'") (buf += ch), (quote = ch);
    else if (ch === "(" || ch === "[") (buf += ch), depth++;
    else if (ch === ")" || ch === "]") (buf += ch), (depth = Math.max(0, depth - 1));
    else if (depth) buf += ch;
    else if (ch === "{") (stack.push(buf.replace(/\s+/g, " ").trim()), (buf = ""));
    else if (ch === "}") (flush(), stack.pop());
    else if (ch === ";") flush();
    else buf += ch;
  }
  // Read whole: a block, a bracket or a string left open would have hidden every declaration after it.
  assert.ok(!stack.length && !depth && !quote, `a sheet read whole, every block, bracket and string closed: ${J({ open: stack.length, depth, quote })}`);
  return out;
}
const zero = (value) => /^(0|0px|none)(\s*!important)?$/i.test(value);
/** Every outline a sheet draws (a width that shows), each with its full selectors and at-rules. */
const outlines = (css) => declarations(css).filter((d) => /^outline(-width|-style)?$/.test(d.prop) && !zero(d.value));

const FOCUS = /:focus|data-kbd|\[data-highlighted\]|data-modality=keyboard/;
/** Whether a ring is on the focused element itself (its subject is :focus / :focus-visible, or their ::before / ::after). */
const onFocused = (sel) => /:focus(-visible)?(?![-\w])/.test(outsideBrackets(subject(sel))) && !/::(?!before|after)/.test(subject(sel));

/** Whether a declaration is High Contrast's alone. */
const inHC = (d) => d.ats.some((a) => /^@media \(forced-colors: active\)/.test(a));

/** The composers' boxes, named three times for its weight. */
const BOX = Array(3).fill(":is(.comp,.iac-field)").join("");

const SHEETS = files(SRC, ".css").map((f) => [relative(SRC, f), readFileSync(f, "utf8")]);
const TSX = files(SRC, ".tsx").map((f) => readFileSync(f, "utf8"));

test("no-focus-outline.css loads last and takes the focused element's ring off, with `!important`, and the tap flash", () => {
  const main = source("main.tsx");
  const imports = [...main.matchAll(/^import "\.\/design\/([^"]+\.css)";/gm)].map((m) => m[1]);
  assert.equal(imports.at(-1), "no-focus-outline.css", "imported after every other design sheet");
  assert.ok(main.indexOf('import "./design/no-focus-outline.css"') < main.indexOf('import { App, firstScreen, frameReady, screensReady } from "./App"'), "before the app (and its components' sheets) loads");
  const off = noComments(source(OFF));
  assert.match(off, /html\{-webkit-tap-highlight-color:transparent\}/);
  assert.match(off, /:focus,\s*:focus-visible,\s*:focus::before,\s*:focus::after,\s*:focus-visible::before,\s*:focus-visible::after\{outline:none !important\}/);
  // The keyboard's own state (main.tsx) stays: the entity hover cards read it.
  assert.match(main, /document\.documentElement\.dataset\.kbd = "1"/);
});

test("every ring a sheet draws off the focused element is named in no-focus-outline.css; never a blanket :has(:focus)", () => {
  const off = noComments(source(OFF));
  const named = new Set();
  for (const m of off.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (!/outline:none !important/.test(m[2])) continue;
    for (const s of splitTop(m[1].trim())) named.add(norm(s));
  }
  const missing = [];
  let found = 0;
  for (const [sheet, css] of SHEETS) {
    if (sheet === OFF || sheet === MORE || sheet === "sidebar-pages/kit.css") continue;
    for (const r of outlines(css)) {
      for (const sel of r.sels) {
        if (!FOCUS.test(sel) || onFocused(sel)) continue;
        found++;
        if (!named.has(norm(sel))) missing.push(`${sheet}: ${sel} { outline: ${r.value} }`);
      }
    }
  }
  assert.ok(found > 0, `the scan finds the wrappers' and the faces' rings (${found})`);
  assert.deepEqual(missing, [], "a ring drawn off the focused element that no-focus-outline.css does not take off");
  for (const s of named) {
    assert.ok(!/^(\*|:where\(\*\))?:has\(/.test(s) && !/^(\*|:where\(\*\))?:focus-within$/.test(s), `a blanket rule takes state outlines off too: ${s}`);
  }
});

test("a rule held to a screen is compared without its root, and only its root", () => {
  for (const [held, plain] of [
    [":where(.s10h) .pgh>.pf:focus-within", ".pgh > .pf:focus-within"],
    [".pgh:where(.s10h)>.pf:focus-within", ".pgh > .pf:focus-within"],
    [".fld:focus-within:where(.th .ask)", ".fld:focus-within"],
    [":where(.th .ask) span:is(.md input:focus-visible+:where(span))", ".md input:focus-visible + span"],
    [":where(.x) .fld:focus-within", ":where(.x) .fld:focus-within"],
    ["span:is(.md input:focus-visible+:where(span))", "span:is(.md input:focus-visible + :where(span))"],
  ]) assert.equal(norm(held), plain, held);
});

test("the sheet reader finds a block's last declaration with no `;`, nested rules, and nothing inside strings", () => {
  const sels = (css) => outlines(css).flatMap((r) => r.sels);
  assert.deepEqual(sels(".x:has(input:focus-visible){outline:2px solid var(--text)}"), [".x:has(input:focus-visible)"], "the last declaration, no `;`");
  assert.deepEqual(sels(".w:focus-within{border-radius:8px;outline:2px solid var(--text)}"), [".w:focus-within"]);
  assert.deepEqual(sels(".a{color:red;&:focus-visible{outline:1px solid}}"), [".a:focus-visible"], "a nested rule");
  assert.deepEqual(sels("@scope (.bd) to (.th) {.op:has(:focus-visible){outline:2px solid var(--text)}}"), [".op:has(:focus-visible)"], "in an at-rule");
  assert.deepEqual(sels(`.u{background:url("data:image/svg+xml;a{b}");outline:0}.v:focus{outline:2px solid}`), [".v:focus"], "a data URL's `;` and braces are text");
  assert.deepEqual(sels(".z:focus-visible{outline:none}.y{outline:0 !important}"), [], "a ring taken off is none");
  assert.deepEqual(declarations(".b:focus{box-shadow:0 0 0 2px red}").map((d) => [d.prop, d.value]), [["box-shadow", "0 0 0 2px red"]]);
  assert.deepEqual(sels(`.e{content:"\\"}";outline:0}.f:focus-visible{outline:2px solid}`), [".f:focus-visible"], "an escaped quote stays in its string");
  assert.throws(() => declarations(".open{outline:2px solid"), /read whole/, "an unclosed block is said, never read past");
});

/**
 * The focus rings a sheet may draw: in Windows' High Contrast, whose colours flatten the fill that says the focus
 * everywhere else, the Turn Scrubber's (its capsule and its Outline) and those of the Deliverables and files drawer's
 * filter pills and search field (`.te-assets .te-q`), all in the one sheet, inside the shape and in the system's colours
 * alone (waves/active #64843). Dark and Light draw none.
 */
const SYSTEM_RING = /^inset 0 0 0 \d+px (?:Canvas|CanvasText|ButtonText|ButtonBorder|Highlight|HighlightText)$/;
const highContrastRing = (sheet, d) =>
  sheet === "thread/thread-ergonomics.css" && d.ats.some((at) => /^@media \(forced-colors: ?active\)$/.test(at)) && d.value.split(/\s*,\s*/).every((ring) => SYSTEM_RING.test(ring));

test("the High Contrast focus rings allowed are the Turn Scrubber's and the Deliverables and files drawer's filter pills' and search field's: there, inset, in the system's colours", () => {
  const ok = (css, sheet = "thread/thread-ergonomics.css") => declarations(css).every((d) => highContrastRing(sheet, d));
  const hc = (value) => `@media (forced-colors:active){.a:focus-visible::before{box-shadow:${value}}}`;
  assert.ok(ok(hc("inset 0 0 0 2px Highlight")));
  assert.ok(ok(hc("inset 0 0 0 2px CanvasText,inset 0 0 0 3px Canvas")), "two tones, round a filled mark");
  assert.ok(ok(hc("inset 0 0 0 2px Highlight,inset 0 0 0 4px HighlightText")), "inside a fill, in its ink");
  assert.ok(!ok(".a:focus-visible{box-shadow:inset 0 0 0 2px Highlight}"), "never in Dark or Light");
  assert.ok(!ok("@media (pointer:coarse){.a:focus-visible{box-shadow:inset 0 0 0 2px Highlight}}"), "nor in another query");
  assert.ok(!ok("@media not (forced-colors:active){.a:focus-visible{box-shadow:inset 0 0 0 2px Highlight}}"), "nor its opposite");
  assert.ok(!ok(hc("inset 0 0 0 2px Highlight"), "design/unified.css"), "nor another sheet");
  for (const v of ["0 0 0 2px Highlight", "inset 0 0 0 2px #fff", "inset 0 0 0 2px var(--u-text)", "inset 0 0 0 2px rgb(0 0 0)", "inset 0 0 4px 2px Highlight", "inset 0 0 0 2px Canvas,0 0 0 3px Canvas", "inset 0 0 0 2px Highlight !important"]) assert.ok(!ok(hc(v)), v);
});

test("High Contrast: an icon button's own focus ring is its shared line's, which hides any other shadow on it", () => {
  // forms.css draws that line `!important`, clear at rest: a ring said as a box-shadow on the same button is never seen.
  const named = new Set(TSX.flatMap((src) => [...src.matchAll(/\bclass="(?:u-)?ib ([^"]+)"/g)].flatMap((m) => m[1].split(" "))));
  assert.ok(named.has("te-x") && named.size > 20, `the icon buttons' own classes are read: ${named.size}`);
  const hidden = (sheet, css) => declarations(css).filter((d) => d.prop === "box-shadow" && !zero(d.value) && d.ats.some((a) => /^@media \(forced-colors: ?active\)/.test(a)))
    .flatMap((d) => d.sels.filter((s) => FOCUS.test(s) && !/::/.test(s) && [...s.split(/[\s>+~]+/).at(-1).matchAll(/\.([\w-]+)/g)].some(([, c]) => named.has(c))).map((s) => `${sheet}: ${s}`));
  assert.deepEqual(hidden("x", "@media (forced-colors: active){.a .te-x:focus-visible{box-shadow:inset 0 0 0 2px CanvasText}.a .te-x:focus-visible::before,.te-x .b:focus-visible{box-shadow:inset 0 0 0 2px CanvasText}}"), ["x: .a .te-x:focus-visible"]);
  assert.deepEqual(SHEETS.flatMap(([sheet, css]) => hidden(sheet, css)), []);
});

test("guards the override relies on: no other `!important` focus ring, no @layer, no box-shadow focus ring", () => {
  const important = [], layers = [], shadows = [];
  for (const [sheet, css] of SHEETS) {
    // The card kit's sheet is on no page of the app's: it is built into the hub, for a mini-app's own page in its frame
    // (tools/gen-card-kit.mjs), whose sheet is to win over it. Its rings are card-kit.test.mjs's.
    if (/@layer\b/.test(noComments(css)) && sheet !== "cards2/kit/kit.css") layers.push(sheet);
    if (sheet === OFF || sheet === MORE) continue;
    for (const d of declarations(css)) {
      const focused = d.sels.filter((s) => FOCUS.test(s));
      if (!focused.length) continue;
      // A ring on the focused element is taken off by the global rule at (0,1,0) only while it is not `!important`
      // too: `.x:focus-visible{outline:2px … !important}` at (0,2,0) would win.
      if (/^outline(-width|-style)?$/.test(d.prop) && !zero(d.value) && /!important/i.test(d.value) && !(sheet === "sidebar-pages/kit.css" && inHC(d))) important.push(`${sheet}: ${focused[0]} { ${d.prop}: ${d.value} }`);
      // A ring drawn as a shadow is no outline, so nothing takes it off: none, but the autofill's repaint (a fill) and
      // the Turn Scrubber's and the drawer's filter pills' and search field's in High Contrast (`highContrastRing`).
      if (d.prop === "box-shadow" && !zero(d.value) && !(sheet === "design/forms.css" && focused.every((s) => /autofill/.test(s))) && !highContrastRing(sheet, d)) shadows.push(`${sheet}: ${focused[0]} { box-shadow: ${d.value} }`);
    }
  }
  assert.ok(SHEETS.length > 50, `every sheet read: ${SHEETS.length}`);
  assert.deepEqual(important, [], "a focus ring made `!important` outweighs no-focus-outline.css");
  assert.deepEqual(layers, [], "@layer: a layered `!important` beats the unlayered one no-focus-outline.css relies on");
  assert.deepEqual(shadows, [], "a focus ring drawn as a box-shadow");
});

test("state outlines stay: none is named in no-focus-outline.css, and the ones on focusable elements are kept while focused", () => {
  const off = noComments(source(OFF));
  const offRules = [...off.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ sels: splitTop(m[1].trim()).map(norm), body: m[2] }));
  const taken = offRules.filter((r) => /outline:none/.test(r.body)).flatMap((r) => r.sels);
  for (const state of [".dlv-grid td.is-noted", ".dlv-marker.is-draft", ".dlv-marker.is-selected", ".dlv-note.is-selected", ".uzr .heat i[data-today]", ".uu-day[data-today]", ".uu-day[data-on]", ".s10m .ab-row.flash", ".shot .dup", ".lga.cur", ":is(.pdr,.pwz) .popt.on", ".pc.sel"]) {
    assert.ok(!taken.some((s) => s.startsWith(norm(state))), `${state}'s outline is left alone`);
  }
  // The page history's picked version, marked in forced colors by its outline alone (asks-pages.css), keeps it focused.
  assert.match(noComments(source("design/asks-pages.css")), /\.pgr-vs button\.on\{outline:1px solid CanvasText\}/);
  assert.match(off, /@media \(forced-colors: active\)\{\s*\.pgr-vs button\.on:is\(:focus,:focus-visible\)\{outline:1px solid CanvasText !important\}\s*\}/);
  // The deliverables' cells and markers take the focus: their state outline is put back for that case, as drawn.
  const kept = Object.fromEntries(offRules.filter((r) => /outline:[^n]/.test(r.body)).flatMap((r) => r.sels.map((s) => [s, r.body.replace(/\s*!important/, "")])));
  const dlv = noComments(source("deliverables/deliverables.css"));
  // A picked cell has no outline: the selection's ring is an element of its own in the cell (`.dlv-sel`, sheets-parity.css).
  assert.doesNotMatch(/\.dlv-grid td\[aria-selected=true\]\{([^}]*)\}/.exec(dlv)?.[1] ?? "outline", /outline/);
  for (const sel of [".dlv-grid td.is-noted", ".dlv-marker.is-draft", ".dlv-marker.is-selected"]) {
    const own = new RegExp(`${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{[^}]*?(outline:[^;}]+)`).exec(dlv)?.[1];
    assert.ok(own, `deliverables.css draws ${sel}`);
    assert.equal(kept[`${sel}:is(:focus,:focus-visible)`], own, `${sel} keeps its outline focused`);
  }
  // A slide's text box is only ever drawn with the focus in it: its frame is that cell's, kept the same way.
  const deck = /\.dlv-od-edit\{[^}]*?(outline:[^;}]+)/.exec(noComments(source("deliverables/office/css/deck.css")))?.[1];
  assert.ok(deck, "deck.css draws the text box's frame");
  assert.equal(kept[".dlv-od-edit:is(:focus,:focus-visible)"], deck, "and it stays while it is typed in");
});

test("High Contrast alone shows the keyboard's place: `:focus-visible` only, in the system's colours, never on what only holds the focus", () => {
  // The state outlines put back while focused, High Contrast or not: a state's, not the keyboard's.
  const STATE = /^\.(dlv-grid|dlv-marker|dlv-od-edit|dla-md-body|pgr-vs)\b/;
  for (const sheet of [OFF, MORE, "sidebar-pages/kit.css"]) {
    const all = declarations(source(sheet)).filter((d) => /^outline/.test(d.prop) && d.sels.some((s) => FOCUS.test(s) && !STATE.test(s)));
    const drawn = all.filter((d) => d.prop !== "outline-offset" && !zero(d.value));
    assert.deepEqual(drawn.filter((d) => !inHC(d)).map((d) => `${d.sels[0]} { ${d.prop}: ${d.value} }`), [], `${sheet}: no ring outside High Contrast`);
    // A View's field has no ring: its border and this line inside it are its 2px of the selection's colour (the kit draws no shadow).
    // So have a message box, the Vault password's field and the note an ask is dismissed with, whose line drawn as a shadow would opt all in it out of the forced colours.
    const line = drawn.filter((d) => inHC(d) && /^[12]px solid Highlight !important$/.test(d.value));
    assert.deepEqual(line.flatMap((d) => d.sels), { [OFF]: [`${BOX}:has(:is(textarea,input:not([type="file"]),.rte):focus-visible)`, ".vpf-box:has(>.vpf-in:focus-visible)"], [MORE]: [".akd-r:not([data-drag]):has(.akd-n:focus-visible)"] }[sheet] ?? [":is(.u-input, .u-select):focus-visible"], sheet);
    const rings = drawn.filter((d) => inHC(d) && !line.includes(d));
    assert.ok(rings.length >= 2, `${sheet}: its rings are read (${rings.length})`);
    for (const d of rings) {
      assert.match(d.value, d.prop === "outline-color" ? /^HighlightText !important$/ : /^2px solid (?:CanvasText|HighlightText) !important$/, `${sheet}: ${d.sels[0]}`);
      for (const s of d.sels) {
        // A press by a mouse or a finger is `:focus` alone: never a ring for it.
        assert.match(s, /:focus-visible/, `${sheet}: ${s}`);
        assert.doesNotMatch(s, /:focus(?!-visible)/, `${sheet}: ${s}`);
        // A sheet, a dialog, a menu, a list or a panel that takes the focus itself.
        assert.doesNotMatch(s, /dialog|"menu"|listbox|tabindex|\.u-sheet(?![\w-])|\.u-sheet-in|\.u-menu(?![\w-])|\.u-mp(?![\w-])|\.upop|^\*?:focus-visible/, `${sheet}: ${s}`);
      }
    }
    // Every declaration there is a keyboard's: a focus that shows, or the item a list's keyboard is on.
    for (const d of declarations(source(sheet)).filter((x) => inHC(x) && x.sels.some((s) => FOCUS.test(s) && !STATE.test(s)))) for (const s of d.sels) assert.match(s, /:focus-visible|data-kbd|data-modality="keyboard"|\.u-mp-kb|^\.ainp\.atime:focus-within$|^(?:\.ntp-o\.on|\.sp-opt\[aria-selected="true"\]|\.fx-g-hit\[aria-selected="true"\]|\.srw \.rr\[aria-selected="true"\]|\.mnp \.mni\[data-highlighted\])$/, `${sheet}: ${s}`);
  }
  // A message box has a field's edge at rest too, heavier than each rule that takes a composer's ring off.
  const box = declarations(source(OFF)).filter((d) => inHC(d) && d.sels.join() === BOX);
  assert.deepEqual(box.map((d) => [d.prop, d.value]), [["outline", "1px solid ButtonBorder !important"], ["outline-offset", "-1px !important"]]);
  // And the note an ask is dismissed with, but while a file is dragged over it.
  assert.deepEqual(declarations(source(MORE)).filter((d) => inHC(d) && d.sels.join() === ".akd-r:not([data-drag])").map((d) => [d.prop, d.value]), [["outline", "1px solid ButtonBorder !important"], ["outline-offset", "-1px !important"]]);
  // A field shows it by its own line, 2px of the selection's colour inside its fill: nothing moves, and no ring.
  const lines = [OFF, MORE].flatMap((f) => declarations(source(f))).filter((d) => inHC(d) && d.prop === "box-shadow" && !zero(d.value));
  assert.deepEqual([...new Set(lines.map((d) => d.value))], ["inset 0 0 0 2px Highlight !important"]);
  const has = lines.flatMap((d) => d.sels);
  for (const s of [":is(.aki-in,.ainp,.onb-in):focus-visible", ".sel.pd-sel>select:focus-visible", ".us-step:has(>.us-step-n:focus-visible)", ".lnnum:has(>.u-input:focus-visible)", ".um-secret-box:has(.um-secret-in:focus-visible)", ".nst.nst:has(input:focus-visible)", ".u-search:has(>.u-search-in:focus-visible)"]) assert.ok(has.includes(s), s);
});

test("the inline rename's field is a tone-stepped capsule with no line round it, never an outline; the title's hover ground is that capsule", () => {
  const css = noComments(source("design/inline-rename.css"));
  assert.doesNotMatch(css, /outline/, "no outline in inline-rename.css");
  assert.doesNotMatch(css, /box-shadow/, "nor a ring drawn as a shadow");
  assert.match(css, /li\.trw>\.row-rn\{[^}]*border:0;border-radius:var\(--row-r\);background:var\(--control\)/);
  assert.match(css, /#th-title>\.th-title-in\{--rn:8px;[^}]*height:32px;margin-block:-3px;margin-inline:calc\(var\(--rn\) \* -1\);padding:3px var\(--rn\);border:0;border-radius:var\(--u-r-pill,999px\);background:var\(--control\)/, "its room round the words taken back by its margin, nothing moved");
  assert.match(css, /\.th-title-btn:hover::before\{[^}]*inset:-3px -8px;[^}]*background:var\(--control-g\)/);
  // Forced colors draw every ground in one colour: there it is marked by a border inside the same box, 1.5px of padding given back.
  assert.match(css, /@media \(forced-colors: active\)\{\s*\.bd \.app \.col li\.trw>\.row-rn\{border:1\.5px solid CanvasText;padding-inline:calc\(var\(--rn\) - 1\.5px\)\}\s*\.bd \.thh #th-title>\.th-title-in\{border:1\.5px solid CanvasText;padding:1\.5px calc\(var\(--rn\) - 1\.5px\)\}\s*\}/);
  assert.match(css, /@media \(forced-colors: active\) and \(pointer:coarse\)\{\s*\.bd \.thh #th-title>\.th-title-in\{padding-block:0\}\s*\}/);
  // Its hover ground's corner is the window's token, and the button itself draws no corner of its own.
  assert.match(css, /#th-title>\.th-title-btn:hover::before\{[^}]*border-radius:var\(--u-r-window,16px\)/);
  assert.doesNotMatch(css, /#th-title>\.th-title-btn\{[^}]*border-radius/, "the title's button draws no corner");
  // The second pane's title says the same rules again (split-pane.css): the same capsule, hover ground and forced-colors border.
  const split = noComments(source("design/split-pane.css"));
  const own = [...split.matchAll(/[^{}]*#th-title-split[^{}]*\{[^{}]*\}/g)].map((m) => m[0]).join("\n");
  assert.ok(own.length > 0, "split-pane.css says the second pane's title rules");
  assert.doesNotMatch(own, /outline/, "no outline on the second pane's title");
  assert.doesNotMatch(own, /box-shadow/, "nor a ring drawn as a shadow");
  assert.match(split, /#th-title-split>\.th-title-in\{--rn:8px;[^}]*height:32px;margin-block:-3px;margin-inline:calc\(var\(--rn\) \* -1\);padding:3px var\(--rn\);border:0;border-radius:var\(--u-r-pill,999px\);background:var\(--control\)/, "the second pane's field is the same capsule");
  assert.match(split, /#th-title-split>\.th-title-btn:hover::before\{[^}]*inset:-3px -8px;[^}]*border-radius:var\(--u-r-window,16px\);[^}]*background:var\(--control-g\)/);
  assert.doesNotMatch(split, /#th-title-split>\.th-title-btn\{[^}]*border-radius/, "its button draws no corner");
  assert.match(split, /@media \(forced-colors: active\)\{\s*\.bd \.thh #th-title-split>\.th-title-in\{border:1\.5px solid CanvasText;padding:1\.5px calc\(var\(--rn\) - 1\.5px\)\}\s*\}/);
  assert.match(split, /@media \(forced-colors: active\) and \(pointer:coarse\)\{\s*\.bd \.thh #th-title-split>\.th-title-in\{padding-block:0\}\s*\}/);
});

test("a Page's frame (kit.css) draws no focus ring; a field shows its focus by its line", () => {
  const kit = noComments(source("sidebar-pages/kit.css"));
  assert.match(kit, /:focus, :focus-visible, :focus::before, :focus::after, :focus-visible::before, :focus-visible::after \{ outline: none !important; \}/);
  const rings = outlines(kit).filter((r) => !inHC(r)).flatMap((r) => r.sels.filter((s) => FOCUS.test(s)).map((s) => `${s} { outline: ${r.value} }`));
  assert.deepEqual(rings, [], "no ring under a focus selector in kit.css");
  assert.match(kit, /\.u-input:focus-visible, \.u-select:focus-visible \{ border-color: var\(--u-text-2\); \}/, "the field's line, never transparent");
  assert.match(kit, /-webkit-tap-highlight-color: transparent/);
});

test("the desktop's startup page, diffs' shadow root, @pierre/trees and Android's WebView draw no focus ring", () => {
  const page = readFileSync(resolve(PILL, "desktop/ui/index.html"), "utf8");
  assert.doesNotMatch(page, /outline:\s*[1-9]/, "no ring on the desktop's startup page");
  assert.match(page, /:focus, :focus-visible \{ outline: none; \}/);
  assert.match(page, /html \{ -webkit-tap-highlight-color: transparent; \}/);
  // diffs' shadow root, which the page's CSS never reaches: the no-ring sheet adopted into every view it draws, wrapped
  // or scrolling, a diff too; only the scrollbar thumb's hint is the scroller's alone.
  const pierre = source("md/pierre.ts");
  assert.match(pierre, /export const SHADOW_NO_RING = ":focus,:focus-visible,:focus::before,:focus::after,:focus-visible::before,:focus-visible::after\{outline:none!important\}";/);
  const code = source("md/Code.tsx");
  assert.doesNotMatch(/const THUMB =([^;]*);/.exec(code)?.[1] ?? "", /outline/, "the thumb's hint draws no ring");
  assert.match(code, /if \(phase === "unmount" \|\| !root\) return;\s*(\/\/[^\n]*\n\s*)*noShadowRing\(node\);\s*if \(on\(\)\)/, "no ring before, and whatever, the scroll mode");
  const posts = [];
  for (const f of ["md/Code.tsx", "deliverables/adapters/CodeAndDocsAdapter.tsx", "thread/Changes.tsx"]) {
    const src = source(f);
    const views = (src.match(/new d\.(File|FileDiff)\b/g) ?? []).length;
    const hooks = [...src.matchAll(/onPostRender: ([^\n]*(\n[^\n]*){0,3})/g)].map((m) => m[1]);
    assert.equal(hooks.length, views, `${f}: every view diffs draws has its onPostRender`);
    for (const h of hooks) if (!/noShadowRing\(|reach\(|reachScroller\(/.test(h)) posts.push(`${f}: ${h.split("\n")[0]}`);
  }
  assert.deepEqual(posts, [], "a diffs view whose shadow root keeps the browser's ring");
  assert.match(noComments(source("design/pierre.css")), /\.pz-t\{[^}]*--trees-focus-ring-color-override:transparent;/);
  assert.match(noComments(source(OFF)), /:root,\.pz-t\{--trees-focus-ring-color-override:transparent !important;--trees-selected-focused-border-color-override:transparent !important\}/, "over the boards' own overrides too, a selected item's ring as well");
  // An agent's html-view frame: the same rules start its page, `!important` over its own styles.
  const view = source("viz/view.ts");
  assert.match(view, /export const NO_RING = "html\{-webkit-tap-highlight-color:transparent\}:focus,:focus-visible,:focus::before,:focus::after,:focus-visible::before,:focus-visible::after\{outline:none!important\}";/);
  assert.match(view, /const base = `[^`]*\$\{NO_RING\}`;/, "in every view's base sheet");
  const android = resolve(PILL, "mobile/android/app/src/main");
  assert.match(readFileSync(resolve(android, "java/dev/pill/app/MainActivity.kt"), "utf8"), /webView\?\.defaultFocusHighlightEnabled = false/);
  assert.match(readFileSync(resolve(android, "res/layout/activity_main.xml"), "utf8"), /android:defaultFocusHighlightEnabled="false"/);
  assert.match(readFileSync(resolve(PILL, "mobile/android/variables.gradle"), "utf8"), /minSdkVersion = (2[6-9]|[3-9]\d)\b/, "API 26 or later, where the attribute is");
});
