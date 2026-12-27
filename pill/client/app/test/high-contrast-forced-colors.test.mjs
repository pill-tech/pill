// Windows' High Contrast (`forced-colors: active`) paints every fill one colour: the kit's segmented control, the page
// shown in Settings' list and the kit's buttons lost what told them apart (itm_01MAFQ4Y36EQ88WDZ1E73Z93HA). There each
// takes the system's own colours: a choice made and the page shown are its selection, a button and a track keep an edge.
// A field (the kit's, an ask's) and an ask's project icon keep an edge too, and a field inside a pill of its own (a count,
// a secret, Assistant's Fresh after) gives it to the pill (itm_01MAGEW14AZVZ9YQVBR7EQX9KC). So do a search and the older
// field pills, a sheet, and the Assistant's filled buttons; and the main navigation's open one is the system's selection,
// with all that stands on it (itm_01MAG47ZYRV4KQ5QDE9N185AMJ).
// Never by an outline (no-focus-outline.css takes those off whatever has the focus), never outside the media query. Read
// from the stylesheets, then (CHROME set) from the running app, at rest and focused.
// The one outline is the keyboard's place, which High Contrast alone shows (itm_01MAMNS1W01XRN7Y7DNT4AQV8D): a real Tab
// walk meets a mark at every stop, a press by a mouse or a finger leaves none. With it, the wordmark on the system's
// palette (itm_01MAKJHY2T6Q7T069R4W4H5P51), and the older controls, the Assistant's tabs and choices, the wiki's open doc
// and the dock's New and More (itm_01MAKPPNXE14C3G3X46FTJPN42).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { COMPOSER, HARNESS, MODES, SETUP, VIEW, VIEWS, at, atScene, media, openComposer, openSetup, openView, OPEN_DISCUSSION, away, hover, mouse, scenes, seedScenes, seedView, wait } from "./high-contrast-forced-colors-shots.mjs";
import { ROUTES, seed } from "./input-counter-sizing.mjs";
import { LOCKUPS, STOP, compose, openPr, key, keyTo, openMenu, places } from "./high-contrast-keyboard-shots.mjs";
import { askOf, cmd, madeId, seedAsks } from "./asks-interactive-world.mjs";
import { typed } from "./forced-colors-pixels.mjs";

// Roles as it was and Cloud sandboxes' Jobs section are drawn only on a hub that does not offer what took their place
// (`roles/RolesScreen.tsx`, `settings/Sandboxes.tsx`): the demo's is told to leave both out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2,-sandbox_capacity_limits" });

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const J = JSON.stringify;
const live = !!process.env.CHROME;
/** A sheet's `@media (forced-colors: active)` blocks that name `own`, and the sheet without any such block. The kit's one
    that shows where the keyboard is, the only outline of them, is no-focus-outline-static.test.mjs's to read. */
function sheet(file, own) {
  const css = readFileSync(resolve(SRC, file), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const blocks = /@media \(forced-colors: active\) \{[\s\S]*?\n\}/g;
  return { forced: (css.match(blocks) ?? []).filter((b) => own.test(b) && !/:focus-visible \{ outline: 2px solid CanvasText/.test(b)), rest: css.replace(blocks, "") };
}
const SHEETS = [
  ["design/unified.css", /\.u-btn|\.u-seg/, 2],
  ["design/unified.css", /\.u-input/, 1],
  ["design/unified.css", /\.u-row|\.u-search|\.u-sheet-in/, 3],
  ["design/asks-interactive.css", /\.aki-(?:in|icon)/, 1],
  ["design/settings2.css", /\[aria-current="page"\]/, 2],
  ["design/settings2.css", /\.us-step/, 1],
  ["design/settings-next.css", /\.us-side-ic/, 1],
  ["design/assistant.css", /\.lnnum/, 1],
  ["design/secret.css", /\.um-secret-box/, 1],
  ["sidebar-pages/kit.css", /\.u-btn|\.u-seg/, 2],
  ["design/app.css", /\.rail>button\[aria-current\]/, 1],
  ["shell/dock.css", /\.u-dock-b\[aria-current="page"\]/, 1],
  ["design/in-app.css", /\.ia-card\[aria-current="true"\]/, 1],
  ["design/assistant.css", /\.ait\[aria-current\]/, 1],
  ["design/forms.css", /\.fld/, 1],
  ["runs/runs2.css", /\.rt-days/, 1],
  ["design/forms.css", /\.sel\.pd-sel|\.btn\.pri/, 2],
  ["design/stepper.css", /\.nst/, 1],
  ["design/assistant.css", /\.atabs|\.aseg|\.aopt/, 1],
  ["wiki/wiki.css", /\.wk-row\[aria-current=page\]/, 1],
  ["shell/dock.css", /\.u-dock-new > i|\.u-dock-dot/, 1],
  ["design/settings-ends.css", /\.us-long/, 1],
  ["design/in-app.css", /\.ntp-pill/, 1],
  ["design/asks-fixes.css", /\.aop-m/, 1],
  ["kit/toast-rich.css", /\.u-toast-part-mark/, 1],
  ["assistant/setup/setup.css", /\.uw-mark/, 1],
];

test("the system's colours are named only under forced colors, on elements that opt out of the forced ones", () => {
  for (const [file, own, blocks] of SHEETS) {
    const { forced, rest } = sheet(file, own);
    assert.equal(forced.length, blocks, file);
    for (const b of forced) {
      assert.match(b, /forced-color-adjust: none;/, file);
      assert.doesNotMatch(b, /outline/, `${file}: an outline goes with the focus`);
      assert.doesNotMatch(b, /#[0-9a-f]{3,8}\b|rgba?\(/i, `${file}: the system's colours alone`);
    }
    assert.doesNotMatch(rest, /forced-color-adjust|\b(?:ButtonFace|ButtonText|ButtonBorder|HighlightText|GrayText)\b/, file);
  }
});

test("the app's button draws its edge inside its fill, never as a border: a finger's 36-in-44 pill keeps its clear one", () => {
  const [btn] = sheet("design/unified.css", /\.u-btn/).forced;
  assert.match(btn, /\.u-btn:not\(\.quiet\) \{\s*box-shadow: inset 0 0 0 1px var\(--u-rule\);/);
  assert.doesNotMatch(btn, /(?:^|[\s;])(?:border|height|padding|min-height)[\w-]*:/);
});

test("a field draws its edge inside its fill, moves nothing, and says its placeholder and its dead state in the system's grey", () => {
  for (const [file, field] of [["design/unified.css", ".u-input"], ["design/asks-interactive.css", ".aki-in"]]) {
    const [block] = sheet(file, new RegExp(`\\${field}`)).forced;
    const of = (sel) => [...block.matchAll(/([^{};]+)\{([^{}]*)\}/g)].filter((m) => m[1].split(",").some((s) => s.trim() === sel)).map((m) => m[2]).join(" ");
    assert.match(of(field), /background: Field;\s*color: FieldText;\s*box-shadow: inset 0 0 0 1px ButtonBorder;/, file);
    assert.match(of(`${field}::placeholder`), /color: GrayText;\s*opacity: 1;/, file);
    assert.match(of(`${field}:disabled`), /color: GrayText;\s*box-shadow: inset 0 0 0 1px GrayText;\s*opacity: 1;/, file);
    assert.doesNotMatch(block, /(?:^|[\s;])(?:border|height|width|padding|margin|min-|max-)[\w-]*:/, `${file}: nothing moves`);
  }
  // Voice's text areas outweigh the field's own fill with the page's control: that tone is the system's there too.
  assert.match(sheet("design/dictation.css", /^/).rest, /textarea\.u-input\.u-set-area \{[^}]*background: var\(--u-control-g\);/);
  assert.match(sheet("design/unified.css", /\.u-input/).forced[0], /\.u-input \{[^}]*--u-control-g: Field;/);
});

test("a field inside a pill of its own gives the pill its one edge, said where the pill is drawn", () => {
  for (const [file, pill, field] of [["design/settings2.css", ".us-step", ".us-step > .us-step-n.us-step-n"], ["design/assistant.css", ".lnnum", ".asx .lnnum .u-input"], ["design/secret.css", ".um-secret-box", ".um-secret-box .um-secret-in.u-input"]]) {
    const [block] = sheet(file, new RegExp(`\\${pill}`)).forced;
    const of = (sel) => [...block.matchAll(/([^{};]+)\{([^{}]*)\}/g)].filter((m) => m[1].trim() === sel).map((m) => m[2]).join(" ");
    assert.match(of(pill), /forced-color-adjust: none;\s*box-shadow: inset 0 0 0 1px ButtonBorder;/, file);
    assert.match(of(field), /^\s*box-shadow: none;\s*$/, file);
    assert.doesNotMatch(block, /(?:^|[\s;])(?:border|height|width|padding|margin|min-|max-)[\w-]*:/, `${file}: nothing moves`);
  }
});

test("a View's track takes its edge from its padding: the kit draws no shadow", () => {
  const { forced, rest } = sheet("sidebar-pages/kit.css", /\.u-seg/);
  assert.match(rest, /\.u-seg \{[^}]*padding: 2px;/);
  assert.match(forced[0], /\.u-seg \{[^}]*padding: 1px; border: 1px solid ButtonBorder;/);
  assert.doesNotMatch(forced.join(), /box-shadow/);
});

test("a sheet's edge is a border on the sheet alone: what is in it still takes the forced colours", () => {
  const [edge] = sheet("design/unified.css", /\.u-sheet-in/).forced;
  assert.match(edge, /html:not\(\[data-u-at="phone"\]\) \.u-sheet-in \{\s*border: 1px solid CanvasText;\s*\}/);
  assert.match(edge, /html\[data-u-at="phone"\] \.u-sheet-in \{\s*border-top: 1px solid CanvasText;\s*\}/);
  // It is inherited: on the sheet it would take the forced colours off all it holds.
  for (const [, sel] of edge.matchAll(/([^{}]+)\{[^{}]*forced-color-adjust: none;/g)) assert.match(sel.trim(), /\.u-grab$/);
});

test("a search's and an older field's hairline is drawn inside its fill, never as a border; a sheet's search has it on the layer that paints its fill", () => {
  const [search] = sheet("design/unified.css", /\.u-search/).forced;
  assert.match(search, /\.u-search \{[^}]*forced-color-adjust: none;\s*box-shadow: inset 0 0 0 1px ButtonBorder;/);
  assert.match(search, /\.u-sheet-b > \.u-search \{\s*box-shadow: none;\s*\}\s*\.u-sheet-b > \.u-search::after \{\s*box-shadow: inset 0 0 0 1px ButtonBorder;/);
  const [older] = sheet("design/forms.css", /\.fld/).forced;
  assert.match(older, /box-shadow: inset 0 0 0 1px var\(--u-rule\);/);
  // Its ink said too, not left to the tokens: opted out, a pill that is a label (a provider's form) kept the app's own.
  assert.match(older, /forced-color-adjust: none;\s*color: FieldText;/);
  assert.match(older, /:has\(> :is\(input, textarea\):disabled\) \{[^}]*[\s;]color: GrayText;/);
  for (const b of [search, older]) assert.doesNotMatch(b, /(?:^|[\s;])(?:border|height|padding|min-height)[\w-]*:/);
});

test("an older field says its caret: inherited, it is the screen's own ink as Pill's theme has it", () => {
  assert.match(readFileSync(resolve(SRC, "design/board9c.css"), "utf8"), /\n\.scr\{[^}]*caret-color:var\(--text\)/);
  const { forced: [older], rest } = sheet("design/forms.css", /\.fld/);
  assert.match(older, /\{\s*:is\(\.fld, \.srch\):not\(:where\(\.rbk-line > \.fld\)\) \{[^}]*--ground: Field;[^}]*--text: FieldText;[^}]*forced-color-adjust: none;\s*color: FieldText;\s*caret-color: FieldText;/);
  assert.doesNotMatch(rest, /\bField(?:Text)?\b/);
});

test("Find's linked results from the foot of a phone have the Turn Outline's frame and the drawer's scroll bar, no other panel does by it, and a matched word is the system's", () => {
  const css = readFileSync(resolve(SRC, "thread/search/search.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const blocks = css.match(/@media \(forced-colors:active\)\{\n[\s\S]*?\n\}/g) ?? [];
  assert.equal(blocks.length, 1);
  const PANEL = '.th>.lnp.tf-frame[data-mode="sheet"]';
  const said = (block) => [...block.slice(block.indexOf("{") + 1).matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, sel, body]) => [sel.trim(), body]);
  const drawer = said(readFileSync(resolve(SRC, "thread/thread-ergonomics.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "").match(/@media \(forced-colors:active\)\{\n[\s\S]*?\n\}/)[0]).filter(([sel]) => sel.includes(".te-bd"));
  assert.equal(drawer.length, 6);
  // Every rule of the block, in order: the frame, the drawer's own bar on this panel's list, a matched word.
  assert.deepEqual(said(blocks[0]), [
    [PANEL, "box-sizing:border-box;border:1px solid CanvasText;border-bottom:0"],
    ...drawer.map(([sel, body]) => [sel.replace('.te-assets[data-mode="sheet"] .te-bd', `${PANEL} .lnp-bd`), body]),
    ["mark.tf-mk", "background:Mark;color:MarkText"],
  ]);
  assert.match(blocks[0], /\n  @supports selector\(::-webkit-scrollbar\)\{\n/);
  assert.doesNotMatch(css.replace(blocks[0], ""), /\b(?:Canvas|Mark)(?:Text)?\b|forced-color/);
});

test("the Assistant's filled quiet button keeps a filled button's hairline, its link on none", () => {
  const [btn] = sheet("design/assistant.css", /\.lnv/).forced;
  assert.match(btn, /\.asx \.lnv>\.u-btn\.quiet:not\(\.lnlink\) \{\s*box-shadow: inset 0 0 0 1px var\(--u-rule\);\s*\}/);
});

test("a harness's Source is the kit's choice alone: the older `.seg` beside it padded it 4px across and 2px down", () => {
  assert.match(readFileSync(resolve(SRC, "settings/Harnesses.tsx"), "utf8"), /<SegmentedControl class="u-seg hx-seg"/);
});

test("the open rail tile is its fill alone: no bar beside it; a drag's landing mark stays", () => {
  const [rail] = sheet("design/app.css", /\.rail>button\[aria-current\]/).forced;
  assert.match(rail, /\.rail>button\[aria-current\]:not\(\.dpb\)::before \{\s*content: none;\s*\}/);
  assert.match(rail, /\.rail>button\[aria-current\]\.dpb::before,\s*\.bd \.app\.r27>\.rail>button\[aria-current\]\.dpa::after \{\s*background: Highlight;\s*\}/);
});

test("the older dropdown, button and stepper draw their line inside their fill, move nothing, and leave a finger's clear border clear", () => {
  for (const [file, own, edge] of [["design/forms.css", /\.sel\.pd-sel/, "var(--_edge)"], ["design/forms.css", /\.btn\.pri/, "var(--_edge)"], ["design/stepper.css", /\.nst/, "ButtonBorder"]]) {
    const [block] = sheet(file, own).forced;
    assert.ok(block.includes(`box-shadow: inset 0 0 0 1px ${edge} !important;`), `${file} ${own}`);
    assert.doesNotMatch(block, /(?:^|[\s;])(?:border|height|width|padding|margin|min-|max-)[\w-]*:/, `${file} ${own}: nothing moves`);
  }
  // A dropdown's own words stay unpainted where `.sel-v` says them; the options it opens with read in full.
  const [sel] = sheet("design/forms.css", /\.sel\.pd-sel/).forced;
  assert.match(sel, /\.sel\.pd-sel :is\(option, optgroup\) \{\s*-webkit-text-fill-color: FieldText;/);
  assert.doesNotMatch(sel.replace(/\.sel\.pd-sel (?:option|:is\(option)[^{]*\{[^}]*\}/g, ""), /text-fill-color/);
});

test("the wordmark follows the system's dark or light in High Contrast, over Pill's own mode and under the narrow sidebar's buddy", () => {
  /** A selector's weight by its classes, attributes and pseudo-classes (`:where()` none), then its tags. */
  const weight = (s) => { const t = s.replace(/:where\((?:[^()]|\([^()]*\))*\)/g, "").replace(/:not\(([^()]*)\)/g, "$1"); return [(t.match(/\.[\w-]+|\[[^\]]*\]|(?<!:):(?!:)[\w-]+/g) ?? []).length, (t.match(/(?:^|[\s>])[a-z][\w-]*/g) ?? []).length]; };
  const over = (a, b) => a[0] > b[0] || (a[0] === b[0] && a[1] > b[1]);
  const read = (f) => readFileSync(resolve(SRC, f), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const side = read("design/sidebar-ux.css"), vault = read("design/vault.css");
  const swaps = (css) => { const b = (css.match(/@media \(forced-colors: active\) \{[\s\S]*?\n\}/g) ?? []).find((x) => /prefers-color-scheme/.test(x)); return Object.fromEntries([...b.matchAll(/@media \(prefers-color-scheme: (dark|light)\) \{([\s\S]*?)\n  \}/g)].map((m) => [m[1], [...m[2].matchAll(/([^{}]+)\{\s*display: (\w+);\s*\}/g)].map((r) => [r[1].trim(), r[2]])])); };
  for (const [css, name] of [[side, "wmk"], [vault, "vf-wmk"]]) {
    const s = swaps(css);
    // The first drawing is Dark's, the second Light's (ui.tsx `LOCKUP`).
    assert.deepEqual([s.dark, s.light].map((r) => r.map(([sel, d]) => [sel.match(/:(first|last)-child$/)[1], d])), [[["first", "block"], ["last", "none"]], [["first", "none"], ["last", "block"]]], name);
  }
  const mine = weight(swaps(side).dark[0][0]);
  assert.ok(over(mine, weight(".pd[data-mode=paper] .wmk svg:first-child")), "over the boards' swap by mode");
  const buddy = [...side.matchAll(/([^{}]+)\{display:none\}/g)].map((m) => m[1].trim()).filter((s) => /\.wmk>svg$/.test(s));
  assert.ok(buddy.length >= 4, "the narrow steps are read");
  for (const s of buddy) assert.ok(over(weight(s), mine), `under ${s}`);
  assert.ok(over(weight(swaps(vault).dark[0][0]), weight('.vf-page[data-mode="paper"] .vf-foot .vf-wmk svg:last-child')), "the form's, over its own");
});

test("the sidebar's + has no ring under a finger: its clear border is the page's own colour, and only there", () => {
  const { forced, rest } = sheet("shell/sidebar-reorder.css", /\.hh-e>\.add/);
  assert.equal(forced.length, 1);
  assert.match(forced[0], /\{\s*border-color: Canvas;\s*\}/);
  assert.doesNotMatch(rest, /\bCanvas\b/);
});

/** In the page: `__hc(el)` how it is painted, `__sys` the system's colours as this palette has them. */
const PROBE = `(() => {
  const sys = (c) => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:' + c; document.body.append(e); const v = getComputedStyle(e).color; e.remove(); return v; };
  globalThis.__sys = Object.fromEntries(['Canvas', 'ButtonFace', 'ButtonText', 'ButtonBorder', 'Highlight', 'HighlightText', 'GrayText', 'Field', 'FieldText', 'CanvasText'].map((c) => [c, sys(c)]));
  globalThis.__hc = (e) => { if (!e) return null; const s = getComputedStyle(e), r = e.getBoundingClientRect(); return { bg: s.backgroundColor.replace(/^rgba\\(\\d+, \\d+, \\d+, 0\\)$/, 'rgba(0, 0, 0, 0)'), ink: s.color, shadow: s.boxShadow, opacity: s.opacity, h: Math.round(r.height * 10) / 10, w: Math.round(r.width * 10) / 10, border: [s.borderTopWidth, s.borderRightWidth, s.borderBottomWidth, s.borderLeftWidth].map(parseFloat), edge: s.borderTopColor }; };
  return globalThis.__sys;
})()`;
/** Whether a colour is a light one: the palette the system was asked for. */
const light = (c) => c.match(/[\d.]+/g).slice(0, 3).reduce((n, x) => n + Number(x), 0) > 382;
/** How the browser says a colour that is not drawn. */
const CLEAR = "rgba(0, 0, 0, 0)";
const HAIR = (colour) => `${colour} 0px 0px 0px 1px inset`;
/** A field's line while it is typed in. */
const LINE = (colour) => `${colour} 0px 0px 0px 2px inset`;
const read = (app, sel) => app.run(`__hc([...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length))`);
/** `sel` pressed, then given the focus as a keyboard gives it, and read while it has it. */
const focused = (app, sel, press) =>
  app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length); if (${!!press}) e.click(); e.focus({ focusVisible: true }); return { on: document.activeElement === e, ...__hc(e) }; })()`);
/** WCAG's contrast of two opaque colours, as the browser says them. */
const contrast = (a, b) => {
  const l = (c) => c.match(/[\d.]+/g).slice(0, 3).map((n) => n / 255).map((n) => (n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)).reduce((t, n, i) => t + n * [0.2126, 0.7152, 0.0722][i], 0);
  const [x, y] = [l(a), l(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
const paint = ({ bg, ink, shadow }) => ({ bg, ink, shadow });

/**
 * An ask's options (Options.tsx), one answer or several, taken and not; a toast's part still asked; the Assistant's done
 * mark: each drawn by a ring that is a shadow, which High Contrast takes away. Mounted as the app writes them.
 */
const RINGED = `(() => {
  const option = (several, on) => '<label class="aop-o"><input type="' + (several ? 'checkbox' : 'radio') + '"' + (on ? ' checked' : '') + '><span class="aop-m" aria-hidden="true"><svg class="ic" viewBox="0 0 24 24"><use href="#i-check"></use></svg></span><span class="aop-t"><span class="aop-l"><b>Keep it</b></span></span></label>';
  const w = document.createElement('div');
  w.style.cssText = 'position:fixed;inset:0;z-index:99';
  w.innerHTML = [false, true].map((s) => '<fieldset class="aop"' + (s ? ' data-several' : '') + '><div class="aop-list">' + option(s, true) + option(s, false) + '</div></fieldset>').join('') + '<ul class="u-toast-parts"><li class="u-toast-part"><span class="u-toast-part-mark"></span></li></ul><span class="uw-mark"></span>';
  // In the app's own frame: outside it an icon has no style at all.
  document.querySelector('.bd .app').append(w);
  const ring = (e) => { const s = getComputedStyle(e, '::before'); return { fill: s.backgroundColor, ring: s.boxShadow }; };
  const out = {
    options: [...w.querySelectorAll('.aop-o')].map((o) => { const m = o.querySelector('.aop-m'), t = getComputedStyle(m.querySelector('.ic')); return { on: o.querySelector('input').checked, ...ring(m), tick: t.stroke, seen: t.visibility }; }),
    part: ring(w.querySelector('.u-toast-part-mark')).ring, done: ring(w.querySelector('.uw-mark')).ring,
  };
  w.remove();
  return out;
})()`;
async function drawnHold(app, sys, tag) {
  const { options, part, done } = await app.run(RINGED);
  assert.equal(options.length, 4, tag);
  for (const [i, o] of options.entries()) {
    const at = `${tag}: ${i < 2 ? "one answer" : "several"}, ${o.on ? "taken" : "not taken"}`, ink = o.on ? sys.Highlight : sys.CanvasText;
    assert.deepEqual([o.fill, o.ring], [o.on ? sys.Highlight : sys.Canvas, `${ink} 0px 0px 0px 1.5px inset`], at);
    assert.equal(o.seen, o.on ? "visible" : "hidden", at);
    if (o.on) assert.equal(o.tick, sys.HighlightText, `${at}: its tick stands out of its fill`);
  }
  assert.deepEqual([part, done], [`${sys.CanvasText} 0px 0px 0px 1.5px inset`, `${sys.CanvasText} 0px 0px 0px 2px inset`], `${tag}: a part still asked, and the done mark`);
}

/** New project's sheet, its name one of the kit's fields; a proposed project on its ask's page, its name and icon an ask's;
    Voice's two text areas, on a fill of their own: Cleanup's prompt, and the vocabulary's Or paste. */
const NAME = ".u-sheet.np-sh .u-input.np-name";
const AREA = ".us-page .u-set-voice textarea.u-set-area";
const newProject = ROUTES({}).find((r) => r.name === "new-project");
const HOME = { hash: "", ready: `!!document.querySelector('.col, .main')` };
const IMPORT = `[...document.querySelectorAll('.us-page .u-set-voice button')].find((b) => b.textContent.trim() === 'Import CSV')`;
/** Each page with a field or an icon: how it is reached, and on it each one's fill and ink of the system's. */
const FIELDS = [
  { ...HOME, press: () => newProject.open, fields: [[NAME, "Field", "FieldText"]] },
  { ...HOME, press: (ask) => `__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ask)} } })`, fields: [[".aki-ps-h input.aki-in", "Field", "FieldText"], [".aki-ps-h > .aki-icon", "ButtonFace", "ButtonText"]] },
  { hash: "#/settings/voice", ready: `!!document.querySelector(${J(AREA)})`, fields: [[AREA, "Field", "FieldText"]] },
  { hash: "#/settings/voice/vocabulary", ready: `!!${IMPORT}`, press: () => `${IMPORT}.click()`, fields: [[AREA, "Field", "FieldText"]] },
];
async function openFields(app, o, { hash, ready, press, fields }, ask) {
  await at(app, { ...o, hash, ready });
  if (press) await app.run(`(${press(ask)}, true)`);
  await app.until(fields.map(([sel]) => `!!document.querySelector(${J(sel)})`).join(" && "), 30_000);
  await app.run(`(document.activeElement?.blur(), true)`);
  await app.run(`new Promise((r) => setTimeout(() => r(true), 600))`);
  return app.run(PROBE);
}
/** The fields and the icon, normal then forced, in the palette of the app's mode and in the other (the app keeps its own
    mode whatever the system's): the same size, an edge only there, kept focused; dead and empty in grey. */
async function fieldsHold(app, o, ask, tag) {
  for (const page of FIELDS) {
    await openFields(app, { ...o, forced: false }, page, ask);
    const was = [];
    for (const [sel] of page.fields) {
      const e = await read(app, sel);
      assert.ok(e, `${tag}: ${sel} is drawn`);
      assert.equal(e.shadow, "none", `${tag}: ${sel} is flat without High Contrast`);
      was.push([e.w, e.h, ...e.border]);
    }
    for (const scheme of MODES) {
      const sys = await openFields(app, { ...o, scheme, forced: true }, page, ask);
      assert.deepEqual([light(sys.Field), light(sys.FieldText)], [scheme !== "ink", scheme === "ink"], `${tag}: the ${scheme} palette asked for`);
      for (const [i, [sel, bg, ink]] of page.fields.entries()) {
        const at = `${tag}, ${scheme} palette: ${page.hash} ${sel}`;
        const e = await read(app, sel);
        // In a sheet, its border (1px a side, but on a phone) is taken from what it holds: a field as wide as it is 2 less.
        const [w, ...rest] = was[i];
        assert.deepEqual([e.w, e.h, ...e.border], [sel === NAME && o.view !== "phone" ? w - 2 : w, ...rest], `${at} moves nothing`);
        const want = { bg: sys[bg], ink: sys[ink], shadow: HAIR(sys.ButtonBorder) };
        assert.deepEqual(paint(e), want, at);
        const f = await focused(app, sel, false);
        assert.deepEqual([f.on, paint(f)], [true, bg === "Field" ? { ...want, shadow: LINE(sys.Highlight) } : want], `${at} focused: a field's line alone, thicker and the selection's; the icon, a button, as it was`);
        assert.deepEqual([f.w, f.h], [e.w, e.h], `${at} focused moves nothing`);
        const [dead, hint] = await app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length); const c = e.cloneNode(true); c.disabled = true; e.after(c); const d = __hc(c); c.remove(); const p = getComputedStyle(e, '::placeholder'); return [d, e.placeholder ? { ink: p.color, opacity: p.opacity } : null]; })()`);
        assert.deepEqual([dead.bg, dead.ink, dead.shadow, dead.opacity], [sys[bg], sys.GrayText, HAIR(sys.GrayText), "1"], `${at} disabled`);
        if (hint) assert.deepEqual(hint, { ink: sys.GrayText, opacity: "1" }, `${at}'s placeholder`);
      }
    }
  }
}

/** A count's page, a secret's ask and Fresh after's pill (put in the page as Lines.tsx draws it: a channel's own page needs
    a machine): each is one pill, its field bare in it. */
const WRAPPED = [
  [".us-page .us-step", ".us-step-n", () => ({ hash: "#/settings/general/snooze/hour", ready: `!!document.querySelector('.us-page .us-step > .us-step-n')` })],
  [".main.akv .um-secret-box", ".um-secret-in", (secret) => ({ hash: `#/inbox/${secret}`, ready: `!!document.querySelector('.main.akv[data-ask="${secret}"] .um-secret-in')` })],
  [".asx > .lnnum", ".u-input", () => ({ hash: "", ready: `!!document.querySelector('.col, .main')` })],
];
/** An ask for a secret, from a thread of its own: its value goes in one covered field. */
const seedSecret = (hub) => {
  const out = cmd(hub, "ask.raise", { title: "Add a token for the release", context: "The release pipeline needs it to push the tagged build.", parts: [{ id: "s", kind: "secret", name: "release-token", what: "A token to push the release with", service: "GitHub" }] }, madeId(cmd(hub, "thread.create", { title: "Release token" })));
  const id = askOf(out)?.id;
  if (!id) throw new Error(`the secret was not asked for: ${J(out).slice(0, 400)}`);
  return id;
};
/** Each wrapped field, normal then forced: the edge is the pill's alone, at rest, focused and dead; nothing moves. */
async function wrappedHold(app, o, secret, tag) {
  for (const [pill, inner, page] of WRAPPED) {
    const field = `${pill} ${inner}`;
    const open = async (forced) => {
      await at(app, { ...o, forced, ...page(secret) });
      if (pill.endsWith(".lnnum")) await app.run(`(() => { const d = document.createElement('div'); d.className = 'asx'; d.style.cssText = 'position:fixed;top:0;left:0;z-index:99'; d.innerHTML = '<span class="lnnum"><input class="u-input" type="number" placeholder="Never"></span>'; (document.querySelector('.bd') ?? document.body).append(d); return true; })()`);
      await app.run(`(document.activeElement?.blur(), true)`);
      return app.run(PROBE);
    };
    await open(false);
    const [was, bare] = [await read(app, pill), await read(app, field)];
    assert.ok(was && bare, `${tag}: ${pill} is drawn`);
    assert.deepEqual([was.shadow, bare.shadow], ["none", "none"], `${tag}: ${pill} is flat without High Contrast`);
    const sys = await open(true);
    const [now, own] = [await read(app, pill), await read(app, field)];
    assert.deepEqual([[now.w, now.h, ...now.border], [own.w, own.h, ...own.border]], [[was.w, was.h, ...was.border], [bare.w, bare.h, ...bare.border]], `${tag}: ${pill} moves nothing`);
    assert.deepEqual(paint(now), { bg: sys.Field, ink: sys.FieldText, shadow: HAIR(sys.ButtonBorder) }, `${tag}: ${pill} is the field`);
    assert.deepEqual([own.shadow, own.bg, own.ink], ["none", CLEAR, sys.FieldText], `${tag}: ${field} draws no second edge`);
    for (const b of await app.run(`[...document.querySelectorAll(${J(`${pill} button:not(:disabled)`)})].filter((e) => e.getClientRects().length).map(__hc)`)) assert.equal(b.ink, sys.ButtonText, `${tag}: ${pill}'s presses are the system's`);
    const f = await focused(app, field, false);
    assert.deepEqual([f.on, f.shadow, paint(await read(app, pill))], [true, "none", { ...paint(now), shadow: LINE(sys.Highlight) }], `${tag}: ${pill} says its field is focused, the field in it still bare`);
    // Only a count can be dead: a secret's field is read-only while it is sent, and Fresh after's never is.
    if (inner !== ".us-step-n") continue;
    const dead = await app.run(`(() => { const p = [...document.querySelectorAll(${J(pill)})].find((e) => e.getClientRects().length), c = p.cloneNode(true); c.querySelector(${J(inner)}).disabled = true; p.after(c); const r = [__hc(c).shadow, __hc(c.querySelector(${J(inner)})).shadow]; c.remove(); return r; })()`);
    assert.deepEqual(dead, [HAIR(sys.GrayText), "none"], `${tag}: ${pill} disabled`);
  }
}

const SEG = ".us-page .hx-seg";
const ON = `${SEG} > button[aria-checked="true"]`;
const OFF = `${SEG} > button[aria-checked="false"]`;
const NAV = ".us-side-row";
const PLAIN = ".us-page .u-btn:not(.pri, .quiet, .danger, :disabled, [aria-disabled=true])";

/** A View on the kit in High Contrast: every way a choice says it is made and every button, at rest, pointed at and focused. */
async function viewHolds(app, o, tag) {
  await at(app, { ...o, ...VIEW });
  const { run, hold } = await openView(app, media(o));
  const sys = await run(PROBE);
  const all = await run(`({ on: matchMedia('(forced-colors: active)').matches, mode: document.documentElement.dataset.mode, page: ['--u-text', '--u-panel'].map((t) => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:var(' + t + ')'; document.body.append(e); const c = getComputedStyle(e).color; e.remove(); return c; }), segs: [...document.querySelectorAll('.u-seg')].map((s) => [__hc(s), ...[...s.children].map(__hc)]), btns: [...document.querySelectorAll('.acts > .u-btn')].map(__hc) })`);
  assert.deepEqual([all.on, all.mode], [true, o.mode === "ink" ? "dark" : "light"], `${tag}: High Contrast on, in the app's mode`);
  // The palette is the system's, never the app's: what the app's own tones would leak shows as neither.
  assert.deepEqual([light(sys.ButtonText), light(sys.ButtonFace)], o.scheme === "ink" ? [true, false] : [false, true], `${tag}: the palette asked for`);
  for (const own of all.page) assert.ok(!Object.values(sys).includes(own), `${tag}: a tone of the app's (${own}) is told from the system's`);

  assert.equal(all.segs.length, 4);
  for (const [t, made, other] of all.segs) {
    assert.deepEqual([t.bg, t.edge, t.border], [sys.Canvas, sys.ButtonBorder, [1, 1, 1, 1]], `${tag}: the track`);
    assert.equal(t.h, o.finger ? 48 : 32, `${tag}: as high as without it`);
    assert.deepEqual([made.bg, made.ink, other.bg, other.ink], [sys.Highlight, sys.HighlightText, CLEAR, sys.ButtonText], `${tag}: the choice made and another`);
  }
  const shut = all.segs[0][3];
  assert.deepEqual([shut.bg, shut.ink], [CLEAR, sys.GrayText], `${tag}: a choice that cannot be made`);
  const [pri, plain, quiet, danger, soft, line, off1, off2] = all.btns.map((b) => [b.bg, b.ink, b.edge]);
  assert.deepEqual(pri, [sys.Highlight, sys.HighlightText, CLEAR], `${tag}: the primary`);
  for (const [name, b] of Object.entries({ plain, danger, soft, line })) assert.deepEqual(b, [sys.ButtonFace, sys.ButtonText, sys.ButtonBorder], `${tag}: ${name}`);
  assert.deepEqual(quiet, [CLEAR, sys.ButtonText, CLEAR], `${tag}: the quiet one`);
  for (const d of [off1, off2]) assert.deepEqual(d, [sys.ButtonFace, sys.GrayText, sys.GrayText], `${tag}: disabled`);

  // Under the pointer and in focus a choice keeps its own ink and fill, each way it is written.
  await run(`document.querySelector('[data-on="true"]').setAttribute('aria-disabled', 'true')`);
  const states = { hover: ["hover"], focus: ["focus", "focus-visible"] };
  for (const [sel, bg, ink] of [
    ['[aria-pressed="true"]', sys.Highlight, sys.HighlightText],
    ['[role="tab"][aria-selected="true"]', sys.Highlight, sys.HighlightText],
    ['[aria-pressed="false"]:not(:disabled)', CLEAR, sys.ButtonText],
    ['[role="tab"][aria-selected="false"]', CLEAR, sys.ButtonText],
    ['[aria-pressed="false"]:disabled', CLEAR, sys.GrayText],
    ['[data-on="true"][aria-disabled="true"]', sys.GrayText, sys.Canvas],
  ])
    for (const [state, forced] of Object.entries(states)) {
      await hold(`.u-seg > ${sel}`, forced);
      const e = await run(`__hc(document.querySelector(${J(`.u-seg > ${sel}`)}))`);
      assert.deepEqual([e.bg, e.ink], [bg, ink], `${tag}: ${sel} in ${state}`);
      await hold(`.u-seg > ${sel}`, []);
    }
  // A word a View sets inside a choice in the second colour or the fault's (Creative Matrix's states) takes the choice's ink.
  for (const [sel, ink] of [
    ['[aria-pressed="true"]', sys.HighlightText],
    ['[aria-pressed="false"]:not(:disabled)', sys.ButtonText],
    ['[aria-pressed="false"]:disabled', sys.GrayText],
    ['[data-on="true"][aria-disabled="true"]', sys.Canvas],
  ]) {
    const words = await run(`(() => { const e = document.querySelector(${J(`.u-seg > ${sel}`)}); return ['--u-text-2', '--u-fault'].map((t) => { const w = document.createElement('span'); w.style.color = 'var(' + t + ')'; w.textContent = 'word'; e.append(w); const c = getComputedStyle(w).color; w.remove(); return c; }); })()`);
    assert.deepEqual(words, [ink, ink], `${tag}: words inside ${sel}`);
  }
  // The quiet button has no fill to say it is pointed at or in focus: its edge does (which also shows the states held).
  for (const [state, forced] of Object.entries(states)) {
    await hold(".acts > .u-btn.quiet", forced);
    const e = await run(`__hc(document.querySelector('.acts > .u-btn.quiet'))`);
    assert.deepEqual([e.bg, e.ink, e.edge], [sys.ButtonFace, sys.ButtonText, sys.ButtonBorder], `${tag}: the quiet one in ${state}`);
    await hold(".acts > .u-btn.quiet", []);
  }
}

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast tells the choice, the page and the buttons apart, at rest and focused; without it nothing is drawn`, { skip: !live && "CHROME is not set" }, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      seedView(app);
      const ids = v.finger ? null : seed(app);
      const ask = seedAsks(app.hub, app.world.projects[0]).accounting.id;
      const secret = seedSecret(app.hub);
      const sizes = {};
      for (const mode of MODES) {
        // The control first: no edge, no shadow; its sizes are High Contrast's too.
        for (const forced of [false, true]) {
          const tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}`;
          await at(app, { ...v, mode, forced, ...HARNESS });
          const sys = await app.run(PROBE);
          const [track, on, off, btn] = [await read(app, SEG), await read(app, ON), await read(app, OFF), await read(app, PLAIN)];
          assert.ok(track && on && off && btn, `${tag}: a choice and a button are drawn`);
          const nav = v.view === "phone" ? null : { on: await read(app, `${NAV}[aria-current="page"]`), off: await read(app, `${NAV}:not([aria-current])`) };
          // The Source choice is the kit's own: as far from its track across as down.
          assert.deepEqual(await app.run(`(() => { const s = getComputedStyle(document.querySelector(${J(SEG)})); return [s.paddingTop, s.paddingRight, s.paddingBottom, s.paddingLeft]; })()`), ["2px", "2px", "2px", "2px"], `${tag}: the track's padding`);
          const size = [track, on, off, btn, nav?.on, nav?.off].map((e) => e && [e.w, e.h, ...e.border]);
          if (!forced) {
            sizes[mode] = size;
            for (const e of [track, on, off, btn, nav?.on, nav?.off]) if (e) assert.equal(e.shadow, "none", `${tag}: flat`);
            assert.deepEqual(track.border, [0, 0, 0, 0], tag);
            continue;
          }
          assert.deepEqual(size, sizes[mode], `${tag}: nothing moves`);
          if (v.finger) assert.deepEqual([btn.h, btn.border[0]], [44, btn.border[2]], `${tag}: a finger's button is 44 with its clear edge`);
          if (v.finger) assert.ok(btn.border[0] > 0, `${tag}: the pill it paints is less than its box`);

          assert.deepEqual(paint(track), { bg: sys.Canvas, ink: track.ink, shadow: HAIR(sys.ButtonBorder) }, `${tag}: the track`);
          assert.deepEqual(paint(on), { bg: sys.Highlight, ink: sys.HighlightText, shadow: "none" }, `${tag}: the choice made`);
          assert.equal(off.ink, sys.ButtonText, `${tag}: another choice`);
          assert.notEqual(on.bg, off.bg);
          assert.notEqual(on.ink, off.ink);
          assert.deepEqual(paint(btn), { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }, `${tag}: a button`);
          if (nav) {
            assert.deepEqual([nav.on.bg, nav.on.ink], [sys.Highlight, sys.HighlightText], `${tag}: the page shown`);
            assert.notEqual(nav.on.bg, nav.off.bg);
            assert.notEqual(nav.on.ink, nav.off.ink);
            // Each row's mark is drawn in its row's own ink, never the app's.
            const mark = (row) => read(app, `${NAV}${row} > .us-side-ic:not(.pic)`);
            assert.deepEqual([(await mark(`[aria-current="page"]`)).ink, (await mark(":not([aria-current])")).ink], [sys.HighlightText, sys.ButtonText], `${tag}: the marks`);
          }
          await drawnHold(app, sys, tag);
          const keeps = async (sel, rest, press) => {
            const f = await focused(app, sel, press);
            assert.equal(f.on, true, `${tag}: ${sel} has the focus`);
            assert.deepEqual(paint(f), paint(rest), `${tag}: ${sel} keeps it focused`);
          };
          await keeps(ON, on, true);
          await keeps(PLAIN, btn, false);

          // What cannot be pressed: the system's disabled ink, undimmed, on the button (either way it is said) and the choice.
          for (const how of ["disabled", "aria-disabled"]) {
            const d = await app.run(`(() => { const b = [...document.querySelectorAll(${J(PLAIN)})].find((e) => e.getClientRects().length); const c = b.cloneNode(true); c.setAttribute(${J(how)}, 'true'); b.after(c); const plain = __hc(c); c.classList.add('pri'); const pri = __hc(c); c.remove(); return { plain, pri }; })()`);
            for (const e of [d.plain, d.pri]) assert.deepEqual([e.bg, e.ink, e.shadow, e.opacity], [sys.ButtonFace, sys.GrayText, HAIR(sys.GrayText), "1"], `${tag}: ${how}`);
          }
          // The kit's own (`Seg` with `disabled`) says it by aria-disabled alone.
          for (const how of ["disabled", "aria-disabled"]) {
            const dead = await app.run(`(() => { const s = document.querySelector(${J(SEG)}).cloneNode(true); document.querySelector(${J(SEG)}).after(s); for (const b of s.querySelectorAll('button')) b.setAttribute(${J(how)}, 'true'); const r = [...s.querySelectorAll('button')].map((b) => [b.getAttribute('aria-checked') === 'true', __hc(b)]); s.remove(); return r; })()`);
            assert.deepEqual(dead.map(([made]) => made).sort(), [false, true], `${tag}: one made, one not`);
            for (const [made, e] of dead) assert.deepEqual([e.bg, e.ink], made ? [sys.GrayText, sys.Canvas] : [CLEAR, sys.GrayText], `${tag}: ${how}, a choice ${made ? "made" : "not made"}`);
          }

          // Last on this page: pressed, the page shown in Settings' list opens Models' own first page.
          if (nav) await keeps(`${NAV}[aria-current="page"]`, nav.on, true);

          // The setup sheet: its primary button beside its second one, and a choice with no older class beside it.
          await at(app, { ...v, mode, forced, ...SETUP });
          await app.run(PROBE);
          const lead = await read(app, ".us-page .u-btn.pri");
          assert.deepEqual([lead.bg, lead.ink], [sys.Highlight, sys.HighlightText], `${tag}: the primary button`);
          assert.notEqual(lead.bg, btn.bg);
          await openSetup(app);
          for (const b of await app.run(`[...document.querySelectorAll('.u-sheet .u-sheet-f .u-btn:not(.quiet, :disabled, [aria-disabled=true])')].map((e) => [e.matches('.pri'), __hc(e)])`))
            assert.deepEqual(paint(b[1]), b[0] ? { bg: sys.Highlight, ink: sys.HighlightText, shadow: HAIR(CLEAR) } : { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }, `${tag}: the sheet's foot`);
          assert.equal((await read(app, '.u-sheet .u-seg > button[aria-checked="true"]')).bg, sys.Highlight, `${tag}: the sheet's choice`);

          // A composer's chips: whole pills, the words on them the system's.
          await at(app, { ...v, mode, forced, ...COMPOSER });
          await openComposer(app);
          await app.run(PROBE);
          const chips = await app.run(`[...document.querySelectorAll('.comp .u-btn:is(.u-mp-chip, .u-mp-place):not(:disabled, [aria-disabled=true])')].filter((e) => e.getClientRects().length).map(__hc)`);
          assert.ok(chips.length, `${tag}: a chip is drawn`);
          for (const c of chips) assert.deepEqual(paint(c), { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }, `${tag}: a chip`);

          // The desktop's page numbers (a finger has none).
          if (ids) {
            const pages = ROUTES(ids).find((r) => r.name === "provider");
            await at(app, { ...v, mode, forced, hash: pages.hash, ready: `${pages.ready} && !!document.querySelector('.us-page .ppg .ppi[aria-current="page"]')` });
            await app.run(PROBE);
            const page = await read(app, '.us-page .ppg .ppi[aria-current="page"]');
            assert.deepEqual([page.bg, page.ink], [sys.Highlight, sys.HighlightText], `${tag}: the page number shown`);
          }

          await fieldsHold(app, { ...v, mode }, ask, tag);
          await wrappedHold(app, { ...v, mode }, secret, tag);

          // A View on the kit, High Contrast's palette as the app's mode and the other way round.
          for (const scheme of MODES) await viewHolds(app, { ...v, mode, scheme, forced }, `${tag}, a View in the ${scheme === "ink" ? "dark" : "light"} palette`);
        }
      }
    } finally {
      await app.close();
    }
  });

/** In the page: every field in sight, what draws its pill and the bare ones in one: which it is, how it is painted, whether a pill round it has a hairline too. */
const PILLS = `(() => {
  const PILL = '.u-search, .us-step, .lnnum, .um-secret-box, .u-input, .fld, .srch';
  const BARE = '.us-step-n, .um-secret-in, .lnnum > .u-input';
  const hair = (e, p) => { const s = getComputedStyle(e, p).boxShadow; return s === 'none' ? null : s; };
  return [...document.querySelectorAll(PILL)].filter((e) => e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden').map((e) => {
    // A sheet's sticky search paints its fill, and its edge, on its ::after.
    const over = e.matches('.u-sheet-b > .u-search') ? '::after' : undefined;
    const s = getComputedStyle(e), typed = e.matches('input, textarea') ? e : e.querySelector('input, textarea');
    let up = false;
    for (let p = e.parentElement; p; p = p.parentElement) if (p.matches(PILL) && hair(p)) up = true;
    return { is: e.tagName.toLowerCase() + '.' + [...e.classList].join('.'), sheet: !!e.closest('.u-sheet-in'), kind: e.matches('.u-search') ? 'search' : e.matches('.fld, .srch') ? 'older' : e.matches('textarea') ? 'area' : e.matches('.u-input') ? 'input' : e.classList[0], bare: e.matches(BARE), off: !!typed?.disabled, hair: hair(e, over), own: over ? hair(e) : null, bg: getComputedStyle(e, over).backgroundColor, ink: typed ? getComputedStyle(typed).color : s.color, caret: typed ? getComputedStyle(typed).caretColor : null, inner: typed && typed !== e ? [getComputedStyle(typed).backgroundColor, typed.matches('.us-step-n') ? null : hair(typed)] : null, up, borders: [s.borderTopWidth, s.borderRightWidth, s.borderBottomWidth, s.borderLeftWidth].map(parseFloat), edge: s.borderTopColor, h: Math.round(e.getBoundingClientRect().height * 10) / 10, w: Math.round(e.getBoundingClientRect().width * 10) / 10 };
  });
})()`;
const SHEET = ".u-sheet-in";
/** In the page: the sheet, its grab and a word in it. */
const EDGE = `(() => { const e = [...document.querySelectorAll('${SHEET}')].filter((x) => x.getClientRects().length).at(-1), s = getComputedStyle(e), g = e.querySelector(':scope > .u-grab'); return { borders: ['Top', 'Right', 'Bottom', 'Left'].map((x) => parseFloat(s['border' + x + 'Width'])), edge: s.borderTopColor, adjust: s.forcedColorAdjust, inside: getComputedStyle(e.querySelector('h2')).forcedColorAdjust, grab: g && g.getClientRects().length ? getComputedStyle(g).backgroundColor : null, past: e.scrollWidth - e.clientWidth, box: [Math.round(e.getBoundingClientRect().width), Math.round(e.getBoundingClientRect().height)] }; })()`;

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast shows where one is, each field's edge once and a sheet's edge; without it nothing is drawn`, { skip: !live && "CHROME is not set" }, async (t) => {
    const phone = v.view === "phone";
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const all = Object.fromEntries(Object.entries(scenes(seedScenes(app))).map(([k, f]) => [k, f(phone, v.finger)]));
      const seen = {};
      for (const mode of MODES)
        for (const forced of [false, true]) {
          const tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}`;
          const to = async (scene) => (await atScene(app, { ...v, mode, forced }, scene), app.run(PROBE));

          // 1. Where one is: the open one and one that is not, at rest, then with the focus.
          const place = async (what, sel, other, { mark = false } = {}) => {
            const [on, off] = [await read(app, sel), other && (await read(app, other))];
            assert.ok(on && (off || !other), `${tag}: ${what}: the open one ${J(on)} and another ${J(off)}`);
            const sys = await app.run("__sys");
            if (!forced) return assert.notEqual(on.bg, sys.Highlight, `${tag}: ${what} has no system colour`);
            assert.deepEqual([on.bg, on.ink], [sys.Highlight, sys.HighlightText], `${tag}: ${what}`);
            if (off) assert.ok(off.bg !== on.bg && off.ink !== on.ink, `${tag}: ${what} is told from the others: ${J(off)}`);
            // All it says is in the selection's ink, or the selection's colour on a fill of that ink (a count).
            const inks = await app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length); return [...e.querySelectorAll('*')].filter((x) => !x.closest('.sr, .u-sr, svg *') && x.getClientRects().length && (x.matches('svg') || [...x.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()))).map((x) => { let p = x, bg; do { bg = getComputedStyle(p).backgroundColor; p = p.parentElement; } while (bg === '${CLEAR}' && p); return [x.getAttribute('class') ?? x.tagName, getComputedStyle(x).color, bg]; }); })()`);
            for (const [cls, ink, bg] of inks) assert.ok((ink === sys.HighlightText && bg === sys.Highlight) || (ink === sys.Highlight && bg === sys.HighlightText), `${tag}: ${what}: ${cls} reads ${ink} on ${bg}`);
            if (mark) assert.equal(await app.run(`getComputedStyle([...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length), '::before').content`), "none", `${tag}: ${what} has no bar beside it`);
            const f = await focused(app, sel, false);
            assert.equal(f.on, true, `${tag}: ${what} has the focus`);
            assert.deepEqual([f.bg, f.ink], [on.bg, on.ink], `${tag}: ${what} keeps it focused`);
          };
          /** What stands beside the open row, each drawn: its ink, its own fill (none), and no patch of the page's colour behind its words (an icon has none: every browser's own sheet says `preserve-parent-color` on it). */
          const beside = async (what, sel) => {
            const at = await app.run(`[...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden').map((e) => { const s = getComputedStyle(e); return [s.color, s.backgroundColor, e.matches('svg') ? 'none' : s.forcedColorAdjust]; })`);
            assert.ok(at.length, `${tag}: ${what} is drawn`);
            const sys = await app.run("__sys");
            for (const x of at) assert.deepEqual(x, [sys.HighlightText, CLEAR, "none"], `${tag}: ${what}`);
          };
          await to(all.nav);
          await place("Home's tile", ".rail > button.hmi[aria-current]", ".rail > button:not([aria-current])", { mark: true });
          if (phone) await place("the dock's tab", '.u-dock-b[aria-current="page"]', ".u-dock-b:not([aria-current], .u-dock-new)");
          else await place("the open View's row", '.col .row.vw-row[aria-current="page"]', ".col .row:not([aria-current])");
          await to(all.project);
          await place("a project's tile", ".rail > button[data-project][aria-current]", ".rail > button:not([aria-current])", { mark: true });
          if (!phone) {
            await place("the project's open row", ".col .row[aria-current]", ".col .row:not([aria-current])");
            const add = await read(app, ".col .hh-e > .add");
            assert.ok(add, `${tag}: a + is drawn`);
            if (v.finger) assert.deepEqual([add.w, add.h, add.border], [44, 44, [6, 4, 6, 8]], `${tag}: a finger's + is 44 with its clear edge`);
            if (v.finger) assert.equal(add.edge, forced ? (await app.run("__sys")).Canvas : CLEAR, `${tag}: no ring round the +`);

            // An open discussion: at rest its time, under a mouse its actions, swept and swiped.
            const ROW = `${OPEN_DISCUSSION} > .row`;
            await to(all.discussion);
            await place("the open discussion", ROW, ".col li.trw > .row:not([aria-current])");
            if (forced) {
              await app.run(`(document.activeElement?.blur(), true)`);
              const sys = await app.run("__sys");
              await beside("a discussion's time", `${OPEN_DISCUSSION} > .tr-at`);
              // A snoozed one's wake time stands where the time does: the same place, its own class.
              await app.run(`(() => { const t = document.querySelector(${J(`${OPEN_DISCUSSION} > .tr-at`)}); t.className = 'wk num'; return true; })()`);
              await beside("a discussion's wake time", `${OPEN_DISCUSSION} > .wk`);
              await app.run(`(() => { document.querySelector(${J(`${OPEN_DISCUSSION} > .wk`)}).className = 'tr-at num'; return true; })()`);
              const title = async (state) => assert.deepEqual(await app.run(`(() => { const r = document.querySelector(${J(ROW)}); return [getComputedStyle(r).backgroundColor, getComputedStyle(r.querySelector('.one')).color]; })()`), [sys.Highlight, sys.HighlightText], `${tag}: the open discussion's title, ${state}`);
              if (!v.finger) {
                const ACTS = `${OPEN_DISCUSSION} > .ra > .ib`;
                const acts = () => app.run(`[...document.querySelectorAll(${J(ACTS)})].filter((e) => e.getClientRects().length).map((e) => { const s = getComputedStyle(e); return [e.className, s.color, s.backgroundColor, getComputedStyle(e.querySelector('svg')).stroke]; })`);
                await hover(app, `${OPEN_DISCUSSION} .one`);
                await title("under a mouse");
                const rest = await acts();
                assert.ok(rest.length >= 2, `${tag}: its actions show under a mouse: ${J(rest)}`);
                for (const [cls, ...x] of rest) assert.deepEqual(x, [sys.HighlightText, CLEAR, sys.HighlightText], `${tag}: ${cls} at rest on the row`);
                const plate = await app.run(`(() => { const s = getComputedStyle(document.querySelector(${J(`${OPEN_DISCUSSION} > .ra`)}), '::before'); return [s.backgroundColor, s.backgroundImage]; })()`);
                assert.deepEqual(plate, [sys.Canvas, `linear-gradient(${sys.Highlight}, ${sys.Highlight})`], `${tag}: they stand on the row's own tone, whole, never faded`);
                // Drawn at all, and down to the first line's foot (`--ra-foot`): 6 over a line of 20, a finger's 12.
                const drawn = await app.run(`(() => { const s = getComputedStyle(document.querySelector(${J(`${OPEN_DISCUSSION} > .ra`)}), '::before'); return [s.content, s.height, matchMedia('(pointer: coarse)').matches]; })()`);
                assert.deepEqual(drawn.slice(0, 2), ['""', drawn[2] ? "32px" : "26px"], `${tag}: that tone is painted, as tall as the first line`);
                const tick = await hover(app, `${OPEN_DISCUSSION} > .ra > .stl`);
                const lit = (await acts()).filter(([, , bg]) => bg !== CLEAR);
                assert.deepEqual(lit.map(([, ...x]) => x), [[sys.Highlight, sys.HighlightText, sys.Highlight]], `${tag}: the one pointed at is turned round`);
                // Its tick drawn over the next row, held: both are swept. Escape lets go, and settles nothing.
                const [x, y] = [tick.x + tick.w / 2, tick.y + tick.h / 2];
                const to = await app.run(`(() => { const all = [...document.querySelectorAll('.col li.trw')].filter((e) => e.getClientRects().length), i = all.findIndex((e) => e.matches(${J(OPEN_DISCUSSION)})), r = (all[i + 1] ?? all[i - 1]).getBoundingClientRect(); return r.top + r.height / 2; })()`);
                await mouse(app, "mousePressed", x, y, 1);
                for (let i = 1; i <= 12; i++) (await mouse(app, "mouseMoved", x - 5 * i, y + ((to - y) * i) / 12, 1), await wait(16));
                await app.until(`!!document.querySelector('.col li.trw.swept > .row[aria-current]')`, 3_000);
                await wait(250);
                await title("swept");
                for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
                await mouse(app, "mouseReleased", x - 60, to, 0);
                await away(app);
              } else {
                await to(all.swiped);
                await title("swiped");
                // Its tray's pills, each a fill of its own (`::before`) under its glyph and word.
                const tray = await app.run(`[...document.querySelectorAll(${J(`${OPEN_DISCUSSION} > .ra .ib`)})].filter((e) => e.getClientRects().length).map((e) => [e.className, getComputedStyle(e).color, getComputedStyle(e, '::before').backgroundColor])`);
                assert.equal(tray.length, 2, `${tag}: More and Settle: ${J(tray)}`);
                for (const [cls, ink, bg] of tray) assert.ok(contrast(ink, bg) >= 7, `${tag}: ${cls} reads ${ink} on ${bg}`);
              }
            }
            // An open outcome: its rank and grip, "Later" on one put off, and Copy ID under a mouse.
            for (const [scene, li, marks] of [[all.outcome, "li.og:not(.og-later)", [".ogh", ".og-n", ".ogh > .ic"]], [all.later, "li.og-later", [".og-tag"]]]) {
              await to(scene);
              const OUT = `.col ${li}:has(> .row[aria-current])`;
              await place(`the open outcome (${scene.name})`, `${OUT} > .row`, ".col li.og > .row:not([aria-current])");
              if (!forced) continue;
              await app.run(`(document.activeElement?.blur(), true)`);
              for (const m of marks) await beside(`${scene.name}'s ${m}`, `${OUT} ${m}`);
              if (v.finger) continue;
              const sys = await app.run("__sys");
              await hover(app, `${OUT} .one`);
              for (const m of marks) await beside(`${scene.name}'s ${m} under a mouse`, `${OUT} ${m}`);
              const copy = await read(app, `${OUT} > .cpr`);
              // The selection's colour over the page's, so it is the row's own tone whatever `Highlight` lets through.
              assert.deepEqual([copy.ink, copy.bg, copy.opacity], [sys.HighlightText, sys.Canvas, "1"], `${tag}: ${scene.name}'s Copy ID`);
              assert.ok((await app.run(`getComputedStyle(document.querySelector(${J(`${OUT} > .cpr`)})).backgroundImage`)).includes(sys.Highlight), `${tag}: ${scene.name}'s Copy ID stands on the selection`);
              await away(app);
            }
            await to(all.card);
            await place("the Assistant's card", '.ia-card[aria-current="true"]');
          } else {
            // One message not read yet: the tab shown carries its count, a bare number as the other tabs' are.
            await to(all.card);
            await place("the dock's tab with a count", '.u-dock-b[aria-current="page"]', ".u-dock-b:not([aria-current], .u-dock-new)");
            const n = await read(app, '.u-dock-b[aria-current="page"] > .u-dock-n');
            assert.ok(n, `${tag}: its count is drawn`);
            if (forced) assert.equal(n.bg, CLEAR, `${tag}: its count has no chip`);
          }

          // 4. The Assistant's channel: the row open in its list, its filled buttons, its links on and Fresh after.
          await to(all.assistant);
          const sys = await app.run("__sys");
          // Beside the page on the desktop alone: narrower, the page stands by itself.
          if (v.view === "desktop") await place("the Assistant's channel row", ".asx .chrow[aria-current]", ".asx .chrow:not([aria-current])");
          const FILLED = ".asx .lnv > .u-btn.quiet:not(.lnlink)";
          const filled = await read(app, FILLED);
          const link = await read(app, ".asx .lnv > .u-btn.lnlink");
          assert.equal(filled.shadow, forced ? HAIR(sys.ButtonBorder) : "none", `${tag}: a filled quiet button`);
          assert.ok(link, `${tag}: a link on is drawn`);
          assert.equal(link.shadow, "none", `${tag}: a link on`);
          // Its switches, one on and one off: filled and hollow, the knob in the ink that stands on each.
          const switches = await app.run(`Object.fromEntries(['true', 'false'].map((on) => { const e = document.querySelector('.asx .lnr .u-switch[aria-checked="' + on + '"]'); if (!e) return [on, null]; const s = getComputedStyle(e); return [on, { bg: s.backgroundColor, hollow: s.backgroundImage !== 'none', knob: getComputedStyle(e.querySelector('i')).backgroundColor }]; }))`);
          assert.ok(switches.true && switches.false, `${tag}: a switch on and one off are drawn: ${J(switches)}`);
          if (forced) assert.deepEqual(switches, { true: { bg: sys.Highlight, hollow: false, knob: sys.HighlightText }, false: { bg: sys.ButtonText, hollow: true, knob: sys.ButtonText } }, `${tag}: the switches`);
          if (forced) {
            assert.deepEqual([filled.bg, filled.ink], [sys.ButtonFace, sys.ButtonText], `${tag}: a filled quiet button`);
            assert.deepEqual(paint(await focused(app, FILLED, false)), paint(filled), `${tag}: it keeps it focused`);
            const off = await app.run(`(() => { const b = document.querySelector(${J(FILLED)}), c = b.cloneNode(true); c.disabled = true; b.after(c); const r = __hc(c); c.remove(); return r; })()`);
            assert.deepEqual([off.ink, off.shadow, off.opacity], [sys.GrayText, HAIR(sys.GrayText), "1"], `${tag}: disabled`);
          }

          // 2. The fields, wherever one is drawn: an edge on the pill, once, hugging what a finger's 36-in-44 paints.
          const kinds = new Set();
          const sweep = async (where) => {
            // At rest: a sheet opens with its first field focused, which has the selection's line (the keyboard's own test, below).
            await app.run(`(document.activeElement?.blur(), true)`);
            const now = await app.run(PILLS);
            assert.ok(now.length, `${tag}: ${where} has a field`);
            const key = `${where} ${mode}`;
            // A sheet's border, 1px a side but on a phone, is taken from what it holds: a field as wide as the sheet is 2 less.
            const size = now.map((e) => [e.is, forced && !phone && e.sheet && seen[key]?.some(([is, w]) => is === e.is && w === e.w + 2) ? e.w + 2 : e.w, e.h, ...e.borders]);
            if (!forced) seen[key] = size;
            else assert.deepEqual(size, seen[key], `${tag}: ${where}: nothing moves`);
            holds(now, where);
            return now;
          };
          const holds = (now, where) => {
            for (const e of now) {
              kinds.add(e.kind);
              const what = `${tag}: ${where}: ${e.is}`;
              if (!forced) {
                assert.deepEqual([e.hair, e.own], [null, null], `${what} is flat`);
                continue;
              }
              if (e.bare) assert.equal(e.hair, null, `${what} is bare`);
              else assert.deepEqual([e.hair, e.bg, e.up, e.own], [HAIR(e.off ? sys.GrayText : sys.ButtonBorder), sys.Field, false, null], `${what}: one edge`);
              if (e.inner) assert.deepEqual(e.inner, [CLEAR, null], `${what}: the field in it is bare`);
              assert.equal(e.ink, e.off ? sys.GrayText : sys.FieldText, `${what}: its words`);
              if (e.kind === "older" && e.caret) assert.equal(e.caret, sys.FieldText, `${what}: its caret`);
              if (e.borders[0]) assert.equal(e.edge, CLEAR, `${what}: its clear border is not drawn`);
            }
          };
          /** Every field in sight disabled, and read again: the system's disabled ink, on its words and on its edge. */
          const dead = async (where, kindsOff) => {
            if (!forced) return;
            await app.run(`(() => { for (const e of document.querySelectorAll(':is(.us-page, .u-sheet) :is(.u-input, .fld input, .srch input)')) e.disabled = true; return true; })()`);
            const off = (await app.run(PILLS)).filter((e) => e.off && e.kind !== "search");
            for (const k of kindsOff) assert.ok(off.some((e) => e.kind === k && !e.bare), `${tag}: ${where}: a disabled ${k} was read`);
            holds(off, `${where}, disabled`);
          };
          await sweep("the channel");
          assert.ok(kinds.has("lnnum"), `${tag}: Fresh after`);

          // 3. A sheet: its edge, as it opens and with the focus on itself, on nothing it holds.
          const edge = async (where) => {
            const key = `${where} edge ${mode}`;
            const e = await app.run(EDGE);
            if (!forced) {
              seen[key] = e.box;
              return assert.deepEqual(e.borders, [0, 0, 0, 0], `${tag}: ${where}: no border`);
            }
            const want = { borders: phone ? [1, 0, 0, 0] : [1, 1, 1, 1], edge: sys.CanvasText, adjust: "auto", inside: "auto", grab: phone ? sys.CanvasText : null, past: 0 };
            const { box, ...is } = e;
            assert.deepEqual(is, want, `${tag}: ${where}`);
            assert.equal(box[0], seen[key][0], `${tag}: ${where}: as wide as without it`);
            const on = await app.run(`(() => { const e = [...document.querySelectorAll('${SHEET}')].filter((x) => x.getClientRects().length).at(-1); if (!e.hasAttribute('tabindex')) e.tabIndex = -1; e.focus({ focusVisible: true }); return document.activeElement === e; })()`);
            assert.equal(on, true, `${tag}: ${where} has the focus`);
            const { box: _, ...held } = await app.run(EDGE);
            assert.deepEqual(held, want, `${tag}: ${where} keeps it focused`);
          };
          if (v.view === "desktop") {
            await to(all.people);
            await place("the Approved list's row", ".asx .ait[aria-current]", ".asx .ait:not([aria-current])");
            const pic = await read(app, ".asx .ait[aria-current] > .apic");
            assert.ok(pic, `${tag}: its picture is drawn`);
            if (forced) assert.equal(pic.bg, CLEAR, `${tag}: its picture has no disc of its own`);
          }
          for (const scene of [all.search, all.provider, all.list, all.role, all.secret]) {
            await to(scene);
            const now = await sweep(scene.name);
            if (v.finger && scene === all.search) assert.deepEqual([now[0].h, now[0].borders[0]], [44, 4], `${tag}: a finger's search is 44 with its clear edge`);
            if (/-sheet$/.test(scene.name)) await edge(scene.name);
            if (scene === all.provider) await dead(scene.name, ["older", "us-step"]);
            if (scene === all.role) await dead(scene.name, ["input", "area"]);
          }
          assert.deepEqual(["search", "older", "us-step", "input", "area", "um-secret-box"].filter((k) => !kinds.has(k)), [], `${tag}: every kind of field was read`);
          await at(app, { ...v, mode, forced, ...SETUP });
          await openSetup(app);
          await app.run(PROBE);
          await edge("setup");
        }
    } finally {
      await app.close();
    }
  });

/**
 * In the page: the ring of the first `selector` in sight, its own or on a layer of its own (`::after`), and whether it is
 * the one the keyboard is on. `off`: how far its inner edge is out from the fill the element says for itself (its box, where
 * it says none), one figure where all four sides agree. `at`: the ring's own box, to its outer edge.
 */
const ring = (app, sel) => app.run(`(() => {
  const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length), s = getComputedStyle(e), a = getComputedStyle(e, '::after'), px = (v) => parseFloat(v) || 0, w = (x) => (x.outlineStyle === 'none' ? 0 : px(x.outlineWidth));
  const over = a.content !== 'none' && w(a) > 0, r = over ? a : s, b = e.getBoundingClientRect(), sides = ['Top', 'Right', 'Bottom', 'Left'], edge = [b.top, b.right, b.bottom, b.left], out = [-1, 1, 1, -1];
  const painted = s.forcedColorAdjust !== 'none' || s.backgroundColor === 'rgba(0, 0, 0, 0)' ? edge : edge.map((v, i) => v - out[i] * ((s.backgroundClip === 'border-box' ? 0 : px(s['border' + sides[i] + 'Width'])) + (s.backgroundClip === 'content-box' ? px(s['padding' + sides[i]]) : 0)));
  const inner = edge.map((v, i) => (over ? v - out[i] * (px(s['border' + sides[i] + 'Width']) + px(a[sides[i].toLowerCase()])) : v) + out[i] * px(r.outlineOffset));
  const off = inner.map((v, i) => Math.round(out[i] * (v - painted[i]) * 10) / 10 + 0);
  return { on: document.activeElement === e, style: r.outlineStyle, width: w(r), colour: r.outlineColor, off: off.every((x) => x === off[0]) ? off[0] : off, at: inner.map((v, i) => v + out[i] * w(r)) };
})()`);
/**
 * In the page: a dock tab's count said as `n`, and each point of its figures' ink (a figure's corners, a plus's four ends)
 * that is past the tab's fill, its 44px pill with the box's own corners.
 */
const OFF_FILL = (sel, n) => `(() => {
  const tab = document.querySelector(${J(sel)}), own = tab.querySelector('.u-dock-n'), made = own ?? Object.assign(document.createElement('b'), { className: 'u-dock-n num' });
  if (!own) tab.append(made);
  const was = made.textContent; made.textContent = ${J(n)};
  const s = getComputedStyle(tab), c = getComputedStyle(made), b = tab.getBoundingClientRect(), top = parseFloat(s.paddingTop), R = Math.min(b.width, b.height) / 2, rx = R, ry = R - top;
  const f = { l: b.left, r: b.right, t: b.top + top, b: b.bottom - top };
  const inside = ([x, y]) => { if (x < f.l || x > f.r || y < f.t || y > f.b) return false; const dx = Math.max(f.l + rx - x, x - (f.r - rx), 0) / rx, dy = Math.max(f.t + ry - y, y - (f.b - ry), 0) / ry; return dx * dx + dy * dy <= 1; };
  const ctx = document.createElement('canvas').getContext('2d'); ctx.font = c.fontWeight + ' ' + c.fontSize + ' ' + c.fontFamily;
  const out = [], node = made.firstChild;
  [...${J(n)}].forEach((ch, i) => {
    const q = document.createRange(); q.setStart(node, i); q.setEnd(node, i + 1);
    const r = q.getBoundingClientRect(), m = ctx.measureText(ch), base = r.top + (r.height - m.fontBoundingBoxAscent - m.fontBoundingBoxDescent) / 2 + m.fontBoundingBoxAscent;
    const x = [r.left - m.actualBoundingBoxLeft, r.left + m.actualBoundingBoxRight], y = [base - m.actualBoundingBoxAscent, base + m.actualBoundingBoxDescent], mid = (a) => (a[0] + a[1]) / 2;
    for (const p of ch === '+' ? [[mid(x), y[0]], [mid(x), y[1]], [x[0], mid(y)], [x[1], mid(y)]] : x.flatMap((u) => y.map((w) => [u, w]))) if (!inside(p)) out.push([ch, ...[p[0] - f.l, p[1] - f.t].map((k) => Math.round(k * 10) / 10)]);
  });
  if (own) made.textContent = was; else made.remove();
  return out;
})()`;

/** The first `selector` in sight pressed as a person presses it, by a mouse or a finger. */
async function pressed(app, sel, finger) {
  const [x, y] = await app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length); e.scrollIntoView({ block: 'nearest' }); e.addEventListener('click', (ev) => { ev.preventDefault(); ev.stopImmediatePropagation(); }, { capture: true, once: true }); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
  if (finger) {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  } else {
    await mouse(app, "mousePressed", x, y, 1);
    await mouse(app, "mouseReleased", x, y, 0);
  }
  await wait(120);
}

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast shows where the keyboard is, at every stop, and nowhere a mouse or a finger pressed; without it nothing does`, { skip: !live && "CHROME is not set" }, async (t) => {
    const phone = v.view === "phone";
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const ids = seedScenes(app);
      const all = Object.fromEntries(Object.entries({ ...scenes(ids), ...places(ids) }).map(([k, f]) => [k, f(phone, v.finger)]));
      for (const mode of MODES) {
        const o = { ...v, mode, forced: true };
        const tag = `${v.view} ${mode}`;
        const to = async (scene) => (await atScene(app, o, scene), app.run(`(document.activeElement?.blur(), true)`), app.run(PROBE));
        /** Each kind by name: `[selector, the ring's colour, how far out]`, focused by the keyboard; then pressed: nothing. */
        const rings = async (scene, list) => {
          const sys = await to(scene);
          for (const [sel, colour, off] of list) {
            await keyTo(app, sel);
            const r = await ring(app, sel);
            assert.deepEqual([r.on, r.style, r.width, r.colour, r.off], [true, "solid", 2, sys[colour], off], `${tag}: ${scene.name}: ${sel}`);
            // Let go first: a press on what has the keyboard's focus already moves none, and the browser keeps its mark.
            await app.run(`(document.activeElement.blur(), true)`);
            await pressed(app, sel, v.finger);
            assert.equal((await ring(app, sel)).width, 0, `${tag}: ${scene.name}: ${sel} pressed by a ${v.finger ? "finger" : "mouse"}`);
          }
        };
        // A finger's button too: 2px clear of the pill it paints, all round, though its box is 4px taller each way.
        await rings(HARNESS, [[PLAIN, "CanvasText", 2], [ON, "HighlightText", -4], [OFF, "CanvasText", -2], ...(phone ? [] : [[`${NAV}[aria-current="page"]`, "HighlightText", -4], [`${NAV}:not([aria-current])`, "CanvasText", -2]])]);
        await rings(all.nav, phone
          ? [[".rail > button[aria-current]", "HighlightText", -4], [".u-dock-b[data-tab=search]", "CanvasText", -2]]
          : [[".rail > button:not([aria-current])", "CanvasText", -2], [".rail > button[aria-current]", "HighlightText", -4], ['.col .row.vw-row[aria-current="page"]', "HighlightText", -4], [".col .row:not([aria-current])", "CanvasText", -2]]);
        await rings(all.access, [['.asx .aacs > [aria-checked="true"]', "HighlightText", -4], ['.asx .aacs > [aria-checked="false"]', "CanvasText", -2]]);
        await rings(all.tabs, [['.atabs [data-slot=tabs-tab][aria-selected="false"]', "CanvasText", -2]]);
        if (all.wiki) await rings(all.wiki, [[".wk .wk-row[aria-current=page], .wk-row[aria-current=page]", "HighlightText", -4], [".wk-row:not([aria-current])", "CanvasText", -2]]);
        if (phone) {
          // New's ring goes round the circle it paints, not the tab.
          await to(all.nav);
          await keyTo(app, ".u-dock-new");
          const [tab, face] = [await ring(app, ".u-dock-new"), await ring(app, ".u-dock-new > i")];
          assert.deepEqual([tab.on, tab.width, face.width, face.off], [true, 0, 2, 2], `${tag}: New`);
        }

        // A tab shown has it by its fill, not its box: the Assistant's over it, the dock's round it, whole inside the dock
        // and clear of what stands on the fill (More's dot, the Inbox's count).
        await rings(all.tabs, [['.atabs [data-slot=tabs-tab][aria-selected="true"]', "HighlightText", -4]]);
        if (phone)
          for (const [scene, name] of [[all.nav, "home"], [all.dockInbox, "needs"], [all.dockMore, "more"]]) {
            const sel = `.u-dock-b[data-tab=${name}][aria-current="page"]`;
            await rings(scene, [[sel, "CanvasText", 2]]);
            await to(scene);
            await keyTo(app, sel);
            const { at: [t, r, b, l] } = await ring(app, sel);
            const near = await app.run(`(() => { const box = (e) => { const r = e.getBoundingClientRect(); return [r.top, r.right, r.bottom, r.left]; }; const e = document.querySelector(${J(sel)}); return { dock: box(e.closest('.u-dock')), on: [...e.querySelectorAll('.u-dock-dot, .u-dock-n')].filter((x) => x.getClientRects().length).map(box) }; })()`);
            assert.ok(t >= near.dock[0] && r <= near.dock[1] && b <= near.dock[2] && l >= near.dock[3], `${tag}: ${name}'s ring in the dock: ${J([t, r, b, l, near.dock])}`);
            assert.equal(near.on.length, name === "home" ? 0 : 1, `${tag}: what stands on ${name}`);
            for (const m of near.on) assert.ok(m[0] >= t + 2 && m[1] <= r - 2, `${tag}: ${name}'s mark clear of its ring: ${J([m, t, r])}`);
            // Every figure of a count stands whole on the fill, past its curve nowhere, the widest too; with the ring and without.
            if (name !== "home")
              for (const focused of [true, false]) {
                if (!focused) await app.run(`(document.activeElement.blur(), true)`);
                for (const n of ["19", "99+"]) assert.deepEqual(await app.run(OFF_FILL(sel, n)), [], `${tag}: ${name}'s ${n} on its fill${focused ? ", focused" : ""}`);
              }
          }

        // A model's chip clips what reaches past it: under a finger its ring is on the pill's own edge.
        await rings(all.roles, [[".rlp .rlm .u-mp-chip", "CanvasText", v.finger ? -2 : 2]]);
        {
          // Focused, and open, its fill is the system's still.
          const sys = await to(all.roles);
          const fill = () => app.run(`getComputedStyle([...document.querySelectorAll('.rlp .rlm .u-mp-chip')].find((x) => x.getClientRects().length)).backgroundColor`);
          await keyTo(app, ".rlp .rlm .u-mp-chip");
          assert.equal(await fill(), sys.ButtonFace, `${tag}: a role's model focused`);
          await app.run(`(document.activeElement.setAttribute('aria-expanded', 'true'), document.activeElement.blur(), true)`);
          await wait(300);
          assert.equal(await fill(), sys.ButtonFace, `${tag}: a role's model open`);
        }

        // The message box: a field's edge at rest and with one of its buttons focused, a field's 2px while it is typed in; its chips clear of it.
        {
          const sys = await to(COMPOSER);
          await compose(app);
          await app.run(`(document.activeElement?.blur(), true)`);
          const box = (of = ".comp") => app.run(`(() => { const e = [...document.querySelectorAll(${J(of)})].find((x) => x.getClientRects().length), s = getComputedStyle(e), b = e.getBoundingClientRect(); return { line: [s.outlineStyle, s.outlineWidth, s.outlineColor, s.outlineOffset], adjust: s.forcedColorAdjust, clear: Math.min(...[...e.querySelectorAll('.comp-r .u-btn')].filter((x) => x.getClientRects().length).flatMap((x) => { const r = x.getBoundingClientRect(), bt = parseFloat(getComputedStyle(x).borderBottomWidth); return [r.left - b.left, b.right - r.right, b.bottom - r.bottom + bt]; })) }; })()`);
          const rest = await box();
          // A phone's grows outward, clear of the chips it holds 4px in.
          assert.deepEqual([rest.line, rest.adjust], [["solid", "1px", sys.ButtonBorder, phone ? "0px" : "-1px"], "auto"], `${tag}: the message box at rest`);
          assert.ok(rest.clear >= 4, `${tag}: its chips clear of its line: ${rest.clear}`);
          await keyTo(app, "#msg");
          assert.deepEqual((await box()).line, ["solid", "2px", sys.Highlight, phone ? "0px" : "-2px"], `${tag}: the message box typed in`);
          await keyTo(app, ".comp .comp-r .u-mp-chip");
          assert.deepEqual((await box()).line, rest.line, `${tag}: the message box with a chip of its own focused`);
          // The assistant's chat has one too.
          await to(all.chat);
          assert.deepEqual((await box(".iac-field")).line, ["solid", "1px", sys.ButtonBorder, "-1px"], `${tag}: the chat's box at rest`);
          assert.equal(await app.run(`getComputedStyle(document.querySelector('.iac-send:disabled')).opacity`), "1", `${tag}: Send with nothing to send, never dimmed`);
          await keyTo(app, ".iac-field textarea");
          assert.deepEqual((await box(".iac-field")).line, ["solid", "2px", sys.Highlight, "-2px"], `${tag}: the chat's box typed in`);
          // With a word in it the keyboard goes on to Send, its ring inside its own circle.
          await app.send("Input.insertText", { text: "Thanks" });
          await app.until(`!document.querySelector('.iac-send').disabled`, 5_000);
          const stops = [];
          for (let i = 0; i < 4 && !(await app.run(`document.activeElement.matches('.iac-send')`)); i++) {
            await key(app, "Tab");
            await wait(60);
            stops.push(await app.run(STOP));
          }
          const send = await ring(app, ".iac-send");
          assert.deepEqual([send.on, send.style, send.width, send.colour, send.off], [true, "solid", 2, sys.CanvasText, -2], `${tag}: Send`);
          assert.deepEqual(stops.filter((s) => s?.fault), [], `${tag}: the stops from the chat's box to Send`);
        }

        // A list whose field keeps the focus marks the item Enter takes, after a press too: the selection's fill, all in it in its ink.
        {
          const taken = async (what, sel, sys) => {
            const e = await app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length); if (!e) return null; const cs = getComputedStyle; return { bg: cs(e).backgroundColor, inks: [...new Set([e, ...e.querySelectorAll('*')].filter((x) => x.getClientRects().length && !x.closest('svg *') && (x.tagName === 'svg' || [...x.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()))).map((x) => cs(x).color))], others: [...document.querySelectorAll(${J(sel.replace(/\.on$|\[aria-selected="true"\]$|\[data-highlighted\]$/, ""))})].filter((x) => x !== e && x.getClientRects().length).map((x) => cs(x).backgroundColor) }; })()`);
            assert.ok(e, `${tag}: ${what}: an item is marked`);
            assert.deepEqual([e.bg, e.inks], [sys.Highlight, [sys.HighlightText]], `${tag}: ${what}`);
            assert.ok(e.others.every((bg) => bg !== sys.Highlight), `${tag}: ${what}: it alone`);
          };
          let sys = await to(COMPOSER);
          await compose(app);
          await key(app, "Tab");
          await pressed(app, "#msg", v.finger);
          assert.equal(await app.run(`document.documentElement.dataset.kbd ?? null`), null, `${tag}: a press puts the keyboard's sign away`);
          await app.run(`(document.querySelector('#msg').focus(), true)`);
          await app.send("Input.insertText", { text: "@" });
          await app.until(`!!document.querySelector('.mnp .mni:not([hidden])')`, 10_000);
          await key(app, "ArrowDown");
          await app.until(`!!document.querySelector('.mnp .mni[data-highlighted]')`, 5_000);
          await wait(300);
          await taken("the @ list", ".mnp .mni[data-highlighted]", sys);
          await key(app, "Escape");
          sys = await to(COMPOSER);
          await compose(app);
          await app.until(`!!document.querySelector('.ntp-pill')`, 10_000);
          await app.run(`(document.querySelector('.ntp-pill').click(), true)`);
          await app.until(`!!document.querySelector('.ntp-l .ntp-o.on')`, 10_000);
          await wait(400);
          await taken("Start in", ".ntp-l .ntp-o.on", sys);
          assert.equal(await app.run(`getComputedStyle(document.querySelector('.ntp-o.on > .ntp-lead')).backgroundColor`), CLEAR, `${tag}: Start in: its mark has no tile of its own`);
          // The Inbox's scopes, each with its count: a chip the other way round on the item marked.
          sys = await to({ ...HOME, name: "inbox", open: `(__pill.go({ project: null, screen: { kind: "needs" } }), true)`, opened: `!!document.querySelector('.isp-pill')` });
          await app.run(`(document.querySelector('.isp-pill').click(), true)`);
          await app.until(`!!document.querySelector('.isp .ntp-o.on')`, 10_000);
          for (let i = 0; i < 6 && !(await app.run(`!!document.querySelector('.isp .ntp-o.on > .isp-cnt')`)); i++) (await key(app, "ArrowDown"), await wait(100));
          await wait(300);
          assert.deepEqual(await app.run(`(() => { const cs = getComputedStyle, e = document.querySelector('.isp .ntp-o.on'), n = e.querySelector('.isp-cnt'); return [cs(e).backgroundColor, cs(e).color, n && cs(n).backgroundColor, n && cs(n).color]; })()`), [sys.Highlight, sys.HighlightText, sys.HighlightText, sys.Highlight], `${tag}: the Inbox's scope`);
          // The split's and Go to's, put there as SplitWorkspace.tsx and GoTo.tsx draw them (each needs a thread or a machine's files open).
          await app.run(`(() => { const u = document.createElement('ul'); u.id = 'hc-put'; u.style.cssText = 'position:fixed;inset:80px 20px auto;z-index:99'; u.innerHTML = [true, false].map((on) => '<li class="sp-opt" role="option" aria-selected="' + on + '"><span class="sp-opt-t">Plan</span><span class="sp-opt-p">Cobalt</span><span class="sp-opt-a">2m</span></li><li class="fx-g-hit" role="option" aria-selected="' + on + '"><span class="fx-g-open"><svg class="u-ic"></svg><span class="fx-g-t"><span class="fx-g-n"><b>no</b>tes.md</span><span class="fx-g-s">src</span></span></span><button type="button" class="u-ib fx-g-show"><svg class="u-ic"></svg></button></li>').join(''); document.querySelector('.app').append(u); return true; })()`);
          await wait(300);
          await taken("the split's threads", '#hc-put .sp-opt[aria-selected="true"]', sys);
          await taken("Files' Go to", '#hc-put .fx-g-hit[aria-selected="true"]', sys);
        }
        // The rail's label, which opens on the keyboard's focus too, has an edge.
        if (!phone) {
          const sys = await to(all.nav);
          await keyTo(app, ".rail > button:not([aria-current])");
          await app.until(`!!document.querySelector('.rail-tip[data-open]')`, 5_000);
          assert.deepEqual(await app.run(`(() => { const s = getComputedStyle(document.querySelector('.rail-tip[data-open]')); return [s.outlineStyle, s.outlineWidth, s.outlineColor, s.outlineOffset]; })()`), ["solid", "1px", sys.CanvasText, "-1px"], `${tag}: the rail's label`);
        }

        // A menu's item the keyboard is on is the selection, whole; the menu that holds it draws no ring.
        const sys = await to(all.project);
        await openMenu(app);
        const menu = await app.run(`(() => { const e = document.activeElement.matches('[role^=menuitem]') ? document.activeElement : document.querySelector('[data-slot=menu-content]:popover-open [role^=menuitem][data-highlighted]'), m = e.closest('[data-slot=menu-content]'), s = getComputedStyle(m); return { item: __hc(e), ring: getComputedStyle(e).outlineStyle, inks: [...e.querySelectorAll('*')].filter((x) => !x.closest('svg *') && x.getClientRects().length).map((x) => getComputedStyle(x).color), others: [...m.querySelectorAll('[role^=menuitem]')].filter((x) => x !== e && x.getClientRects().length).map((x) => getComputedStyle(x).backgroundColor), menu: s.outlineStyle === 'none' ? 0 : parseFloat(s.outlineWidth) }; })()`);
        assert.deepEqual([menu.item.bg, menu.item.ink, menu.ring], [sys.Highlight, sys.HighlightText, "none"], `${tag}: the menu's item`);
        for (const ink of menu.inks) assert.equal(ink, sys.HighlightText, `${tag}: all in the menu's item`);
        assert.ok(menu.others.length && menu.others.every((bg) => bg !== sys.Highlight), `${tag}: and it alone: ${J(menu.others)}`);
        assert.ok(menu.menu < 2, `${tag}: no ring on the menu`);
        await key(app, "Escape");

        // A sheet that holds the focus itself shows none, though a keyboard put it there.
        await at(app, { ...o, ...SETUP });
        await openSetup(app);
        await key(app, "Tab");
        const sheetRing = await app.run(`(() => { const e = [...document.querySelectorAll('${SHEET}')].at(-1); e.tabIndex = -1; e.focus({ focusVisible: true }); return [document.activeElement === e, e.matches(':focus-visible'), getComputedStyle(e).outlineStyle]; })()`);
        assert.deepEqual(sheetRing, [true, true, "none"], `${tag}: a sheet`);

        // A real walk: every stop has its mark, whole (no list or strip cuts it), in an ink told from what it is on.
        const bad = [], met = {};
        for (const scene of [HARNESS, all.nav, all.project, all.assistant, all.tabs, all.access, all.preapprove, all.search, all.provider, all.role, all.roles, all.machine, all.wiki, all.dockMore, all.filters].concat(all.chat, { ...COMPOSER, act: compose }).filter(Boolean)) {
          await to(scene);
          for (let i = 0; i < 45; i++) {
            await key(app, "Tab");
            await wait(20);
            let s = await app.run(STOP);
            // Read again once whatever moved under it (a list scrolled to it, a picture come in) stands still.
            if (s?.fault) (await wait(400), (s = await app.run(STOP)));
            if (!s) continue;
            met[s.by] = (met[s.by] ?? 0) + 1;
            if (s.fault) bad.push(`${scene.name}: ${J(s)}`);
          }
        }
        assert.ok(met.ring >= 100 && met.line >= 5, `${tag}: the walk's stops: ${J(met)}`);
        assert.deepEqual([...new Set(bad)].slice(0, 20), [], `${tag}: a stop with no mark, a cut one or one that cannot be told`);
      }
      // Without High Contrast the same walk meets no ring, no thicker line and no system colour.
      for (const scene of [HARNESS, all.nav, all.tabs, all.search, all.roles]) {
        await atScene(app, { ...v, mode: "ink", forced: false }, scene);
        await app.run(PROBE);
        for (let i = 0; i < 25; i++) {
          await key(app, "Tab");
          const s = await app.run(STOP);
          assert.ok(!s || !["ring", "line", "fill"].includes(s.by), `${v.view}: ${scene.name}, normal: ${J(s)}`);
        }
      }
    } finally {
      await app.close();
    }
  });

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast draws the wordmark for the system's palette, whatever Pill's mode; without it, for Pill's`, { skip: !live && "CHROME is not set" }, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.finger, signal: t.signal });
    try {
      for (const [where, l] of Object.entries(LOCKUPS)) {
        if (l.wide && v.view === "phone") continue;
        for (const mode of MODES)
          for (const scheme of MODES)
            for (const forced of [true, false]) {
              await l.go(app, { ...v, mode, scheme, forced });
              const now = await app.run(`(() => { const e = [...document.querySelectorAll(${J(l.sel)})].find((x) => x.getClientRects().length); return { svgs: [...e.querySelectorAll(':scope > svg')].map((s) => getComputedStyle(s).display !== 'none'), buddy: getComputedStyle(e, '::before').content !== 'none' }; })()`);
              const dark = (forced ? scheme : mode) === "ink";
              assert.deepEqual(now, where === "narrow" ? { svgs: [false, false], buddy: true } : { svgs: [dark, !dark], buddy: false }, `${v.view}: ${where}, Pill ${mode}, the system ${scheme}, ${forced ? "forced" : "normal"}`);
            }
      }
    } finally {
      await app.close();
    }
  });

/** Every fade over (a fill's, as the focus leaves it): what is read next is where it came to rest. */
const still = (app) => app.run(`Promise.race([new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))).then(() => Promise.allSettled(document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity).map((a) => a.finished))), new Promise((r) => setTimeout(r, 3000))]).then(() => true)`);

/** In the page: how one control is painted, its border as drawn and the words it says as the browser paints them. */
const DRAWN = (sel) => `(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length); if (!e) return null; const s = getComputedStyle(e); return { ...__hc(e), sides: [s.borderTopColor, s.borderRightColor, s.borderBottomColor, s.borderLeftColor], fill: s.webkitTextFillColor }; })()`;

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast tells the older controls, the Assistant's choices, the wiki's open doc and the dock's New and More; nothing moves`, { skip: !live && "CHROME is not set" }, async (t) => {
    const phone = v.view === "phone";
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger, signal: t.signal });
    try {
      const ids = seedScenes(app);
      const all = Object.fromEntries(Object.entries({ ...scenes(ids), ...places(ids) }).map(([k, f]) => [k, f(phone, v.finger)]));
      const was = {};
      for (const mode of MODES)
        for (const forced of [false, true]) {
          const tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}`;
          let sys;
          const to = async (scene) => ((await atScene(app, { ...v, mode, forced }, scene)), await app.run(`(document.activeElement?.blur(), true)`), await still(app), (sys = await app.run(PROBE)));
          /** One control as drawn: as large with High Contrast as without, any clear border still clear; there, `want`. */
          const is = async (what, sel, want) => {
            const e = await app.run(DRAWN(sel));
            assert.ok(e, `${tag}: ${what} (${sel}) is drawn`);
            const box = [e.w, e.h, ...e.border];
            if (!forced) return (was[`${what} ${mode}`] = box), e;
            // A sheet's border, 1px a side but on a phone, is taken from what it holds: its fields, and on a tablet the wiki's
            // docs, share up to 2 less.
            const less = (v.view === "tablet" ? /^a sheet's| doc$/ : /^a sheet's/).test(what) && !phone ? was[`${what} ${mode}`][0] - e.w : 0;
            assert.ok(less >= 0 && less <= 2, `${tag}: ${what} is ${less} narrower`);
            assert.deepEqual([e.w + less, ...box.slice(1)], was[`${what} ${mode}`], `${tag}: ${what} moves nothing`);
            e.border.forEach((w, i) => w > 1.5 && assert.equal(e.sides[i], CLEAR, `${tag}: ${what}: a finger's clear border is drawn`));
            for (const [k, c] of Object.entries(want)) assert.equal(e[k], c, `${tag}: ${what}: its ${k}`);
            return e;
          };
          const field = () => ({ bg: sys.Field, shadow: HAIR(sys.ButtonBorder), opacity: "1" });
          const button = () => ({ bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) });
          const primary = () => ({ bg: sys.Highlight, ink: sys.HighlightText, shadow: HAIR(CLEAR) });
          /** A Select: one line, its choice said once (under a finger by `.sel-v`, the select's own words unpainted), its options read. */
          const select = async (what, sel) => {
            await is(what, `${sel} > select`, field());
            const s = await app.run(`(() => { const w = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length), q = w.querySelector('select'), n = w.querySelector('.sel-v'), i = w.querySelector('.ic'), o = q.querySelector('option:not(:disabled)'), cs = getComputedStyle; return { own: cs(q).webkitTextFillColor, said: cs(n).display === 'none' ? null : cs(n).color, chevron: i && cs(i).color, option: [cs(o).webkitTextFillColor, cs(o).backgroundColor] }; })()`);
            assert.deepEqual([s.own === CLEAR, s.said !== null], [v.finger, v.finger], `${tag}: ${what} says its choice once: ${J(s)}`);
            if (!forced) return;
            assert.equal(v.finger ? s.said : s.own, sys.FieldText, `${tag}: ${what}'s words`);
            if (s.chevron) assert.equal(s.chevron, sys.FieldText, `${tag}: ${what}'s chevron`);
            assert.deepEqual(s.option, [sys.FieldText, sys.Field], `${tag}: ${what}'s options read`);
            const dead = await app.run(`(() => { const w = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length), c = w.cloneNode(true); c.querySelector('select').disabled = true; w.after(c); const cs = getComputedStyle, q = c.querySelector('select'), n = c.querySelector('.sel-v'), r = [cs(q).boxShadow, cs(q).opacity, cs(n).display === 'none' ? cs(q).color : cs(n).color, cs(n).display === 'none' ? '1' : cs(n).opacity]; c.remove(); return r; })()`);
            assert.deepEqual(dead, [HAIR(sys.GrayText), "1", sys.GrayText, "1"], `${tag}: ${what} disabled`);
          };
          /** A choice made and one that is not. */
          const choice = async (what, on, off) => {
            await is(`${what}, made`, on, { bg: sys.Highlight, ink: sys.HighlightText });
            await is(`${what}, another`, off, { bg: CLEAR, ink: sys.ButtonText });
          };

          // The Assistant's bar and its tabs: the one shown, its count in the selection's ink with it.
          await to(all.tabs);
          await choice("the Assistant's tab", '.atabs [data-slot=tabs-tab][aria-selected="true"]', '.atabs [data-slot=tabs-tab][aria-selected="false"]');
          const count = await app.run(`getComputedStyle(document.querySelector('.atabs [aria-selected="true"] .rc')).color`);
          if (forced) assert.equal(count, sys.HighlightText, `${tag}: the tab's count`);
          if (v.view === "desktop") await is("Pre-approve", ".asx .amh > .btn.apreb", button());
          else await is("Pre-approve's +", ".asx .amh > .ib.apreb", { bg: CLEAR, ink: sys.ButtonText });

          await to(all.access);
          await is("Access's track", ".asx .aseg.aacs", { bg: sys.Canvas, shadow: HAIR(sys.ButtonBorder) });
          await choice("Access", '.asx .aacs > [aria-checked="true"]', '.asx .aacs > [aria-checked="false"]');
          await to(all.senders);
          await is("New senders, made", ".asx .aopt:has(input:checked)", { bg: sys.Highlight, ink: sys.HighlightText });
          if (forced) for (const [ink, bg] of await app.run(`[...document.querySelectorAll('.asx .aopt:has(input:checked) :is(b, .aq)')].map((e) => [getComputedStyle(e).color, getComputedStyle(e.closest('.aopt')).backgroundColor])`)) assert.deepEqual([ink, bg], [sys.HighlightText, sys.Highlight], `${tag}: all in the choice made`);
          await to(all.preapprove);
          await is("a sheet's primary", ".apd .u-sheet-f .btn.pri, .u-sheet .apd ~ .u-sheet-f .btn.pri", {});
          await is("a sheet's field", ".apd .ainp", field());

          // The place's pill: a new thread's, and the Inbox's scope.
          for (const [what, scene, act] of [["Start in", COMPOSER, compose], ["the Inbox's scope", { ...HOME, name: "inbox", open: `(__pill.go({ project: null, screen: { kind: "needs" } }), true)`, opened: `!!document.querySelector('.isp-pill')` }]]) {
            await to(scene);
            if (act) (await act(app), await app.run(`(document.activeElement?.blur(), true)`), await still(app));
            await app.until(`!!document.querySelector('.ntp-pill')`, 10_000);
            await is(what, ".ntp-pill", button());
            if (forced) assert.deepEqual(await app.run(`[...document.querySelectorAll('.ntp-pill > :is(.ntp-lead, .ntp-pn, .ntp-chev)')].map((e) => [getComputedStyle(e).color, e.matches('.ntp-lead') ? getComputedStyle(e).backgroundColor : null])`), [[sys.ButtonText, sys.ButtonFace], [sys.ButtonText, null], [sys.ButtonText, null]], `${tag}: all in ${what}`);
          }

          // The older dropdowns, buttons, stepper and icon buttons.
          await to(all.channel);
          await select("a channel's choice", ".asx .adp .sel.pd-sel");
          await is("How it writes", ".asx .lnsty .chip.styc", button());
          await to(all.roles);
          await select("a role's place", ".rlp .rl-at .sel.pd-sel");
          await is("Add a role", ".rlp .rlp-acts > .btn.rl-add", ((b) => b)(await app.run(`document.querySelector('.rlp .rlp-acts > .btn.rl-add').matches('.pri')`)) ? primary() : button());
          await is("a role's model", ".rlp .rlm .u-btn.u-mp-chip", button());
          await is("a role's Edit", ".rlp .rla > .btn.rl-edit", { ink: sys.ButtonText, shadow: HAIR(CLEAR) });
          await is("a role's More", ".rlp .rla > .ib", { bg: CLEAR, ink: sys.ButtonText });
          for (const [scene, sel] of [[all.roles, ".rlp .nst"], [all.machine, ".us-page .nst"]]) {
            if (scene !== all.roles) await to(scene);
            await is(`At once (${scene.name})`, sel, field());
            await is(`At once's + (${scene.name})`, `${sel} .nst-b:not([data-disabled])`, { bg: CLEAR, ink: sys.FieldText, shadow: "none" });
            const digits = await app.run(`(() => { const n = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length), v = n.querySelector('.nst-v'), cs = getComputedStyle; return [cs(n.querySelector('input')).webkitTextFillColor === ${J(CLEAR)}, cs(v).display !== 'none', cs(v).color]; })()`);
            assert.deepEqual(digits.slice(0, 2), [v.finger, v.finger], `${tag}: At once's number is said once (${scene.name})`);
            if (forced && v.finger) assert.equal(digits[2], sys.FieldText, `${tag}: At once's number (${scene.name})`);
          }

          // Time zone and Days begin in: the pill the choices beside them are, 36 painted under a finger, grey whole when shut.
          await to(all.search);
          if (!phone) {
            const long = await app.run(`(() => { const row = document.querySelector('.us-page .us-row.us-long'), cs = getComputedStyle, read = (r) => { const e = r.querySelector('.us-row-e'), s = cs(e), b = e.getBoundingClientRect(); return { box: [b.width, b.height, b.top - r.getBoundingClientRect().top].map((n) => Math.round(n * 10) / 10), bg: s.backgroundColor, shadow: s.boxShadow, dim: cs(r).opacity, painted: s.backgroundClip === 'padding-box' ? e.clientHeight : b.height, inks: [...new Set([r.querySelector('.us-row-t') ?? r, ...e.querySelectorAll('.us-row-v, svg')].map((x) => cs(x).color))] }; }; const open = read(row); row.disabled = true; const shut = read(row); row.disabled = false; return { open, shut }; })()`);
            if (!forced) was[`long ${mode}`] = long.open.box;
            else {
              assert.deepEqual(long.open.box, was[`long ${mode}`], `${tag}: Time zone moves nothing`);
              assert.deepEqual([long.open.bg, long.open.shadow, long.open.inks, long.open.painted], [sys.ButtonFace, HAIR(sys.ButtonBorder), [sys.ButtonText], v.finger ? 36 : long.open.box[1]], `${tag}: Time zone`);
              assert.deepEqual([long.shut.shadow, long.shut.inks, long.shut.dim], [HAIR(sys.GrayText), [sys.GrayText], "1"], `${tag}: Time zone, shut`);
            }
          }
          // Inbox history's filters on a narrow page: under a finger each lies over its whole row, clear, so the row's name shows.
          if (all.filters) {
            await to(all.filters);
            const rows = await app.run(`[...document.querySelectorAll('.ih-sheet .ih-f')].map((f) => { const cs = getComputedStyle, q = f.querySelector('select'), n = f.querySelector('.ih-fl'), v = f.querySelector('.sel-v'), words = (e) => { const r = document.createRange(); r.selectNodeContents(e); return r.getBoundingClientRect(); }; return { name: n.textContent.trim(), ink: cs(n).color, fill: cs(q).backgroundColor, line: cs(q).boxShadow, own: cs(q).webkitTextFillColor, over: words(n).right > words(v).left }; })`);
            assert.ok(rows.length >= 3 && rows.every((r) => r.name), `${tag}: the filters' names: ${J(rows)}`);
            for (const r of rows) {
              assert.deepEqual([r.fill, r.own, r.over], [CLEAR, CLEAR, false], `${tag}: ${r.name} shows`);
              if (forced) assert.deepEqual([r.ink, r.line], [sys.CanvasText, HAIR(CLEAR)], `${tag}: ${r.name}'s ink, and no line at rest`);
            }
          }

          if (all.wiki) {
            await to(all.wiki);
            await is("the open doc", ".wk-row[aria-current=page]", { bg: sys.Highlight, ink: sys.HighlightText });
            await is("another doc", ".wk-row:not([aria-current])", { bg: CLEAR });
            // Its freshness and icons with it: a badge put there as Wiki.tsx draws one.
            const inks = await app.run(`(() => { const r = [...document.querySelectorAll('.wk-row[aria-current=page]')].find((x) => x.getClientRects().length), b = document.createElement('span'); b.className = 'wk-rk'; b.innerHTML = '<span class="wk-fr" data-f="stale">Stale</span><svg class="ic wk-chv"></svg><svg class="ic wk-pi"></svg>'; r.append(b); const out = [...b.querySelectorAll('.wk-fr, svg')].map((e) => [getComputedStyle(e).color, getComputedStyle(e).backgroundColor]); b.remove(); return out; })()`);
            if (forced) for (const x of inks) assert.deepEqual(x, [sys.HighlightText, CLEAR], `${tag}: all on the open doc's row`);
          }
          if (phone) {
            const DOT = ".u-dock-b[data-tab=more] > .u-dock-dot";
            await to(all.dock);
            await is("New", ".u-dock-new > i", { bg: sys.Highlight, ink: sys.HighlightText });
            const rest = await app.run(DRAWN(DOT));
            if (forced) assert.deepEqual([rest.bg, rest.sides[0]], [sys.CanvasText, sys.Canvas], `${tag}: More's dot is solid, parted from its icon by the page's colour`);
            await to(all.dockMore);
            const open = await app.run(DRAWN(DOT));
            if (forced) assert.deepEqual([open.bg, open.sides[0]], [sys.HighlightText, CLEAR], `${tag}: and on the tab shown`);
            assert.deepEqual([open.w, open.h], [rest.w, rest.h], `${tag}: one size`);
          }
        }
    } finally {
      await app.close();
    }
  });

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast draws a pull request card's one button with no fill, and as the selection while its file is open beside`, { skip: !live && "CHROME is not set" }, async (t) => {
    const { app, act, scene } = await openPr({ width: v.width, height: v.height, hover: !v.finger, signal: t.signal });
    try {
      for (const mode of MODES) {
        await atScene(app, { ...v, mode, forced: true }, scene);
        const sys = await app.run(PROBE);
        const read = () => app.run(`(() => { const e = document.querySelector(${J(act)}), s = getComputedStyle(e); return [s.backgroundColor, s.color, getComputedStyle(e.querySelector('svg')).color, s.boxShadow]; })()`);
        // Pressed as DeliverableCard.tsx says its file is open beside; at a desk by a press on it, where there is room.
        await app.run(`(document.querySelector(${J(act)}).removeAttribute('aria-pressed'), true)`);
        await wait(300);
        assert.deepEqual(await read(), [CLEAR, sys.ButtonText, sys.ButtonText, HAIR(CLEAR)], `${v.view} ${mode}: at rest`);
        /** Its target, what it paints, the corners of that, and its icon, from the target's own corner. */
        const drawn = () => app.run(`(() => { const e = document.querySelector(${J(act)}), s = getComputedStyle(e), px = parseFloat, b = e.getBoundingClientRect(), i = e.querySelector('svg').getBoundingClientRect(), w = ['Top', 'Right', 'Bottom', 'Left'].map((k) => px(s['border' + k + 'Width'])), r = ['TopLeft', 'TopRight', 'BottomRight', 'BottomLeft'].map((k) => { const [h, u = h] = s['border' + k + 'Radius'].split(' ').map(px); return [Math.min(h, b.width) - w[/Left/.test(k) ? 3 : 1], Math.min(u, b.height) - w[/Top/.test(k) ? 0 : 2]]; }); return { target: [b.width, b.height], clip: s.backgroundClip, fill: [w[3], w[0], b.width - w[1] - w[3], b.height - w[0] - w[2]], round: r, icon: [i.left - b.left, i.top - b.top, i.width, i.height].map((n) => Math.round(n * 10) / 10) }; })()`);
        const atRest = await drawn();
        if (v.view === "desktop") {
          await app.run(`(document.querySelector(${J(act)}).click(), true)`);
          await app.until(`document.querySelector(${J(act)})?.getAttribute('aria-pressed') === 'true'`, 10_000);
        } else await app.run(`(document.querySelector(${J(act)}).setAttribute('aria-pressed', 'true'), true)`);
        await wait(400);
        assert.deepEqual(await read(), [sys.Highlight, sys.HighlightText, sys.HighlightText, HAIR(CLEAR)], `${v.view} ${mode}: its file open beside`);
        const open = await drawn();
        assert.deepEqual(open.icon, atRest.icon, `${v.view} ${mode}: its icon never moves`);
        if (v.finger) {
          // The desk's 32px circle, its middle the icon's, in the 44 the finger has.
          assert.deepEqual([open.target, open.clip, open.fill, open.round], [[44, 44], "padding-box", [12, 6, 32, 32], [[16, 16], [16, 16], [16, 16], [16, 16]]], `${v.view} ${mode}: the circle`);
          assert.deepEqual(open.icon, [20, 14, 16, 16], `${v.view} ${mode}: the icon in its middle`);
          await atScene(app, { ...v, mode, forced: false }, scene);
          assert.deepEqual((await drawn()).icon, open.icon, `${v.view} ${mode}: where it stands without High Contrast`);
        }
      }
    } finally {
      await app.close();
    }
  });

/** In the page: every older button, dropdown and stepper in sight, and any word on it, not in the system's colours or not to be read. */
const LEAKS = `(() => {
  const cs = getComputedStyle, shown = (e) => e.getClientRects().length && cs(e).visibility !== 'hidden' && e.checkVisibility({ opacityProperty: true });
  const sys = new Set(Object.values(__sys)), clear = 'rgba(0, 0, 0, 0)', bad = [];
  const lum = (c) => c.match(/[\\d.]+/g).slice(0, 3).map((n) => n / 255).map((n) => (n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)).reduce((t, n, i) => t + n * [0.2126, 0.7152, 0.0722][i], 0);
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
  const ground = (e) => { for (let p = e; p; p = p.parentElement) { const c = cs(p).backgroundColor; if (c !== clear) return c; } return __sys.Canvas; };
  const all = [...document.querySelectorAll('.btn, .sel.pd-sel > select, .nst')].filter(shown);
  for (const e of all) {
    const name = (e.className || e.tagName) + ' ' + (e.textContent || '').trim().slice(0, 24), bg = cs(e).backgroundColor;
    if (bg !== clear && !sys.has(bg)) bad.push([name, 'fill', bg]);
    if (e.matches('select')) { const v = e.parentElement.querySelector('.sel-v'), w = cs(v).display === 'none' ? e : v; if (!sys.has(cs(w).color) || ratio(cs(w).color, ground(e)) < 4.5) bad.push([name, 'words', cs(w).color, ground(e)]); continue; }
    for (const w of [e, ...e.querySelectorAll('*')]) if (shown(w) && !w.closest('.sr, .u-sr, svg, input') && [...w.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) { const ink = cs(w).color, on = ground(w); if (!sys.has(ink) || ratio(ink, on) < 4.5) bad.push([name, w.className || w.tagName, ink, on]); }
  }
  return { seen: all.length, bad };
})()`;

for (const v of VIEWS)
  test(`in the app, ${v.view}: no screen's own tone is left on an older button, dropdown or stepper in High Contrast, Pill's mode against the system's`, { skip: !live && "CHROME is not set" }, async (t) => {
    const phone = v.view === "phone";
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger, signal: t.signal });
    try {
      const ids = seedScenes(app);
      const asks = seedAsks(app.hub, app.world.projects[0]);
      const all = Object.fromEntries(Object.entries({ ...scenes(ids), ...places(ids) }).map(([k, f]) => [k, f(phone, v.finger)]));
      const project = app.world.projects[0], thread = app.world.threads?.[0];
      const area = (a, path) => ({ project: null, screen: { kind: "settings-page", area: a, ...(path ? { path } : {}) } });
      const screens = {
        overview: { project, screen: { kind: "overview" } },
        inbox: { project: null, screen: { kind: "needs" } },
        ...Object.fromEntries(Object.entries(asks).filter(([, a]) => a?.id).map(([k, a]) => [`ask ${k}`, { project: null, screen: { kind: "needs", ask: a.id } }])),
        ...(thread ? { thread: { project, screen: { kind: "thread", id: thread } } } : {}),
        board: { project, screen: { kind: "board" } },
        routines: { project, screen: { kind: "runs" } },
        files: { project: null, screen: { kind: "files" } },
        ...Object.fromEntries(["general", "notifications", "models", "skills", "integrations", "memory", "vault", "voice", "places", "devices", "updates"].map((a) => [`settings ${a}`, area(a)])),
        "project settings": area("projects", [project]),
      };
      for (const [mode, scheme] of [["ink", "paper"], ["paper", "ink"]]) {
        const o = { ...v, mode, scheme, forced: true };
        const seen = {}, bad = [];
        const look = async (where) => {
          await app.run(PROBE);
          const r = await app.run(LEAKS);
          seen[where] = r.seen;
          for (const b of r.bad) bad.push(`${where}: ${J(b)}`);
        };
        for (const scene of [all.home, all.tabs, all.access, all.senders, all.channel, all.preapprove, all.roles, all.role, all.machine]) (await atScene(app, o, scene), await look(scene.name));
        await at(app, { ...o, hash: "", ready: `!!document.querySelector('.col, .main')` });
        for (const [where, place] of Object.entries(screens)) {
          await app.run(`(__pill.go(${J(place)}), true)`);
          await wait(900);
          await look(where);
        }
        const tag = `${v.view}, Pill ${mode}, the system ${scheme}`;
        assert.deepEqual([...new Set(bad)].slice(0, 25), [], `${tag}: a tone of the app's, or words that cannot be read`);
        assert.ok(seen.home > 0 && Object.values(seen).filter(Boolean).length >= 8 && Object.values(seen).reduce((a, b) => a + b, 0) >= 60, `${tag}: enough was read: ${J(seen)}`);
      }
    } finally {
      await app.close();
    }
  });

// itm_01MAQD3Y: the caret is Pill's ink, resolved on the screen the field is in, and Pill's theme is a person's own choice:
// Dark unless they say, so on a light High Contrast palette it was all but gone.
test("an older field's words, what is selected in them and its caret are seen in either palette, whatever Pill's theme", { skip: !live && "CHROME is not set" }, async (t) => {
  const [desktop] = VIEWS;
  const app = await openApp({ width: desktop.width, height: desktop.height, plugins: true, hover: true, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const all = scenes(seedScenes(app));
    // A `.fld` in Settings, and an outcome's Find, a `.srch` alone.
    const FIELDS = [["a sandbox provider's search", all.provider(false), ".us-page .sbxf .fld.srch input"], ["an outcome's Find", all.outcome(false), ".main .mh > .srch input"]];
    for (const [what, scene, field] of FIELDS) {
      for (const mode of MODES)
        for (const scheme of MODES) {
          const tag = `${what}, Pill's theme ${mode === "ink" ? "dark" : "light"}, the ${scheme === "ink" ? "dark" : "light"} palette`;
          await atScene(app, { ...desktop, mode, scheme, forced: true }, scene);
          await app.until(`!!document.querySelector(${J(field)})`, 15_000);
          await app.run(`(document.querySelector(${J(field)}).scrollIntoView({ block: 'center' }), true)`);
          await wait(300);
          await typed(app, field, tag);
          // The same pill round a text area, and round a field that is off.
          const others = await app.run(`(() => { const pill = document.querySelector(${J(field)}).parentElement, out = {}; for (const [k, tag, off] of [['area', 'textarea', false], ['off', 'input', true], ['area off', 'textarea', true]]) { const c = pill.cloneNode(false), e = document.createElement(tag); e.disabled = off; c.append(e); pill.after(c); const s = getComputedStyle(e); out[k] = [s.color, s.caretColor]; c.remove(); } return out; })()`);
          const sys = await app.run("__sys");
          console.log(`others, ${tag}: ${J({ others, FieldText: sys.FieldText, GrayText: sys.GrayText })}`);
          for (const [k, [, caret]] of Object.entries(others)) assert.equal(caret, sys.FieldText, `${tag}: ${k}'s caret`);
          assert.equal(others.off[0], sys.GrayText, `${tag}: a field that is off, in grey`);
        }
      // Without it the caret is Pill's own, as it was.
      await atScene(app, { ...desktop, mode: "ink", forced: false }, scene);
      const [caret, ink] = await app.run(`(() => { const e = document.querySelector(${J(field)}); return [getComputedStyle(e).caretColor, getComputedStyle(e.closest('.scr')).color]; })()`);
      assert.equal(caret, ink, what);
    }
  } finally {
    await app.close();
  }
});
