// Iter 1.5 · Minimal Office & PDF chrome, native under a finger (itm_01MA7QRHGAFV11J8S68TZNEE8Y, waves/active #32543).
//
// Held in the source and the sheets (no page):
//   - one shape in the chrome: the kit's pill (a glyph's a disc, a word's a capsule), and nothing ringed; Notes, Rev N,
//     Compare and the icon tools have no face at rest; the bar is 44px (50px under a finger and on a phone);
//   - under a finger a 44px target paints a 32px face (a transparent 6px border and the fill clipped inside it);
//   - Undo and Redo lead a document's and a workbook's one strip (every edit saves itself: no Save) (OfficeView `strip`), never a row of the surface's
//     stacked over it; a phone's Undo and Redo stand in its bar (`host.navMount`), its strip at the foot (`StripHome`);
//   - a narrow surface folds the Docs menu bar into Menus; a phone draws no menu bar;
//   - a workbook read only keeps a View-only strip (View, Copy, Find, `View only`) and its formula bar, read only;
//   - a PDF being edited: page and zoom on the editor's bar (two bars at most), its gestures in a tip, never words in
//     the bar; − 12 pt + one flat stepper.
// Measured in a page (needs the demo hub and a headless Chrome, as the other browser suites): every device of the spec,
// a desktop, an iPad on its side and upright, a phone, on the File Format Showcase.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { atRuleHolding, splitList } from "./css-selectors.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src/deliverables");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"), { tr: "" });
const noComments = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "");
const J = JSON.stringify;

const surface = noComments(read("deliverables.css"));
const docsCss = noComments(read("office/docs-parity.css"));
const docCss = noComments(read("office/css/document.css"));
const sheetCss = noComments(read("office/css/sheet.css"));
const sheetsCss = noComments(read("office/sheets-parity.css"));
const slidesCss = noComments(read("office/slides-parity.css"));
const adapters = noComments(read("adapters/adapters.css"));
const pdfCss = noComments(read("pdf/pdf-editor.css"));
const office = read("office/OfficeView.tsx");
const docs = read("office/DocumentEditor.tsx");
const sheets = read("office/SpreadsheetEditor.tsx");
const pdfBar = read("pdf/PdfEditToolbar.tsx");
const pdf = read("adapters/PdfAdapter.tsx");
const chrome = read("ChromeTools.tsx");
const dlv = read("DeliverableSurface.tsx");

/** The declarations of the first rule whose selector is exactly `sel`. */
const rule = (css, sel) => {
  const esc = sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const m = new RegExp(`(?:^|[}\\n])\\s*${esc}\\{([^}]*)\\}`).exec(css);
  assert.ok(m, `no rule for ${sel}`);
  return m[1];
};

test("one shape: every control of the bar, Notes, the tray and the editors' strips is the kit's pill, never ringed (rul_01MACWFTBZBF11Q0BDW97AMY11)", () => {
  for (const [css, sel] of [
    [surface, ".dlv-btn,.dlv-tool,.dlv-tab"],
    [surface, ".dlv-icon-btn"],
    [docCss, ".dlv-office-viewswitch"],
    [adapters, ".dla-tool"],
    [adapters, ".dla-stepper"],
    [adapters, ".dla-seg"],
    [pdfCss, ".pdfe-tool,.pdfe-chip,.pdfe-mini"],
    [pdfCss, ".pdfe-size"],
    [sheetsCss, ".dlv-mb-t"],
    [sheetsCss, ".dlv-sheet-stat-pick"],
    [docsCss, ".dlv-docs-menu"],
  ]) {
    const d = rule(css, sel);
    assert.match(d, /border-radius:var\(--u-r-pill\)/, `${sel} is a pill: ${d}`);
    assert.doesNotMatch(d, /inset 0 0 0 1px|border:1px/, `${sel} draws no line round itself: ${d}`);
  }
  // The app's own chrome on the surface is pill-shaped, and nothing pressed or chosen is ringed: a flat step instead.
  assert.match(rule(surface, ".dlv .seg.dlv-seg"), /padding:3px;box-sizing:border-box;border-radius:var\(--u-r-pill\);background:var\(--u-panel\)/);
  assert.match(rule(surface, ".dlv .seg.dlv-seg>:is(button,[data-slot=segmented-control-item])"), /padding:0 12px;border:0;border-radius:var\(--u-r-pill\)/);
  assert.match(rule(surface, ".dlv .seg.dlv-seg>:is(button,[data-slot=segmented-control-item])[aria-checked=true]"), /background:var\(--u-control\);box-shadow:none/);
  assert.equal(rule(surface, ".dlv-notes .dlv-chip-x"), "border-radius:var(--u-r-pill)");
  assert.equal(rule(surface, ".dlv-bar :is(.dlv-icon-btn,.dlv-btn)[aria-pressed=true]"), "background-color:var(--dlv-on);box-shadow:none");
  assert.match(rule(surface, ".dlv-rev"), /padding:0 10px;border-radius:var\(--u-r-pill\)/);
  // The revision's trigger, Compare and Notes have no face at rest.
  assert.match(rule(surface, ".dlv-rev.dlv-rev-btn"), /padding-inline:10px 6px;border:0;border-radius:var\(--u-r-pill\);background-color:transparent/);
  assert.match(rule(surface, ".dlv-rev-btn:is([aria-expanded=true],:active)"), /box-shadow:none/);
  assert.match(rule(surface, ".dlv-compare-btn"), /background-color:transparent;color:var\(--u-text-2\)/);
});

test("Notes: borderless at rest at every count, a tight tabular count, the disc's tint only pointed at or pressed", () => {
  assert.equal(rule(surface, ".dlv-notes-btn"), "flex:none;width:auto;min-width:var(--u-tap);padding:0 6px;gap:3px;background-color:transparent;color:var(--u-text-2)");
  assert.doesNotMatch(surface, /\.dlv-notes-btn\[data-count/, "no count makes it a pill");
  assert.match(surface, /@media \(hover:hover\)\{\.dlv-notes-btn:hover:not\(\[aria-pressed=true\]\)\{background-color:var\(--dlv-over\);color:var\(--u-text\)\}\}/);
  assert.match(surface, /\.dlv-notes-btn:active:not\(\[aria-pressed=true\]\)\{background-color:var\(--dlv-over\);color:var\(--u-text\)\}/);
  assert.match(rule(surface, ".dlv-notes-n"), /color:var\(--u-text-2\);font:var\(--u-t-small\);font-variant-numeric:tabular-nums/);
});

test("a slim bar: 44px under a mouse, a 50px navigation bar under a finger and on a phone", () => {
  assert.match(rule(surface, ".dlv-bar"), /min-height:calc\(44px \+ 1px\);padding:6px var\(--u-gutter\)/);
  assert.match(surface, /\.dlv\[data-placement=mobile\] \.dlv-bar\{min-height:calc\(50px \+ 1px\);padding-block:3px\}/);
  assert.match(surface, /\.dlv-state-shell\[data-placement=mobile\] \.dlv-bar\{min-height:calc\(50px \+ 1px\);padding-block:3px\}/, "the bar never moves as the file opens");
  assert.match(surface, /@media \(pointer:coarse\)\{\s*\.dlv-bar\{min-height:calc\(50px \+ 1px\);padding-block:3px\}/);
  assert.doesNotMatch(surface, /calc\((52|60)px \+ 1px\)/);
});

test("under a finger a 44px target paints a 32px pill: a transparent border holds every state's fill inside it", () => {
  const { text: coarse } = atRuleHolding(surface, "@media (pointer:coarse)", ".dlv-bar .dlv-btn{");
  assert.match(coarse, /\.dlv-bar :is\(\.dlv-icon-btn,\.dlv-btn,\.dlv-tool\),\.dlv-bar \.dlv-rev\.dlv-rev-btn,\.dlv :is\(\.dlv-tools,\[data-strip\],\.dlv-office-tools,\.dlv-office-viewswitch,\.pdfe-bar\) :is\(\.dlv-tool,\.dlv-btn\),\.dlv-sheet-foot \.dlv-tab,\.dlv \.dlv-sheet-stat-pick\{\s*--u-clear:6px;box-sizing:border-box;border:6px solid transparent;border-radius:var\(--u-r-pill\);background-clip:padding-box\}/);
  // No menu bar is drawn under a finger (each folds into its strip's Menus button), so none of its words is plated,
  // in this block or any other of the sheet.
  assert.doesNotMatch(surface, /\.dlv-docs-menu|\.dlv-mb-t|\.dlv-sp-menu-t/);
  // The PDF's own bars and a view's row take the same faces.
  assert.match(pdfCss, /@media \(pointer:coarse\)\{:is\(\.pdfe-bar,\.pdfe-dialog-head\) :is\(\.pdfe-tool,\.pdfe-chip\)\{box-sizing:border-box;border:6px solid transparent;border-radius:var\(--u-r-pill\);background-clip:padding-box\}/);
  assert.match(adapters, /\.dla :is\(\.dla-tools,\.pdfe-bar\) \.dla-tool\{--u-clear:6px;box-sizing:border-box;border:6px solid transparent;border-radius:var\(--u-r-pill\);background-clip:padding-box\}/);
  // A track or a stepper is one flat capsule at most 32px tall, drawn under what it holds, in a layer of its own.
  assert.match(surface, /\.dlv-office-viewswitch,\.dla-seg,\.dla-stepper,\.pdfe-size\{position:relative;isolation:isolate;background:none\}/);
  assert.match(surface, /:is\(\.dlv-office-viewswitch,\.dla-seg,\.dla-stepper,\.pdfe-size\)::before\{content:"";position:absolute;z-index:-1;inset-inline:0;top:50%;height:min\(100%,32px\);[^}]*border-radius:var\(--u-r-pill\);background:var\(--dlv-well\)/);
  assert.match(surface, /\n:is\(\.dlv-office-viewswitch,\.dla-seg\)::before\{background:var\(--dlv-track\)\}/, "a track of choices has the segmented control's own tone");
});

test("a finger's rules are found by what they hold: a coarse block a later feature adds, before or after, moves none", () => {
  const other = "@media (pointer:coarse){.x{color:red}}";
  for (const [css, holds] of [[surface, ".dlv-bar .dlv-btn{"], [adapters, ".dla :is(.dla-tools,.pdfe-bar) .dla-tool{"], [pdfCss, ":is(.pdfe-bar,.pdfe-dialog-head) :is(.pdfe-tool,.pdfe-chip){box-sizing:border-box;"]]) {
    const { text } = atRuleHolding(css, "@media (pointer:coarse)", holds);
    assert.equal(atRuleHolding(`${other}\n${css}\n${other}`, "@media (pointer:coarse)", holds).text, text, holds);
  }
});

test("Office: Undo and Redo lead the editor's one strip (no Save: every edit saves itself); no row of the surface's for a document or a workbook", () => {
  assert.match(office, /const owns = \(\) => kind\(\) === "docx" \|\| kind\(\) === "xlsx";/);
  assert.match(office, /<Show when=\{!compact\(\) && phase\(\) === "ready" && kind\(\) === "pptx"\}>\s*<ChromeTools label="Edit">/, "a deck keeps the surface's tools");
  assert.match(office, /<SpreadsheetEditor \{\.\.\.props\} api=\{api\} compact=\{compact\(\)\} strip=\{strip\} \/>/);
  assert.match(office, /<DocumentEditor \{\.\.\.props\} api=\{api\} compact=\{compact\(\)\} strip=\{strip\} \/>/);
  assert.doesNotMatch(office, /<PresentationEditor [^>]*strip=/);
  // A phone: Undo and Redo in its bar while there is a step to walk; its strip at the foot leads with nothing of them.
  assert.match(office, /host\?\.navMount\?\.\(\)/);
  assert.match(office, /<Show when=\{showHistory\(\) && !phone\(\)\}>\s*<ToolGroup label="History" class="dlv-strip-history">\s*\{undoTool\(\)\}\s*\{redoTool\(\)\}\s*<\/ToolGroup>/);
  assert.doesNotMatch(office, /saveTool|i-save|dlv-save-tool/);
  assert.match(dlv, /navMount: \(\) => \(props\.placement === "mobile" \? navEl\(\) : null\),/);
  assert.match(dlv, /toolsInRow: \(\) => chrome\(\)\.center !== "bottom" && narrow\(\),/);
  assert.match(dlv, /<span class="dlv-nav-tools" ref=\{\(el\) => setNavEl\(el\)\} \/>/);
  for (const [name, src] of [["DocumentEditor", docs], ["SpreadsheetEditor", sheets]]) {
    assert.match(src, /\{props\.strip\?\.lead\(\)\}/, `${name} leads with OfficeView's tools`);
    assert.match(src, /\{props\.strip\?\.trail\(\)\}/, `${name} ends with the disclosure`);
    assert.match(src, /<StripHome foot=\{phone\(\)\}>/, `${name}'s strip stands at a phone's foot`);
    assert.match(src, /data-strip=""/, `${name}'s strip is one line`);
  }
  // One line at every width, scrolled with momentum, its ends faded.
  assert.match(surface, /\.dlv \[data-strip\]\{--_fade-l:0px;--_fade-r:0px;contain:inline-size;min-width:0;background:transparent;flex-wrap:nowrap;overflow-x:auto;overflow-y:hidden;overscroll-behavior-x:contain;-webkit-overflow-scrolling:touch;scrollbar-width:none;/);
  assert.match(surface, /\.dlv \[data-strip\]\[data-more\]\{--_fade-r:32px\}/);
  assert.match(chrome, /export function watchScrollEnds\(row: HTMLElement\): \(\) => void \{/);
  assert.match(chrome, /export function StripHome\(props: \{ foot: boolean; children: JSX\.Element \}\): JSX\.Element \{/);
  // A word tool in the strip has no face at rest either.
  assert.match(surface, /\.dlv \[data-strip\] \.dlv-tool:not\(\.is-icon,\.is-primary,\[aria-pressed=true\],\[aria-expanded=true\]\)\{background-color:transparent\}/);
  // A phone's foot: the strip over the keys, clear of the home bar.
  assert.match(surface, /\.dlv\[data-placement=mobile\]:not\(:has\(>\.dlv-foot\)\)>\.dlv-bottom:has\(\[data-strip\],\.pdfe-bar\)\{padding-bottom:var\(--u-safe-b\)\}/);
});

test("Docs: the menu bar folds into Menus at 1024px or less and under a finger (drilled in place), a phone draws none; Edit | Pages on the strip's line", () => {
  assert.match(docs, /<Show when=\{!props\.compact && props\.placement !== "compare" && !phone\(\)\}>\{menubar\(\)\}<\/Show>/);
  // The suite's one Menus button (FoldedMenus.tsx, held in office-menu-bars.test.mjs), in Docs' own classes.
  assert.match(docs, /<FoldedMenus\s+menus=\{docMenus\(\)\}\s+label=\{DOCS_WORDS\.menus\}\s+triggerClass="dlv-tool is-icon dlv-docs-menus"/);
  for (const m of ["file", "edit", "view", "insert", "format", "tools"]) assert.match(docs, new RegExp(`\\{${m}Items\\(\\)\\}`), `${m}: one set of items for the bar and Menus`);
  // Iter 1.6: folded at 1024px of surface or less, and under a finger at any width (an iPad across too).
  assert.match(docsCss, /@container \(max-width: 1024px\)\{\s*\.dlv-docs-menubar\{display:none\}\s*\.dlv-office-tools \.dlv-docs-menus\{display:inline-flex\}\s*\}/);
  assert.match(docsCss, /@media \(pointer:coarse\)\{\s*\.dlv-docs-menubar\{display:none\}\s*\.dlv-office-tools \.dlv-docs-menus\{display:inline-flex\}\s*\}/);
  assert.match(docsCss, /\.dlv-docs-head:not\(:has\(>\*\)\)\{display:none\}/);
  // Read only: the head says so on itself, and a quiet token says it once.
  assert.match(docs, /<div class="dlv-docs-head" data-readonly-chrome=\{!props\.compact && props\.placement !== "compare" && !chromeEdit\(\) \? "true" : undefined\}>/);
  assert.match(docs, /<span class="dlv-view-only">\{DOCS_WORDS\.viewOnly\}<\/span>/);
  // Find where the bar has none.
  assert.match(docs, /<IconTool icon="i-search" label=\{DOCS_WORDS\.find\} class="dlv-strip-find" onClick=\{openFind\} \/>/);
  assert.match(surface, /\.dlv\[data-placement=fullpage\]:not\(\[data-narrow\]\) \.dlv-strip-find\{display:none\}/);
});

test("Sheets read only (a proposal, an older revision): the View-only strip and the formula bar stay, read only", () => {
  assert.match(sheets, /<Show when=\{!props\.compact && props\.placement !== "compare"\}>\s*\{\/\*[\s\S]*?\*\/\}\s*<div class="dlv-sheet-chrome" data-readonly-chrome=\{chromeEdit\(\) \? undefined : "true"\}>/);
  assert.match(sheets, /<Show when=\{chromeEdit\(\)\} fallback=\{readOnlyTools\(\)\}>/);
  assert.match(sheets, /<MenuTrigger class="dlv-tool dlv-sheet-viewmenu" aria-label="View" title="View">/);
  assert.match(sheets, /menuBody\(SHEET_MENUS\.find\(\(m\) => m\.id === "view"\)\?\.items \?\? \[\]\)/);
  assert.match(sheets, /<IconTool icon="i-copy" label="Copy" keys="Meta\+C Control\+C" disabled=\{!sel\(\)\} onClick=\{\(\) => run\("copy"\)\} \/>/);
  assert.match(sheets, /<Show when=\{!chromeEdit\(\) && !props\.strip\?\.viewOnlyWhy\?\.\(\)\}>\s*<span class="dlv-view-only">View only<\/span>/);
  assert.match(sheets, /disabled=\{!sel\(\)\}\s*readonly=\{!typable\(\)\}/, "a formula is read and selected, never typed, in a revision read only");
  assert.doesNotMatch(sheets, /view-only here/, "no sentence says it");
  // The strip watches its ends from the component's effect, never its ref (ref-scope).
  assert.match(sheets, /createEffect\(\s*\(\) => stripEl\(\),\s*\(el\) => \(el \? watchScrollEnds\(el\) : undefined\),\s*\);/);
  assert.match(sheetCss, /\.dlv \[data-strip\] \.dlv-sheet-find\{flex:0 0 auto;width:200px;min-width:0;max-width:none\}/);
});

test("PDF: two bars at most while editing, its gestures in a tip, a flat − 12 pt + that never clips", () => {
  assert.match(pdf, /<Show when=\{!edit\.active\(\) \|\| phone\(\)\}>\s*<div class="dla-tools" role="toolbar" aria-label="PDF tools">/);
  assert.match(pdfBar, /<div class="pdfe-cluster pdfe-view" role="group" aria-label="View">/);
  // Under a narrow bar Undo and Redo lead the editor's bar, never a row of the surface's.
  assert.match(pdfBar, /<Show when=\{\(c\.active\(\) \|\| c\.dirty\(\)\) && !\(c\.active\(\) && host\?\.toolsInRow\?\.\(\)\)\}>/);
  assert.match(pdfBar, /<Show when=\{host\?\.toolsInRow\?\.\(\) \|\| phone\(\)\}>\s*<div class="pdfe-cluster pdfe-history">/);
  // No words in the bar: the hint is the sub-bar's tip.
  assert.doesNotMatch(pdfBar, /class="pdfe-hint"/);
  assert.doesNotMatch(pdfCss, /\.pdfe-hint/);
  assert.match(pdfBar, /title=\{hint\(\)\}/);
  // The stepper's size keeps its room.
  assert.match(pdfCss, /:is\(\.dla,\.dlv-bottom\) \.pdfe-size-pick select\{[^}]*min-width:64px;margin:0;padding:0 28px 0 10px;border:0;border-radius:0;background:transparent;box-shadow:none;/);
});

test("Step 4: the plate under a finger only, fills as colours, Docs folds, a save keeps the edit chrome, Menus keeps the keys", () => {
  // P1-1: a view row's finger face is inside the coarse block, never on a mouse.
  const { text: coarseAd } = atRuleHolding(adapters, "@media (pointer:coarse)", ".dla :is(.dla-tools,.pdfe-bar) .dla-tool{");
  assert.match(coarseAd, /\.dla :is\(\.dla-tools,\.pdfe-bar\) \.dla-tool\{--u-clear:6px;box-sizing:border-box;border:6px solid transparent;/);
  assert.equal(adapters.indexOf(".dla :is(.dla-tools,.pdfe-bar) .dla-tool{"), adapters.lastIndexOf(".dla :is(.dla-tools,.pdfe-bar) .dla-tool{"), "one plate rule");
  assert.match(adapters, /\.dla \.dla-stepper input\[type\]\{background:none;box-shadow:none\}/, "V1(a): outweighs `.dla input[type=number]`");
  // P1-2: no plated control's state writes the `background` shorthand (it resets `background-clip`).
  const plated = /\.(dlv-icon-btn|dlv-btn|dlv-tool|dlv-rev-btn|dlv-tab|dlv-mb-t|dlv-docs-menu|dlv-sheet-stat-pick|dla-tool|pdfe-tool|pdfe-chip|dlv-notes-btn|dlv-compare-btn|dla-review-chip|pdfe-swatch)\b/;
  // (A ::before or ::after has no plate: a swatch's is the colour itself. Nor has the field a sheet's name is typed in,
  // inside its tab: the tab is the plate.)
  const own = (sel) => splitList(sel).some((x) => plated.test(x) && !/::(?:before|after)$/.test(x) && x !== ".dlv-tab-edit>.dlv-tab-input");
  for (const [name, css] of [["deliverables.css", surface], ["document.css", docCss], ["sheet.css", sheetCss], ["sheets-parity.css", sheetsCss], ["slides-parity.css", slidesCss], ["docs-parity.css", docsCss], ["adapters.css", adapters], ["pdf-editor.css", pdfCss]])
    for (const m of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) if (own(m[1].trim())) assert.doesNotMatch(m[2], /(^|;)background:(var\(|none|transparent|color-mix\()/, `${name}: ${m[1].trim()} writes background-color`);
  assert.match(surface, /\.dlv \.dlv-sheet-stat-pick\{\s*--u-clear:6px;box-sizing:border-box;border:6px solid transparent/, "the stat picker's plate outweighs its own `border:0`");
  // P1-3: the fold comes after the bar's own rule.
  assert.ok(docsCss.indexOf("@container (max-width: 1024px){\n  .dlv-docs-menubar{display:none}") > docsCss.indexOf(".dlv-docs-menubar{display:flex"), "the fold outweighs the bar by coming later");
  // P2-1: which chrome is drawn keys off may-edit, never a save in flight.
  // Instant auto-save: a save landing in the background never stops editing either.
  assert.match(office, /const mayEdit = \(\) => writable\(\) && !props\.readOnly && !!host\?\.saveSink && !compact\(\) && props\.placement !== "compare";\s*const canEdit = \(\) => mayEdit\(\) && !conflict\(\) && !held\(\);/);
  assert.match(sheets, /const chromeEdit = \(\) => props\.api\.mayEdit\(\) && !props\.compact;/);
  assert.match(sheets, /<Show when=\{chromeEdit\(\)\} fallback=\{readOnlyTools\(\)\}>/);
  assert.match(docs, /<Show when=\{chromeEdit\(\)\}>\{editTools\(\)\}<\/Show>/);
  assert.match(docs, /<Show when=\{!chromeEdit\(\) && props\.placement !== "compare" && !props\.strip\?\.viewOnlyWhy\?\.\(\)\}>\s*<span class="dlv-view-only">/);
  // P2-2 (UX-02): strip glyphs in the text's colour; a disabled tool at .52 (3:1 and more on Dark and Light).
  assert.match(surface, /\.dlv \[data-strip\] \.dlv-tool\.is-icon:not\(\.is-primary\)\{color:var\(--u-text\)\}/);
  for (const css of [surface, docCss, sheetCss, adapters, pdfCss]) assert.doesNotMatch(css, /:disabled[^{]*\{opacity:\.4/);
  // P2-3: Menus hands the keys to the column's first line, in and back out (FoldedMenus.tsx, for all three editors).
  assert.match(docs, /contentClass="pop upop dlv-menu dlv-docs-pop dlv-docs-drill"/);
  // P2-4: a phone's PDF: Edit in the top bar; editing, the editor's bars at the foot; an empty bottom bar is not drawn.
  assert.match(pdfBar, /when=\{host\?\.navMount\?\.\(\) \?\? null\}/);
  assert.match(pdfBar, /<StripHome foot=\{phone\(\)\}>[\s\S]{0,200}?<div class="pdfe-bar"[^>]*data-no-swipe-back=""/);
  assert.match(pdf, /<PdfEditToolbar ctl=\{edit\} view=\{phone\(\) \? undefined : pageTools\} \/>/);
  assert.match(surface, /\n\.dlv-bottom:empty\{display:none\}/);
  // M1/V4: a read-only Find beside Copy; on a phone it gives way first.
  assert.match(sheetCss, /\.dlv \[data-readonly-chrome="true"\] \[data-strip\] \.dlv-sheet-find\{margin-inline-start:0\}/);
  assert.match(sheetCss, /@container dlv \(max-width:479px\)\{\s*\.dlv \[data-strip\] \.dlv-sheet-find\{flex:1 1 120px;/);
  // A read-only revision says View only once: the disclosure only when it says why (then it stands for the token).
  assert.match(office, /<Show when=\{props\.placement !== "compare" && \(mayEdit\(\) \? items\(\)\.length > 0 : !!readOnlyWhy\(\)\)\}>/);
  for (const src of [sheets, docs]) assert.match(src, /!props\.strip\?\.viewOnlyWhy\?\.\(\)\}>\s*<span class="dlv-view-only">/);
  // M3: the Docs strip watched as Sheets' is.
  assert.match(docs, /createEffect\(\s*\(\) => toolRowEl\(\),\s*\(el\) => \(el \? watchScrollEnds\(el\) : undefined\),\s*\);/);
  // R2-2: a disabled glyph keeps the text's colour everywhere (3.5:1+ Light, 5:1+ Dark at .52).
  assert.match(surface, /:is\(\.dlv-tool,\.dla-tool\)\.is-icon:disabled:not\(\.is-primary\)\{color:var\(--u-text\)\}/);
  // R3-1: no UX-02 ink outranks the primary Save's own (its glyph never in its fill's colour).
  assert.doesNotMatch(surface, /\.is-icon(:disabled)?\{color:var\(--u-text\)\}/);
  // Docs' tools are off while editing is (a save, a conflict, held edits), as Sheets' `off()`.
  assert.match(docs, /const noTools = \(\) => !toolParagraph\(\) \|\| props\.api\.busy\(\) \|\| !props\.api\.canEdit\(\);/);
  // R2 minors: Add sheet and Docs' Insert and Format stay drawn (off) while a save is on its way.
  assert.match(sheets, /<Show when=\{chromeEdit\(\)\}>\s*<button type="button" class="dlv-tab dlv-tab-add"/);
  assert.match(docs, /<Show when=\{chromeEdit\(\)\}>\s*<Menu>\s*<MenuTrigger class="dlv-docs-menu">\{DOCS_WORDS\.insert\}/);
  // The keys' place is a tone inside the same face, never a ring to hold off it (design/no-focus-outline.css).
  assert.match(surface, /\n\.dlv :is\(\.dlv-tool,\.dla-tool\):focus-visible:not\(\.is-primary,\.dlv-sp-present-btn\):not\(\[aria-pressed=true\],\[aria-checked=true\]\):not\(\[aria-expanded=true\]\)\{background-color:var\(--dlv-over\);color:var\(--u-text\)\}/);
  // Windows' High Contrast alone keeps its ring, and so may place it: its blocks are taken out, each to its own brace.
  const HC = "@media (forced-colors:active)";
  let plain = surface;
  for (let at = plain.indexOf(`${HC}{`); at >= 0; at = plain.indexOf(`${HC}{`)) {
    let depth = 0, end = at + HC.length;
    do depth += plain[end] === "{" ? 1 : plain[end] === "}" ? -1 : 0;
    while (++end < plain.length && depth > 0);
    assert.equal(depth, 0, "a High Contrast block closes");
    plain = plain.slice(0, at) + plain.slice(end);
  }
  assert.doesNotMatch(plain, /:focus-visible\{outline-offset/);
});

// ---------------------------------------------------------------------------------------------------- in a page

const HUB = resolve(HERE, "../../../target/release/pill-hub");
const ready = existsSync(HUB) && !!process.env.CHROME;

test("measured on a desktop, an iPad on its side and upright, and a phone: the bar, Notes, the strip, read only, the PDF's bars", { skip: !ready && "needs target/release/pill-hub and CHROME", timeout: 900_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
  const P = await import("./minimal-chrome-probe.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    await new Promise((r) => setTimeout(r, 600));
    for (const d of P.DEVICES) {
      await P.device(app, d);
      const at = (what) => `${d.name} ${what}`;

      // The workbook's head (Rev 2), editable.
      await P.openFile(app, w, "xlsx");
      let m = await app.run(P.PROBE);
      console.log(`  ${at("xlsx")}: ${J(m)}`);
      assert.equal(m.coarse, d.touch, at("pointer"));
      assert.ok(m.bar.h <= (d.touch || d.mobile ? 51.5 : 45.5), at(`the bar is slim: ${m.bar.h}`));
      assert.equal(m.notes.fill, "rgba(0, 0, 0, 0)", at("Notes has no face at rest"));
      assert.ok(m.notes.radius >= 14, at(`Notes is a pill (rul_01MACWFTBZBF11Q0BDW97AMY11): ${m.notes.radius}`));
      if (d.touch) {
        assert.ok(m.notes.target.h >= 44 && m.notes.h <= 32.5, at(`Notes: a 44px target, a 32px face: ${J(m.notes)}`));
        assert.equal(m.notes.clip, "padding-box");
      }
      assert.equal(m.toolRow, false, at("no tool row stacked under the bar"));
      assert.deepEqual(m.square, [], at("every control with a face is a pill, none ringed"));
      assert.deepEqual(m.bleed, [], at("no fill outside its face"));
      assert.equal(m.strip.wrap, "nowrap", at("one strip"));
      assert.ok(m.strip.oneLine, at("its tools on one line"));
      // Every edit saves itself: no Save in the strip; Undo and Redo lead it (a phone's stand in its bar instead).
      assert.equal(m.strip.save, false, at("no Save in the strip"));
      assert.equal(m.strip.history, !d.mobile, at("Undo and Redo lead the strip, in a phone's bar instead"));
      assert.equal(m.strip.where, d.mobile ? "foot" : "head", at("where the strip stands"));
      // The surface's own width decides, and a finger: a sheet's menu bar over 1024px under a mouse only (Iter 1.6).
      assert.equal(m.menubar, !d.mobile && !d.touch && m.bar.w > 1024, at(`the menu bar only where there is room, never under a finger (${m.bar.w})`));
      if (d.touch && m.strip.tool) assert.ok(m.strip.tool.target.h >= 44 && m.strip.tool.h <= 32.5, at(`a strip tool: 44px target, 32px face: ${J(m.strip.tool)}`));
      assert.equal(m.formula?.readOnly, false, at("the head's formula bar is typed in"));
      assert.equal(m.overflowX, 0, at("the page never scrolls sideways"));

      // Its proposal (Rev 3), read only: the View-only strip, the formula bar, the tabs.
      await P.openProposed(app, w);
      m = await app.run(P.PROBE);
      console.log(`  ${at("xlsx proposed")}: ${J(m)}`);
      assert.ok(m.readOnly?.shown, at("the View-only strip is drawn"));
      assert.deepEqual(m.readOnly.viewOnly, ["View only"], at("said once, a token"));
      assert.ok(m.readOnly.view && m.readOnly.copy && m.readOnly.find, at(`View, Copy and Find: ${J(m.readOnly)}`));
      assert.deepEqual([m.formula?.shown, m.formula?.readOnly], [true, true], at("the formula bar stays, read only"));
      assert.ok(m.tabs >= 1, at("the sheet tabs stay"));
      assert.deepEqual(m.bleed, [], at("the selected tab's fill stays inside its face"));
      assert.ok(m.strip.oneLine, at("one line"));

      // The document, in Edit: Edit | Pages on the strip's line, never a second row.
      await P.openFile(app, w, "docx");
      m = await app.run(P.PROBE);
      console.log(`  ${at("docx")}: ${J(m)}`);
      assert.equal(m.toolRow, false, at("no tool row"));
      assert.ok(m.strip.oneLine, at("one line"));
      if (m.strip.viewSwitchTop !== null && m.strip.where === "head") assert.ok(Math.abs(m.strip.viewSwitchTop - m.strip.firstTop) <= 2, at("Edit | Pages on the strip's line"));
      assert.equal(m.strip.menus, d.mobile || d.touch || m.bar.w <= 1024, at(`Menus where the menu bar folds (${m.bar.w})`));
      assert.equal(m.menubar, !d.mobile && !d.touch && m.bar.w > 1024, at(`a document's menu bar over 1024px under a mouse only (${m.bar.w})`));
      assert.deepEqual(m.bleed, [], at("Edit | Pages and the strip keep their fills inside their faces"));
      const headRows = m.rows.filter((r) => r.cls !== "dlv-formula").length;
      assert.ok(headRows <= (d.mobile ? 0 : 2), at(`at most a menu bar and the strip over the page: ${J(m.rows)}`));
      assert.deepEqual(m.square, [], at("every control with a face is a pill, none ringed"));
      // P2-3: where the menu bar folds, Menus by the keys: Enter on a menu drills in and the keys land on its first line
      // (the way back); Enter there drills out and the keys are on the menu they came from.
      if (d.name === "ipad-port") {
        const key = async (k, code, vk) => {
          for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code, windowsVirtualKeyCode: vk, ...(k === "Enter" && type === "keyDown" ? { text: "\r" } : {}) });
          await new Promise((r) => setTimeout(r, 250));
        };
        const focused = `(() => { const a = document.activeElement; return a ? { cls: a.className, text: a.textContent.trim() } : null; })()`;
        await app.run(`(document.querySelector(${J(`${P.MAIN} .dlv-docs-menus`)}).focus(), true)`);
        await key("Enter", "Enter", 13);
        await app.until(`!!document.querySelector(".dlv-docs-drill .mi")`, 5_000);
        await app.run(`([...document.querySelectorAll(".dlv-docs-drill .mi")].find((x) => x.textContent.trim() === "File")?.focus(), true)`);
        await key("Enter", "Enter", 13);
        const inside = await app.run(focused);
        assert.ok(inside && /dlv-docs-back/.test(inside.cls) && inside.text === "File", at(`Enter on File: the keys on its first line, the way back (${J(inside)})`));
        await key("Enter", "Enter", 13);
        const back = await app.run(focused);
        assert.ok(back && /dlv-docs-sub/.test(back.cls) && back.text === "File", at(`back out: the keys on File again (${J(back)})`));
        await key("Escape", "Escape", 27);
      }

      // A PDF read: its view row's tools paint their whole box under a mouse; a phone draws Edit in its top bar and no
      // bottom bar for it.
      await P.openFile(app, w, "pdf");
      await app.until(`!!document.querySelector(${J(`${P.MAIN} .pdfe-toggle`)})`, 10_000);
      m = await app.run(P.PROBE);
      console.log(`  ${at("pdf view")}: ${J(m)}`);
      if (!d.touch) assert.ok(m.dlaFace && m.dlaFace.h >= 28 && m.dlaFace.clip !== "padding-box", at(`a view row's tool under a mouse: its whole box (${J(m.dlaFace)})`));
      if (d.touch && m.dlaFace) assert.ok(m.dlaFace.target.h >= 44 && m.dlaFace.h <= 32.5, at(`a view row's tool under a finger: 44px target, 32px face (${J(m.dlaFace)})`));
      assert.deepEqual(m.bleed, [], at("the view row keeps its fills inside its faces"));
      if (d.mobile) assert.ok(m.editInBar && !m.bottom?.shown, at(`a phone reading a PDF: Edit in the top bar, no bottom bar (${J(m.bottom)})`));

      // A PDF with its editor on and Text box chosen.
      await P.openPdfText(app, w);
      m = await app.run(P.PROBE);
      console.log(`  ${at("pdf edit")}: ${J(m)}`);
      // A phone keeps its view row at the top (its editor's bars are at the foot); elsewhere page and zoom ride the editor's bar.
      assert.equal(m.pdf.viewRow, d.mobile, at("the view's row steps aside, but on a phone"));
      assert.equal(m.pdf.zoomInBar, !d.mobile, at("page and zoom on the editor's bar, but on a phone"));
      assert.equal(m.toolRow, false, at("no tool row"));
      assert.ok(m.rows.length <= 2, at(`two bars at most over the page: ${J(m.rows)}`));
      assert.equal(m.pdf.hint, false, at("no hint in the bar"));
      assert.deepEqual(m.pdf.barWords, [], at("no words in the bar"));
      assert.deepEqual(m.bleed, [], at("the PDF's tools keep their fills inside their faces"));
      if (d.mobile) {
        assert.ok(m.editInBar && m.bottom?.pdfBar, at(`a phone: Edit in the top bar, the editor's bars at the foot (${J(m.bottom)})`));
      }
      assert.ok(m.pdf.size && !m.pdf.size.clipped, at(`the size never clips: ${J(m.pdf.size)}`));
      assert.ok(m.pdf.sizeFace <= 32, at(`the stepper is one 32px hairline: ${m.pdf.sizeFace}`));
      assert.deepEqual(m.square, [], at("every control with a face is a pill, none ringed"));
      // R2-1: with an edit made (it saves itself: no Save), every painted button in the editor's bars keeps a 32px face
      // under a finger: an iPad upright (Undo and Redo lead the editor's bar) and a phone (that bar at its foot).
      if (d.name === "ipad-port" || d.mobile) {
        await P.makePdfDirty(app);
        const dirty = await app.run(P.PROBE);
        console.log(`  ${at("pdf dirty")}: ${J(dirty.pdfBarFaces)}`);
        assert.ok(!dirty.pdfBarFaces.some((f) => /^Save/.test(f.label)), at(`no Save in the editor's bar (${J(dirty.pdfBarFaces)})`));
        for (const f of dirty.pdfBarFaces) assert.ok(f.h <= 32.5 && f.clip === "padding-box", at(`"${f.label}" paints a 32px face, never its 44px target (${J(f)})`));
        assert.deepEqual(dirty.bleed, [], at("no fill outside its face, dirty"));
      }
      // Leave the editor (its edits dropped), so the next device opens the PDF read and clean.
      await P.dropPdfEdits(app);
    }
    // Instant auto-save (#43660): a document edited on a phone (its strip at the foot) saves itself: no Save tool, no
    // Unsaved word or dot, and Undo stays live past the save.
    await P.openFile(app, w, "docx");
    const doc = await P.editDocAutosaved(app);
    console.log(`  phone docx after its own save: ${J(doc)}`);
    assert.equal(doc.saveTool, false, `no Save tool (${J(doc)})`);
    assert.equal(doc.word, "", `the bar says nothing once it saved itself (${J(doc)})`);
    assert.doesNotMatch(doc.cls ?? "", /is-error|is-conflict/);
  } finally {
    await app.close();
  }
});
