// A services agreement in redline, as Word writes one: three people's insertions and deletions in body paragraphs and
// in a table's cells, a clause moved, words and a paragraph formatted anew, a paragraph inserted and one deleted whole,
// a change in the header, and margin comments (a thread of two replies, one alone, a resolved one, one in a cell).
// Every name and figure is made up.

import { zipOf } from "./docx-fixture.mjs";

export const MAYA = "Maya Haddad";
export const DANIEL = "Daniel Okafor";
export const PRIYA = "Priya Nair";
export const DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

const NS =
  'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14 w15"';
const esc = (t) => t.replace(/&/g, "&amp;").replace(/</g, "&lt;");
const t = (text, rpr = "") => `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${esc(text)}</w:t></w:r>`;
const gone = (text) => `<w:r><w:delText xml:space="preserve">${esc(text)}</w:delText></w:r>`;
/** A Word file of its own ids: each revision takes the next. */
function writer() {
  let id = 100;
  const who = (author, day) => `w:id="${++id}" w:author="${author}" w:date="2026-12-${day}T09:30:00Z"`;
  return {
    ins: (author, day, text) => `<w:ins ${who(author, day)}>${t(text)}</w:ins>`,
    del: (author, day, text) => `<w:del ${who(author, day)}>${gone(text)}</w:del>`,
    from: (author, day, text) => `<w:moveFromRangeStart w:id="90" w:author="${author}" w:date="2026-12-${day}T09:30:00Z" w:name="move1"/><w:moveFrom ${who(author, day)}>${t(text)}</w:moveFrom><w:moveFromRangeEnd w:id="90"/>`,
    to: (author, day, text) => `<w:moveToRangeStart w:id="91" w:author="${author}" w:date="2026-12-${day}T09:30:00Z" w:name="move1"/><w:moveTo ${who(author, day)}>${t(text)}</w:moveTo><w:moveToRangeEnd w:id="91"/>`,
    bolded: (author, day, text) => `<w:r><w:rPr><w:b/><w:rPrChange ${who(author, day)}><w:rPr/></w:rPrChange></w:rPr><w:t xml:space="preserve">${esc(text)}</w:t></w:r>`,
    markIns: (author, day) => `<w:rPr><w:ins ${who(author, day)}/></w:rPr>`,
    markDel: (author, day) => `<w:rPr><w:del ${who(author, day)}/></w:rPr>`,
    centred: (author, day) => `<w:jc w:val="center"/><w:pPrChange ${who(author, day)}><w:pPr/></w:pPrChange>`,
  };
}
const on = (id, inner) => `<w:commentRangeStart w:id="${id}"/>${inner}<w:commentRangeEnd w:id="${id}"/><w:r><w:commentReference w:id="${id}"/></w:r>`;
let para = 0;
const p = (inner, ppr = "") => `<w:p w14:paraId="${(0x10000000 + ++para).toString(16).toUpperCase()}">${ppr && `<w:pPr>${ppr}</w:pPr>`}${inner}</w:p>`;
const heading = (text) => p(t(text), '<w:pStyle w:val="Heading2"/>');
const cell = (inner) => `<w:tc><w:tcPr><w:tcW w:w="3120" w:type="dxa"/></w:tcPr>${p(inner)}</w:tc>`;

const STYLES = `<?xml version="1.0" encoding="UTF-8"?><w:styles ${NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Georgia" w:hAnsi="Georgia"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="276" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:rPr><w:b/><w:sz w:val="40"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/></w:rPr></w:style></w:styles>`;
const BORDERS = `<w:tblBorders>${["top", "left", "bottom", "right", "insideH", "insideV"].map((s) => `<w:${s} w:val="single" w:sz="4" w:color="BFBFBF"/>`).join("")}</w:tblBorders>`;

/** The blocks, by place: what the tests point at. */
export const AT = { title: 0, parties: 1, term: 3, notice: 4, fees: 6, table: 7, added: 8, liability: 10, cut: 11, law: 13, moved: 14, plain: 15 };
export const PLAIN = "Each party signs this agreement on the date set out beside its name.";

/** The file's bytes. `track`: Word is recording changes in it. */
export function legalRedline({ track = false } = {}) {
  para = 0;
  const w = writer();
  const body = [
    p(t("Services Agreement"), '<w:pStyle w:val="Title"/>'),
    p(`${t("This agreement is made between Northwind Studio LLC (the ")}${w.del(MAYA, "14", "Provider")}${w.ins(MAYA, "14", "Supplier")}${t(") and Harbour Labs Ltd (the Client).")}`),
    heading("1. Term"),
    p(`${t("The agreement starts on 1 January 2027 and runs for ")}${w.del(DANIEL, "15", "twelve (12)")}${w.ins(DANIEL, "15", "twenty-four (24)")}${t(" months unless ended earlier under ")}${w.bolded(PRIYA, "16", "clause 4")}${t(".")}`),
    p(`${t("Either party may end it on ")}${on(1, `${w.del(MAYA, "14", "thirty (30)")}${w.ins(MAYA, "14", "sixty (60)")}${t(" days' written notice")}`)}${t(". ")}${w.from(DANIEL, "15", "Notice by email is valid when sent.")}`),
    heading("2. Fees"),
    p(`${t("The Client pays each invoice within ")}${on(4, t("thirty days"))}${t(" of receiving it")}${w.ins(PRIYA, "16", ", and interest at 4% a year on any sum paid late")}${t(".")}`),
    `<w:tbl><w:tblPr><w:tblW w:w="9360" w:type="dxa"/>${BORDERS}</w:tblPr><w:tblGrid><w:gridCol w:w="3120"/><w:gridCol w:w="3120"/><w:gridCol w:w="3120"/></w:tblGrid><w:tr>${cell(t("Service"))}${cell(t("Monthly fee"))}${cell(t("Review"))}</w:tr><w:tr>${cell(t("Design retainer"))}${cell(`${w.del(DANIEL, "15", "USD 8,000")}${w.ins(DANIEL, "15", "USD 9,500")}`)}${cell(on(5, t("Quarterly")))}</w:tr><w:tr>${cell(t("Support"))}${cell(t("USD 2,400"))}${cell(`${t("Yearly")}${w.ins(MAYA, "17", ", in June")}`)}</w:tr></w:tbl>`,
    p(w.ins(MAYA, "17", "Fees are fixed for the first year. After that the Supplier may raise them once a year by no more than 3%."), w.markIns(MAYA, "17")),
    heading("3. Liability"),
    p(`${t("Neither party is liable for loss of profit. ")}${on(6, t("Total liability is capped at the fees paid in the last twelve months."))}`),
    p(w.del(DANIEL, "15", "The Provider accepts no liability for work done by subcontractors."), w.markDel(DANIEL, "15")),
    heading("4. Governing law"),
    p(t("This agreement is governed by the laws of England and Wales."), w.centred(PRIYA, "16")),
    p(w.to(DANIEL, "15", "Notice by email is valid when sent.")),
    p(t(PLAIN)),
  ].join("");
  const comment = (id, author, day, paraId, text) => `<w:comment w:id="${id}" w:author="${author}" w:date="2026-12-${day}T10:05:00Z" w:initials="${author.replace(/[^A-Z]/g, "")}"><w:p w14:paraId="${paraId}">${t(text)}</w:p></w:comment>`;
  const comments = [
    comment(1, DANIEL, "15", "20000001", "Sixty days is long for a two-year term. Would forty-five work?"),
    comment(2, MAYA, "16", "20000002", "Our finance team needs sixty to close a quarter."),
    comment(3, DANIEL, "17", "20000003", "Fine by us, if clause 2 keeps the late interest."),
    comment(4, PRIYA, "16", "20000004", "Say calendar days, so nobody argues over weekends."),
    comment(5, MAYA, "17", "20000005", "Can we review every six months instead?"),
    comment(6, PRIYA, "14", "20000006", "Checked with the insurer: the cap matches the policy."),
  ];
  const ex = (paraId, parent, done) => `<w15:commentEx w15:paraId="${paraId}"${parent ? ` w15:paraIdParent="${parent}"` : ""} w15:done="${done ? 1 : 0}"/>`;
  const rel = (id, type, target) => `<Relationship Id="${id}" Type="${type}" Target="${target}"/>`;
  const R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
  const ct = (part, type) => `<Override PartName="/word/${part}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.${type}+xml"/>`;
  const xml = (s) => `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>${s}`;
  return Buffer.from(
    zipOf({
      "[Content_Types].xml": xml(`<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>${ct("document.xml", "document.main")}${ct("styles.xml", "styles")}${ct("settings.xml", "settings")}${ct("header1.xml", "header")}${ct("comments.xml", "comments")}${ct("commentsExtended.xml", "commentsExtended")}</Types>`),
      "_rels/.rels": xml(`<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${rel("rId1", `${R}/officeDocument`, "word/document.xml")}</Relationships>`),
      "word/document.xml": xml(`<w:document ${NS}><w:body>${body}<w:sectPr><w:headerReference w:type="default" r:id="rId3"/><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr></w:body></w:document>`),
      "word/_rels/document.xml.rels": xml(`<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${rel("rId1", `${R}/styles`, "styles.xml")}${rel("rId2", `${R}/settings`, "settings.xml")}${rel("rId3", `${R}/header`, "header1.xml")}${rel("rId4", `${R}/comments`, "comments.xml")}${rel("rId5", "http://schemas.microsoft.com/office/2011/relationships/commentsExtended", "commentsExtended.xml")}</Relationships>`),
      "word/styles.xml": STYLES,
      "word/settings.xml": xml(`<w:settings ${NS}>${track ? "<w:trackRevisions/>" : ""}</w:settings>`),
      "word/header1.xml": xml(`<w:hdr ${NS}><w:p>${t("Draft ")}${w.del(PRIYA, "16", "2")}${w.ins(PRIYA, "16", "3")}</w:p></w:hdr>`),
      "word/comments.xml": xml(`<w:comments ${NS}>${comments.join("")}</w:comments>`),
      "word/commentsExtended.xml": xml(`<w15:commentsEx ${NS}>${ex("20000001")}${ex("20000002", "20000001")}${ex("20000003", "20000001")}${ex("20000004")}${ex("20000005")}${ex("20000006", null, true)}</w15:commentsEx>`),
    }),
  );
}

/** A Word file of the paragraphs given, each its own XML inside `w:p`; Word is recording changes in it. `comments`: their ids, all Maya's. */
export function smallDocx(paragraphs, { comments = [], footnote = false } = {}) {
  const types = [["document", "document.main"], ["settings", "settings"], ...(comments.length ? [["comments", "comments"]] : []), ...(footnote ? [["footnotes", "footnotes"]] : [])];
  const rels = types.slice(1).map(([name], k) => `<Relationship Id="rId${k + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/${name}" Target="${name}.xml"/>`).join("");
  const note = (id, type, text) => `<w:footnote w:id="${id}"${type && ` w:type="${type}"`}><w:p><w:r><w:t>${text}</w:t></w:r></w:p></w:footnote>`;
  return zipOf({
    "[Content_Types].xml": `<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>${types.map(([name, type]) => `<Override PartName="/word/${name}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.${type}+xml"/>`).join("")}</Types>`,
    "_rels/.rels": `<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>`,
    "word/document.xml": `<?xml version="1.0" encoding="UTF-8"?><w:document ${NS}><w:body>${paragraphs.map((inner) => `<w:p>${inner}</w:p>`).join("")}<w:sectPr/></w:body></w:document>`,
    "word/settings.xml": `<?xml version="1.0" encoding="UTF-8"?><w:settings ${NS}><w:trackRevisions/></w:settings>`,
    "word/_rels/document.xml.rels": `<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${rels}</Relationships>`,
    ...(comments.length ? { "word/comments.xml": `<?xml version="1.0" encoding="UTF-8"?><w:comments ${NS}>${comments.map((id) => `<w:comment w:id="${id}" w:author="${MAYA}" w:date="2026-12-14T09:30:00Z"><w:p><w:r><w:t>Is this right?</w:t></w:r></w:p></w:comment>`).join("")}</w:comments>` } : {}),
    ...(footnote ? { "word/footnotes.xml": `<?xml version="1.0" encoding="UTF-8"?><w:footnotes ${NS}>${note(-1, "separator", "")}${note(0, "continuationSeparator", "")}${note(1, "", "See the schedule.")}</w:footnotes>` } : {}),
  });
}
