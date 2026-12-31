// Word files made by hand for the picture and symbol tests: what no engine op writes (a picture in a tracked change, a file
// that turns its page, a symbol font's character), as Word itself writes it.

import { crc32, deflateRawSync } from "node:zlib";

/** A zip of `entries` ({ name: text or bytes }), each deflated: what a `.docx` is. */
export function zipOf(entries) {
  const locals = [];
  const central = [];
  let at = 0;
  for (const [name, text] of Object.entries(entries)) {
    const data = Buffer.isBuffer(text) ? text : Buffer.from(text, "utf8");
    const body = deflateRawSync(data);
    const n = Buffer.from(name, "utf8");
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(20, 4);
    head.writeUInt16LE(8, 8);
    head.writeUInt32LE(crc32(data), 14);
    head.writeUInt32LE(body.length, 18);
    head.writeUInt32LE(data.length, 22);
    head.writeUInt16LE(n.length, 26);
    const cd = Buffer.alloc(46);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(20, 4);
    cd.writeUInt16LE(20, 6);
    cd.writeUInt16LE(8, 10);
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

export const NS = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"';
/** One inline picture as Word writes it: its size, its drawing properties and the part its blip embeds. */
export const drawing = (id, rid, cx, cy, docPr = "") =>
  `<w:r><w:drawing><wp:inline><wp:extent cx="${cx}" cy="${cy}"/><wp:docPr id="${id}" name="Picture ${id}"${docPr}/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="${id}" name="Picture ${id}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="${rid}"/></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="${cx}" cy="${cy}"/></a:xfrm><a:prstGeom prst="rect"/></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>`;

/** A section's page and margins (twips), as its `w:sectPr` says them; `was`, the ones a tracked change to it keeps from before. */
export const section = (w, h, margin = 1440, was = "") =>
  `<w:sectPr><w:pgSz w:w="${w}" w:h="${h}"${w > h ? ' w:orient="landscape"' : ""}/><w:pgMar w:top="1440" w:right="${margin}" w:bottom="1440" w:left="${margin}"/>${was && `<w:sectPrChange w:id="9" w:author="A" w:date="2026-12-01T00:00:00Z">${was}</w:sectPrChange>`}</w:sectPr>`;
export const para = (inner, props = "") => `<w:p>${props && `<w:pPr>${props}</w:pPr>`}${inner}</w:p>`;
export const words = (t) => `<w:r><w:t xml:space="preserve">${t}</w:t></w:r>`;
/** A symbol as Word's Insert Symbol writes it: a character of a symbol font by its code, in a run of its own, no text. */
export const symbol = (font, char, props = "") => `<w:r>${props && `<w:rPr>${props}</w:rPr>`}<w:sym w:font="${font}" w:char="${char}"/></w:r>`;

/** Words in a link to the file's `rId2` (`docxOf`), looking as Word's do. */
export const link = (t, props = "") => `<w:hyperlink r:id="rId2" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/>${props}</w:rPr><w:t xml:space="preserve">${t}</w:t></w:r></w:hyperlink>`;
/** The mark of footnote 1 (`docxOf`) in the words, in a run of its own. */
export const footnote = '<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="1"/></w:r>';
/** The mark of endnote 1. */
export const endnote = footnote.replace("FootnoteReference", "EndnoteReference").replace("footnoteReference", "endnoteReference");
/** Words comment 1 (`docxOf`) is on. */
export const commented = (inner) => `<w:commentRangeStart w:id="1"/>${inner}<w:commentRangeEnd w:id="1"/><w:r><w:commentReference w:id="1"/></w:r>`;

const REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/** What `rich` adds to a file: a link's address, and a footnote, an endnote and a comment, each numbered 1. */
const RICH = {
  footnotes: `<w:footnotes ${NS}><w:footnote w:id="1">${para(words("Before tax."))}</w:footnote></w:footnotes>`,
  endnotes: `<w:endnotes ${NS}><w:endnote w:id="1">${para(words("As agreed."))}</w:endnote></w:endnotes>`,
  comments: `<w:comments ${NS}><w:comment w:id="1" w:author="Maya" w:date="2026-12-01T00:00:00Z">${para(words("Which one?"))}</w:comment></w:comments>`,
};

/**
 * A `.docx` of `body` (its last `w:sectPr` with it), whose `rId1` is the PNG `png`. `rich`: with what `link`, `footnote`,
 * `endnote` and `commented` point at.
 */
export function docxOf(body, png, rich = false) {
  const more = rich ? Object.entries(RICH) : [];
  return zipOf({
    "[Content_Types].xml": `<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="emf" ContentType="image/x-emf"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>${more.map(([k]) => `<Override PartName="/word/${k}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.${k}+xml"/>`).join("")}</Types>`,
    "_rels/.rels": `<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>`,
    "word/document.xml": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document ${NS}><w:body>${body}</w:body></w:document>`,
    "word/_rels/document.xml.rels": `<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/>${rich ? `<Relationship Id="rId2" Type="${REL}/hyperlink" Target="https://pill.dev/plan" TargetMode="External"/>` : ""}${more.map(([k], i) => `<Relationship Id="rId${i + 3}" Type="${REL}/${k}" Target="${k}.xml"/>`).join("")}</Relationships>`,
    "word/media/image1.png": png,
    ...Object.fromEntries(more.map(([k, xml]) => [`word/${k}.xml`, xml])),
  });
}
