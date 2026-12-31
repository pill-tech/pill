// The documents docs-rtl-align.test.mjs draws: Arabic, Hebrew and English paragraphs with every alignment, bulleted and
// numbered lists in both scripts, and tables set each way. Not a test file of its own.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { crc32, deflateSync } from "node:zlib";

const OFFICE = resolve(dirname(fileURLToPath(import.meta.url)), "../src/deliverables/office");

export const DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
export const LONG = "Revenue grew on the quarter, led by the Gulf region, while spend stayed inside the plan everywhere but the Levant, where hiring ran ahead of budget by two roles and travel by a fifth.";
export const LONG_AR = "نمت الإيرادات خلال الربع بقيادة منطقة الخليج، وبقي الإنفاق ضمن الخطة في كل مكان باستثناء بلاد الشام، حيث سبق التوظيف الميزانية بوظيفتين وزاد السفر بمقدار الخمس.";

/** The paragraphs, in the file's order. `edge`: where each is drawn; `dir`: the direction it is drawn in. */
export const PARAS = [
  { key: "latin", text: "Regional review", edge: "left", dir: "ltr" },
  { key: "bidi", bidi: true, text: "نمت الإيرادات.", edge: "right", dir: "rtl" },
  { key: "bidi-left", bidi: true, jc: "left", text: "ההכנסות צמחו.", edge: "right", dir: "rtl" },
  { key: "bidi-picture", bidi: true, picture: true, edge: "right", dir: "rtl" },
  { key: "bidi-long", bidi: true, text: LONG_AR, edge: "right", dir: "rtl" },
  { key: "bidi-list", bidi: true, list: true, text: "بند أول", edge: "right", dir: "rtl" },
  { key: "bidi-center", bidi: true, jc: "center", text: "في الوسط", edge: "center", dir: "rtl" },
  { key: "auto-arabic", text: "ملخص الربع", edge: "right", dir: "rtl" },
  { key: "auto-left", jc: "left", text: "ملاحظات الفريق", edge: "left", dir: "rtl" },
  { key: "bidi-latin", bidi: true, text: "Q3 ملخص", edge: "right", dir: "rtl" },
  { key: "auto-picture", picture: true, text: "الإيرادات حسب المنطقة", edge: "right", dir: "rtl" },
  { key: "auto-hebrew", text: "סיכום הרבעון", edge: "right", dir: "rtl" },
  { key: "center", jc: "center", text: "In the middle", edge: "center", dir: "ltr" },
  { key: "right", jc: "right", text: "At the right", edge: "right", dir: "ltr" },
  { key: "justify", jc: "both", text: LONG, edge: "justify", dir: "ltr" },
];
export const AT = Object.fromEntries(PARAS.map((p, i) => [p.key, i]));
export const CELLS = [
  ["Region", "المنطقة", "אזור"],
  ["Gulf", "الخليج", "המפרץ"],
  ["1,250.00", "42", "-7"],
];
export const CELL_DIRS = ["ltr", "rtl", "rtl"];
/** A cell's direction: its words', and for a number alone its column's, whatever the document mostly reads. */
export const cellDirOf = (row, col) => CELL_DIRS[col];
export const DRAFT = "Draft.";
export const CLOSING = "Signed for the finance team.";

/** A 576 × 288 PNG: ink bars on a paper ground. */
export function chartPng(w = 576, h = 288) {
  const raw = Buffer.alloc((w * 3 + 1) * h);
  const bars = [0.42, 0.66, 0.51, 0.83, 0.9];
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const slot = Math.floor((x - 38) / 104);
      const ink = slot >= 0 && slot < bars.length && (x - 38) % 104 < 72 && y < h - 32 && y > h - 32 - bars[slot] * (h - 64);
      raw.set(ink ? [58, 109, 184] : [236, 233, 224], y * (w * 3 + 1) + 1 + x * 3);
    }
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
  ihdr.set([8, 2], 8);
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

const run = (text) => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const PICTURE = `<w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="2286000" cy="1143000"/><wp:docPr id="1" name="Chart" descr="Revenue by region"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="1" name="chart.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rIdChart"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2286000" cy="1143000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>`;
export const paraXml = (p) =>
  `<w:p><w:pPr>${p.style ? `<w:pStyle w:val="${p.style}"/>` : ""}${p.list ? `<w:numPr><w:ilvl w:val="${p.level ?? 0}"/><w:numId w:val="${p.list === true ? 1 : p.list}"/></w:numPr>` : ""}${p.bidi ? "<w:bidi/>" : ""}${p.jc ? `<w:jc w:val="${p.jc}"/>` : ""}</w:pPr>${p.picture ? PICTURE : ""}${p.text ? run(p.text) : ""}</w:p>`;
const BORDERS = ["top", "left", "bottom", "right", "insideH", "insideV"].map((s) => `<w:${s} w:val="single" w:sz="4" w:space="0" w:color="A0A0A0"/>`).join("");
export const tableXml = (cells, rtl = false) =>
  `<w:tbl><w:tblPr>${rtl ? "<w:bidiVisual/>" : ""}<w:tblW w:w="0" w:type="auto"/><w:tblBorders>${BORDERS}</w:tblBorders></w:tblPr><w:tblGrid>${cells[0].map(() => '<w:gridCol w:w="3000"/>').join("")}</w:tblGrid>${cells.map((row) => `<w:tr>${row.map((c) => `<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p>${c.bidi ? "<w:pPr><w:bidi/></w:pPr>" : ""}${run(c.text ?? c)}</w:p></w:tc>`).join("")}</w:tr>`).join("")}</w:tbl>`;

// The second file: bulleted and numbered lists in both scripts, and the same table as each kind of file sets it.
const LEVELS = { bullets: ["•", "◦", "▪"], numbers: [["decimal", "%1."], ["lowerLetter", "%2."], ["lowerRoman", "%3."]] };
const DEEPER = [
  // A list begun at 8 (8. 9. 10.), a heading's own (Article IV., no indent) and one of long Roman numerals (viii.).
  [14, 8, "decimal", "%1.", 720], [15, 4, "upperRoman", "Article %1.", 0], [16, 8, "lowerRoman", "%1.", 720],
];
const lvls = (kind) =>
  [0, 1, 2].map((l) => `<w:lvl w:ilvl="${l}"><w:start w:val="1"/><w:numFmt w:val="${kind === "bullets" ? "bullet" : LEVELS.numbers[l][0]}"/><w:lvlText w:val="${kind === "bullets" ? LEVELS.bullets[l] : LEVELS.numbers[l][1]}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="${720 * (l + 1)}" w:hanging="360"/></w:pPr></w:lvl>`).join("");
/** Lists 11 (bullets), 12 (numbers) and 13 (the same numbers, begun again). */
const ABSTRACTS = `<w:abstractNum w:abstractNumId="11"><w:multiLevelType w:val="hybridMultilevel"/>${lvls("bullets")}</w:abstractNum><w:abstractNum w:abstractNumId="12"><w:multiLevelType w:val="hybridMultilevel"/>${lvls("numbers")}</w:abstractNum>${DEEPER.map(([id, start, fmt, text, left]) => `<w:abstractNum w:abstractNumId="${id}"><w:multiLevelType w:val="singleLevel"/><w:lvl w:ilvl="0"><w:start w:val="${start}"/><w:numFmt w:val="${fmt}"/><w:lvlText w:val="${text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="${left}" w:hanging="${left ? 360 : 0}"/></w:pPr></w:lvl></w:abstractNum>`).join("")}`;
const NUMS = '<w:num w:numId="11"><w:abstractNumId w:val="11"/></w:num><w:num w:numId="12"><w:abstractNumId w:val="12"/></w:num><w:num w:numId="13"><w:abstractNumId w:val="12"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>' + DEEPER.map(([id]) => `<w:num w:numId="${id}"><w:abstractNumId w:val="${id}"/></w:num>`).join("");
export const LISTS = [
  { text: "Launch checklist", dir: "ltr" },
  { text: "Brief the finance team", list: 11, marker: "•", dir: "ltr" },
  { text: LONG, list: 11, marker: "•", dir: "ltr" },
  { text: "Travel and hiring", list: 11, level: 1, marker: "◦", dir: "ltr" },
  { text: "Close the books", list: 12, marker: "1.", dir: "ltr" },
  { text: "Match the invoices", list: 12, level: 1, marker: "a.", dir: "ltr" },
  { text: "Publish the review", list: 12, marker: "2.", dir: "ltr" },
  { text: "قائمة الإطلاق", dir: "rtl" },
  { text: "إحاطة فريق المالية", bidi: true, list: 11, marker: "•", dir: "rtl" },
  { text: LONG_AR, bidi: true, list: 11, marker: "•", dir: "rtl" },
  { text: "السفر والتوظيف", bidi: true, list: 11, level: 1, marker: "◦", dir: "rtl" },
  { text: "إغلاق الدفاتر", bidi: true, list: 13, marker: "1.", dir: "rtl" },
  // No direction of its own: its letters turn it, never its marker's Latin one.
  { text: "مطابقة الفواتير", list: 13, level: 1, marker: "a.", dir: "rtl" },
  { text: "مراجعة العقود", bidi: true, list: 13, level: 1, marker: "b.", dir: "rtl" },
  { text: "نشر المراجعة", bidi: true, list: 13, marker: "2.", dir: "rtl" },
];
/** The third file: deeper levels, numbers of two digits, markers that follow their words, and long ones. */
export const DEEP = [
  { text: "Contract outline", dir: "ltr" },
  { text: "Scope", list: 11, marker: "•", dir: "ltr" },
  { text: "Services", list: 11, level: 1, marker: "◦", dir: "ltr" },
  { text: "Support hours", list: 11, level: 2, marker: "▪", dir: "ltr" },
  { text: "Eighth clause", list: 14, marker: "8.", dir: "ltr" },
  { text: "Ninth clause", list: 14, marker: "9.", dir: "ltr" },
  { text: "Tenth clause", list: 14, marker: "10.", dir: "ltr" },
  { text: "In the middle", jc: "center", list: 11, marker: "•", dir: "ltr", side: "center" },
  { text: "At the right", jc: "right", list: 11, marker: "•", dir: "ltr", side: "end" },
  { text: "المستوى الثالث", bidi: true, list: 11, level: 2, marker: "▪", dir: "rtl" },
  { text: "بند إلى اليسار", jc: "left", list: 11, marker: "•", dir: "rtl", side: "end" },
  { text: "Terms of payment", style: "Heading1", list: 15, marker: "Article IV.", dir: "ltr", long: true },
  { text: "Eighth annex", list: 16, marker: "viii.", dir: "ltr" },
];
export const BUDGET = [
  ["البند", "المبلغ", "التغيير"],
  ["السفر", "1,250.00", "-42"],
  ["التوظيف", "980.50", "17"],
];

/** The engine's own blank document with `body` as its body, the chart among its parts and the lists the files number by. */
export async function docWith(body) {
  const { zipEntries, zipOf } = await import("./zip.mjs");
  const glue = await import(pathToFileURL(join(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(join(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
  const put = (e, from, to) => {
    const was = e.data.toString("utf8");
    assert.ok(was.includes(from), `${e.name} holds ${from}`);
    return { name: e.name, data: Buffer.from(was.replace(from, to), "utf8") };
  };
  const parts = zipEntries(glue.create_blank("docx")).map((e) => {
    if (e.name === "word/document.xml") return put(e, "<w:body><w:p/>", `<w:body>${body}`);
    if (e.name === "word/numbering.xml") return put({ name: e.name, data: put(e, "<w:num ", `${ABSTRACTS}<w:num `).data }, "</w:numbering>", `${NUMS}</w:numbering>`);
    if (e.name === "word/_rels/document.xml.rels") return put(e, "</Relationships>", '<Relationship Id="rIdChart" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/chart.png"/></Relationships>');
    if (e.name === "[Content_Types].xml") return put(e, '<Default Extension="xml"', '<Default Extension="png" ContentType="image/png"/><Default Extension="xml"');
    return { name: e.name, data: e.data };
  });
  return zipOf([...parts, { name: "word/media/chart.png", data: chartPng() }]);
}
