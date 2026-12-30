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
// A clear border round what a finger presses stays clear: a code block's and a command's Wrap and Copy, the composer's buttons and chips, a
// task's Holder, a file's Find; and Find inside a file tells its current match, as a thread's does (itm_01MAV0ZFVX4MDRDGZA9S5941PQ).
// So it does round every button of the file viewer, whatever the file: opted out where the button is made, not control by
// control, and swept for in every kind of file; round the way back to a thread's live end; and round a recording's Done
// wherever something can be spoken (itm_01MAXCMZ92KE1KD5JT1V78X2J5).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { COMPOSER, HARNESS, MODES, SETUP, VIEW, VIEWS, at, atScene, media, openComposer, openSetup, openView, OPEN_DISCUSSION, away, hover, mouse, scenes, seedScenes, seedView, wait } from "./high-contrast-forced-colors-shots.mjs";
import { ROUTES, seed } from "./input-counter-sizing.mjs";
import { LOCKUPS, STOP, compose, openPr, key, keyTo, openMenu, places } from "./high-contrast-keyboard-shots.mjs";
import { seedLongThread } from "./thread-ergonomics-shots.mjs";
import { askOf, cmd, madeId, seedAsks } from "./asks-interactive-world.mjs";
import { HC, contrast as ratio, near, pixels, rgb, typed } from "./forced-colors-pixels.mjs";
import { DONE, KINDS, MAIN, RECORDERS, SIZES, THICK, day, openWave, phaseOf, quiet, record, seen, stand, unrecord, waves } from "./high-contrast-wave3-shots.mjs";
import { BLOCK, CURRENT, FILE_CURRENT, FILE_FIND, accent, draft, fileFind, fileStep, followups, openFollowup, wikiFind, wikiStep } from "./high-contrast-followup-shots.mjs";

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
  ["design/settings2.css", /\[aria-current="page"\]/, 1],
  ["design/first-over-settings.css", /\[aria-current="page"\]/, 1],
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
  // A card's limit is the third: the currency in its pill is a `.pd-sel` that leaves the edge to the pill.
  ["design/forms.css", /\.sel\.pd-sel|\.btn\.pri/, 3],
  ["design/forms.css", /\.vt-cap-in/, 1],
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
    // Then the matches in the thread, the one stepped onto apart by the elements it is in, the bar's glass, its and the way
    // back's line, and the switches.
    ["[data-tf-current]", "forced-color-adjust:none;border-color:CanvasText!important;background:none!important;box-shadow:none!important;color:CanvasText!important;text-decoration-color:currentColor!important"],
    ["a[data-tf-current]", "color:LinkText!important"],
    ["[data-tf-current]>:not([data-tf-current])", "forced-color-adjust:auto"],
    ["::highlight(pill-find)", "background-color:Highlight;color:HighlightText"],
    ["::highlight(pill-find-current)", "background-color:Mark;color:MarkText;text-decoration:underline 2px MarkText"],
    [".tf-ic", "color:CanvasText"],
    [".tf-bar", "border:1px solid CanvasText;padding:3px"],
    [".tf-jump", "border:1px solid CanvasText;padding:3px 3px 3px 15px"],
    [".tf-t", "--u-hover:ButtonFace;--u-step:Highlight;--u-text:ButtonText;forced-color-adjust:none;background:ButtonFace;color:ButtonText;box-shadow:inset 0 0 0 1px ButtonBorder"],
    ['.tf-t[aria-pressed="true"]', "--u-text:HighlightText;background:Highlight;color:HighlightText;box-shadow:none"],
    [".tf-t:disabled", "color:GrayText;box-shadow:inset 0 0 0 1px GrayText;opacity:1"],
  ]);
  // Each line's 1px is taken from the padding its own rule gives.
  assert.match(css, /\n\.tf-bar\{[^}]*box-sizing:border-box;padding:4px;/);
  assert.match(css, /\n\.tf-jump\{[^}]*box-sizing:border-box;padding:4px 4px 4px 16px;/);
  assert.match(blocks[0], /\n  @supports selector\(::-webkit-scrollbar\)\{\n/);
  assert.doesNotMatch(css.replace(blocks[0], ""), /\b(?:Canvas|Mark)(?:Text)?\b|forced-color/);
});

test("the elements the match stepped onto is in are marked for High Contrast alone: no other rule, and nothing else, reads it", () => {
  const all = readdirSync(SRC, { recursive: true }).filter((f) => /\.(?:css|tsx?)$/.test(f)).filter((f) => readFileSync(resolve(SRC, f), "utf8").includes("data-tf-current")).sort();
  assert.deepEqual(all, ["thread/search/highlight.ts", "thread/search/search.css"]);
  const css = readFileSync(resolve(SRC, all[1]), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const [block] = css.match(/@media \(forced-colors:active\)\{\n[\s\S]*?\n\}/g);
  assert.equal(block.split("data-tf-current").length - 1, 4);
  assert.doesNotMatch(css.replace(block, ""), /data-tf-current/);
});

test("the kit's fields say their caret; an accent chosen gives its own to a caret and a selection, never in High Contrast", () => {
  assert.match(sheet("design/unified.css", /\.u-input/).forced[0], /\.u-input \{[^}]*forced-color-adjust: none;[^}]*caret-color: FieldText;/);
  assert.match(sheet("design/unified.css", /\.u-search/).forced[0], /\.u-search \{[^}]*forced-color-adjust: none;[^}]*caret-color: FieldText;/);
  const css = readFileSync(resolve(SRC, "appearance/appearance.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const blocks = css.match(/@media \(forced-colors: none\) \{[\s\S]*?\n\}/g) ?? [];
  assert.equal(blocks.length, 1);
  assert.match(blocks[0], /caret-color: var\(--u-caret\) !important;/);
  assert.match(blocks[0], /::selection \{\s*background: var\(--u-select\) !important;\s*color: var\(--u-text\) !important;/);
  assert.doesNotMatch(css.replace(blocks[0], ""), /caret-color|::selection/);
});

test("a finger's icon buttons in an outcome's and a task's heads keep their clear edge clear: opted out, never painted the page's colour", () => {
  const css = readFileSync(resolve(SRC, "design/tablet-touch.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const [block, ...more] = css.match(/@media \(pointer:coarse\) and \(forced-colors:active\)\{\n[\s\S]*?\n\}/g) ?? [];
  assert.ok(block && !more.length);
  const all = ".s10e :is(.tkbar>.xb,.mh.omh>.omc,.tkd>.ih>:is(.cpi,.tf-open))";
  assert.equal(block.split(all).length, 4, "at rest, pressed or open, and pointed at");
  assert.match(block, /forced-color-adjust:none;color:ButtonText\}/);
  assert.doesNotMatch(block, /(?:[\s;{])(?:border|height|width|padding|margin)[\w-]*:|outline/, "nothing moves");
  assert.doesNotMatch(css.replace(block, ""), /forced-color|\bButton(?:Face|Text|Border)\b/);
});

/** A sheet's own `forced-colors: active` blocks whose first rule names `own`, and what is left of the sheet without them. */
function blocksOf(file, own) {
  const css = readFileSync(resolve(SRC, file), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const all = (css.match(/@media \(forced-colors: ?active\)[^{\n]*\{\n[\s\S]*?\n\}/g) ?? []).filter((b) => own.test(b.split("\n")[1]));
  return { all, rest: all.reduce((t, b) => t.replace(b, ""), css) };
}

test("a finger's clear border on a code block's buttons, the composer's, a task's Holder and a file's Find stays clear: opted out, its edge inside the fill, nothing moved", () => {
  for (const [file, own, count] of [
    ["design/structured-content.css", /u-wrap/, 2],
    ["design/composer-next.css", /\.sendc>\.ib\.tn/, 1],
    ["design/outcome-ledger.css", /\.cr \.chip/, 1],
    // The file viewer's buttons where each is made, and beside them Find's fields.
    ["deliverables/deliverables.css", /^\s*:is\(\.dlv-btn,\.dlv-tool,\.dlv-icon-btn,\.dlv-tab,\.dlv-rev-btn,\.dlv-retry,\.dlv-sheet-stat-pick,\.dla-tool,\.dla-review-chip,\.dlv-prov-mode,\.dlv-prov-conflict\)\{/, 1],
    ["deliverables/deliverables.css", /\.dlv-find-well/, 1],
    ["design/dictation-wave.css", /\.vcb > \.ib\.tn\.vcb-done/, 1],
    ["design/thread-unified.css", /\.desk-dn/, 1],
  ]) {
    const { all, rest } = blocksOf(file, own), block = all.join("\n");
    assert.equal(all.length, count, file);
    assert.match(block, /forced-color-adjust: ?none/, file);
    assert.match(block, /inset 0 0 0 (?:1px|var\(--_fw,1px\)) (?:ButtonBorder|var\(--_line\)|var\(--_fl,ButtonBorder\))/, file);
    // The one corner said is the redline's thumb's, inside its clear edge: it turns the fill's corners and moves nothing.
    assert.doesNotMatch(block.replace("{border-radius:calc(22px - var(--_in))/22px}", ""), /[\s;{](?:border|height|width|padding|margin|inset|min-|max-)[\w-]*:/, `${file}: nothing moves, and the border is never painted the page's colour`);
    assert.doesNotMatch(block, /outline(?!-offset)|\bCanvas\b/, `${file}: an outline goes with the focus`);
    assert.doesNotMatch(block, /#[0-9a-f]{3,8}\b|rgba?\(/i, `${file}: the system's colours alone`);
    assert.doesNotMatch(rest.replace(/@media \(forced-colors: ?active\)[\s\S]*?\n\}/g, ""), /forced-color-adjust|\bButton(?:Face|Text|Border)\b/, file);
  }
  // The Wiki's own rules fill and ink the same buttons by the tokens told above, and by no colour of their own.
  const wiki = readFileSync(resolve(SRC, "wiki/wiki.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const [told] = blocksOf("design/structured-content.css", /u-wrap/).all;
  const read = [...wiki.matchAll(/([^{}]*button\.u-(?:wrap|copy)[^{}]*)\{([^{}]*)\}/g)].flatMap(([, , body]) => [...body.matchAll(/(?:^|;)(?:background-color|color):([^;]+)/g)].map((m) => m[1]));
  assert.ok(read.length > 6);
  for (const v of read) {
    assert.match(v, /^(?:var\(--[\w-]+\)|color-mix\(in srgb,var\(--[\w-]+\) \d+%,var\(--[\w-]+\)\))$/, `${v}: a token, or one mix of two`);
    for (const [, t] of v.matchAll(/var\((--[\w-]+)\)/g)) assert.ok(told.includes(`${t}: transparent;`) || told.includes(`${t}: ButtonText;`), `${v} is told`);
  }
  // So does a command's block, whose head is another (jobs/Play.tsx): it is in every rule beside the other one.
  const canvas = readFileSync(resolve(SRC, "design/canvas.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  // A step past (the keyboard on a Wrap that is on, on Run and on Stop) is a mix of those same tokens, as the other one's is.
  // Run's, and its output's Stop and Copy, are held to them too.
  const TOLD = String.raw`var\(--(?:step|text|text-2)\)`, TELLS = new RegExp(`^(?:${TOLD}|color-mix\\(in srgb,\\s*${TOLD} \\d+%,\\s*${TOLD}\\))$`);
  const said = (sel) => [...canvas.matchAll(/([^{}]*)\{([^{}]*)\}/g)].filter(([, s]) => sel.test(s)).flatMap(([, , body]) => [...body.matchAll(/(?:^|;)(?:background-color|color):([^;]+)/g)].map((m) => m[1]));
  for (const [sel, least] of [[/\.cbhd \.u-ib/, 4], [/\.cbhd \.cbp/, 1], [/\.cbk \.jos \.(?:ib|btn)/, 3]]) {
    const own = said(sel);
    assert.ok(own.length >= least, `${sel}: ${J(own)}`);
    for (const v of own) assert.match(v, TELLS, `${sel}: ${v} is told`);
  }
  const both = blocksOf("design/structured-content.css", /u-wrap/).all.join("\n").match(/[^{}]*button\.u-(?:wrap|copy)[^{}]*\{/g);
  assert.equal(both.length, 5);
  for (const sel of both) assert.match(sel, /code-header[^,]*(?:\([^)]*\)[^,]*)*,\s*\.cbhd[ :]/, sel);
});

test("a clear border is opted out, and says how wide it is beside it, so it is never a ring and the keyboard's stands 2px off the fill whatever the border", () => {
  const css = (file) => readFileSync(resolve(SRC, file), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const rulesOf = (file) => [...css(file).matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, sel, body]) => [sel.trim(), body]);
  /** A list of selectors' own, its commas inside `:is()` and `:not()` left alone; and one's parts, the last the element it is of. */
  const cut = (sel, at) => { const out = [""]; let deep = 0; for (const c of sel) { deep += c === "(" || c === "[" ? 1 : c === ")" || c === "]" ? -1 : 0; if (!deep && at.test(c)) out.push(""); else out[out.length - 1] += c; } return out.map((s) => s.trim()).filter(Boolean); };
  /** What a part is named by: its own names, or, where it has none, each of those its `:is()` offers. */
  const named = (part) => { const own = part.replace(/:[\w-]+\((?:[^()]|\([^()]*\))*\)/g, "").match(/\.[\w-]+|\[[^\]]+\]|^[a-z]+/g); return own ? [own] : cut(part.match(/^:(?:is|where)\((.*)\)/)?.[1] ?? "", /,/).map((s) => named(cut(s, /[\s>+~]/).at(-1))[0]); };
  // What the viewer, the way back and Done opt out, by name.
  const outs = (file) => [...css(file).matchAll(/forced-color-adjust: ?none/g)].map(({ index }) => css(file).slice(0, css(file).lastIndexOf("{", index)).match(/[^{};]+$/)[0].trim());
  const opted = new Set(["deliverables/deliverables.css", "deliverables/adapters/adapters.css", "deliverables/office/css/redline.css", "design/thread-unified.css", "design/dictation-wave.css"].flatMap(outs).flatMap((sel) => cut(sel, /,/)).flatMap((s) => named(cut(s, /[\s>+~]/).at(-1))).flat());
  assert.ok([".dlv-btn", ".dlv-retry", ".dlv-sheet-stat-pick", ".desk-dn", ".vcb-done"].every((n) => opted.has(n)), [...opted].join());
  // Every clear edge of the viewer's three sheets, a field's too: each is of a thing opted out, or right inside one (it is inherited).
  let edges = 0;
  for (const [file, own] of [["deliverables/deliverables.css", /./], ["deliverables/adapters/adapters.css", /./], ["deliverables/office/css/redline.css", /./], ["design/thread-unified.css", /\.desk-dn$/], ["design/composer-next.css", /\.vcb-done/], ["design/in-app.css", /\.vcb-done/]])
    for (const [sel, body] of rulesOf(file)) {
      if (!own.test(sel) || !/(?:^|[;\s])border(?:-block|-inline)?: ?(?:solid (?:\d+px|calc\([^;]*\))|\d+px solid) transparent/.test(body)) continue;
      for (const one of cut(sel, /,/)) {
        const [parent, part] = [undefined, ...cut(one, /[\s>+~]/)].slice(-2);
        edges++;
        for (const names of named(part)) assert.ok(names.some((n) => opted.has(n)) || (parent && named(parent).every((up) => up.some((n) => opted.has(n)))), `${file}: ${one} has a clear edge High Contrast would draw`);
      }
    }
  assert.ok(edges >= 28, `${edges} clear edges`);
  // Every button of the viewer's with the same clear border all round (a field has no ring), the way back's and Done's: the width said is the border's own.
  for (const [file, own, least] of [
    ["deliverables/deliverables.css", /^(?!.*(?:\.dlv-input|\.dlv-find-well)$)/, 8],
    ["deliverables/adapters/adapters.css", /./, 5],
    ["deliverables/office/css/redline.css", /./, 1],
    ["design/thread-unified.css", /\.desk-dn$/, 1],
    ["design/composer-next.css", /\.vcb-done/, 2],
    ["design/in-app.css", /\.vcb-done/, 1],
  ]) {
    const all = rulesOf(file), rules = all.map(([sel, body]) => [sel, body, body.match(/(?:^|[;\s])border: ?(?:solid (\d+)px|(\d+)px solid) transparent/)]).filter(([sel, , edge]) => edge && own.test(sel));
    assert.ok(rules.length >= least, `${file}: ${rules.length} clear borders`);
    for (const [sel, body, edge] of rules) assert.equal([body, ...all.filter(([s]) => s === sel).map(([, b]) => b)].join(";").match(/--u-clear: ?(\d+)px/)?.[1], edge[1] ?? edge[2], `${file}: ${sel}`);
  }
  // The one sum, with a border of nothing where none is said.
  const sum = "outline-offset:calc(2px - var(--u-clear,0px))";
  assert.equal(css("deliverables/deliverables.css").split(sum).length, 3);
  assert.equal(css("design/thread-unified.css").split(sum).length, 2);
  assert.doesNotMatch([css("deliverables/deliverables.css"), css("design/thread-unified.css"), css("design/no-focus-outline.css")].join(), /var\(--u-clear\)/);
});

test("the elements a file's match stands in are marked for High Contrast alone, by names of their own, in the page as in a shadow root", async () => {
  const files = readdirSync(SRC, { recursive: true }).filter((f) => /\.(?:css|tsx?)$/.test(f)).map((f) => [f, readFileSync(resolve(SRC, f), "utf8")]);
  const has = (name) => files.filter(([, t]) => t.includes(name)).map(([f]) => f).sort();
  assert.deepEqual(has("data-dlv-find-current"), ["deliverables/deliverables.css", "deliverables/findInFile.ts"]);
  assert.deepEqual(has("data-dlv-docfind-current"), ["deliverables/office/DocumentEditor.tsx", "deliverables/office/css/document.css"]);
  const said = (css) => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, sel, body]) => [sel.trim(), body]);
  const WANT = (mark, all, on) => [
    [`[${mark}]`, "forced-color-adjust:none;border-color:CanvasText!important;background:none!important;box-shadow:none!important;color:CanvasText!important;text-decoration-color:currentColor!important"],
    [`a[${mark}]`, "color:LinkText!important"],
    [`[${mark}]>:not([${mark}])`, "forced-color-adjust:auto"],
    [`::highlight(${all})`, "background-color:Highlight;color:HighlightText"],
    [`::highlight(${on})`, "background-color:Mark;color:MarkText;text-decoration:underline 2px MarkText"],
  ];
  /** A sheet's rules for a match, with what only holds them to the surface, or off a PDF's page, left out. */
  const bare = (rules) => rules.map(([sel, body]) => [sel.replace(/:not\(:where\(\.dla-pdf-page,\.dla-pdf-page \*\)\)/g, "").replace(/^:where\([^)]*\)/, ""), body]);
  for (const [file, own, ...names] of [
    ["deliverables/deliverables.css", /data-dlv-find-current/, "data-dlv-find-current", "dlv-find", "dlv-find-current"],
    ["deliverables/office/css/document.css", /data-dlv-docfind-current/, "data-dlv-docfind-current", "dlv-docfind", "dlv-docfind-on"],
  ]) {
    const { all, rest } = blocksOf(file, own);
    assert.equal(all.length, 1, file);
    assert.deepEqual(bare(said(all[0].slice(all[0].indexOf("{") + 1))), WANT(...names), file);
    assert.doesNotMatch(rest, new RegExp(names[0]), `${file}: no rule reads it outside High Contrast`);
  }
  // A PDF's see-through words lie over drawn ones: never given an ink, a link's neither.
  assert.equal(readFileSync(resolve(SRC, "deliverables/deliverables.css"), "utf8").split("[data-dlv-find-current]:not(:where(.dla-pdf-page,.dla-pdf-page *))").length, 4);
  const shadow = files.find(([f]) => f === "deliverables/findInFile.ts")[1].match(/FIND_SHADOW_HC_CSS =\s*"@media \(forced-colors:active\)\{(.*)\}";/)[1];
  assert.deepEqual(said(shadow), WANT("data-dlv-find-current", "dlv-find", "dlv-find-current"));
});

test("a tablet's head buttons have an edge under a pointer that hovers beside a finger, and only there", () => {
  const css = readFileSync(resolve(SRC, "design/tablet-touch.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const [block] = css.match(/@media \(pointer:coarse\) and \(forced-colors:active\)\{\n[\s\S]*?\n\}/g);
  const hovers = [...block.matchAll(/[^{}]*:hover\{([^}]*)\}/g)];
  assert.deepEqual(hovers.map((m) => m[1]), ["box-shadow:inset 0 0 0 1px ButtonBorder"]);
  assert.match(block, /@media \(any-hover:hover\)\{\s*\.bd [^{}]*:hover\{box-shadow:inset 0 0 0 1px ButtonBorder\}\s*\}/);
});

test("a frame's row in the Screenshots strip is as tall as what it says, however many there are", () => {
  // `auto` rows of a strip out of room give way to their own `min-height`: its two lines stood out of a 32px row, and the newest was cut.
  assert.match(readFileSync(resolve(SRC, "thread/session-strip.css"), "utf8"), /\n\.ssp-film\{display:grid;grid-auto-rows:max-content;[^}]*overflow-y:auto/);
});

test("the screenshots panel from a phone's foot has the frame Find's results have there, the enlarged one an edge, the one shown the system's selection", () => {
  const css = readFileSync(resolve(SRC, "thread/session-strip.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const [block, ...more] = css.match(/@media \(forced-colors:active\)\{\n[\s\S]*?\n\}/g) ?? [];
  assert.ok(block && !more.length);
  assert.ok(block.includes('.th>.lnp.ssp[data-mode="sheet"]{box-sizing:border-box;border:1px solid CanvasText;border-bottom:0}'));
  // The enlarged frame's line takes its 1px from the padding: the picture stays as large.
  assert.match(css, /\.th>\.ssp-big\{[^}]*padding:12px 16px;/);
  assert.ok(block.includes(".th>.ssp-big{padding:11px 15px;border:1px solid CanvasText}"));
  assert.match(block, /\.ssp-film\{margin-inline-end:-11px;padding-inline-end:3px;scrollbar-gutter:stable;/);
  assert.match(block, /\.ssp-film>:not\(\[aria-selected="true"\]\)\{forced-color-adjust:auto\}/);
  assert.match(block, /\.ssp-f\[aria-selected="true"\]\{[^}]*forced-color-adjust:none;background:Highlight;color:HighlightText\}/);
  assert.doesNotMatch(block, /outline/);
  assert.doesNotMatch(css.replace(block, ""), /forced-color|\b(?:Canvas|Highlight)(?:Text)?\b/);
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
  const byGround = weight('html[data-ground="paper"] .wmk.wmk > svg:first-child');
  assert.ok(side.includes('html[data-ground="paper"] .wmk.wmk > svg:first-child') && over(mine, byGround), "over the swap by the ground");
  assert.ok(over(byGround, weight(".pd[data-mode=paper] .wmk svg:first-child")), "itself over the boards'");
  const buddy = [...side.matchAll(/([^{}]+)\{display:none\}/g)].map((m) => m[1].trim()).filter((s) => /\.wmk>svg$/.test(s));
  assert.ok(buddy.length >= 2, "the narrow steps are read");
  for (const s of buddy) assert.ok(over(weight(s), mine), `under ${s}`);
  assert.ok(over(weight(swaps(vault).dark[0][0]), weight('html[data-ground="paper"] .vf-page .vf-foot .vf-wmk svg:last-child')), "the form's, over its own");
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

/** The way back on a phone's root, a crumb over the Assistant's name: a pop-out's alone, come to it from another screen. Its ring is its words' (`FACE`). */
const ROOT_CRUMB = ".asx.aphn:not(.adet) .amh>.u-cr .u-cr-a", FACE = `${ROOT_CRUMB}>.u-cr-g`;
/** A pop-out's one button, in the bar at the window's top: a ring outside its box was cut there (itm_01MAVQSN17XPPM84S260BFRKM1). */
const OPEN_IN_MAIN = "header.pob > button.btn.pob-main";
const barUp = `!!document.querySelector(${J(OPEN_IN_MAIN)})?.getClientRects().length`;
/**
 * The Assistant's tabs in a pop-out, opened on Home, then gone on to them: one as narrow as a phone has a crumb over
 * them (`trailIn`, shell/breadcrumbs.ts). Up once its bar is: it draws no sidebar, and what Home shows in it differs by width.
 */
const poppedOut = (tabs, phone) => ({ ...tabs, name: "assistant-popout", hash: "&popout=1", ready: barUp, opened: `${tabs.opened} && ${phone ? `!!document.querySelector(${J(ROOT_CRUMB)})?.getClientRects().length` : barUp}` });
/** Pre-approve where the Assistant shows one thing at a time: its plus alone, at the bar's end. */
const PLUS = ".asx.astk .amh>button.ib.apreb";

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast shows where the keyboard is, at every stop, and nowhere a mouse or a finger pressed; without it nothing does`, { skip: !live && "CHROME is not set" }, async (t) => {
    const phone = v.view === "phone";
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const ids = seedScenes(app);
      const all = Object.fromEntries(Object.entries({ ...scenes(ids), ...places(ids) }).map(([k, f]) => [k, f(phone, v.finger)]));
      const popped = poppedOut(all.tabs, phone);
      for (const mode of MODES) {
        const o = { ...v, mode, forced: true };
        const tag = `${v.view} ${mode}`;
        const to = async (scene) => (await atScene(app, o, scene), app.run(`(document.activeElement?.blur(), true)`), app.run(PROBE));
        /** Each kind by name: `[selector, the ring's colour, how far out, what has the ring where it is not its own]`, focused by the keyboard; then pressed: nothing. */
        const rings = async (scene, list) => {
          const sys = await to(scene);
          for (const [sel, colour, off, face = sel] of list) {
            await keyTo(app, sel);
            const { on, width } = await ring(app, sel), r = await ring(app, face);
            assert.deepEqual([on, r.style, r.width, r.colour, r.off], [true, "solid", 2, sys[colour], off], `${tag}: ${scene.name}: ${sel}`);
            if (face !== sel) assert.equal(width, 0, `${tag}: ${scene.name}: ${sel}: one ring, its face's`);
            // Let go first: a press on what has the keyboard's focus already moves none, and the browser keeps its mark.
            await app.run(`(document.activeElement.blur(), true)`);
            await pressed(app, sel, v.finger);
            for (const e of new Set([sel, face])) assert.equal((await ring(app, e)).width, 0, `${tag}: ${scene.name}: ${e} pressed by a ${v.finger ? "finger" : "mouse"}`);
          }
        };
        // A finger's button too: 2px clear of the pill it paints, all round, though its box is 4px taller each way.
        await rings(HARNESS, [[PLAIN, "CanvasText", 2], [ON, "HighlightText", -4], [OFF, "CanvasText", -2], ...(phone ? [] : [[`${NAV}[aria-current="page"]`, "HighlightText", -4], [`${NAV}:not([aria-current])`, "CanvasText", -2]])]);
        await rings(all.nav, phone
          ? [[".rail > button[aria-current]", "HighlightText", -4], [".u-dock-b[data-tab=search]", "CanvasText", -2]]
          : [[".rail > button:not([aria-current])", "CanvasText", -2], [".rail > button[aria-current]", "HighlightText", -4], ['.col .row.vw-row[aria-current="page"]', "HighlightText", -4], [".col .row:not([aria-current])", "CanvasText", -2]]);
        await rings(all.access, [['.asx .aacs > [aria-checked="true"]', "HighlightText", -4], ['.asx .aacs > [aria-checked="false"]', "CanvasText", -2]]);
        await rings(all.tabs, [['.atabs [data-slot=tabs-tab][aria-selected="false"]', "CanvasText", -2]]);
        // The bar's button and the plus are against the window's edge: a ring outside either's box would be cut there. The crumb's words stand clear of it, its ring round them.
        await rings(popped, [[OPEN_IN_MAIN, "CanvasText", -2], ...(phone ? [[ROOT_CRUMB, "CanvasText", 2, FACE], [PLUS, "CanvasText", -2]] : [])]);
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
          await app.until(`!!document.querySelector('.u-tip:popover-open')`, 5_000);
          assert.deepEqual(await app.run(`(() => { const s = getComputedStyle(document.querySelector('.u-tip:popover-open')); return [s.outlineStyle, s.outlineWidth, s.outlineColor, s.outlineOffset]; })()`), ["solid", "1px", sys.CanvasText, "-1px"], `${tag}: the rail's label`);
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
        let atCrumb = null, atMain = null;
        for (const scene of [HARNESS, all.nav, all.project, all.assistant, all.tabs, all.access, all.preapprove, all.search, all.provider, all.role, all.roles, all.machine, all.wiki, all.dockMore, all.filters, popped].concat(all.chat, { ...COMPOSER, act: compose }).filter(Boolean)) {
          await to(scene);
          for (let i = 0; i < 45; i++) {
            await key(app, "Tab");
            await wait(20);
            let s = await app.run(STOP);
            // Read again once whatever moved under it (a list scrolled to it, a picture come in) stands still.
            if (s?.fault) (await wait(400), (s = await app.run(STOP)));
            if (!s) continue;
            met[s.by] = (met[s.by] ?? 0) + 1;
            if (scene === popped && (await app.run(`document.activeElement.matches(${J(ROOT_CRUMB)})`))) atCrumb ??= s;
            if (scene === popped && (await app.run(`document.activeElement.matches(${J(OPEN_IN_MAIN)})`))) atMain ??= s;
            if (s.fault) bad.push(`${scene.name}: ${J(s)}`);
          }
        }
        assert.deepEqual([atMain?.by, atMain?.ring, atMain?.fault], ["ring", { w: 2, off: -2, c: "CT" }, null], `${tag}: the walk stops at the pop-out's Open in main: ${J(atMain)}`);
        if (phone) assert.deepEqual([atCrumb?.by, atCrumb?.ring, atCrumb?.fault], ["ring", { w: 2, off: 2, c: "CT" }, null], `${tag}: the walk stops at the pop-out's crumb: ${J(atCrumb)}`);
        assert.ok(met.ring >= 100 && met.line >= 5, `${tag}: the walk's stops: ${J(met)}`);
        assert.deepEqual([...new Set(bad)].slice(0, 20), [], `${tag}: a stop with no mark, a cut one or one that cannot be told`);
      }
      // Without High Contrast the same walk meets no ring, no thicker line and no system colour.
      for (const scene of [HARNESS, all.nav, all.tabs, all.search, all.roles, popped]) {
        await atScene(app, { ...v, mode: "ink", forced: false }, scene);
        await app.run(PROBE);
        for (let i = 0; i < 25; i++) {
          await key(app, "Tab");
          const s = await app.run(STOP);
          assert.ok(!s || !["ring", "line", "fill"].includes(s.by), `${v.view}: ${scene.name}, normal: ${J(s)}`);
        }
        if (scene !== popped) continue;
        for (const [sel, face = sel] of [[OPEN_IN_MAIN], ...(phone ? [[ROOT_CRUMB, FACE]] : [])]) {
          await keyTo(app, sel);
          const r = await ring(app, sel);
          assert.deepEqual([r.on, r.width, (await ring(app, face)).width], [true, 0, 0], `${v.view}: ${scene.name}, normal: ${sel}`);
          await app.run(`(document.activeElement.blur(), true)`);
          await pressed(app, sel, v.finger);
          for (const e of new Set([sel, face])) assert.equal((await ring(app, e)).width, 0, `${v.view}: ${scene.name}, normal: ${e} pressed`);
        }
      }
    } finally {
      await app.close();
    }
  });

// Between a tablet and a desktop's full width, under a mouse: the sidebar leaves the Assistant room for one thing at a time.
test("in the app, a narrow desktop: High Contrast shows the keyboard on the Assistant's Pre-approve, whole, and not after a mouse's press; without it nothing does", { skip: !live && "CHROME is not set" }, async (t) => {
  const v = { width: 1000, height: 900, finger: false };
  const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: true, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const tabs = places(seedScenes(app)).tabs();
    for (const mode of MODES)
      for (const forced of [true, false]) {
        const tag = `narrow desktop ${mode}${forced ? "" : ", normal"}`;
        await atScene(app, { ...v, mode, forced }, { ...tabs, opened: `${tabs.opened} && !!document.querySelector(${J(PLUS)})?.getClientRects().length` });
        const sys = await app.run(PROBE);
        await keyTo(app, PLUS);
        const r = await ring(app, PLUS), s = await app.run(STOP);
        assert.equal(r.on, true, `${tag}: it has the keyboard's focus`);
        if (forced) {
          assert.deepEqual([r.style, r.width, r.colour, r.off], ["solid", 2, sys.CanvasText, -2], tag);
          assert.deepEqual([s?.by, s?.fault], ["ring", null], `${tag}: whole: ${J(s)}`);
        } else assert.equal(r.width, 0, tag);
        // Let go first: a press on what has the keyboard's focus already moves none, and the browser keeps its mark.
        await app.run(`(document.activeElement.blur(), true)`);
        await pressed(app, PLUS, false);
        assert.equal((await ring(app, PLUS)).width, 0, `${tag}: pressed by a mouse`);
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

// itm_01MAS1Z9P6FXE9C5AFSPSSJ0F9: the kit's own fields the same, and an accent, whose own caret and selection are
// `!important`, over every kind of field: the older pill's, the drawer's and the kit's.
test("a kit field's words, what is selected in them and its caret are seen in either palette, whatever Pill's theme; so with an accent, in any field", { skip: !live && "CHROME is not set" }, async (t) => {
  const [desktop] = VIEWS;
  const app = await openFollowup({ accents: true, width: desktop.width, height: desktop.height, hover: true, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const all = scenes(app.ids), f = await seedLongThread(app.hub, app.world.projects[0]);
    const drawer = {
      ...HOME, name: "drawer", open: `__pill.go(${J({ project: f.project, screen: { kind: "thread", id: f.thread } })})`, opened: `!!document.querySelector('.thh .te-ab')`,
      act: async (a) => (await wait(900), await a.run(`(document.querySelector('.thh .te-ab').click(), true)`), await a.until(`!!document.querySelector('.th > .te-assets .te-q')`, 10_000), await wait(500)),
    };
    const kit = [["Settings' search", all.search(false), ".us-side .u-search > .u-search-in, .u-search > .u-search-in"], ["a role's sheet", all.role(), ".rl-sh input.u-input"]];
    const rest = [["a sandbox provider's search", all.provider(false), ".us-page .sbxf .fld.srch input"], ["the drawer's search", drawer, ".th > .te-assets .te-q"]];
    // None, a named one, and a pale one of the member's own.
    for (const hue of [null, "indigo", "#F2EBC8"]) {
      await at(app, { ...desktop, mode: "ink", forced: false, ...HOME });
      await accent(app, hue);
      for (const [what, scene, field] of hue ? [...kit, ...rest] : kit) {
        for (const mode of MODES)
          for (const scheme of MODES) {
            await atScene(app, { ...desktop, mode, scheme, forced: true }, scene);
            await app.until(`document.documentElement.hasAttribute('data-u-accent') === ${!!hue}`, 10_000);
            await app.run(`(document.querySelector(${J(field)}).scrollIntoView({ block: 'center' }), true)`);
            await wait(300);
            await typed(app, field, `${what}, accent ${hue ?? "none"}, Pill's theme ${mode === "ink" ? "dark" : "light"}, the ${scheme === "ink" ? "dark" : "light"} palette`);
          }
        // Without it both are the accent's, as they were.
        await atScene(app, { ...desktop, mode: "ink", forced: false }, scene);
        const own = await app.run(`(() => { const e = document.querySelector(${J(field)}), of = (c) => { const i = document.createElement('i'); i.style.color = c; e.parentElement.append(i); const v = getComputedStyle(i).color; i.remove(); return v; }; return { caret: getComputedStyle(e).caretColor, accent: of('var(--u-caret)'), select: of('var(--u-select)'), selected: getComputedStyle(e, '::selection').backgroundColor }; })()`);
        assert.equal(own.caret, own.accent, `${what}, accent ${hue}: its caret`);
        if (hue) assert.equal(own.selected, own.select, `${what}, accent ${hue}: its selection`);
      }
    }
  } finally {
    await app.close();
  }
});

/** `sides`' corners of a box that is round at both ends. */
const CAPSULE = 99;
/** The screen along the four sides of `sel`, `d` in from its edge, clear of its round corners by `r` (a capsule's, half its height): the share of each that is `colour`. */
async function sides(app, sel, d, r, colour) {
  const points = await app.run(`(() => { const b = [...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length).getBoundingClientRect(), n = 60, r = Math.min(${r}, b.height / 2 - 1), on = (a, z, f) => Array.from({ length: n }, (_, i) => f(a + ((z - a) * (i + 0.5)) / n)), low = Math.min(b.bottom, innerHeight); return { top: on(b.left + r, b.right - r, (x) => [x, b.top + ${d}]), end: on(b.top + r, low - r, (y) => [b.right - ${d}, y]), foot: on(b.left + r, b.right - r, (x) => [x, b.bottom - ${d}]), start: on(b.top + r, low - r, (y) => [b.left + ${d}, y]) }; })()`);
  const flat = Object.entries(points).flatMap(([k, all]) => all.map((p, i) => [`${k} ${i}`, p]));
  const got = (await pixels(app, { at: Object.fromEntries(flat.map(([k, p]) => [k, J(p)])) })).at;
  return Object.fromEntries(Object.keys(points).map((k) => [k, points[k].filter((_, i) => got[`${k} ${i}`] && near(got[`${k} ${i}`], rgb(colour))).length / points[k].length]));
}
/**
 * The line round a capsule's two ends, at half its height. An end is all curve, which the browser may draw a part of a pixel
 * in or out, so no one column is sure to be the line: each row is read from its edge inward, `ink` on `ground`. `wide`: the
 * line's width in CSS pixels, the least and the most of any row. `line`: the share of rows that are one pixel wide, within a
 * tenth (the pill stands on whole pixels, however wide its day; none reads 0 and a double one 2), of the line's own colour at the heart; `clear`: that have nothing against it.
 */
async function ends(app, sel, ink, ground) {
  const rows = await app.run(`(() => { const b = [...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length).getBoundingClientRect(), k = devicePixelRatio, mid = (b.top + b.bottom) / 2, row = (from, by) => [-0.75, -0.25, 0.25, 0.75].map((y) => Array.from({ length: 3 * k }, (_, i) => [(from + by * i + 0.5) / k, mid + y])); return { k, end: row(Math.ceil(b.right * k) - 1, -1), start: row(Math.floor(b.left * k), 1) }; })()`);
  const sides = ["end", "start"], [i, g] = [rgb(ink), rgb(ground)], share = (all) => all.filter(Boolean).length / all.length;
  const got = (await pixels(app, { at: Object.fromEntries(sides.flatMap((s) => rows[s].flatMap((row, y) => row.map((p, x) => [`${s} ${y} ${x}`, J(p)])))) })).at;
  // How much of a pixel is ink: 0 the ground, 1 the line's own colour.
  const much = (c) => c.reduce((sum, v, n) => sum + Math.abs(v - g[n]), 0) / i.reduce((sum, v, n) => sum + Math.abs(v - g[n]), 0);
  const out = { line: {}, clear: {}, wide: {} };
  for (const s of sides) {
    const read = rows[s].map((row, y) => row.map((_, x) => much(got[`${s} ${y} ${x}`]))), wide = read.map((row) => row.reduce((a, b) => a + b, 0) / rows.k);
    out.wide[s] = [Math.min(...wide), Math.max(...wide)].map((w) => Math.round(w * 100) / 100);
    out.line[s] = share(read.map((row, y) => Math.abs(wide[y] - 1) <= 0.1 && Math.max(...row) >= 0.95));
    out.clear[s] = share(read.map((row) => row.slice(2 * rows.k).every((v) => v <= 0.1)));
  }
  return out;
}
/** A painted highlight as the screen has it, one that is whole in sight, never half under Find's bar, whose line would be read as its own (and not in `but` too, where a Find paints the one it stands on in both): its fill (the commonest tone in it), its ink (the furthest from that), and whether a line runs under its words. */
async function lit(app, name, within = ".msgs, .wk-md", but = "") {
  const b = await app.run(`(() => { const not = [...(CSS.highlights.get(${J(but)}) ?? [])]; for (const r of CSS.highlights.get(${J(name)}) ?? []) { if (not.some((x) => x.startContainer === r.startContainer && x.startOffset === r.startOffset)) continue; const b = r.getClientRects()[0]; if (!b || b.width < 8 || b.top < 0 || b.bottom > innerHeight) continue; if ([b.top + 1, (b.top + b.bottom) / 2, b.bottom - 1].every((y) => document.elementFromPoint((b.left + b.right) / 2, y)?.closest(${J(within)}))) return [b.left, b.top, b.right, b.bottom]; } return null; })()`);
  assert.ok(b, `a ${name} in sight`);
  return tones(app, b);
}
/** The fill, the ink and the line of what is painted in the box `b`. */
async function tones(app, b) {
  const points = [];
  for (let y = b[1] + 1; y < b[3] - 1; y += 0.5) for (let x = b[0] + 0.5; x < b[2] - 0.5; x += 0.5) points.push([x, y]);
  const all = Object.values((await pixels(app, { at: Object.fromEntries(points.map((p, i) => [`p${i}`, J(p)])) })).at), seen = new Map();
  for (const c of all) seen.set(c.join(), (seen.get(c.join()) ?? 0) + 1);
  const fill = [...seen].sort((x, y) => y[1] - x[1])[0][0].split(",").map(Number);
  const ink = all.reduce((best, c) => (ratio(c, fill) > ratio(best, fill) ? c : best), fill), rows = new Map();
  points.forEach(([, y], i) => rows.set(y, [...(rows.get(y) ?? []), near(all[i], ink, 40)]));
  // `line`: the most of its width any one row of it is in its ink.
  return { fill, ink, line: Math.max(...[...rows.values()].map((r) => r.filter(Boolean).length / r.length)) };
}
/** Every icon button of a head: its size, and each side of a finger's clear edge as the browser draws it. */
const HEAD = (sel) => `[...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length).map((e) => { const s = getComputedStyle(e), b = e.getBoundingClientRect(), S = ['Top', 'Right', 'Bottom', 'Left']; return { is: e.className, box: [b.width, b.height, b.left, b.top].map((n) => Math.round(n * 10) / 10), wide: S.map((k) => parseFloat(s['border' + k + 'Width'])), drawn: S.map((k) => s['border' + k + 'Color']), ink: s.color, opted: s.forcedColorAdjust, at: [b.left, b.top, b.right, b.bottom] }; })`;

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast draws Find's bar, switches and matches, the screenshots, and a head's icon buttons; without it nothing is drawn, and nothing moves`, { skip: !live && "CHROME is not set" }, async (t) => {
    const phone = v.view === "phone";
    const app = await openFollowup({ width: v.width, height: v.height, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const mine = followups(app), older = Object.fromEntries(Object.entries({ ...scenes(app.ids), ...places(app.ids) }).map(([k, f]) => [k, f(phone, v.finger)]));
      const was = {};
      /** Boxes of `sels` where they stand: the same with it as without. */
      const still_ = async (key, sels, forced) => {
        const now = await app.run(`${J(sels)}.map((s) => [...document.querySelectorAll(s)].filter((e) => e.getClientRects().length).map((e) => { const b = e.getBoundingClientRect(); return [b.left, b.top, b.width, b.height].map((n) => Math.round(n * 10) / 10); }))`);
        assert.ok(now.every((x) => x.length), `${key}: all drawn: ${J(now.map((x) => x.length))}`);
        if (!forced) was[key] = now;
        else assert.deepEqual(now, was[key], `${key}: nothing moves`);
      };
      for (const mode of MODES)
        for (const forced of [false, true]) {
          const tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}`;
          let sys;
          const to = async (scene, turned = {}) => {
            await atScene(app, { ...v, ...turned, mode, forced }, scene);
            await app.run(`(document.activeElement?.blur(), true)`);
            if (!v.finger) await away(app);
            await still(app);
            sys = await app.run(HC);
            await app.run(PROBE);
          };
          /** One line round `sel`, and nothing against it. `r`: its corners', or CAPSULE. */
          const framed = async (what, sel, r, open = []) => {
            const [line, clear] = [await sides(app, sel, 0.5, r, sys.CanvasText), await sides(app, sel, 1.5, r, sys.Canvas)];
            if (r === CAPSULE) {
              const round = await ends(app, sel, sys.CanvasText, sys.Canvas);
              Object.assign(line, round.line);
              Object.assign(clear, round.clear);
              console.log(`${tag}: ${what}'s ends: ${J(round.wide)} wide`);
            }
            console.log(`${tag}: ${what}: ${J({ line, clear })}`);
            for (const side of ["top", "end", "foot", "start"].filter((k) => !open.includes(k))) assert.ok(line[side] === 1 && clear[side] >= 0.95, `${tag}: ${what}'s ${side}: ${J({ line, clear })}`);
          };

          // Find in the thread: the bar, a switch on and one off, the match stepped onto and another.
          await to(mine.find());
          await still_(`find ${mode}`, [".tf-bar .tf-ic", ".tf-bar .tf-b", ".tf-opts > .tf-t", ".tf-bar"], forced);
          const [on, off] = [await read(app, '.tf-t[aria-pressed="true"]'), await read(app, '.tf-t[aria-pressed="false"]')];
          if (!forced) assert.deepEqual([on.shadow, off.shadow, off.bg, await app.run(`getComputedStyle(document.querySelector('.tf-bar')).borderTopWidth`)], ["none", "none", CLEAR, "0px"], `${tag}: flat`);
          else {
            const [cur, other] = [await lit(app, "pill-find-current"), await lit(app, "pill-find", undefined, "pill-find-current")];
            const say = { current: cur, other, read: [ratio(cur.ink, cur.fill), ratio(other.ink, other.fill)], apart: ratio(cur.fill, other.fill), page: [ratio(cur.fill, rgb(sys.Canvas)), ratio(other.fill, rgb(sys.Canvas))] };
            console.log(`matches, ${tag}: ${J(say)}`);
            assert.ok(near(other.fill, rgb(sys.Highlight, sys.Canvas)) && near(cur.fill, rgb(sys.Mark)), `${tag}: the system's selection, and its mark for the one stepped onto: ${J(say)}`);
            assert.ok((await app.run(CURRENT)).marked, `${tag}: the words it is in are marked`);
            assert.equal((await read(app, ".tf-ic")).ink, sys.CanvasText, `${tag}: the bar's glass`);
            assert.ok(say.read.every((n) => n >= 4.5) && say.page[1] >= 3, `${tag}: both read, and the others seen on the page: ${J(say)}`);
            assert.ok(cur.line >= 0.7 && other.line < 0.6, `${tag}: the one stepped onto alone has a line under it, but for its letters' tails: ${J(say)}`);
            await framed("Find's bar", ".tf-bar", 13);
            assert.deepEqual([paint(on), paint(off)], [{ bg: sys.Highlight, ink: sys.HighlightText, shadow: "none" }, { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }], `${tag}: a switch on, and off`);
            const dead = await app.run(`(() => { const b = document.querySelector('.tf-t[aria-pressed="false"]'), c = b.cloneNode(true); c.disabled = true; b.after(c); const r = __hc(c); c.remove(); return r; })()`);
            assert.deepEqual([dead.ink, dead.shadow, dead.opacity], [sys.GrayText, HAIR(sys.GrayText), "1"], `${tag}: one that cannot be pressed`);
            if (!v.finger)
              for (const [sel, bg, ink] of [['.tf-t[aria-pressed="true"]', sys.Highlight, sys.HighlightText], ['.tf-t[aria-pressed="false"]', sys.ButtonFace, sys.ButtonText]]) {
                await hover(app, sel);
                const e = await read(app, sel);
                assert.deepEqual([e.bg, e.ink], [bg, ink], `${tag}: ${sel} under a mouse`);
              }
            for (const [sel, colour, out] of [['.tf-t[aria-pressed="true"]', "HighlightText", -4], ['.tf-t[aria-pressed="false"]', "CanvasText", -2], [".tf-bar .tf-b:not(:disabled)", "CanvasText", -2]]) {
              await keyTo(app, sel);
              const r = await ring(app, sel), stop = await app.run(STOP);
              assert.deepEqual([r.on, r.style, r.width, r.colour, r.off, stop.fault], [true, "solid", 2, sys[colour], out, null], `${tag}: ${sel} focused: ${J(stop)}`);
            }
          }

          // Away from the live end: the way back; and Find in a task's own flow.
          await to(mine.jump());
          await still_(`jump ${mode}`, [".tf-jump-d", ".tf-jump-b", ".tf-jump"], forced);
          if (forced) {
            await framed("the way back", ".tf-jump", CAPSULE);
            // A day that makes it an odd number of pixels wide, and an even one: its line is as sharp.
            for (const odd of [true, false]) console.log(`${tag}: the way back, ${await day(app, odd)} wide`), await framed(`the way back, ${odd ? "odd" : "even"}`, ".tf-jump", CAPSULE);
            await keyTo(app, ".tf-jump-b");
            const r = await ring(app, ".tf-jump-b");
            assert.deepEqual([r.on, r.style, r.width, r.colour, r.off], [true, "solid", 2, sys.CanvasText, -2], `${tag}: the way back focused, clear of that line`);
          }

          // Small words, in a thread; then each kind of words in a doc, whose Find is painted by the same names.
          await to(mine.small());
          const small = await app.run(CURRENT);
          assert.ok(small.size <= 13 && small.marked, `${tag}: ${J(small)}`);
          if (forced) {
            const [cur, other] = [await lit(app, "pill-find-current"), await lit(app, "pill-find", undefined, "pill-find-current")];
            console.log(`a small match, ${tag}: ${J({ ...small, cur, other })}`);
            assert.ok(near(cur.fill, rgb(sys.Mark)) && ratio(cur.ink, cur.fill) >= 4.5 && near(other.fill, rgb(sys.Highlight, sys.Canvas)), `${tag}: in small words: ${J([cur, other])}`);
          }
          await to(mine.wiki());
          const stood = [];
          for (const words of ["harbor", "the harbor"]) {
            await wikiFind(app, words);
            const n = Number(await app.run(`document.querySelector('.wk .wk-find-n').textContent.split('/')[1]`));
            for (let i = 0; i < n; i++, await wikiStep(app)) {
              const at = await app.run(CURRENT);
              assert.ok(at?.marked, `${tag}: ${words}, ${i + 1} of ${n}: marked where it is, and only there: ${J(at)}`);
              stood.push(at.in.join("+"));
              if (!forced) {
                // Marked or not, drawn the same.
                const same = await app.run(`(() => { const say = (e) => { const s = getComputedStyle(e); return [s.color, s.background, s.border, s.boxShadow, s.forcedColorAdjust].join(); }; return [...document.querySelectorAll('[data-tf-current]')].every((e) => { const a = say(e); e.removeAttribute('data-tf-current'); const b = say(e); e.setAttribute('data-tf-current', ''); return a === b; }); })()`);
                assert.ok(same, `${tag}: ${words}, ${i + 1}: the mark draws nothing`);
                continue;
              }
              for (const box of at.boxes) {
                const t = await tones(app, box);
                assert.ok(near(t.fill, rgb(sys.Mark)) && ratio(t.ink, t.fill) >= 4.5, `${tag}: ${words}, in ${at.in}, ${at.size}px: ${J({ at, t })}`);
              }
              console.log(`a doc's match, ${tag}: ${J([words, at.in, at.size, at.boxes.length])}`);
              const left = await app.run(`[...document.querySelectorAll('[data-tf-current]')].map((e) => { const s = getComputedStyle(e); return [e.matches('a'), s.color, s.borderBottomWidth === '0px' ? null : s.borderBottomColor]; })`);
              for (const [link, ink, line] of left) assert.ok(ink === (link ? await app.run(`(() => { const i = document.createElement('i'); i.style.cssText = 'forced-color-adjust:none;color:LinkText'; document.body.append(i); const c = getComputedStyle(i).color; i.remove(); return c; })()`) : sys.CanvasText) && (line === null || line === sys.CanvasText), `${tag}: its other words, and a line under them: ${J(left)}`);
            }
          }
          for (const k of [/^a$/, /^code$/, /^th$/, /^td$/, /\+/]) assert.ok(stood.some((x) => k.test(x)), `${tag}: a match ${k}: ${J(stood)}`);
          await app.run(`(document.querySelector('.wk .wk-find-in').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
          await wait(400);
          assert.equal(await app.run(`document.querySelectorAll('[data-tf-current]').length`), 0, `${tag}: Find closed, nothing is left marked`);
          await to(mine.taskFind());
          await still_(`task find ${mode}`, [".tf-inline .tf-ic", ".tf-inline .tf-b", ".tf-inline .tf-bar"], forced);
          if (forced) await framed("Find in a task", ".tf-inline .tf-bar", 13);

          // The screenshots: the frame shown, a phone's sheet and its scroll bar's room, the enlarged one.
          await to(mine.screenshots());
          const film = await app.run(`(() => { const p = document.querySelector('.th > .ssp'), f = p.querySelector('.ssp-film'), a = p.getBoundingClientRect(), b = f.getBoundingClientRect(), g = getComputedStyle(p); return { mode: p.dataset.mode, line: ['Top', 'Right', 'Bottom', 'Left'].map((k) => parseFloat(g['border' + k + 'Width'])), clear: a.right - parseFloat(g.borderRightWidth) - b.right, gutter: f.offsetWidth - f.clientWidth, past: b.right - f.querySelector('.ssp-f').getBoundingClientRect().right, row: f.querySelector('.ssp-f').getBoundingClientRect().width, scrolls: f.scrollHeight > f.clientHeight }; })()`);
          assert.equal(film.mode, phone ? "sheet" : v.view === "tablet" ? "over" : "beside", tag);
          assert.ok(film.scrolls && film.clear >= 2, `${tag}: the frames' scroll bar is clear of the panel's edge: ${J(film)}`);
          if (forced && phone) assert.ok(film.gutter === 8 && film.past >= 8, `${tag}: and clear of the rows: ${J(film)}`);
          if (!forced) was[`row ${mode}`] = film.row;
          else assert.equal(film.row, was[`row ${mode}`] - (phone ? 2 : 0), `${tag}: the rows as wide, less a sheet's two lines`);
          if (phone) assert.deepEqual(film.line, forced ? [1, 1, 0, 1] : [0, 0, 0, 0], `${tag}: the sheet's line`);
          const [shown, not] = [await read(app, '.ssp-f[aria-selected="true"]'), await read(app, '.ssp-f[aria-selected="false"]')];
          if (forced) {
            if (phone) await framed("the screenshots' sheet", ".th > .ssp", 21, ["foot"]);
            assert.deepEqual([shown.bg, shown.ink, not.bg], [sys.Highlight, sys.HighlightText, CLEAR], `${tag}: the frame shown, and another`);
            assert.deepEqual(await app.run(`[...new Set([...document.querySelectorAll('.ssp-f[aria-selected="true"] :is(.ssp-fn, .ssp-fl, .ssp-fa)')].map((e) => getComputedStyle(e).color))]`), [sys.HighlightText], `${tag}: all its row says`);
            await keyTo(app, '.ssp-f[aria-selected="true"]');
            const r = await ring(app, '.ssp-f[aria-selected="true"]');
            assert.deepEqual([r.on, r.width, r.colour, r.off], [true, 2, sys.HighlightText, -4], `${tag}: the frame shown, focused`);
            // A newer frame comes: it is the one shown, and the focus stays on the row it was on.
            await app.run(`(() => { const e = document.activeElement, next = e.previousElementSibling; e.setAttribute('aria-selected', 'false'); next.setAttribute('aria-selected', 'true'); next.scrollIntoView({ block: 'nearest' }); return true; })()`);
            await wait(300);
            const HELD = '.ssp-f:focus', held = await ring(app, HELD), [mine_, theirs] = [await read(app, HELD), await read(app, '.ssp-f[aria-selected="true"]')];
            assert.deepEqual([held.on, held.width, held.colour, held.off, mine_.bg, theirs.bg], [true, 2, sys.CanvasText, -2, CLEAR, sys.Highlight], `${tag}: the row the keyboard was on, no longer shown`);
            const q = (row, part) => `document.querySelector(${J(`${row} ${part}`)})`;
            const said = (await pixels(app, { words: Object.fromEntries([".ssp-fn", ".ssp-fl", ".ssp-fa"].flatMap((p) => [[`held ${p}`, q(HELD, p)], [`shown ${p}`, q('.ssp-f[aria-selected="true"]', p)]])) })).words;
            console.log(`a newer frame, ${tag}: ${J(said)}`);
            for (const [k, w] of Object.entries(said)) assert.ok(near(w.on, /^held/.test(k) ? rgb(sys.Canvas) : rgb(sys.Highlight, sys.Canvas)) && ratio(w.ink, w.on) >= 4.5, `${tag}: ${k} is read: ${J(w)}`);
          }
          await mine.screenshots().done(app);
          await to(mine.enlarged());
          await still_(`enlarged ${mode}`, [".ssp-big-hd", ".ssp-big-x", ".ssp-big-pic", ".ssp-big"], forced);
          if (forced) await framed("the enlarged frame", ".th > .ssp-big", 13);
          await mine.enlarged().done(app);

          // An outcome's and a task's heads: each button as large, its clear edge still clear on the screen. A tablet on its
          // side too, the sidebar folded: there a task beside its list has its Close.
          const kinds = new Set();
          for (const turned of v.view === "tablet" ? [null, { width: 1194, height: 834 }] : [null]) {
            if (turned) await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "1"), true)`);
            for (const [scene, sel] of [[mine.outcome(), ".s10e :is(.mh.omh, .pgh) > .ib"], [mine.task(), ".s10e :is(.mh.omh, .pgh, .tkbar, .tkd > .ih) > :is(.ib, .u-ib)"]]) {
              await to(scene, turned ?? {});
              const name = `${scene.name}${turned ? ", on its side" : ""}`, key = `${name} ${mode}`, now = await app.run(HEAD(sel));
              assert.ok(now.length, `${tag}: ${name}: its buttons`);
              if (!forced) {
                was[key] = now.map((b) => [b.is, b.box, b.wide]);
                continue;
              }
              assert.deepEqual(now.map((b) => [b.is, b.box, b.wide]), was[key], `${tag}: ${name}: nothing moves`);
              const clear = now.filter((b) => b.wide[0] > 1.5);
              console.log(`${tag}: ${name}: ${J(clear.map((b) => [b.is, b.box, b.drawn, b.opted]))}`);
              for (const b of clear) {
                for (const k of ["omc", "cpi", "tf-open", "xb"]) if (b.is.split(" ").includes(k)) kinds.add(k);
                assert.deepEqual([b.box[0], b.box[1], b.ink], [44, 44, sys.ButtonText], `${tag}: ${b.is}`);
                assert.deepEqual(b.drawn, Array(4).fill(CLEAR), `${tag}: ${b.is}: its clear edge is drawn`);
                // By the screen: nothing of the ring there was, 3px in on the circle the border ran.
                const [l, top, r, foot] = b.at, [x, y] = [(l + r) / 2, (top + foot) / 2];
                const round = Array.from({ length: 48 }, (_, i) => [x + 19 * Math.cos((i * Math.PI) / 24), y + 19 * Math.sin((i * Math.PI) / 24)]);
                const got = Object.values((await pixels(app, { at: Object.fromEntries(round.map((p, i) => [`p${i}`, J(p)])) })).at);
                assert.ok(got.filter((c) => near(c, rgb(sys.Canvas))).length >= 44, `${tag}: ${b.is}: a ring round it: ${J([...new Set(got.map(String))])}`);
              }
            }
            if (turned) await app.run(`(localStorage.removeItem("pill.sidebar.collapsed.v1"), true)`);
          }
          if (forced && v.view === "tablet") assert.deepEqual(["omc", "cpi", "tf-open", "xb"].filter((k) => !kinds.has(k)), [], `${tag}: every one of them was read`);

          // The Assistant's bar: the keyboard's ring whole round each of its icon buttons, on every page of it.
          if (forced)
            for (const scene of [older.tabs, older.access, older.senders, older.channel, older.assistant].filter(Boolean)) {
              await to(scene);
              const n = await app.run(`[...document.querySelectorAll('.asx .amh > .ib')].filter((e) => e.getClientRects().length).map((e, i) => (e.dataset.hcI = i))`);
              if (v.finger) assert.ok(n.length, `${tag}: ${scene.name}: its bar has an icon button`);
              for (const i of n) {
                const sel = `.asx .amh > .ib[data-hc-i="${i}"]`;
                await keyTo(app, sel);
                const r = await ring(app, sel), stop = await app.run(STOP), line = await sides(app, sel, 1, 21, sys.CanvasText);
                assert.deepEqual([r.on, r.width, r.colour, r.off, stop.fault, stop.cut], [true, 2, sys.CanvasText, -2, null, []], `${tag}: ${scene.name}: ${J([stop, r])}`);
                assert.ok(Object.values(line).every((x) => x === 1), `${tag}: ${scene.name}: its ring on the screen: ${J(line)}`);
              }
            }
        }
    } finally {
      await app.close();
    }
  });

// ------------------------------------------------------------ a finger's clear borders, and Find inside a file

/** Every `sel` in sight: its box, its clear edges as wide as they are and as they are drawn, and its fill, ink and line. */
const EDGED = (sel) => `[...document.querySelectorAll(${J(sel)})].filter((e) => { const b = e.getBoundingClientRect(); return e.getClientRects().length && b.width > 1 && b.bottom > 0 && b.top < innerHeight && getComputedStyle(e).opacity !== '0'; }).map((e) => { const s = getComputedStyle(e), b = e.getBoundingClientRect(), S = ['Top', 'Right', 'Bottom', 'Left']; return { is: e.className, box: [b.width, b.height].map((n) => Math.round(n * 10) / 10), wide: S.map((k) => parseFloat(s['border' + k + 'Width'])), drawn: S.map((k) => s['border' + k + 'Color']), opted: s.forcedColorAdjust, at: [b.left, b.top, b.right, b.bottom], seen: e.contains(document.elementFromPoint((b.left + b.right) / 2, (b.top + b.bottom) / 2)), ...__hc(e) }; })`;
/** Points along a capsule's outline, `d` in from its edge; its top and foot alone where only those have a clear border. */
function outline({ at: [l, t, r, b], wide }, d) {
  const out = [], h = (b - t) / 2, y = (t + b) / 2;
  for (let i = 0; i <= 20; i++) for (const yy of [t + d, b - d]) out.push([l + h + ((r - l - 2 * h) * i) / 20, yy]);
  if (wide[1] > 1.5 && wide[3] > 1.5) for (let i = 1; i < 16; i++) for (const [x, way] of [[r - h, 1], [l + h, -1]]) { const a = -Math.PI / 2 + (Math.PI * i) / 16; out.push([x + way * (h - d) * Math.cos(a), y + (h - d) * Math.sin(a)]); }
  return out;
}
/** How much of that outline the screen has in `colour`, on `ground` where the system's lets some through. */
async function share(app, e, d, colour, ground) {
  const got = Object.values((await pixels(app, { at: Object.fromEntries(outline(e, d).map((p, i) => [`p${i}`, J(p)])) })).at);
  return got.filter((c) => near(c, rgb(colour, ground))).length / got.length;
}
/** `sel` drawn as it stays: whatever moves on it (an edge that fades in or out) has ended. */
const settled = (app, sel) => app.until(`document.querySelector(${J(sel)}).getAnimations().every((a) => a.playState !== 'running')`, 5_000);
/** `sel` held in `states` as the inspector holds it (`hover` with no pointer moved, `active` with nothing pressed) while `read` runs. */
async function held(app, sel, states, read) {
  await app.send("DOM.enable");
  await app.send("CSS.enable");
  const { root } = await app.send("DOM.getDocument", { depth: 0 });
  const { nodeId } = await app.send("DOM.querySelector", { nodeId: root.nodeId, selector: sel });
  assert.ok(nodeId, `${sel} is there`);
  await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: states });
  await wait(300);
  await settled(app, sel);
  try {
    return await read();
  } finally {
    await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: [] });
    await wait(200);
    await settled(app, sel);
  }
}
/** The first `sel` marked, so the inspector and the page mean the same one. */
const pin = async (app, sel, name) => (await app.run(`(() => { document.querySelector('[data-hc-pin=${name}]')?.removeAttribute('data-hc-pin'); [...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length).setAttribute('data-hc-pin', '${name}'); return true; })()`), `[data-hc-pin="${name}"]`);

/** A recording's Done with the keyboard on it: 2px of the selection's own ink inside its fill, whole, and 2px of the fill round that. */
async function inlaid(app, sel, sys, said) {
  const r = await ring(app, sel);
  assert.deepEqual([r.on, r.style, r.width, r.colour, r.off], [true, "solid", 2, sys.HighlightText, -4], `${said}: ${J(r)}`);
  const [t, right, b, l] = r.at, box = { at: [l, t, right, b], wide: [4, 4, 4, 4] };
  const [line, fill] = [await share(app, box, 1, sys.HighlightText), await share(app, box, -1, sys.Highlight, sys.Canvas)];
  assert.ok(line >= 0.95 && fill >= 0.95, `${said}: its ring on the screen: ${J({ line, fill, at: r.at })}`);
}

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast leaves a finger's clear borders clear, on code, the composer and a task's Holder, and tells each state; nothing moves`, { skip: !live && "CHROME is not set" }, async (t) => {
    const phone = v.view === "phone";
    const app = await openFollowup({ width: v.width, height: v.height, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const mine = followups(app), was = {};
      for (const mode of MODES)
        for (const forced of [false, true]) {
          const tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}`;
          let sys;
          const to = async (scene, turned = {}) => {
            await atScene(app, { ...v, ...turned, mode, forced }, scene);
            await app.run(`(document.activeElement?.blur(), true)`);
            if (!v.finger) await away(app);
            await still(app);
            sys = await app.run(HC);
            Object.assign(sys, await app.run(PROBE));
          };
          /** Each of `want` (a selector and how it is painted there): as large as with no forced colors, its clear edge clear by the styles and on the screen. */
          const clear = async (what, want) => {
            for (const [sel, how] of Object.entries(want)) {
              const now = await app.run(EDGED(sel)), key = `${what} ${sel} ${mode}`;
              assert.ok(now.some((e) => e.seen), `${tag}: ${what}: ${sel} is drawn, and nothing over it: ${J(now.map((e) => e.at))}`);
              if (!forced) {
                was[key] = now.map((e) => [e.box, e.wide]);
                assert.ok(now.every((e) => e.opted === "auto"), `${tag}: ${what}: ${sel} is left alone`);
                continue;
              }
              assert.deepEqual(now.map((e) => [e.box, e.wide]), was[key], `${tag}: ${what}: ${sel}: nothing moves`);
              for (const e of now.filter((e) => e.seen)) {
                const on = await Promise.resolve(e.wide[0] > 1.5 ? share(app, e, e.wide[0] / 2, sys.Canvas) : 1);
                console.log(`${tag}: ${what}: ${sel}: ${J({ box: e.box, wide: e.wide, ...paint(e), clear: on })}`);
                assert.equal(e.opted, "none", `${tag}: ${what}: ${sel}`);
                e.wide.forEach((w, i) => w > 1.5 && assert.equal(e.drawn[i], CLEAR, `${tag}: ${what}: ${sel}: its clear edge is drawn`));
                assert.ok(on >= 0.95, `${tag}: ${what}: ${sel}: a ring round it: ${on}`);
                assert.deepEqual({ ...paint(e), opacity: e.opacity }, { ...how, opacity: "1" }, `${tag}: ${what}: ${sel}`);
              }
              if (v.finger && !/btn\.snd-w|Holder/.test(sel)) assert.ok(now.every((e) => e.wide[0] > 1.5), `${tag}: ${what}: ${sel} has a clear edge under a finger`);
            }
          };
          const BARE = () => ({ bg: CLEAR, ink: sys.ButtonText, shadow: "none" }), CHOSEN = () => ({ bg: sys.Highlight, ink: sys.HighlightText, shadow: "none" });
          const TONAL = () => ({ bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }), DEAD = () => ({ bg: sys.ButtonFace, ink: sys.GrayText, shadow: HAIR(sys.GrayText) });
          /** A recording's Done, ready: chosen, the hairline it has when it waits or is armed clear. */
          const SPOKEN = () => ({ ...CHOSEN(), shadow: HAIR(CLEAR) });

          /** Each of `want` with the keyboard on it: its ring whole, 2px clear of the fill on every side, nothing between them; with no forced colors, none. */
          const rung = async (what, want) => {
            for (const sel of want) {
              const { on } = await focused(app, sel);
              await wait(250);
              const r = await ring(app, sel), said = `${tag}: ${what}: ${sel} focused`;
              assert.ok(on && r.on, said);
              if (!forced) {
                assert.equal(r.width, 0, said);
                continue;
              }
              assert.deepEqual([r.style, r.width, r.colour, r.off], ["solid", 2, sys.CanvasText, 2], `${said}: ${J(r)}`);
              const [t, right, b, l] = r.at, box = { at: [l, t, right, b], wide: [4, 4, 4, 4] };
              const [line, clear] = [await share(app, box, 1, sys.CanvasText), await share(app, box, 3, sys.Canvas)];
              assert.ok(line >= 0.95 && clear >= 0.95, `${said}: its ring on the screen: ${J({ line, clear, at: r.at })}`);
            }
            await app.run(`(document.activeElement?.blur(), true)`);
          };

          // A code block in a reply and in a doc (on the page, and in a callout), and a command to run: Wrap off and on, and Copy.
          for (const [what, scene, head] of [["a reply's code", mine.code, BLOCK.code], ["a doc's code", mine.codeDoc, BLOCK.doc], ["a command", mine.shell, BLOCK.shell]]) {
            const [WRAP, COPY] = ["wrap", "copy"].map((k) => `${head} button.u-${k}`);
            await to(scene(false));
            await clear(what, { [WRAP]: BARE(), [COPY]: BARE() });
            if (forced) {
              const one = await pin(app, WRAP, "wrap");
              assert.equal((await held(app, one, ["active"], () => read(app, one))).shadow, HAIR(sys.ButtonBorder), `${tag}: ${what}: pressed`);
              assert.equal((await held(app, one, ["hover"], () => read(app, one))).shadow, v.finger ? "none" : HAIR(sys.ButtonBorder), `${tag}: ${what}: under a pointer`);
            }
            // Every block of the doc: a callout's fills its own by more weight.
            await to(scene(true));
            await app.run(`([...document.querySelectorAll(${J(`${head} button.u-wrap[aria-pressed="false"]`)})].forEach((b) => b.click()), document.activeElement?.blur(), true)`);
            await wait(400);
            await clear(`${what}, wrapped`, { [`${WRAP}[aria-pressed="true"]`]: CHOSEN(), [COPY]: BARE() });
            if (forced) {
              for (const sel of [`${WRAP}[aria-pressed="true"]`, COPY]) {
                const one = await pin(app, sel, "focus");
                await app.run(`(() => { const e = document.querySelector('${one}'); e.focus({ focusVisible: true }); e.scrollIntoView({ block: 'center' }); return true; })()`);
                await wait(400);
                const [e] = await app.run(EDGED(one)), r = await ring(app, one);
                assert.ok(e?.seen, `${tag}: ${what}: ${sel} focused is in sight`);
                assert.deepEqual([r.on, r.style, r.width, r.colour], [true, "solid", 2, sys.CanvasText], `${tag}: ${what}: ${sel} focused`);
                // Along the middle of the 2px line, wherever it runs: in the clear edge under a finger, just outside the disc under a mouse.
                const whole = await share(app, e, r.at[0] - e.at[1] + 1, sys.CanvasText);
                assert.ok(whole >= 0.95, `${tag}: ${what}: ${sel}: its ring is whole: ${J({ whole, ring: r.at, at: e.at })}`);
              }
            }
            await app.run(`([...document.querySelectorAll(${J(`${head} button.u-wrap[aria-pressed="true"]`)})].forEach((b) => b.click()), true)`);
          }

          // The composer: Send at rest and with words; Stop alone, then beside Queue and Steer; on the narrowest phone too.
          const [SEND, STOP_, QUEUE, STEER] = [".sendc > .ib.tn.snd:not(.snd-st)", ".sendc > .ib.tn.stp", ".sendc > .btn.snd-w", ".sendc > .ib.tn.snd-st"];
          /** A recording's Done, focused: the row of the message box shown its recorder alone, as Composer and VoiceComposerBar write it. */
          const MADE_DONE = ".comp-rec > .comp-t > .vcb > .vcb-done", MADE = '<div class="vcb" tabindex="-1" data-voice-phase="recording"><button type="button" class="ib vcb-cancel"><svg class="ic s" viewBox="0 0 24 24"><use href="#i-x"></use></svg></button><span class="vcb-mid"><canvas class="vcb-wave"></canvas><span class="vcb-st"></span></span><span class="vcb-time num">0:04</span><button type="button" class="ib tn vcb-done vcb-swipe"><svg class="ic" viewBox="0 0 24 24"><use href="#i-check"></use></svg></button></div>';
          const recording = async (what) => {
            await app.run(`(() => { const row = [...document.querySelectorAll(${J(SEND)})].find((e) => e.getClientRects().length).closest('.comp-t'), w = document.createElement('div'); w.innerHTML = ${J(MADE)}; row.parentElement.classList.add('comp-rec'); row.append(w.firstChild); return true; })()`);
            await wait(400);
            await clear(`${what}, recording`, { [MADE_DONE]: SPOKEN() });
            await focused(app, MADE_DONE);
            await wait(250);
            if (forced) await inlaid(app, MADE_DONE, sys, `${tag}: ${what}, recording`);
            else assert.equal((await ring(app, MADE_DONE)).width, 0, `${tag}: ${what}, recording`);
            await app.run(`(document.activeElement?.blur(), true)`);
            assert.deepEqual(await app.run(`[...document.querySelectorAll('.comp-rec > .comp-t > *')].filter((e) => e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden').map((e) => e.className)`), ["vcb"], `${tag}: ${what}: the recorder has the row to itself`);
            await app.run(`(document.querySelector('.comp-rec > .comp-t > .vcb').remove(), document.querySelector('.comp-rec').classList.remove('comp-rec'), true)`);
          };
          await to(mine.composer(false, false));
          await clear("the composer, empty", { [SEND]: TONAL() });
          if (forced) {
            // One that cannot be pressed, a recording's Done, a comment and an edited message's Cancel, as the app writes them.
            await app.run(`(() => { const s = [...document.querySelectorAll(${J(SEND)})].find((e) => e.getClientRects().length), c = s.cloneNode(true), form = s.closest('form'); c.disabled = true; c.classList.add('hc-dead'); s.after(c); const add = (to, how, html) => { const w = document.createElement('div'); w.innerHTML = html; w.firstChild.classList.add('hc-made'); to[how](w.firstChild); }; add(form.querySelector('.comp-t'), 'append', '<div class="vcb"><button type="button" class="ib tn vcb-done"><svg class="ic" viewBox="0 0 24 24"><use href="#i-check"></use></svg></button><button type="button" class="ib tn vcb-done vcb-send" disabled><svg class="ic" viewBox="0 0 24 24"><use href="#i-check"></use></svg></button><button type="button" class="ib tn vcb-done" data-swipe="armed"><svg class="ic" viewBox="0 0 24 24"><use href="#i-check"></use></svg></button></div>'); add(form, 'before', '<ul class="acs"><li class="ach"><span class="acb"><span class="acw">Notes.md</span><span class="acm">Tighten this</span></span></li></ul>'); add(form, 'before', '<div class="cmp-ed"><span class="cmp-edt">Editing queued message</span><button type="button" class="btn cmp-edx">Cancel</button></div>'); return true; })()`);
            await wait(400);
            for (const [sel, how] of [[".hc-dead", DEAD()], [".hc-made > .vcb-done:not(.vcb-send, [data-swipe])", SPOKEN()], [".hc-made > .vcb-done:disabled", DEAD()], [".hc-made > .vcb-done[data-swipe]", TONAL()], [".hc-made > .ach", TONAL()], [".hc-made > .cmp-edx", TONAL()]]) {
              const [e] = await app.run(EDGED(sel));
              console.log(`${tag}: ${sel}: ${J(e)}`);
              assert.deepEqual({ ...paint(e), opacity: e.opacity }, { ...how, opacity: "1" }, `${tag}: ${sel}`);
              if (e.wide[0] > 1.5) assert.ok((await share(app, e, e.wide[0] / 2, sys.Canvas)) >= 0.95 && e.drawn[0] === CLEAR, `${tag}: ${sel}: a ring round it`);
              else assert.ok(!v.finger, `${tag}: ${sel} has a clear edge under a finger`);
            }
          }
          await to(mine.composer(false, true));
          await clear("the composer, typed", { [SEND]: CHOSEN() });
          await rung("the composer, typed", [SEND]);
          await recording("the composer, typed");
          await draft(app, "");
          for (const width of phone ? [390, 360] : [v.width]) {
            await to(mine.composer(true, false), { width });
            await clear(`a running turn, ${width}`, { [STOP_]: CHOSEN() });
            await rung(`a running turn, ${width}`, [STOP_]);
            if (forced) {
              // Stopping, with nothing typed: no more the selection, its edge in grey.
              await app.run(`(() => { const s = [...document.querySelectorAll(${J(STOP_)})].find((e) => e.getClientRects().length), c = s.cloneNode(true); c.disabled = true; c.classList.add('hc-dead'); s.after(c); return true; })()`);
              await wait(300);
              const [e] = await app.run(EDGED(".hc-dead"));
              assert.deepEqual({ ...paint(e), opacity: e.opacity }, { ...DEAD(), opacity: "1" }, `${tag}: Stop, stopping, ${width}`);
              await app.run(`(document.querySelector('.hc-dead').remove(), true)`);
            }
            await to(mine.composer(true, true), { width });
            await clear(`a running turn, typed, ${width}`, { [STOP_]: TONAL(), [QUEUE]: TONAL(), [STEER]: CHOSEN() });
            await rung(`a running turn, typed, ${width}`, [STOP_, QUEUE, STEER]);
            await draft(app, "");
          }
          if (phone) {
            await to(mine.composer(false, true), { width: 360 });
            await recording("the composer, typed, 360");
            await draft(app, "");
          }
          if (!v.finger) {
            // A narrow window under a mouse has a phone's composer, its clear borders with it.
            const width = 500;
            await to(mine.composer(true, true), { width, height: 844 });
            assert.equal(await app.run(`!!document.querySelector('.app.phn') && matchMedia('(pointer: fine)').matches`), true, `${tag}: a phone's composer under a mouse`);
            await rung(`a running turn, typed, ${width} under a mouse`, [STOP_, QUEUE, STEER]);
            await draft(app, "");
            await to(mine.composer(false, true), { width, height: 844 });
            await rung(`the composer, typed, ${width} under a mouse`, [SEND]);
            await recording(`the composer, typed, ${width} under a mouse`);
            await draft(app, "");
          }

          // A task's Holder: its clear border is there under a mouse too.
          await to(mine.task());
          const HOLDER = '.s10e .tkfd .cr > .chip[aria-label^="Holder"]';
          await clear("a task", { [HOLDER]: TONAL() });
          if (forced) {
            assert.ok((await app.run(EDGED(HOLDER)))[0].wide[0] >= 4, `${tag}: Holder's clear border`);
            assert.deepEqual(await app.run(`[...document.querySelectorAll(${J(`${HOLDER} > .ic`)})].map((e) => getComputedStyle(e).color)`), [sys.ButtonText], `${tag}: Holder's arrow`);
          }
        }
    } finally {
      await app.close();
    }
  });

for (const v of VIEWS)
  test(`in the app, ${v.view}: High Contrast tells the match Find stands on inside a file, a diff and a Word document; without it the mark draws nothing`, { skip: !live && "CHROME is not set" }, async (t) => {
    const app = await openFollowup({ width: v.width, height: v.height, hover: !v.finger, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const mine = followups(app);
      for (const mode of MODES)
        for (const forced of [false, true]) {
          const tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}`;
          for (const [which, all, on, attr, least] of [["notes", "dlv-find", "dlv-find-current", "data-dlv-find-current", 6], ["diff", "dlv-find", "dlv-find-current", "data-dlv-find-current", 3], ["office", "dlv-docfind", "dlv-docfind-on", "data-dlv-docfind-current", 4]]) {
            await atScene(app, { ...v, mode, forced }, mine.inFile(which));
            const sys = await app.run(HC), [field, count] = FILE_FIND[which === "office" ? "office" : "surface"];
            await app.run(PROBE);
            await fileFind(app, field, count, "levant");
            const n = Number(await app.run(`([...document.querySelectorAll(${J(count)})].find((e) => e.getClientRects().length).textContent.match(/\\d+/g).at(-1))`));
            assert.ok(n >= least, `${tag}: ${which}: ${n} matches`);
            const stood = [];
            for (let i = 0; i < n; i++, await fileStep(app, field)) {
              const at = await app.run(FILE_CURRENT(on, attr));
              assert.ok(at?.marked && /^levant$/i.test(at.words), `${tag}: ${which}, ${i + 1} of ${n}: marked where it is, and only there: ${J(at)}`);
              assert.equal(at.shadow, which === "diff", `${tag}: ${which}`);
              stood.push(...at.in);
              if (!forced) {
                const same = await app.run(`(() => { const deep = (r) => [...r.querySelectorAll('[${attr}]'), ...[...r.querySelectorAll('*')].filter((e) => e.shadowRoot).flatMap((e) => deep(e.shadowRoot))]; const say = (e) => { const s = getComputedStyle(e); return [s.color, s.background, s.border, s.boxShadow, s.textDecoration, s.forcedColorAdjust].join(); }; return deep(document).every((e) => { const a = say(e); e.removeAttribute('${attr}'); const b = say(e); e.setAttribute('${attr}', ''); return a === b; }); })()`);
                assert.ok(same, `${tag}: ${which}, ${i + 1}: the mark draws nothing`);
                continue;
              }
              for (const box of at.boxes.filter((b) => b[1] > 0 && b[3] < v.height)) {
                const seen = await tones(app, box);
                assert.ok(near(seen.fill, rgb(sys.Mark)) && ratio(seen.ink, seen.fill) >= 4.5 && seen.line >= 0.7, `${tag}: ${which}, in ${at.in}: ${J({ at, seen })}`);
              }
            }
            if (which === "notes") for (const k of ["a", "code", "td"]) assert.ok(stood.includes(k), `${tag}: a match in ${k}: ${J(stood)}`);
            if (forced) {
              const other = await lit(app, all, ".dlv", on);
              assert.ok(near(other.fill, rgb(sys.Highlight, sys.Canvas)) && ratio(other.ink, other.fill) >= 4.5 && other.line < 0.6, `${tag}: ${which}: another match: ${J(other)}`);
              // The Find it is typed in: its field and its buttons, no clear edge of theirs drawn.
              const bar = await app.run(EDGED(".dlv-find-well, .dlv-find-row .dlv-find-input, :is(.dlv-find, .dlv-docfind) :is(.dlv-tool, .dlv-btn), .dlv-docfind:not(.dlv-mfind) .dlv-input"));
              assert.ok(bar.length >= 3, `${tag}: ${which}: its Find`);
              for (const e of bar) {
                e.wide.forEach((w, i) => w > 1.5 && assert.equal(e.drawn[i], CLEAR, `${tag}: ${which}: ${e.is}: its clear edge is drawn`));
                if (e.wide[0] > 1.5) assert.ok((await share(app, e, e.wide[0] / 2, sys.Canvas)) >= 0.95, `${tag}: ${which}: ${e.is}: a ring round it`);
              }
              // A field says it is typed in as every field does; a ring is whole, inside its own button, so the bar cuts none.
              const own = await app.run(PROBE), said = `${tag}: ${which}`;
              const each = (sel) => app.run(`(() => { document.querySelectorAll('[data-hc-nth]').forEach((e) => e.removeAttribute('data-hc-nth')); return [...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length && !e.disabled).map((e, i) => (e.setAttribute('data-hc-nth', i), e.getAttribute('aria-label') ?? e.textContent.trim())); })()`);
              const fields = await each(":is(.dlv-find, .dlv-docfind) .dlv-input");
              assert.ok(fields.length >= 1, `${said}: its fields`);
              for (const [i, name] of fields.entries()) {
                const sel = `[data-hc-nth="${i}"]`, face = `:is(.dlv-find-well, .dlv-mfind-field):has(> ${sel}), .dlv-input${sel}:not(:is(.dlv-find-well, .dlv-mfind-field) > *)`;
                assert.ok((await focused(app, sel)).on, `${said}: ${name} focused`);
                await wait(300);
                const [e] = await app.run(EDGED(face));
                assert.equal(e.shadow, LINE(own.Highlight), `${said}: ${name}, typed in`);
                const line = await share(app, e, e.wide[0] + 1, own.Highlight, own.Canvas);
                assert.ok(line >= 0.95, `${said}: ${name}, typed in, on the screen: ${line}`);
                await app.run(`(document.activeElement.blur(), true)`);
                await wait(300);
                assert.equal((await read(app, face)).shadow, HAIR(own.ButtonBorder), `${said}: ${name}, left`);
              }
              const buttons = await each(":is(.dlv-find, .dlv-docfind) .is-icon:not([aria-pressed=true]), .dlv-mfind-foot .dlv-btn");
              assert.ok(buttons.length >= (which === "office" && v.view === "phone" ? 6 : 3), `${said}: its buttons: ${J(buttons)}`);
              for (const [i, name] of buttons.entries()) {
                const sel = `[data-hc-nth="${i}"]`;
                assert.ok((await focused(app, sel)).on, `${said}: ${name} focused`);
                await wait(300);
                // An icon's with a clear edge is 2px in from its box, as every ring beside it; with none (a mouse's, a tablet's row under the bar), and a phone's Replace at the foot, on its edge.
                const r = await ring(app, sel), [e] = await app.run(EDGED(sel)), [l, t, right, b] = e.at, deep = e.wide[0] > 1.5 && /is-icon/.test(e.is) ? 2 : 0;
                assert.deepEqual([r.style, r.width, r.colour], ["solid", 2, own.CanvasText], `${said}: ${name}`);
                assert.ok([t + deep, right - deep, b - deep, l + deep].every((x, k) => Math.abs(x - r.at[k]) < 0.6), `${said}: ${name}'s ring is ${deep}px inside its box: ${J({ ring: r.at, box: [t, right, b, l] })}`);
                const line = await share(app, e, deep + 1, own.CanvasText);
                assert.ok(line >= 0.95, `${said}: ${name}'s ring is whole: ${line}`);
              }
              if (which === "notes") {
                // A link in a PDF's see-through words is given no ink; one in a page's own words is.
                const inks = await app.run(`(() => { const w = document.createElement('div'); w.className = 'dlv'; w.innerHTML = '<div class="dla-pdf-page"><a href="#" data-dlv-find-current style="forced-color-adjust:none;color:transparent">a</a></div><a href="#" data-dlv-find-current style="color:transparent">a</a>'; document.querySelector('.bd .app').append(w); const got = [...w.querySelectorAll('a')].map((e) => getComputedStyle(e).color); w.remove(); return got; })()`);
                assert.equal(inks[0], CLEAR, `${said}: a PDF's link`);
                assert.notEqual(inks[1], CLEAR, `${said}: a page's link`);
              }
            }
            // Find put away, nothing is left marked.
            await app.run(`([...document.querySelectorAll(${J(field)})].find((e) => e.getClientRects().length).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
            await wait(400);
            assert.equal(await app.run(`(() => { const deep = (r) => r.querySelectorAll('[${attr}]').length + [...r.querySelectorAll('*')].filter((e) => e.shadowRoot).reduce((n, e) => n + deep(e.shadowRoot), 0); return deep(document); })()`), 0, `${tag}: ${which}: Find closed, nothing is left marked`);
          }
          if (v.view !== "phone") {
            // A workbook's Find: the sheets it looks through are a choice, the one made the system's selection, as an option that is on is.
            await atScene(app, { ...v, mode, forced }, mine.inFile("sheet"));
            const sys = await app.run(PROBE), SCOPE = ".dlv-ss-find-scope [role=radio]";
            for (const i of [1, 0]) {
              await app.run(`(document.querySelectorAll(${J(SCOPE)})[${i}].click(), document.activeElement?.blur(), true)`);
              if (!v.finger) await away(app);
              await wait(400);
              const scopes = await app.run(EDGED(SCOPE)), chosen = await app.run(`[...document.querySelectorAll(${J(SCOPE)})].map((e) => e.getAttribute('aria-checked'))`);
              assert.deepEqual(chosen, [0, 1].map((n) => String(n === i)), `${tag}: a workbook's scope`);
              if (!forced) assert.ok(scopes.every((e) => e.opted === "auto"), `${tag}: a workbook's scope is left alone`);
              else assert.deepEqual(scopes.map(({ bg, ink }) => [bg, ink]), chosen.map((on) => (on === "true" ? [sys.Highlight, sys.HighlightText] : [sys.ButtonFace, sys.ButtonText])), `${tag}: a workbook's scope`);
            }
          } else if (forced) {
            // A phone's Replace and All, pressed or with the keyboard on them, with Pill's theme and the system's palette apart: the system's button still.
            await atScene(app, { ...v, mode, scheme: MODES.find((m) => m !== mode), forced }, mine.inFile("office"));
            const sys = await app.run(PROBE);
            for (const act of [".dlv-mfind-foot .dlv-mfind-act:not([aria-label])", '.dlv-mfind-foot .dlv-mfind-act[aria-label="Replace all"]']) {
              const one = await pin(app, act, "act");
              for (const states of [[], ["active"], ["focus", "focus-visible"]]) {
                const e = await held(app, one, states, () => read(app, one));
                assert.deepEqual(paint(e), { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }, `${tag}, the palette apart: ${act} ${states.join()}`);
                assert.ok(contrast(e.ink, e.bg) >= 4.5, `${tag}, the palette apart: ${act} ${states.join()}: ${contrast(e.ink, e.bg)}`);
              }
            }
          }
        }
    } finally {
      await app.close();
    }
  });

test("in the app: a link's line is its own ink while Find stands in it, whatever Pill's theme; a kit button's words are never found", { skip: !live && "CHROME is not set" }, async (t) => {
  const v = VIEWS[0];
  const app = await openFollowup({ width: v.width, height: v.height, hover: true, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const mine = followups(app);
    for (const mode of MODES)
      for (const scheme of MODES) {
        const tag = `Pill ${mode === "ink" ? "dark" : "light"}, the ${scheme === "ink" ? "dark" : "light"} palette`;
        await atScene(app, { ...v, mode, scheme, forced: true }, mine.wiki());
        const sys = await app.run(HC);
        for (let i = 0; i < 12 && !(await app.run(`!!document.querySelector('a[data-tf-current]')`)); i++) await wikiStep(app);
        const [ink, line, drawn] = await app.run(`(() => { const s = getComputedStyle(document.querySelector('a[data-tf-current]')); return [s.color, s.textDecorationColor, s.textDecorationLine]; })()`);
        console.log(`a link's line, ${tag}: ${J({ ink, line, drawn, contrast: ratio(rgb(line), rgb(sys.Canvas)) })}`);
        assert.equal(line, ink, `${tag}: the line is the link's own ink`);
        assert.ok(drawn === "underline" && ratio(rgb(line), rgb(sys.Canvas)) >= 4.5, `${tag}: and seen: ${line}`);
      }
    // The same words beside each other, plain and in a kit button: one is found, the other never, nor ever marked.
    await atScene(app, { ...v, mode: "ink", forced: true }, mine.wiki());
    const n = Number(await app.run(`document.querySelector('.wk .wk-find-n').textContent.split('/')[1]`));
    await app.run(`(() => { const p = document.createElement('p'); p.innerHTML = '<span class="hc-plain">harbor</span> <button type="button" class="u-btn">harbor</button>'; document.querySelector('.wk .wk-md').prepend(p); return true; })()`);
    await wikiFind(app, "harbo");
    await wikiFind(app, "harbor");
    const inside = (sel) => `[...CSS.highlights.get('pill-find'), ...(CSS.highlights.get('pill-find-current') ?? [])].some((r) => r.startContainer.parentElement?.closest(${J(sel)}))`;
    assert.deepEqual(await app.run(`[${inside(".hc-plain")}, ${inside(".u-btn")}]`), [true, false], "the plain word is found, the button's is not");
    for (let i = 0; i <= n + 1; i++, await wikiStep(app)) assert.equal(await app.run(`document.querySelectorAll('.u-btn[data-tf-current], .u-btn [data-tf-current]').length`), 0, `step ${i}: a kit button is never marked`);
  } finally {
    await app.close();
  }
});

test("in the app, tablet: a head's icon buttons take an edge under a trackpad beside a finger, their clear border still clear", { skip: !live && "CHROME is not set" }, async (t) => {
  const v = VIEWS[1], met = { trackpad: new Set(), finger: new Set() };
  // An iPad's keyboard case, or a Surface's: the first pointer is still a finger, one that hovers is there too. Chrome
  // takes that at its start alone, so each has its own.
  for (const pointer of ["trackpad", "finger"]) {
    const app = await openFollowup({ width: v.width, height: v.height, chrome: pointer === "trackpad" ? ["--blink-settings=primaryHoverType=1,availableHoverTypes=2,primaryPointerType=2,availablePointerTypes=6"] : [], signal: t.signal });
    try {
      const mine = followups(app);
      for (const mode of MODES)
        for (const turned of [{}, { width: 1194, height: 834 }]) {
          if (turned.width) await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "1"), true)`);
          for (const scene of [mine.outcome(), mine.task()]) {
            await atScene(app, { ...v, ...turned, finger: pointer === "finger", mode, forced: true }, scene);
            assert.deepEqual(await app.run(`['(pointer: coarse)', '(any-hover: hover)'].map((q) => matchMedia(q).matches)`), [true, pointer === "trackpad"], `a ${pointer}`);
            const sys = Object.assign(await app.run(HC), await app.run(PROBE));
            for (const k of ["omc", "cpi", "tf-open", "xb"]) {
              const sel = `.s10e :is(.tkbar > .xb, .mh.omh > .omc, .tkd > .ih > :is(.cpi, .tf-open)).${k}`;
              if (!(await app.run(`[...document.querySelectorAll(${J(sel)})].some((e) => e.getClientRects().length)`))) continue;
              met[pointer].add(`${k} ${mode}`);
              const one = await pin(app, sel, "head"), tag = `${mode}, ${scene.name}, .${k}, a ${pointer}`;
              await settled(app, one);
              const [rest, over] = [(await app.run(EDGED(one)))[0], await held(app, one, ["hover"], async () => (await app.run(EDGED(one)))[0])];
              console.log(`${tag}: ${J({ rest: paint(rest), over: paint(over), wide: over.wide, drawn: over.drawn })}`);
              assert.equal(rest.shadow, "none", `${tag}: at rest`);
              assert.equal(over.shadow, pointer === "trackpad" ? HAIR(sys.ButtonBorder) : "none", `${tag}: pointed at`);
              assert.deepEqual([over.wide, over.drawn], [[6, 6, 6, 6], Array(4).fill(CLEAR)], `${tag}: its clear border`);
              assert.deepEqual(over.box, rest.box, `${tag}: as large`);
            }
          }
          if (turned.width) await app.run(`(localStorage.removeItem("pill.sidebar.collapsed.v1"), true)`);
        }
    } finally {
      await app.close();
    }
    assert.deepEqual(MODES.flatMap((m) => ["omc", "cpi", "tf-open", "xb"].map((k) => `${k} ${m}`)).filter((k) => !met[pointer].has(k)), [], `every one of them was read under a ${pointer}`);
  }
});

/** The filmstrip and the frame shown in it, by the browser's own boxes: how far the row, and all it says, stand out of the strip or the row (0 or less: inside). */
const FILM = `(() => { const f = document.querySelector('.th > .ssp .ssp-film'), s = f.querySelector('.ssp-f[aria-selected="true"]'), a = f.getBoundingClientRect(), b = s.getBoundingClientRect(), one = (e, z) => { const r = e.getBoundingClientRect(); return Math.max(z.top - r.top, r.bottom - z.bottom); }, rows = [...f.children]; return { mode: f.closest('.ssp').dataset.mode, n: rows.length, at: rows.indexOf(s), out: Math.max(a.top - b.top, b.bottom - a.bottom), foot: Math.max(...rows.map((r) => Math.max(...[...r.querySelectorAll('.ssp-th, .ssp-fn, .ssp-fl, .ssp-fa')].map((e) => one(e, r.getBoundingClientRect()))))), tall: [...new Set(rows.map((r) => r.offsetHeight))], tap: matchMedia('(pointer: coarse)').matches ? 44 : 32, scrolls: f.scrollHeight > f.clientHeight }; })()`;

for (const v of VIEWS)
  test(`in the app, ${v.view}: the Screenshots panel opens with the newest frame whole in its strip, and each one picked by a key`, { skip: !live && "CHROME is not set" }, async (t) => {
    const app = await openFollowup({ width: v.width, height: v.height, hover: !v.finger, signal: t.signal });
    try {
      const mine = followups(app);
      let tall;
      for (const mode of MODES)
        for (const forced of [false, true])
          // A few, as many as it has room for and more, and all it keeps: a row is as tall in each.
          for (const frames of [9, 24, 40]) {
            const tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}, ${frames} frames`, shown = mine.screenshots(frames);
            await atScene(app, { ...v, mode, forced }, shown);
            const whole = (f, at, what) => {
              console.log(`${tag}: ${what}: ${J(f)}`);
              assert.deepEqual([f.n, f.at], [frames, at], `${tag}: ${what}`);
              // Half a pixel: a phone's sheet stands at a part of one, and a scroll at whole ones.
              assert.ok(f.out < 0.5, `${tag}: ${what}: ${f.out}px of its row is out of the strip`);
              assert.ok(f.foot < 0.5, `${tag}: ${what}: ${f.foot}px of what a row says is out of the row`);
              assert.equal(f.tall.length, 1, `${tag}: ${what}: every row as tall: ${f.tall}`);
              assert.ok(f.tall[0] >= f.tap, `${tag}: ${what}: a row takes a press`);
              assert.equal(f.tall[0], (tall ??= f.tall[0]), `${tag}: ${what}: as tall with few frames as with many`);
            };
            const first = await app.run(FILM);
            assert.equal(first.mode, { desktop: "beside", tablet: "over", phone: "sheet" }[v.view], tag);
            if (frames > 20) assert.ok(first.scrolls, `${tag}: more than it has room for`);
            whole(first, frames - 1, "opened");
            for (const [k, at] of [["Home", 0], ["ArrowDown", 1], ["End", frames - 1], ["ArrowUp", frames - 2]]) {
              await app.run(`(document.querySelector('.ssp-f[aria-selected="true"]').dispatchEvent(new KeyboardEvent('keydown', { key: '${k}', bubbles: true, cancelable: true })), true)`);
              await wait(250);
              whole(await app.run(FILM), at, k);
            }
            await shown.done(app);
          }
    } finally {
      await app.close();
    }
  });

// ------------------------------------------------------------ the file viewer's buttons, and a recording's Done

/** Next: a PDF editor's own tools, their colours and their rings. */
const PDFE = '[class*="pdfe-"]';
/** Rings left for the next wave, by the sheet each clear edge is said in. One leaves this list as its sheet is mended. */
const NEXT = [
  PDFE, // pdf-editor.css
  ".dlv-notes-list .dlv-link", // notes-rail.css: a note's Reply and Resolve
  ".vsg > [data-slot=segmented-control-item]", // canvas.css: a page's Preview and Source, its size and its theme
  ".dlv[data-short-wide=true] .dlv-sp-new", // slides-parity.css: New slide, on a phone on its side
  ".dlv-sp-font-input", // slides-parity.css: the size of a slide's words
  ".dlva-field > input[type=search]", // archive.css: the search of what an archive holds
  ".dlv-filter-bulk > .dlv-link", // sheet-po2b.css: a column's filter, all of it or none
].join(", ");
/** The viewer's buttons, by where each is made (deliverables.css). */
const VIEWER = [".dlv-btn", ".dlv-tool", ".dlv-icon-btn", ".dlv-tab", ".dlv-rev-btn", ".dla-tool", ".dla-review-chip", ".dlv-prov-mode", ".dlv-sheet-stat-pick", ".dlv-retry"].map((s) => `${MAIN} ${s}`).join(", ");
/** Pill's mode, and the system's palette the other way: what is left of Pill's own colours shows most there. */
const CROSSED = MODES.map((mode) => ({ mode, scheme: MODES.find((m) => m !== mode), forced: true }));

for (const v of SIZES)
  test(`in the app, ${v.view}: no control of any kind of file has a ring 2px thick or more in High Contrast, and each button of the viewer's is in the system's colours`, { skip: !live && "CHROME is not set" }, async (t) => {
    // A model is drawn in 3D, which this Chrome does only when asked.
    const app = await openWave({ ...v, webgl: true, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const w = waves(app), scenes = [...KINDS.map((k) => w.file(k)), w.older(), w.proposal(), w.range(), w.redline(), w.notes(), w.find(), w.sheetFind(), ...(v.view === "phone" || v.view === "landscape" ? [] : [w.compare()])];
      const wrong = [];
      let read = 0, buttons = 0;
      for (const o of CROSSED)
        for (const scene of scenes) {
          const tag = `${v.view}, ${o.mode} on the other palette, ${scene.name}`;
          // A place that doesn't open is one of what is wrong; the rest are read all the same.
          const lost = await stand(app, { ...v, ...o }, scene).then(() => null, (e) => e);
          if (lost) {
            wrong.push(`${tag}: not opened: ${lost.message}`);
            continue;
          }
          await app.run(`(document.activeElement?.blur(), true)`);
          if (!v.finger) await away(app);
          await quiet(app);
          const sys = await app.run(HC), got = await app.run(THICK(NEXT));
          if (got.n < 2) wrong.push(`${tag}: ${got.n} controls`);
          read += got.n;
          for (const x of got.thick) wrong.push(`${tag}: ${x.is} (${x.name}): ${x.by} ${x.colour}`);
          // And on the screen: over a control, in the middle of its clear border, no line of the edges' colour.
          const points = Object.fromEntries(got.tops.flatMap((c, i) => c.at.map((p, k) => [`${i} ${k}`, J(p)]))), seen = got.tops.length ? (await pixels(app, { at: points })).at : {};
          got.tops.forEach((c, i) => {
            const lit = c.at.filter((_, k) => [sys.ButtonBorder, sys.CanvasText].some((ink) => near(seen[`${i} ${k}`], rgb(ink)))).length;
            if (lit > c.at.length / 2) wrong.push(`${tag}: ${c.is} (${c.name}): a ring on the screen`);
          });
          // A chosen one, or a primary, is the selection; any other the system's button, or bare on what it stands on.
          for (const e of await app.run(`[...document.querySelectorAll(${J(VIEWER)})].filter((e) => e.checkVisibility({ checkVisibilityCSS: true }) && !e.closest(${J(PDFE)})).map((e) => ({ is: e.className, name: (e.getAttribute('aria-label') ?? e.textContent.trim()).slice(0, 30), off: e.matches(':disabled, [aria-disabled=true], .is-blocked, .is-off'), on: e.matches('[aria-pressed=true], [aria-checked=true], [aria-selected=true], [data-selected]'), opted: getComputedStyle(e).forcedColorAdjust, ...__hc(e) }))`)) {
            buttons++;
            const chosen = e.bg === sys.Highlight, ok = e.opted === "none" && e.opacity === "1" && (chosen ? e.ink === sys.HighlightText && !e.off : [CLEAR, sys.ButtonFace].includes(e.bg) && e.ink === (e.off ? sys.GrayText : sys.ButtonText)) && (!e.on || e.off || chosen);
            if (!ok) wrong.push(`${tag}: ${e.is} (${e.name}): ${J(e)}`);
          }
        }
      console.log(`${v.view}: ${read} controls and ${buttons} of the viewer's buttons read in ${scenes.length} places`);
      assert.deepEqual([...new Set(wrong)], []);
    } finally {
      await app.close();
    }
  });

test("in the app, a phone on its side: Replace and All in the bar are the system's button, pressed or with the keyboard on them, their ring whole inside the bar", { skip: !live && "CHROME is not set" }, async (t) => {
  const v = SIZES.find((x) => x.side), app = await openWave({ ...v, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    for (const o of CROSSED) {
      await stand(app, { ...v, ...o }, waves(app).find());
      const sys = Object.assign(await app.run(HC), await app.run(PROBE));
      const acts = await app.run(`[...document.querySelectorAll('.dlv-bar .dlv-mfind .dlv-btn.dlv-mfind-act')].filter((e) => e.getClientRects().length).map((e, i) => (e.setAttribute('data-hc-act', i), [e.getAttribute('aria-label') ?? e.textContent.trim(), e.disabled]))`);
      assert.deepEqual(acts, [["Replace", false], ["Replace all", false]], `${o.mode}: both are in the bar`);
      for (const [i, [name]] of acts.entries()) {
        const sel = `[data-hc-act="${i}"]`, said = `${o.mode} on the other palette: ${name}`;
        for (const states of [[], ["active"], ["focus", "focus-visible"]]) {
          const e = await held(app, sel, states, () => read(app, sel));
          assert.deepEqual(paint(e), { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }, `${said} ${states.join()}`);
          assert.ok(contrast(e.ink, e.bg) >= 4.5, `${said} ${states.join()}: ${contrast(e.ink, e.bg)}`);
        }
        await offTheFill(app, sel, sys, said);
        const [bar, r] = [await app.run(`(() => { const b = document.querySelector(${J(`${MAIN} > .dlv-bar`)}).getBoundingClientRect(); return [b.top, b.right, b.bottom, b.left]; })()`), await ring(app, sel)];
        assert.ok(r.at[0] >= bar[0] && r.at[1] <= bar[1] && r.at[2] <= bar[2] && r.at[3] >= bar[3], `${said}: its ring is inside the bar: ${J({ ring: r.at, bar })}`);
      }
    }
  } finally {
    await app.close();
  }
});

/** `sel` with the keyboard on it, under a finger: its ring 2px off its fill all round, whole, and inside its own box, so it meets nothing beside it. */
async function offTheFill(app, sel, sys, said) {
  assert.ok((await focused(app, sel)).on, `${said} focused`);
  await wait(300);
  const r = await ring(app, sel), [e] = await app.run(EDGED(sel)), [l, t, right, b] = e.at;
  assert.deepEqual([r.style, r.width, r.colour, r.off], ["solid", 2, sys.CanvasText, 2], `${said}: ${J(r)}`);
  assert.ok(r.at[0] >= t + 1.5 && r.at[1] <= right - 1.5 && r.at[2] <= b - 1.5 && r.at[3] >= l + 1.5, `${said}: its ring is inside its own box: ${J({ ring: r.at, box: e.at })}`);
  const box = { at: [r.at[3], r.at[0], r.at[1], r.at[2]], wide: [4, 4, 4, 4] }, line = await share(app, box, 1, sys.CanvasText);
  assert.ok(line >= 0.95, `${said}: its ring is whole: ${line}`);
}

test("in the app, tablet: a file's Find has its words' rings, and a switched-on Match case's, 2px off the fill and clear of the one beside", { skip: !live && "CHROME is not set" }, async (t) => {
  const v = SIZES.find((x) => x.view === "tablet"), app = await openWave({ ...v, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    for (const mode of MODES) {
      await stand(app, { ...v, mode, forced: true }, waves(app).find());
      const sys = Object.assign(await app.run(HC), await app.run(PROBE));
      const names = await app.run(`[...document.querySelectorAll('.dlv-docfind :is(.dlv-btn, .dlv-tool)')].filter((e) => e.getClientRects().length && !e.disabled && (!e.matches('.is-icon') || e.getAttribute('aria-pressed') === 'true')).map((e, i) => (e.setAttribute('data-hc-word', i), [e.getAttribute('aria-label') ?? e.textContent.trim(), e.getAttribute('aria-pressed') === 'true']))`);
      assert.ok(names.some(([n, on]) => n === "Match case" && on) && names.filter(([n]) => /^Replace/.test(n)).length === 2, `${mode}: ${J(names)}`);
      for (const [i, [name, on]] of names.entries()) {
        const sel = `[data-hc-word="${i}"]`, said = `${mode}: ${name}`;
        if (on) assert.deepEqual(paint(await read(app, sel)), { bg: sys.Highlight, ink: sys.HighlightText, shadow: HAIR(CLEAR) }, said);
        await offTheFill(app, sel, sys, said);
      }
    }
  } finally {
    await app.close();
  }
});

for (const v of VIEWS)
  test(`in the app, ${v.view}: a workbook's figure and a failed save's Retry are the system's button, and its formula and Find say the keyboard is in them`, { skip: !live && "CHROME is not set" }, async (t) => {
    const app = await openWave({ ...v, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const was = {};
      for (const mode of MODES)
        for (const forced of [false, true]) {
          const o = { ...v, mode, forced }, tag = `${v.view} ${mode} ${forced ? "forced" : "normal"}`;
          /** A button as it is: as large as with no forced colors, its clear border clear, painted `how`, its ring ending `out` past the fill. */
          const button = async (sel, name, how, out) => {
            const said = `${tag}: ${name}`;
            await app.run(`(document.activeElement?.blur(), true)`);
            if (!v.finger) await away(app);
            await wait(300);
            const sys = await app.run(PROBE), [e] = await app.run(EDGED(sel));
            assert.ok(e?.seen, `${said}: in sight, nothing over it: ${J(e)}`);
            if (!forced) return void (was[`${mode} ${name}`] = [e.box, e.wide]);
            assert.deepEqual([e.box, e.wide], was[`${mode} ${name}`], `${said}: nothing moves`);
            assert.deepEqual({ ...paint(e), opted: e.opted, opacity: e.opacity }, { ...how(sys), opted: "none", opacity: "1" }, said);
            assert.deepEqual(e.wide, Array(4).fill(v.finger ? 6 : 0), `${said}: a finger's clear border`);
            if (v.finger) assert.deepEqual(e.drawn, Array(4).fill(CLEAR), `${said}: its clear border is clear`);
            await ringed(app, sel, sys, said, out);
          };
          const w = waves(app);
          await stand(app, o, w.range());
          // With a mouse the sheet's foot has 3px under it, then the window ends: its ring is inside it, as the tabs' are.
          await button(`${MAIN} .dlv-sheet-stat-pick`, "the figure", (sys) => ({ bg: CLEAR, ink: sys.ButtonText, shadow: HAIR(CLEAR) }), v.finger ? 4 : 0);
          for (const [name, sel] of [["the formula", `${MAIN} .dlv-formula > .dlv-input`], ["Find", `${MAIN} .dlv-sheet-find .dlv-input`]]) {
            // A phone's strip folds its Find into the bar's own.
            if (!(await app.run(`!!(${seen(sel)})`))) {
              assert.ok(name === "Find" && v.view === "phone", `${tag}: ${name} is there`);
              continue;
            }
            const sys = await app.run(PROBE), rest = await read(app, sel), on = await focused(app, sel);
            assert.ok(on.on, `${tag}: ${name} takes the keyboard`);
            assert.ok(rest.w > 0 && rest.h > 0, `${tag}: ${name} has a size`);
            assert.deepEqual([on.w, on.h], [rest.w, rest.h], `${tag}: ${name}: nothing moves`);
            if (!forced) continue;
            assert.deepEqual(paint(rest), { bg: sys.Field, ink: sys.FieldText, shadow: HAIR(sys.ButtonBorder) }, `${tag}: ${name} at rest`);
            assert.deepEqual(paint(on), { bg: sys.Field, ink: sys.FieldText, shadow: LINE(sys.Highlight) }, `${tag}: ${name}, the keyboard in it`);
          }
          await stand(app, o, w.failed());
          await button(`${MAIN} .dlv-save-notice .dlv-retry`, "Retry", (sys) => ({ bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }));
          await gone(app);
        }
    } finally {
      await app.close();
    }
  });

/**
 * Leaves a page that asks first (a save is out), waited on until the blank page is there: `at` goes on to the app at
 * once, and Chrome never answers a second `Page.navigate` sent while it is still leaving such a page for the first.
 */
async function gone(app) {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.until(`location.href === "about:blank"`, 10_000);
}

/** `sel` with the keyboard on it: its ring ends `out` past its fill all round (4: 2px off it), in the page's ink, and is whole on the screen. */
async function ringed(app, sel, sys, said, out = 4) {
  assert.ok((await focused(app, sel)).on, `${said} focused`);
  await wait(300);
  const r = await ring(app, sel), box = { at: [r.at[3], r.at[0], r.at[1], r.at[2]], wide: [4, 4, 4, 4] };
  const where = await app.run(`({ w: innerWidth, h: innerHeight })`);
  assert.deepEqual([r.style, r.width, r.colour], ["solid", 2, sys.CanvasText], `${said}: ${J(r)}`);
  // A bare one has no fill to read it from: its ring is 2px round the face inside its clear border all the same.
  const [e] = await app.run(EDGED(sel)), face = [e.at[1] + e.wide[0], e.at[2] - e.wide[1], e.at[3] - e.wide[2], e.at[0] + e.wide[3]];
  assert.deepEqual([face[0] - r.at[0], r.at[1] - face[1], r.at[2] - face[2], face[3] - r.at[3]].map((n) => Math.round(n * 10) / 10), Array(4).fill(out), `${said}: its ring ends ${out}px out from its face: ${J({ face, ring: r.at })}`);
  assert.ok(r.at[0] >= 0 && r.at[3] >= 0 && r.at[1] <= where.w && r.at[2] <= where.h, `${said}: its ring is on the screen: ${J(r.at)}`);
  const line = await share(app, box, 1, sys.CanvasText);
  assert.ok(line >= 0.95, `${said}: its ring is whole: ${line}`);
}

for (const v of VIEWS)
  test(`in the app, ${v.view}: Jump to latest is the system's button, its clear border clear and its ring 2px off it; nothing moves`, { skip: !live && "CHROME is not set" }, async (t) => {
    const app = await openWave({ ...v, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const sel = ".th .desk-band > .desk-dn";
      for (const mode of MODES) {
        let was = null;
        for (const forced of [false, true]) {
          const said = `${v.view} ${mode} ${forced ? "forced" : "normal"}: Jump to latest`;
          await stand(app, { ...v, mode, forced }, waves(app).latest());
          if (!v.finger) await away(app);
          await wait(300);
          const sys = await app.run(HC), [e] = await app.run(EDGED(sel));
          assert.ok(e?.seen, `${said}: in sight, nothing over it: ${J(e)}`);
          assert.equal(e.wide[0] > 1.5, v.finger, `${said}: a finger's clear border: ${e.wide}`);
          if (!forced) {
            was = [e.box, e.wide];
            assert.deepEqual([e.opted, e.shadow], ["auto", "none"], `${said}: left alone`);
            continue;
          }
          assert.deepEqual([e.box, e.wide], was, `${said}: nothing moves`);
          assert.deepEqual({ ...paint(e), opted: e.opted }, { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder), opted: "none" }, said);
          e.wide.forEach((n, i) => n > 1.5 && assert.equal(e.drawn[i], CLEAR, `${said}: its clear border is clear`));
          await ringed(app, sel, sys, said);
        }
      }
    } finally {
      await app.close();
    }
  });

for (const v of VIEWS)
  test(`in the app, ${v.view}: a tool's colour has an edge in the tool's own ink, an author's bar their colour, and the redline's chosen part round corners`, { skip: !live && "CHROME is not set" }, async (t) => {
    const app = await openWave({ ...v, signal: t.signal });
    try {
      const w = waves(app), authors = {};
      const BARS = ".dlv-docs-colorbar, .dlv-sp-color-bar, .dlv-color-bar, .dlv-sp-bg-chip", SWATCH = `${MAIN} .dlv-redline .dlv-rl-swatch`;
      // In sight: nothing over it, and not where its row or its list fades out at an end.
      const swatches = () => app.run(`((clear) => [...document.querySelectorAll(${J(SWATCH)})].filter((e) => e.checkVisibility()).map((e) => { const s = getComputedStyle(e); const b = e.getBoundingClientRect(), at = [b.left + b.width / 2, b.top + b.height / 2]; return { author: e.dataset.author, chip: !!e.closest('.dlv-rl-chip'), opted: s.forcedColorAdjust, bg: s.backgroundColor, at, seen: document.elementFromPoint(...at) === e && clear(e, at) }; }))((e, [x, y]) => { for (let p = e.parentElement; p; p = p.parentElement) { if (getComputedStyle(p).maskImage === 'none') continue; const b = p.getBoundingClientRect(); if (p.matches('.dlv-rl-chips') ? x < b.left + 30 || x > b.right - 30 : y < b.top + 12 || y > b.bottom - 18) return false; } return true; })`);
      for (const mode of MODES) {
        await stand(app, { ...v, mode, forced: false }, w.redline());
        for (const s of await swatches()) authors[`${mode} ${s.author}`] = s.bg;
        for (const scene of [w.file("docx"), w.range(), w.file("pptx")]) {
          await stand(app, { ...v, mode, forced: true }, scene);
          const said = `${v.view} ${mode}: ${scene.name}`, sys = await app.run(HC);
          // As each stands, and with its tool off, as a tool with nothing to colour is.
          const all = await app.run(`[...document.querySelectorAll(${J(MAIN)} + ' :is(${BARS})')].filter((e) => e.getClientRects().length).map((e) => {
            const tool = e.closest('.dlv-tool, .dlv-btn'), is = () => ({ off: tool.matches(':disabled, [aria-disabled=true], .is-blocked, .is-off'), edge: getComputedStyle(e).boxShadow }), now = is(), had = tool.classList.contains('is-off');
            tool.classList.add('is-off');
            const off = is();
            if (!had) tool.classList.remove('is-off');
            return { is: e.className, chip: e.matches('.dlv-sp-bg-chip'), on: tool.matches('[aria-pressed=true], [aria-checked=true]'), now, off };
          })`);
          assert.ok(all.length, `${said}: a tool's colour is there`);
          for (const b of all)
            for (const s of [b.now, b.off]) assert.equal(s.edge, `${s.off ? sys.GrayText : b.on ? sys.HighlightText : sys.ButtonText} 0px 0px 0px 1px${b.chip ? " inset" : ""}`, `${said}: ${b.is}${s.off ? ", off" : ""}`);
        }
        await stand(app, { ...v, mode, forced: true }, w.redline());
        const said = `${v.view} ${mode}: the redline`, bars = await swatches();
        console.log(`${said}: author bars ${J(bars)}`);
        assert.ok(bars.some((s) => !s.chip), `${said}: a card says its author's colour`);
        for (const s of bars) assert.deepEqual([s.opted, s.bg], ["none", authors[`${mode} ${s.author}`]], `${said}: author ${s.author}'s bar${s.chip ? " on their chip" : ""}`);
        // And on the screen, not in the style alone: each one nothing stands over.
        const seen = bars.filter((s) => s.seen), drawn = (await pixels(app, { at: Object.fromEntries(seen.map((s, i) => [`p${i}`, J(s.at)])) })).at;
        assert.ok(seen.some((s) => !s.chip), `${said}: a card's bar is in sight`);
        seen.forEach((s, i) => assert.ok(near(drawn[`p${i}`], rgb(s.bg), 2), `${said}: author ${s.author}'s bar is drawn in their colour: ${J([drawn[`p${i}`], s.bg])}`));
        // Its corners inside the clear edge: as far across as down, half the face, so the fill is a capsule.
        const chosen = await app.run(`[...document.querySelectorAll(${J(`${MAIN} .dlv-redline .seg.dlv-seg > [role=radio][aria-checked=true]`)})].filter((e) => e.getClientRects().length).map((e) => { const s = getComputedStyle(e), px = parseFloat, b = e.getBoundingClientRect(), tall = b.height - px(s.borderTopWidth) - px(s.borderBottomWidth); return { word: e.textContent.trim(), tall, corners: [['Top', 'Left'], ['Top', 'Right'], ['Bottom', 'Right'], ['Bottom', 'Left']].map(([y, x]) => { const [across, down = across] = s['border' + y + x + 'Radius'].split(' ').map(px); return [across - px(s['border' + x + 'Width']), down - px(s['border' + y + 'Width'])]; }) }; })`);
        assert.ok(chosen.length, `${said}: a part is chosen`);
        for (const c of chosen) for (const [across, down] of c.corners) assert.ok(v.finger ? Math.abs(across - down) < 0.1 && Math.abs(across - c.tall / 2) < 0.1 : across >= c.tall / 2 && down >= c.tall / 2, `${said}: ${c.word}: ${J(c)}`);
      }
    } finally {
      await app.close();
    }
  });

for (const v of VIEWS)
  test(`in the app, ${v.view}: a recording's Done is the system's selection wherever something is spoken, and tells when it waits, when a finger would send, and the keyboard`, { skip: !live && "CHROME is not set" }, async (t) => {
    const app = await openWave({ ...v, signal: t.signal });
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const was = {};
      for (const mode of MODES)
        for (const forced of [false, true]) {
          await at(app, { ...v, mode, forced, ...HOME });
          for (const r of RECORDERS) {
            const said = `${v.view} ${mode} ${forced ? "forced" : "normal"}: ${r.name}`;
            await record(app, r);
            const done = `[data-hc-pin="done"]`;
            const sys = await app.run(HC), CHOSEN = { bg: sys.Highlight, ink: sys.HighlightText, shadow: HAIR(CLEAR) }, TONAL = { bg: sys.ButtonFace, ink: sys.ButtonText, shadow: HAIR(sys.ButtonBorder) }, DEAD = { bg: sys.ButtonFace, ink: sys.GrayText, shadow: HAIR(sys.GrayText) };
            /** Done as it is now: as large as with no forced colors, its clear border clear, and painted `how`. */
            const is = async (what, how) => {
              await app.run(`(() => { document.querySelector('${done}')?.removeAttribute('data-hc-pin'); ${r.host}.querySelector(${J(DONE)}).setAttribute('data-hc-pin', 'done'); document.activeElement?.blur(); return true; })()`);
              if (!v.finger) await away(app);
              await wait(300);
              const [e] = await app.run(EDGED(done)), key = `${mode} ${r.key} ${what}`;
              assert.ok(e?.seen, `${said}, ${what}: in sight, nothing over it: ${J(e)}`);
              if (!forced) {
                was[key] = [e.box, e.wide];
                assert.equal(e.opted, "auto", `${said}, ${what}: left alone`);
                return;
              }
              console.log(`${said}, ${what}: ${J({ box: e.box, wide: e.wide, ...paint(e) })}`);
              assert.deepEqual([e.box, e.wide], was[key], `${said}, ${what}: nothing moves`);
              assert.deepEqual({ ...paint(e), opted: e.opted, opacity: e.opacity }, { ...how, opted: "none", opacity: "1" }, `${said}, ${what}`);
              e.wide.forEach((n, i) => n > 1.5 && assert.equal(e.drawn[i], CLEAR, `${said}, ${what}: its clear border is drawn`));
              if (e.wide[0] > 1.5) assert.ok((await share(app, e, e.wide[0] / 2, sys.Canvas)) >= 0.95, `${said}, ${what}: a ring round it`);
            };
            await is("ready", CHOSEN);
            await focused(app, done);
            await wait(250);
            if (forced) await inlaid(app, done, sys, `${said}, the keyboard on it`);
            else assert.equal((await ring(app, done)).width, 0, `${said}, the keyboard on it`);
            if (r.sends) {
              await app.run(`__pill.dictation.swipe("armed").then(() => true)`);
              await app.until(`!!${r.host}.querySelector('.vcb-done[data-swipe="armed"]')`, 5_000);
              await is("a finger's swipe armed", TONAL);
              await app.run(`__pill.dictation.swipe(null).then(() => true)`);
              await phaseOf(app, r, "starting");
            } else await phaseOf(app, r, "working");
            assert.equal(await app.run(`${r.host}.querySelector(${J(DONE)}).disabled`), true, `${said}: it waits`);
            await is("waiting", DEAD);
            await unrecord(app);
          }
        }
    } finally {
      await app.close();
    }
  });
