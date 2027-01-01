// Layer 2 (Docs): a picture in Edit picked, resized from its corner, given alt text and deleted, each one undo step;
// Insert image beside B, I, U and Link under a finger; and read-only said once. With no page: attribute text decoded
// as XML means it (character references, never twice), each picture's place counted as the engine counts it (an EMF
// before a PNG keeps the PNG at 1), its own description apart from its title, the ops staged for it (alt text `""`
// sent, never dropped) and their round trip through the real engine; and the view and its CSS read as source.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { crc32, deflateSync } from "node:zlib";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { docxOf, drawing, NS, para, section, words, zipOf } from "./docx-fixture.mjs";
import { closureOf, closureOfAll } from "./office-closure.mjs";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { saidAtOnce } from "./said-late.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const J = JSON.stringify;
const [O, D, C] = await loadMany(["deliverables/office/officeOps", "deliverables/office/docModel", "deliverables/office/pictureChrome"]);

const raw = (name) => saidAtOnce(asEnglish(readFileSync(resolve(OFFICE, name), "utf8"), { tr: "" }));
const code = (name) =>
  raw(name)
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:"'`])\/\/.*$/gm, "$1");

/** A document as one reading of its file (`hash`) has it: a paragraph each, `[its id, its pictures]`. */
const docOf = (hash, ...paras) => ({
  hash,
  pictures: new Map(paras.flatMap(([, list], b) => (list?.length ? [[b, list]] : []))),
  blocks: paras.map(([para_id = null], block_index) => ({ block_index, para_id })),
});
/** A paragraph's pictures as `[part, drawing id]`s, each at its place. */
const row = (...list) => list.map(([part, drawingId = null], imageIndex) => ({ imageIndex, part, drawingId }));

function tinyPng(w, h) {
  const chunk = (type, data) => {
    const b = Buffer.alloc(12 + data.length);
    b.writeUInt32BE(data.length, 0);
    b.write(type, 4, "latin1");
    data.copy(b, 8);
    b.writeUInt32BE(crc32(b.subarray(4, 8 + data.length)), 8 + data.length);
    return b;
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  const rows = Buffer.alloc((w * 3 + 1) * h, 0x9a);
  for (let y = 0; y < h; y++) rows[y * (w * 3 + 1)] = 0;
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}

const RELS = `<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.emf"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image2.png"/></Relationships>`;
/** A Word file whose second paragraph holds an EMF (no browser draws it) and then a PNG, as a pasted chart leaves them. */
function emfThenPng(first = "image1.emf") {
  const doc = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document ${NS}><w:body><w:p><w:r><w:t>Gulf report</w:t></w:r></w:p><w:p>${drawing(1, "rId1", 914400, 457200, ' descr="Vector chart"')}${drawing(2, "rId2", 1905000, 952500, ' title="q3-chart.png"')}</w:p><w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr></w:body></w:document>`;
  return zipOf({
    "[Content_Types].xml": `<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="emf" ContentType="image/x-emf"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>`,
    "_rels/.rels": `<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>`,
    "word/document.xml": doc,
    "word/_rels/document.xml.rels": RELS.replace("image1.emf", first),
    [`word/media/${first}`]: Buffer.from([0x01, 0x00, 0x00, 0x00, 0x6c, 0x00, 0x00, 0x00]),
    "word/media/image2.png": tinyPng(200, 100),
  });
}

describe("Layer 2 · M2: attribute text as XML means it", () => {
  test("character references decoded, decimal and hex, before nothing else: `&amp;#10;` is never decoded twice", () => {
    assert.equal(D.unxml("Line one&#10;Line two"), "Line one\nLine two");
    assert.equal(D.unxml("a&#x9;b&#X41;"), "a\tb&#X41;", "hex is `&#x`, lower case, as XML writes it");
    assert.equal(D.unxml("caf&#233; &#x1F600;"), "café 😀", "past the BMP too");
    assert.equal(D.unxml("&amp;#10;"), "&#10;", "an escaped ampersand stays the five characters it stands for");
    assert.equal(D.unxml("&#38;lt;"), "&lt;", "what a reference decodes to is never decoded again");
    assert.equal(D.unxml("&quot;Q3 &amp; Q4&quot; &lt;b&gt; &apos;x&apos;"), `"Q3 & Q4" <b> 'x'`);
  });

  test("a reference to what XML cannot hold is left as written: NUL, controls, surrogates, past U+10FFFF, U+FFFE", () => {
    for (const r of ["&#0;", "&#1;", "&#x1F;", "&#xD800;", "&#xDFFF;", "&#x110000;", "&#xFFFE;", "&#99999999999;"]) assert.equal(D.unxml(`a${r}b`), `a${r}b`, r);
    assert.equal(D.unxml("&#13;&#x20;"), "\r ");
    assert.equal(D.unxml("no entities"), "no entities");
    assert.equal(D.unxml("&unknown; &#; &#x;"), "&unknown; &#; &#x;");
  });
});

describe("Layer 2 · pictures counted as the engine counts them", () => {
  test("[EMF, PNG]: both counted (raw index 0 and 1); the reader draws only the PNG and keeps its index 1", async () => {
    const bytes = emfThenPng();
    const refs = await D.docxPictureRefs(bytes);
    assert.deepEqual(
      refs.get(1).map((p) => [p.imageIndex, p.part, p.cx, p.cy]),
      [
        [0, "word/media/image1.emf", 914400, 457200],
        [1, "word/media/image2.png", 1905000, 952500],
      ],
    );
    let every = null;
    const drawn = await D.docxPictures(bytes, undefined, (all) => (every = all));
    assert.deepEqual(
      drawn.get(1).map((p) => [p.imageIndex, p.part, p.mime]),
      [[1, "word/media/image2.png", "image/png"]],
      "never renumbered after the EMF is left out",
    );
    assert.deepEqual([...every], [...refs], "told of the EMF too: a copy never drawn is still a copy");
    const doc = { hash: "h", pictures: refs, blocks: [] };
    const at = (block, imageIndex) => O.pictureFollowed(doc, { block, imageIndex, part: "word/media/image2.png" }, doc);
    assert.deepEqual(at(1, 1), { block: 1, imageIndex: 1 });
    assert.equal(at(1, 0), null, "a part at another place is not it");
    assert.equal(at(0, 1), null);
  });

  test("a part whose ending every object inherits is no picture type: left out, as an EMF is", async () => {
    for (const first of ["image1.constructor", "image1.__proto__"]) {
      const drawn = await D.docxPictures(emfThenPng(first));
      assert.deepEqual(
        drawn.get(1).map((p) => [p.imageIndex, p.part, p.mime]),
        [[1, "word/media/image2.png", "image/png"]],
        first,
      );
    }
  });

  test("a fallback's copy, an external picture and one with no size take no index; the next one counts on", () => {
    const xml = `<w:document ${NS}><w:body><w:p><mc:AlternateContent><mc:Choice>${drawing(1, "rId2", 10, 10)}</mc:Choice><mc:Fallback>${drawing(9, "rId2", 10, 10)}</mc:Fallback></mc:AlternateContent>${drawing(2, "rId3", 10, 10)}${drawing(3, "rId2", 0, 10)}${drawing(4, "rId1", 20, 10)}</w:p></w:body></w:document>`;
    const rels = RELS.replace("</Relationships>", '<Relationship Id="rId3" TargetMode="External" Target="https://x.y/z.png"/></Relationships>');
    const { pictures } = D.parseDocxDrawings(xml, rels);
    assert.deepEqual(
      pictures.get(0).map((p) => [p.imageIndex, p.part]),
      [
        [0, "word/media/image2.png"],
        [1, "word/media/image1.emf"],
      ],
    );
  });

  test("M1: a picture's own description (`descr`) apart from its title: a title alone never stands in for alt text", () => {
    const xml = `<w:document ${NS}><w:body><w:p>${drawing(1, "rId2", 10, 10, ' descr="Q3&#10;chart &amp; notes" title="ignored.png"')}${drawing(2, "rId2", 10, 10, ' title="IMG_2041.png"')}${drawing(3, "rId2", 10, 10, ' descr="" title="Map"')}</w:p></w:body></w:document>`;
    const [a, b, c] = D.parseDocxDrawings(xml, RELS).pictures.get(0);
    assert.deepEqual([a.descr, a.alt], ["Q3\nchart & notes", "Q3\nchart & notes"]);
    assert.deepEqual([b.descr, b.alt], ["", "IMG_2041.png"], "Alt text shows nothing, never the file's name");
    assert.deepEqual([c.descr, c.alt], ["", "Map"]);
  });
});

describe("Layer 2 · the ops staged for a picture", () => {
  const t = { block: 3, imageIndex: 1, part: "word/media/image2.png" };
  test("resize: one op naming the picture, its index (0 too) and its part; para_id and expected_hash only where given", () => {
    assert.deepEqual(O.updateImageOps(t, { width_emu: 3_048_000, height_emu: 1_524_000 }), [
      { op: "docx_update_image", block_index: 3, image_index: 1, expect_part: "word/media/image2.png", width_emu: 3_048_000, height_emu: 1_524_000 },
    ]);
    assert.deepEqual(O.updateImageOps({ ...t, imageIndex: 0, paraId: "1A2B3C4D", expectedHash: "abc" }, { width_emu: 952_500 }), [
      { op: "docx_update_image", block_index: 3, image_index: 0, expect_part: "word/media/image2.png", para_id: "1A2B3C4D", expected_hash: "abc", width_emu: 952_500 },
    ]);
    for (const bad of [0, -1, 1.5, O.MAX_COORD_EMU + 1, NaN]) assert.deepEqual(O.updateImageOps(t, { width_emu: bad }), [], String(bad));
    assert.deepEqual(O.updateImageOps(t, {}), [], "nothing to change: nothing staged");
    assert.deepEqual(O.updateImageOps({ ...t, block: -1 }, { width_emu: 9525 }), []);
    assert.deepEqual(O.updateImageOps({ ...t, imageIndex: 0.5 }, { width_emu: 9525 }), []);
    assert.deepEqual(O.updateImageOps({ ...t, part: "" }, { width_emu: 9525 }), []);
  });

  test('alt text: left out keeps it; "" (or words that clean to nothing) is sent as "", never dropped; cleaned and cut as the engine takes it', () => {
    const alt = (s) => O.updateImageOps(t, { alt_text: s })[0]?.alt_text;
    assert.equal("alt_text" in O.updateImageOps(t, { width_emu: 9525 })[0], false, "undefined: the description stays as it is");
    assert.equal(alt(""), "");
    assert.equal(alt("   "), "", "spaces alone clear it too");
    assert.equal(alt("\u0001\u0008"), "", "control characters alone clear it");
    assert.equal(alt("  Q3 chart "), "Q3 chart");
    assert.equal(alt("a\u0000b\u000bc\ufffed\ud800e"), "abcde", "characters XML cannot hold dropped, never the whole text refused");
    assert.equal(alt("tab\there\nline"), "tab\there\nline", "tab and newline are XML's");
    assert.equal([...alt("😀".repeat(1100))].length, O.ALT_TEXT_MOST, "1024 characters, counted as characters");
    assert.equal(O.altTextOf("x".repeat(1023) + " y"), "x".repeat(1023), "cut, then trimmed");
  });

  test("delete: one op naming the picture and its part", () => {
    assert.deepEqual(O.deleteImageOps({ ...t, paraId: "00AB" }), [{ op: "docx_delete_image", block_index: 3, image_index: 1, expect_part: "word/media/image2.png", para_id: "00AB" }]);
    assert.deepEqual(O.deleteImageOps({ ...t, part: "" }), []);
  });

  const page = 9_026 * 635;
  const PX = 9525;

  test("a corner drag's size: the file's own size by the share it was dragged, proportions kept, held between 32px and the page's text", () => {
    assert.deepEqual(O.pictureSizeEmu(1_905_000, 952_500, 200, 320, page), { width_emu: 320 * PX, height_emu: 160 * PX }, "drawn at its own size: the pixels dragged are the file's");
    assert.deepEqual(O.pictureSizeEmu(1_905_000, 952_500, 200, 4, page), { width_emu: 32 * PX, height_emu: 16 * PX }, "held at 32px");
    assert.equal(O.pictureSizeEmu(1_905_000, 952_500, 200, 5000, page).width_emu, page, "held at the page's text width");
    assert.equal(O.pictureSizeEmu(1_905_000, 952_500, 200, 5000, Infinity).width_emu, O.DOC_TEXT_WIDTH_EMU, "no width said: the engine's default");
    assert.equal(O.pictureSizeEmu(1_905_000, 952_500, 200, 5000, 864 * PX).width_emu, 864 * PX, "a landscape page's text is wider than the default: its own width holds");
    assert.equal(O.pictureSizeEmu(0, 952_500, 200, 320, page), null);
    assert.equal(O.pictureSizeEmu(1_905_000, 952_500, 200, NaN, page), null);
    assert.equal(O.pictureSizeEmu(1_905_000, 952_500, 0, 320, page), null, "not drawn: nothing to scale from");
  });

  test("P1-1: a picture drawn smaller than the file has it (a phone, a side panel) is scaled from the file's size, never set to the pixels drawn", () => {
    // A 602px photo on a phone, drawn 334px wide: 3px in took 45% off the file, and no drag out could give it back.
    const [cx, cy] = [602 * PX, 401 * PX];
    assert.deepEqual(O.pictureSizeEmu(cx, cy, 334, 334, page), { width_emu: cx, height_emu: cy }, "not dragged: the very same size");
    const nudge = O.pictureSizeEmu(cx, cy, 334, 331, page);
    assert.equal(nudge.width_emu, Math.round((cx * 331) / 334), "3px of 334 is 1% of the file's width too");
    assert.ok(nudge.width_emu > cx * 0.98, String(nudge.width_emu / PX));
    assert.ok(Math.abs(nudge.width_emu / nudge.height_emu - cx / cy) < 0.001, "in proportion");
    // Drawn smaller, room left in the file's page: a drag out grows it.
    const out = O.pictureSizeEmu(400 * PX, 200 * PX, 222, 278, page);
    assert.equal(out.width_emu, Math.round((400 * PX * 278) / 222));
    assert.ok(out.width_emu > 400 * PX && out.width_emu < page);
    // One already past a bound is never pushed back across it by a drag the other way.
    assert.equal(O.pictureSizeEmu(900 * PX, 300 * PX, 600, 604, page).width_emu, 900 * PX, "wider than the page's text, dragged out: it stays");
    assert.equal(O.pictureSizeEmu(20 * PX, 20 * PX, 20, 15, page).width_emu, 20 * PX, "narrower than 32px, dragged in: it stays");
  });

  /** A width `pictureCssWidth` gives, as the browser works it out where the page's column is `col` px at 100%. */
  const drawnAt = (css, col) => {
    const m = /^max\(64px, min\((\d+)px, calc\(var\(--dlv-pic-col, 100000px\) \* ([\d.]+)\)\)\)$/.exec(css);
    return m ? Math.max(64, Math.min(Number(m[1]), col * Number(m[2]))) : Number(/^(\d+)px$/.exec(css)[1]);
  };

  test("a page narrower than its paper draws every picture at one scale, so a drag there lands where the finger left it", () => {
    const text = page / PX;
    const w = (px, col, emu = page) => drawnAt(O.pictureCssWidth(px * PX, emu), col);
    assert.equal(w(480, 624), 480, "a column as wide as the text: its own size");
    assert.equal(w(480, 5000), 480, "never larger than the file has it");
    assert.equal(w(480, 624, 624 * PX), 480, "just as wide takes nothing off, to the last fraction of a pixel");
    assert.ok(Math.abs(w(480, 334) - (480 * 334) / text) < 0.01);
    assert.equal(O.pictureCssWidth(300 * PX, null), O.pictureCssWidth(300 * PX, O.DOC_TEXT_WIDTH_EMU), "no page size said: the engine's default");
    assert.equal(O.pictureCssWidth(20 * PX, page), "20px", "an icon keeps its own size");
    // Drawn, dragged, written and drawn again: the width let go of is the width that stays.
    const from = w(480, 334);
    const to = from - 70;
    assert.ok(Math.abs(w(O.pictureSizeEmu(480 * PX, 256 * PX, from, to, page).width_emu / PX, 334) - to) < 0.6, "no spring back to the column's width (a file's whole pixel is half of one here)");
  });

  test("the corner stays under the pointer whatever the picture's size and the page's (itm_01MAHTT215 4a)", () => {
    const drawn = (emu, col) => drawnAt(O.pictureCssWidth(emu, page), col);
    /** A picture `px` wide in the file, dragged on a page whose column is `col` from `from` drawn wide to `to`. */
    const drag = (px, from, to, col) => O.pictureSizeEmu(px * PX, (px * PX) / 2, from, to, page, col);
    for (const [px, from, to, col, what] of [
      [40, 40, 100, 334, "an icon dragged out on a phone"],
      [40, 40, 60, 334, "an icon, still one"],
      [110, 64, 34, 334, "held at 64px, dragged in"],
      [110, 64, 90, 334, "held at 64px, dragged out"],
      [480, 257, 187, 334, "a photo dragged in"],
      [480, 257, 50, 334, "a photo dragged down to an icon"],
      [900, 334, 274, 334, "wider than the text, on a phone"],
      [900, 624, 574, 624, "wider than the text, on a desktop"],
      [900, 624, 574, 5000, "a column wider than the text"],
      [200, 200, 320, 624, "at its own size"],
    ]) {
      const size = drag(px, from, to, col);
      assert.ok(Math.abs(drawn(size.width_emu, col) - to) < 1, `${what}: ${drawn(size.width_emu, col)} for ${to}`);
      assert.ok(Math.abs(size.width_emu / size.height_emu - 2) < 0.001, `${what}: in proportion`);
    }
    // What a drag never does, as without the column.
    assert.deepEqual(drag(110, 64, 64, 334), { width_emu: 110 * PX, height_emu: 55 * PX }, "not dragged: the very same size");
    for (const col of [334, 624]) assert.equal(drag(900, col, 700, col).width_emu, 900 * PX, "wider than the text, dragged out: it stays");
    assert.equal(drag(20, 20, 15, 334).width_emu, 20 * PX, "narrower than 32px, dragged in: it stays");
    assert.equal(drag(200, 107, 4, 334).width_emu, 32 * PX, "held at 32px");
    assert.equal(drag(200, 107, 5000, 334).width_emu, page, "held at the text's width");
    // Drawn narrower than the rule says (an indent, a zoomed page's edge): dragged out it never shrinks.
    assert.equal(drag(500, 450, 460, 624).width_emu, 500 * PX);
    // No column measured: the plain share, as before.
    for (const col of [undefined, NaN, 0, -1]) assert.deepEqual(drag(400, 222, 278, col), O.pictureSizeEmu(400 * PX, 200 * PX, 222, 278, page));
  });

  test("P2-A: the column pictures are drawn against is the page's at 100%, so a zoom never shrinks them as it enlarges the words", () => {
    // 1000px of window: 958px for the page. Read off the page at 200% the column was 255px, and a 240px picture shrank.
    assert.equal(O.pictureColumn(958, 0, 192), 624, "the whole sheet, less its margins");
    assert.equal(O.pictureColumn(700, 0, 128), 540, "a narrower sheet keeps the ground beside it");
    assert.equal(O.pictureColumn(390, 16, 40), 334, "a phone's page has margins of its own");
    // The two numbers are the stylesheet's.
    const css = raw("docs-parity.css");
    assert.ok(css.includes(`--dlv-docs-page:min(${O.PAPER_PX}px, calc(100% - ${O.PAPER_GROUND_PX}px))`), "the paper and its ground, as the page is drawn");
    // Nothing it is worked out from changes with the zoom; what stands on a picked picture is placed again when it does.
    const src = code("DocumentEditor.tsx");
    const fit = src.slice(src.indexOf("function fitPictures("), src.indexOf("function pictureFrame("));
    assert.match(fit, /const room = el\?\.parentElement\?\.clientWidth;/);
    assert.doesNotMatch(fit, /el\.clientWidth|el\.offsetWidth/, "never the page's own width, which the zoom changes");
    assert.match(fit, /createEffect\(\s*zoom,\s*\(\) => \{\s*const frame = requestAnimationFrame\(\(\) => \{\s*fitPictures\(\);\s*placeChrome\(\);/);
    assert.match(fit, /ro\.observe\(article\.parentElement\)/);
  });

  test("P2-B: a file that turns its page: each picture is drawn against, and dragged no wider than, its own section's text", async () => {
    const [portrait, landscape] = [624 * PX, 864 * PX];
    const pic = (id, cx) => drawing(id, "rId1", cx, Math.round(cx / 2));
    const body = [
      para(pic(1, portrait)), // 0: portrait, as wide as its text
      para(words("Turned from here."), section(12240, 15840)), // 1: ends the portrait section, and is in it
      para(pic(2, landscape)), // 2: a narrow section between them
      para("", section(12240, 15840, 2880, section(20000, 15840))), // 3
      para(pic(3, landscape)), // 4: landscape, the last
      section(15840, 12240),
    ].join("");
    const bytes = docxOf(body, tinyPng(200, 100));
    const drawn = await D.docxPictures(bytes);
    assert.deepEqual([...drawn].map(([b, [p]]) => [b, p.textWidthEmu / PX]), [[0, 624], [2, 432], [4, 864]], "a tracked change's old page is never read");
    assert.equal(await D.docxTextWidthEmu(bytes), landscape, "a new picture is still fitted as the engine fits it: to the last section");
    // On a full desktop page (a 624px column): the portrait picture its own size (it was drawn 451px), the landscape one
    // as wide as the column. Dragged out, the portrait one stops at its text (864px was written).
    const [first] = drawn.get(0);
    assert.equal(drawnAt(O.pictureCssWidth(first.cx, first.textWidthEmu), 624), 624);
    assert.equal(Math.round(drawnAt(O.pictureCssWidth(landscape, drawn.get(4)[0].textWidthEmu), 624)), 624);
    assert.equal(O.pictureSizeEmu(300 * PX, 150 * PX, 300, 5000, first.textWidthEmu).width_emu, portrait);
    // A section that says no page, and a block past the last one said: the engine's default, never another section's.
    const { sections } = D.parseDocxDrawings(`<w:document><w:body><w:p><w:pPr><w:sectPr/></w:pPr></w:p><w:p/>${section(12240, 15840)}</w:body></w:document>`, null);
    assert.deepEqual([0, 1].map((b) => D.textWidthAt(sections, b)), [null, portrait]);
    assert.equal(D.textWidthAt([], 0), null);
  });

  test("V1: a picked picture's tools stand inside it, else beside it, across it only with no room either side", () => {
    const tools = { width: 132, height: 36 };
    const room = { left: 100, right: 900 };
    const at = (l, t, w, h, o = {}) => C.pictureToolsPlace({ left: l, top: t, right: l + w, bottom: t + h }, tools, room, { rtl: false, corner: o.rtl ? "left" : "right", reach: 16, gap: 16, ...o });
    assert.equal(at(200, 100, 480, 256), "in");
    assert.equal(at(200, 100, 148, 52), "after", "just wide and tall enough, but its corner would share their press");
    assert.equal(at(200, 100, 148, 80), "in", "taller, the two are apart");
    assert.equal(at(200, 100, 170, 52), "in", "wider, the two are apart");
    assert.equal(at(200, 100, 170, 52, { corner: "left" }), "after", "its corner under its tools (right aligned): only height parts them");
    assert.equal(at(200, 100, 90, 48), "after", "too small: beside it, where no words are");
    assert.equal(at(700, 100, 190, 30), "before", "no room at its end");
    assert.equal(at(700, 100, 190, 30, { rtl: true }), "after", "right to left, its end is its left");
    assert.equal(at(200, 100, 40, 40, { rtl: true }), "before", "right to left, no room at its end");
    assert.equal(at(110, 100, 780, 30), "over", "as wide as the page and too low: across it");
  });

  test("the corner a picture is dragged by is on the side it is free to grow to, so it stays under the pointer", () => {
    for (const a of ["start", "left", "justify", "-webkit-auto"]) assert.deepEqual(C.dragCorner(a, false), { side: "right", by: 1 }, a);
    for (const a of ["right", "end"]) assert.deepEqual(C.dragCorner(a, false), { side: "left", by: -1 }, `${a}: held at the right`);
    for (const a of ["start", "right", "justify"]) assert.deepEqual(C.dragCorner(a, true), { side: "left", by: -1 }, `right to left, ${a}`);
    for (const a of ["left", "end"]) assert.deepEqual(C.dragCorner(a, true), { side: "right", by: 1 }, `right to left but held at the left, ${a}`);
    assert.deepEqual(C.dragCorner("center", false), { side: "right", by: 2 }, "both its sides move");
    assert.deepEqual(C.dragCorner("center", true), { side: "left", by: -2 });
  });

  test("V3: the Alt text panel stands beside its picture, inside the page where that is wide enough; else in it; under it last", () => {
    const shown = { left: 16, top: 170, right: 1413, bottom: 870 };
    const page = { left: 307, right: 1123 };
    const box = (l, t, w, h) => ({ left: l, top: t, right: l + w, bottom: t + h });
    const wide = C.altPanelPlace(box(403, 305, 480, 256), 120, page, shown, false);
    assert.deepEqual(wide, { place: "after", left: 899, top: 303, width: 320 }, "past its end, level with its ring");
    const kept = C.altPanelPlace(box(403, 305, 360, 192), 120, page, shown, false);
    assert.deepEqual([kept.place, kept.left + kept.width], ["after", 1099], "320 wide, inside the page");
    // A tablet upright: narrow, in the page's own margin, before it ever covers the picture being described.
    const tablet = C.altPanelPlace(box(96, 271, 480, 256), 140, { left: 32, right: 792 }, { left: 16, top: 140, right: 808, bottom: 1130 }, false);
    assert.deepEqual([tablet.place, tablet.left, tablet.width], ["after", 592, 188]);
    assert.equal(792 - (tablet.left + tablet.width), C.ALT_PANEL.edge);
    // The whole width of a tablet's page: inside the picture, where its tools were.
    assert.deepEqual(C.altPanelPlace(box(80, 300, 674, 360), 140, { left: 16, right: 818 }, { left: 16, top: 80, right: 818, bottom: 1100 }, false), { place: "in", left: 88, top: 308, width: 320 });
    // At the page's end (right aligned): before it.
    assert.equal(C.altPanelPlace(box(900, 300, 190, 100), 120, page, { ...shown, right: 1130 }, false).place, "before");
    // Right to left: its end is its left.
    const rtl = C.altPanelPlace(box(547, 305, 480, 256), 120, page, shown, true);
    assert.deepEqual([rtl.place, rtl.left + rtl.width], ["after", 531]);
    // A small picture on a narrow page: under it, inside what is shown.
    const narrow = { left: 16, top: 80, right: 344, bottom: 700 };
    const under = C.altPanelPlace(box(120, 300, 100, 60), 120, { left: 8, right: 352 }, narrow, false);
    assert.equal(under.place, "under");
    assert.ok(under.left >= narrow.left && under.left + under.width <= narrow.right && under.top > 360, JSON.stringify(under));
    // A tall one scrolled: level with the top of what is shown, never past its foot.
    assert.equal(C.altPanelPlace(box(403, -400, 480, 1400), 120, page, shown, false).top, 170);
    assert.equal(C.altPanelPlace(box(403, -400, 480, 600), 120, page, shown, false).top, 200 + 2 - 120);
  });

  test("P2-5: how far a bar is moved to stand inside its page, in the pixels it was measured in", () => {
    const room = { left: 100, right: 500 };
    assert.equal(C.shiftInside({ left: 120, right: 300 }, room), 0);
    assert.equal(C.shiftInside({ left: 420, right: 560 }, room), -60);
    assert.equal(C.shiftInside({ left: 80, right: 200 }, room), 20);
    assert.equal(C.shiftInside({ left: 80, right: 700 }, room), 20, "wider than its room: its start is what shows");
  });
});

describe("Layer 2 · through the real engine", async () => {
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const apply = (bytes, ops) => new Uint8Array(glue.apply_operations(bytes, J(ops)));
  const png = tinyPng(1200, 640);

  test("resize, alt text set and cleared (descr gone, never the title), delete: each read back as the editor reads it", async () => {
    let b = glue.create_blank("docx");
    b = apply(b, [{ op: "docx_replace_paragraph_text", block_index: 0, expect_text: "", new_text: "Regional review" }]);
    b = apply(b, O.insertImageOps(0, O.base64Of(png), { width_emu: 1_200 * 9525, height_emu: 640 * 9525 }));
    let refs = await D.docxPictureRefs(b);
    const [p] = refs.get(1);
    assert.deepEqual([p.imageIndex, p.descr], [0, ""]);
    const t = { block: 1, imageIndex: 0, part: p.part };

    const size = O.pictureSizeEmu(p.cx, p.cy, 334, 178, 9_026 * 635);
    b = apply(b, O.updateImageOps(t, size));
    refs = await D.docxPictureRefs(b);
    assert.deepEqual([refs.get(1)[0].cx, refs.get(1)[0].cy], [size.width_emu, size.height_emu], "the file's own extent");

    b = apply(b, O.updateImageOps(t, { alt_text: "Q3 bars & notes" }));
    assert.equal((await D.docxPictureRefs(b)).get(1)[0].descr, "Q3 bars & notes");
    b = apply(b, O.updateImageOps(t, { alt_text: "Bars by region\n\nDescription automatically generated" }));
    assert.equal((await D.docxPictureRefs(b)).get(1)[0].descr, "Bars by region\n\nDescription automatically generated", "its lines kept (P2-2)");
    b = apply(b, O.updateImageOps(t, { alt_text: "" }));
    const cleared = (await D.docxPictureRefs(b)).get(1)[0];
    assert.deepEqual([cleared.descr, cleared.part], ["", p.part], "cleared, the same picture");

    // The part checked: a picture that moved under the edit is refused, never another one changed in its place.
    assert.throws(() => apply(b, O.updateImageOps({ ...t, part: "word/media/image9.png" }, { alt_text: "x" })));
    assert.throws(() => apply(b, O.deleteImageOps({ ...t, imageIndex: 1 })));

    b = apply(b, O.deleteImageOps(t));
    assert.equal((await D.docxPictureRefs(b)).size, 0, "gone, its paragraph with it");
  });

  test("a picture deleted beside two copies of another, by the engine: words kept for one copy are offered to it alone (itm_01MAJWFH 1)", async () => {
    const body = (list) => `<w:p>${list.map(([rid, id]) => (id === null ? drawing(1, rid, 914400, 457200).replace('<wp:docPr id="1"', "<wp:docPr") : drawing(id, rid, 914400, 457200))).join("")}</w:p>`;
    const file = (list) => {
      const types = `<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>`;
      return zipOf({
        "[Content_Types].xml": types,
        "_rels/.rels": `<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>`,
        "word/document.xml": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document ${NS}><w:body>${body(list)}${section(12240, 15840)}</w:body></w:document>`,
        "word/_rels/document.xml.rels": RELS.replace("image1.emf", "image1.png"),
        "word/media/image1.png": tinyPng(20, 10),
        "word/media/image2.png": tinyPng(200, 100),
      });
    };
    const [Y, X] = ["rId1", "rId2"];
    /** Words kept for picture `at`; picture `gone` deleted; the ids (or places) of those they are offered to. */
    const after = async (list, at, gone) => {
      const b = file(list);
      const were = (await D.docxPictures(b)).get(0);
      const target = (p) => ({ block: 0, imageIndex: p.imageIndex, part: p.part, paraId: "B" });
      const are = (await D.docxPictures(apply(b, O.deleteImageOps({ ...target(were[gone]), paraId: undefined })))).get(0);
      assert.equal(are.length, were.length - 1);
      const kept = { at: target(were[at]), were: docOf("h1", ["B", were]) };
      return are.filter((p) => O.keptAltFit(kept, target(p), docOf("h2", ["B", are])) === "same").map((p) => p.drawingId ?? p.imageIndex);
    };
    assert.deepEqual((await D.docxPictures(file([[Y, 7], [X, 8], [X, null]]))).get(0).map((p) => p.drawingId), ["7", "8", null], "read off `wp:docPr`");
    assert.deepEqual(await after([[Y, 7], [X, 8], [X, 9]], 1, 0), ["8"], "Y deleted");
    assert.deepEqual(await after([[X, 8], [X, 9]], 0, 1), ["8"], "the second copy deleted");
    assert.deepEqual(await after([[X, 8], [X, 9]], 0, 0), [], "the first deleted");
    for (const id of [8, null]) {
      assert.deepEqual(await after([[Y, 7], [X, id], [X, id]], 1, 0), [], "no id of its own: nobody's");
      assert.deepEqual(await after([[X, id], [X, id]], 0, 1), []);
    }
  });

  test("[EMF, PNG]: the PNG edited at raw index 1 (its part checked); the EMF untouched", async () => {
    let b = emfThenPng();
    b = apply(b, O.updateImageOps({ block: 1, imageIndex: 1, part: "word/media/image2.png" }, { width_emu: 952_500, alt_text: "Q3 chart" }));
    const [emf, pngRef] = (await D.docxPictureRefs(b)).get(1);
    assert.deepEqual([emf.cx, emf.descr], [914400, "Vector chart"], "the EMF as it was");
    assert.deepEqual([pngRef.cx, pngRef.cy, pngRef.descr], [952_500, 476_250, "Q3 chart"], "one side given keeps its proportions");
    assert.throws(() => apply(b, O.updateImageOps({ block: 1, imageIndex: 0, part: "word/media/image2.png" }, { width_emu: 9525 })), "the drawn index (0) would be the EMF: refused by its part");
  });
});

describe("Layer 2 · the view, read as source", () => {
  const src = code("DocumentEditor.tsx");
  const css = raw("docs-parity.css");
  const tools = src.slice(src.indexOf("const editTools = () => ("), src.indexOf("const ruler = () => ("));

  test("Part C: under a finger Insert image sits beside Link, after B, I and U and before Strikethrough; never a second in Insert", () => {
    const format = tools.slice(tools.indexOf('<ToolGroup label="Format">'), tools.indexOf('<ToolGroup label="Align"'));
    const link = format.indexOf("<Show when={coarse()}>{linkTool()}</Show>");
    const image = format.indexOf('class="dlv-tool is-icon dlv-docs-imagetool"');
    assert.ok(format.indexOf('aria-label="Underline"') < link && link < image && image < format.indexOf('aria-label="Strikethrough"'), "B / I / U / Link / Image / S");
    assert.match(format, /<Show when=\{coarse\(\)\}>\{linkTool\(\)\}<\/Show>\s*<Show when=\{coarse\(\)\}>\s*<button type="button" class="dlv-tool is-icon dlv-docs-imagetool"/);
    const insert = tools.slice(tools.indexOf("<ToolGroup label={DOCS_WORDS.insertGroup}"), tools.indexOf("<Show when={tableAt()}>"));
    assert.doesNotMatch(insert, /dlv-docs-imagetool/, "gone from Insert");
    assert.match(insert, /<Show when=\{!coarse\(\)\}>\{linkTool\(\)\}<\/Show>/, "a mouse's strip unchanged");
    assert.equal((src.match(/dlv-docs-imagetool/g) ?? []).length, 1);
    assert.match(src, /<Show when=\{coarse\(\)\} fallback=\{<>\{styleTools\(\)\}\{formatTools\(\)\}<\/>\}>\{formatTools\(\)\}\{styleTools\(\)\}<\/Show>/, "under a finger the Format group leads, in sight unscrolled; a mouse keeps Docs' order");
  });

  test("Part D-2: over 560px of surface the strip's View only is not drawn beside the bar's Read-only, in the head or at a phone's foot", () => {
    // `[data-strip]` alone, never `.dlv-docs-head [data-strip]`: a phone's strip is drawn at the surface's foot (`StripHome`).
    assert.match(css, /@container dlv \(min-width:561px\)\{\s*\.dlv:has\(\.dlv-save:is\(\.is-readonly,\.is-proposed\)\):has\(\.dlv-office-docwrap\[data-docs\]\) \[data-strip\] \.dlv-view-only\{display:none\}\s*\.dlv:has\(\.dlv-save:is\(\.is-readonly,\.is-proposed\)\):has\(\.dlv-office-docwrap\[data-docs\]\) \[data-strip\] \.dlv-view-only\+\.dlv-office-viewswitch\{margin-inline-start:auto\}\s*\}/);
    assert.match(src, /<StripHome foot=\{phone\(\)\}>/);
    assert.match(raw("../deliverables.css"), /@container dlv \(max-width:560px\)\{\s*\.dlv-save:not\(\.is-error\):not\(\.is-conflict\):not\(\.is-uploading\),[^{}]*\{position:absolute/, "the bar's word is drawn from 561px");
    assert.match(css, /\.dlv \[data-strip\] \.dlv-view-only\+\.dlv-office-viewswitch\{margin-inline-start:4px\}/, "the phone's token keeps its gap");
    assert.match(raw("css/document.css"), /\.dlv-office-docwrap\[data-docs\] \.dlv-cap-pill~\.dlv-office-viewswitch\{margin-inline-start:8px\}/, "the eye's gap unchanged");
    assert.match(src, /<Show when=\{!chromeEdit\(\) && props\.placement !== "compare" && !props\.strip\?\.viewOnlyWhy\?\.\(\)\}>\s*<span class="dlv-view-only">/, "the token is still drawn: a phone shows it");
  });

  test("Part B: a picture keeps its own clicks (no box, no keyboard); picked only in Edit, let go on read only, Pages, Find, Link, a box", () => {
    assert.match(src, /const OWN_CLICKS = "textarea, input, button, \.dlv-marker, \.dlv-doc-table, \.dlv-doc-picwrap";/);
    assert.match(src, /const pictureEditable = \(block: number\) => editable\(\) && !pagesOn\(\) && props\.placement !== "compare" && !lockedAt\(block\);/);
    assert.match(src, /return !!s && \(!pictureEditable\(s\.block\) \|\| findOpen\(\) \|\| !!linkTarget\(\) \|\| !!editing\(\) \|\| !!cellEdit\(\)\);/);
    for (const type of ["pointerdown", "pointerup"]) {
      assert.ok(src.includes(`document.addEventListener("${type}", onPressAway, true);`) && src.includes(`document.removeEventListener("${type}", onPressAway, true);`), type);
    }
    assert.match(src, /if \(\(e\.pointerType === "touch"\) !== \(e\.type === "pointerup"\)\) return;/, "a finger that scrolls the page lets nothing go");
    assert.match(src, /if \(t\?\.closest\?\.\("\.dlv-doc-picwrap\.is-selected, \.dlv-docalt"\)\) return;/);
    // Undo and Redo redraw the pictures: one gone, or with no telling which copy it is, is let go (what it does: below).
    const redrawn = src.slice(src.indexOf("function pictureRedrawn("), src.indexOf("const onPressAway = "));
    assert.match(redrawn, /const to = pictureFollowed\(s\.seen, s, docSeen\);\s*const drawn = to && next\.get\(to\.block\)\?\.find\(\(p\) => p\.imageIndex === to\.imageIndex\);/);
    assert.match(redrawn, /if \(!to \|\| !drawn\) \{\s*pickBecame\.set\(s, null\);\s*clearPicture\(\);\s*if \(focusLost\(\)\) focusPaper\(\);\s*return;/);
    assert.match(src, /setPictures\(next\);\s*picturesRead\(bytes\);\s*docSeen = seen;\s*pictureRedrawn\(next\);/);
    // The row reads its pictures where it draws them: taken as a value, each edit was drawn one step late.
    assert.match(src, /<Show when=\{pics\(\)\}>\{\(list\) => pictureRow\(b, list\)\}<\/Show>/);
    assert.match(src, /const pictureRow = \(b: DocBlock, list: \(\) => readonly DrawnPicture\[\]\) => \([\s\S]{0,200}<For each=\{list\(\)\}>/);
  });

  test("Part B: Delete and Backspace delete the picked picture (one step), Escape lets it go; a drag stages once, on release", () => {
    const keys = src.slice(src.indexOf("const onPictureKey = "), src.indexOf("const placeBar = "));
    assert.match(keys, /\(e\.key === "Delete" \|\| e\.key === "Backspace"\) && !e\.metaKey && !e\.ctrlKey && !e\.altKey/);
    assert.match(keys, /if \(!e\.repeat && !resizing\) void deletePicture\(\);/);
    assert.match(keys, /if \(resizing\) cancelResize\(\);\s*else clearPicture\(\);/);
    assert.match(src, /el\.setPointerCapture\?\.\(e\.pointerId\);/);
    assert.match(src, /onPointerUp=\{\(e\) => endResize\(e, true\)\}/);
    assert.match(src, /onPointerCancel=\{\(e\) => endResize\(e, false\)\}/);
    assert.match(src, /onLostPointerCapture=\{\(e\) => endResize\(e, false\)\}/, "P2-7: a capture taken away ends the drag");
    assert.match(src, /function startResize\([^)]*\): void \{\s*if \(resizing\) return;/, "P2-7: a second finger takes no drag over");
    assert.match(src, /if \(own && resizing\?\.wrap === own\) cancelResize\(\);/, "drawn anew under a drag: the drag ends");
    const handle = src.slice(src.indexOf('class="dlv-doc-pichandle"'), src.indexOf("onPointerDown={(e) => startResize("));
    assert.match(handle, /data-no-swipe-back=""/, "P2-1: never the phone's swipe back");
    assert.equal((src.match(/updateImageOps\(t, size\)/g) ?? []).length, 1, "one stage per drag");
    assert.match(src, /resizeFrame = requestAnimationFrame\(/, "one redraw a frame");
    assert.match(src, /by: cornerOf\(wrapEl\)\.by,/);
    assert.match(src, /\(\(e\.clientX - r\.x\) \/ r\.scale\) \* r\.by\)/, "measured on the screen, so any zoom is taken out");
  });

  test("P1-1: the drag is scaled from the file's size and says the file's pixels; the width drawn is never written", () => {
    assert.match(src, /pictureSizeEmu\(r\.cx, r\.cy, r\.w0, to, r\.most, r\.col\)/);
    assert.match(src, /col: parseFloat\(article\?\.style\.getPropertyValue\("--dlv-pic-col"\) \?\? ""\) \|\| undefined,/, "against the column it is drawn in");
    assert.match(src, /most: p\.textWidthEmu \?\? DOC_TEXT_WIDTH_EMU,/, "P2-B: no wider than its own section");
    assert.match(src, /Math\.round\(d\.width_emu \/ EMU_PER_PX\)\} × /);
    assert.match(src, /style=\{\{ width: pictureCssWidth\(live\(\)\?\.width_emu \?\? heldWidth\(b\.block_index, p\) \?\? p\.cx, p\.textWidthEmu\), "aspect-ratio"/, "dragged and at rest it is drawn by one rule");
    // M-1: its section's text width is read with it, before it can be dragged.
    const read = src.slice(src.indexOf("void docxPictures(bytes"), src.indexOf("setPictures(next);"));
    assert.match(read, /fitPictures\(\);[\s\S]*textWidthEmu: p\.textWidthEmu/);
  });

  test("Part B: Alt text edits the description alone, in a box that keeps its lines; Enter saves, Shift+Enter is a line, Escape and Cancel let the words go", () => {
    assert.match(src, /altNow = \{ was: p\.descr, text: text \?\? kept \?\? p\.descr \};/);
    assert.match(src, /updateImageOps\(t, \{ alt_text: text \}\)/);
    const box = src.slice(src.indexOf("const altPanel = (foot: boolean) => ("), src.indexOf("const findBar = () => ("));
    assert.match(box, /<textarea\s+ref=\{mountAlt\}/);
    assert.ok(box.length > 0, "a textarea (P2-2): an input would join its lines");
    assert.match(box, /if \(e\.key === "Enter" && !e\.shiftKey\) \{\s*e\.preventDefault\(\);\s*if \(!e\.repeat\) void saveAlt\(\);\s*\} else if \(e\.key === "Escape"\)/);
    assert.match(src, /function closeAlt\(\): void \{\s*dropAlt\(\);\s*focusPicture\(\);\s*\}/);
    // Untouched words are never rewritten (their spaces and lines as the file has them).
    assert.match(src, /if \(!altNow \|\| altNow\.text === altNow\.was\) return null;/);
  });

  test("P2-3: a press elsewhere, another picture, Find or a box saves alt text typed and not saved; so do ⌘S and leaving the page", () => {
    const leave = src.slice(src.indexOf("function leavePicture("), src.indexOf("function selectPicture("));
    assert.ok(leave.indexOf("altUnsaved()") < leave.indexOf("clearPicture()"), "read before it is let go");
    assert.match(leave, /changePicture\(s, DOCS_WORDS\.altText, \(t\) => updateImageOps\(t, \{ alt_text: text \}\), false\)/);
    assert.match(leave, /openAlt\(text\)/, "refused, the words are back in the panel");
    assert.match(src.slice(src.indexOf("const onPressAway = "), src.indexOf("function changePicture(")), /leavePicture\(\);/);
    assert.match(src, /\(off\) => \{\s*if \(off\) leavePicture\(\);/);
    assert.match(src.slice(src.indexOf("function selectPicture("), src.indexOf("function pictureRedrawn(")), /if \(!samePicture\(picNow, next\)\) \{\s*leavePicture\(\);/);
    assert.match(src, /props\.api\.draft\?\.\(commits\.active\(\) \|\|[^;]*\|\| altUnsaved\(\) !== null\);/, "leaving the page asks first meanwhile");
    assert.match(src, /const stageAlt = async \(\) => \{\s*const s = picNow;[\s\S]*?onCleanup\(props\.api\.onFlush\(stageAlt\)\);/);
  });

  test("P2-C: Undo with words typed and not staged stages them first, so it is those it undoes, never the edit before them", () => {
    const view = code("OfficeView.tsx");
    const step = view.slice(view.indexOf("const step = async (s: OfficeEditSession"), view.indexOf("const flow = new OfficeSaveFlow("));
    // Settled before `inFlight` goes up: a picture's edit waits for what is in flight, and is refused by it.
    assert.match(step, /const history = \(redo: boolean\): Promise<void> => \{/);
    assert.match(step, /if \(!before && !draftOpen\) return step\(s, redo\);/, "with none it runs at once, as it did");
    assert.match(step, /await before;\s*const hadDraft = draftOpen;\s*const beforeHeard = heard;\s*const beforeEmpty = empty;\s*await flow\.settle\(s\);\s*if \(hadDraft && \(heard === beforeHeard \? empty === beforeEmpty : refusedSince\(\)\)\) return;\s*await step\(s, redo\);/);
    assert.doesNotMatch(step.slice(step.indexOf("const history =")), /setInFlight/);
    assert.match(step, /if \(disposed \|\| live !== s \|\| !untrack\(canEdit\)\) return;[\s\S]*setInFlight\(\(n\) => n \+ 1\);/, "read again after the wait");
    // A phone's bar: the press never closes the box first, whose words then being staged disabled the button under the tap.
    assert.match(view, /const keepsFocus = \(el: HTMLButtonElement\) =>\s*el\.addEventListener\("mousedown", \(e\) => \{\s*if \(draftOpen\) e\.preventDefault\(\);/);
    assert.equal(view.split(" ref={keepsFocus} disabled=").length - 1, 2, "Undo and Redo, wherever they are drawn");
    // The menus' and the keyboard's Undo are the same one (what it does: office-built-in.test.mjs).
    const own = src.slice(src.indexOf("function undoRedo("), src.indexOf("const toolBlock = "));
    assert.match(own, /void props\.api\.history\(redo\);/);
    assert.doesNotMatch(own, /commitEdit|commitCell|stageAlt/, "nothing staged twice");
  });

  test("P2-D: alt text refused as Find or Link opens is never picked and saved again under it; its words wait for the panel's next opening", () => {
    const leave = src.slice(src.indexOf("function leavePicture("), src.indexOf("function selectPicture("));
    assert.match(leave, /const was: KeptPicture = \{ at: s, were: s\.seen \};\s*altLeaving\.add\(was\);\s*void changePicture\(/, "watched from the moment it is left");
    assert.match(leave, /altLeaving\.delete\(was\);\s*if \(ok\) return;\s*markTwinned\(was, docSeen\);\s*const stands = \(\) => picturesOf === props\.api\.session\.view\.bytes && altReopens\(was, docSeen\);\s*if \(picNow \|\| editNow \|\| cellNow \|\| untrack\(findOpen\) \|\| untrack\(linkTarget\) \|\| !untrack\(\(\) => pictureEditable\(s\.block\)\) \|\| !stands\(\)\) \{\s*altKept = \{ \.\.\.was, text \};\s*return;\s*\}\s*pickPicture\(\{ \.\.\.s, seen: docSeen \}\);/, "the document its words were typed in, not the one they were refused in");
    const open = src.slice(src.indexOf("function openAlt("), src.indexOf("function mountAlt("));
    assert.match(open, /const fit = altKept && picNow \? keptAltFit\(altKept, picNow, picNow\.seen\) : "other";\s*const kept = altKept && fit === "same" \? altKept\.text : null;\s*if \(fit !== "other"\) altKept = null;/);
  });

  test("alt text kept from a refusal is offered to its own picture alone (itm_01MAHTT215 3)", () => {
    const at = { block: 3, imageIndex: 0, part: "word/media/logo.png", paraId: null };
    const one = row([at.part, "1"]);
    const fit = (own, were, now, are) => O.keptAltFit({ at: { ...at, ...own }, were }, { ...at, ...now }, are);
    // No paragraph id: its place in the very same file (Find or Link opened and closed meanwhile).
    const none = (hash) => docOf(hash, [], [], [], [null, one], [null, one]);
    assert.equal(fit({}, none("h1"), {}, none("h1")), "same");
    assert.equal(fit({}, none("h1"), { block: 4 }, none("h1")), "other", "another copy of the logo");
    assert.equal(fit({}, none("h1"), { imageIndex: 1 }, none("h1")), "other");
    // A paragraph put in above: the copy that was at 2 is at 3 now, and the words are nobody's.
    assert.equal(fit({}, none("h1"), {}, none("h2")), "stale");
    assert.equal(fit({}, none(null), {}, none(null)), "stale", "no file as it stood: nothing says it is the same one");
    // An id: followed wherever its paragraph went, never another's.
    const own = { paraId: "B" };
    const were = docOf("h1", ["A"], [], [], ["B", one], ["C", one]);
    const are = docOf("h2", ["A"], ["B", one], [], ["C", one]);
    assert.equal(fit(own, were, { block: 1, paraId: "B" }, are), "same", "moved");
    assert.equal(fit(own, were, { paraId: "C" }, are), "other", "at its old place stands another");
    assert.equal(fit(own, were, { block: 1, paraId: "B", imageIndex: 1 }, are), "other");
    assert.equal(fit(own, were, { block: 1, paraId: "B", part: "word/media/b.png" }, docOf("h2", ["A"], ["B", row(["word/media/b.png", "1"])])), "other");
    // An id two paragraphs share (a copied one) says nothing: its place in the same file does.
    const twice = (hash) => docOf(hash, [], [], [], ["B", one], ["B", one]);
    assert.equal(fit(own, twice("h1"), own, twice("h1")), "same");
    assert.equal(fit(own, twice("h1"), own, twice("h2")), "stale");
    assert.equal(fit(own, twice("h1"), own, docOf("h2", [], [], [], ["B", one])), "stale", "one of the two left: no telling which");
  });

  /** What each picture of `are` (the file since, `hash`) is offered of the words kept for `were`'s at `at`: the places they are offered at. */
  const offered = (were, at, are, hash = "h2") => {
    const target = (p) => ({ block: 1, imageIndex: p.imageIndex, part: p.part, paraId: "B" });
    const kept = { at: target(were[at]), were: docOf("h1", ["A"], ["B", were]) };
    return are.filter((p) => O.keptAltFit(kept, target(p), docOf(hash, ["A"], ["B", are])) === "same").map((p) => p.imageIndex);
  };

  test("one image twice in a paragraph: kept alt text follows its own copy by its drawing's id, whichever other picture goes (itm_01MAJWFH 1)", () => {
    const [Y, X1, X2] = [["y.png", "7"], ["x.png", "8"], ["x.png", "9"]];
    assert.deepEqual(offered(row(Y, X1, X2), 1, row(Y, X1, X2)), [1], "an edit elsewhere takes nothing away, and it is the first copy's alone");
    assert.deepEqual(offered(row(Y, X1, X2), 1, row(X1, X2)), [0], "Y deleted: the first copy where it now stands, never the second at its old place");
    assert.deepEqual(offered(row(X1, X2), 0, row(X1)), [0], "the second deleted: the first keeps its words");
    assert.deepEqual(offered(row(X1, X2), 0, row(X2)), [], "the first deleted: never the second's");
    assert.deepEqual(offered(row(X1, X2), 1, row(X2)), [0], "the second's own words follow it");
    assert.deepEqual(offered(row(X1, X2), 0, row(X2, X1)), [1], "moved past each other");
    assert.deepEqual(offered(row(X1), 0, row(["z.png", "8"])), [], "the same id on another image");
  });

  test("with no drawing id, or one two pictures share, words are offered only in the very same file (itm_01MAJWFH 1, itm_01MAKJ1H M1)", () => {
    for (const [how, y, x1, x2] of [
      ["none", null, null, null],
      ["shared", "7", "8", "8"],
      ["shared by all", "0", "0", "0"],
    ]) {
      const [Y, X1, X2] = [["y.png", y], ["x.png", x1], ["x.png", x2]];
      assert.deepEqual(offered(row(Y, X1, X2), 1, row(Y, X1, X2), "h1"), [1], `${how}: the very same file`);
      assert.deepEqual(offered(row(Y, X1, X2), 1, row(Y, X1, X2)), [], `${how}: a list just like it in a file changed since says nothing`);
      assert.deepEqual(offered(row(Y, X1, X2), 1, row(X1, X2)), [], `${how}: Y deleted, the second copy at the first one's place`);
      assert.deepEqual(offered(row(X1, X2), 0, row(X1)), [], `${how}: one copy left, no telling which`);
      assert.deepEqual(offered(row(Y, X1), 1, row(X1, ["x.png", x2], Y)), [], `${how}: others come`);
    }
    // The other pictures swapped for as many: the count is the same, the list is not.
    assert.deepEqual(offered(row(["y.png"], ["x.png"], ["x.png"]), 1, row(["x.png"], ["x.png"], ["y.png"])), []);
    // An id that was one picture's and is two's now (or the other way round) is no telling either.
    assert.deepEqual(offered(row(["x.png", "8"], ["x.png", "9"]), 0, row(["x.png", "8"], ["x.png", "8"])), []);
    assert.deepEqual(offered(row(["x.png", "8"], ["x.png", "8"]), 0, row(["x.png", "8"], ["x.png", "9"])), []);
    // A picture no browser draws leaves a gap in the places, never a shift.
    const gap = [{ imageIndex: 1, part: "x.png", drawingId: null }];
    assert.deepEqual(offered(gap, 0, gap, "h1"), [1]);
    assert.deepEqual(offered(gap, 0, gap), []);
    assert.deepEqual(offered(gap, 0, row(["x.png"])), []);
    // Not among those drawn: nothing says it is there.
    assert.equal(O.pictureFollowed(docOf("h1", []), { block: 0, imageIndex: 0, part: "x.png" }, docOf("h1", [])), null);
    // Another image gone from after it, or before it: no telling, though it is the one copy.
    assert.deepEqual(offered(row(["x.png"], ["y.png"]), 0, row(["x.png"])), []);
    assert.deepEqual(offered(row(["y.png"], ["x.png"]), 1, row(["x.png"])), []);
  });

  test("one copy deleted, words refused on the next, Undo, the last copy deleted: never offered to the copy now at their place (itm_01MAKJ1H M1)", () => {
    for (const copies of [3, 2])
      for (const [how, ids] of [
        ["none", [null, null, null]],
        ["shared", ["8", "8", "8"]],
        ["each its own", ["7", "8", "9"]],
      ]) {
        // Two that share one: the one left has it alone, so only the drawing between says (the editor's, below).
        if (copies === 2 && how === "shared") continue;
        const own = how === "each its own";
        const all = ids.slice(0, copies).map((id) => ["x.png", id]);
        const file = (hash, list) => docOf(hash, ["A"], ["B", row(...list)]);
        const at = { block: 1, imageIndex: 0, part: "x.png", paraId: "B" };
        // The first deleted: what was the second stands first, and its words are refused.
        const kept = { at, were: file("h2", all.slice(1)) };
        const fits = (are) => are.pictures.get(1).map((_, imageIndex) => O.keptAltFit(kept, { ...at, imageIndex }, are));
        const say = `${copies} copies, ids ${how}`;
        assert.equal(fits(kept.were)[0], "same", `${say}: the file they were typed in`);
        assert.equal(O.altReopens(kept, kept.were), true, say);
        // Undo: the first is back, and the words' picture second again.
        const undone = file("h1", all);
        assert.deepEqual(fits(undone), all.map((_, i) => (own ? (i === 1 ? "same" : "other") : "stale")), `${say}: undone`);
        assert.equal(O.altReopens(kept, undone), false, say);
        // The last deleted: with no id of its own each, the very list the words were typed in, the first copy at their place.
        const last = file("h3", all.slice(0, -1));
        if (!own) assert.deepEqual([...last.pictures], [...kept.were.pictures], say);
        assert.deepEqual(fits(last), all.slice(0, -1).map((_, i) => (own ? (i === 1 ? "same" : "other") : "stale")), `${say}: the last deleted`);
        assert.equal(O.altReopens(kept, last), false, say);
        // No file as it stood (`withoutBlock`): nothing says it is the same one.
        assert.equal(O.keptAltFit({ at, were: { ...kept.were, hash: null } }, at, { ...kept.were, hash: null }), own ? "same" : "stale", say);
      }
    // The one picture of its paragraph, with no id: nobody's after any edit.
    const only = (hash) => docOf(hash, ["A"], ["B", row(["x.png"])]);
    assert.equal(O.keptAltFit({ at: { block: 1, imageIndex: 0, part: "x.png", paraId: "B" }, were: only("h1") }, { block: 1, imageIndex: 0, part: "x.png", paraId: "B" }, only("h2")), "stale");
    // An id that was its alone and is two pictures' now: kept for an Undo, offered to neither.
    const at = { block: 1, imageIndex: 0, part: "x.png", paraId: "B" };
    const were = docOf("h1", ["A"], ["B", row(["x.png", "8"])]);
    const twice = docOf("h2", ["A"], ["B", row(["x.png", "8"], ["y.png", "8"])]);
    assert.equal(O.keptAltFit({ at, were }, at, twice), "other");
    assert.equal(O.altReopens({ at, were }, twice), false);
    // A picture is still followed by its place for the edit it is picked for (`pictureNow`, `pictureRedrawn`).
    const bare = (hash) => docOf(hash, ["A"], ["B", row(["x.png"], ["x.png"])]);
    assert.deepEqual(O.pictureFollowed(bare("h1"), at, bare("h2")), { block: 1, imageIndex: 0 });
  });

  test("a twin is seen wherever it stands: in its paragraph, in another with the same id, in any where there are no ids (itm_01MAKNXE 3)", () => {
    const X = (id, para = "B") => [para, row(["x.png", id])];
    const twinned = (were, are, paraId = "B") => O.keptAltTwinned({ at: { block: 0, imageIndex: 0, part: "x.png", paraId }, were: docOf("h2", ...were) }, docOf("h1", ...are));
    assert.equal(twinned([X("8")], [["B", row(["x.png", "8"], ["x.png", "8"])]]), true, "in its own paragraph");
    assert.equal(twinned([X("8")], [X("8"), X("8")]), true, "in a second paragraph with its id");
    assert.equal(twinned([X("8")], [X("8"), ["A"], X("8")]), true);
    assert.equal(twinned([X("8")], [X("8"), X("8", "C")]), false, "another paragraph's own id tells them apart");
    assert.equal(twinned([X("8")], [X("8"), X("9")]), false, "a drawing id of its own does too");
    assert.equal(twinned([X("8")], [X("8")]), false);
    assert.equal(twinned([X("8", null)], [X("8", null), X("8", null)], null), true, "no paragraph ids: anywhere in the document");
    assert.equal(twinned([X("8", null)], [X("8", null), X("9", null)], null), false);
    assert.equal(twinned([X(null)], [X(null), X(null)]), false, "with no drawing id there is no twin to see: such words are the same file's alone already");
  });

  test("words whose picture's twin was drawn are offered, and opened again, in the very same file alone (itm_01MAKNXE 3, 4)", () => {
    for (const paraId of ["B", null]) {
      const at = { block: 1, imageIndex: 0, part: "x.png", paraId };
      const file = (hash) => docOf(hash, ["A"], [paraId, row(["x.png", "8"])]);
      const kept = { at, were: file("h2") };
      const once = { ...kept, sameFileOnly: true };
      assert.deepEqual([O.keptAltFit(once, at, file("h2")), O.altReopens(once, file("h2"))], ["same", true], "Undo, then Redo: the very file they were typed in");
      assert.equal(O.keptAltFit(once, { ...at, imageIndex: 1 }, file("h2")), "other", "there too, at its own place alone");
      assert.deepEqual([O.keptAltFit(once, at, file("h3")), O.altReopens(once, file("h3"))], ["stale", false], "a list just like it in another file");
      assert.equal(O.altReopens(kept, file("h3")), true, "with no twin seen its drawing's id says so");
      const bare = { at, were: { ...file("h2"), hash: null }, sameFileOnly: true };
      assert.deepEqual([O.keptAltFit(bare, at, file(null)), O.altReopens(bare, file(null))], ["stale", false], "no file as it stood is never the same one");
    }
  });

  test("the panel opens again on refused words only where their picture still stands; with no paragraph id its drawing's has to say so (itm_01MAJWFH 1)", () => {
    const at = { block: 1, imageIndex: 0, part: "x.png", paraId: null };
    const ids = row(["x.png", "8"], ["x.png", "9"]);
    const bare = row(["x.png"], ["x.png"]);
    const opens = (own, were, are) => O.altReopens({ at: { ...at, ...own }, were }, are);
    assert.equal(opens({}, docOf("h1", [], [null, bare]), docOf("h1", [], [null, bare])), true, "the very same file");
    assert.equal(opens({}, docOf("h1", [], [null, bare]), docOf("h2", [], [null, bare])), false, "changed: another paragraph's copy may stand there");
    assert.equal(opens({}, docOf("h1", [], [null, ids]), docOf("h2", [], [null, ids])), true);
    assert.equal(opens({}, docOf("h1", [], [null, ids]), docOf("h2", [], [null, row(["x.png", "9"])])), false);
    const own = { paraId: "B" };
    assert.equal(opens(own, docOf("h1", ["A"], ["B", bare]), docOf("h1", ["A"], ["B", bare])), true, "the very same file");
    assert.equal(opens(own, docOf("h1", ["A"], ["B", bare]), docOf("h2", ["A"], ["B", bare])), false, "changed: another copy may stand there");
    assert.equal(opens(own, docOf("h1", ["A"], ["B", ids]), docOf("h2", ["A"], ["B", ids])), true);
    assert.equal(opens(own, docOf("h1", ["A"], ["B", ids]), docOf("h2", ["B"], ["A", ids])), false, "its paragraph moved: another at its place");
    assert.equal(opens(own, docOf("h1", ["A"], ["B", ids]), docOf("h2", [], [null, ids])), false);
  });

  test("with no paragraph id, one drawing id in two paragraphs says nothing: the panel never opens again on the next one's copy (itm_01MAKBJK 1)", () => {
    const at = { block: 1, imageIndex: 0, part: "x.png", paraId: null };
    const opens = (were, are) => O.altReopens({ at, were: docOf("h1", ...were) }, docOf("h2", ...are));
    const X = (id) => [null, row(["x.png", id])];
    // Paragraph 0 deleted: the copy that was at 2 stands at 1.
    assert.equal(opens([[], X("8"), X("8")], [X("8"), X("8")]), false, "shared");
    assert.equal(opens([[], X(null), X(null)], [X(null), X(null)]), false, "none");
    assert.equal(opens([[], X("8"), X("9")], [X("8"), X("9")]), false, "each its own: another's");
    // Its own paragraph deleted: one copy left, its id alone now, though it was not.
    assert.equal(opens([[], X("8"), X("8")], [[], X("8")]), false);
    // Alone then, shared now.
    assert.equal(opens([[], X("8")], [[], X("8"), X("8")]), false);
    assert.equal(opens([[], X("8"), X("9")], [[], X("8")]), true, "the other deleted: its own id, its alone");
  });

  test("a picture is followed by its drawing's id where that is its alone, in its paragraph or the whole document; else only while every copy stands (itm_01MAKBJK 1, 2)", () => {
    const X = (id, para = null) => [para, row(["x.png", id])];
    const from = (were, are, own = {}) => {
      const to = O.pictureFollowed(docOf("h1", ...were), { block: 1, imageIndex: 0, part: "x.png", paraId: null, ...own }, docOf("h2", ...are));
      return to && [to.block, to.imageIndex];
    };
    assert.deepEqual(from([[], X("8"), X("9")], [X("8"), X("9")]), [0, 0], "moved up with its paragraph");
    assert.equal(from([[], X("8"), X("9")], [[], X("9")]), null, "gone");
    for (const id of ["8", null]) {
      assert.deepEqual(from([[], X(id), X(id)], [[], X(id), X(id)]), [1, 0], "words edited elsewhere");
      assert.deepEqual(from([[], X(id), X(id), []], [[], X(id), X(id)]), [1, 0], "a paragraph deleted under them all");
      assert.equal(from([[], X(id), X(id)], [X(id), X(id)]), null, "one deleted above");
      assert.equal(from([[], X(id), X(id)], [[], X(id)]), null, "one of the two deleted");
    }
    assert.deepEqual(from([[], X("8")], [[], [], X("8")]), [2, 0], "a paragraph put in above: its id, its alone");
    assert.equal(from([[], X(null)], [[], [], X(null)]), null, "with none, no telling");
    // Its paragraph's id: only there, though another paragraph's copy has its drawing's id too.
    const B = { paraId: "B" };
    assert.deepEqual(from([["A"], X("8", "B"), X("8", "C")], [X("8", "B"), X("8", "C")], B), [0, 0]);
    assert.equal(from([["A"], X("8", "B"), X("8", "C")], [["A"], X("8", "C")], B), null, "its paragraph gone");
    assert.equal(from([["A"], X("8", "B")], [["A"], X("8", "C")], B), null, "the paragraph there is another");
    assert.equal(from([["A"], X("8", "B"), X("8", "B")], [X("8", "B"), X("8", "B")], B), null, "an id two paragraphs share says nothing");
    // The document a paragraph up, before it is read again.
    const were = docOf("h1", ["A", row(["x.png"])], [], X("8", "B"));
    assert.deepEqual(O.withoutBlock(were, 1), docOf(null, ["A", row(["x.png"])], X("8", "B")));
  });

  /** The picture's own commit, pick and held size as `DocumentEditor` has them; the engine answers when the test says. */
  const pictureOf = (doc = docOf("h0", ["A"], ["B", row(["p.png"])]), at = {}) => {
    const PX = O.EMU_PER_PX;
    const s = { block: 1, imageIndex: 0, part: "p.png", paraId: O.paraIdAt(doc, at.block ?? 1), seen: doc, ...at };
    const edits = [];
    const reads = [];
    const view = { bytes: new Uint8Array([0]), inspection: { base_hash: doc.hash, document: { blocks: doc.blocks } } };
    const env = {
      ...O,
      picNow: s,
      docSeen: doc,
      document: {},
      /** The file's pictures as it is; `reading` runs while they are read. */
      refs: doc.pictures,
      reading: null,
      numbers: 0,
      answered: [],
      altNow: null,
      altKept: null,
      editNow: null,
      cellNow: null,
      typed: null,
      opened: [],
      said: 0,
      refused: 0,
      drag: null,
      drawn: doc.pictures,
      resizing: { id: 7, el: {}, wrap: {}, x: 0, w0: 200, scale: 1, by: 1, cx: 200 * PX, cy: 100 * PX, most: O.DOC_TEXT_WIDTH_EMU, col: 624 },
      resizeTo: 260,
      resizeFrame: 0,
      refocusPicture: false,
      pictureEdits: 0,
      pendingCommit: Promise.resolve(),
      DOCS_WORDS: { resizeImage: "Resize image", altText: "Alt text", pictureChanged: "changed", pictureRetry: "retry", pictureViewOnly: "view only" },
      createSignal: (v) => [() => v, (x) => (v = x)],
      setPicDrag: (v) => (env.drag = v),
      pictures: () => env.drawn,
      commits: { after: (prev, f) => prev.then(f) },
      syncDraft: () => undefined,
      untrack: (f) => f(),
      pagesOn: () => false,
      findOpen: () => false,
      linkTarget: () => null,
      pictureEditable: () => true,
      editable: () => true,
      settledEdits: () => Promise.resolve(),
      readyOnceSettled: async (ready) => ready(),
      focusLost: () => false,
      focusPaper: () => undefined,
      focusPicture: () => undefined,
      placeChrome: () => undefined,
      setAltDraft: () => undefined,
      setCurrent: () => undefined,
      pickPicture: (v) => (env.picNow = v),
      pickedPicture: () => env.drawn.get(env.picNow?.block)?.find((p) => p.imageIndex === env.picNow.imageIndex) ?? null,
      altUnsaved: () => env.typed,
      dropAlt: () => (env.typed = null),
      openAlt: (text) => env.opened.push(text),
      liveDoc: () => view.inspection.document,
      createEffect: (_of, run) => (env.readPictures = run),
      viewBytes: () => view.bytes,
      viewNow: () => view,
      fitPictures: () => undefined,
      pictureUrl: () => "blob:p",
      setPictures: (next) => (env.drawn = next),
      docxPictures: (_bytes, _known, every) => new Promise((ok, no) => reads.push({ every, ok, no })),
      docxPictureRefs: async () => {
        const refs = env.refs;
        env.reading?.();
        return refs;
      },
      holdWhile: (p) => p,
      props: {
        placement: "side",
        api: {
          session: { view, quiet: async () => undefined },
          busy: () => false,
          mayEdit: () => true,
          say: () => env.said++,
          asked: () => ++env.numbers,
          refused: (n) => (env.refused++, env.answered.push(n)),
          stage: (_label, _ops, n) => (env.answered.push(n), new Promise((r) => edits.push(r))),
        },
      },
    };
    const own = closureOfAll(
      "DocumentEditor.tsx",
      [
        ["const samePicture = ", "export default function DocumentEditor("],
        ["const altLeaving = ", "const pickPicture = "],
        ["const pictureUrls = ", "onCleanup(() => {\n    picturesTurn += 1;"],
        ["let dragHeld = false;", "/** Focus goes back to the picked picture once"],
        ["function clearPicture(", "/**\n   * The picture let go by anything but Escape"],
        ["function leavePicture(", "/** A click or a tap on a picture in Edit"],
        ["function pictureRedrawn(", "// Read only, Pages, Find or Link opened"],
        ["function changePicture(", "let altInput:"],
        ["const resizeSize = ", "function startResize("],
        ["function dropResize(", "onCleanup(cancelResize);"],
      ],
      env,
      ["clearPicture", "leavePicture", "endResize", "heldWidth", "picturesRead", "pictureRedrawn", "changePicture", "deletePicture"],
    );
    /** The file is `next` now: an edit landed, an Undo or a Redo. */
    const land = (next) => {
      view.bytes = new Uint8Array([view.bytes[0] + 1]);
      view.inspection = { base_hash: next.hash, document: { blocks: next.blocks } };
      env.refs = next.pictures;
      env.file = next;
    };
    /** And its pictures are drawn. */
    const draw = () => {
      env.drawn = env.file.pictures;
      own.picturesRead(view.bytes);
      env.docSeen = env.file;
      own.pictureRedrawn(env.drawn);
    };
    const tick = () => new Promise((r) => setTimeout(r, 0));
    /** The file is `next` now and the editor reads its pictures, as it does itself; done as `done` is called (`broken`: a picture's bytes are not to be had). */
    const reading = (next) => {
      land(next);
      env.readPictures(view.bytes);
      const read = reads.pop();
      return async (broken = false) => {
        read.every(next.pictures);
        if (broken) read.no(new Error("broken"));
        else read.ok(new Map([...next.pictures].map(([b, list]) => [b, list.map((p) => ({ ...p, key: p.part, bytes: new Uint8Array([1]) }))])));
        await tick();
      };
    };
    return {
      ...own,
      reading,
      env,
      view,
      edits,
      tick,
      land,
      draw,
      /** What the picture is drawn at, in the file's pixels: the size held for it, else null (the file's own). */
      held: () => {
        const w = own.heldWidth(1, { imageIndex: 0, part: "p.png" });
        return w === undefined ? null : w / PX;
      },
      /** The engine answers the edit on its way; taken, the file is another. */
      answer: async (ok) => {
        await tick();
        if (ok) view.bytes = new Uint8Array([view.bytes[0] + 1]);
        edits.shift()(ok);
        await tick();
      },
    };
  };

  test("a resize let go of at once is drawn at its new size until the file is drawn with it, never at its old one between (itm_01MAJQWZ 4)", async () => {
    for (const [how, away] of [
      ["a press elsewhere", (v) => v.leavePicture()],
      ["Escape", (v) => v.clearPicture()],
      ["still picked", () => undefined],
    ]) {
      const v = pictureOf();
      const before = v.view.bytes;
      v.endResize({ pointerId: 7 }, true);
      away(v);
      assert.equal(v.held(), 260, how);
      assert.equal(v.heldWidth(1, { imageIndex: 1, part: "p.png" }), undefined, "no other copy's size");
      // An earlier edit's file is drawn first: it does not hold the new size yet.
      v.picturesRead(before);
      assert.equal(v.held(), 260, `${how}: an older file drawn`);
      await v.answer(true);
      assert.equal(v.held(), 260, `${how}: landed, not drawn yet`);
      v.picturesRead(v.view.bytes);
      assert.equal(v.held(), null, `${how}: drawn, the file's own size from here`);
    }
  });

  test("a held size never sticks: refused, drawn before its answer is heard, or a file whose pictures could not be read (itm_01MAJQWZ 4)", async () => {
    const no = pictureOf();
    no.endResize({ pointerId: 7 }, true);
    no.leavePicture();
    await no.answer(false);
    assert.equal(no.held(), null, "refused: the size it has");
    const soon = pictureOf();
    soon.endResize({ pointerId: 7 }, true);
    soon.leavePicture();
    await soon.tick();
    soon.view.bytes = new Uint8Array([9]);
    soon.picturesRead(soon.view.bytes);
    assert.equal(soon.held(), 260);
    soon.edits.shift()(true);
    await soon.tick();
    assert.equal(soon.held(), null, "no other drawing is coming to let it go");
    const cancelled = pictureOf();
    cancelled.endResize({ pointerId: 7 }, false);
    assert.equal(cancelled.held(), null);
    const read = src.slice(src.indexOf("void docxPictures(bytes"), src.indexOf("const bodyFont = "));
    assert.match(read, /if \(t !== picturesTurn\) return;\s*if \(!found\) return picturesRead\(bytes\);/);
    assert.match(read, /setPictures\(next\);\s*picturesRead\(bytes\);\s*docSeen = seen;\s*pictureRedrawn\(next\);\s*\}\)\s*\.catch\(\(\) => \{\s*if \(t === picturesTurn\) picturesRead\(bytes\);/);
    assert.match(src.slice(src.indexOf("function startResize("), src.indexOf("function moveResize(")), /pictureEdits > 0 \|\| resized\) return;/, "no drag starts from a size the file does not have yet");
  });

  test("alt text refused once its paragraph's pictures have changed opens again on its own copy alone, else is kept for it (itm_01MAJWFH 1)", async () => {
    const [Y, X1, X2] = [["y.png", "7"], ["p.png", "8"], ["p.png", "9"]];
    const bare = (list) => list.map(([part]) => [part]);
    /** `ids`: the two paragraphs' ids, theirs `then` once the other edit has landed. */
    const run = async (were, at, are, { ids = ["A", "B"], then = ids, undrawn = false } = {}) => {
      const before = docOf("h0", [ids[0]], [ids[1], row(...were)]);
      const v = pictureOf(before, { imageIndex: at });
      v.env.typed = "Our logo";
      v.leavePicture();
      // Another edit lands first, and the file is drawn with it (or not yet).
      v.land(docOf("h1", [then[0]], [then[1], row(...are)]));
      if (!undrawn) v.draw();
      await v.tick();
      // Refused by the engine, or by the editor before it is asked (another picture there, or no telling).
      v.edits.shift()?.(false);
      await v.tick();
      const { altKept } = v.env;
      if (altKept) assert.deepEqual([altKept.text, altKept.were], ["Our logo", before], "kept with its document as it was");
      return v.env.opened.length ? "open" : altKept ? "kept" : "lost";
    };
    assert.equal(await run([X1, X2], 0, [X1, X2]), "open", "an edit elsewhere");
    assert.equal(await run([X1, X2], 0, [X2]), "kept", "the first gone, the second at its place");
    assert.equal(await run([Y, X1, X2], 1, [X1, X2]), "kept", "Y gone: the second at the first one's place, as many copies as before");
    assert.equal(await run([X1, X2], 0, [X1]), "open", "the second gone: the first stands where it did");
    assert.equal(await run(bare([X1, X2]), 0, bare([X1, X2])), "kept", "no ids: another copy may stand there (itm_01MAKJ1H M1)");
    assert.equal(await run(bare([Y, X1, X2]), 1, bare([X1, X2])), "kept");
    assert.equal(await run(bare([X1, X2]), 0, bare([X1])), "kept", "no telling which is left");
    assert.equal(await run([X1, X2], 0, [X2], { undrawn: true }), "kept", "not drawn yet: what is drawn is of the file before");
    // Its paragraph moved, or with no id of its own.
    assert.equal(await run([X1], 0, [X1], { then: ["B", "A"] }), "kept");
    const none = { ids: [null, null] };
    assert.equal(await run([X1, X2], 0, [X1, X2], none), "open");
    assert.equal(await run([Y, X1, X2], 1, [X1, X2], none), "kept");
    assert.equal(await run(bare([X1]), 0, bare([X1]), none), "kept", "another paragraph's copy may stand there");
  });

  test("words refused on what is left of an image's copies are never offered to another of them, whatever is undone and deleted after (itm_01MAKJ1H M1)", async () => {
    /** Words refused as `list` is drawn (`h2`), something else taken up meanwhile. `offered`: the places they are offered at. */
    const keptOn = async (list) => {
      const v = pictureOf(docOf("h2", ["A"], ["B", row(...list)]));
      v.env.typed = "Our logo";
      v.leavePicture();
      v.env.editNow = {};
      await v.tick();
      v.edits.shift()(false);
      await v.tick();
      assert.equal(v.env.altKept.text, "Our logo");
      const show = (hash, now) => {
        v.land(docOf(hash, ["A"], ["B", row(...now)]));
        v.draw();
        const at = (imageIndex) => ({ block: 1, imageIndex, part: "p.png", paraId: "B" });
        return now.map((_, i) => i).filter((i) => v.env.altKept && O.keptAltFit(v.env.altKept, at(i), v.env.docSeen) === "same");
      };
      return { v, show };
    };
    const copies = (...ids) => ids.map((id) => ["p.png", id]);
    for (const all of [copies(null, null, null), copies(null, null), copies("8", "8", "8"), copies("8", "8")]) {
      const { show } = await keptOn(all.slice(1));
      const how = JSON.stringify(all);
      assert.deepEqual(show("h1", all), [], `${how}: undone`);
      assert.deepEqual(show("h3", all.slice(0, -1)), [], `${how}: the last deleted`);
    }
    // Each its own id: its own copy's all along, and still there for the Undo of its own delete.
    const { show } = await keptOn(copies("9"));
    assert.deepEqual(show("h1", copies("8", "9")), [1]);
    assert.deepEqual(show("h3", copies("8")), []);
    assert.deepEqual(show("h1", copies("8", "9")), [1]);
    // An id shared from the start: the very same file drawn again still says which.
    const same = await keptOn(copies("8", "8"));
    assert.deepEqual(same.show("h4", copies("8", "8")), [], "an edit elsewhere");
    assert.deepEqual(same.show("h2", copies("8", "8")), [0], "undone: the file they were typed in");
  });

  const X = (id, para = null) => [para, row(["p.png", id])];

  /** Two copies of an image that share an id, the first deleted (`one`) and words typed on the one left; `two`: undone; `last`: then the other deleted. */
  const twins = [
    ["in one paragraph", [["A"], ["B", row(["p.png", "8"])]], [["A"], ["B", row(["p.png", "8"], ["p.png", "8"])]], [["A"], ["B", row(["p.png", "8"])]]],
    ["in two paragraphs with one id", [["A"], X("8", "B")], [["A"], X("8", "B"), X("8", "B")], [["A"], X("8", "B")]],
    ["in two paragraphs with none", [[], X("8")], [[], X("8"), X("8")], [[], X("8")]],
  ];
  /** Alt text's panel opened on the picture at the words' place, by the editor's own `openAlt`: what it holds. */
  const panelOf = (v) => {
    Object.assign(v.env, { placeAlt: () => undefined, setAltOpen: () => undefined });
    const { openAlt } = closureOf("DocumentEditor.tsx", "function openAlt(", "/** The panel drawn", v.env, ["openAlt"]);
    const { docSeen } = v.env;
    v.env.picNow = { block: 1, imageIndex: 0, part: "p.png", paraId: O.paraIdAt(docSeen, 1), seen: docSeen };
    v.env.altNow = null;
    openAlt();
    const { text } = v.env.altNow;
    Object.assign(v.env, { picNow: null, altNow: null });
    return text ?? null;
  };
  /** Words typed on the one left, then left by a press elsewhere and with the engine. */
  const leftOn = async (one) => {
    const v = pictureOf(docOf("h2", ...one));
    v.env.typed = "Our logo";
    v.leavePicture();
    await v.tick();
    assert.equal(v.edits.length, 1);
    return { v, show: (hash, paras) => (v.land(docOf(hash, ...paras)), v.draw()) };
  };

  test("a twin drawn while words are on their way counts as they are refused: never offered to the other copy, nor opened on it (itm_01MAKNXE 3)", async () => {
    for (const [where, one, two, last] of twins)
      for (const how of ["the twin drawn", "the twin drawn, and the last copy deleted"]) {
        const { v, show } = await leftOn(one);
        show("h1", two);
        if (how !== "the twin drawn") show("h3", last);
        v.edits.shift()(false);
        await v.tick();
        const say = `${where}: ${how}`;
        assert.deepEqual([v.env.opened, v.env.altKept?.text, v.env.altKept?.sameFileOnly], [[], "Our logo", true], say);
        if (how === "the twin drawn") show("h3", last);
        assert.equal(panelOf(v), null, `${say}: the copy at their place is another`);
        // The words let go of there are gone; until then the very file they were typed in still offers them.
        const again = await leftOn(one);
        again.show("h1", two);
        again.v.edits.shift()(false);
        await again.v.tick();
        again.show("h2", one);
        assert.equal(panelOf(again.v), "Our logo", `${say}: undone back to their own file`);
      }
    // No twin drawn: they open again on their own picture, as ever.
    const { v, show } = await leftOn([["A"], X("8", "B")]);
    show("h1", [["A", row(["q.png", "8"])], X("8", "B")]);
    v.edits.shift()(false);
    await v.tick();
    assert.deepEqual([v.env.opened, v.env.altKept], [["Our logo"], null]);
  });

  test("a twin not drawn away yet as words are refused counts too (itm_01MAKNXE 3)", async () => {
    const [, one, two] = twins[1];
    const v = pictureOf(docOf("h2", ...one));
    v.env.typed = "Our logo";
    v.leavePicture();
    await v.tick();
    // The page still shows both: a pick moved up as a paragraph went (`withoutBlock`), the file not drawn again since.
    v.env.docSeen = docOf("h1", ...two);
    v.edits.shift()(false);
    await v.tick();
    assert.deepEqual([v.env.opened, v.env.altKept?.sameFileOnly], [[], true]);
  });

  test("words kept, Undo, Redo: the very file again, and Alt text still offers them; the last copy deleted instead, never (itm_01MAKNXE 4)", async () => {
    for (const [where, one, two, last] of twins)
      for (const [then, hash, paras, offered] of [
        ["Redo", "h2", one, "Our logo"],
        ["the last copy deleted", "h3", last, null],
      ]) {
        const { v, show } = await leftOn(one);
        v.env.editNow = {};
        v.edits.shift()(false);
        await v.tick();
        v.env.editNow = null;
        assert.deepEqual([v.env.altKept.text, !!v.env.altKept.sameFileOnly], ["Our logo", false], where);
        show("h1", two);
        assert.deepEqual([v.env.altKept?.text, v.env.altKept?.sameFileOnly], ["Our logo", true], `${where}: the twin drawn`);
        show(hash, paras);
        assert.equal(panelOf(v), offered, `${where}: ${then}`);
        assert.equal(v.env.altKept, null, "handed over, or nobody's any more");
      }
  });

  test("a twin in a reading of the file that a newer one passed, so never drawn, marks the words all the same (itm_01MAKTE3 4)", async () => {
    for (const [where, one, two, last] of twins)
      for (const when of ["kept", "on their way"])
        for (const [order, finish] of [
          ["read before the newer one", async (older, newer) => (await older(), await newer())],
          ["read after it", async (older, newer) => (await newer(), await older())],
          ["a picture's bytes not to be had", async (older, newer) => (await older(true), await newer())],
        ])
          for (const [then, hash, paras, offered] of [
            ["the last copy deleted", "h3", last, null],
            ["Redo", "h2", one, "Our logo"],
          ]) {
            const say = `${where}, ${when}, ${order}: ${then}`;
            const { v } = await leftOn(one);
            const refuse = async () => {
              v.env.editNow = {};
              v.edits.shift()(false);
              await v.tick();
              v.env.editNow = null;
            };
            if (when === "kept") await refuse();
            const older = v.reading(docOf("h1", ...two));
            const newer = v.reading(docOf(hash, ...paras));
            await finish(older, newer);
            assert.equal(v.env.docSeen.hash, hash, `${say}: the twin was never drawn`);
            if (when !== "kept") await refuse();
            assert.deepEqual([v.env.altKept?.text, v.env.altKept?.sameFileOnly], ["Our logo", true], say);
            assert.equal(panelOf(v), offered, say);
          }
    // No twin in any reading: nothing is marked, and the words follow their picture as ever.
    const { v } = await leftOn([["A"], X("8", "B")]);
    v.env.editNow = {};
    v.edits.shift()(false);
    await v.tick();
    v.env.editNow = null;
    const older = v.reading(docOf("h1", ["A", row(["p.png", "8"])], X("8", "B")));
    const newer = v.reading(docOf("h3", ["A"], X("8", "B")));
    await older();
    await newer();
    assert.equal(!!v.env.altKept.sameFileOnly, false);
    assert.equal(panelOf(v), "Our logo");
  });

  test("a twin seen only as a picture's edit checks the file, gone again before it is done, marks the words too (itm_01MAKTE3 4)", async () => {
    for (const [where, one, two, last] of twins) {
      const { v } = await leftOn(one);
      v.env.editNow = {};
      v.edits.shift()(false);
      await v.tick();
      v.env.editNow = null;
      const s = { block: 1, imageIndex: 0, part: "p.png", paraId: O.paraIdAt(v.env.docSeen, 1), seen: v.env.docSeen };
      v.land(docOf("h1", ...two));
      let first = true;
      v.env.reading = () => {
        if (first) v.land(docOf("h3", ...last));
        first = false;
      };
      void v.changePicture(s, "Resize image", () => [{}], false);
      await v.tick();
      v.draw();
      assert.equal(v.env.altKept?.sameFileOnly, true, where);
      assert.equal(panelOf(v), null, where);
    }
  });

  test("alt text waiting to save is written to its own picture alone: never to the copy that has come to its place (itm_01MAKBJK 1)", async () => {
    const run = async (before, after, at = {}) => {
      const v = pictureOf(docOf("h0", ...before), at);
      v.env.typed = "Our logo";
      v.leavePicture();
      v.land(docOf("h1", ...after));
      await v.tick();
      const staged = v.edits.length;
      assert.deepEqual([v.env.said, v.env.refused], staged ? [0, 0] : [1, 1], "not written: said once");
      if (!staged) assert.equal(v.env.altKept.text, "Our logo", "and never lost");
      return staged ? "written" : "refused";
    };
    const two = (a, b) => row(["p.png", a], ["p.png", b]);
    for (const para of ["B", null]) {
      const p = (list) => [["A"], [para, list]];
      assert.equal(await run(p(two("8", "9")), p(row(["p.png", "9"]))), "refused", "the first of two deleted");
      assert.equal(await run(p(two("8", "9")), p(row(["p.png", "8"]))), "written", "the second deleted");
      for (const id of ["8", null]) {
        assert.equal(await run(p(two(id, id)), p(row(["p.png", id]))), "refused", "one of two left, no telling which");
        assert.equal(await run(p(two(id, id)), p(two(id, id))), "written", "both where they were");
      }
    }
    // No paragraph id, the paragraph above deleted: the next one's copy stands at its place.
    for (const [a, b] of [["8", "9"], ["8", "8"], [null, null], ["8", null]]) {
      assert.equal(await run([[], X(a), X(b)], [X(a), X(b)]), "refused", `${a}, ${b}`);
      assert.equal(await run([[], X(a), X(b)], [[], X(a), X(b)]), "written", `${a}, ${b}: an edit elsewhere`);
    }
    // A paragraph id two paragraphs share is none.
    assert.equal(await run([["A"], X("8", "B"), X("8", "B")], [X("8", "B"), X("8", "B")]), "refused");
  });

  test("a paragraph deleted while the file is read is seen before alt text is written (itm_01MAKBJK 1)", async () => {
    const v = pictureOf(docOf("h0", [], X("8"), X("8")));
    let reads = 0;
    v.env.reading = () => {
      if (++reads === 1) v.land(docOf("h1", X("8"), X("8")));
    };
    v.env.typed = "Our logo";
    v.leavePicture();
    await v.tick();
    assert.deepEqual([reads, v.edits.length, v.env.said, v.env.altKept?.text], [2, 0, 1, "Our logo"]);
  });

  test("Undo and Redo keep the pick on its own copy, wherever it stands then; with no telling it is let go (itm_01MAKBJK 2)", () => {
    const at = (v) => v.env.picNow && [v.env.picNow.block, v.env.picNow.imageIndex];
    const step = (v, ...paras) => (v.land(docOf(`h${v.view.bytes[0] + 1}`, ...paras)), v.draw(), at(v));
    for (const para of ["B", null]) {
      const p = (...ids) => [["A"], [para, row(...ids.map((id) => ["p.png", id]))]];
      const v = pictureOf(docOf("h0", ...p("9")));
      assert.deepEqual(step(v, ...p("8", "9")), [1, 1], "the copy before it brought back by Undo: not the one now at its place");
      assert.deepEqual(step(v, ...p("9")), [1, 0], "Redo");
      assert.equal(step(v, ...p("8")), null, "its own gone, another there");
      const w = pictureOf(docOf("h0", ...p(null)));
      assert.deepEqual(step(w, ...p(null)), [1, 0], "an edit elsewhere takes no pick away");
      assert.equal(step(w, ...p(null, null)), null);
    }
    // No paragraph id: by the drawing's own, in the whole document.
    const v = pictureOf(docOf("h0", X("8"), X("9")));
    v.env.altNow = { was: "", text: "Typed" };
    assert.deepEqual(step(v, [], X("8"), X("9")), [2, 0]);
    assert.equal(v.env.altNow?.text, "Typed", "its words with it");
    assert.deepEqual(step(v, X("8"), X("9")), [1, 0]);
    const w = pictureOf(docOf("h0", X("8"), X("8")));
    assert.equal(step(w, [], X("8"), X("8")), null, "one id for both: never moved to the other");
  });

  test("another picture picked while one is deleted keeps its pick, drawn again before or after the delete is heard (itm_01MAKBJK 2)", async () => {
    for (const drawn of ["before", "after"])
      for (const [a, b] of [["8", "9"], [null, null]]) {
        const v = pictureOf(docOf("h0", [], X(a), [], X(b)));
        void v.deletePicture();
        await v.tick();
        v.env.picNow = { ...v.env.picNow, block: 3 };
        v.land(docOf("h1", [], [], X(b)));
        if (drawn === "before") v.draw();
        v.edits.shift()(true);
        await v.tick();
        if (drawn === "after") v.draw();
        // With no id of its own, what is drawn first cannot say it is the same one.
        assert.deepEqual(v.env.picNow && v.env.picNow.block, a === null && drawn === "before" ? null : 2, `${drawn}, ${a}`);
      }
    // The second copy picked as the first is deleted: it stands at the first one's place, and is not taken for it.
    const v = pictureOf(docOf("h0", [], [null, row(["p.png", "8"], ["p.png", "9"])]));
    void v.deletePicture();
    await v.tick();
    v.env.picNow = { ...v.env.picNow, imageIndex: 1 };
    v.land(docOf("h1", [], X("9")));
    v.draw();
    v.edits.shift()(true);
    await v.tick();
    assert.deepEqual([v.env.picNow?.block, v.env.picNow?.imageIndex], [1, 0]);
  });

  test("every picture edit is numbered as it is asked for; staged or refused it is answered by that number, let go of on purpose never (itm_01MAKBJK 3, itm_01MAKJ1H M2)", async () => {
    const run = async (o) => {
      const v = pictureOf(docOf("h0", [], X("8")));
      const edit = v.changePicture(v.env.picNow, "Alt text", () => {
        if (o.throws) throw new Error("lost");
        return o.empty ? [] : [{}];
      }, o.held ?? false);
      assert.equal(v.env.numbers, 1, "as it is asked for, before anything is waited for");
      if (o.moved) v.land(docOf("h1", X("8")));
      if (o.unread) v.env.refs = null;
      if (o.away) v.clearPicture();
      if (o.off) v.env.editable = () => false;
      await v.tick();
      v.edits.shift()?.(o.ok ?? false);
      await edit;
      if (o.away && o.held) assert.deepEqual([v.env.answered, v.env.refused], [[], 0], "its number left unused");
      else assert.ok(v.env.answered.length > 0 && v.env.answered.every((n) => n === 1), JSON.stringify([o, v.env.answered]));
      return v.env.said;
    };
    assert.equal(await run({ ok: true }), 0);
    assert.equal(await run({ ok: false }), 0, "the engine's own words are said by the view");
    for (const o of [{ moved: true }, { unread: true }, { off: true }, { empty: true }]) assert.equal(await run(o), 1);
    assert.equal(await run({ away: true, held: true }), 0, "let go on purpose: nothing to say");
    assert.equal(await run({ throws: true }), 0);
  });

  test("an edit to a picture still picked that moved, or was lost, with the document is refused and said; one let go of is neither (itm_01MAKNXE 1)", async () => {
    const before = [[], [], X("8"), X("9")];
    const up = [[], X("8"), X("9")];
    /** The picture at 2 (`8`) edited, `then` something happens while its file is read. */
    const run = async (then, held = true) => {
      const v = pictureOf(docOf("h0", ...before), { block: 2 });
      const s = v.env.picNow;
      let first = true;
      v.env.reading = () => {
        if (!first) return;
        first = false;
        then(v);
      };
      const edit = v.changePicture(s, "Alt text", () => [{}], held);
      await v.tick();
      assert.equal(v.edits.length, 0, "never staged where it stood");
      assert.equal(await edit, false);
      return [v.env.answered, v.env.said, v.env.picNow && [v.env.picNow.block, v.env.picNow.imageIndex]];
    };
    const drawn = (v, ...paras) => (v.land(docOf(`h${v.view.bytes[0] + 1}`, ...paras)), v.draw());
    assert.deepEqual(await run((v) => drawn(v, ...up)), [[1], 1, [1, 0]], "moved up: refused, and still picked where it stands");
    assert.deepEqual(await run((v) => (drawn(v, ...up), drawn(v, X("8"), X("9")))), [[1], 1, [0, 0]], "moved twice");
    assert.deepEqual(await run((v) => (drawn(v, ...up), drawn(v, ...before), drawn(v, ...up))), [[1], 1, [1, 0]], "there and back, and there");
    assert.deepEqual(await run((v) => drawn(v, [], X("9"))), [[1], 1, null], "gone");
    assert.deepEqual(await run((v) => drawn(v, [], X("8"), X("8"))), [[1], 1, null], "no telling which");
    assert.deepEqual(await run((v) => (drawn(v, ...up), drawn(v, [], X("9")))), [[1], 1, null], "moved, then gone");
    // Let go of on purpose, before it moved or after.
    assert.deepEqual(await run((v) => (v.clearPicture(), drawn(v, ...up))), [[], 0, null], "Escape, then moved");
    assert.deepEqual(await run((v) => (drawn(v, ...up), v.clearPicture())), [[], 0, null], "moved, then Escape");
    const other = (v) => (v.env.picNow = { block: 2, imageIndex: 0, part: "p.png", paraId: null, seen: v.env.docSeen });
    assert.deepEqual(await run((v) => (drawn(v, ...up), other(v))), [[], 0, [2, 0]], "moved, then the next one picked, now where it stood");
    assert.deepEqual(await run((v) => (drawn(v, ...up), (v.env.pagesOn = () => true))), [[], 0, [1, 0]], "moved, then Pages");
    assert.deepEqual(await run((v) => (drawn(v, ...up), (v.env.props.placement = "compare"))), [[], 0, [1, 0]], "moved, then Compare");
    assert.deepEqual(await run((v) => (drawn(v, [], X("9")), (v.env.pagesOn = () => true))), [[], 0, null], "gone, then Pages");
    // Moved up as another picture's paragraph is deleted, the file not drawn again yet: no telling them apart by the file.
    const v = pictureOf(docOf("h0", [], X(null), [], X(null)));
    void v.deletePicture();
    await v.tick();
    v.env.picNow = { ...v.env.picNow, block: 3 };
    const next = v.changePicture(v.env.picNow, "Alt text", () => [{}]);
    v.land(docOf("h1", [], [], X(null)));
    v.edits.shift()(true);
    assert.equal(await next, false);
    assert.deepEqual([v.env.answered, v.env.said, v.env.picNow?.block], [[1, 2], 1, 2]);
  });

  test("a drag let go of is staged though its picture is let go at once; an Escape or a pointer lost stages nothing (itm_01MAHTT215 4b)", async () => {
    const PX = O.EMU_PER_PX;
    const run = async (o) => {
      const staged = [];
      const s = { block: 1, imageIndex: 0, part: "p.png", paraId: null };
      const env = {
        ...O,
        picNow: s,
        resizing: { id: 7, el: {}, wrap: {}, x: 0, w0: 200, scale: 1, by: 1, cx: 200 * PX, cy: 100 * PX, most: O.DOC_TEXT_WIDTH_EMU, col: 624 },
        resizeTo: 260,
        resizeFrame: 0,
        dragHeld: false,
        resized: null,
        picturesOf: null,
        holdSize: (v) => (env.resized = v),
        refocusPicture: false,
        pictureEdits: 0,
        pendingCommit: Promise.resolve(),
        DOCS_WORDS: { resizeImage: "Resize image", pictureChanged: "changed", pictureRetry: "retry", pictureViewOnly: "view only" },
        setPicDrag: () => undefined,
        commits: { after: (prev, f) => prev.then(f) },
        syncDraft: () => undefined,
        untrack: (f) => f(),
        pagesOn: () => false,
        editable: () => o.editable ?? true,
        settledEdits: () => Promise.resolve(),
        readyOnceSettled: async (ready) => ready(),
        samePicture: (a, b) => !!a && a === b,
        pickBecame: new WeakMap(),
        markAllTwinned: () => undefined,
        focusLost: () => false,
        focusPaper: () => undefined,
        clearPicture: () => (env.picNow = null),
        docxPictureRefs: async () => new Map(),
        pictureFollowed: () => (o.moved ? null : { block: 1, imageIndex: 0 }),
        holdWhile: (p) => p,
        props: { placement: "side", api: { session: { view: { bytes: null, inspection: {} }, quiet: async () => undefined }, busy: () => false, mayEdit: () => true, say: () => undefined, stage: async (label, ops) => (staged.push([label, ops[0].width_emu / PX]), true) } },
      };
      Object.assign(env, closureOf("DocumentEditor.tsx", "function changePicture(", "async function deletePicture(", env, ["changePicture"]));
      Object.assign(env, closureOf("DocumentEditor.tsx", "const resizeSize = ", "function startResize(", env, ["resizeSize"]));
      const drag = closureOf("DocumentEditor.tsx", "function dropResize(", "onCleanup(cancelResize);", env, ["endResize", "cancelResize"]);
      if (o.escape) drag.cancelResize();
      drag.endResize({ pointerId: 7 }, o.commit ?? true);
      // The same task: a press elsewhere, or Undo's, lets the picture go.
      if (o.away) env.clearPicture();
      await env.pendingCommit;
      return staged;
    };
    assert.deepEqual(await run({}), [["Resize image", 260]]);
    assert.deepEqual(await run({ away: true }), [["Resize image", 260]], "0 ms later");
    assert.deepEqual(await run({ escape: true }), []);
    assert.deepEqual(await run({ commit: false }), [], "the pointer cancelled or its capture lost");
    assert.deepEqual(await run({ editable: false }), []);
    assert.deepEqual(await run({ away: true, moved: true }), [], "another picture stands there now");
  });

  test("P2-4: an edit counts only while its picture is still picked in Edit, read again after every wait; none is dropped for coming second", () => {
    const stage = src.slice(src.indexOf("async function stagePicture("), src.indexOf("async function deletePicture("));
    assert.match(stage, /const shown = \(\) => !untrack\(pagesOn\) && props\.placement !== "compare";\s*const wanted = \(\) => !held \|\| \(samePicture\(picNow, s\) && shown\(\)\);/);
    for (const wait of ["const ready = await readyOnceSettled(", "const at = await pictureNow(s);"]) {
      const after = stage.slice(stage.indexOf(wait));
      assert.match(after.slice(after.indexOf("\n")), /^\s*if \(!wanted\(\)\) return unwanted\(\);/, wait);
    }
    assert.equal((stage.match(/if \(!wanted\(\)\) return unwanted\(\);/g) ?? []).length, 3);
    assert.match(stage, /const unwanted = \(\) => shown\(\) && pickMoved\(s, picNow\) && changed\(\);/, "let go of on purpose: nothing refused; moved or lost with the document: said, and refused");
    assert.match(stage, /const not = \(why: string\) => \{\s*props\.api\.say\(why\);\s*props\.api\.refused\?\.\(entered\);\s*return false;\s*\};/, "not made: said, and refused");
    assert.ok(stage.indexOf("await pictureNow(s)") < stage.indexOf("props.api.stage(label, list, entered)"), "checked against the file as it is now, first");
    assert.match(stage, /if \(picNow && samePicture\(picNow, s\)\) \{\s*pickBecame\.set\(s, null\)\.set\(picNow, null\);\s*clearPicture\(\);/, "only the picture it was for is let go");
    assert.doesNotMatch(stage, /for \(|while \(/, "never tried again");
    const queue = src.slice(src.indexOf("function changePicture("), src.indexOf("async function pictureNow("));
    assert.match(queue, /\.after\(pendingCommit, \(\) => stagePicture\(s, label, ops, held, entered\)\)/);
    const gone = src.slice(src.indexOf("async function deletePicture("), src.indexOf("let altInput"));
    assert.match(gone, /if \(now && !samePicture\(now, s\)\) \{[\s\S]*?return;\s*\}\s*clearPicture\(\);/, "another picture picked meanwhile keeps its pick");
    assert.doesNotMatch(gone, /clearPicture\(\);\s*focusPaper\(\);/, "the focus is taken only where it was lost");
  });

  test("P2-4: a file that could not be read is never called a picture that changed; every edit not made says why", () => {
    const now = src.slice(src.indexOf("async function pictureNow("), src.indexOf("async function stagePicture("));
    assert.match(now, /if \(!are\) return "unread";/);
    const stage = src.slice(src.indexOf("async function stagePicture("), src.indexOf("async function deletePicture("));
    assert.match(stage, /if \(at === "changed"\) return changed\(\);\s*if \(at === "unread" \|\| !untrack\(editable\)\) return not\(DOCS_WORDS\.pictureRetry\);/);
    assert.match(stage, /if \(!ready\) return not\(untrack\(props\.api\.mayEdit\) \? DOCS_WORDS\.pictureRetry : DOCS_WORDS\.pictureViewOnly\);/);
    assert.match(src, /pictureChanged: "This picture changed\. Select it again\.",\s*pictureRetry: "Picture not changed\. Try again\.",\s*pictureViewOnly: "Picture not changed: the file is view only now",/);
  });

  test("M-1: the paragraph's id is the one it had as the picture was picked, never read again as the edit is staged", () => {
    assert.match(src, /const next: PickedAt = \{ block, imageIndex: p\.imageIndex, part: p\.part, paraId: paraIdAt\(docSeen, block\), seen: docSeen \};/);
    const stage = src.slice(src.indexOf("async function stagePicture("), src.indexOf("async function deletePicture("));
    assert.match(stage, /paraId: s\.paraId \}\)/);
    assert.doesNotMatch(stage, /blockAt\(/);
  });

  test("V1: the tools are drawn on the picture (P2-5: at the screen's size at any zoom), under the head and the ruler, with no shadow", () => {
    const rules = css.slice(css.indexOf("pictures (Layer 2)"), css.indexOf("Read-only said once"));
    assert.match(rules, /\.dlv-doc-pictools\{position:absolute;z-index:2;inset:0;/, "the picture's own box");
    assert.match(rules, /\.dlv-doc-pichandle,\.dlv-doc-pictools>\*\{zoom:calc\(1\/var\(--dlv-docs-zoom,1\)\)\}/);
    assert.match(rules, /\.dlv-doc-picwrap\.is-selected\{z-index:1\}/, "a layer of its own: under the ruler (2) and the head (3) as the page scrolls");
    assert.doesNotMatch(rules, /box-shadow:(?!none|0 0 0 2px var\(--doc-cell-at\))/, "nothing floats: tone alone");
    assert.match(src, /shift \/ \(r\.width \/ el\.offsetWidth \|\| 1\)/, "a measured shift is written in the element's own pixels");
  });

  test("V2: a picked picture is the one mark: its paragraph's bar stands down", () => {
    assert.match(src, /"is-current": current\(\) === b\.block_index && editable\(\) && picSel\(\)\?\.block !== b\.block_index,/);
  });

  test("V3: Alt text is one labelled box by its picture, a phone's in the bar over the keys; never in Find's dock", () => {
    const box = src.slice(src.indexOf("const altPanel = (foot: boolean) => ("), src.indexOf("const findBar = () => ("));
    assert.match(box, /<label class="dlv-docalt-field">\s*<span class="dlv-docalt-label">\{DOCS_WORDS\.altText\}<\/span>\s*<textarea/, "its label is drawn, and names the field");
    assert.doesNotMatch(box, /dlv-docfind/);
    assert.match(src, /const altFoot = \(\) => \(props\.placement === "mobile" \? \(host\?\.findFootMount\?\.\(\) \?\? null\) : null\);/);
    assert.match(src, /<Portal mount=\{mount\(\)\}>\{altPanel\(true\)\}<\/Portal>/);
    assert.match(src, /<Show when=\{on\(\) && !altOpen\(\)\}>/, "its bar and its corner step aside while it is described");
    assert.match(css, /\.dlv-docalt\{[^}]*border-radius:var\(--u-r-window\);background:var\(--u-panel\)/);
    assert.match(css, /\.dlv-docalt-input\{[^}]*border:0;outline:0;background:transparent/);
    assert.match(css, /\.dlv-bottom\.dlv-bottom-find \.dlv-docalt\.is-foot\{position:static;display:grid;/, "outranks the bar's own rule for what Find puts there");
  });

  test("V4: the size while dragging is the paper's white on ink, in Dark and in Light, in the bar's own place", () => {
    assert.match(css, /\.dlv-doc-picdims\{[^}]*background:color-mix\(in srgb,var\(--u-ink\) 90%,transparent\)[^}]*font-variant-numeric:tabular-nums/);
    assert.match(css, /\.dlv-doc-pictools>\*\{[^}]*color:var\(--u-paper\)/);
    assert.doesNotMatch(css.slice(css.indexOf(".dlv-doc-picdims{"), css.indexOf("/* Alt text: one borderless box")), /--u-ground|--u-panel/, "no colour of the theme's");
  });

  test("Pill geometry: capsule controls, the bar a pill, no square radii or 1px outlines on the picture's controls", () => {
    const rules = css.slice(css.indexOf("pictures (Layer 2)"), css.indexOf("Read-only said once"));
    assert.match(rules, /\.dlv-doc-pictools>\*\{[^}]*border-radius:var\(--u-r-pill\)/);
    assert.match(rules, /\.dlv-doc-picbar \.dlv-tool\{[^}]*border-radius:var\(--u-r-pill\)/);
    assert.match(rules, /\.dlv-doc-pichandle\{[^}]*border-radius:var\(--u-r-pill\)[^}]*touch-action:none/);
    assert.match(rules, /@media \(pointer:coarse\)\{[\s\S]*\.dlv-doc-picbar \.dlv-tool\.is-icon\{width:44px;min-width:44px\}/);
    assert.doesNotMatch(rules, /border-radius:\s*[3-8]px/);
    assert.doesNotMatch(rules, /border:\s*1px|inset 0 0 0 1px/);
    assert.doesNotMatch(rules, /--u-accent|outline:(?!0)/, "no such token; and the app takes every outline off what has the focus");
    assert.match(rules, /\.is-selected \.dlv-doc-picframe\{box-shadow:0 0 0 2px var\(--doc-cell-at\)\}/);
  });
});
