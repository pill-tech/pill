// Track 1C (Docs / Word parity): the document editor drawn the way Google Docs and Word are. With no page: the file's
// own styles and lists read from its parts in one pass (a real zip: deflated, stored, UTF-16, any case; what cannot be
// read is unknown, never absent), sizes and colours, the size steps, the word count, the word at a caret, what Clear
// formatting sends, and the shortcuts on QWERTY, QWERTZ, AZERTY, Dvorak and Cyrillic layouts, never AltGr, ⌘ on a Mac
// and Ctrl elsewhere; and the view read as source: edit-first paper (never on a card), the six menus (Save, Download
// and Find the surface's own), the toolbar's direct icons all run as their keys do, the ruler on the page's own
// geometry, Pages sharp at a zoom, a status bar with the count, and the input-method guard first.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { crc32, deflateRawSync } from "node:zlib";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { saidAtOnce } from "./said-late.mjs";

const [M] = await loadMany(["deliverables/office/docModel"]);

const HERE = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(HERE, "../src/deliverables/office");
const raw = (name) => saidAtOnce(asEnglish(readFileSync(resolve(OFFICE, name), "utf8"), { tr: "" }));
const code = (name) =>
  raw(name)
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

/** A zip of `entries` ({ name: text }), each deflated unless `stored` names it: what a `.docx` is. */
function zipOf(entries, stored = []) {
  const locals = [];
  const central = [];
  let at = 0;
  for (const [name, text] of Object.entries(entries)) {
    const data = Buffer.isBuffer(text) ? text : Buffer.from(text, "utf8");
    const store = stored.includes(name);
    const body = store ? data : deflateRawSync(data);
    const n = Buffer.from(name, "utf8");
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(20, 4);
    head.writeUInt16LE(store ? 0 : 8, 8);
    head.writeUInt32LE(crc32(data), 14);
    head.writeUInt32LE(body.length, 18);
    head.writeUInt32LE(data.length, 22);
    head.writeUInt16LE(n.length, 26);
    const cd = Buffer.alloc(46);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(20, 4);
    cd.writeUInt16LE(20, 6);
    cd.writeUInt16LE(store ? 0 : 8, 10);
    cd.writeUInt32LE(crc32(data), 16);
    cd.writeUInt32LE(body.length, 20);
    cd.writeUInt32LE(data.length, 24);
    cd.writeUInt16LE(n.length, 28);
    cd.writeUInt32LE(at, 42);
    locals.push(head, n, body);
    central.push(cd, n);
    at += 30 + n.length + body.length;
  }
  const cdBuf = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(Object.keys(entries).length, 8);
  end.writeUInt16LE(Object.keys(entries).length, 10);
  end.writeUInt32LE(cdBuf.length, 12);
  end.writeUInt32LE(at, 16);
  return new Uint8Array(Buffer.concat([...locals, cdBuf, end]));
}

const zipOfBytes = (entries) => zipOf(entries);

const W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
const STYLES = `<?xml version="1.0"?><w:styles ${W}>
<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:rPr><w:color w:val="17365D"/><w:sz w:val="52"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="berschrift1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="berschrift1"/><w:rPr><w:color w:val="auto"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Loop"><w:name w:val="Loop"/><w:basedOn w:val="Loop"/></w:style>
<w:style w:type="character" w:styleId="Strong"><w:name w:val="Strong"/></w:style>
</w:styles>`;
const NUMBERING = `<?xml version="1.0"?><w:numbering ${W}>
<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="2"><w:lvl w:ilvl="0"><w:numFmt w:val="none"/></w:lvl></w:abstractNum>
<w:num w:numId="7"><w:abstractNumId w:val="1"/></w:num>
<w:num w:numId="3"><w:abstractNumId w:val="0"/></w:num>
<w:num w:numId="2"><w:abstractNumId w:val="2"/></w:num>
<w:num w:numId="5"><w:abstractNumId w:val="1"/></w:num>
</w:numbering>`;

test("the file's lists: the first bulleted and the first numbered numId, by their top level's format", () => {
  assert.deepEqual(M.parseNumberingXml(NUMBERING), { bullet: 5, number: 3 }, "lowest numId of each kind; a `none` list is neither");
  assert.deepEqual(M.parseNumberingXml(""), { bullet: null, number: null });
  // Another prefix than `w:` reads the same.
  assert.deepEqual(M.parseNumberingXml(NUMBERING.replaceAll("w:", "x:").replace(`xmlns:x=`, "xmlns:x=")), { bullet: 5, number: 3 });
});

test("the file's styles: ids found by name in another language, sizes and colours through `basedOn`, never looping", () => {
  const { styles, defaultStyle, defaultSizePt } = M.parseStylesXml(STYLES);
  assert.equal(defaultSizePt, 11);
  assert.equal(defaultStyle, "Normal");
  assert.equal(styles.has("Strong"), false, "character styles are not paragraph styles");
  const facts = { styles, defaultStyle, defaultSizePt, lists: { bullet: null, number: null } };
  const ids = M.styleIds(facts);
  assert.equal(ids.normal, "Normal");
  assert.equal(ids.title, "Title");
  assert.equal(ids.subtitle, null, "a style the file does not define is offered as unavailable (the engine would refuse it)");
  assert.equal(ids.h1, "berschrift1", "found by its name, `heading 1`");
  assert.equal(ids.h2, "Heading2");
  assert.equal(ids.h3, null);
  assert.equal(M.styleSizePt(facts, "Title"), 26);
  assert.equal(M.styleSizePt(facts, "Heading2"), 16, "inherited from heading 1");
  assert.equal(M.styleSizePt(facts, "Normal"), 11);
  assert.equal(M.styleSizePt(facts, null), 11);
  assert.equal(M.styleSizePt(facts, "Loop"), 11, "a style based on itself ends the walk");
  assert.equal(M.styleSizePt(null, "Title"), null);
  assert.equal(M.styleColor(facts, "Title"), "17365D");
  assert.equal(M.styleColor(facts, "Heading2"), "000000", "`auto` is no colour: black");
  assert.equal(M.styleColor(null, "Title"), "000000");
  // Before the file is read, Word's own ids, all offered; where its styles could not be read, the same.
  assert.deepEqual(M.styleIds(null), { normal: "Normal", title: "Title", subtitle: "Subtitle", h1: "Heading1", h2: "Heading2", h3: "Heading3" });
  assert.equal(M.styleIds({ ...facts, styles: null }).subtitle, "Subtitle", "unreadable styles hold nothing back");
  // A localized default paragraph style (`w:default="1"`) is Normal text, and what a paragraph with no style takes.
  const de = M.parseStylesXml(`<w:styles ${W}><w:style w:type="paragraph" w:default="1" w:styleId="Standard"><w:name w:val="Standard"/><w:rPr><w:sz w:val="24"/></w:rPr></w:style></w:styles>`);
  assert.equal(de.defaultStyle, "Standard");
  const deFacts = { ...de, lists: null };
  assert.equal(M.styleIds(deFacts).normal, "Standard");
  assert.equal(M.styleSizePt(deFacts, null), 12);
  // The style box's words: Docs' own.
  assert.equal(M.docsStyleLabel(null, facts), "Normal text");
  assert.equal(M.docsStyleLabel("Normal", facts), "Normal text");
  assert.equal(M.docsStyleLabel("berschrift1", facts), "Heading 1");
  assert.equal(M.docsStyleLabel("Heading3", null), "Heading 3");
  assert.equal(M.docsStyleLabel("Loop", facts), "Loop", "another style: the file's own name for it");
});

test("the parts are read in one pass: a part of tags that never close costs its length, not its length squared", () => {
  // P2-10: 16k self-closing styles and the same count of unclosed `<` (each with no `>`), ~1 MiB.
  const many = `<w:styles ${W}>${'<w:style w:type="paragraph" w:styleId="S"/>'.repeat(16_000)}</w:styles>`;
  const broken = `<w:styles ${W}>${"<w:style w:type=paragraph ".repeat(40_000)}`;
  for (const [name, xml] of [["self-closing", many], ["never closed", broken]]) {
    const t0 = performance.now();
    M.parseStylesXml(xml);
    M.parseNumberingXml(xml);
    const ms = performance.now() - t0;
    assert.ok(ms < 400, `${name}: ${Math.round(ms)} ms for ${xml.length} chars`);
  }
  // R2-P2-1: a long name with no `>` after it (a well-formed comment can hold one) is read once, not once per letter.
  const longName = `<w:styles ${W}><!-- <${"a".repeat(80_000)}< --></w:styles>`;
  const t0 = performance.now();
  M.parseStylesXml(longName);
  M.parseNumberingXml(longName);
  const ms = performance.now() - t0;
  assert.ok(ms < 50, `an 80k-letter unclosed name: ${Math.round(ms)} ms`);
  // The same tags as before on a normal part: names, attributes, empty tags and closing tags.
  assert.equal(M.parseStylesXml(`<w:styles ${W}><w:style w:type="paragraph" w:styleId="A"/><w:style w:type="paragraph" w:styleId="B"><w:name w:val="b"/></w:style ></w:styles>`).styles.get("B").name, "b");
});

test("a zip's UTF-16 parts read as their words by their byte-order mark, little and big end, stored or deflated, the mark dropped", async () => {
  const text = `<?xml version="1.0" encoding="UTF-16"?><w:t>Café — 日本語 🎉</w:t>`;
  const le = Buffer.from(`\uFEFF${text}`, "utf16le");
  const be = Buffer.from(le).swap16();
  const got = await M.zipTexts(zipOf({ "word/le.xml": le, "word/be.xml": be, "word/stored.xml": be, "word/utf8.xml": text }, ["word/stored.xml"]), ["word/le.xml", "word/be.xml", "word/stored.xml", "word/utf8.xml"]);
  for (const name of ["word/le.xml", "word/be.xml", "word/stored.xml", "word/utf8.xml"]) assert.equal(got.texts.get(name), text, name);
  assert.equal(got.unreadable.size, 0);
});

test("a .docx's facts come from its zip: deflated, stored, UTF-16 and any-case parts read; what cannot be read is not called absent", async () => {
  const docx = zipOf({ "[Content_Types].xml": "<Types/>", "word/document.xml": "<w:document/>", "word/styles.xml": STYLES, "word/numbering.xml": NUMBERING }, ["word/numbering.xml"]);
  const f = await M.docxFacts(docx);
  assert.ok(f);
  assert.equal(f.defaultSizePt, 11);
  assert.deepEqual(f.lists, { bullet: 5, number: 3 });
  assert.equal(M.styleIds(f).h1, "berschrift1");
  // OPC names are matched case aside; a UTF-16 part (byte-order mark) reads too.
  const utf16 = Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(NUMBERING, "utf16le")]);
  const odd = await M.docxFacts(zipOfBytes({ "Word/Styles.XML": Buffer.from(STYLES), "word/numbering.xml": utf16 }));
  assert.equal(M.styleIds(odd).title, "Title");
  assert.deepEqual(odd.lists, { bullet: 5, number: 3 });
  // A file with neither part: Word's defaults, and no lists (the engine would refuse one).
  const bare = await M.docxFacts(zipOf({ "word/document.xml": "<w:document/>" }));
  assert.ok(bare, "a zip with neither part still answers");
  assert.deepEqual(bare.lists, { bullet: null, number: null });
  assert.equal(bare.defaultSizePt, 10);
  assert.equal(bare.styles.size, 0);
  assert.equal(await M.docxFacts(new TextEncoder().encode("not a zip at all")), null);
  // Bounded: a part bigger than allowed once inflated is unreadable, never absent.
  const big = await M.zipTexts(zipOf({ "word/styles.xml": "x".repeat(5000) }), ["word/styles.xml"], 1000);
  assert.equal(big.texts.size, 0);
  assert.deepEqual([...big.unreadable], ["word/styles.xml"]);
  // ZIP64 sizes, or a part that will not inflate: unknown (null), so nothing is held back for want of it.
  const zip64 = zipOf({ "word/styles.xml": STYLES, "word/numbering.xml": NUMBERING });
  const cdAt = zip64.length - 22 - (46 + "word/styles.xml".length) - (46 + "word/numbering.xml".length);
  Buffer.from(zip64.buffer).writeUInt32LE(0xffffffff, cdAt + 24);
  const f64 = await M.docxFacts(zip64);
  assert.equal(f64.styles, null, "unreadable styles are unknown");
  assert.deepEqual(f64.lists, { bullet: 5, number: 3 });
  // A part whose own header is broken (a damaged download): unknown, never "the file defines no style".
  const corrupt = zipOf({ "word/document.xml": "<w:document/>", "word/styles.xml": STYLES });
  const at = Buffer.from(corrupt.buffer).indexOf("word/styles.xml") - 30;
  Buffer.from(corrupt.buffer).writeUInt32LE(0, at);
  const fc = await M.docxFacts(corrupt);
  assert.equal(fc.styles, null, "a part that cannot be read is unknown");
  // A truncated file (its central directory cut off) is not a zip this reader takes.
  assert.equal(await M.docxFacts(docx.slice(0, docx.length - 30)), null);
  // M-g: a directory that cannot be followed to its end (ZIP64's count placeholder, or one that says more entries than
  // it holds) is unknown (null), never "the file defines no style".
  const placeholder = zipOf({ "word/styles.xml": STYLES });
  Buffer.from(placeholder.buffer).writeUInt16LE(0xffff, placeholder.length - 22 + 10);
  assert.equal(await M.docxFacts(placeholder), null);
  const short = zipOf({ "word/styles.xml": STYLES });
  Buffer.from(short.buffer).writeUInt16LE(5, short.length - 22 + 10);
  assert.equal(await M.docxFacts(short), null);
  // The same parts again (an edit to the text): read once.
  assert.equal(await M.docxFacts(docx), await M.docxFacts(docx), "the facts are kept for the same parts");
});

test("run sizes: drawn in points when the engine gives a size it writes; a selection's size and colour, or none when mixed", () => {
  assert.equal(M.runCss({ sz: 14 }), "font-size:14pt");
  assert.equal(M.runCss({ b: true, sz: 10.5, color: "FF0000" }), "font-weight:700;color:#FF0000;font-size:10.5pt");
  for (const bad of [0, -1, 2000, Number.NaN, "12"]) assert.equal(M.runCss({ sz: bad }), "", String(bad));
  const b = { t: "p", runs: [{ t: "text", text: "Big", s: { sz: 18, color: "FF0000" } }, { t: "text", text: " small", s: { sz: 11, color: "#ff0000" } }] };
  assert.deepEqual(M.selectionLook(b, 0, 3), { sizePt: 18, color: "FF0000", mixedSize: false });
  assert.deepEqual(M.selectionLook(b, 1, 6), { sizePt: null, color: "FF0000", mixedSize: true });
  assert.deepEqual(M.selectionLook({ t: "p", runs: [{ t: "text", text: "plain", s: {} }] }, 0, 0), { sizePt: null, color: null, mixedSize: false }, "inherited: the style says");
  assert.deepEqual(M.selectionLook(null, 0, 0), { sizePt: null, color: null, mixedSize: false });
});

test("Docs' size box: one point a step, halves rounded, kept from 1 to 400; typed sizes checked; the usual sizes offered", () => {
  assert.equal(M.stepFontSize(11, 1), 12);
  assert.equal(M.stepFontSize(11, -1), 10);
  assert.equal(M.stepFontSize(10.5, 1), 11);
  assert.equal(M.stepFontSize(10.5, -1), 10);
  assert.equal(M.stepFontSize(1, -1), 1);
  assert.equal(M.stepFontSize(400, 1), 400);
  assert.equal(M.stepFontSize(Number.NaN, 1), 12, "an unknown size steps from 11");
  assert.equal(M.parseFontSize("14"), 14);
  assert.equal(M.parseFontSize(" 10.5 pt"), 10.5);
  assert.equal(M.parseFontSize("10,5"), 10.5);
  for (const bad of ["", "0", "401", "abc", "-3", "1e2"]) assert.equal(M.parseFontSize(bad), null, bad);
  assert.deepEqual(M.FONT_SIZES.slice(0, 6), [8, 9, 10, 11, 12, 14]);
  assert.ok(M.FONT_SIZES.includes(72));
  for (const c of M.TEXT_COLORS) assert.match(c.hex, /^[0-9A-F]{6}$/, c.name);
  assert.equal(M.TEXT_COLORS[0].hex, "000000");
});

test("word count: words as Docs counts them, characters with and without spaces, a table's cells, headings and tables", () => {
  assert.equal(M.countWords("Revenue grew 18% on the quarter."), 6);
  assert.equal(M.countWords("don't stop"), 2);
  assert.equal(M.countWords("   "), 0);
  const s = M.wordStats([
    { block_index: 0, kind: "paragraph", style_id: "Title", text: "Board letter" },
    { block_index: 1, kind: "paragraph", style_id: "Heading1", text: "Where we stand" },
    { block_index: 2, kind: "paragraph", style_id: null, text: "Revenue grew 18%." },
    { block_index: 3, kind: "paragraph", style_id: null, text: "" },
    { block_index: 4, kind: "table", style_id: null, text: "Region\tSpend\nGulf\t12" },
    { block_index: 5, kind: "section", style_id: null, text: "ignored" },
  ]);
  assert.equal(s.words, 2 + 3 + 3 + 4);
  assert.equal(s.paragraphs, 3, "an empty paragraph is not one");
  assert.equal(s.headings, 2, "Title and Heading 1");
  assert.equal(s.tables, 1);
  assert.equal(s.characters, "Board letter".length + "Where we stand".length + "Revenue grew 18%.".length + "RegionSpendGulf12".length);
  assert.equal(s.charactersNoSpaces, "Boardletter".length + "Wherewestand".length + "Revenuegrew18%.".length + "RegionSpendGulf12".length);
  assert.equal(M.countWord(12345), "12,345");
});

test("a caret formats the word it is in, as Word does; between words, nothing; Clear formatting sends only what the words carry", () => {
  const text = "Revenue grew 18% on the quarter.";
  assert.deepEqual(M.wordAt(text, 9), { from: 8, to: 12 }, "inside: grew");
  assert.deepEqual(M.wordAt(text, 8), { from: 8, to: 12 }, "at its start");
  assert.deepEqual(M.wordAt(text, 12), { from: 8, to: 12 }, "at its end");
  assert.deepEqual(M.wordAt(text, 0), { from: 0, to: 7 });
  assert.equal(M.wordAt("a  b", 2), null, "between two spaces: nothing");
  assert.equal(M.wordAt("", 0), null);
  const b = { t: "p", runs: [{ t: "text", text: "Bold", s: { b: true, sz: 20, color: "FF0000" } }, { t: "text", text: " plain", s: {} }, { t: "text", text: " under", s: { u: "single", i: true } }] };
  assert.deepEqual(M.clearFormat(b, 0, 4), { bold: false }, "size and colour left to the style");
  assert.deepEqual(M.clearFormat(b, 0, 0), { bold: false, underline: false, italic: false });
  assert.equal(M.clearFormat(b, 4, 10), null, "plain words: nothing to send");
  assert.equal(M.clearFormat(null, 0, 0), null);
});

test("the shortcuts Docs and Word share: the letter typed on any layout, ⌘ on a Mac and Ctrl elsewhere, never AltGr", () => {
  const mac = (key, mods = {}, code) => M.docsShortcut({ key, code, metaKey: true, ...mods }, true);
  const win = (key, mods = {}, code) => M.docsShortcut({ key, code, ctrlKey: true, ...mods }, false);
  assert.equal(mac("b", {}, "KeyB"), "bold");
  assert.equal(win("B", {}, "KeyB"), "bold");
  assert.equal(mac("i"), "italic");
  assert.equal(mac("u"), "underline");
  assert.equal(mac("X", { shiftKey: true }, "KeyX"), "strike");
  assert.equal(mac("L", { shiftKey: true }, "KeyL"), "align-left");
  assert.equal(mac("E", { shiftKey: true }, "KeyE"), "align-center");
  assert.equal(mac("R", { shiftKey: true }, "KeyR"), "align-right");
  assert.equal(win("J", { shiftKey: true }, "KeyJ"), "align-justify");
  assert.equal(mac("&", { shiftKey: true }, "Digit7"), "list-number");
  assert.equal(win("*", { shiftKey: true }, "Digit8"), "list-bullet");
  assert.equal(win("/", { shiftKey: true }, "Digit7"), "list-number", "German Shift+7 types /: the place says");
  assert.equal(mac("\\", {}, "Backslash"), "clear");
  assert.equal(mac("z", {}, "KeyZ"), "undo");
  assert.equal(mac("Z", { shiftKey: true }, "KeyZ"), "redo");
  assert.equal(win("y", {}, "KeyY"), "redo");
  assert.equal(mac(">", { shiftKey: true }, "Period"), "size-up");
  assert.equal(win(":", { shiftKey: true }, "Period"), "size-up", "German Shift+. types :");
  assert.equal(mac("<", { shiftKey: true }, "Comma"), "size-down");
  assert.equal(mac("C", { shiftKey: true }, "KeyC"), "word-count");
  // P1-1: the letter typed, not the key's place. German/Swiss QWERTZ swaps Z and Y; AZERTY swaps A/Q and Z/W; Dvorak
  // puts C on I's place and X on B's.
  assert.equal(mac("z", {}, "KeyY"), "undo", "QWERTZ ⌘Z undoes");
  assert.equal(mac("y", {}, "KeyZ"), "redo", "QWERTZ ⌘Y redoes");
  assert.equal(win("z", {}, "KeyW"), "undo", "AZERTY Ctrl+Z undoes");
  assert.equal(mac("c", {}, "KeyI"), null, "Dvorak ⌘C copies, never italic");
  assert.equal(mac("x", {}, "KeyB"), null, "Dvorak ⌘X cuts, never bold");
  // A layout that types no Latin letter is read from the key's place.
  assert.equal(win("и", {}, "KeyB"), "bold", "Russian Ctrl+И (B's place)");
  assert.equal(mac("я", {}, "KeyZ"), "undo");
  // Headings: ⌘⌥ on a Mac by the place (⌥ changes the character); Ctrl+Alt elsewhere only by the digit itself.
  assert.equal(mac("º", { altKey: true }, "Digit0"), "style-normal");
  assert.equal(mac("¡", { altKey: true }, "Digit1"), "style-h1");
  assert.equal(win("2", { altKey: true }, "Digit2"), "style-h2");
  assert.equal(win("3", { altKey: true }, "Numpad3"), "style-h3");
  assert.equal(win("4", { altKey: true }, "Digit4"), null);
  // P1-2: AltGr (Windows says Ctrl+Alt) types characters, never styles: `@` on Spanish AltGr+2, `#` AltGr+3, `}` AltGr+0.
  assert.equal(win("@", { altKey: true, altGraph: true }, "Digit2"), null);
  assert.equal(win("#", { altKey: true }, "Digit3"), null, "no AltGraph state: the character typed is not the digit");
  assert.equal(win("}", { altKey: true }, "Digit0"), null);
  assert.equal(win("b", { altGraph: true }, "KeyB"), null);
  // P2-2: the command key is the platform's own. On a Mac, Ctrl+B and Ctrl+F move the caret; elsewhere ⊞ is not Ctrl.
  assert.equal(M.docsShortcut({ key: "b", code: "KeyB", ctrlKey: true }, true), null, "Mac Ctrl+B is caret back");
  assert.equal(M.docsShortcut({ key: "f", code: "KeyF", ctrlKey: true }, true), null);
  assert.equal(M.docsShortcut({ key: "b", code: "KeyB", metaKey: true }, false), null);
  assert.equal(M.docsShortcut({ key: "b", code: "KeyB", metaKey: true, ctrlKey: true }, true), null);
  // Never without the command key; never ⌘S (the surface saves), ⌘F (the surface finds), ⌘A, ⌘C, ⌘V, ⌘P.
  for (const plain of ["b", "z"]) assert.equal(M.docsShortcut({ key: plain }, true), null);
  for (const own of ["s", "f", "a", "c", "v", "p"]) assert.equal(mac(own, {}, `Key${own.toUpperCase()}`), null, own);
  assert.equal(mac("B", { altKey: true, shiftKey: true }, "KeyB"), null);
  // Tips say the keys as the platform writes them.
  assert.equal(M.keyTip("Bold", "mod+b", true), "Bold (⌘B)");
  assert.equal(M.keyTip("Bold", "mod+b", false), "Bold (Ctrl+B)");
  assert.equal(M.keyTip("Strikethrough", "mod+shift+x", true), "Strikethrough (⌘⇧X)");
  assert.equal(M.keyTip("Clear formatting", "mod+\\", false), "Clear formatting (Ctrl+\\)");
  assert.deepEqual(M.ZOOMS.map(M.zoomWord), ["50%", "75%", "90%", "100%", "125%", "150%", "200%"]);
});

test("edit-first paper: a writable document opens in Edit on the paper, Pages (Print preview) a press away and kept", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /createSignal<"flow" \| "pages">\("flow"/, "Edit is where a document opens");
  assert.match(src, /data-docs=\{props\.compact \? undefined : "paper"\}/, "a card is never the paper editor");
  assert.match(src, /import "\.\/docs-parity\.css";/);
  // P2-9: a card keeps the plain page it had: no sheet around it, no ruler, no letter margins.
  assert.match(src, /<Show when=\{!props\.compact\} fallback=\{page\(\)\}>\s*<div class="dlv-docs-sheet">\s*<Show when=\{rulerOn\(\)\}>\{ruler\(\)\}<\/Show>\s*\{page\(\)\}/);
  assert.match(src, /const page = \(\) => \(\s*<article ref=\{\(el\) => \(article = el\)\} class="dlv-paper dlv-doc dlv-office-doc"/);
  // V1: on opening the tools act on the first paragraph that can be edited, and no edit box (no phone keyboard) opens.
  assert.match(src, /blocks\(\)\.find\(\(b\) => b\.kind === "paragraph" && !lockedAt\(b\.block_index\)\)\?\.block_index \?\? null[\s\S]{0,200}if \(first !== null && untrack\(current\) === null\) setCurrent\(first\);/);
  // Print preview: the toolbar's Pages (its tip says so) and View's own item, both to the same view.
  assert.match(src, /title=\{DOCS_WORDS\.printPreview\} aria-pressed=\{pagesOn\(\) \? "true" : "false"\} onClick=\{\(\) => void showPages\(\)\}/);
  assert.match(src, /<MenuRadioGroup value=\{pagesOn\(\) \? "pages" : "flow"\} onValueChange=\{\(v: string\) => \(v === "pages" \? void showPages\(\) : showFlow\(\)\)\}>/);
  assert.match(src, /printPreview: "Print preview"/);
  assert.match(src, /zoom=\{zoom\} \/>/, "Pages takes View › Zoom");
  // M13: Compare's panes are pages to read side by side: no menu bar or status bar of their own.
  // Iter 1.5: a phone draws no menu bar (its strip is at the foot, Menus drills into the same menus).
  assert.match(src, /<Show when=\{!props\.compact && props\.placement !== "compare" && !phone\(\)\}>\{menubar\(\)\}<\/Show>/);
  assert.match(src, /<Show when=\{!props\.compact && props\.placement !== "compare"\}>\{statusBar\(\)\}<\/Show>/);
  const pages = code("PaginatedDocView.tsx");
  assert.match(pages, /zoom\?: Accessor<number>;/);
  // P2-8: the DPI follows the width shown, above 100% too; a zoom during a paint paints it again once that one ends.
  assert.match(pages, /const fit = natural > 0 && shownPx > 0 \? shownPx \/ natural : 1;\s*return clampDpi\(96 \* ratio \* fit, page\);/);
  assert.match(pages, /c\.renderPage\(item\.index, shownDpi\(item\.size, shown,/);
  assert.doesNotMatch(pages, /pageDpi\(/);
  assert.match(pages, /if \(painting\.has\(c\)\) \{\s*again\.add\(c\);/);
  assert.match(pages, /if \(again\.delete\(canvas\) && alive && !item\.gone\) \{\s*delete canvas\.dataset\.painted;/);
  const css = raw("docs-parity.css");
  // A letter page with one-inch margins, zoomed, with ground on both sides at every width (V3).
  assert.match(css, /\.dlv-office-docwrap\[data-docs\]\{--dlv-docs-pad:96px;--dlv-docs-pad-b:96px;--dlv-docs-page:min\(816px, calc\(100% - 32px\)\)\}/);
  assert.match(css, /\.dlv-office-docwrap\[data-docs\] \.dlv-office-doc\{[^}]*width:var\(--dlv-docs-page\);[^}]*min-height:1056px;[^}]*padding:var\(--dlv-docs-pad-b\) var\(--dlv-docs-pad\);[^}]*zoom:var\(--dlv-docs-zoom,1\)/);
  assert.match(css, /\.dlv-office-docwrap\[data-docs\] \.dlv-docs-sheet\{[^}]*align-items:center;align-items:safe center;/, "M5: a fallback before `safe`");
  assert.doesNotMatch(css, /(^|\})\.dlv-docs-sheet\{/m, "the sheet's rules are the paper editor's only");
  // P2-7: the ruler's track is the page's width, margins and zoom; the sticky band is never zoomed; ticks never stretch.
  assert.match(css, /\.dlv-docs-ruler-track\{[^}]*width:var\(--dlv-docs-page\);[^}]*zoom:var\(--dlv-docs-zoom,1\)\}/);
  assert.doesNotMatch(css.match(/\.dlv-docs-ruler\{[^}]*\}/)[0], /zoom/);
  assert.match(css, /\.dlv-docs-ruler-margin\{[^}]*width:var\(--dlv-docs-pad\);/);
  assert.match(css, /@container \(max-width: 899px\)\{\s*\.dlv-office-docwrap\[data-docs\]\{--dlv-docs-pad:64px;--dlv-docs-pad-b:72px\}/);
  assert.doesNotMatch(src, /preserveAspectRatio="none"/);
  assert.match(src, /<svg class="dlv-docs-ruler-ticks" width="816" height="16" viewBox="0 0 816 16">/);
  assert.match(css, /\.dlv-office-docwrap\[data-docs\] \.dlv-pages-page\{width:min\(100%, calc\(var\(--dlv-page-w, 816px\) \* var\(--dlv-docs-zoom, 1\)\)\)\}/);
  // M6: no hard-coded chrome colour.
  assert.doesNotMatch(css, /#3A6DB8|#1A73E8/i);
});

test("the menu bar: File, Edit, View, Insert, Format, Tools, each with Docs' items and keys; the surface keeps Download and Find (every edit saves itself)", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /import \{ Menubar \} from "@ui-sdk\/solid\/menubar";/);
  assert.match(src, /<Menubar class="dlv-docs-menubar" aria-label=\{DOCS_WORDS\.menubar\} data-scroll-x/);
  const order = ["file", "edit", "view", "insert", "format", "tools"].map((w) => src.indexOf(`{DOCS_WORDS.${w}}</MenuTrigger>`));
  assert.ok(order.every((i) => i > 0), "six menus");
  assert.deepEqual([...order].sort((a, b) => a - b), order, "in Docs' order");
  for (const [shortcut, what] of [
    ["mod+z", "undoRedo(false)"],
    ["mod+shift+z", "undoRedo(true)"],
    ["mod+a", "selectAll"],
    ["mod+f", "openFind"],
    ["mod+b", 'act("bold")'],
    ["mod+i", 'act("italic")'],
    ["mod+u", 'act("underline")'],
    ["mod+shift+x", 'act("strike")'],
    ["mod+shift+.", 'act("size-up")'],
    ["mod+shift+,", 'act("size-down")'],
    ["mod+shift+8", 'act("list-bullet")'],
    ["mod+shift+7", 'act("list-number")'],
    ["mod+shift+c", "setWordCountOpen(true)"],
  ]) {
    const at = src.indexOf(`shortcut="${shortcut}"`);
    assert.ok(at > 0, `${shortcut} shown on its item`);
    assert.ok(src.slice(at, at + 260).includes(what), `${shortcut} runs ${what}`);
  }
  assert.match(src, /shortcut=\{withKeys \? \(\{ normal: "mod\+alt\+0", h1: "mod\+alt\+1", h2: "mod\+alt\+2", h3: "mod\+alt\+3" \}/);
  assert.match(src, /shortcut=\{`mod\+shift\+\$\{\{ left: "l", center: "e", right: "r", justify: "j" \}\[a\.id\]\}`\}/);
  // Every edit saves itself: no Save revision or Discard edits in File (the surface's Cmd/Ctrl+S saves at once).
  for (const gone of ['save: "Save revision"', 'discard: "Discard edits"', 'shortcut="mod+s"']) assert.ok(!src.includes(gone), gone);
  for (const words of ['download: "Download"', 'selectAll: "Select all"', 'find: "Find in file"', 'outline: "Show outline"', 'ruler: "Show ruler"', 'paragraphBelow: "Paragraph below"', 'styles: "Paragraph styles"', 'lists: "Bullets & numbering"', 'clear: "Clear formatting"', 'wordCount: "Word count"']) assert.ok(src.includes(words), words);
  // Insert and Format only where the document can be edited.
  // Iter 1.5 R2: drawn while the file may be edited here, a save on its way included (its items are off then, never gone).
  assert.match(src, /<Show when=\{chromeEdit\(\)\}>\s*<Menu>\s*<MenuTrigger class="dlv-docs-menu">\{DOCS_WORDS\.insert\}/);
  // Instant auto-save: File has no Save or Discard (a conflict's own notice discards); Download is the surface's own
  // (the saved revision, through the host), never local bytes.
  assert.doesNotMatch(src, /onSelect=\{save\}|new KeyboardEvent\("keydown", \{ key: "s"|confirmDiscard\(/);
  assert.match(src, /const download = \(\) => void host\?\.download\?\.\(\);/);
  assert.match(src, /<Show when=\{host\?\.download\}>\s*<MenuItem class="mi" onSelect=\{download\}>/);
  assert.match(src, /<Show when=\{host\?\.download\}>\s*<Menu>\s*<MenuTrigger class="dlv-docs-menu">\{DOCS_WORDS\.file\}/, "M-d: never an empty File menu");
  assert.doesNotMatch(src, /saveFileData|new Blob\(/, "no Download of its own");
  // P1-3: one Find, the surface's: Edit › Find presses its key on the editor, and the editor draws no Find of its own.
  assert.match(src, /wrap\?\.dispatchEvent\(new KeyboardEvent\("keydown", \{ key: "f", code: "KeyF", metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true \}\)\);/);
  assert.doesNotMatch(src, /dlv-docs-find|CSS\.highlights|findMatches|role="search"/);
  assert.doesNotMatch(raw("docs-parity.css"), /dlv-docs-find|::highlight/);
  // Every menu and popover the editor opens is the layer's (no grey flash under a tap).
  const opened = [...src.matchAll(/<(?:MenuContent|MenuSubContent|PopoverContent)\s+class=(?:"([^"]*)"|\{[^}]*\})/g)];
  assert.ok(opened.length >= 12, `${opened.length} menus and popovers`);
  for (const m of opened) assert.match(m[1] ?? m[0], /dlv-menu|dlv-cap-pop/, m[0]);
});

test("the toolbar: Docs' order, every tool through the same path as its key, alignments and lists never behind a dropdown", () => {
  const src = code("DocumentEditor.tsx");
  const tools = src.slice(src.indexOf("const editTools = () => ("), src.indexOf("const ruler = () => ("));
  const at = (s) => {
    const i = tools.indexOf(s);
    assert.ok(i >= 0, s);
    return i;
  };
  const seq = [
    'class="dlv-tool dlv-office-style"',
    "label={DOCS_WORDS.sizeDown}",
    'class="dlv-tool dlv-docs-sizebox"',
    "label={DOCS_WORDS.sizeUp}",
    'aria-label="Bold"',
    'aria-label="Italic"',
    'aria-label="Underline"',
    'aria-label="Strikethrough"',
    "aria-label={DOCS_WORDS.color}",
    '<ToolGroup label="Align" class="dlv-docs-align">',
    "aria-label={DOCS_WORDS.bulleted}",
    "label={DOCS_WORDS.numbered}",
    "aria-label={DOCS_WORDS.clear}",
  ].map(at);
  assert.deepEqual([...seq].sort((a, b) => a - b), seq, "style | size | B I U S colour | align | lists, clear");
  assert.doesNotMatch(src, /dlv-office-align-menu/);
  assert.match(tools, /<For each=\{ALIGNMENTS\}>\s*\{\(a\) => \(\s*<IconTool icon=\{a\.icon\} label=\{a\.label\} pressed=\{toolAlign\(\) === a\.id\}/);
  // Iter 2C: font, highlight, line spacing and Insert › Table open a menu too (seven in all); alignments and lists never.
  assert.equal((tools.match(/<MenuTrigger/g) ?? []).length, 7, "style, font, size, colour, highlight, line spacing and table open a menu");
  // P2-4: every tool runs as its key does (`act`/`keep`), so the words stay selected for the next tool.
  for (const k of ["bold", "italic", "underline", "strike"]) assert.ok(tools.includes(`onPressedChange={() => void act("${k}")}`), k);
  for (const a of ['onClick={() => void act("size-down")}', 'onClick={() => void act("size-up")}', "onSelect={() => void keep(() => setSize(pt))}", "onSelect={() => void keep(() => setColor(c.hex))}", 'onClick={() => void act("clear")}', 'onClick={() => void act("list-bullet")}', 'onClick={() => void act("list-number")}', "onClick={() => void act(`align-${a.id}`)}"]) assert.ok(tools.includes(a), a);
  assert.doesNotMatch(tools, /void format\(|void runFormat\(|void stepSize\(|void setSize\(|void setColor\(|void clearFormatting\(/);
  // A tool pressed while words are being typed keeps the box (and its selection) until it has read them.
  assert.match(src, /onMouseDown=\{\(e\) => \{[\s\S]{0,200}if \(editNow && \(e\.target as Element\)\.closest\("button"\)\) e\.preventDefault\(\);/);
  // Selected words stay selected once the engine has drawn them again (a few frames, not one).
  assert.match(src, /if \(!applySel\(r\) && tries\+\+ < 6\) requestAnimationFrame\(put\);/);
  // P2-3: the tools read the box's own selection; a caret formats the word it is in; a paragraph merely clicked, nothing.
  assert.match(src, /const s = e && e\.block === b\.block_index \? boxSel\(\) : sel\(\);/);
  assert.match(src, /const words = lo === hi \? wordAt\(b\.text, lo\) : \{ from: lo, to: hi \};\s*if \(!words\) return null;/);
  assert.match(src, /const origin = captured \?\? sel\(\);[\s\S]{0,80}if \(!origin\) \{\s*props\.api\.say\(DOCS_WORDS\.selectFirst\);/);
  for (const ev of ["onSelect", "onKeyUp", "onMouseUp"]) assert.ok(src.includes(`${ev}={(e) => trackBox(e.currentTarget)}`), ev);
  // M-f: while typing, the caret's word is read in the words typed.
  assert.match(src, /wordAt\(e && e\.block === b\.block_index \? draft\(\) : b\.text, s\.from\)/);
  // R2-P2-2: a caret between words returns before the box is closed; any tool from a caret reopens the box there.
  const rf = src.slice(src.indexOf("async function runFormat("));
  const early = rf.indexOf("if (origin.from === origin.to && !wordAt(editNow?.block === origin.block ? draftNow : (blockAt(origin.block)?.text ?? \"\"), origin.from)) return null;");
  assert.ok(early > 0 && early < rf.indexOf("await behindWords();"), "no word at the caret: nothing is committed, the box stays");
  assert.match(src, /if \(box && box\.from === box\.to\) \{\s*if \(!editNow\) startEdit\(box\.block, box\.from, true\);\s*\} else if \(r && typeof r === "object" && r\.to > r\.from\) reselect\(r, since\);/);
  assert.match(src, /const since = presses;\s*const ran = run\(\);\s*toolRun = ran;\s*const r = await ran;\s*captured = null;\s*if \(presses !== since\) return;/, "a press made while the tool ran keeps its box");
  // R2-P2-3: the words formatted are selected again each time the engine draws the paragraph anew, for a while.
  assert.match(src, /export const RESELECT_MS = 2000;/);
  assert.match(src, /createEffect\(\s*\(\) => \(\{ page: blocks\(\), drawn: engineBlocks\(\) \}\),\s*\(\) => \{\s*const held = pendingSel;[\s\S]{0,260}requestAnimationFrame\(\(\) => \{\s*if \(pendingSel === held\) applySel\(held\.r\);/);
  assert.match(src, /const onDocMouseUp = \(ev: MouseEvent\) => \{\s*captured = null;\s*pendingSel = null;/, "a new selection of the person's own ends it");
  assert.match(src, /if \(ev\.button === 0\) \{\s*presses\+\+;\s*pendingSel = null;\s*pressAt = [^\n]*\n\s*\}/, "from its button going down, never only its release");
  assert.match(src, /function reselect\(r: Range16, since: number\): void \{\s*if \(presses !== since\) return;/, "a press made while the edit was written keeps its selection");
  // M-c: Delete paragraph never acts on the opening default, only on a paragraph the person picked.
  assert.match(src, /destructive disabled=\{!chosen\(\) \|\| !toolParagraph\(\)/);
  // Wired to the engine's own run format and paragraph properties.
  assert.match(src, /return runFormat\(DOCS_WORDS\.size, \{ size_pt: pt \}\);/);
  assert.match(src, /return runFormat\(DOCS_WORDS\.color, \{ color: hex \}\);/);
  assert.match(src, /runFormatOps\(b\.block_index, b\.text, range\.from, range\.to, fmt\)/);
  assert.match(src, /listOps\(b\.block_index, numId, level\)/, "a list is the file's own numId at the paragraph's own level; 0 takes it off");
  assert.match(src, /const numId = kind === "none" \|\| on === kind \? 0 : \(\(kind === "bullet" \? l\?\.bullet : l\?\.number\) \?\? null\);/);
  assert.match(src, /paragraphStyleOps\(b\.block_index, id\)/);
  // P2-6: Clear formatting turns off only what the words carry, and writes no size or colour.
  assert.match(src, /return runFormat\(DOCS_WORDS\.clear, clearFormat\);/);
  assert.doesNotMatch(src, /strike: false, color:/);
  // M1: while the file is still being read, the list tools are neither offered nor said to be missing.
  assert.match(src, /const lists = \(\) => \(facts\(\) === undefined \? undefined : \(facts\(\)\?\.lists \?\? null\)\);/);
  assert.match(src, /return !!l && \(kind === "bullet" \? l\.bullet : l\.number\) === null;/);
  // Undo, Redo and Save are the surface's own tools (OfficeView): the toolbar never draws them twice.
  assert.doesNotMatch(tools, /i-undo|i-redo|i-save/);
  // Phone: one row that scrolls sideways (a strip, to layout-lint), fading at its end while there is more (V3).
  assert.match(src, /<div class="dlv-office-tools" role="toolbar" aria-label="Document tools" data-scroll-x ref=\{\(el\) => setToolRowEl\(el\)\} onPointerDown=\{capture\}/);
  // Iter 1.5 M3: watched as a workbook's strip is (ChromeTools.tsx \`watchScrollEnds\`: both ends, right to left too, its
  // tools changing), from the component's effect; the ref only keeps its element (ref-scope). The fades are the
  // surface's \`[data-strip]\` mask (deliverables.css), at every width.
  assert.match(src, /createEffect\(\s*\(\) => toolRowEl\(\),\s*\(el\) => \(el \? watchScrollEnds\(el\) : undefined\),\s*\);/, "a ref only keeps its element: the listeners are the component's (ref-scope)");
  const css = raw("docs-parity.css");
  assert.match(css, /@container \(max-width: 599px\)\{\s*\.dlv-office-docwrap\[data-docs\] \.dlv-docs-head \.dlv-office-tools\{flex-wrap:nowrap;overflow-x:auto;overflow-y:hidden;/);
  const chrome = readFileSync(resolve(OFFICE, "../ChromeTools.tsx"), "utf8");
  // Right to left too, and never by a bounce past an edge: the ends read by the kit's `stripEnds` (strip-boxes.test.mjs).
  assert.match(chrome, /const \{ near, far \} = stripEnds\(row\);\s*row\.toggleAttribute\("data-more", far\);\s*row\.toggleAttribute\("data-scrolled", near\);/, "right to left too (stripEnds)");
  // M-a: its tools changing (Pages, read-only) and their words changing check again: the shared strip watch
  // (kit/stripBoxes.ts, itm_01MAD3RBFCTNT72P7EQA34ZCQ3) hears them for it.
  assert.match(chrome, /const unwatch = watchStripBoxes\(row, update\);/, "M-a: watched by the shared strip watch");
  const kit = readFileSync(resolve(OFFICE, "../../kit/stripBoxes.ts"), "utf8");
  assert.match(kit, /mo\?\.observe\(row, \{ childList: true, subtree: true, characterData: true \}\);/, "M-a: its tools changing (Pages, read-only) and their words changing check again");
  // itm_01MAD27XC9MN7VNYA0X23YXC4H: a tool growing in place (a late font, a longer font name) checks again too: each
  // tool's border box is watched (deliverables-strip-fade-resize.test.mjs, strip-boxes.test.mjs).
  assert.match(kit, /ro\.observe\(el, \{ box: "border-box" \}\);\s*watched\.add\(el\);/);
  const surface = readFileSync(resolve(OFFICE, "../deliverables.css"), "utf8");
  assert.match(surface, /\.dlv \[data-strip\]:is\(\[dir=rtl\],\[dir=rtl\] \*\)\{-webkit-mask-image:linear-gradient\(to left,/);
  // No Unicode glyph stands in for an icon, and none is drawn here: each is the sprite's.
  assert.doesNotMatch(src, /T̸|≡|•/);
  assert.match(tools, /<Ic i="i-bullets" \/>/);
  assert.match(tools, /<Ic i="i-clear-fmt" \/>/);
});

test("shortcuts: the input-method guard first; heard first and kept, so the sidebar and a toast never take them; no repeats", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /const composing = \(e: KeyboardEvent\) => e\.isComposing \|\| e\.keyCode === 229;/);
  const handler = src.slice(src.indexOf("const onShortcut = (e: KeyboardEvent) => {"));
  const guard = handler.indexOf("if (composing(e)) return;");
  assert.ok(guard > 0 && guard < handler.indexOf("e.preventDefault()"), "composing first");
  assert.ok(guard < handler.indexOf("docsShortcut("));
  assert.match(handler, /if \(e\.defaultPrevented \|\| props\.compact \|\| !mine\(e\)\) return;/, "never a card's, never another surface's");
  assert.match(handler, /altGraph: e\.getModifierState\?\.\("AltGraph"\)/, "P1-2: AltGr is read");
  assert.match(handler, /if \(inBox && \(a === "undo" \|\| a === "redo"\)\) return;/, "the paragraph box keeps its own history");
  // P2-1: the window's capture phase, first of all; the event goes no further once it is the editor's.
  assert.match(handler, /e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*if \(e\.repeat && a !== "undo" && a !== "redo"\) return;\s*void act\(a\);/, "M11: a held key repeats only Undo and Redo");
  assert.match(src, /window\.addEventListener\("keydown", onShortcut, true\);\s*onCleanup\(\(\) => window\.removeEventListener\("keydown", onShortcut, true\)\);/);
  // M10: a key sent to the window itself (File › Save's own) is never taken for the editor's.
  assert.match(src, /const t = e\.target;\s*if \(!\(t instanceof Node\)\) return false;/);
  // The four pinned guards (paragraph box, table cell, Link's address, Alt text) stay the only copies of the literal line.
  assert.equal(src.split("if (e.isComposing || e.keyCode === 229) return;").length - 1, 4);
});

test("the status bar: words, characters, headings and tables as counts; Tools › Word count in full; the zoom at its end", () => {
  const src = code("DocumentEditor.tsx");
  assert.match(src, /<footer class="dlv-docs-status">/);
  assert.match(src, /selectedWords\(\) === null \? plural\(stats\(\)\.words, "word"\) : `\$\{countWord\(selectedWords\(\)!\)\} of \$\{plural\(stats\(\)\.words, "word"\)\}`/, "Docs' 12 of 340 words");
  for (const row of ["<dt>Words</dt>", "<dt>Characters</dt>", "<dt>Characters excluding spaces</dt>", "<dt>Paragraphs</dt>", "<dt>Headings</dt>", "<dt>Tables</dt>"]) assert.ok(src.includes(row), row);
  assert.match(src, /<Popover open=\{wordCountOpen\(\)\} onOpenChange=\{\(open: boolean\) => setWordCountOpen\(open\)\}>/);
  assert.match(src, /<span class="dlv-docs-status-zoom dlv-docs-num"><bdi dir="ltr">\{zoomWord\(zoom\(\)\)\}<\/bdi><\/span>/);
  const css = raw("docs-parity.css");
  assert.match(css, /\.dlv-docs-status\{position:sticky;bottom:0;/);
  assert.match(css, /\.dlv-docs-wc-rows dd\{[^}]*font-variant-numeric:tabular-nums\}/);
  // A finger's size on a coarse pointer.
  const coarse = css.slice(css.indexOf("@media (pointer:coarse){"));
  for (const sel of [".dlv-docs-pop .mi{min-height:44px}", ".dlv-docs-swatch{width:44px;height:44px}"]) assert.ok(coarse.includes(sel), sel);
  // The menu bar is folded into Menus under a finger: nothing sizes its words there (office-menu-bars.test.mjs).
  for (const block of css.match(/@media \(pointer:coarse\)\{[^]*?\n\}/g)) assert.ok(!block.includes(".dlv-docs-menu{"), "no finger's size for a word that is never drawn under a finger");
  // Iter 1.6: a slim foot (26px, 28px under a finger); the counts' press still reaches 44px past it.
  assert.ok(coarse.includes(".dlv-docs-status{min-height:28px}"), "28px under a finger");
  assert.match(coarse, /\.dlv-docs-status-counts::after\{content:"";position:absolute;inset:-12px 0 -8px\}/);
  // R1 M2: the counts stay cut with an ellipsis on a line of their own while the press reaches past the button.
  assert.match(css, /\.dlv-docs-status-text\{display:block;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap\}/);
  assert.match(src, /<span class="dlv-docs-status-text">\s*<span class="dlv-docs-num">/);
});

// ------------------------------------------------------------------------------------------------- Docs 1E (Iter 2C)
//
// The 1E tools on the document editor: a font and a highlight on the words, the paragraph's line spacing and indent,
// Insert › Table and Horizontal line, a table's rows and columns in and out; each read back from the bytes. And Iter
// 3E's table contract (the UI half): `cells` drawn in full and ragged, a cell the engine cut (`cut_cells`) or left out
// kept as it is, never written back; an uncut cell written against its whole text (`expect_text`), never a hash.

const [O] = await loadMany(["deliverables/office/officeOps"]);
const WASM_DIR = resolve(OFFICE, "wasm");

test("1E op builders: font, highlight, line spacing and indent, exactly what the engine takes", () => {
  assert.deepEqual(O.runFontOps(3, "Hello world", 0, 5, "  Arial "), [{ op: "docx_set_run_format", block_index: 3, start: 0, end: 5, expect_text: "Hello", format: { font_family: "Arial" } }]);
  assert.deepEqual(O.runFontOps(3, "Hello", 0, 5, "   "), []);
  assert.deepEqual(O.runHighlightOps(3, "Hello world", 6, 11, "yellow"), [{ op: "docx_set_run_format", block_index: 3, start: 6, end: 11, expect_text: "world", format: { highlight_color: "yellow" } }]);
  assert.equal(O.highlightName("LIGHTGRAY"), "lightGray", "written as Office names it");
  assert.equal(O.highlightName("none"), "none");
  assert.equal(O.highlightName("pink"), null, "Word's Pink is magenta: the engine refuses `pink`");
  assert.deepEqual(O.runHighlightOps(3, "Hi", 0, 2, "pink"), []);
  assert.deepEqual(O.lineSpacingOps(2, 1.15), [{ op: "docx_set_paragraph_style", block_index: 2, line_spacing: 1.15 }]);
  for (const bad of [0.4, 10.5, Number.NaN, Infinity]) assert.deepEqual(O.lineSpacingOps(2, bad), [], String(bad));
  assert.deepEqual(O.indentOps(2, 36), [{ op: "docx_set_paragraph_style", block_index: 2, indent_left_pt: 36 }]);
  assert.deepEqual(O.indentOps(2, -36), [{ op: "docx_set_paragraph_style", block_index: 2, indent_left_pt: 0 }], "never past the margin");
  assert.deepEqual(O.indentOps(2, 99999), [{ op: "docx_set_paragraph_style", block_index: 2, indent_left_pt: 1584 }], "the engine's most");
  assert.deepEqual(O.indentOps(2, Number.NaN), []);
  for (const ops of [O.lineSpacingOps(2, 2), O.indentOps(2, 72)]) for (const op of ops) assert.equal("expected_hash" in op, false);
});

test("1E op builders: a table, a horizontal line, rows and columns in and out (a table's only row or column stays)", () => {
  assert.deepEqual(O.insertTableOps(4, 3, 2), [{ op: "docx_insert_table", after_block: 4, rows: 3, cols: 2 }]);
  assert.deepEqual(O.insertTableOps(null, 1, 1), [{ op: "docx_insert_table", rows: 1, cols: 1 }], "at the start");
  for (const [r, c] of [[0, 2], [2, 0], [1001, 2], [2, 64], [1.5, 2], [2, -1]]) assert.deepEqual(O.insertTableOps(0, r, c), [], `${r}×${c}`);
  assert.deepEqual(O.horizontalRuleOps(7), [{ op: "docx_insert_horizontal_rule", after_block: 7 }]);
  assert.deepEqual(O.horizontalRuleOps(null), [{ op: "docx_insert_horizontal_rule" }]);
  assert.deepEqual(O.horizontalRuleOps(-1), []);
  assert.deepEqual(O.tableRowOps("insert", 1, 0, 3), [{ op: "docx_insert_table_row", block_index: 1, at_row: 0 }]);
  assert.deepEqual(O.tableRowOps("insert", 1, 3, 3), [{ op: "docx_insert_table_row", block_index: 1, at_row: 3 }], "the row count appends");
  assert.deepEqual(O.tableRowOps("insert", 1, 4, 3), []);
  assert.deepEqual(O.tableRowOps("delete", 1, 2, 3), [{ op: "docx_delete_table_row", block_index: 1, row: 2 }]);
  assert.deepEqual(O.tableRowOps("delete", 1, 0, 1), [], "a table's only row");
  assert.deepEqual(O.tableColOps("insert", 1, 2, 2), [{ op: "docx_insert_table_col", block_index: 1, at_col: 2 }]);
  assert.deepEqual(O.tableColOps("insert", 1, 0, 63), [], "63 columns at most");
  assert.deepEqual(O.tableColOps("delete", 1, 1, 2), [{ op: "docx_delete_table_col", block_index: 1, col: 1 }]);
  assert.deepEqual(O.tableColOps("delete", 1, 0, 1), [], "a table's only column");
  assert.deepEqual(O.tableColOps("delete", 1, 2, 2), [], "past the table");
});

test("1E readback: a run's font and highlight, a paragraph's spacing, indent and rule, as the bytes hold them", () => {
  const p = { t: "p", runs: [{ t: "text", text: "Hello ", s: { font: "Arial", hl: "#ffff00" } }, { t: "text", text: "world", s: { font: "Arial" } }] };
  assert.equal(M.selectionFont(p, 0, 11), "Arial");
  assert.equal(M.selectionFont({ t: "p", runs: [{ t: "text", text: "a", s: { font: "Arial" } }, { t: "text", text: "b", s: { font: "Cambria" } }] }, 0, 2), null, "mixed");
  assert.equal(M.selectionHighlight(p, 0, 5), "yellow");
  assert.equal(M.selectionHighlight(p, 6, 11), "none");
  assert.equal(M.selectionHighlight(p, 0, 11), null, "partly highlighted");
  assert.equal(M.runCss({ font: "Times New Roman", hl: "#00ff00" }), 'font-family:"Times New Roman",serif;background-color:#00ff00');
  assert.equal(M.runCss({ font: "Courier New" }), 'font-family:"Courier New",monospace');
  assert.equal(M.runCss({ font: "Arial" }), 'font-family:"Arial",sans-serif');
  for (const bad of ['x";background:url(y)', "a{b}", ""]) assert.equal(M.runCss({ font: bad }), "", bad);
  assert.equal(M.fontCss("Aptos Display"), '"Aptos Display",sans-serif');
  // The paragraph's own (crates/office `format`) first, else the drawing engine's (`ps`).
  assert.equal(M.lineSpacingOf({ t: "p", ps: { line: 1.5, lineRule: "auto" } }), 1.5);
  assert.equal(M.lineSpacingOf({ t: "p", ps: { line: 14, lineRule: "exact" } }), null, "exact points are not a multiple");
  assert.equal(M.lineSpacingOf({ t: "p", ps: { line: 1.5 } }, { line_spacing: 2 }), 2);
  assert.equal(M.lineSpacingShown(null, { line_spacing: 1.15 }), 1.15);
  assert.equal(M.lineSpacingShown(null, { line_spacing: 1.3 }), null, "no radio for a spacing of its own");
  assert.equal(M.indentOf({ t: "p", ps: { indL: 18 } }), 18);
  assert.equal(M.indentOf({ t: "p", ps: { indL: 18 } }, { indent_left_pt: 72 }), 72);
  assert.equal(M.indentOf(null), 0);
  assert.deepEqual([M.stepIndent(0, 1), M.stepIndent(36, 1), M.stepIndent(18, 1), M.stepIndent(18, -1), M.stepIndent(0, -1), M.stepIndent(72, -1), M.stepIndent(1580, 1)], [36, 72, 36, 0, 0, 36, 1584]);
  assert.equal(M.paragraphCss({ t: "p", ps: { align: "center" } }, { line_spacing: 2, indent_left_pt: 36 }), "text-align:center;line-height:2.4;margin-inline-start:36pt");
  assert.equal(M.paragraphCss({ t: "p", ps: { align: "distribute" } }), "text-align:justify");
  assert.equal(M.paragraphCss(null), "");
  assert.equal(M.isRule({ block_index: 2, kind: "paragraph", text: "", format: { horizontal_rule: true } }), true);
  assert.equal(M.isRule({ block_index: 2, kind: "paragraph", text: "" }, { t: "p", ps: { bBottom: { style: "single" } } }), true);
  assert.equal(M.isRule({ block_index: 2, kind: "paragraph", text: "x" }, { t: "p", ps: { bBottom: { style: "single" } } }), false, "a bordered paragraph with words is not a rule");
  // The paragraph's own runs, by code point (as docx_set_run_format counts), for the tools where nothing is drawn yet.
  const own = { runs: [{ start: 0, end: 5, format: { font_family: "Arial", highlight_color: "yellow" } }] };
  assert.equal(M.ownRunValue(own, "Hello world", 0, 5, "font_family"), "Arial");
  assert.equal(M.ownRunValue(own, "Hello world", 0, 11, "font_family"), null);
  assert.equal(M.ownRunValue({ runs: [{ start: 1, end: 2, format: { highlight_color: "green" } }] }, "😀b", 2, 3, "highlight_color"), "green", "UTF-16 to code points");
  assert.deepEqual(M.LINE_SPACINGS.map((s) => s.value), [1, 1.15, 1.5, 2]);
  assert.deepEqual(M.HIGHLIGHTS.map((h) => h.name), ["yellow", "green", "cyan", "magenta", "lightGray"]);
  for (const h of M.HIGHLIGHTS) assert.equal(O.highlightName(h.name), h.name, h.name);
});

test("Iter 3E table contract: full cells drawn ragged; cut or absent cells kept as they are; an uncut cell written against its whole text", () => {
  const long = "x".repeat(9000);
  const t = { block_index: 4, rows: 3, cols: 3, preview: [["a", "b", "c"]], cells: [["a", "b", "c"], ["d"], [long, "e"]], cells_truncated: false, cut_cells: [[2, 0]] };
  // Ragged: each row as long as it is, no empty sliver past a short row.
  assert.deepEqual(M.tableCells(t).map((r) => r.length), [3, 1, 2]);
  assert.deepEqual(M.tableView(t).map((r) => r.map((c) => (c.readOnly ? `(${c.text.slice(0, 3)})` : c.text))), [["a", "b", "c"], ["d"], ["(xxx)", "e"]]);
  assert.equal(M.cellReadOnly(t, 2, 0), true, "cut");
  assert.equal(M.cellReadOnly(t, 1, 1), true, "absent");
  assert.equal(M.cellReadOnly(t, 5, 0), true, "a row past the cells");
  assert.equal(M.cellReadOnly(t, 2, 1), false);
  assert.equal(M.editableCellText(t, 2, 0), null, "never written back short");
  assert.equal(M.editableCellText(t, 1, 0), "d");
  // The edit: exact `expect_text`, never `expected_hash` (a hash write would drop the cut tail).
  const ops = O.tableCellOps(4, 1, 0, M.editableCellText(t, 1, 0), "D");
  assert.deepEqual(ops, [{ op: "docx_set_table_cell_text", block_index: 4, row: 1, col: 0, expect_text: "d", new_text: "D" }]);
  assert.equal(JSON.stringify(ops).includes("expected_hash"), false);
  // Rows the engine left out are never drawn (no empty kept rows): the footer counts them (`tableOverflow`).
  const cut = { block_index: 1, rows: 3, cols: 2, preview: [], cells: [["a", "b"]], cells_truncated: true };
  assert.deepEqual(M.tableView(cut).map((r) => r.map((c) => c.readOnly)), [[false, false]]);
  assert.deepEqual(M.tableOverflow(cut), { hiddenRows: 2, hiddenCols: 0 });
  // The preview alone (before Iter 3E): today's grid, and a cell as long as a preview cell is cut to is kept too.
  const pv = { block_index: 1, rows: 3, cols: 2, preview: [["a", "y".repeat(80)], ["c"]] };
  assert.deepEqual(M.tableView(pv).map((r) => r.map((c) => c.readOnly)), [[false, true], [false, true], [true, true]]);
  assert.equal(M.editableCellText(pv, 0, 0), "a");
  assert.equal(M.editableCellText(pv, 0, 1), null);
  assert.deepEqual(M.tableGrid(pv)[2], [null, null], "tableGrid as it was");
  assert.deepEqual(M.tableView(undefined), []);
  assert.deepEqual(M.tableShape({ block_index: 0, rows: 2, cols: 5, preview: [] }), { rows: 2, cols: 5 });
});

/** A table as `crates/office` sends an editor one: `rows` × `cols` in the file, `sent` rows of `width` cells drawn. */
function bigTable({ rows, cols, sent = rows, width = cols, block_index = 2 }) {
  const cells = Array.from({ length: sent }, (_, r) => Array.from({ length: width }, (_, c) => `r${r}c${c}`));
  return { block_index, rows, cols, preview: [], cells, cells_truncated: sent < rows || width < cols };
}

test("table overflow: rows and columns past the engine's bound are counted in a footer, never drawn as empty kept rows", () => {
  assert.deepEqual(M.EDITOR_TABLE_MOST, { rows: 500, cols: 50 }, "crates/office EDITOR_MAX_TABLE_ROWS / _COLS");
  // Over 500 rows: exactly the rows sent are drawn, the rest counted.
  const tall = bigTable({ rows: 2000, cols: 4, sent: 500 });
  const view = M.tableView(tall);
  assert.equal(view.length, 500);
  assert.ok(view.every((row) => row.length === 4 && row.every((c) => !c.readOnly && c.text !== "")), "no empty kept rows");
  assert.deepEqual(M.tableOverflow(tall), { hiddenRows: 1500, hiddenCols: 0 });
  assert.equal(M.tableOverflowWords(M.tableOverflow(tall)), "1,500 more rows");
  // Over 50 columns: the engine cut each row to 50; the rest counted.
  const wide = bigTable({ rows: 3, cols: 62, width: 50 });
  assert.ok(M.tableView(wide).every((row) => row.length === 50));
  assert.deepEqual(M.tableOverflow(wide), { hiddenRows: 0, hiddenCols: 12 });
  assert.equal(M.tableOverflowWords(M.tableOverflow(wide)), "12 more columns");
  // Both at once, one token each with the middle dot; one of each in the singular.
  const both = bigTable({ rows: 2000, cols: 62, sent: 500, width: 50 });
  assert.deepEqual(M.tableOverflow(both), { hiddenRows: 1500, hiddenCols: 12 });
  assert.equal(M.tableOverflowWords(M.tableOverflow(both)), "1,500 more rows · 12 more columns");
  assert.equal(M.tableOverflowWords({ hiddenRows: 1, hiddenCols: 1 }), "1 more row · 1 more column");
  // Neither: no footer.
  const fits = bigTable({ rows: 500, cols: 50 });
  assert.deepEqual(M.tableOverflow(fits), { hiddenRows: 0, hiddenCols: 0 });
  assert.equal(M.tableOverflowWords(M.tableOverflow(fits)), "");
  // Ragged or merged rows under the bound stop short on their own: no column is hidden, whatever `cols` says.
  const ragged = { block_index: 1, rows: 3, cols: 6, preview: [], cells: [["a", "b"], ["c", "d", "e", "f", "g", "h"], ["i"]] };
  assert.deepEqual(M.tableOverflow(ragged), { hiddenRows: 0, hiddenCols: 0 });
  // A wide row only among the rows left out (the drawn ones under 50): its columns are in the rows counted, not more.
  const wideLate = bigTable({ rows: 900, cols: 70, sent: 500, width: 10 });
  assert.deepEqual(M.tableOverflow(wideLate), { hiddenRows: 400, hiddenCols: 0 });
  // Case A (Review 1 M3): a drawn row cut at 50 while the widest row is one left out past row 500: the engine says
  // `cols` for the whole table and cuts each row at 50, so the table's columns past the 50 drawn are counted.
  const caseA = bigTable({ rows: 700, cols: 64, sent: 500, width: 50 });
  assert.deepEqual(M.tableOverflow(caseA), { hiddenRows: 200, hiddenCols: 14 });
  assert.equal(M.tableOverflowWords(M.tableOverflow(caseA)), "200 more rows · 14 more columns");
  // A drawn row at exactly the bound with the table no wider: nothing hidden.
  assert.deepEqual(M.tableOverflow(bigTable({ rows: 2, cols: 50 })), { hiddenRows: 0, hiddenCols: 0 });
  // The preview alone (no full cells) and no table: nothing counted, the preview grid as it was.
  assert.deepEqual(M.tableOverflow({ block_index: 1, rows: 900, cols: 70, preview: [["a"]] }), { hiddenRows: 0, hiddenCols: 0 });
  assert.deepEqual(M.tableOverflow(undefined), { hiddenRows: 0, hiddenCols: 0 });
});

test("table overflow: keys, Find and the row tools stay within the rows drawn", () => {
  const t = bigTable({ rows: 2000, cols: 3, sent: 500 });
  const grid = M.tableView(t);
  // Tab from the last drawn cell: nowhere to go, never a new row appended past rows the engine left out.
  assert.equal(M.tabCell(grid, 499, 2, 1), null);
  assert.equal(M.tabAppendsRow(t, grid, 499, 2), false);
  assert.equal(M.verticalCell(grid, 499, 1, 1), null, "ArrowDown from the last drawn row");
  assert.deepEqual(M.verticalCell(grid, 499, 1, -1), { row: 498, col: 1 });
  assert.deepEqual(M.tabCell(grid, 498, 2, 1), { row: 499, col: 0 });
  // A cell past the drawn rows is kept as it is; the row tools still count the file's own rows.
  assert.equal(M.cellReadOnly(t, 500, 0), true);
  assert.equal(M.editableCellText(t, 1999, 0), null);
  assert.deepEqual(M.tableShape(t), { rows: 2000, cols: 3 });
  // Find: only the drawn cells, every match within them, none at a row past them.
  const blocks = [{ block_index: 2, kind: "table", text: "" }];
  const found = M.findInDocument(blocks, new Map([[2, t]]), "c2");
  assert.equal(found.length, 500);
  assert.ok(found.every((m) => m.cell && m.cell.row < 500 && m.cell.col === 2));
  const wide = bigTable({ rows: 2, cols: 80, width: 50 });
  assert.ok(M.findInDocument(blocks, new Map([[2, wide]]), "r1c").every((m) => m.cell.col < 50));
});

test("table overflow: Tab from the last cell of a table of exactly 500 rows appends none (Review 2 N2)", () => {
  // Every row sent (500 of 500): a 501st row would be one the engine never sends, the caret put back on row 499.
  const full = bigTable({ rows: 500, cols: 3 });
  const grid = M.tableView(full);
  assert.equal(grid.length, 500);
  assert.equal(M.tabCell(grid, 499, 2, 1), null);
  assert.equal(M.tabAppendsRow(full, grid, 499, 2), false);
  // One under the bound: Tab appends the 500th row, still drawn.
  const under = bigTable({ rows: 499, cols: 3 });
  assert.equal(M.tabAppendsRow(under, M.tableView(under), 498, 2), true);
  // A preview alone (no full cells) is the summary's own count: no engine bound applies to it.
  const preview = { block_index: 2, rows: 2, cols: 1, preview: [["a"], ["b"]] };
  assert.equal(M.tabAppendsRow(preview, M.tableView(preview), 1, 0), true);
});

test("table overflow: a row or column tool never leaves its cell on a row or column the editor does not draw", () => {
  const cut = bigTable({ rows: 2000, cols: 3, sent: 500 });
  // Insert row above on the last drawn row: its cell moves onto row 500, never sent: the tools go.
  assert.equal(M.cellAfterTableTool(cut, "row-above", { row: 499, col: 1 }), null);
  assert.deepEqual(M.cellAfterTableTool(cut, "row-above", { row: 498, col: 1 }), { row: 499, col: 1 });
  assert.deepEqual(M.cellAfterTableTool(cut, "row-below", { row: 499, col: 1 }), { row: 499, col: 1 });
  assert.deepEqual(M.cellAfterTableTool(cut, "row-delete", { row: 499, col: 1 }), { row: 499, col: 1 }, "rows past it move up into view");
  // A table that fits: a row put in above its last row moves the cell onto the new last row, drawn.
  const fits = bigTable({ rows: 3, cols: 3 });
  assert.deepEqual(M.cellAfterTableTool(fits, "row-above", { row: 2, col: 0 }), { row: 3, col: 0 });
  assert.deepEqual(M.cellAfterTableTool(fits, "row-delete", { row: 2, col: 0 }), { row: 1, col: 0 });
  // Exactly 500 rows: one more and the engine sends 500 still: the cell on the 501st goes.
  assert.equal(M.cellAfterTableTool(bigTable({ rows: 500, cols: 2 }), "row-above", { row: 499, col: 0 }), null);
  // Columns: Insert column left on the 50th drawn cell moves it onto column 50, never sent.
  const wide = bigTable({ rows: 2, cols: 62, width: 50 });
  assert.equal(M.cellAfterTableTool(wide, "col-left", { row: 0, col: 49 }), null);
  assert.deepEqual(M.cellAfterTableTool(wide, "col-right", { row: 0, col: 49 }), { row: 0, col: 49 });
  assert.deepEqual(M.cellAfterTableTool(fits, "col-delete", { row: 0, col: 2 }), { row: 0, col: 1 });
  // The preview alone: as before.
  assert.deepEqual(M.cellAfterTableTool({ block_index: 1, rows: 900, cols: 2, preview: [["a"]] }, "row-above", { row: 0, col: 0 }), { row: 1, col: 0 });
  // The tools are off on a cell past the rows (or columns) drawn.
  assert.equal(M.tableCellDrawn(cut, { row: 499, col: 2 }), true);
  assert.equal(M.tableCellDrawn(cut, { row: 500, col: 0 }), false);
  assert.equal(M.tableCellDrawn(wide, { row: 0, col: 50 }), false);
  assert.equal(M.tableCellDrawn(undefined, { row: 0, col: 0 }), false);
  assert.equal(M.drawnRowCount(cut), 500);
  assert.equal(M.drawnRowCount({ block_index: 1, rows: 4, cols: 2, preview: [["a"]] }), 4, "the preview grid's rows");
});

test("table overflow in the view: a footer of tokens under the table, a pill to Pages, flat on the paper", () => {
  const src = code("DocumentEditor.tsx");
  const table = src.slice(src.indexOf("const table = (b: DocBlock) => {"), src.indexOf("const viewSwitch = () => ("));
  assert.match(table, /const overflow = \(\) => tableOverflow\(tables\(\)\.get\(b\.block_index\)\);/);
  assert.match(table, /<\/table>\s*(\{\}\s*)?<Show when=\{tableOverflowWords\(overflow\(\)\)\}>/, "directly under the table, only when something is left undrawn");
  assert.match(table, /<div class="dlv-doc-table-more" role="note" dir=\{isRtl\(\) \? "rtl" : "ltr"\}>/);
  assert.match(table, /<Show when=\{!props\.compact\}>\s*<button type="button" class="dlv-doc-table-more-pages" title=\{DOCS_WORDS\.printPreview\} onClick=\{\(\) => void showPages\(\)\}>\s*\{VIEW_WORDS\.pages\}/, "Pages where Pages is offered, by its own switch");
  const css = raw("css/document.css");
  const rules = css.split("\n").filter((l) => l.includes(".dlv-doc-table-more"));
  assert.ok(rules.length >= 4, rules.join("\n"));
  for (const r of rules) assert.doesNotMatch(r, /(^|[;{])(border(-(?!radius)[a-z-]+)?:(?!0[;}])|box-shadow:|outline:)/, `flat, no rule, ring or shadow (the focus ring is no-focus-outline.css's own): ${r}`);
  assert.doesNotMatch(css, /\.dlv-doc-table-more[a-z-]*:focus/, "no focus ring of its own");
  // Close under its table, the table's 1em before the next block below it instead (`has-more`, never :has()).
  assert.match(table, /"has-more": !!tableOverflowWords\(overflow\(\)\)/);
  assert.ok(css.includes(".dlv-office-tablewrap.has-more>.dlv-doc-table{margin-bottom:0}"));
  assert.ok(css.includes(".dlv-office-tablewrap.has-more{margin-bottom:1em}"));
  assert.match(css, /\.dlv-doc-table-more\{[^}]*margin-top:6px;/);
  // The paper's tokens named once (Review 1 M5).
  assert.equal(css.match(/\.dlv-office-doc\{--doc-/g)?.length, 1, "one paper token block");
  assert.match(css, /\.dlv-office-doc\{[^}]*--doc-more-pill:#E8E8E2;--doc-more-pill-on:#DDDDD6;/);
  // A table tool never leaves its cell on a row past those drawn: it goes (Review 1 M2).
  assert.match(src, /lockedAt\(at\.block\) \|\| !tableCellDrawn\(t, at\)\) return true;/);
  assert.match(src, /const next = cellAfterTableTool\(t as DocTableWithCells, drawn, at\);\s*setTableAt\(next \? \{ block: at\.block, \.\.\.next \} : null\);/);
  assert.match(css, /\.dlv-doc-table-more-pages\{[^}]*border-radius:var\(--u-r-pill,999px\)/, "a pill");
  assert.match(css, /\.dlv-doc-table-more\{[^}]*position:sticky;inset-inline:0;/, "in sight as the table scrolls sideways, whichever way it runs");
  assert.match(css, /@media \(pointer:coarse\)\{\.dlv-office-doc \.dlv-doc-table-more-pages\{min-height:44px;/);
});

test("1E in the view: every tool through the session as one step; the table tools on the cell the caret is in", () => {
  const src = code("DocumentEditor.tsx");
  const tools = src.slice(src.indexOf("const editTools = () => ("), src.indexOf("const ruler = () => ("));
  for (const s of [
    'class="dlv-tool dlv-docs-font"',
    "aria-label={DOCS_WORDS.highlight}",
    'class="dlv-tool is-icon dlv-docs-spacing"',
    "aria-label={DOCS_WORDS.indentLess}",
    "aria-label={DOCS_WORDS.indentMore}",
    'class="dlv-tool is-icon dlv-docs-tabletool"',
    'class="dlv-tool is-icon dlv-docs-ruletool"',
    "<Show when={tableAt()}>",
  ])
    assert.ok(tools.includes(s), s);
  // Docs' order: style | font | size | B I U S colour highlight | align | spacing, indent | lists | insert | table.
  const at = (s) => tools.indexOf(s);
  const seq = ['class="dlv-tool dlv-office-style"', 'class="dlv-tool dlv-docs-font"', 'class="dlv-tool dlv-docs-sizebox"', "aria-label={DOCS_WORDS.color}", "aria-label={DOCS_WORDS.highlight}", '<ToolGroup label="Align"', "aria-label={DOCS_WORDS.lineSpacing}", "aria-label={DOCS_WORDS.bulleted}", "aria-label={DOCS_WORDS.insertTable}", "<Show when={tableAt()}>"].map(at);
  assert.ok(seq.every((i) => i >= 0), JSON.stringify(seq));
  assert.deepEqual([...seq].sort((a, b) => a - b), seq);
  // Each runs as the other tools do (`keep`), so the words stay selected and the box keeps its caret.
  for (const a of ["onSelect={() => void keep(() => setFont(f))}", "onSelect={() => void keep(() => setHighlight(h.name))}", 'onSelect={() => void keep(() => setHighlight("none"))}', "onClick={() => void keep(() => indentBy(-1))}", "onClick={() => void keep(() => indentBy(1))}", "onClick={() => void keep(() => insertRule())}", "onClick={() => void tableTool(t.id)}"]) assert.ok(tools.includes(a), a);
  assert.match(src, /return f \? runFormat\(DOCS_WORDS\.font, \{ font_family: f \}\) : null;/);
  assert.match(src, /return h \? runFormat\(DOCS_WORDS\.highlight, \{ highlight_color: h \}\) : null;/);
  assert.match(src, /onParagraph\(DOCS_WORDS\.lineSpacing, \(b\) => lineSpacingOps\(b\.block_index, multiple\)\)/);
  assert.match(src, /return next === now \? \[\] : indentOps\(b\.block_index, next\);/, "nothing staged where the indent would not move");
  assert.match(src, /disabled=\{noTools\(\) \|\| toolIndent\(\) <= 0\}/, "outdent off at the margin");
  // Insert › Table and Horizontal line in the menu bar too (and so in a phone's Menus).
  const insert = src.slice(src.indexOf("const insertItems = () => ("), src.indexOf("const formatItems = () => ("));
  assert.ok(insert.includes("{tablePicker()}") && insert.includes("{DOCS_WORDS.rule}"));
  assert.match(src, /onSelect=\{\(\) => void keep\(\(\) => insertTable\(rows, cols\)\)\}/);
  const format = src.slice(src.indexOf("const formatItems = () => ("), src.indexOf("const toolsItems = () => ("));
  for (const s of ["{spacingItems()}", "{DOCS_WORDS.indentMore}", "{DOCS_WORDS.indentLess}", "{tableItems()}"]) assert.ok(format.includes(s), s);
  // The table's cells: ragged and kept as the engine says, written only against their whole text (never a hash).
  assert.match(src, /const grid = createMemo\(\(\) => tableView\(shown\(\)\)\);/);
  assert.match(src, /aria-readonly=\{editable\(\) && cell\(\)\.readOnly \? "true" : undefined\}/);
  // A cell pressed opens once the words just typed elsewhere have landed, on its whole text as it is then.
  assert.match(src, /onClick=\{\(\) => void pressCell\(b\.block_index, r, c\)\}/);
  assert.match(src, /const text = \(\) => editableCellText\(liveTable\(block\), row, col\);/);
  assert.match(src, /await behind\.catch\(\(\) => undefined\);\s*\}\s*if \(cellPressed === press && !cellNow && !editNow\) startCellEdit\(block, row, col, text\(\)\);/);
  assert.match(src, /if \(!waits\) return;\s*await toolRun\.catch\(\(\) => undefined\);\s*for \(let behind/, "a tool being written is waited for too");
  // A press in the cell already open keeps its box and what is typed there, never opens it again on its own words.
  assert.match(src, /async function pressCell\(block: number, row: number, col: number\): Promise<void> \{\s*if \(cellNow && cellNow\.block === block && cellNow\.row === row && cellNow\.col === col\) return;/);
  assert.match(src, /if \(on\(\) && !\(e\.target as Element\)\.closest\("\.dlv-office-cell-edit"\)\) e\.preventDefault\(\);/);
  assert.match(src, /const before = at && editableCellText\(/);
  assert.doesNotMatch(src, /expected_hash/, "the editor never sends a hash precondition");
  // The table tools outlive the cell's box (a press blurs it) and go when a paragraph is picked.
  assert.match(src, /setTableAt\(\{ block: index, row, col \}\);\s*setCurrent\(index\);\s*if \(text === null \|\| untrack\(props\.api\.busy\)\) return;/);
  assert.match(src, /target\.closest\(OWN_CLICKS\)\) return;\s*setTableAt\(null\);/, "anywhere on the page but a table: its tools go");
  assert.match(src, /const OWN_CLICKS = "textarea, input, button, \.dlv-marker, \.dlv-doc-table, \.dlv-doc-picwrap";/, "a table and a picture keep their own clicks");
  // Readback: the paragraph drawn with its own spacing and indent, a rule as a rule.
  assert.match(src, /style=\{paragraphCss\(engine\(\), ownFormat\(b\)\)\}/);
  assert.match(src, /"is-rule": isRule\(b, engine\(\)\)/);
  // The 1E tools' icons are the sprite's, never drawn here nor a Unicode stand-in.
  for (const i of ["i-indent-more", "i-indent-less", "i-spacing", "i-highlight", "i-rule", "i-row-above", "i-row-below", "i-row-del", "i-col-left", "i-col-right", "i-col-del", "i-bullets", "i-clear-fmt", "i-menu"]) assert.ok(src.includes(`"${i}"`), i);
  // No prose in the chrome: the new words are labels.
  for (const w of ["font", "highlight", "lineSpacing", "indentMore", "indentLess", "insertTable", "rule", "rowAbove", "rowBelow", "rowDelete", "colLeft", "colRight", "colDelete"]) {
    const m = new RegExp(`\\b${w}: "([^"]+)"`).exec(src);
    assert.ok(m, w);
    assert.ok(!/[.!?]$/.test(m[1]) && m[1].split(" ").length <= 4, `${w}: ${m[1]}`);
  }
});

test("1E styles: the picker's cells a table's, a finger's 44px around a 32px face, hover only where it hovers, no focus ring off :focus-visible", () => {
  const css = raw("docs-parity.css");
  const ours = css.slice(css.indexOf("Docs 1E (Iter 2C)"));
  assert.ok(ours.length > 200);
  for (const line of ours.split("\n")) if (line.includes(":hover")) assert.match(line, /@media \(hover:hover\)/, line);
  for (const m of ours.matchAll(/([^{}]*):focus(?!-visible)[^{]*\{/g)) assert.fail(`a focus ring off :focus-visible: ${m[0]}`);
  assert.match(ours, /\.dlv-docs-tcell\{[^}]*border-radius:3px/, "a picture of a table's cells, not a control's pill");
  // The picker's two shades are the ink over the menu's own ground (10% for a cell at rest, 30% for the sizes picked,
  // 52% for the one aimed at), never `--dlv-on`, which is mixed for a panel and could hardly be seen on a Light menu. The one aimed at is a
  // fill, never a ring drawn as a shadow, which nothing takes off the item the keyboard is on
  // (no-focus-outline-static.test.mjs). Measured in Chrome in office-menu-bars-browser.test.mjs.
  assert.ok(ours.includes(".dlv-docs-tcell[data-on]::before{background:color-mix(in srgb,var(--u-text) 30%,transparent)}"));
  assert.ok(ours.includes(".dlv-docs-tcell[data-highlighted]::before{background:color-mix(in srgb,var(--u-text) 52%,transparent)}"));
  for (const m of ours.matchAll(/([^{}]*\[data-highlighted\][^{}]*)\{([^{}]*)\}/g)) assert.doesNotMatch(m[2], /(^|;)(box-shadow|outline(-[a-z]+)?):/, `${m[1].trim()} draws no ring`);
  const coarse = ours.slice(ours.indexOf("@media (pointer:coarse){"));
  assert.ok(coarse.includes(".dlv-docs-tcell{width:44px;height:44px}") && coarse.includes(".dlv-docs-tcell::before{width:32px;height:32px}"));
  // Eight 44px cells and the picker's padding fit a 390px phone with its 8px collision padding each side.
  assert.ok(8 * 44 + 16 <= 390 - 16);
  const src = code("DocumentEditor.tsx");
  assert.doesNotMatch(src, /(draggable|spellcheck)=\{(true|false)\}/);
  const doc = raw("css/document.css");
  assert.match(doc, /\.dlv-office-doc \.dlv-doc-table td\.is-cut\{cursor:default;/);
  assert.match(doc, /\.dlv-office-doc \.dlv-para\.is-rule:not\(\.is-editing\)\{/);
});

const wasmSkip = existsSync(resolve(WASM_DIR, "pill_office_wasm_bg.wasm")) ? false : "no prebuilt pill-office-wasm in the tree";

test("1E on the real engine (prebuilt pill-office-wasm): every op round-trips and reads back from the bytes", { skip: wasmSkip }, async () => {
  const glue = await import(pathToFileURL(resolve(WASM_DIR, "pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(WASM_DIR, "pill_office_wasm_bg.wasm")) });
  let b = glue.create_blank("docx");
  const apply = (ops) => {
    assert.ok(ops.length > 0, "an op to stage");
    b = glue.apply_operations_detailed(b, JSON.stringify({ ops })).bytes;
    return glue.inspect_document(b).document;
  };
  let d = apply(O.insertParagraphOps(null, "Hello world"));
  const p = d.blocks.find((x) => x.text === "Hello world");
  d = apply([...O.lineSpacingOps(p.block_index, 1.5), ...O.indentOps(p.block_index, M.stepIndent(0, 1))]);
  d = apply(O.runFontOps(p.block_index, p.text, 0, 5, "Arial"));
  d = apply(O.runHighlightOps(p.block_index, p.text, 0, 5, "magenta"));
  let own = M.ownFormat(d.blocks[p.block_index]);
  assert.equal(M.lineSpacingShown(null, own), 1.5);
  assert.equal(M.indentOf(null, own), 36);
  assert.equal(M.ownRunValue(own, p.text, 0, 5, "font_family"), "Arial");
  assert.equal(M.ownRunValue(own, p.text, 0, 5, "highlight_color"), "magenta");
  // Highlight off again.
  d = apply(O.runHighlightOps(p.block_index, p.text, 0, 5, "none"));
  assert.equal(M.ownRunValue(M.ownFormat(d.blocks[p.block_index]), p.text, 0, 5, "highlight_color"), null);
  // Outdent back to the margin; nothing below it.
  d = apply(O.indentOps(p.block_index, M.stepIndent(36, -1)));
  assert.equal(M.indentOf(null, M.ownFormat(d.blocks[p.block_index])), 0);
  // Insert › Horizontal line, then Insert › Table (each after the paragraph).
  d = apply(O.horizontalRuleOps(p.block_index));
  assert.equal(M.isRule(d.blocks[p.block_index + 1]), true);
  d = apply(O.insertTableOps(p.block_index, 2, 3));
  let t = d.tables[0];
  assert.deepEqual([t.rows, t.cols, t.block_index], [2, 3, p.block_index + 1]);
  // Rows and columns in and out, as the table tools stage them.
  d = apply([...O.tableRowOps("insert", t.block_index, 0, 2), ...O.tableColOps("insert", t.block_index, 3, 3)]);
  t = d.tables[0];
  assert.deepEqual([t.rows, t.cols], [3, 4]);
  d = apply([...O.tableRowOps("delete", t.block_index, 2, 3), ...O.tableColOps("delete", t.block_index, 0, 4)]);
  t = d.tables[0];
  assert.deepEqual([t.rows, t.cols], [2, 3]);
  // An uncut cell written against its whole text.
  d = apply(O.tableCellOps(t.block_index, 0, 0, M.editableCellText(t, 0, 0), "A1"));
  assert.equal(M.tableCells(d.tables[0])[0][0], "A1");
  // A wrong `expect_text` is refused (nothing changed): what keeps a cut cell from being written short.
  assert.throws(() => glue.apply_operations_detailed(b, JSON.stringify({ ops: O.tableCellOps(t.block_index, 0, 0, "A", "B") })));
  // The engine refuses Word's `pink` by that name; `magenta` is it.
  assert.throws(() => glue.apply_operations_detailed(b, JSON.stringify({ ops: [{ op: "docx_set_run_format", block_index: p.block_index, start: 0, end: 5, expect_text: "Hello", format: { highlight_color: "pink" } }] })));
});

test("Iter 2C · the font read back is the family the file names, never the drawing engine's CSS stack", () => {
  assert.equal(M.familyName('"Times New Roman", "Liberation Serif", Tinos, serif'), "Times New Roman");
  assert.equal(M.familyName("Carlito, sans-serif"), "Carlito");
  assert.equal(M.familyName("  "), null);
  assert.equal(M.familyName(undefined), null);
  const run = (text, font) => ({ t: "text", text, s: font ? { font } : {} });
  const b = { runs: [run("Revenue", '"Times New Roman", "Liberation Serif", Tinos, serif'), run(" grew", null)] };
  assert.equal(M.selectionFont(b, 0, 7), "Times New Roman");
});

test("Iter 2C · a table cell open for typing never widens its column (its box sized by the cell, not by its own default)", () => {
  const src = saidAtOnce(asEnglish(readFileSync(resolve(HERE, "../src/deliverables/office/DocumentEditor.tsx"), "utf8"), { tr: "" }));
  assert.match(src, /class="dlv-office-cell-edit"\s*dir=\{look\(\)\.isolate \? "ltr" : look\(\)\.dir\}\s*size=\{1\}/);
});

test("Iter 2C Step 4 · P1-2 · a run's font is drawn from the drawing engine's stack, each family checked, the file's first", () => {
  assert.equal(M.fontStackCss('"Times New Roman", "Liberation Serif", Tinos, serif'), '"Times New Roman","Liberation Serif","Tinos",serif');
  assert.equal(M.fontStackCss('"Courier New", "Liberation Mono", Cousine, monospace'), '"Courier New","Liberation Mono","Cousine",monospace');
  assert.equal(M.fontStackCss("Arial"), '"Arial",sans-serif', "a bare name as fontCss draws it");
  assert.equal(M.fontStackCss('"a;b}", serif'), "", "a family that fails the check draws nothing");
  assert.equal(M.fontStackCss(undefined), "");
  assert.match(M.runCss({ font: '"Courier New", "Liberation Mono", Cousine, monospace' }), /font-family:"Courier New","Liberation Mono","Cousine",monospace/);
});
