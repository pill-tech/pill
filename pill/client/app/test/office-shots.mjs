// Pictures of Pill Office built in (PO-1B), for the 4-layer UI gate's layer 2: a workbook, a document and a deck
// opened Expanded, beside their thread, in Compare and as cards; editing a cell and a paragraph; a deck's shape picked
// (its frame, eight handles and the inspector), its text open, dragged onto a snap guide, and a slide dragged in the
// filmstrip (PO-2D); the capability
// disclosure on a deck with animations; an Arabic (right-to-left) document and deck; a save refused because the
// file moved on (the conflict notice); and unsaved edits held because the engine stopped while applying them again
// (the held notice, by a trap the page is made to answer), then Try again failing on another trap (still one line,
// Review 1 N2) or refused (the edits dropped, said, N3); #21955: a conflict where Cmd/Ctrl+S sends nothing and the
// composer shows no edit or selection chip (`conflict-guarded`), and edits the engine refuses on opening, dropped and
// said (`open-dropped`). Desktop (1440 by 900), tablet (834 by 1194, a finger) and phone (390 by 844, a finger), Dark and
// Light. The files are written by the prebuilt engine itself (`pill-office-wasm`) and kept by the demo hub. Not a
// test: a picture whose surface did not open is still taken, and named in manifest.json with what was missing.
//
// PO-2B (`xlsx-*` on the region budget): formulas recalculated (IronCalc) after an edit with Sum · Avg · Count; a list
// rule's dropdown open and an entry it refused; the filter list open and the rows it filtered; the fill handle's
// dashed target and the filled series; the Arabic sheet after a formula edit; and a smoke (desktop) that opens and
// closes the workbook five times, then checks every IronCalc worker ended, nothing left the origin and the page is
// not cross-origin isolated (`ironcalc-smoke-<mode>.json`).
//
// PO-2C's Pages (a `.docx` as Word prints it, painted by F-Office): a three-page report Expanded (`pages`), the Arabic
// document (`pages-arabic`), today's Word defaults in Aptos and Aptos Display with Calibri Light and Consolas
// (`pages-modern`), beside the thread (`pages-side`), in Compare's Text | Pages (`pages-readonly`), an edit
// staged in Edit and then shown in Pages (`pages-staged`), and the notice when its worker stops (`pages-error`). Edit's
// own regression picture is `docx-expanded` (`OFFICE_SHOTS_ONLY=edit` names it too).
//
//   CHROME=… node test/office-shots.mjs <folder>
//   OFFICE_SHOTS_ONLY=conflict,held,held-retry,held-dropped OFFICE_SHOTS_DEVICES=phone   (only these surfaces, on these devices)
//   OFFICE_SHOTS_FORMAT=webp OFFICE_SHOTS_SCALE=1 OFFICE_SHOTS_QUALITY=70   (small pictures to carry off a sandbox)
//   OFFICE_SHOTS_MODES=light OFFICE_SHOTS_DSF=1                   (only these modes; device pixels a CSS pixel, default 2)
//   OFFICE_SHOTS_CROPS=<folder>   also lossless crops of PO-2C's details at the pictures' own scale (no resampling): the
//                                 tool row (switch, chip), Compare's switch over its page, the side panel's seam, the
//                                 staged paragraph, the error notice; named in manifest.json with their boxes

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, hubRead, registerKept, rows, uploadKept, VERSIONS, workbook } from "./deliverables-seed.mjs";
import * as Unopened from "./office-unopened-files.mjs";
import { zipEntries, zipOf } from "./zip.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const here = dirname(fileURLToPath(import.meta.url));
const out = resolve(process.argv[2] ?? "office-shots");
mkdirSync(out, { recursive: true });

const MIME = {
  xlsx: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  docx: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  pptx: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
};

// ------------------------------------------------------------------------------------------------- the files

const WASM_DIR = resolve(here, "../src/deliverables/office/wasm");
const office = await import(pathToFileURL(join(WASM_DIR, "pill_office_wasm.js")).href);
office.initSync({ module: readFileSync(join(WASM_DIR, "pill_office_wasm_bg.wasm")) });
/** The engine's refusal is a plain object: said as an Error, so a seed that fails says why. */
const apply = (bytes, ops) => {
  try {
    return Buffer.from(office.apply_operations(bytes, J(ops)));
  } catch (e) {
    throw new Error(`seed edit refused: ${J(e)}`);
  }
};

function letter() {
  let b = office.create_blank("docx");
  b = apply(b, [
    { op: "docx_replace_text_range", block_index: 0, start: 0, end: 0, expect_text: "", new_text: "Quarterly letter to the board" },
    { op: "docx_set_paragraph_style", block_index: 0, style_id: "Title" },
    { op: "docx_insert_paragraph_after", block_index: 0, text: "Where we stand", style_id: "Heading1" },
    { op: "docx_insert_paragraph_after", block_index: 1, text: "Revenue grew 18% on the quarter, led by the Gulf region. Spend stayed inside the plan everywhere but the Levant, where hiring ran ahead of the budget by two roles." },
    { op: "docx_insert_paragraph_after", block_index: 2, text: "What comes next", style_id: "Heading1" },
    { op: "docx_insert_paragraph_after", block_index: 3, text: "We ask the board to approve the Maghreb line and to move 2,000 from the Levant to cover it. The detail is in the attached workbook." },
    { op: "docx_insert_paragraph_after", block_index: 4, text: "Thank you for your time." },
    { op: "docx_set_run_format", block_index: 2, start: 0, end: 19, format: { bold: true } },
  ]);
  return b;
}

/** A report long enough for three printed pages: a title, then three sections of seven paragraphs. */
function longLetter() {
  const words = "Revenue grew on the quarter, led by the Gulf region, while spend stayed inside the plan everywhere but the Levant, where hiring ran ahead of budget by two roles and travel by a fifth.";
  const ops = [
    { op: "docx_replace_text_range", block_index: 0, start: 0, end: 0, expect_text: "", new_text: "Quarterly report to the board" },
    { op: "docx_set_paragraph_style", block_index: 0, style_id: "Title" },
  ];
  let at = 0;
  for (let s = 1; s <= 3; s++) {
    ops.push({ op: "docx_insert_paragraph_after", block_index: at++, text: ["Where we stand", "What changed", "What comes next"][s - 1], style_id: "Heading1" });
    for (let p = 0; p < 7; p++) ops.push({ op: "docx_insert_paragraph_after", block_index: at++, text: `${words} ${words} ${words}` });
  }
  ops.push({ op: "docx_set_run_format", block_index: 2, start: 0, end: 20, format: { bold: true } });
  return apply(office.create_blank("docx"), ops);
}

function arabicLetter() {
  let b = office.create_blank("docx");
  b = apply(b, [
    { op: "docx_replace_text_range", block_index: 0, start: 0, end: 0, expect_text: "", new_text: "التقرير السنوي" },
    { op: "docx_set_paragraph_style", block_index: 0, style_id: "Title" },
    { op: "docx_insert_paragraph_after", block_index: 0, text: "نظرة عامة", style_id: "Heading1" },
    { op: "docx_insert_paragraph_after", block_index: 1, text: "نمت الإيرادات بنسبة ١٨٪ خلال الربع، بقيادة منطقة الخليج. وبقي الإنفاق ضمن الخطة في كل مكان باستثناء بلاد الشام." },
    { op: "docx_insert_paragraph_after", block_index: 2, text: "نطلب من المجلس الموافقة على بند المغرب العربي ونقل ٢٬٠٠٠ من بلاد الشام لتغطيته." },
  ]);
  return b;
}

// Today's Word defaults (PO-2C follow-up): a title in Aptos Display, body in Aptos with a bold paragraph, the older
// heading font Calibri Light and a code line in Consolas (both drawn with Word's next family: F-Office has no twin).
function modernLetter() {
  const esc = (t) => t.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  const words = "Revenue grew on the quarter, led by the Gulf region, while spend stayed inside the plan everywhere but the Levant, where hiring ran ahead of budget by two roles.";
  const paras = [
    { font: "Aptos Display", text: "Quarterly report to the board", size: 48 },
    { font: "Calibri Light", text: "Where we stand", size: 32 },
    { font: "Aptos", text: `${words} ${words}` },
    { font: "Aptos", text: "We ask the board to approve the Maghreb line and to move 2,000 from the Levant to cover it.", bold: true },
    { font: "Aptos Display", text: "What comes next", size: 32 },
    { font: "Aptos", text: `${words} The detail is in the attached workbook.` },
    { font: "Consolas", text: "=SUM(Budget!B2:B7) - SUM(Budget!C2:C7)" },
  ];
  const body = paras
    .map(({ font, text, size, bold }) => `<w:p><w:r><w:rPr><w:rFonts w:ascii="${font}" w:hAnsi="${font}" w:cs="${font}"/>${bold ? "<w:b/>" : ""}${size ? `<w:sz w:val="${size}"/><w:szCs w:val="${size}"/>` : ""}</w:rPr><w:t xml:space="preserve">${esc(text)}</w:t></w:r></w:p>`)
    .join("");
  const xml = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>${body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:body></w:document>`;
  return zipOf(zipEntries(office.create_blank("docx")).map((e) => (e.name === "word/document.xml" ? { name: e.name, data: Buffer.from(xml, "utf8") } : e)));
}

function deck(arabic = false) {
  let b = office.create_blank("pptx");
  const i = office.inspect_document(b);
  const s = i.deck.slides[0];
  const shapes = s.shapes.filter((x) => x.has_text_frame);
  const ops = [];
  if (shapes[0]) ops.push({ op: "pptx_replace_shape_text", slide_index: 0, shape: { index: shapes[0].shape_index }, new_text: arabic ? "خطة الإطلاق" : "Launch plan" });
  if (shapes[1]) ops.push({ op: "pptx_replace_shape_text", slide_index: 0, shape: { index: shapes[1].shape_index }, new_text: arabic ? "الربع الرابع" : "Q4, the Gulf first" });
  ops.push({ op: "pptx_duplicate_slide", slide_index: 0 });
  ops.push({ op: "pptx_add_text_box", slide_index: 1, x: 914400, y: 4_800_000, cx: 6400800, cy: 1_100_000, text: arabic ? "ثلاث خطوات للإطلاق" : "Three steps to launch: price, partners, people" });
  ops.push({ op: "pptx_duplicate_slide", slide_index: 1 });
  b = apply(b, ops);
  return b;
}

// A deck the engine keeps but does not fully edit here: one slide with animations (the disclosure's case).
function animatedDeck() {
  const entries = zipEntries(deck());
  const slide = entries.find((e) => e.name === "ppt/slides/slide1.xml");
  slide.data = Buffer.from(slide.data.toString("utf8").replace("</p:sld>", '<p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"/></p:par></p:tnLst></p:timing></p:sld>'), "utf8");
  return zipOf(entries);
}

// PO-2B's workbook: a budget whose formulas an agent wrote with no results (the file asks to be recalculated on
// open), a filter over its rows, a list rule (data validation) on its Status column, an Index column to fill, and an
// Arabic right-to-left sheet with formulas of its own.
const X = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
function gridRows(table) {
  const colOf = (c) => String.fromCharCode(65 + c);
  return table
    .map((row, r) => `<row r="${r + 1}">${row.map((v, c) => {
      const at = `${colOf(c)}${r + 1}`;
      if (v === null || v === undefined) return "";
      if (typeof v === "number") return `<c r="${at}"><v>${v}</v></c>`;
      if (v.startsWith("=")) return `<c r="${at}"><f>${X(v.slice(1))}</f></c>`;
      return `<c r="${at}" t="inlineStr"><is><t>${X(v)}</t></is></c>`;
    }).join("")}</row>`)
    .join("");
}
function gridBook() {
  const ns = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"';
  const budget = [
    ["Region", "Budget", "Spent", "Left", "Status", "Index"],
    ["Gulf", 42000, 31200, "=B2-C2", "On track", 1],
    ["Levant", 25000, 14980, "=B3-C3", "At risk", 2],
    ["Maghreb", 18000, 2100, "=B4-C4", "On track", null],
    ["Sahel", 12000, 11900, "=B5-C5", "Over", null],
    ["Nile", 30000, 9000, "=B6-C6", "On track", null],
    ["Horn", 8000, 7600, "=B7-C7", "At risk", null],
    ["Total", "=SUM(B2:B7)", "=SUM(C2:C7)", "=SUM(D2:D7)", null, null],
  ];
  const arabic = [
    ["المنطقة", "الميزانية", "المصروف", "المتبقي"],
    ["الخليج", 42000, 31200, "=B2-C2"],
    ["الشام", 25000, 14980, "=B3-C3"],
    ["المغرب العربي", 18000, 2100, "=B4-C4"],
    ["المجموع", "=SUM(B2:B4)", "=SUM(C2:C4)", "=SUM(D2:D4)"],
  ];
  const sheet1 = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet ${ns}><dimension ref="A1:F8"/><sheetViews><sheetView workbookViewId="0"/></sheetViews><cols><col min="1" max="1" width="14" customWidth="1"/></cols><sheetData>${gridRows(budget)}</sheetData><autoFilter ref="A1:E7"/><dataValidations count="1"><dataValidation type="list" allowBlank="1" showErrorMessage="1" errorTitle="Status" error="Pick On track, At risk or Over" sqref="E2:E7"><formula1>"On track,At risk,Over"</formula1></dataValidation></dataValidations></worksheet>`;
  const sheet2 = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet ${ns}><dimension ref="A1:D5"/><sheetViews><sheetView rightToLeft="1" workbookViewId="0"/></sheetViews><sheetData>${gridRows(arabic)}</sheetData></worksheet>`;
  const entries = [
    ["[Content_Types].xml", `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>`],
    ["_rels/.rels", `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>`],
    ["xl/workbook.xml", `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook ${ns}><sheets><sheet name="Budget" sheetId="1" r:id="rId1"/><sheet name="الميزانية" sheetId="2" r:id="rId2"/></sheets><definedNames><definedName name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">Budget!$A$1:$E$7</definedName></definedNames><calcPr calcId="191029" fullCalcOnLoad="1"/></workbook>`],
    ["xl/_rels/workbook.xml.rels", `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>`],
    ["xl/styles.xml", `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs></styleSheet>`],
    ["xl/worksheets/sheet1.xml", sheet1],
    ["xl/worksheets/sheet2.xml", sheet2],
  ];
  return zipOf(entries.map(([name, text]) => ({ name, data: Buffer.from(text, "utf8") })));
}

// ------------------------------------------------------------------------------------------------- seeding

const sha = (b) => createHash("sha256").update(b).digest("hex");

function commitMore(hub, thread, deliverable, name, mime, bytes, summary) {
  const head = hubRead(hub, "deliverables.get", { deliverable }).head?.id;
  const att = uploadKept(hub, name, mime, bytes);
  cmd(hub, "deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment: att }, sha256: sha(bytes), byte_size: bytes.length, summary, ...(head ? { expect_head: head } : {}) }, thread);
}

function seed(hub) {
  const project = rows(hub, "project")[0]?.id ?? null;
  const title = `Board pack ${Date.now().toString(36)}`;
  cmd(hub, "thread.create", { ...(project ? { project } : { project: null }), title, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === title)?.id;
  if (!thread) throw new Error("the thread was not made");
  const reg = (name, kind, bytes) => registerKept(hub, { project, thread, name, mime: MIME[kind], bytes: Buffer.from(bytes) });
  const w = { project, thread };
  w.xlsx = reg("Q4 budget.xlsx", "xlsx", workbook(VERSIONS[0]));
  commitMore(hub, thread, w.xlsx, "Q4 budget.xlsx", MIME.xlsx, workbook(VERSIONS[1]), "Added the Maghreb line");
  const l = letter();
  w.docx = reg("Board letter.docx", "docx", l);
  commitMore(hub, thread, w.docx, "Board letter.docx", MIME.docx, apply(l, [{ op: "docx_insert_paragraph_after", block_index: 5, text: "Signed for the finance team." }, { op: "docx_replace_text_range", block_index: 2, start: 13, end: 16, expect_text: "18%", new_text: "21%" }]), "Updated the growth figure");
  w.pptx = reg("Launch plan.pptx", "pptx", deck());
  w.animated = reg("Launch with motion.pptx", "pptx", animatedDeck());
  // Files that never open, in a thread of their own (their cards one under another), and a signed one that opens to be read.
  const finance = "Payroll handover";
  cmd(hub, "thread.create", { ...(project ? { project } : { project: null }), title: finance, harness: "claude-code" });
  w.unopened = rows(hub, "thread").find((t) => t.title === finance)?.id;
  if (!w.unopened) throw new Error("the unopened files' thread was not made");
  const regIn = (name, kind, bytes) => registerKept(hub, { project, thread: w.unopened, name, mime: MIME[kind], bytes });
  // An old `.xls` has no preview by its kind: the same card, beside the ones that say why.
  w.legacy = registerKept(hub, { project, thread: w.unopened, name: "2019 ledger.xls", mime: "application/vnd.ms-excel", bytes: Unopened.legacy() });
  w.large = regIn("Sales ledger 2026.xlsx", "xlsx", Unopened.large(workbook(VERSIONS[0])));
  w.unreadable = regIn("Vendor brief.docx", "docx", Unopened.text());
  w.foreign = regIn("Q3 figures.xlsx", "xlsx", Unopened.foreign());
  w.locked = regIn("Payroll.xlsx", "xlsx", Unopened.locked());
  // Where no revised file can be uploaded: a version since replaced, and a file in a folder of the Studio machine.
  w.since = reg("Bonus plan.xlsx", "xlsx", Unopened.locked());
  w.older = hubRead(hub, "deliverables.get", { deliverable: w.since }).head.id;
  commitMore(hub, thread, w.since, "Bonus plan.xlsx", MIME.xlsx, workbook(VERSIONS[1]), "Password removed");
  w.node = rows(hub, "node").find((n) => /studio/i.test(String(n.name ?? "")))?.id;
  w.path = join(dirname(hub), "files", "Film", "Crew pay.xlsx");
  mkdirSync(dirname(w.path), { recursive: true });
  writeFileSync(w.path, Unopened.locked());
  // A notice that delivers one.
  const posted = cmd(hub, "notice.post", { text: "Payroll is in. The workbook still has its password.", key: "unopened", ...(project ? { project } : {}), thread: w.unopened }, w.unopened);
  w.notice = J(posted).match(/"(ntc_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
  if (!w.notice) throw new Error("the notice was not posted");
  cmd(hub, "deliverable.pin", { notice: w.notice, deliverables: [{ deliverable: w.locked, revision: hubRead(hub, "deliverables.get", { deliverable: w.locked }).head.id }] });
  w.signed = reg("Signed budget.xlsx", "xlsx", Unopened.signed(workbook(VERSIONS[1])));
  w.arabicDoc = reg("التقرير السنوي.docx", "docx", arabicLetter());
  w.long = reg("Quarterly report.docx", "docx", longLetter());
  w.modern = reg("Modern report.docx", "docx", modernLetter());
  w.arabicDeck = reg("خطة الإطلاق.pptx", "pptx", deck(true));
  w.conflict = { dark: reg("Conflict budget dark.xlsx", "xlsx", workbook(VERSIONS[1])), light: reg("Conflict budget light.xlsx", "xlsx", workbook(VERSIONS[1])) };
  w.held = { dark: reg("Held budget dark.xlsx", "xlsx", workbook(VERSIONS[1])), light: reg("Held budget light.xlsx", "xlsx", workbook(VERSIONS[1])) };
  w.guarded = { dark: reg("Guarded budget dark.xlsx", "xlsx", workbook(VERSIONS[1])), light: reg("Guarded budget light.xlsx", "xlsx", workbook(VERSIONS[1])) };
  w.dropped = { dark: reg("Dropped budget dark.xlsx", "xlsx", workbook(VERSIONS[1])), light: reg("Dropped budget light.xlsx", "xlsx", workbook(VERSIONS[1])) };
  // PO-2B: one copy per picture that edits it, so each starts from the file as written.
  w.grid = {};
  for (const name of ["recalc", "validation", "refused", "filter", "filtered", "fill-preview", "filled", "arabic", "smoke"]) for (const m of ["dark", "light"]) w.grid[`${name}-${m}`] = reg(`Region budget ${name} ${m}.xlsx`, "xlsx", gridBook());
  return w;
}

// ------------------------------------------------------------------------------------------------- pictures

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const MODES = [
  { name: "dark", theme: "dark" },
  { name: "light", theme: "light" },
];
const ALL = ["desktop", "tablet", "phone"];

const FORMAT = ["jpeg", "webp"].includes(process.env.OFFICE_SHOTS_FORMAT ?? "") ? process.env.OFFICE_SHOTS_FORMAT : "png";
const EXT = FORMAT === "jpeg" ? "jpg" : FORMAT;
const SCALE = Number(process.env.OFFICE_SHOTS_SCALE) || 2;
const ON_MODES = (process.env.OFFICE_SHOTS_MODES ?? "").split(",").filter(Boolean);
const DSF = Number(process.env.OFFICE_SHOTS_DSF) || SCALE;
const CROPS = process.env.OFFICE_SHOTS_CROPS ? resolve(process.env.OFFICE_SHOTS_CROPS) : null;
if (CROPS) mkdirSync(CROPS, { recursive: true });

/**
 * PO-2C's details worth a lossless look, by surface: an expression giving a box in CSS pixels (`MAIN` is the surface),
 * and on which devices and modes. Crops are taken at the picture's own scale, so a 2x picture gives a 2x crop.
 */
const box = (expr, pad = 0) => `(() => { const e = ${expr}; if (!e) return null; const r = e.getBoundingClientRect(); return { x: Math.max(0, Math.round(r.left - ${pad})), y: Math.max(0, Math.round(r.top - ${pad})), width: Math.round(r.width + 2 * ${pad}), height: Math.round(r.height + 2 * ${pad}) }; })()`;
const topOf = (expr, h) => `(() => { const e = ${expr}; if (!e) return null; const r = e.getBoundingClientRect(); return { x: Math.round(r.left), y: Math.max(0, Math.round(r.top)), width: Math.round(r.width), height: Math.round(Math.min(r.height, ${h})) }; })()`;
const CROP_RULES = {
  "docx-expanded": [{ part: "tools", modes: ["dark"], expr: (m) => box(`document.querySelector(${JSON.stringify(`${m} .dlv-office-tools`)})`) }],
  pages: [{ part: "tools", modes: ["dark"], expr: (m) => box(`document.querySelector(${JSON.stringify(`${m} .dlv-office-tools`)})`) }],
  "pages-readonly": [{ part: "switch-and-page", devices: ["desktop"], modes: ["dark"], expr: (m) => topOf(`[...document.querySelectorAll(${JSON.stringify(`${m} .dlv-office-viewswitch`)})].find((g) => g.getClientRects().length > 0)?.closest(".dlv-office-docwrap")`, 300) }],
  "pages-side": [{ part: "seam", devices: ["desktop"], modes: ["dark"], expr: (m) => `(() => { const r = document.querySelector(${JSON.stringify(m)}).getBoundingClientRect(); return { x: Math.max(0, Math.round(r.left - 48)), y: Math.round(r.top), width: Math.round(Math.min(r.width + 48, 560)), height: 420 }; })()` }],
  "pages-staged": [{ part: "paragraph", devices: ["desktop"], modes: ["dark"], expr: (m) => topOf(`document.querySelector(${JSON.stringify(`${m} .dlv-pages-page[data-page="1"]`)})`, 230) }],
  "pages-error": [{ part: "notice", devices: ["desktop", "phone"], modes: ["dark"], expr: (m) => box(`document.querySelector(${JSON.stringify(`${m} .dlv-pages-error`)})`, 8) }],
};

/** `edit` is Edit's regression picture, `docx-expanded`. */
const ONLY = (process.env.OFFICE_SHOTS_ONLY ?? "").split(",").filter(Boolean).map((n) => (n === "edit" ? "docx-expanded" : n));
const ON_DEVICES = (process.env.OFFICE_SHOTS_DEVICES ?? "").split(",").filter(Boolean);

/**
 * Before any page script: the Office engine's worker answers `apply_operations_detailed` with a trap while
 * `sessionStorage["pill.shots.trap"]` is "1", as a worker trapping on that input (`panic = "abort"`) does, and with
 * the engine's refusal (`stale_hash`) while it is "refuse"; and the Pages worker answers `open` with a crash while
 * `sessionStorage["pill.shots.pagesTrap"]` is "1".
 */
const TRAP_WORKER = `(() => {
  const Real = window.Worker;
  if (!Real) return;
  window.Worker = class extends Real {
    postMessage(msg, transfer) {
      let trap = null;
      let pagesTrap = false;
      try { trap = sessionStorage.getItem("pill.shots.trap"); pagesTrap = sessionStorage.getItem("pill.shots.pagesTrap") === "1"; } catch {}
      if (pagesTrap && msg && msg.op === "open") {
        queueMicrotask(() => this.onmessage && this.onmessage({ data: { id: msg.id, ok: false, crashed: true, error: "unreachable" } }));
        return;
      }
      if ((trap === "1" || trap === "refuse") && msg && msg.method === "apply_operations_detailed") {
        const data = trap === "1" ? { id: msg.id, ok: false, crashed: true, error: "unreachable" } : { id: msg.id, ok: false, error: { code: "stale_hash", op_index: 0, op: "xlsx_set_cell_value", message: "changed" } };
        queueMicrotask(() => this.onmessage && this.onmessage({ data }));
        return;
      }
      return super.postMessage(msg, transfer);
    }
  };
})();`;

/** Counts the workers each page starts and ends, by name: the IronCalc worker must end with its editor. */
const COUNT_WORKERS = `(() => {
  const Real = window.Worker;
  if (!Real) return;
  const c = (window.__pillWorkers = { made: {}, ended: {} });
  window.Worker = class extends Real {
    constructor(url, opts) {
      super(url, opts);
      this.__name = (opts && opts.name) || "?";
      c.made[this.__name] = (c.made[this.__name] || 0) + 1;
    }
    terminate() {
      c.ended[this.__name] = (c.ended[this.__name] || 0) + 1;
      return super.terminate();
    }
  };
})();`;

const manifest = [];
const app = await openApp({ width: 1440, height: 900, scale: DSF });
await app.listen();
await app.send("Page.addScriptToEvaluateOnNewDocument", { source: TRAP_WORKER });
await app.send("Page.addScriptToEvaluateOnNewDocument", { source: COUNT_WORKERS });
try {
  const w = seed(app.hub);
  console.log(`seeded ${J(w)}`);
  await sleep(500);
  const go = (screen) => app.run(`__pill.go({ project: ${J(w.project)}, screen: ${J(screen)} })`);
  const wait = (sel, ms = 20_000) => app.until(`!!document.querySelector(${J(sel)})`, ms).then(() => true, () => false);
  const reload = async () => {
    await app.send("Page.reload", { ignoreCache: false });
    await sleep(500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await sleep(300);
  };
  const MAIN = "section.dlv:not([data-placement=inline])";
  const drawn = {
    xlsx: `${MAIN} .dlv-office .dlv-grid td`,
    docx: `${MAIN} .dlv-office .dlv-office-doc`,
    pptx: `${MAIN} .dlv-office .dlv-office-deck img`,
  };
  const expanded = (id, kind) => async () => {
    await go({ kind: "deliverable", id });
    if (!(await wait(MAIN))) return "no surface";
    if (!(await wait(drawn[kind], 25_000))) return `the ${kind} did not draw`;
    if (kind === "pptx") await settleDeck();
    await sleep(900);
    return null;
  };
  const insertText = (text) => app.send("Input.insertText", { text });
  const key = async (k, extra = {}) => {
    const codes = { Enter: 13, ArrowDown: 40, Escape: 27 };
    const base = { key: k, code: k.length === 1 ? `Key${k.toUpperCase()}` : k, windowsVirtualKeyCode: codes[k] ?? k.toUpperCase().charCodeAt(0), ...extra };
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...base });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
  };
  const cellSel = (r, c) => `${MAIN} [data-cell="${r}:${c}"]`;
  /** Picks a cell (or drags a range to `to`) the way a mouse does. */
  const pickCells = (from, to = from) =>
    app.run(`(() => { const a = document.querySelector(${J(cellSel(...from))}); const b = document.querySelector(${J(cellSel(...to))}); if (!a || !b) return false; a.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0, buttons: 1 })); b.dispatchEvent(new MouseEvent("mouseenter", { bubbles: true, buttons: 1 })); b.dispatchEvent(new MouseEvent("mouseup", { bubbles: true })); a.closest("table")?.dispatchEvent(new MouseEvent("mouseup", { bubbles: true })); return true; })()`);
  /** Types into the formula bar and presses Enter. */
  const typeBar = async (text) => {
    await app.run(`(document.querySelector(".dlv-formula .dlv-input")?.focus(), document.querySelector(".dlv-formula .dlv-input")?.select(), true)`);
    await insertText(text);
    await key("Enter");
  };
  /** The grid book open, its formulas recalculated for display (Left column filled in). */
  const gridOpen = (name) => async (mode) => {
    const id = w.grid[`${name}-${mode.name}`];
    const missing = await expanded(id, "xlsx")();
    if (missing) return missing;
    const ok = await app.until(`(document.querySelector(${J(cellSel(1, 3))})?.textContent ?? "").trim() !== ""`, 20_000).then(() => true, () => false);
    return ok ? null : "the formulas were not recalculated";
  };
  const PO2B = [
    {
      // Opened and closed five times: each IronCalc worker ends (its model freed) with its editor; no request leaves
      // the page's origin; the page is not cross-origin isolated (no COOP/COEP needed). Facts in ironcalc-smoke.json.
      name: "xlsx-ironcalc-smoke",
      on: ["desktop"],
      async open(mode) {
        const id = w.grid[`smoke-${mode.name}`];
        for (let i = 0; i < 5; i++) {
          const missing = await expanded(id, "xlsx")();
          if (missing) return `open ${i + 1}: ${missing}`;
          await app.until(`(document.querySelector(${J(cellSel(1, 3))})?.textContent ?? "").trim() !== ""`, 20_000).catch(() => {});
          await go({ kind: "thread", id: w.thread });
          await sleep(800);
        }
        const facts = await app.run(`({ workers: window.__pillWorkers ?? null, isolated: self.crossOriginIsolated === true, foreign: performance.getEntriesByType("resource").map((e) => e.name).filter((u) => { try { const o = new URL(u).origin; return o !== location.origin && !u.startsWith("blob:") && !u.startsWith("data:"); } catch { return false; } }) })`);
        writeFileSync(join(out, `ironcalc-smoke-${mode.name}.json`), J(facts, null, 1));
        console.log(`IRONCALC_SMOKE ${mode.name} ${J(facts)}`);
        const live = (name) => (facts?.workers?.made?.[name] ?? 0) - (facts?.workers?.ended?.[name] ?? 0);
        const made = facts?.workers?.made?.["pill-ironcalc"] ?? 0;
        const problems = [];
        if (made < 5) problems.push(`IronCalc started ${made} times in 5 opens`);
        // IronCalc lives exactly as long as its editor: never more of it running than of the editors' drawing engine
        // (surfaces the app keeps mounted keep both).
        if (live("pill-ironcalc") > live("pill-office-engine")) problems.push(`IronCalc workers outlived their editors: ${live("pill-ironcalc")} running, ${live("pill-office-engine")} drawing engines`);
        if (facts?.isolated) problems.push("the page is cross-origin isolated");
        if (facts?.foreign?.length) problems.push(`requests to other origins: ${facts.foreign.slice(0, 5).join(", ")}`);
        const again = await gridOpen("smoke")(mode);
        return problems.length ? problems.join("; ") : again;
      },
    },
    {
      name: "xlsx-recalc",
      on: ALL,
      async open(mode) {
        const missing = await gridOpen("recalc")(mode);
        if (missing) return missing;
        await pickCells([1, 1]);
        await sleep(200);
        await typeBar("50000");
        // The Left and Total results follow the edit.
        const fresh = await app.until(`(document.querySelector(${J(cellSel(1, 3))})?.textContent ?? "").replace(/\D/g, "") === "18800"`, 15_000).then(() => true, () => false);
        await pickCells([1, 1], [7, 3]);
        if (!(await wait(".dlv-sheet-stats", 8_000))) return "no Sum · Avg · Count";
        await sleep(600);
        return fresh ? null : "the Left result did not follow the edit";
      },
    },
    {
      name: "xlsx-validation",
      on: ALL,
      async open(mode) {
        const missing = await gridOpen("validation")(mode);
        if (missing) return missing;
        await pickCells([2, 4]);
        if (!(await wait(".dlv-list-btn", 8_000))) return "no list dropdown on the cell";
        await app.run(`(document.querySelector(${J(cellSel(2, 4))})?.focus(), true)`);
        await key("ArrowDown", { modifiers: 1 });
        if (!(await wait(".dlv-list-menu", 5_000))) {
          await app.run(`(document.querySelector(".dlv-list-btn")?.click(), true)`);
          if (!(await wait(".dlv-list-menu", 5_000))) return "the list did not open";
        }
        await sleep(500);
        return null;
      },
    },
    {
      name: "xlsx-validation-refused",
      on: ALL,
      async open(mode) {
        const missing = await gridOpen("refused")(mode);
        if (missing) return missing;
        await pickCells([3, 4]);
        await sleep(300);
        await typeBar("Maybe");
        if (!(await wait(`${MAIN} td[aria-invalid=true]`, 8_000))) return "the refused entry was not marked";
        await sleep(500);
        return null;
      },
    },
    {
      name: "xlsx-filter-open",
      on: ALL,
      async open(mode) {
        const missing = await gridOpen("filter")(mode);
        if (missing) return missing;
        if (!(await wait(".dlv-filter-btn", 10_000))) return "no filter buttons";
        await app.run(`(document.querySelectorAll(".dlv-filter-btn")[4]?.click(), true)`);
        if (!(await wait(".dlv-filter-pop .dlv-filter-item", 6_000))) return "the filter list did not open";
        await sleep(500);
        return null;
      },
    },
    {
      name: "xlsx-filtered",
      on: ALL,
      async open(mode) {
        const missing = await gridOpen("filtered")(mode);
        if (missing) return missing;
        if (!(await wait(".dlv-filter-btn", 10_000))) return "no filter buttons";
        await app.run(`(document.querySelectorAll(".dlv-filter-btn")[4]?.click(), true)`);
        if (!(await wait(".dlv-filter-pop .dlv-filter-item", 6_000))) return "the filter list did not open";
        // Keep "On track" only.
        await app.run(`(() => { for (const l of document.querySelectorAll(".dlv-filter-pop .dlv-filter-item")) { const box = l.querySelector("input"); if ((l.textContent.trim() === "On track") !== box.checked) box.click(); } return true; })()`);
        await sleep(200);
        await app.run(`([...document.querySelectorAll(".dlv-filter-actions button")].find((b) => b.textContent.trim() === "Apply")?.click(), true)`);
        if (!(await wait(".dlv-filter-clear", 6_000))) return "no filtered status";
        // A range picked too: the filter's status and the range's figures share the foot.
        await pickCells([1, 1], [5, 2]);
        if (!(await wait(".dlv-sheet-foot .dlv-sheet-stats[aria-live]", 6_000))) return "no Sum · Avg · Count beside the filter status";
        await sleep(500);
        return null;
      },
    },
    {
      name: "xlsx-fill-preview",
      on: ALL,
      async open(mode) {
        const missing = await gridOpen("fill-preview")(mode);
        if (missing) return missing;
        await pickCells([1, 5], [2, 5]);
        if (!(await wait(".dlv-fill-handle", 6_000))) return "no fill handle";
        await app.run(`(() => { const h = document.querySelector(".dlv-fill-handle"); const target = document.querySelector(${J(cellSel(6, 5))}); target.scrollIntoView({ block: "nearest", inline: "nearest" }); const to = target.getBoundingClientRect(); const at = h.getBoundingClientRect(); h.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, buttons: 1, pointerId: 1, clientX: at.x + 2, clientY: at.y + 2 })); h.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, buttons: 1, pointerId: 1, clientX: to.x + to.width / 2, clientY: to.y + to.height / 2 })); return true; })()`);
        if (!(await wait(`${MAIN} td.is-fill-preview`, 4_000))) return "no dashed fill target";
        await sleep(300);
        return null;
      },
    },
    {
      name: "xlsx-filled",
      on: ALL,
      async open(mode) {
        const missing = await gridOpen("filled")(mode);
        if (missing) return missing;
        // The handle dragged from Index 1, 2 down to row 7 and released: the series goes on (one undo step).
        await pickCells([1, 5], [2, 5]);
        if (!(await wait(".dlv-fill-handle", 6_000))) return "no fill handle";
        await app.run(`(() => { const h = document.querySelector(".dlv-fill-handle"); const target = document.querySelector(${J(cellSel(6, 5))}); target.scrollIntoView({ block: "nearest", inline: "nearest" }); const to = target.getBoundingClientRect(); const at = h.getBoundingClientRect(); h.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, buttons: 1, pointerId: 1, clientX: at.x + 2, clientY: at.y + 2 })); h.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, buttons: 1, pointerId: 1, clientX: to.x + to.width / 2, clientY: to.y + to.height / 2 })); h.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, pointerId: 1, clientX: to.x + to.width / 2, clientY: to.y + to.height / 2 })); return true; })()`);
        const filled = await app.until(`(document.querySelector(${J(cellSel(6, 5))})?.textContent ?? "").trim() === "6"`, 15_000).then(() => true, () => false);
        await sleep(500);
        return filled ? null : "the series was not filled";
      },
    },
    {
      name: "xlsx-arabic",
      on: ALL,
      async open(mode) {
        const missing = await gridOpen("arabic")(mode);
        if (missing) return missing;
        await app.run(`([...document.querySelectorAll(${J(`${MAIN} .dlv-tab`)})].find((t) => t.textContent.trim() === "الميزانية")?.click(), true)`);
        if (!(await app.until(`(document.querySelector(${J(cellSel(0, 0))})?.textContent ?? "").includes("المنطقة")`, 10_000).then(() => true, () => false))) return "the Arabic sheet did not open";
        await pickCells([1, 1]);
        await sleep(200);
        await typeBar("=40000+5000");
        const fresh = await app.until(`(document.querySelector(${J(cellSel(1, 3))})?.textContent ?? "").replace(/\D/g, "") === "13800"`, 15_000).then(() => true, () => false);
        await sleep(500);
        return fresh ? null : "the Arabic sheet's results did not follow the edit";
      },
    },
  ];

  /**
   * A deck left by the picture before: an open text editor closed (its own Escape), the keys taken off it, then any
   * gesture, guide or pick let go by the editor's own Escape (one per press).
   */
  const settleDeck = () =>
    app.run(`(() => {
      const edit = document.querySelector(${J(`${MAIN} .dlv-od-edit`)});
      if (edit) edit.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      document.activeElement?.blur?.();
      for (let n = 0; n < 3; n++) {
        const d = document.querySelector(${J(`${MAIN} .dlv-office-deck`)});
        if (!d || !d.querySelector(".dlv-od-sel, .dlv-od-guide, .dlv-od-film > li[data-drop], .dlv-od-film[data-dragging]")) break;
        d.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      }
      return true;
    })()`).catch(() => true);
  /**
   * Picks a deck's text shape (the topmost or the lowest) as a press and a click do, on the first slide that has one
   * on its canvas.
   */
  const pickShape = async (which) => {
    const tiles = await app.run(`document.querySelectorAll(${J(`${MAIN} .dlv-od-film .dlv-film`)}).length`);
    for (let i = 0; i < tiles; i++) {
      if (await app.run(`!!document.querySelector(${J(`${MAIN} .dlv-od-hit.is-text`)})`)) break;
      await app.run(`(document.querySelectorAll(${J(`${MAIN} .dlv-od-film .dlv-film`)})[${i + 1}]?.click(), true)`);
      await wait(`${MAIN} .dlv-od-hit.is-text`, 2_500);
      await sleep(300);
    }
    return pickOn(which);
  };
  const pickOn = (which) =>
    app.run(`(() => {
      const hits = [...document.querySelectorAll(${J(`${MAIN} .dlv-od-hit.is-text`)})].sort((a, b) => parseFloat(a.style.top) - parseFloat(b.style.top));
      const e = ${which === "first" ? "hits[0]" : "hits[hits.length - 1]"};
      if (!e) return false;
      const r = e.getBoundingClientRect();
      const o = { bubbles: true, cancelable: true, composed: true, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, button: 0, pointerId: 5, pointerType: "mouse", isPrimary: true };
      e.dispatchEvent(new PointerEvent("pointerdown", o));
      e.dispatchEvent(new PointerEvent("pointerup", o));
      e.click();
      return true;
    })()`);
  /** Pages, from the view switch of `scope`'s document; resolves once its first page is painted. */
  const pagesOn = async (scope = MAIN) => {
    const pressed = await app.run(`(() => { const b = [...document.querySelectorAll(${J(`${scope} .dlv-office-viewswitch button`)})].find((x) => x.textContent.trim() === "Pages" && x.getClientRects().length > 0); b?.click(); return !!b; })()`);
    if (!pressed) return "no Pages switch";
    if (!(await wait(`${scope} .dlv-pages-page[data-page="1"] canvas[data-painted], ${scope} .dlv-pages-error`, 60_000))) return "page 1 was not painted";
    const failed = await app.run(`document.querySelector(${J(`${scope} .dlv-pages-error`)})?.dataset.reason ?? null`);
    if (failed !== null) return `Pages failed: ${failed}`;
    const gaps = await app.run(`document.querySelector(${J(`${scope} .dlv-pages`)})?.dataset.fontGaps ?? null`);
    // A glyph a pack face draws blank (٪, ۔, ₿, … in Arimo CF and Tinos CF, compatifont/compatifont#98) is said too, but has a face.
    const faceless = (gaps ?? "").split(" | ").filter((g) => g && !/, which draws U\+[0-9A-F]{4,6} .+ blank \(\d+ in the document, in any font\)$/.test(g));
    if (faceless.length > 0) return `text drawn without a face: ${faceless.join(" | ")}`;
    await sleep(700);
    return null;
  };
  /**
   * itm_01MA2AQ3B2QJEZNGMKM1DYQRPH: Compare's stepper never says "No differences" beside Office's "What changed". Null
   * when it agrees; else what it said. Every stepper shown is read (the bar's from 880px, the row's under it).
   */
  const stepperAgrees = async () => {
    if (!(await wait(".dlv-office-diff", 20_000))) return "no semantic summary";
    const read = () =>
      app.run(`(() => {
        const d = document.querySelector(".dlv-office-diff");
        const said = [...document.querySelectorAll("section.dlv[data-placement=compare] .dlv-stepper")].filter((s) => s.getClientRects().length > 0).map((s) => s.textContent.trim());
        return { said, summary: d?.querySelector("summary")?.textContent.trim() ?? "", listed: d ? d.querySelectorAll("ul > li").length : -1 };
      })()`);
    let r = await read();
    for (let i = 0; i < 20; i++) {
      // The stepper walks exactly what is listed (one whole-file line when no change is listed but parts differ), and
      // says "No differences" only beside "No changes".
      const want = r.listed > 0 ? r.listed : /^What changed\s*No changes$/.test(r.summary) ? 0 : 1;
      const ok = r.said.length > 0 && r.said.every((t) => (want === 0 ? /No differences/.test(t) : !/No differences/.test(t) && new RegExp(`(?<!\\d)1 of ${want}(?!\\d)`).test(t)));
      if (ok) break;
      await sleep(250);
      r = await read();
      if (i === 19) return `the stepper says "${r.said.join(" | ")}" beside "${r.summary}" (${r.listed} listed)`;
    }
    // A thrown TypeError, a cleanup that is no function: never the engine worker's own warning that this server serves
    // Wasm without `application/wasm` (it falls back to `WebAssembly.instantiate`, and its words carry a TypeError).
    const halted = app.said
      .filter((x) => /TypeError|invalid cleanup|is not a function/i.test(x.text) && !/instantiateStreaming|application\/wasm/.test(x.text))
      .map((x) => x.text.slice(0, 200));
    return halted.length ? `the page threw: ${halted.join(" | ")}` : null;
  };
  /** Leaves Compare by its toggle and comes back: the summary goes with it, and the stepper agrees again after. */
  const compareAgain = (id, kind) => async () => {
    await go({ kind: "deliverable", id, view: "compare" });
    if (!(await wait("section.dlv[data-placement=compare] .dlv-compare"))) return "no Compare";
    await wait(drawn[kind], 25_000);
    const first = await stepperAgrees();
    if (first) return `entering: ${first}`;
    const toggle = `[...document.querySelectorAll("section.dlv .dlv-bar button")].find((b) => b.textContent.trim() === "Compare" && b.getClientRects().length > 0)`;
    // On a phone, outside Compare, Compare is an entry of More (the mobile placement's bar holds no toggle).
    const viaMore = async () => {
      const opened = await app.run(`(() => { const m = [...document.querySelectorAll("section.dlv .dlv-bar [aria-label=More]")].find((b) => b.getClientRects().length > 0); if (!m) return false; m.click(); return true; })()`);
      if (!opened) return false;
      const item = `[...document.querySelectorAll("[role=menuitem]")].find((m) => m.textContent.trim() === "Compare")`;
      if (!(await app.until(`!!${item}`, 5_000).then(() => true, () => false))) return false;
      return app.run(`(${item}.click(), true)`);
    };
    for (const [to, gone] of [["fullpage", true], ["compare", false]]) {
      const pressed = (await app.run(`(() => { const b = ${toggle}; if (!b) return false; b.click(); return true; })()`)) || (!gone && (await viaMore()));
      if (!pressed) return `no Compare toggle (nor More's Compare) to go ${to}`;
      const there = await app.until(`${gone ? "!" : ""}document.querySelector("section.dlv[data-placement=compare]")`, 15_000).then(() => true, () => false);
      if (!there) return `the toggle did not go ${to}`;
      await sleep(900);
      if (gone && (await app.run(`!!document.querySelector(".dlv-office-diff")`))) return "What changed stayed after leaving Compare";
    }
    await wait(drawn[kind], 25_000);
    const again = await stepperAgrees();
    if (again) return `again: ${again}`;
    await app.run(`(document.querySelector(".dlv-office-diff").open = true, true)`);
    await sleep(600);
    return null;
  };
  const pages = (id) => async () => (await expanded(id, "docx")()) ?? (await pagesOn());

  /**
   * An edit journaled, then the page opened again with the engine answering its replay with `trap`: "1" a trap (the
   * edits are held), "refuse" the engine's refusal (they no longer fit: dropped, #21955).
   */
  const journalThenReopen = async (id, trap) => {
    // A fresh page: a session an earlier surface left held stays locked in memory and takes no edit.
    await reload();
    const missing = await expanded(id, "xlsx")();
    if (missing) return missing;
    // An edit, journaled.
    await app.run(`(() => { const c = document.querySelector(${J(`${MAIN} [data-cell="1:1"]`)}); c.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); c.dispatchEvent(new MouseEvent("mouseup", { bubbles: true })); return true; })()`);
    await sleep(300);
    await app.run(`(document.querySelector(".dlv-formula .dlv-input")?.focus(), true)`);
    await app.run(`(document.querySelector(".dlv-formula .dlv-input")?.select(), true)`);
    await insertText("45000");
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    await sleep(1500);
    const journaled = await app.run(`Object.keys(sessionStorage).some((k) => k.startsWith("pill.office.journal:"))`);
    if (!journaled) return "the edit was not journaled";
    await app.run(`(sessionStorage.setItem("pill.shots.trap", ${J(trap)}), true)`);
    await reload();
    return await expanded(id, "xlsx")();
  };
  /** An edit journaled, then the page opened again with an engine that traps applying it: the edits are held. */
  const holdEdits = async (id) => {
    const missing = await journalThenReopen(id, "1");
    if (missing) return missing;
    if (!(await wait(".dlv-office-held", 15_000))) return "no held line";
    return null;
  };
  /** What the tray says waits ("1 cell edit"), or "" with no tray (no Steer field any more, #38561). */
  const trayWords = () => app.run(`document.querySelector(${J(`${MAIN} .dlv-tray-summary`)})?.textContent.replace(/\\s+/g, " ").trim() ?? ""`);
  const guardedRuns = { dark: 0, light: 0 };
  const tryAgain = () => app.run(`(() => { const b = document.querySelector(${J(`${MAIN} .dlv-office-held .dlv-notice-actions button`)}); b?.click(); return !!b; })()`);
  /** The notices under the bar, by their words. */
  const noticeWords = () => app.run(`[...document.querySelectorAll(${J(`${MAIN} .dlv-office > .dlv-notice`)})].map((n) => n.firstElementChild?.textContent.trim() ?? "")`);

  const SURFACES = [
    { name: "xlsx-expanded", on: ALL, open: expanded(w.xlsx, "xlsx") },
    { name: "docx-expanded", on: ALL, open: expanded(w.docx, "docx") },
    { name: "pptx-expanded", on: ALL, open: expanded(w.pptx, "pptx") },
    ...["xlsx", "docx", "pptx"].map((kind) => ({
      name: `${kind}-panel`,
      on: ["desktop"],
      async open() {
        await go({ kind: "thread", id: w.thread });
        const card = `.dlc[data-deliverable="${w[kind]}"]`;
        if (!(await wait(card))) return "no card in the thread";
        await sleep(1000);
        await app.run(`(() => { const c = document.querySelector(${J(card)}); c.scrollIntoView({ block: "center" }); (c.querySelector(".dlc-crop") ?? c.querySelector(".dlc-act") ?? c).click(); return true; })()`);
        if (!(await wait(MAIN))) return "the file did not open from its card";
        if (!(await wait(drawn[kind], 25_000))) return `the ${kind} did not draw`;
        await sleep(900);
        const placement = await app.run(`document.querySelector(${J(MAIN)})?.dataset.placement`);
        return placement === "panel" ? null : `opened ${placement}, not beside the thread`;
      },
    })),
    { name: "docx-compare-again", on: ["desktop", "phone"], open: compareAgain(w.docx, "docx") },
    ...["xlsx", "docx"].map((kind) => ({
      name: `${kind}-compare`,
      on: ["desktop", "tablet"],
      async open() {
        await go({ kind: "deliverable", id: w[kind], view: "compare" });
        if (!(await wait("section.dlv[data-placement=compare] .dlv-compare"))) return "no Compare";
        await wait(drawn[kind], 25_000);
        if (!(await wait(".dlv-office-diff", 20_000))) return "no semantic summary";
        await app.run(`(document.querySelector(".dlv-office-diff").open = true, true)`);
        await sleep(900);
        return stepperAgrees();
      },
    })),
    {
      name: "cards-inline",
      on: ["desktop", "phone"],
      async open() {
        await go({ kind: "thread", id: w.thread });
        if (!(await wait(`.dlc[data-deliverable="${w.pptx}"]`))) return "no cards";
        await sleep(2500);
        await app.run(`document.querySelector('.dlc[data-deliverable="${w.docx}"]')?.scrollIntoView({ block: "start" })`);
        await sleep(800);
        return null;
      },
    },
    {
      name: "capability-disclosure",
      on: ALL,
      async open() {
        const missing = await expanded(w.animated, "pptx")();
        if (missing) return missing;
        if (!(await wait(".dlv-cap-pill", 10_000))) return "no disclosure pill";
        await app.run(`(document.querySelector(".dlv-cap-pill").click(), true)`);
        if (!(await wait(".dlv-cap-pop", 5_000))) return "the disclosure did not open";
        await sleep(500);
        return null;
      },
    },
    // A file that never opens: why, and the way back in, on one card in the editor's place; no View only, no tools row.
    ...[["password-locked", "locked", "Locked with a password"], ["not-office", "foreign", "This isn't an Excel file"], ["too-large", "large", "Opens in Excel"], ["unreadable", "unreadable", "This file can't be read"]].map(([name, file, why]) => ({
      name,
      on: ALL,
      async open() {
        await go({ kind: "deliverable", id: w[file] });
        if (!(await wait(`${MAIN} .dlv-office > .dlv-fallback [role=alert]`, 25_000))) return "no card in the body";
        await sleep(500);
        const said = await app.run(`[...document.querySelectorAll(${J(`${MAIN} .dlv-fallback-said > p`)})].map((p) => p.textContent.trim())`);
        console.log(`UNOPENED ${name} ${J(said)}`);
        if (said[0] !== why) return `says ${J(said)}`;
        return (await app.run(`!!document.querySelector(".dlv-cap-pill")`)) ? "View only stands over a file that never opens" : null;
      },
    })),
    // The same card where no revised file can be uploaded: it ends after the first step.
    ...[["locked-older", { kind: "deliverable", id: w.since, rev: w.older }, w.project], ["locked-files", { kind: "files", node: w.node, path: w.path }, null]].map(([name, screen, of]) => ({
      name,
      on: ALL,
      async open() {
        await app.run(`__pill.go({ project: ${J(of)}, screen: ${J(screen)} })`);
        if (!(await wait(`${MAIN} .dlv-office > .dlv-fallback [role=alert]`, 25_000))) return "no card in the body";
        await sleep(700);
        const next = await app.run(`document.querySelector(${J(`${MAIN} .dlv-fallback-next`)}).textContent.trim()`);
        return next === "Remove the password in Excel." ? null : `says ${J(next)}`;
      },
    })),
    {
      // Delivered on a notice: the file is live there, its More with the upload the words name.
      name: "unopened-notice",
      on: ALL,
      async open() {
        await go({ kind: "needs", notice: w.notice });
        if (!(await wait(`${MAIN} .dlv-office > .dlv-fallback [role=alert]`, 25_000))) return "no card on the notice";
        await sleep(700);
        return null;
      },
    },
    // Their cards in the thread, from its foot (the newest two whole on a phone) and from its first card.
    ...[["unopened-cards", "locked"], ["unopened-cards-first", "legacy"]].map(([name, file]) => ({
      name,
      on: ALL,
      async open() {
        await go({ kind: "thread", id: w.unopened });
        const card = `.dlc[data-deliverable="${w[file]}"]`;
        // Scrolled again until it stays: a thread just opened keeps to its newest message.
        const drew = await app.until(`(() => { const c = document.querySelector(${J(card)}); if (!c) return false; c.scrollIntoView({ block: ${J(file === "locked" ? "end" : "start")} }); return !!c.querySelector(".dlv-fallback"); })()`, 25_000).then(() => true, () => false);
        if (!drew) return "the card did not say why";
        await sleep(900);
        return null;
      },
    })),
    {
      name: "signed-view-only",
      on: ALL,
      async open() {
        const missing = await expanded(w.signed, "xlsx")();
        if (missing) return missing;
        if (!(await wait(".dlv-cap-pill", 10_000))) return "no View only";
        await app.run(`(document.querySelector(".dlv-cap-pill").click(), true)`);
        if (!(await wait(".dlv-cap-pop", 5_000))) return "the list did not open";
        await sleep(500);
        return null;
      },
    },
    { name: "arabic-docx", on: ALL, open: expanded(w.arabicDoc, "docx") },
    { name: "arabic-pptx", on: ALL, open: expanded(w.arabicDeck, "pptx") },
    // PO-2D: the deck's canvas. Gestures are the page's own pointer events (a finger's on the tablet and the phone).
    {
      name: "pptx-selected",
      on: ALL,
      async open() {
        const missing = await expanded(w.pptx, "pptx")();
        if (missing) return missing;
        if (!(await pickShape("last"))) return "no text shape to pick";
        if (!(await wait(`${MAIN} .dlv-od-sel .dlv-od-handle`, 5_000))) return "no handles";
        if (!(await wait(`${MAIN} .dlv-od-panel`, 5_000))) return "no inspector";
        await sleep(400);
        return null;
      },
    },
    {
      name: "pptx-text-editing",
      on: ALL,
      async open() {
        const missing = await expanded(w.pptx, "pptx")();
        if (missing) return missing;
        if (!(await pickShape("first"))) return "no text shape to pick";
        await app.run(`(document.querySelector(${J(`${MAIN} .dlv-od-hit.is-selected`)})?.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })), true)`);
        if (!(await wait(`${MAIN} .dlv-od-edit[dir=auto]`, 5_000))) return "no inline text editor";
        await sleep(400);
        return null;
      },
    },
    {
      name: "pptx-dragging",
      on: ["desktop", "tablet"],
      async open() {
        const missing = await expanded(w.pptx, "pptx")();
        if (missing) return missing;
        if (!(await pickShape("last"))) return "no text shape to pick";
        // Pressed and dragged until its centre comes within reach of the slide's: held there, the guide drawn.
        const held = await app.run(`(() => {
          const e = document.querySelector(${J(`${MAIN} .dlv-od-hit.is-selected`)});
          const slide = document.querySelector(${J(`${MAIN} .dlv-od-slide`)});
          if (!e || !slide) return false;
          const r = e.getBoundingClientRect();
          const sr = slide.getBoundingClientRect();
          const x = r.left + r.width / 2, y = r.top + r.height / 2;
          const o = (cx, cy) => ({ bubbles: true, cancelable: true, composed: true, clientX: cx, clientY: cy, button: 0, buttons: 1, pointerId: 7, pointerType: "mouse", isPrimary: true });
          e.dispatchEvent(new PointerEvent("pointerdown", o(x, y)));
          const tx = sr.left + sr.width / 2 + sr.width * 0.004;
          e.dispatchEvent(new PointerEvent("pointermove", o(x + 8, y)));
          e.dispatchEvent(new PointerEvent("pointermove", o(tx, y - sr.height * 0.08)));
          return true;
        })()`);
        if (!held) return "no shape to drag";
        if (!(await wait(`${MAIN} .dlv-od-guide.is-v`, 3_000))) return "no snap guide";
        await sleep(300);
        return null;
      },
    },
    {
      name: "pptx-film-reorder",
      on: ["desktop", "phone"],
      async open() {
        const missing = await expanded(w.pptx, "pptx")();
        if (missing) return missing;
        const held = await app.run(`(() => {
          const tiles = [...document.querySelectorAll(${J(`${MAIN} .dlv-od-film > li .dlv-film`)})];
          if (tiles.length < 3) return false;
          const across = document.querySelector(${J(`${MAIN} .dlv-od-film`)}).hasAttribute("data-scroll-x");
          const a = tiles[0].getBoundingClientRect();
          const b = tiles[tiles.length - 1].getBoundingClientRect();
          const o = (cx, cy) => ({ bubbles: true, cancelable: true, composed: true, clientX: cx, clientY: cy, button: 0, buttons: 1, pointerId: 9, pointerType: "mouse", isPrimary: true });
          const x = a.left + a.width / 2, y = a.top + a.height / 2;
          tiles[0].dispatchEvent(new PointerEvent("pointerdown", o(x, y)));
          tiles[0].dispatchEvent(new PointerEvent("pointermove", o(x + (across ? 10 : 0), y + (across ? 0 : 10))));
          tiles[0].dispatchEvent(new PointerEvent("pointermove", across ? o(b.left + b.width / 2 - 4, y) : o(x, b.top + b.height / 2 - 4)));
          return true;
        })()`);
        if (!held) return "fewer than three slides";
        if (!(await wait(`${MAIN} .dlv-od-film > li[data-drop]`, 3_000))) return "no insertion line";
        await sleep(300);
        return null;
      },
    },
    {
      name: "arabic-pptx-selected",
      on: ["desktop", "phone"],
      async open() {
        const missing = await expanded(w.arabicDeck, "pptx")();
        if (missing) return missing;
        if (!(await pickShape("first"))) return "no text shape to pick";
        if (!(await wait(`${MAIN} .dlv-od-panel`, 5_000))) return "no inspector";
        await sleep(400);
        return null;
      },
    },
    { name: "pages", on: ALL, open: pages(w.long) },
    { name: "pages-arabic", on: ALL, open: pages(w.arabicDoc) },
    { name: "pages-modern", on: ALL, open: pages(w.modern) },
    {
      name: "pages-side",
      // Beside the thread only where the side panel is: a tablet opens a file full page.
      on: ["desktop"],
      async open() {
        await go({ kind: "thread", id: w.thread });
        const card = `.dlc[data-deliverable="${w.long}"]`;
        if (!(await wait(card))) return "no card in the thread";
        await sleep(1000);
        await app.run(`(() => { const c = document.querySelector(${J(card)}); c.scrollIntoView({ block: "center" }); (c.querySelector(".dlc-crop") ?? c.querySelector(".dlc-act") ?? c).click(); return true; })()`);
        if (!(await wait(MAIN))) return "the file did not open from its card";
        if (!(await wait(drawn.docx, 25_000))) return "the docx did not draw";
        const missing = await pagesOn();
        if (missing) return missing;
        const placement = await app.run(`document.querySelector(${J(MAIN)})?.dataset.placement`);
        return placement === "panel" ? null : `opened ${placement}, not beside the thread`;
      },
    },
    {
      name: "pages-readonly",
      on: ALL,
      async open() {
        await go({ kind: "deliverable", id: w.docx, view: "compare" });
        const cmp = "section.dlv[data-placement=compare]";
        if (!(await wait(`${cmp} .dlv-office-viewswitch`, 25_000))) return "no Text | Pages switch in Compare";
        return (await pagesOn(cmp)) ?? (await stepperAgrees());
      },
    },
    {
      name: "pages-staged",
      on: ALL,
      async open() {
        const missing = await expanded(w.long, "docx")();
        if (missing) return missing;
        await app.run(`(() => { const p = document.querySelector(${J(`${MAIN} .dlv-office-doc [data-block="2"] [data-text]`)}); p?.scrollIntoView({ block: "center" }); p?.dispatchEvent(new MouseEvent("mouseup", { bubbles: true })); return !!p; })()`);
        if (!(await wait(`${MAIN} .dlv-office-edit`, 5_000))) return "no edit box";
        await app.run(`(() => { const t = document.querySelector(${J(`${MAIN} .dlv-office-edit`)}); t.focus(); t.setSelectionRange(0, 0); return true; })()`);
        await insertText("Approved by the board on 12 December. ");
        return pagesOn();
      },
    },
    {
      name: "pages-error",
      on: ALL,
      async open() {
        // The letter, not the report: the report was left in Pages by the picture before.
        const missing = await expanded(w.docx, "docx")();
        if (missing) return missing;
        await app.run(`(sessionStorage.setItem("pill.shots.pagesTrap", "1"), true)`);
        await app.run(`[...document.querySelectorAll(${J(`${MAIN} .dlv-office-viewswitch button`)})].find((x) => x.textContent.trim() === "Pages" && x.getClientRects().length > 0)?.click()`);
        if (!(await wait(`${MAIN} .dlv-pages-error[role=alert]`, 15_000))) return "no notice";
        await sleep(400);
        return null;
      },
    },
    {
      name: "xlsx-editing",
      on: ALL,
      async open() {
        const missing = await expanded(w.xlsx, "xlsx")();
        if (missing) return missing;
        const cell = `${MAIN} [data-cell="2:1"]`;
        await app.run(`(() => { const c = document.querySelector(${J(cell)}); c.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); c.dispatchEvent(new MouseEvent("mouseup", { bubbles: true })); c.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); return true; })()`);
        if (!(await wait(".dlv-cell-input", 5_000))) return "no inline cell editor";
        await app.run(`(document.querySelector(".dlv-cell-input").select?.(), document.querySelector(".dlv-cell-input").focus(), true)`);
        await insertText("=B2*1.05");
        await sleep(500);
        return null;
      },
    },
    {
      name: "docx-editing",
      on: ALL,
      async open() {
        const missing = await expanded(w.docx, "docx")();
        if (missing) return missing;
        // A plain click (mouse up on the words) puts the caret in the paragraph's edit box.
        await app.run(`(() => { const p = document.querySelector(${J(`${MAIN} .dlv-office-doc [data-block="2"] [data-text]`)}); p?.scrollIntoView({ block: "center" }); p?.dispatchEvent(new MouseEvent("mouseup", { bubbles: true })); return !!p; })()`);
        await sleep(600);
        return null;
      },
    },
    {
      name: "conflict",
      on: ALL,
      async open(mode) {
        const id = w.conflict[mode.name];
        const missing = await expanded(id, "xlsx")();
        if (missing) return missing;
        await app.run(`(() => { const c = document.querySelector(${J(`${MAIN} [data-cell="1:1"]`)}); c.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); c.dispatchEvent(new MouseEvent("mouseup", { bubbles: true })); return true; })()`);
        await sleep(300);
        await app.run(`(document.querySelector(".dlv-formula .dlv-input")?.focus(), true)`);
        await app.run(`(document.querySelector(".dlv-formula .dlv-input")?.select(), true)`);
        await insertText("44000");
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
        // Someone else saves a newer version before the edit saves itself (`AUTOSAVE_MS` after it): its save is refused.
        await sleep(100);
        commitMore(app.hub, w.thread, id, `Conflict budget ${mode.name}.xlsx`, MIME.xlsx, workbook(VERSIONS[2]), "Moved 2,000 from Levant to Maghreb");
        if (!(await wait(".dlv-office-conflict", 10_000))) return "no conflict line";
        await sleep(500);
        return null;
      },
    },
    {
      name: "conflict-keyboard",
      on: ["desktop"],
      async open(mode) {
        // A fresh page: the conflict surface before it leaves its session in a conflict.
        await reload();
        const id = w.conflict[mode.name];
        const missing = await expanded(id, "xlsx")();
        if (missing) return missing;
        await app.run(`(() => { const c = document.querySelector(${J(`${MAIN} [data-cell="1:1"]`)}); c.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); c.dispatchEvent(new MouseEvent("mouseup", { bubbles: true })); return true; })()`);
        await sleep(300);
        await app.run(`(document.querySelector(".dlv-formula .dlv-input")?.focus(), true)`);
        await app.run(`(document.querySelector(".dlv-formula .dlv-input")?.select(), true)`);
        await insertText("44000");
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
        // Someone else saves a newer version before the edit saves itself (other bytes than the head the conflict
        // surface left); focus is on no control when the refused save turns the bar's tools into the notice.
        await sleep(100);
        commitMore(app.hub, w.thread, id, `Conflict budget ${mode.name}.xlsx`, MIME.xlsx, workbook(VERSIONS[0]), "Back to the first plan");
        await app.run(`(document.activeElement?.blur?.(), true)`);
        if (!(await wait(".dlv-office-conflict", 10_000))) return "no conflict line";
        await sleep(500);
        const focused = await app.run(`document.activeElement?.textContent?.trim() ?? null`);
        return focused === "Download my version" ? null : `focus on ${J(focused)}, not Download my version`;
      },
    },
    {
      name: "held",
      on: ALL,
      async open(mode) {
        const missing = await holdEdits(w.held[mode.name]);
        if (missing) return missing;
        await sleep(500);
        return null;
      },
    },
    {
      // Review 1 N2: Try again traps once more; the edits stay held and the held line is the only one.
      name: "held-retry",
      on: ALL,
      async open(mode) {
        const missing = await holdEdits(w.held[mode.name]);
        if (missing) return missing;
        if (!(await tryAgain())) return "no Try again";
        await sleep(1500);
        if (!(await wait(".dlv-office-held", 5_000))) return "the held line went away";
        const words = await noticeWords();
        return words.length === 1 ? null : `${words.length} notices: ${J(words)}`;
      },
    },
    {
      // Review 1 N3: Try again is refused; the held edits are dropped, and the notice says so.
      name: "held-dropped",
      on: ALL,
      async open(mode) {
        const missing = await holdEdits(w.held[mode.name]);
        if (missing) return missing;
        await app.run(`(sessionStorage.setItem("pill.shots.trap", "refuse"), true)`);
        if (!(await tryAgain())) return "no Try again";
        if (!(await app.until(`[...document.querySelectorAll(${J(`${MAIN} .dlv-office > .dlv-notice`)})].some((n) => /were dropped/.test(n.textContent))`, 10_000).then(() => true, () => false))) return "no dropped notice";
        await sleep(500);
        const held = await app.run(`!!document.querySelector(${J(`${MAIN} .dlv-office-held`)})`);
        return held ? "the held line stayed" : null;
      },
    },
    {
      // #21955 residuals 2 and #20494: in a conflict Cmd/Ctrl+S is kept from the browser and sends nothing (no Saving),
      // and the composer carries no edit count and no selection chip.
      name: "conflict-guarded",
      on: ALL,
      async open(mode) {
        await reload();
        const id = w.guarded[mode.name];
        const missing = await expanded(id, "xlsx")();
        if (missing) return missing;
        await app.run(`(() => { const c = document.querySelector(${J(`${MAIN} [data-cell="1:1"]`)}); c.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); c.dispatchEvent(new MouseEvent("mouseup", { bubbles: true })); return true; })()`);
        await sleep(300);
        await app.run(`(document.querySelector(".dlv-formula .dlv-input")?.focus(), true)`);
        await app.run(`(document.querySelector(".dlv-formula .dlv-input")?.select(), true)`);
        await insertText("46000");
        await key("Enter");
        await sleep(1500);
        const before = await trayWords();
        if (!/cell edit/.test(before)) return `no staged edit in the tray before the conflict (nothing to hide): ${J(before)}`;
        // Someone else saves a newer version meanwhile: other bytes than the head each run leaves.
        const other = ++guardedRuns[mode.name] % 2 === 1 ? VERSIONS[2] : VERSIONS[0];
        commitMore(app.hub, w.thread, id, `Guarded budget ${mode.name}.xlsx`, MIME.xlsx, workbook(other), "Moved 2,000 from Levant to Maghreb");
        await sleep(300);
        const cmdS = `window.dispatchEvent(new KeyboardEvent("keydown", { key: "s", metaKey: true, ctrlKey: true, bubbles: true, cancelable: true }))`;
        await app.run(`(${cmdS}, true)`);
        if (!(await wait(".dlv-office-conflict", 10_000))) return "no conflict line";
        await sleep(500);
        // Pressed again in the conflict: prevented (dispatchEvent says false), and no save starts for a second.
        const sent = await app.run(`(() => { window.__savingSeen = false; const t = setInterval(() => { if (document.querySelector(${J(`${MAIN} .dlv-save.is-saving, ${MAIN} .dlv-tool[aria-busy=true]`)})) window.__savingSeen = true; }, 20); setTimeout(() => clearInterval(t), 1000); return ${cmdS}; })()`);
        await sleep(1100);
        if (sent !== false) return "Cmd/Ctrl+S reached the browser in a conflict";
        if (await app.run(`window.__savingSeen`)) return "Cmd/Ctrl+S started a save in a conflict";
        if (!(await app.run(`!!document.querySelector(${J(`${MAIN} .dlv-office-conflict`)})`))) return "the conflict line went away";
        const after = await trayWords();
        if (/cell edit/.test(after)) return `staged edits still offered in a conflict: ${J(after)} (before: ${J(before)})`;
        return null;
      },
    },
    {
      // #21955 residual 3: edits the engine refuses when the file opens again are dropped and said, alone.
      name: "open-dropped",
      on: ALL,
      async open(mode) {
        const missing = await journalThenReopen(w.dropped[mode.name], "refuse");
        if (missing) return missing;
        if (!(await app.until(`[...document.querySelectorAll(${J(`${MAIN} .dlv-office > .dlv-notice`)})].some((n) => /were dropped/.test(n.textContent))`, 10_000).then(() => true, () => false))) return "no dropped notice";
        await sleep(500);
        const words = await noticeWords();
        if (words.length !== 1) return `${words.length} notices: ${J(words)}`;
        if (await app.run(`!!document.querySelector(${J(`${MAIN} .dlv-office-held`)})`)) return "held, not dropped";
        const left = await app.run(`Object.keys(sessionStorage).filter((k) => k.startsWith("pill.office.journal:")).length`);
        return left === 0 ? null : `${left} journals left in storage`;
      },
    },
    ...PO2B,
  ];

  for (const device of DEVICES.filter((d) => ON_DEVICES.length === 0 || ON_DEVICES.includes(d.name))) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: DSF, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const mode of MODES.filter((m) => ON_MODES.length === 0 || ON_MODES.includes(m.name))) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode.theme)}), true)`);
      await reload();
      for (const s of SURFACES) {
        if (!s.on.includes(device.name)) continue;
        if (ONLY.length > 0 && !ONLY.includes(s.name)) continue;
        const file = `${s.name}-${device.name}-${mode.name}.${EXT}`;
        let missing = null;
        try {
          missing = await s.open(mode);
        } catch (e) {
          missing = `failed: ${String(e?.message ?? e).slice(0, 300)}`;
        }
        await sleep(200);
        const facts = await app
          .run(`(() => { const s = document.querySelector(${J(MAIN)}); if (!s) return null; const r = s.getBoundingClientRect(); const o = s.querySelector(".dlv-office"); return { placement: s.dataset.placement, w: Math.round(r.width), h: Math.round(r.height), office: o ? { kind: o.dataset.kind, mode: o.dataset.mode } : null, save: s.querySelector(".dlv-save")?.textContent?.trim() ?? null, focused: document.activeElement === document.body ? "body" : (document.activeElement?.textContent?.trim().slice(0, 40) ?? null), tools: [...s.querySelectorAll(".dlv-tool")].map((b) => ({ text: b.textContent.trim(), disabled: b.disabled, primary: b.classList.contains("is-primary") })), overflowX: document.documentElement.scrollWidth > innerWidth + 1, deck: (() => { const d = s.querySelector(".dlv-office-deck"); if (!d) return null; const strip = (e) => (e ? { scrollX: e.hasAttribute("data-scroll-x"), down: e.scrollHeight > e.clientHeight + 1 } : null); return { handles: d.querySelectorAll(".dlv-od-handle").length, inspector: d.querySelector(".dlv-od-panel")?.className ?? null, bar: strip(d.querySelector(".dlv-od-panel.is-bar")), film: strip(d.querySelector(".dlv-od-film")), tools: strip(d.querySelector(".dlv-office-tools")), guides: d.querySelectorAll(".dlv-od-guide").length, drop: !!d.querySelector(".dlv-od-film > li[data-drop]"), editing: !!d.querySelector(".dlv-od-edit") }; })(), pages: (() => { const v = [...s.querySelectorAll(".dlv-office-viewswitch")].find((g) => g.getClientRects().length > 0); if (!v) return null; const scr = v.closest(".dlv-office-docwrap"); const on = scr ?? s; const pg = on.querySelector(".dlv-pages-page"); const sr = scr?.getBoundingClientRect(); const pr = pg?.getBoundingClientRect(); return { switch: [...v.querySelectorAll("button")].map((b) => ({ text: b.textContent.trim(), pressed: b.getAttribute("aria-pressed"), h: Math.round(b.getBoundingClientRect().height), w: Math.round(b.getBoundingClientRect().width) })), chip: on.querySelector(".dlv-office-pagechip")?.dataset.pages ?? null, fontGaps: on.querySelector(".dlv-pages")?.dataset.fontGaps ?? null, painted: on.querySelectorAll(".dlv-pages-page canvas[data-painted]").length, scrollerOverflowX: scr ? scr.scrollWidth > scr.clientWidth + 1 : null, edges: sr && pr ? { l: Math.round(pr.left - sr.left), r: Math.round(sr.right - pr.right) } : null }; })(), alerts: [...s.querySelectorAll("[role=alert], .dlv-notice")].map((a) => a.textContent.trim().slice(0, 140)), notices: [...s.querySelectorAll(".dlv-office > .dlv-notice")].map((n) => { const box = (e) => { const q = e.getBoundingClientRect(); return { l: Math.round(q.left), t: Math.round(q.top), r: Math.round(q.right), b: Math.round(q.bottom) }; }; const g = n.querySelector(".dlv-notice-actions"); return { cls: n.className, box: box(n), words: box(n.firstElementChild), group: g ? box(g) : null, buttons: [...n.querySelectorAll("button")].map((b) => ({ text: b.textContent.trim(), ...box(b) })), overflow: n.scrollWidth > n.clientWidth + 1 }; }) }; })()`)
          .catch(() => null);
        if (facts) facts.compare = await app.run(`(() => { const d = document.querySelector(".dlv-office-diff summary"); return d ? { stepper: [...document.querySelectorAll("section.dlv[data-placement=compare] .dlv-stepper")].filter((e) => e.getClientRects().length > 0).map((e) => e.textContent.trim()), summary: d.textContent.trim() } : null; })()`).catch(() => null);
        if (facts) facts.said = app.said.splice(0).filter((x) => x.level === "error" || x.level === "warning").slice(-8).map((x) => x.text.slice(0, 300));
        if (FORMAT === "png") await app.shot(join(out, file));
        else writeFileSync(join(out, file), Buffer.from((await app.send("Page.captureScreenshot", { format: FORMAT, quality: Number(process.env.OFFICE_SHOTS_QUALITY) || 70 })).data, "base64"));
        const crops = [];
        for (const rule of CROPS && !missing ? (CROP_RULES[s.name] ?? []) : []) {
          if ((rule.devices && !rule.devices.includes(device.name)) || (rule.modes && !rule.modes.includes(mode.name))) continue;
          const clip = await app.run(rule.expr(MAIN)).catch(() => null);
          if (!clip || clip.width < 1 || clip.height < 1) continue;
          const g = await app.send("Page.captureScreenshot", { format: "png", clip: { ...clip, scale: 1 } });
          const name = `${s.name}-${device.name}-${mode.name}-${rule.part}.png`;
          writeFileSync(join(CROPS, name), Buffer.from(g.data, "base64"));
          crops.push({ file: name, css: clip, scale: DSF });
        }
        manifest.push({ file, surface: s.name, device: device.name, mode: mode.name, dsf: DSF, missing, facts, ...(crops.length ? { crops } : {}) });
        console.log(`${missing ? "SHOT (missing)" : "SHOT"} ${file}${missing ? `: ${missing}` : ""} ${J(facts)}`);
        await app.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`).catch(() => {});
        if (s.name.includes("pptx")) await settleDeck();
        await app.run(`(sessionStorage.clear(), true)`).catch(() => {});
      }
    }
  }
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
  await app.close();
}
const missed = manifest.filter((m) => m.missing);
console.log(`${manifest.length} pictures in ${out}; ${missed.length} with something missing`);
process.exit(0);
