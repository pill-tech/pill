// The Office suite's menu bar is one bar. Sheets, Docs and Slides each load their own stylesheet (an editor's code and
// CSS are fetched when a file of its kind is first opened), so each writes the bar's rules itself: this holds the three
// to the letter in the source. It reads files only, so it runs with the unit tests; the same bar is measured to the
// pixel in Chrome by `office-menu-bars-browser.test.mjs`.
//
//   - A word: the interface's size, the surface's pill, a hand over it, 28px in a 30px row with no gap between
//     words; the first word's ink is 18px in, over the first tool's.
//   - At rest a word has no plate. A pointer resting on it tints it, and so does the keyboard (the app draws no focus
//     outline anywhere, design/no-focus-outline.css, so the tint is where the keyboard is). Its menu open, it is
//     pressed: the fill a pressed tool in the strip under it has, which a pointer on it does not lighten. The tints are the strip's own, mixed for
//     the panel the bar stands on (Docs' open word once took the bar's own colour and showed nothing).
//   - File's first word is `Download` in all three (every edit saves itself: no Save revision or Discard edits), and every menu parts its groups on a hairline (Docs' menus
//     had the separators and drew none).
//
//   - The menus open alike: at least 232px wide, a shortcut in the small face at its own spacing.
//   - The bar folds into the strip's Menus button at 1,024px of surface or less and under any finger (held where it was
//     made: canvas-focus-parity.test.mjs, sheets-parity.test.mjs, slides-iter2-1e.test.mjs), so no stylesheet sizes a
//     word for a finger or a narrow surface: those rules were never drawn. The button is one component for the three,
//     FoldedMenus.tsx: its menus drill in place one column at a time, the keys on the column's first line.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { BARS } from "./office-menu-bars-probe.mjs";

const read = (path) => readFileSync(new URL(`../src/deliverables/${path}`, import.meta.url), "utf8");

// The one bar, as each stylesheet writes it.
const WORD = "flex:none;display:inline-flex;align-items:center;min-height:28px;padding:0 10px;border:0;border-radius:var(--u-r-pill);background-color:transparent;color:var(--u-text);font:var(--u-t-ui);white-space:nowrap;cursor:pointer";
const OVER = "background-color:var(--dlv-over)";
const OPEN = "background-color:var(--dlv-on)";
const ON_PANEL = "--dlv-over:color-mix(in srgb,var(--u-text) 6%,var(--u-control));--dlv-on:color-mix(in srgb,var(--u-text) 12%,var(--u-control))";
const ON_PAPER = "--dlv-over:color-mix(in srgb,var(--u-text) 14%,var(--u-ground));--dlv-on:color-mix(in srgb,var(--u-text) 22%,var(--u-ground))";

/**
 * Every rule of a stylesheet, comments dropped: its selector, its declarations and the at-rules it is under ("" at the
 * top). A statement with no block (an `@import`) is no part of the rule after it.
 */
function rules(css) {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const out = [];
  const under = [];
  for (let i = 0, from = 0; i < text.length; i++) {
    if (text[i] === "}") {
      under.pop();
      from = i + 1;
    } else if (text[i] === "{") {
      const head = text.slice(from, i).split(";").pop().trim();
      if (head.startsWith("@")) {
        under.push(head);
        from = i + 1;
      } else {
        const end = text.indexOf("}", i);
        out.push({ at: under.join(" "), sel: head, body: text.slice(i + 1, end).trim().replace(/;$/, "") });
        i = end;
        from = end + 1;
      }
    }
  }
  return out;
}
/** A class in a selector, whole: `.dlv-docs-menu` is not in `.dlv-docs-menus` or `.dlv-docs-menubar`. */
const has = (sel, cls) => new RegExp(`${cls.replace(/[.\-]/g, "\\$&")}(?![\\w-])`).test(sel);

test("the three stylesheets write one bar: the same word, the same tint under a pointer and the keyboard, the same press", () => {
  for (const b of BARS) {
    const all = rules(read(b.css));
    const top = (sel, at = "") => {
      const found = all.filter((r) => r.sel === sel && r.at === at);
      assert.equal(found.length, 1, `${b.name}: one \`${sel}\` rule${at ? ` under ${at}` : ""} (${found.length})`);
      return found[0].body;
    };
    assert.equal(top(b.word), WORD, `${b.name}: a word`);
    assert.equal(top(`${b.word}:hover:not([aria-expanded=true])`, "@media (hover:hover)"), OVER, `${b.name}: a pointer resting on a word`);
    assert.equal(top(`${b.word}:focus-visible`), OVER, `${b.name}: the keyboard on a word`);
    assert.equal(top(`${b.word}[aria-expanded=true]`), OPEN, `${b.name}: a word with its menu open`);
    // Nothing else says how a word looks where a mouse is: only what folds or widens it for a narrow surface or a finger.
    const said = all.filter((r) => has(r.sel, b.word) && (r.at === "" || r.at === "@media (hover:hover)")).map((r) => r.sel);
    assert.deepEqual(said, [b.word, `${b.word}:hover:not([aria-expanded=true])`, `${b.word}:focus-visible`, `${b.word}[aria-expanded=true]`], `${b.name}: a word's rules, the press last so it outweighs the tint under it`);
    for (const r of all.filter((x) => has(x.sel, b.word))) assert.doesNotMatch(r.body, /(^|;)outline(-[a-z]+)?:/, `${b.name}: \`${r.sel}\` draws no focus outline (the app draws none)`);

    // The bar tints from the panel it stands on, as the strip under it does.
    const bar = b.rule.split(" ").pop();
    assert.equal(top(`.dlv ${bar}`), ON_PANEL, `${b.name}: the bar's tints on a panel`);
    assert.equal(top(`html[data-mode="paper"] .dlv ${bar}`), ON_PAPER, `${b.name}: the bar's tints on paper`);
    const row = top(b.rule).split(";");
    for (const d of ["display:flex", "align-items:center", "gap:0", "padding:2px 8px 0"]) assert.ok(row.includes(d), `${b.name}: the bar is ${d} (${row.join(";")})`);
    for (const d of row) assert.doesNotMatch(d, /^(min-height|height|box-sizing):/, `${b.name}: the bar is as tall as its words and its 2px above them (${d})`);
  }
  // The strip's own tints (deliverables.css, its on-panel list) are the ones each bar takes.
  const surface = rules(read("deliverables.css"));
  const strip = (lead) => surface.filter((r) => r.at === "" && r.sel.startsWith(lead) && has(r.sel, ".dlv-office-tools") && r.body.includes("--dlv-over:"));
  assert.ok(strip(".dlv :is(").some((r) => r.body.endsWith(ON_PANEL)), "the strip's tints on a panel");
  assert.ok(strip('html[data-mode="paper"] .dlv :is(').some((r) => r.body === ON_PAPER), "the strip's tints on paper");
});

test("the words in File and the hairline between a menu's groups are the suite's", () => {
  // Instant auto-save: no File › Save revision or Discard edits anywhere; Download leads File in all three.
  for (const f of ["office/DocumentEditor.tsx", "office/sheetEditorModel.ts", "office/PresentationEditor.tsx"]) {
    assert.doesNotMatch(read(f), /Save revision|"Discard edits"|label: "Discard edits"/, f);
  }
  assert.match(read("office/DocumentEditor.tsx"), /const fileItems = \(\) => \(\s*<>\s*\{\/\*[^*]*\*\/\}\s*<Show when=\{host\?\.download\}>\s*<MenuItem class="mi" onSelect=\{download\}>/, "Docs");
  assert.match(read("office/sheetEditorModel.ts"), /label: "File",\s*\/\/[^\n]*\n\s*items: \[\s*\{ id: "download", label: "Download" \},/, "Sheets");
  assert.match(read("office/PresentationEditor.tsx"), /const fileItems = \(\) => \(\s*<>\s*\{mi\("download", "Download"\)\}/, "Slides");
  const line = (b) => rules(read(b.css)).filter((r) => r.at === "" && r.sel === b.sep);
  const [, docs, slides] = BARS.map(line);
  assert.equal(docs.length, 1, "Docs draws its separators");
  assert.equal(docs[0].body, "height:1px;margin:4px 8px;background:var(--u-rule)");
  assert.equal(docs[0].body, slides[0]?.body, "as Slides draws them");
  assert.match(read("office/DocumentEditor.tsx"), /<MenuSeparator class="sep" \/>/, "the separators Docs' menus have");
});

test("the bar is never drawn under a finger or on a surface it folds on, so nothing sizes its words there", () => {
  const folds = (at) => /pointer:coarse|@container/.test(at);
  for (const b of BARS) {
    const all = rules(read(b.css));
    const bar = b.rule.split(" ").pop();
    for (const r of all.filter((x) => folds(x.at) && has(x.sel, b.word))) assert.fail(`${b.name}: \`${r.sel}\` under ${r.at} sizes a word that is folded away`);
    for (const r of all.filter((x) => folds(x.at) && has(x.sel, bar))) assert.equal(r.body, "display:none", `${b.name}: \`${r.sel}\` under ${r.at} only folds the bar`);
    // And it does fold there: under a finger, and at 1,024px of surface or less.
    for (const at of ["pointer:coarse", "max-width"]) assert.ok(all.some((x) => x.at.includes(at) && x.sel === b.rule && x.body === "display:none"), `${b.name}: folded (${at})`);
  }
  for (const r of rules(read("deliverables.css"))) for (const b of BARS) assert.ok(!has(r.sel, b.word), `deliverables.css: \`${r.sel}\` (a bar's word is its own stylesheet's)`);
});

test("the menus open alike: at least 232px, the tick and the words as far in in Sheets as in Docs, a shortcut at its own spacing", () => {
  const body = (css, sel) => {
    const found = rules(read(css)).filter((r) => r.at === "" && r.sel === sel);
    assert.equal(found.length, 1, `${css}: one \`${sel}\``);
    return found[0].body.split(";");
  };
  for (const [css, sel] of [["office/sheets-parity.css", ".dlv-mb-pop"], ["office/docs-parity.css", ".dlv-docs-pop"], ["office/slides-parity.css", ".dlv-sp-menu"]]) assert.ok(body(css, sel).includes("min-width:232px"), `${sel}: 232px`);
  // Sheets' lines: the tick 12px in (a menu line's own inset, as Docs' are), the words 8px past it.
  assert.ok(body("office/sheets-parity.css", ".dlv-mb-pop .dlv-mi").includes("padding-inline:12px"));
  assert.ok(body("office/sheets-parity.css", ".dlv-mi-label").includes("padding:6px 12px 2px 36px"), "a group's label over the words");
  // A shortcut is the small face, its figures one width, at the face's own spacing in all three (Slides' once .02em).
  const keys = [
    ["office/sheets-parity.css", ".dlv-mi-keys"],
    ["office/docs-parity.css", '.dlv-docs-pop :is([data-slot="menu-shortcut"],ui-menu-shortcut),.dlv-docs-hint'],
    ["office/slides-parity.css", ".dlv-sp-kbd"],
  ];
  for (const [css, sel] of keys) {
    const d = body(css, sel);
    assert.ok(d.includes("font:var(--u-t-small)") && d.includes("font-variant-numeric:tabular-nums"), `${sel}: the small face, figures one width`);
    assert.ok(!d.some((x) => x.startsWith("letter-spacing:")), `${sel}: no spacing of its own`);
  }
});

test("one Menus button for the three: FoldedMenus drills in place, each editor draws only its own lines", () => {
  const folded = read("office/FoldedMenus.tsx");
  assert.match(folded, /const \[drill, setDrill\] = createSignal<string \| null>\(null, \{ ownedWrite: true \}\);/);
  assert.match(folded, /value=\{`menu:\$\{m\.id\}`\} closeOnSelect=\{false\} onSelect=\{\(\) => openDrill\(m\.id\)\}/, "a menu's line drills in, the menu kept open");
  assert.match(folded, /value="menu-back" closeOnSelect=\{false\} onSelect=\{\(\) => openDrill\(null\)\}/, "the way back");
  assert.match(folded, /if \(!o\) setDrill\(null\);/, "closed, it opens on the list again");
  // The keys go to the first line of this button's own column (another file may be open on the page).
  assert.match(folded, /<MenuContent class=\{props\.contentClass\} data-drill=\{mark\}/);
  assert.match(folded, /document\.querySelector\(`\[data-drill="\$\{mark\}"\]`\)\?\.querySelector\("\.mi:not\(\[data-disabled\],\[aria-disabled=true\]\)"\)/);
  // The list's lines are the button's own: an editor's action handler never hears them.
  assert.match(folded, /if \(!isFoldedLine\(value\)\) props\.onAction\?\.\(value\);/);
  const editors = { Sheets: "office/SpreadsheetEditor.tsx", Docs: "office/DocumentEditor.tsx", Slides: "office/PresentationEditor.tsx" };
  for (const b of BARS) {
    const src = read(editors[b.name]);
    assert.equal(src.split("<FoldedMenus").length - 1, 1, `${b.name}: one Menus button`);
    assert.match(src, new RegExp(`triggerClass="dlv-tool is-icon ${b.menus.slice(1)}"`), `${b.name}: its button is the one its stylesheet folds the bar into`);
    assert.match(src, /import \{ FoldedMenus \} from "\.\/FoldedMenus";/);
    assert.doesNotMatch(src, /\b(openDrill|setDrill)\b/, `${b.name}: no drill of its own`);
  }
});
