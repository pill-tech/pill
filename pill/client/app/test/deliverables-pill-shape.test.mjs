// The deliverable surface's one shape, held over its own stylesheet, the Office and PDF editors' and the viewers'
// (rul_01MACWFTBZBF11Q0BDW97AMY11): a control is the kit's pill, what floats a soft panel, and tone alone parts one
// surface from another. No browser. (The release card and Notes' rail have sheets and tests of their own.)
//
// What stays square or lined is listed here with why. A rule that draws a corner under 12px, a ring or a hairline (a
// shadow with no blur, in or out), an edge or an outline at rest and is not listed fails: make it a pill (--u-r-pill), a soft row (--u-r-hover), a
// panel (--u-r-panel, --u-r-window) or a flat step, or say here what it is a picture of. A listed rule that no longer
// does fails too, so the list stays true. A control's own corner is a pill, with the few that are not named beside it.
// Whether a face shows on what is behind it is the page's to say: deliverables-pill-faces-browser.test.mjs measures it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { splitList } from "./css-selectors.mjs";
import { outsideForced } from "./forced-colors-pixels.mjs";

const LAYER = join(import.meta.dirname, "../src/deliverables");
const sheets = (dir) => readdirSync(dir).flatMap((n) => { const p = join(dir, n); return statSync(p).isDirectory() ? sheets(p) : p.endsWith(".css") ? [p] : []; });
const ALL = [join(LAYER, "deliverables.css"), ...["office", "pdf", "adapters", "archive"].flatMap((d) => sheets(join(LAYER, d)))].map((p) => ({ name: p.slice(LAYER.length + 1), css: outsideForced(readFileSync(p, "utf8").replace(/\/\*[\s\S]*?\*\//g, "")) }));
// (A token's fallback, `var(--u-r-hover,8px)`, is not a corner of its own.)
const RULES = ALL.flatMap(({ name, css }) => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ name, sel: m[1].trim().replace(/\s+/g, " "), body: m[2].replace(/var\((--[\w-]+),[^()]*\)/g, "var($1)") })));

/** What keeps a tight corner, a ring or a 1px line, and why. */
const KEPT = {
  "paper, or a picture of it": [".dlv-doc", ".dlv-skel", ".dlv-film-thumb", ".dlv-od-slide", ".pdfe-rail-page", ".pdfe-rail-page canvas", ".pdfe-thumb-page", ".pdfe-thumb-page canvas", ".dlv-docs-ruler-track", ".dlv-docs-tcell", ".dlv-docs-tcell::before", ".dlv-pages-page", ".dlv-office-docwrap[data-docs] .dlv-office-doc", ".dla-pdf .dla-pdf-page", 'html[data-mode="paper"] .dla-pdf .dla-pdf-page'],
  "which page or slide is in view, drawn round its picture": [".dlv-od-film .dlv-film:hover .dlv-film-thumb", ".dlv-od-film .dlv-film[aria-current=true] .dlv-film-thumb", ".pdfe-rail-item[data-current] .pdfe-rail-page canvas", ".pdfe-thumb[data-current] .pdfe-thumb-page canvas", ".pdfe-thumb[data-chosen]"],
  "a table's own grid": [".dlv-grid th", ".dlv-grid td", ".dlv-doc-table td", ".dlv-office-doc .dlv-doc-table td.is-at", ".dla-grid-head", ".dla-grid-h", ".dla-grid-row", ".dla-grid-num", ".dla-grid-c", ".dla-grid-c[data-sel]", ".dlv-border-sample", ".dlv-border-sample.is-medium", ".dlv-grid thead th::before", ".dlv-grid :is(tbody th,.dlv-corner)::before"],
  "the row numbers' own ground, run over the gap beside them as the cells scroll under": [".dla-grid[data-scrolled-x] .dla-grid-row>.dla-grid-num,.dla-grid[data-scrolled-x] .dla-grid-head>.dla-grid-num"],
  "a cell of the grid: picked, typed in, noted, copied or refused": [".dlv-sel[data-ring~=at]", ".dlv-sel[data-ring~=at]:not([data-ring~=one])::after", ".dlv-sel[data-ring~=t]", ".dlv-sel[data-ring~=r]", ".dlv-sel[data-ring~=b]", ".dlv-sel[data-ring~=l]", ".dlv-grid td.is-noted", ".dlv-grid td.is-editing", ".dlv-grid td.is-fill-preview", '.dlv-grid td.is-invalid,.dlv-grid td[aria-selected="true"].is-invalid', ".dlv-grid td[data-clip~=t]::after", ".dlv-grid td[data-clip~=r]::after", ".dlv-grid td[data-clip~=b]::after", ".dlv-grid td[data-clip~=l]::after", ".dla-grid-c[data-chosen]", ".dla-grid-c[data-editing]", ".dla-grid-h-edit"],
  "on the paper: what is picked, typed, marked or dragged there": [".dlv-office-doc .dlv-para", ".dlv-office-doc .dlv-para.is-current::before", ".dlv-office-doc .dlv-para.is-kept::after,.dlv-office-tablewrap.is-kept::after", ".dlv-od-hit", ".dlv-od-sel", ".dlv-od-edit", ".dlv-od-film>li[data-drop]::after", ".dlv-fill-handle", ".dlv-col-rs::after,.dlv-row-rs::after", ".pdfe-mark", ".dla .pdfe-field", ".pdfe-typing", ".pdfe-obj", ".pdfe-sel", '.pdfe-sel[data-kind="arrow"]', ".pdfe-thumb[data-drop]::before", ".pdfe-hidden-redactions::before", ".dla-pin", ".dla-sel", ".dla-words", ".dla-pdf-page .textLayer .highlight", ".dla-wave-bar", ".dlv-office-doc .dlv-para.is-editing", ".dlv-office-doc .dlv-doc-table td.is-editing", ".dlv-od-hit:hover", ".dlv-od-sel.is-locked", ".dlv-od-sel.is-member", ".dlv-od-handle", ".dlv-sp-draft", ".dlv-sp-group", ".dlv-sp-marquee", ".dla .pdfe-field[data-editing]", ".pdfe-overlay:not([data-grabbing]) .pdfe-obj:not([data-selected]):hover", ".pdfe-handle", '.dla-stage .dla-pin[data-shape="box"],.dla-stage .dla-sel', ".dla-track-range", ".dla-md-body .limg-v[data-picked] .limg-b", ".dlv-office-doc .dlv-doc-picwrap.is-selected .dlv-doc-picframe", ".dlv-doc-pichandle"],
  "a note's number, on the paper or beside its words: a draft, or the one chosen": [".dlv-marker.is-draft", ".dlv-marker.is-selected", ".dlv-slide-markers .dlv-marker.is-selected", ".dlv-num.is-draft", ".dla-pin[data-selected] .dla-pin-n"],
  "a colour shown: its edge where it could be the ground's own": [".dlv-od-swatch::before", ".dlv-od-swatch:hover::before", ".dlv-od-swatch.is-none::after", ".dlv-docs-swatch::before", ".dlv-docs-swatch.is-none::after", ".dlv-docs-colorbar", ".dlv-docs-highlight[data-unset] .dlv-docs-colorbar", ".dlv-color-bar", ".dlv-sp-swatch::before", ".dlv-sp-swatch.is-none::after", ".dlv-sp-color-bar", ".dlv-sp-weight-lines>i", ".dlv-sp-bg-chip", ".pdfe-swatch::after", '.pdfe-markup .pdfe-act[style*="--pdfe-ink"]::after', ".pdfe-annot-dot", ".pdfe-pop-ink::after"],
  "the colour chosen: its fill is the colour, so a ring round it says so": [".dlv-od-swatch[aria-pressed=true]::before", ".dlv-docs-swatch[aria-current]::before", ".dlv-sp-swatch[data-on=true]::before", ".pdfe-swatch.pdfe-swatch-custom[data-checked]::after", ".pdfe-swatch-custom[data-checked]::before", '.pdfe-swatch[aria-checked="true"]::before', '.pdfe-pop-ink[aria-checked="true"]::before'],
  "a grab bar or a dot, round at its own size": [".dlv-marker.dlv-marker", ".dlv-sheet-handle::after", ".pop.upop.dlv-filter-pop.pksh::before", ".pdfe-organizer .pdfe-grab", ".pdfe-dialog .pdfe-grab", ".pdfe-fsheet .pdfe-grab"],
  "a rule between two parts of one tone, where no step can part them": [".dlv-bar", ".dlv-office>.dlv-notice", ".dlv-row>*", ".dlv-tabs", ".dlv-notes", ".dlv-notes-field", ".dlv-replies", ".dlv-foot", ".dla-page-foot", ".dlv-nav", ".dlv-cmp-head", ".dlv-compare>.dlv-side+.dlv-side", ".dlv-prov-hint", ".is-bar .dlv-od-group", ".is-panel .dlv-od-group-end", ".dlv-filter-list", ".dlv-mi-group+.dlv-mi-group", ".dlv-od-film>li.dlv-sp-new-li", ".dlv-tool.dlv-sp-new-menu", ".dlv-tool.dlv-sp-new-menu:is([dir=rtl],[dir=rtl] *)"],
};
const kept = new Set(Object.values(KEPT).flat());
/** The declarations of a rule, as [property, value]. */
const decls = (body) => splitList(body, ";").map((d) => [d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim()]);
/** A value with its functions and hex colours left out: `transparent` is then the colour itself, never one mixed with it. */
const bare = (v) => { let was; do { was = v; v = v.replace(/[\w-]*\([^()]*\)/g, " "); } while (v !== was); return v.replace(/#\w+/g, " "); };
/** Whether one shadow is a line: no blur, and spread out (a ring) or set off to a side (a hairline), in or out. */
const line = (shadow) => {
  const [x, y, blur, spread = 0] = (bare(shadow).match(/(?<![\w.-])-?(?:\d+\.?\d*|\.\d+)(?:px|r?em)?(?![\w.%])/g) ?? []).map(parseFloat);
  return !/\btransparent\b/.test(bare(shadow)) && y !== undefined && !blur && !!(x || y || spread);
};
/** A line (a ring or a hairline drawn as a shadow, an edge or an outline, however it is written) that is drawn. */
const lined = (body) => decls(body).some(([p, v]) =>
  (p === "box-shadow" && splitList(v).some(line)) ||
  (/^border(?:-(?:top|right|bottom|left|(?:block|inline)(?:-start|-end)?))?$/.test(p) && /\b(?:solid|dashed|dotted|double)\b/.test(v) && /(?<![\w.])(?:\d*\.)?\d*[1-9]\d*(?:\.\d+)?(?:px|r?em)|\b(?:thin|medium|thick)\b/.test(v) && !/\btransparent\b/.test(bare(v))) ||
  (/^(?:border.*|outline)-width$/.test(p) && /[1-9]|thin|medium|thick/.test(v)) ||
  (p === "outline" && !/^(?:0(?![.\d])|none)/.test(v)));
/** A corner under 12px: neither a pill nor a soft panel. */
const tight = (body) => decls(body).some(([p, v]) => /^border-(?:.*-)?radius$/.test(p) && /(?<![\d.])(?:[1-9]|1[01])(?:\.\d+)?px/.test(v) && v !== "calc(var(--pdfe-act)/2 + 4px)");
const parts = (sel) => splitList(sel);
/** What is pressed or typed in, by the class its selector ends on. */
const CONTROL = /(?:\.dlv-(?:btn|tool|icon-btn|tab|rev-btn|mb-t|docs-menu|sp-menu-t|input|head-btn|prov-mode|chip|od-chip|od-hex|notes-btn|docs-sizebox)|\.dla-(?:tool|review-chip|more-b|notice-b|cellbar-in)|\.pdfe-(?:tool|chip|mini|act|mark-words|fsheet-done|fsheet-input)|\b(?:button|select|input))(?![\w-])[^\s>+~]*$/;
/** The corners a control has that are not the kit's pill, and why. */
const CORNER = {
  ".dlv-formula .dlv-input": "calc(var(--u-tap)/2)", // half its one line's height: it grows with what is typed
  ".dla-cellbar-in": "calc(var(--_h)/2)", // the same, for a CSV's cell
  ".dlv-input": "var(--u-r-panel)", // the base is a field of prose, a soft panel; a field of one line says its pill
  ".dlv-mfind.dlv-mfind-top .dlv-mfind-field .dlv-mfind-input": "0", // bare inside a field that is the pill
  ".dlv-find-well>.dlv-input.dlv-find-input": "0", // the same, for the surface's own Find as the whole bar
  ":is(.dla,.dlv-bottom) .pdfe-size-pick select": "0", // bare inside the stepper's pill
  ".dlv-bar-slot .pdfe-size-pick select": "0", // the same, in the bar of a phone on its side
  // A finger's choice on a track: its clear edge is 8px over and 2px beside, so a round end is 14px past each.
  ".dlv :is([data-strip],.dlv-office-tools) .dlv-office-viewswitch>.dlv-tool": "16px/22px",
  ".dla .dla-tools .dla-seg>.dla-tool": "16px/22px",
  // The same for a PDF's text size: 6px over and under, nothing beside.
  ":is(.dla,.dlv-bottom,.dlv-bar-slot) .pdfe-size .pdfe-size-pick select": "16px/22px",
};

test("no local corner or ring token: a control's shape is the kit's", () => {
  for (const { name, css } of ALL) assert.doesNotMatch(css, /--dlv-r-|--dlv-on-line/, name);
});

test("a tight corner, a ring or a 1px box is drawn only by what is listed, each with why", () => {
  const drawn = RULES.filter((r) => !/:focus/.test(r.sel) && (lined(r.body) || tight(r.body)));
  assert.deepEqual(drawn.filter((r) => !kept.has(r.sel)).map((r) => `${r.name}: ${r.sel}`), [], "not listed: make it a pill, a soft panel or a flat step, or say here what it is");
  const found = new Set(drawn.map((r) => r.sel));
  assert.deepEqual([...kept].filter((s) => !found.has(s)), [], "listed, and drawn so no longer: take it off the list");
});

test("a line is seen however it is written, and what draws none is not", () => {
  for (const b of ["box-shadow:0 0 0 1px red", "box-shadow:inset 0 0 0 2px var(--u-rule)", "box-shadow:inset 0 -1px 0 var(--u-rule)", "box-shadow:inset 1px 0 0 red", "box-shadow:0 1px 0 red", "box-shadow:0 8px 16px -8px #000,0 0 0 1px red", "box-shadow:color-mix(in srgb,red 8%,blue) 0 0 0 1px", "border:1px solid red", "border:solid 1px red", "border-top:red dashed 1px", "border-inline-start:2px dotted #A9AAA2", "border:3px double red", "border:.5px solid red", "border:thin solid red", "border-bottom:1px solid color-mix(in srgb,var(--u-text) 8%,transparent)", "box-shadow:1px 0 0 color-mix(in srgb,var(--u-text) 14%,transparent)", "border-width:0 1.5px", "outline:1px solid red", "outline:0.1rem solid red", "outline:0.5px solid red", "outline-width:1.5px", "box-shadow:color-mix(in srgb,rgb(0,0,0) 20%,transparent) 0 0 0 1px,0 2px 4px #000", "box-shadow:0 2px 4px #000,color-mix(in srgb,var(--u-text) 8%,rgb(0 0 0/.2)) 0 1px 0", "box-shadow:0 0 0 .1em red", "border:0.1rem solid red", "border:.125em solid red", "border-inline-end:solid 1rem red"]) assert.ok(lined(b), b);
  for (const b of ["box-shadow:none", "box-shadow:0 0 0 0 red", "box-shadow:0 0 0 transparent", "box-shadow:0 8px 24px -12px var(--shade)", "box-shadow:var(--u-shadow-float)", "border:0", "border:0 solid red", "border:none", "border:6px solid transparent", "border-block:solid 8px transparent", "border-width:0", "border-radius:12px", "outline:0", "outline:0 solid red", "outline:0px solid red", "outline:none", "outline-width:0", "outline-offset:-2px", "box-shadow:color-mix(in srgb,rgb(0,0,0) 20%,transparent) 0 2px 4px,0 8px 24px #000", "border:0rem solid red", "border:0.0em solid red", "border:.5rem solid transparent"]) assert.ok(!lined(b), b);
});

test("where the keys are is a tone step, never an outline: no sheet of the surface's own, a deck's, a sheet's, a PDF's or a view's draws a dead one", () => {
  // (design/no-focus-outline.css takes every focus ring off with `!important`, so one written here is never seen.)
  const OWN = ["deliverables.css", "office/css/deck.css", "office/css/sheet.css", "office/css/sheet-po2b.css", "office/slides-parity.css", "pdf/pdf-editor.css", "adapters/adapters.css"];
  const rings = RULES.filter((r) => OWN.includes(r.name) && parts(r.sel).some((x) => /:focus(?:-visible)?(?![-\w])/.test(x.replace(/:not\([^)]*\)/g, ""))) && decls(r.body).some(([p, v]) => /^outline(?:-width|-style)?$/.test(p) && !/^(?:0(?![.\d])|none)/.test(v)));
  assert.deepEqual(rings.map((r) => `${r.name}: ${r.sel}`), []);
  const tint = (sel) => RULES.filter((r) => r.name === "deliverables.css" && r.sel === sel).map((r) => r.body);
  assert.deepEqual(tint(".dlv :is(.dlv-tool,.dla-tool):focus-visible:not(.is-primary,.dlv-sp-present-btn):not([aria-pressed=true],[aria-checked=true]):not([aria-expanded=true])"), ["background-color:var(--dlv-over);color:var(--u-text)"], "a tool: the step a pointer on it shows");
  // On a track it is laid over the track in both modes, never --dlv-over: in Dark that outshone the chosen half.
  assert.deepEqual(tint(".dlv :is(.dlv-office-viewswitch>.dlv-tool,.dla-seg>.dla-tool):focus-visible:not(.is-primary):not([aria-pressed=true])"), ["background-color:color-mix(in srgb,var(--u-text) 6%,transparent)"], "a track's other half");
  // A sheet's own two buttons stand on its paper, light in both modes: the keys show what a pointer does.
  const paper = (sel) => RULES.filter((r) => r.name === "office/css/sheet-po2b.css" && r.sel === sel).map((r) => r.body);
  for (const b of [".dlv-filter-btn", ".dlv-list-btn"]) {
    assert.equal(paper(`${b}:is(:active,:focus-visible)`).length, 1, b);
    assert.deepEqual(paper(`${b}:is(:active,:focus-visible)`), paper(`${b}:hover`), `${b}: one step for all three`);
  }
  // Whether each step shows, on a track as in a row, is measured: deliverables-pill-faces-browser.test.mjs.
  for (const r of RULES) if (/\.(?:dlv|dla)-tool\b[^{]*:focus-visible/.test(r.sel)) assert.doesNotMatch(r.body, /background:|box-shadow|border/, `${r.sel}: its fill alone, inside a finger's 32px face`);
  // The rest that a finger's plate may hold: each has a step of its own, and it is the fill alone (its corner may be said).
  const KEYS = ["dlv-icon-btn", "dlv-btn", "dlv-retry", "dlv-was-h", "dla-review-chip", "dla-track", "dla-track-note", "dla-pin", "dla-viewport", "dla-pdf-view", "dla-grid", "dla-plain", "dla-code-host", "pdfe-tool", "pdfe-chip", "pdfe-mini", "pdfe-swatch", "pdfe-size-pick", "pdfe-mark", "pdfe-mark-words", "pdfe-obj", "pdfe-act", "pdfe-pop-ink", "pdfe-rail-page", "pdfe-thumb-page", "pdfe-outline-go", "pdfe-annot-go", "pdfe-annot-del"];
  const focused = RULES.filter((r) => OWN.includes(r.name) && /:focus-visible/.test(r.sel.replace(/:not\([^)]*\)/g, "")));
  for (const k of KEYS) {
    const own = focused.filter((r) => new RegExp(`\\.${k}(?![\\w-])`).test(r.sel));
    assert.ok(own.some((r) => /background-color:/.test(r.body)), `.${k}: a step for the keys`);
    for (const r of own) assert.ok(decls(r.body).every(([p]) => !/^(?:background|box-shadow|border(?!-radius).*)$/.test(p)), `${r.name}: ${r.sel}{${r.body}}`);
  }
});

test("Slides' Present is a primary by its own class: pressed it never takes the grey step, pointed at it moves toward the ground", () => {
  const own = (name, end) => RULES.filter((r) => r.name === name && r.sel.endsWith(end)).map((r) => r.body);
  const step = "background-color:color-mix(in srgb,var(--u-button) 88%,var(--u-ground))";
  assert.deepEqual(own("office/slides-parity.css", ".dlv-sp-present-btn:hover:not(:disabled)"), [step]);
  assert.deepEqual(own("office/slides-parity.css", ".dlv-sp-present-btn:active:not(:disabled)"), [step]);
  const grey = RULES.filter((r) => r.name === "deliverables.css" && /^:is\(\.dlv-btn,\.dlv-tool,\.dlv-tab\):active/.test(r.sel) && /background-color/.test(r.body));
  assert.equal(grey.length, 1);
  assert.match(grey[0].sel, /:not\([^)]*\.is-primary,\.dlv-sp-present-btn,/);
});

test("Find's words have a face at rest on their panel; a phone's Find, on the bar's ground, keeps the ground's step", () => {
  const rests = RULES.filter((r) => r.name === "deliverables.css" && /\.dlv-ss-find/.test(r.sel) && /--u-step:/.test(r.body));
  assert.deepEqual(rests.map((r) => [r.sel, r.body]), [[".dlv :is(.dlv-docfind,.dlv-ss-find,.dlv-sp-find):not(.dlv-mfind)", "--u-step:var(--u-control)"]]);
});

test("a control's own corner is the pill, and nothing else unless it is named with why", () => {
  const other = RULES.flatMap((r) => decls(r.body).filter(([p, v]) => p === "border-radius" && !/^(?:var\(--u-r-pill\)|999px|50%|inherit)$/.test(v)).flatMap(([, v]) => parts(r.sel).filter((x) => CONTROL.test(x) && !/::(?:before|after)$/.test(x)).map((x) => [x, v])));
  assert.deepEqual(Object.fromEntries(other), CORNER);
});

test("pressed is a fill alone, and a pointer on it never swaps it for the hover's", () => {
  // (A colour chosen is the exception: its fill is the colour, so a ring round it says so.)
  const states = /\[(?:aria-(?:pressed|expanded|selected|checked))="?true"?\]|\[data-selected\]/;
  for (const r of RULES) if (states.test(r.sel) && !/swatch|ink|td|marker|dla-pin|pdfe-(?:mark|obj)/.test(r.sel) && !/:focus-visible|:not\([^)]*aria-/.test(r.sel)) assert.doesNotMatch(r.body, /box-shadow:(?!none)/, `${r.name}: ${r.sel}`);
  // With no ring, the fill is all that says pressed. So wherever a class has a pressed fill, a hover of that class (at any
  // depth of selector) leaves the pressed one alone.
  const last = (x) => x.split(/[\s>+~]+(?![^(]*\))/).at(-1);
  const fills = RULES.filter((r) => /background/.test(r.body)).flatMap((r) => parts(r.sel).map((x) => ({ r, x, end: last(x) })));
  const pressed = new Set(fills.filter((f) => states.test(f.end.replace(/:not\([^)]*\)/g, ""))).flatMap((f) => f.end.match(/\.(?:dlv|dla|pdfe)-[\w-]+/g) ?? []));
  assert.ok(pressed.size > 12, `the classes with a pressed fill: ${[...pressed].join(" ")}`);
  const over = fills.filter((f) => /:hover/.test(f.end) && (f.end.replace(/:not\([^)]*\)/g, "").match(/\.(?:dlv|dla|pdfe)-[\w-]+/g) ?? []).some((c) => pressed.has(c)));
  assert.ok(over.length > 12, "hovers found");
  // (A button that only acts, Present, Play, New slide, Apply redactions, is never pressed.)
  const ACTS = /\.is-(?:primary|blocked)|present-btn|new-add|apply-redactions|nth-child\(2\)/;
  assert.deepEqual(over.filter((f) => !ACTS.test(f.end) && !/:not\([^)]*\[(?:aria-|data-selected)/.test(f.end)).map((f) => `${f.r.name}: ${f.x}`), []);
});

test("pressed is a step past pointed at, on the ground and on a panel, in Dark and in Light", () => {
  const surface = ALL.find((s) => s.name === "deliverables.css").css;
  assert.match(surface, /--dlv-on:color-mix\(in srgb,var\(--u-text\) 12%,var\(--u-control\)\);--dlv-over:var\(--u-control\);/, "Dark, on the ground");
  for (const m of surface.matchAll(/--dlv-over:([^;}]+);--dlv-on:([^;}]+)|--dlv-on:([^;}]+);--dlv-over:([^;}]+)/g)) assert.notEqual(m[1] ?? m[4], m[2] ?? m[3], m[0]);
  // The chosen half of a track is its thumb, and no later rule paints over it.
  const seg = RULES.filter((r) => r.name === "adapters/adapters.css" && /\.dla-seg>\.dla-tool\[aria-pressed="true"\]$/.test(r.sel) && /background/.test(r.body));
  assert.deepEqual(seg.map((r) => r.body.replace(/,.*/, ")")), ["background-color:var(--dlv-thumb)"]);
});

test("a well shows on every ground it stands on: the ground's tone in a band, the panel's in a phone's foot", () => {
  const surface = ALL.find((s) => s.name === "deliverables.css").css;
  assert.match(surface, /--dlv-well:var\(--u-ground\);--dlv-track:var\(--u-ground\);--dlv-thumb:var\(--u-control\)/);
  // Its track is a step up from a band's, so in Dark its thumb is too.
  assert.match(surface, /\n\.dlv-bottom\{--dlv-well:var\(--u-panel\);--dlv-track:var\(--u-panel\);--dlv-thumb:color-mix\(in srgb,var\(--u-text\) 6%,var\(--u-control\)\)\}/);
  assert.match(surface, /\nhtml\[data-mode="paper"\] \.dlv-bottom\{--dlv-track:color-mix\(in srgb,var\(--u-text\) 9%,transparent\);--dlv-thumb:var\(--u-ground\)\}/);
  // So a bar standing in the foot must be the foot's own tone, or its wells would be drawn in the bar's colour.
  assert.match(ALL.find((s) => s.name === "pdf/pdf-editor.css").css, /\.dlv-bottom \.pdfe-bar\{[^}]*background-color:transparent/);
});

test("a field of one line is a pill, under a mouse and a finger; what holds prose stays a soft panel", () => {
  const surface = ALL.find((s) => s.name === "deliverables.css").css, adapters = ALL.find((s) => s.name === "adapters/adapters.css").css;
  assert.match(surface, /\n\.dlv-input\.dlv-find-input\{[^}]*border-radius:var\(--u-r-pill\)/, "Find over the words");
  // A CSV cell's words grow with what is typed, so its corner is half its one-line height: 28px, and a finger's 44px.
  assert.match(adapters, /\.dla-cellbar-in\{[^}]*--_h:28px;min-height:var\(--_h\)[^}]*border-radius:calc\(var\(--_h\)\/2\)/);
  assert.equal([...adapters.matchAll(/\.dla-cellbar-in\{--_h:44px/g)].length, 2, "the phone's, and any finger's");
  assert.match(surface, /\n\.dlv-input\{[^}]*border-radius:var\(--u-r-panel\)/, "a note, the speaker's notes");
});

test("the PDF strip's rule before the page's tools shows only where the two groups meet", () => {
  assert.match(ALL.find((s) => s.name === "pdf/pdf-editor.css").css, /\.pdfe-groups:not\(\[data-more\],\[data-scrolled\]\)>\.pdfe-sep-apart\{visibility:hidden\}/);
  assert.match(readFileSync(join(LAYER, "pdf/PdfEditToolbar.tsx"), "utf8"), /pdfe-sep pdfe-sep-apart" aria-hidden="true" \/>\s*<div class="pdfe-cluster pdfe-cluster-end"/);
});

test("a field that cannot take what is typed says so in its words' colour: the fault's is never a fill or a border", () => {
  const wrong = RULES.filter((r) => /-(?:input|hex)\[aria-invalid=true\]/.test(r.sel));
  assert.deepEqual(wrong.map((r) => `${r.sel}{${r.body}}`).sort(), [".dla .pdfe-fsheet-input[aria-invalid=true]{color:var(--u-fault)}", ".dlv-doclink .dlv-doclink-input[aria-invalid=true]{color:var(--u-fault)}", ".dlv-od-hex[aria-invalid=true]{color:var(--u-fault)}"]);
  for (const r of RULES) for (const [p, v] of decls(r.body)) if (/--u-fault/.test(v)) assert.match(p, /^(?:color|fill|stroke|--[\w-]+)$/, `${r.name}: ${r.sel}{${p}:${v}}`);
});

test("an open menu stands 4px clear of the pill that opened it, on a menu bar as from the folded Menus", () => {
  const read = (f) => readFileSync(join(LAYER, "office", f), "utf8");
  for (const f of ["DocumentEditor.tsx", "SpreadsheetEditor.tsx", "PresentationEditor.tsx", "FoldedMenus.tsx"]) {
    const menus = [...read(f).matchAll(/<MenuContent [^>]*?sideOffset=\{(\d+)\}/g)].map((m) => m[1]);
    assert.ok(menus.length > 0 && menus.every((n) => n === "4"), `${f}: ${menus}`);
  }
});
