// A paragraph's edit box sets its words as they are drawn (itm_01MABTGFQNYQR5X5GNFK708RG9). The page's base face is
// Georgia and the box took `font: inherit`, so opening a Calibri 11pt paragraph snapped its words into Georgia 15px,
// and back on blur. `paragraphEditStyle` gives the box the paragraph's own font and size as custom properties the
// stylesheet reads, and its weight and slant only where all of it has them.
//
// This holds the helper and the stylesheet to the rule; what Chrome really draws is measured by
// `docs-edit-box-font-browser.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { loadMany } from "./ts.mjs";

const [D] = await loadMany(["deliverables/office/docModel"]);
const { paragraphEditStyle, bodySizePt, editBoxStyleSizePt } = D;

const CALIBRI = '"Calibri", Carlito, sans-serif';
const CALIBRI_CSS = '"Calibri","Carlito",sans-serif';
const ARIAL_CSS = '"Arial",sans-serif';
const run = (text, s = {}, extra = {}) => ({ t: "text", text, s, ...extra });
const para = (...runs) => ({ t: "p", runs });

test("the first drawn words give the box its font and size", () => {
  const out = paragraphEditStyle(para(run("Hello ", { font: CALIBRI, sz: 11 }), run("world", { font: "Arial", sz: 20 })));
  assert.deepEqual(out, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
});

test("most of the characters set the box, never a shorter lead-in word (Review 1 P2-1)", () => {
  // A bold 14pt code-face lead-in, then the paragraph's Calibri 11pt body.
  const lead = paragraphEditStyle(para(run("Note:", { font: "Courier New", sz: 14, b: true }), run(" the rest of this paragraph is Calibri.", { font: CALIBRI, sz: 11 })));
  assert.deepEqual(lead, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
  // An emoji run first, in its own face.
  const emoji = paragraphEditStyle(para(run("🎉", { font: "Segoe UI Emoji", sz: 11 }), run(" Launch went well.", { font: CALIBRI, sz: 11 })));
  assert.equal(emoji["--dlv-edit-font"], CALIBRI_CSS);
  // Font and size each by their own count: the larger run is the most characters' size, the other face the most's font.
  const apart = paragraphEditStyle(para(run("abcdef", { font: "Arial" }), run("ab", { font: CALIBRI, sz: 20 }), run("abcd", { font: CALIBRI, sz: 20 }), run("abc", { sz: 11 })));
  assert.deepEqual(apart, { "--dlv-edit-font": ARIAL_CSS, "--dlv-edit-size": "20pt" });
  // Runs of one look add up across the paragraph.
  const split = paragraphEditStyle(para(run("aaaa", { font: "Arial", sz: 9 }), run("bbb", { font: CALIBRI, sz: 11 }), run("ccc", { font: CALIBRI, sz: 11 })));
  assert.deepEqual(split, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
});

test("among equal counts the first seen sets the box", () => {
  const tie = paragraphEditStyle(para(run("abc", { font: "Arial", sz: 12 }), run("xyz", { font: CALIBRI, sz: 11 })));
  assert.deepEqual(tie, { "--dlv-edit-font": ARIAL_CSS, "--dlv-edit-size": "12pt" });
  const tie2 = paragraphEditStyle(para(run("xyz", { font: CALIBRI, sz: 11 }), run("abc", { font: "Arial", sz: 12 })));
  assert.deepEqual(tie2, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
});

test("a tracked deletion's characters never count", () => {
  const out = paragraphEditStyle(para(run("a long deleted run in another face", { font: "Arial", sz: 20 }, { tc: { k: "del" } }), run("kept", { font: CALIBRI, sz: 11 })));
  assert.deepEqual(out, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
});

test("a run with no words still gives them when no worded run does (an empty paragraph)", () => {
  const out = paragraphEditStyle(para(run("", { font: "Arial", sz: 14 })));
  assert.deepEqual(out, { "--dlv-edit-font": ARIAL_CSS, "--dlv-edit-size": "14pt" });
});

test("a worded run wins over an empty one before it", () => {
  const out = paragraphEditStyle(para(run("", { font: "Arial", sz: 14 }), run("words", { font: CALIBRI, sz: 11 })));
  assert.deepEqual(out, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
});

test("each of font and size is the first run that names it", () => {
  const out = paragraphEditStyle(para(run("a", { sz: 12 }), run("b", { font: CALIBRI })));
  assert.deepEqual(out, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "12pt" });
});

test("a tracked deletion is never what the box is set in", () => {
  const out = paragraphEditStyle(para(run("gone", { font: "Courier New", sz: 30 }, { tc: { k: "del" } }), run("kept", { font: CALIBRI, sz: 11 })));
  assert.deepEqual(out, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
  // A tracked insertion is the document's text.
  const ins = paragraphEditStyle(para(run("new", { font: "Arial", sz: 9 }, { tc: { k: "ins" } })));
  assert.deepEqual(ins, { "--dlv-edit-font": ARIAL_CSS, "--dlv-edit-size": "9pt" });
});

test("runs that are not text are passed over", () => {
  const out = paragraphEditStyle({ t: "p", runs: [{ t: "tab", s: { font: "Arial", sz: 30 } }, run("x", { font: CALIBRI, sz: 11 })] });
  assert.deepEqual(out, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
});

test("its own run formats stand in before the engine has drawn it", () => {
  const own = { runs: [{ start: 0, end: 3, format: { bold: true } }, { start: 3, end: 9, format: { font_family: "Calibri", size_pt: 13 } }] };
  assert.deepEqual(paragraphEditStyle(null, own, ARIAL_CSS), { "--dlv-edit-font": '"Calibri",sans-serif', "--dlv-edit-size": "13pt" });
  // The engine's runs win over its own where they name one.
  assert.deepEqual(paragraphEditStyle(para(run("w", { font: "Arial", sz: 10 })), own), { "--dlv-edit-font": ARIAL_CSS, "--dlv-edit-size": "10pt" });
  // Its own fills in only what the engine's runs leave out.
  assert.deepEqual(paragraphEditStyle(para(run("w", { sz: 10 })), own), { "--dlv-edit-font": '"Calibri",sans-serif', "--dlv-edit-size": "10pt" });
});

test("its own run formats count by their characters too", () => {
  const own = { runs: [{ start: 0, end: 2, format: { font_family: "Arial", size_pt: 18 } }, { start: 2, end: 30, format: { font_family: "Calibri", size_pt: 11 } }] };
  assert.deepEqual(paragraphEditStyle(null, own), { "--dlv-edit-font": '"Calibri",sans-serif', "--dlv-edit-size": "11pt" });
  const tie = { runs: [{ start: 0, end: 4, format: { size_pt: 12 } }, { start: 4, end: 8, format: { size_pt: 14 } }] };
  assert.deepEqual(paragraphEditStyle(null, tie), { "--dlv-edit-size": "12pt" });
});

test("an empty or new paragraph takes the body size too; one the engine sizes keeps its own (Review 1 Minor #3)", () => {
  assert.deepEqual(paragraphEditStyle(para(), null, CALIBRI_CSS, 11), { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
  assert.deepEqual(paragraphEditStyle(null, null, CALIBRI_CSS, 11), { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
  assert.deepEqual(paragraphEditStyle(para(run("w", { sz: 20 })), null, CALIBRI_CSS, 11)["--dlv-edit-size"], "20pt");
  // A heading passes none: its style's size holds.
  assert.deepEqual(paragraphEditStyle(para(), null, CALIBRI_CSS, undefined), { "--dlv-edit-font": CALIBRI_CSS });
  // A body size the engine would not write is never taken.
  assert.deepEqual(paragraphEditStyle(para(), null, "", 5000), {});
  assert.deepEqual(paragraphEditStyle(para(), null, "", Number.NaN), {});
});

test("bodySizePt: the size most of the paragraphs' characters are drawn at", () => {
  const p = (sz, text) => ({ t: "p", runs: [run(text, { sz })] });
  assert.equal(bodySizePt([p(20, "Title"), p(11, "a much longer body paragraph"), p(11, "more"), { t: "tbl" }]), 11);
  assert.equal(bodySizePt([p(12, "abc"), p(14, "xyz")]), 12);
  assert.equal(bodySizePt([{ t: "p", runs: [run("gone and long", { sz: 30 }, { tc: { k: "del" } }), run("kept", { sz: 10 })] }]), 10);
  assert.equal(bodySizePt([p(0, "bad"), p(5000, "worse")]), null);
  assert.equal(bodySizePt([]), null);
});

test("else the document's body font, and no size (the paragraph's own heading or base size holds)", () => {
  assert.deepEqual(paragraphEditStyle(para(), null, CALIBRI_CSS), { "--dlv-edit-font": CALIBRI_CSS });
  assert.deepEqual(paragraphEditStyle(null, undefined, CALIBRI_CSS), { "--dlv-edit-font": CALIBRI_CSS });
  assert.deepEqual(paragraphEditStyle(para(run("w", {})), { runs: [] }, CALIBRI_CSS), { "--dlv-edit-font": CALIBRI_CSS });
});

test("nothing at all: an empty look, the stylesheet's fallback", () => {
  assert.deepEqual(paragraphEditStyle(null), {});
  assert.deepEqual(paragraphEditStyle(undefined, null, ""), {});
  assert.deepEqual(paragraphEditStyle(para()), {});
});

test("a font or size the engine would not draw is never taken", () => {
  const bad = paragraphEditStyle(para(run("a", { font: "a;b}", sz: 0 }), run("b", { font: "x\"); color:red", sz: 5000 }), run("c", { sz: Number.NaN })), null, CALIBRI_CSS);
  assert.deepEqual(bad, { "--dlv-edit-font": CALIBRI_CSS });
  const own = { runs: [{ start: 0, end: 1, format: { font_family: "evil;}", size_pt: -3 } }, { start: 1, end: 2, format: { size_pt: 2000 } }] };
  assert.deepEqual(paragraphEditStyle(null, own), {});
});

test("bold and italic only where all of it is", () => {
  const allBold = paragraphEditStyle(para(run("All ", { b: true, font: CALIBRI, sz: 11 }), run("bold", { b: true })));
  assert.equal(allBold["font-weight"], "700");
  assert.equal(allBold["font-style"], undefined);
  const leadIn = paragraphEditStyle(para(run("Note:", { b: true, i: true, font: CALIBRI, sz: 11 }), run(" the rest", { font: CALIBRI, sz: 11 })));
  assert.equal(leadIn["font-weight"], undefined);
  assert.equal(leadIn["font-style"], undefined);
  const allItalic = paragraphEditStyle(para(run("so", { i: true }), run(" much", { i: true, b: true })));
  assert.deepEqual(allItalic, { "font-style": "italic" });
  // A deleted run's weight does not count against the rest.
  const delMixed = paragraphEditStyle(para(run("plain", {}, { tc: { k: "del" } }), run("bold", { b: true })));
  assert.equal(delMixed["font-weight"], "700");
});

test("never a colour, a highlight or a height", () => {
  const out = paragraphEditStyle(para(run("x", { color: "FF0000", hl: "FFFF00", shd: "00FF00", b: true, i: true, u: "single", font: CALIBRI, sz: 11 })), null, ARIAL_CSS);
  assert.deepEqual(Object.keys(out).sort(), ["--dlv-edit-font", "--dlv-edit-size", "font-style", "font-weight"]);
  for (const v of Object.values(out)) assert.equal(typeof v, "string");
});

// ------------------------------------------------------------------------------------------------ the stylesheet & view

const read = (path) => readFileSync(new URL(`../src/deliverables/office/${path}`, import.meta.url), "utf8");
const css = read("css/document.css").replace(/\/\*[\s\S]*?\*\//g, "");

test("the box reads the paragraph's font and size after `font: inherit`, falling back to the paragraph's", () => {
  const m = /(^|\})\s*\.dlv-office-edit\{([^}]*)\}/.exec(css);
  assert.ok(m, ".dlv-office-edit rule");
  const body = m[2];
  const at = (s) => body.indexOf(s);
  assert.ok(at("font:inherit") >= 0);
  assert.ok(at("font-family:var(--dlv-edit-font,inherit)") > at("font:inherit"), "font-family after the shorthand");
  assert.ok(at("font-size:var(--dlv-edit-size,inherit)") > at("font:inherit"), "font-size after the shorthand");
  // No floor of its own (Review 1 P2-2): 1.6em of a 20pt line stood taller than the line drawn.
  assert.match(body, /(^|;)min-height:0(;|$)/);
  assert.doesNotMatch(body, /min-height:1\.6em/);
  assert.match(css, /\.dlv-office-doc \.dlv-para\{min-height:1\.6em/, "the paragraph keeps its own floor");
});

test("under a finger the box keeps the size its words are drawn at: no 16px floor", () => {
  const coarse = [...css.matchAll(/@media \(pointer:coarse\)\{([\s\S]*?)\n\}/g)].map((m) => m[1]).join("\n");
  assert.doesNotMatch(coarse, /\.dlv-office-(?:cell-)?edit\{[^}]*(?:font|min-height)/, "neither the paragraph's box nor a cell's grows under a finger");
  // A field under 16px brings iOS's zoom on focus only where the page may zoom: it may not.
  assert.match(readFileSync(new URL("../index.html", import.meta.url), "utf8"), /<meta name="viewport" content="[^"]*maximum-scale=1[,"]/);
  assert.doesNotMatch(coarse, /\.dlv-office-edit\{[^}]*font-family/, "the paragraph's font is kept under a finger");
});

test("the box's line is the paragraph's own at least, at its own spacing", () => {
  const src = read("DocumentEditor.tsx");
  // A small font's line never shorter than the page's (11pt on a phone's 16px): read off the paragraph as drawn.
  assert.match(src, /const line = parseFloat\(getComputedStyle\(drawn\)\.lineHeight\);\s*if \(line > parseFloat\(getComputedStyle\(ta\)\.lineHeight\)\) ta\.style\.lineHeight = `\$\{line\}px`;/);
  assert.match(/\.dlv-office-edit\{([^}]*)\}/.exec(css)?.[1] ?? "", /line-height:inherit;/);
});

test("the view gives the box its look as an object, and grows it again when that look changes", () => {
  const view = read("DocumentEditor.tsx");
  assert.match(
    view,
    /const editStyle = \(b: DocBlock\) =>\s*paragraphEditStyle\(shownOf\(\)\.get\(b\.block_index\), ownFormat\(b\), bodyFont\(\), editBoxStyleSizePt\(facts\(\) \?\? null, b\.style_id, !!headingLevel\(b\.style_id \?\? undefined\), bodySize\(\)\)\)/,
  );
  assert.match(view, /const bodySize = createMemo\(\(\) => bodySizePt\(engineBlocks\(\)\)\)/);
  assert.match(view, /class="dlv-office-edit"[\s\S]{0,200}style=\{editStyle\(b\)\}/);
  assert.match(view, /JSON\.stringify\(editStyle\(b\)\)[\s\S]{0,300}grow\(editor\)/);
});

// Step 5 Review 2 residual notes on itm_01MABTGFQNYQR5X5GNFK708RG9 (itm_01MAEAFRMBW0B2AYGA8F3V4NTB).

test("an interleaved tie goes to the value seen first, every run added up first (note 1)", () => {
  // A2, B5, A3: A and B both reach 5; A was seen first. A running maximum gave B (it reached 5 first).
  const out = paragraphEditStyle(para(run("aa", { font: "Arial", sz: 12 }), run("bbbbb", { font: CALIBRI, sz: 11 }), run("aaa", { font: "Arial", sz: 12 })));
  assert.deepEqual(out, { "--dlv-edit-font": ARIAL_CSS, "--dlv-edit-size": "12pt" });
  // B first: B wins the same tie.
  const flip = paragraphEditStyle(para(run("bbbbb", { font: CALIBRI, sz: 11 }), run("aa", { font: "Arial", sz: 12 }), run("aaa", { font: "Arial", sz: 12 })));
  assert.deepEqual(flip, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
  // bodySizePt reads the same way.
  const p = (sz, text) => ({ t: "p", runs: [run(text, { sz })] });
  assert.equal(bodySizePt([p(12, "aa"), p(14, "bbbbb"), p(12, "aaa")]), 12);
});

test("runs left at their style's default count: a minority explicit run never sets the box (note 2)", () => {
  // Most characters unresolved (no font, no size of their own), a short explicit run: the style's (body) look.
  const out = paragraphEditStyle(para(run("Note:", { font: "Courier New", sz: 14 }), run(" the rest of this paragraph is the style's.")), null, CALIBRI_CSS, 11);
  assert.deepEqual(out, { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "11pt" });
  // A heading passes no size: its CSS holds, never the minority run's 14pt.
  assert.deepEqual(paragraphEditStyle(para(run("ab", { sz: 14 }), run("the heading's own words")), null, "", undefined), {});
  // The explicit run the most characters have still wins over fewer unresolved ones, and on a tie.
  assert.deepEqual(paragraphEditStyle(para(run("most of the words", { font: "Arial", sz: 9 }), run("few")), null, CALIBRI_CSS, 11), { "--dlv-edit-font": ARIAL_CSS, "--dlv-edit-size": "9pt" });
  assert.deepEqual(paragraphEditStyle(para(run("abc", { font: "Arial", sz: 9 }), run("xyz")), null, CALIBRI_CSS, 11), { "--dlv-edit-font": ARIAL_CSS, "--dlv-edit-size": "9pt" });
  // None resolved at all: as before, the paragraph's own run formats, then the body's.
  const own = { runs: [{ start: 0, end: 5, format: { font_family: "Calibri", size_pt: 13 } }] };
  assert.deepEqual(paragraphEditStyle(para(run("words")), own, ARIAL_CSS, 11), { "--dlv-edit-font": '"Calibri",sans-serif', "--dlv-edit-size": "13pt" });
});

test("an empty Quote or Caption takes its style's size; an empty heading keeps the size drawn (note 3)", () => {
  const styles = new Map([
    ["Normal", { id: "Normal", name: "normal", sizePt: 11, color: null, basedOn: null }],
    ["Heading1", { id: "Heading1", name: "heading 1", sizePt: 16, color: null, basedOn: "Normal" }],
    ["Quote", { id: "Quote", name: "quote", sizePt: null, color: null, basedOn: "Normal" }],
    ["Caption", { id: "Caption", name: "caption", sizePt: 9, color: null, basedOn: "Normal" }],
  ]);
  const facts = { styles, defaultStyle: "Normal", defaultSizePt: 10 };
  // An empty Heading 1: no size, so the box keeps the `.is-h1` size the page draws it at (the browser test measures
  // the box against the drawn paragraph), never its style's 16pt nor the body's.
  assert.equal(editBoxStyleSizePt(facts, "Heading1", true, 12), undefined);
  assert.deepEqual(paragraphEditStyle(para(), null, CALIBRI_CSS, editBoxStyleSizePt(facts, "Heading1", true, 12)), { "--dlv-edit-font": CALIBRI_CSS });
  // An empty Caption: its style's 9pt, never the body's 12pt.
  assert.deepEqual(paragraphEditStyle(para(), null, CALIBRI_CSS, editBoxStyleSizePt(facts, "Caption", false, 12)), { "--dlv-edit-font": CALIBRI_CSS, "--dlv-edit-size": "9pt" });
  // Quote and Caption: their style's size (Quote's from Normal, its base), never the body's.
  assert.equal(editBoxStyleSizePt(facts, "Quote", false, 12), 11);
  assert.equal(editBoxStyleSizePt(facts, "Caption", false, 12), 9);
  // Body text: the document's body size, as drawn.
  assert.equal(editBoxStyleSizePt(facts, "Normal", false, 12), 12);
  assert.equal(editBoxStyleSizePt(facts, null, false, 12), 12);
  // The styles part could not be read (`styles` null, Review 1 M1): no style's size is known, so a List Paragraph or a
  // Quote takes the body size, never Word's 10pt `defaultSizePt`.
  const unread = { styles: null, defaultStyle: "Normal", defaultSizePt: 10 };
  assert.equal(editBoxStyleSizePt(unread, "ListParagraph", false, 12), 12);
  assert.equal(editBoxStyleSizePt(unread, "Quote", false, 12), 12);
  assert.equal(editBoxStyleSizePt(unread, "Heading1", true, 12), undefined);
  // Styles not read yet: a heading none (its CSS holds), anything else the body size.
  assert.equal(editBoxStyleSizePt(null, "Heading1", true, 12), undefined);
  assert.equal(editBoxStyleSizePt(null, "Quote", false, 12), 12);
});

test("a bare click into words still selected opens the box where it landed (note 4)", () => {
  const view = read("DocumentEditor.tsx");
  assert.match(view, /onMouseDown=\{onDocMouseDown\} onMouseUp=\{onDocMouseUp\}/);
  // The press notes the selection it found, a plain left press only (never a double click or Shift-extend).
  assert.match(view, /const onDocMouseDown = \(ev: MouseEvent\) => \{\s*pressOn = [^\n]*\n\s*pressInSel = null;\s*cellPressed = null;\s*\/\/ [^\n]*\n\s*leaving = [^\n]*\n(?:\s*\/\/ [^\n]*\n)+\s*if \(ev\.button === 0\) \{\s*presses\+\+;\s*pendingSel = null;\s*pressAt = [^\n]*\n\s*\}\s*if \(ev\.button !== 0 \|\| ev\.detail > 1 \|\| ev\.shiftKey\) return;/);
  // A drag or a new selection is never taken for a click: the pointer stayed within 3px and the selection is the same.
  assert.match(view, /Math\.abs\(ev\.clientX - press\.x\) > 3 \|\| Math\.abs\(ev\.clientY - press\.y\) > 3/);
  assert.match(view, /s\.anchorNode === press\.anchor && s\.anchorOffset === press\.anchorOffset && s\.focusNode === press\.focus && s\.focusOffset === press\.focusOffset/);
  // Drawn again under a press held still, the page moves the selection's ends: it is the same selection all the same.
  assert.match(view, /> 3\) return false;\s*if \(redrawn\) return true;\s*return s\.anchorNode === press\.anchor/);
  // The selection goes to a caret at the click before the mouseup reads it, so the plain-click path opens the box.
  const up = view.slice(view.indexOf("const onDocMouseUp = "));
  const collapse = up.indexOf("pressed!.collapse(at.node, at.offset)");
  assert.ok(collapse > 0 && collapse < up.indexOf("if (s && s.rangeCount > 0 && !s.isCollapsed)"), "collapsed before the selection path");
  // The press is always read (never outliving its mouseup), and the caret is never placed on what keeps its own clicks
  // (Review 1 P2-1): the same guard the rest of the mouseup keeps.
  assert.match(up, /const into = clickedIntoSelection\(ev, pressed, redrawn\);\s*if \(editable\(\) && into && !target\?\.closest\?\.\(OWN_CLICKS\)\)/);
  assert.match(up, /if \(!target \|\| target\.closest\(OWN_CLICKS\)\) return;/);
  assert.match(view, /const OWN_CLICKS = "textarea, input, button, \.dlv-marker, \.dlv-doc-table, \.dlv-doc-picwrap";/);
});
