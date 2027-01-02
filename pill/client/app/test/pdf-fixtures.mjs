// PDFs written by hand for the PDF editor's tests (`pdf-editor.test.mjs`, `pdf-editor-browser.test.mjs`,
// `surface-move-unsaved-browser.test.mjs`, `pdf-words-browser.test.mjs`).

/**
 * A one-page PDF with words and a text field (`limits`: more of its entries), written by hand. `bookmark`: the title of
 * its one bookmark, to that page.
 */
export function samplePdf({ words = "Invoice 2026 SECRET-42 total due", field = true, limits = "", bookmark = "" } = {}) {
  const text = `BT /F1 18 Tf 72 700 Td (${words}) Tj ET`;
  const objs = [
    `<</Type/Catalog/Pages 2 0 R${field ? "/AcroForm<</Fields[6 0 R]/DA(/Helv 12 Tf 0 g)/DR<</Font<</Helv 3 0 R>>>>>>" : ""}${bookmark ? "/Outlines 7 0 R" : ""}>>`,
    "<</Type/Pages/Kids[4 0 R]/Count 1>>",
    "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    `<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R${field ? "/Annots[6 0 R]" : ""}>>`,
    `<</Length ${text.length}>>stream\n${text}\nendstream`,
    `<</Type/Annot/Subtype/Widget/FT/Tx/T(name)${limits}/Rect[72 600 300 620]/P 4 0 R/DA(/Helv 12 Tf 0 g)/F 4>>`,
    ...(bookmark ? ["<</Type/Outlines/First 8 0 R/Last 8 0 R/Count 1>>", `<</Title(${bookmark})/Parent 7 0 R/Dest[4 0 R/Fit]>>`] : []),
  ];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/**
 * A three-page vendor contract whose first page draws its words every way pdf.js puts them on a canvas: straight on the
 * page, in a transparency group (half see-through) and in a soft mask, each of the last two on a canvas of its own. Its
 * last page is a form: a company's name, a list of countries (one named in Arabic) and terms of several lines.
 */
export function rtlPdf() {
  const stream = (s, extra = "") => `<<${extra}/Length ${s.length}>>stream\n${s}\nendstream`;
  const line = (size, y, words) => `BT /F1 ${size} Tf 72 ${y} Td (${words}) Tj ET`;
  const first = [
    line(26, 724, "Vendor renewal"),
    line(13, 690, "Term: 24 months"),
    line(13, 668, "Annual fee: $48,000, invoiced quarterly in advance."),
    line(13, 646, "Either party may end this agreement with 60 days' notice."),
    "0.15 0.35 0.6 rg",
    line(15, 606, "Renewal owner: Ada Lovelace"),
    "q /Half gs /Group Do Q",
    "q /Masked gs 0.1 0.1 0.1 rg 60 480 480 50 re f Q",
    "0.85 g 72 200 220 90 re f 0 g",
    line(11, 180, "Figure 1. Spend by quarter"),
  ].join("\n");
  const fonts = "/Resources<</Font<</F1 3 0 R>>>>";
  const form = "/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Group<</S/Transparency/CS/DeviceRGB/I true>>";
  const widget = (field, rect) => `<</Type/Annot/Subtype/Widget${field}/Rect[${rect.join(" ")}]/P 8 0 R/DA(/Helv 12 Tf 0 g)/F 4>>`;
  const utf16 = (s) => `FEFF${[...s].map((c) => c.charCodeAt(0).toString(16).padStart(4, "0")).join("")}`;
  const page = (contents, resources = fonts) => `<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]${resources}/Contents ${contents} 0 R>>`;
  const objs = [
    /* 1 */ "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[12 0 R 13 0 R 14 0 R]/DA(/Helv 12 Tf 0 g)/DR<</Font<</Helv 3 0 R>>>>>>>>",
    /* 2 */ "<</Type/Pages/Kids[4 0 R 6 0 R 8 0 R]/Count 3>>",
    /* 3 */ "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    /* 4 */ page(5, "/Resources<</Font<</F1 3 0 R>>/XObject<</Group 10 0 R>>/ExtGState<</Half<</ca 0.5>>/Masked<</SMask<</S/Luminosity/G 11 0 R>>>>>>>>"),
    /* 5 */ stream(first),
    /* 6 */ page(7),
    /* 7 */ stream([line(22, 724, "Service levels"), line(13, 690, "Uptime of 99.9% in every calendar month"), line(13, 668, "Support answers within four hours")].join("\n")),
    /* 8 */ `<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]${fonts}/Contents 9 0 R/Annots[12 0 R 13 0 R 14 0 R]>>`,
    /* 9 */ stream([line(22, 724, "Signatures"), line(13, 690, "Signed for the vendor and for the customer"), line(11, 650, "Company"), line(11, 610, "Country"), line(11, 570, "Terms")].join("\n")),
    /* 10 */ stream(`0 g ${line(20, 560, "Draft for review")} 0.5 g 72 550 160 2 re f`, `${form}${fonts}`),
    /* 11 */ stream(`1 g ${line(24, 496, "Subject to approval")}`, `${form}${fonts}`),
    /* 12 */ widget("/FT/Tx/T(company)", [140, 643, 420, 663]),
    /* 13 */ widget(`/FT/Ch/Ff 131072/T(country)/Opt[(Estonia)<${utf16("الإمارات")}>]/V()`, [140, 603, 420, 623]),
    /* 14 */ widget("/FT/Tx/Ff 4096/T(terms)", [140, 523, 420, 583]),
  ];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/**
 * Two pages a stretch apart (about 1.4 MB): read by range, the second page's words come in a part of their own, asked for
 * only once that page is shown.
 */
export function farPdf() {
  const stream = (s) => `<</Length ${s.length}>>stream\n${s}\nendstream`;
  const words = (w) => stream(`BT /F1 24 Tf 72 700 Td (${w}) Tj ET`);
  const page = (contents) => `<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents ${contents} 0 R>>`;
  const far = stream("0".repeat(700_000));
  const objs = ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[4 0 R 6 0 R]/Count 2>>", "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>", page(5), words("First page"), page(8), far, words("Second page"), far];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/** Three pages of three shapes: a 16:9 slide, a Letter page and a 2.35:1 slide, each with its title. */
export function mixedPdf() {
  const pages = [[960, 540, "Board update"], [612, 792, "Vendor renewal"], [1269, 540, "Roadmap"]];
  const objs = ["<</Type/Catalog/Pages 2 0 R>>", `<</Type/Pages/Kids[${pages.map((_, i) => `${4 + 2 * i} 0 R`).join(" ")}]/Count ${pages.length}>>`, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"];
  pages.forEach(([w, h, title], i) => {
    const size = Math.round(w / 20);
    const text = `BT /F1 ${size} Tf ${size * 2} ${h - size * 3} Td (${title}) Tj ET\nBT /F1 ${Math.round(size / 2)} Tf ${size * 2} ${h - size * 5} Td (Spend, renewals and what comes next) Tj ET`;
    objs.push(`<</Type/Page/Parent 2 0 R/MediaBox[0 0 ${w} ${h}]/Resources<</Font<</F1 3 0 R>>>>/Contents ${5 + 2 * i} 0 R>>`, `<</Length ${text.length}>>stream\n${text}\nendstream`);
  });
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/**
 * A one-page sign-up form: a company and a contact, fields tall enough to be typed in place under a finger too. `twice`:
 * no contact, the company's one field in both boxes. `picks`: a checkbox (`agree`) and a choice (`plan`) under them too.
 */
export function formPdf({ twice = false, picks = false } = {}) {
  const text = [["Sign-up", 24, 700], ["Company", 11, 610], ["Contact", 11, 530]].map(([words, size, y]) => `BT /F1 ${size} Tf 72 ${y} Td (${words}) Tj ET`).join("\n");
  const field = (name, y) => `<</Type/Annot/Subtype/Widget/FT/Tx/T(${name})/Rect[72 ${y} 460 ${y + 44}]/P 4 0 R/DA(/Helv 12 Tf 0 g)/F 4>>`;
  const box = (parent, y) => `<</Type/Annot/Subtype/Widget/Parent ${parent} 0 R/Rect[72 ${y} 460 ${y + 44}]/P 4 0 R/F 4>>`;
  const look = (s) => `<</Type/XObject/Subtype/Form/BBox[0 0 20 20]/Length ${s.length}>>stream\n${s}\nendstream`;
  const objs = [
    `<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[${twice ? "8 0 R" : picks ? "6 0 R 7 0 R 8 0 R 9 0 R" : "6 0 R 7 0 R"}]/DA(/Helv 12 Tf 0 g)/DR<</Font<</Helv 3 0 R>>>>>>>>`,
    "<</Type/Pages/Kids[4 0 R]/Count 1>>",
    "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R/Annots[6 0 R 7 0 R" + (picks ? " 8 0 R 9 0 R" : "") + "]>>",
    `<</Length ${text.length}>>stream\n${text}\nendstream`,
    ...(twice ? [box(8, 560), box(8, 480), "<</FT/Tx/T(company)/DA(/Helv 12 Tf 0 g)/Kids[6 0 R 7 0 R]>>"] : [field("company", 560), field("contact", 480)]),
    ...(picks
      ? [
          "<</Type/Annot/Subtype/Widget/FT/Btn/T(agree)/Rect[72 430 92 450]/P 4 0 R/F 4/AP<</N<</Yes 10 0 R/Off 11 0 R>>>>/AS/Off/V/Off>>",
          "<</Type/Annot/Subtype/Widget/FT/Ch/Ff 131072/T(plan)/Opt[(Basic)(Plus)(Premium)]/V()/Rect[72 370 300 414]/P 4 0 R/DA(/Helv 12 Tf 0 g)/F 4>>",
          look("0 0 0 rg 4 4 12 12 re f"),
          look(""),
        ]
      : []),
  ];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}

/**
 * Three pages of words a choice can go wrong on (`pdf-words-browser.test.mjs`): two columns written line by line across
 * both, as many typesetters write them, so the order of the text is never the order it is read in; words turned on
 * their side (in the text, and stamped in the margin), a ligature and a word cut at a line's end; and a page of its own.
 */
export function columnsPdf() {
  const line = (size, x, y, words) => `BT /F1 ${size} Tf ${x} ${y} Td (${words}) Tj ET`;
  const left = ["Harbour traffic rose in spring", "as two new berths opened and", "the night crane crews doubled", "their shifts before the summer", "peak reached the outer quay."];
  const right = ["Fuel prices fell over the same", "months, so carriers kept their", "older ships in service longer", "and put off the refits planned", "for the end of the year."];
  const contents = [
    [line(24, 72, 720, "Harbour report"), ...left.flatMap((l, i) => [line(12, 72, 670 - i * 18, l), line(12, 330, 670 - i * 18, right[i])]), "0.85 g 72 420 468 90 re f 0 g", line(10, 72, 400, "Figure 1. Berths in use")],
    [line(24, 72, 720, "Notes on method"), "BT /F1 14 Tf 0 1 -1 0 330 662 Tm (Turned side) Tj ET", "BT /F1 12 Tf 0 1 -1 0 570 560 Tm (Filed in May 2026) Tj ET", line(14, 180, 640, "The of\\256ce counted every berth"), line(14, 180, 600, "Each count was made at mid-"), line(14, 180, 582, "night and again at noon")],
    [line(24, 72, 720, "Closing page"), line(14, 72, 660, "Nothing further to report")],
  ].map((c) => c.join("\n"));
  const objs = ["<</Type/Catalog/Pages 2 0 R>>", `<</Type/Pages/Kids[${contents.map((_, i) => `${4 + 2 * i} 0 R`).join(" ")}]/Count ${contents.length}>>`, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"];
  contents.forEach((text, i) => objs.push(`<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents ${5 + 2 * i} 0 R>>`, `<</Length ${text.length}>>stream\n${text}\nendstream`));
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return new Uint8Array(Buffer.from(body, "latin1"));
}
