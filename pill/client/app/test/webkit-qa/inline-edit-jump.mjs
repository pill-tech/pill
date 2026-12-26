// An inline editor never moves what it edits, and never changes its type: measured as a page computes it, in Chromium and
// WebKit, with a mouse and under a finger (itm_01MAJC7TCGEV6HH7WQBFRSDVWY: on an iPad a sheet's cell blew up to 16px and
// its column grew while it was typed in). The app as a person meets it (demo/run.mjs: a real hub, a stand-in node, the
// built app), its files on that hub:
//
//   sheet     "Q1 2027 Operating Model.xlsx": I9 (a column with no width of its own), an empty cell, the widest words of
//             an unsized column, a narrow and a wide column, a filled head, a large font, a tall row's three vertical
//             alignments, with words and empty, a merge; each at rest, open, typed long into, left open past the
//             pause that saves it, and put away by Escape, which puts back what it held; watched every frame in between
//   noted     a noted cell of that workbook, centred
//   tab       that workbook's sheet name, renamed in the foot
//   scroll    a longer sheet: scrolled back to its start within a few frames of Escape in a far cell, typed into and saved
//             or not, at the page's own speed and (Chromium) six times slower: it stays where it was scrolled to
//   docpara   an 11pt paragraph and a 20pt line; doctable a table's cell (a word, a number)
//   docrtl    an Arabic table's cell: a word, a figure alone, an empty one, and one typed long into and saved by the pause
//   grid      a CSV's cell (words, a number) and a column's name
//   slide     a text box on a slide; pdf a form's field and a new text box
//   rename    a thread's row in the sidebar, and its title
//   fresh     a channel's Fresh after, its minutes typed; form New project's and Pre-approve's fields
//   find      a phone on its side: Find in file, over a sheet's words and over the surface's own
//
// The sheet and the slide typed into are a copy of their own each time: the pause saves what is typed.
//
// Held for each: every column's and row's size, the open field's font size, and where its words stand, all as at rest.
//
//   PLAYWRIGHT_DIR=<folder with node_modules/playwright> node test/webkit-qa/inline-edit-jump.mjs --out <file.json> \
//     [--dist <built app>] [--shots <folder>] [--engines chromium,webkit] [--views desktop,ipad-land,ipad-port,phone]
//     [--only sheet,tab,…] [--label after] [--report-only 1]
//
// Needs a built app and the hub and stand-in node in pill/target/release: on a sandbox, sheet-cell-edit-perf-boat.sh
// builds them and runs inline-edit-jump-suites.sh, which runs this for each engine and view at once.

import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { createServer } from "node:net";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const APP = resolve(HERE, "../..");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const OUT = resolve(arg("out", join(tmpdir(), "inline-edit-jump.json")));
const DIST = arg("dist", "");
const LABEL = arg("label", "after");
const SHOTS = arg("shots", "");
const ENGINES = arg("engines", "chromium,webkit").split(",").filter(Boolean);
const ONLY = arg("only", "").split(",").filter(Boolean);
const REPORT_ONLY = arg("report-only", "0") === "1";
if (SHOTS) mkdirSync(resolve(SHOTS), { recursive: true });

const IPAD_UA = "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const IPHONE_UA = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const VIEW_IDS = arg("views", "desktop,ipad-land,ipad-port,phone").split(",");
const VIEWS = [
  { id: "desktop", width: 1440, height: 900, coarse: false, dsf: 1 },
  { id: "ipad-land", width: 1194, height: 834, coarse: true, dsf: 2, ua: IPAD_UA },
  { id: "ipad-port", width: 834, height: 1194, coarse: true, dsf: 2, ua: IPAD_UA },
  { id: "phone", width: 390, height: 844, coarse: true, dsf: 3, ua: IPHONE_UA },
].filter((v) => VIEW_IDS.includes(v.id));

// ----------------------------------------------------------------------------------------------------------- the files

const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const PPTX = "application/vnd.openxmlformats-officedocument.presentationml.presentation";
const DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const WIDEST = "Contribution after regional overheads";

/**
 * The operating model, as an .xlsx: a dark head, money by month from column B, A and F and G given widths, H to L none.
 * Styles: 1 the head (white bold on dark), 2 a large font, 3 top, 4 middle, 5 bottom, 6 centred, 7 money.
 */
async function operatingModel() {
  const { workbook } = await import("../deliverables-seed.mjs");
  const { zipEntries, zipOf } = await import("../zip.mjs");
  const col = (i) => String.fromCharCode(65 + i);
  const heads = ["Line item", "Jan", "Feb", "Mar", "Q1", "%", "Owner", "Plan", "Var", "Prior", "Basis", "Check"];
  const lines = ["Subscription revenue", "Services revenue", "Total revenue", "Cloud hosting", "Support", "Cost of revenue", "Gross profit", "Research", "Sales and marketing", "General and administrative", "Operating expenses", "Operating income", "Net interest", "Tax provision", "Net income", "Headcount", "Cash at period end"];
  const cells = new Map();
  const put = (r, c, v, s = 0) => cells.set(`${r}:${c}`, { v, s });
  heads.forEach((h, c) => put(0, c, h, 1));
  lines.forEach((name, i) => {
    const r = i + 1;
    put(r, 0, name);
    const m = [1, 2, 3].map((k) => 1200 + ((i * 137 + k * 61) % 800));
    m.forEach((v, k) => put(r, k + 1, v, 7));
    put(r, 4, m.reduce((a, b) => a + b, 0), 7);
    put(r, 5, (i * 7) % 40);
    put(r, 6, ["Finance", "Sales", "Platform"][i % 3], 6);
    put(r, 7, 3600 + ((i * 211) % 900), 7);
    put(r, 8, ((i * 53) % 190) - 60, 7);
  });
  put(5, 10, WIDEST);
  put(11, 1, "Top", 3);
  put(11, 2, "Mid", 4);
  put(11, 3, "Foot", 5);
  put(11, 10, "", 3);
  put(11, 11, "", 4);
  put(13, 1, "Merged over two", 6);
  cells.delete("13:2");
  put(15, 0, "Large", 2);
  const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;");
  let rows = "";
  for (let r = 0; r <= lines.length; r++) {
    let out = "";
    for (let c = 0; c < 12; c++) {
      const x = cells.get(`${r}:${c}`);
      if (!x) continue;
      const at = `r="${col(c)}${r + 1}"${x.s ? ` s="${x.s}"` : ""}`;
      out += x.v === "" ? `<c ${at}/>` : typeof x.v === "number" ? `<c ${at}><v>${x.v}</v></c>` : `<c ${at} t="inlineStr"><is><t>${esc(x.v)}</t></is></c>`;
    }
    rows += `<row r="${r + 1}"${r === 11 ? ' ht="54" customHeight="1"' : ""}>${out}</row>`;
  }
  const NS = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"';
  const HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';
  const xf = (font, fill, align = "", num = 0) => `<xf numFmtId="${num}" fontId="${font}" fillId="${fill}" borderId="0" xfId="0" applyFont="1" applyFill="1" applyNumberFormat="1"${align ? ` applyAlignment="1"><alignment ${align}/></xf>` : "/>"}`;
  const styles = `${HEAD}<styleSheet ${NS}><fonts count="3"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><color rgb="FFFFFFFF"/><name val="Calibri"/></font><font><sz val="18"/><name val="Calibri"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF1F2937"/><bgColor indexed="64"/></patternFill></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="8">${xf(0, 0)}${xf(1, 2)}${xf(2, 0)}${xf(0, 0, 'vertical="top"')}${xf(0, 0, 'vertical="center"')}${xf(0, 0, 'vertical="bottom"')}${xf(0, 0, 'horizontal="center"')}${xf(0, 0, "", 3)}</cellXfs></styleSheet>`;
  const cols = `<cols><col min="1" max="1" width="28" customWidth="1"/><col min="6" max="6" width="5" customWidth="1"/><col min="7" max="7" width="14" customWidth="1"/></cols>`;
  const sheet = `${HEAD}<worksheet ${NS}>${cols}<sheetData>${rows}</sheetData><mergeCells count="1"><mergeCell ref="B14:C14"/></mergeCells></worksheet>`;
  return zipOf(
    zipEntries(workbook([["x"]])).map((e) => {
      const text = { "xl/worksheets/sheet1.xml": sheet, "xl/styles.xml": styles, "xl/workbook.xml": e.data.toString("utf8").replace('name="Summary"', 'name="Operating model"') }[e.name];
      return text ? { name: e.name, data: Buffer.from(text, "utf8") } : e;
    }),
  );
}
/** The cells edited, `row:column` from 0, and what each stands for; an empty one, and one aligned as it is with words. */
const CELLS = [
  ["8:8", "I9, a number in a column with no width of its own"],
  ["8:9", "J9, an empty cell in a column with none"],
  ["5:10", "K6, the widest words of a column with none"],
  ["8:5", "F9, a narrow column"],
  ["8:0", "A9, words in a wide column"],
  ["0:8", "I1, a head, white on dark"],
  ["8:6", "G9, centred"],
  ["15:0", "A16, an 18pt line"],
  ["11:1", "B12, a tall row, top"],
  ["11:2", "C12, a tall row, middle"],
  ["11:3", "D12, a tall row, bottom"],
  ["11:9", "J12, a tall row, empty", "11:3"],
  ["11:10", "K12, a tall row, empty, top", "11:1"],
  ["11:11", "L12, a tall row, empty, middle", "11:2"],
  ["13:1", "B14, merged with C14"],
];
const NOTED = [["10:6", "G11, noted and centred"]];

/** An Arabic budget: a figure alone is drawn left to right at the right of its cell. */
const RTL_TABLE = [
  ["البند", "المبلغ", "التغيير"],
  ["السفر", "1,250.00", "-42"],
  ["التوظيف", "980.50", ""],
];

/** A form of one page: a name and a notes field tall enough to be typed in on the page, whatever the pointer. */
function formPdf() {
  const text = "BT /F1 20 Tf 72 720 Td (Supplier details) Tj ET BT /F1 11 Tf 72 672 Td (Company name) Tj ET BT /F1 11 Tf 72 592 Td (Notes) Tj ET";
  const field = (name, rect, extra = "") => `<</Type/Annot/Subtype/Widget/FT/Tx/T(${name})/Rect[${rect.join(" ")}]/P 4 0 R/DA(/Helv 12 Tf 0 g)/F 4${extra}>>`;
  const objs = [
    "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[6 0 R 7 0 R]/DA(/Helv 12 Tf 0 g)/DR<</Font<</Helv 3 0 R>>>>>>>>",
    "<</Type/Pages/Kids[4 0 R]/Count 1>>",
    "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R/Annots[6 0 R 7 0 R]>>",
    `<</Length ${text.length}>>stream\n${text}\nendstream`,
    field("company", [72, 616, 400, 660]),
    field("notes", [72, 480, 540, 580], "/Ff 4096"),
  ];
  let body = "%PDF-1.7\n";
  const at = [];
  objs.forEach((o, i) => {
    at.push(body.length);
    body += `${i + 1} 0 obj${o}endobj\n`;
  });
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(body, "latin1");
}

/** The deck: the blank file's title slide with a text box of its own at 24pt, bold and centred. */
async function deck() {
  const { readFileSync } = await import("node:fs");
  const dir = join(APP, "src/deliverables/office/wasm");
  const o = await import(join(dir, "pill_office_wasm.js"));
  o.initSync({ module: readFileSync(join(dir, "pill_office_wasm_bg.wasm")) });
  const apply = (b, ops) => o.apply_operations(b, J(ops));
  let b = o.create_blank("pptx");
  b = apply(b, [{ op: "pptx_add_text_box", slide_index: 0, x: 1524000, y: 4600000, cx: 9144000, cy: 640000, text: SLIDE_WORDS }]);
  const box = o.inspect_document(b).deck.slides[0].shapes.find((s) => s.text === SLIDE_WORDS);
  b = apply(b, [{ op: "pptx_set_shape_style", slide_index: 0, shape: typeof box.shape_id === "number" ? { id: box.shape_id } : { index: box.shape_index }, style: { text: { size_pt: 24, bold: true, color: "1F2937" }, alignment: "center" } }]);
  return Buffer.from(b);
}
const SLIDE_WORDS = "Q1 operating review";

// ------------------------------------------------------------------------------------------------------------ the demo

function freePort() {
  return new Promise((res, rej) => {
    const s = createServer();
    s.on("error", rej);
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => res(port));
    });
  });
}
const live = { dir: "", demo: null };
const signalGroup = (pid, sig) => {
  try {
    process.kill(-pid, sig);
    return true;
  } catch {
    return false;
  }
};
process.on("exit", () => {
  if (live.demo?.pid) signalGroup(live.demo.pid, "SIGKILL");
  if (live.dir) rmSync(live.dir, { recursive: true, force: true, maxRetries: 3 });
});
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.once(sig, () => process.exit(130));

async function startDemo() {
  const port = await freePort();
  const dir = (live.dir = mkdtempSync(join(tmpdir(), "pill-inline-edit-")));
  const demo = (live.demo = spawn(process.execPath, [join(APP, "demo/run.mjs"), "--port", String(port), "--dir", dir, "--threads", "0", ...(DIST ? ["--dist", resolve(DIST)] : [])], { stdio: ["ignore", "pipe", "pipe"], detached: true }));
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  await new Promise((res, rej) => {
    const t = setTimeout(() => rej(new Error(`the demo did not start in 240s: ${log.slice(-3000)}`)), 240_000);
    demo.stdout.on("data", (d) => {
      log += d;
      if (String(d).includes("app: http")) clearTimeout(t), res();
    });
    demo.on("exit", (c) => (clearTimeout(t), rej(new Error(`the demo stopped (${c}): ${log.slice(-3000)}`))));
  });
  const { cmd, hubRead, rows, registerKept, workbook } = await import("../deliverables-seed.mjs");
  const { fontDoc } = await import("../docs-edit-box-font-probe.mjs");
  const { docWith, paraXml, tableXml } = await import("../docs-rtl-fixture.mjs");
  const { showcaseFiles } = await import("../../demo/deliverables-showcase.mjs");
  const shown = Object.fromEntries((await showcaseFiles()).map((f) => [f.key, f.revisions.at(-1).bytes]));
  const hub = join(dir, "hub");
  const project = rows(hub, "project")[0]?.id ?? null;
  const title = "Q1 2027 planning";
  cmd(hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === title)?.id;
  // The noted sheet's own: its notes are sent to its thread, which would change the head `rename` measures.
  cmd(hub, "thread.create", { project, title: "Model review", harness: "claude-code" });
  const reviewed = rows(hub, "thread").find((t) => t.title === "Model review")?.id;
  // So are the files the others came to be measured without: a tenth in that thread puts two digits in its head's count.
  const APART = ["noted", "docrtl", "tall"];
  /** A file kept as a deliverable; the noted sheet with a note on each cell of `NOTED`. */
  const made = (key) => {
    const [name, mime, bytes] = files[key];
    const by = APART.includes(key) ? reviewed : thread;
    const id = registerKept(hub, { project, thread: by, name, mime, bytes });
    if (key !== "noted") return id;
    const d = hubRead(hub, "deliverables.get", { deliverable: id });
    const revision = d.head?.id ?? d.deliverable?.head_revision;
    for (const [rc] of NOTED) {
      const [r, c] = rc.split(":").map(Number);
      const range = `${String.fromCharCode(65 + c)}${r + 1}`;
      cmd(hub, "deliverable.note_add", { deliverable: id, revision, selector: { kind: "cells", sheet_name: "Operating model", range }, body: `Check ${range}.`, send: true }, by);
    }
    return id;
  };
  const files = {
    sheet: ["Q1 2027 Operating Model.xlsx", XLSX, await operatingModel()],
    noted: ["Q1 2027 Operating Model, noted.xlsx", XLSX, await operatingModel()],
    tall: ["Orders by week.xlsx", XLSX, workbook(Array.from({ length: 40 }, (_, y) => Array.from({ length: 21 }, (_, x) => (y ? (x ? y * 21 + x : `Order ${y}`) : `Week ${x}`))))],
    docrtl: ["Budget by item.docx", DOCX, await docWith(`${paraXml({ text: "ملخص الربع" })}${tableXml(RTL_TABLE, true)}${paraXml({ text: "Signed for the finance team." })}`)],
    docpara: ["Quarterly review.docx", DOCX, await fontDoc()],
    doctable: ["Board letter.docx", DOCX, shown.docx],
    grid: ["Regional orders.csv", "text/csv", shown.csv],
    slide: ["Q1 review.pptx", PPTX, await deck()],
    pdf: ["Supplier form.pdf", "application/pdf", formPdf()],
    notes: ["Launch plan.md", "text/markdown", shown.md],
  };
  const ids = Object.fromEntries(Object.keys(files).map((key) => [key, made(key)]));
  /** A file as it was first registered: a new copy of it once it has been typed into. */
  const typed = new Set();
  const fresh = (key) => {
    if (!typed.has(key)) return typed.add(key), ids[key];
    const id = made(key);
    if (id === ids[key]) throw new Error(`${key}: registered again as the same deliverable`);
    return (ids[key] = id);
  };
  return { port, project, thread, title, ids, fresh, channel: rows(hub, "channel")[0]?.name };
}

// --------------------------------------------------------------------------------------------------------- in the page

const MAIN = "section.dlv:not([data-placement=inline])";
const STILL = `(async () => { await document.fonts.ready; let last = '', same = 0; for (let n = 0; n < 240 && same < 3; n++) { await new Promise(requestAnimationFrame); const now = document.getElementsByTagName('*').length + ' ' + document.body.scrollHeight; same = now === last ? same + 1 : 0; last = now; } return true; })()`;
/** The first line of an element's words, as drawn: its box, and the type it is set in. */
const LIB = `
  const q = (s) => document.querySelector(s);
  const px = (v) => parseFloat(v) || 0;
  const words = (e) => {
    if (!e) return null;
    const s = getComputedStyle(e);
    const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
    for (let t; (t = w.nextNode()); ) {
      if (!t.data.trim() || t.parentElement.closest('.dlv-marker,button.dla-cell-note')) continue;
      const r = document.createRange(); r.selectNodeContents(t);
      const b = r.getClientRects()[0]; if (!b) continue;
      const c = getComputedStyle(t.parentElement);
      return { left: b.left, right: b.right, mid: (b.top + b.bottom) / 2, size: c.fontSize, weight: c.fontWeight, align: s.textAlign };
    }
    return { size: s.fontSize, weight: s.fontWeight, align: s.textAlign };
  };
  /** An open field's own words: where its text's edges are (its box less its padding), its first line's middle. */
  const field = (e) => {
    if (!e) return null;
    const s = getComputedStyle(e), r = e.getBoundingClientRect();
    const lh = s.lineHeight === 'normal' ? px(s.fontSize) * 1.2 : px(s.lineHeight);
    const z = r.width / (e.offsetWidth || r.width);
    const top = r.top + (px(s.borderTopWidth) + px(s.paddingTop)) * z;
    return { left: r.left + (px(s.borderLeftWidth) + px(s.paddingLeft)) * z, right: r.right - (px(s.borderRightWidth) + px(s.paddingRight)) * z, mid: e.tagName === 'TEXTAREA' ? top + (lh * z) / 2 : (r.top + r.bottom) / 2, size: s.fontSize, weight: s.fontWeight, align: s.textAlign, dir: s.direction, w: r.width, h: r.height, focus: document.activeElement === e };
  };
  const sizes = (list) => [...list].map((e) => { const r = e.getBoundingClientRect(); return [r.width, r.height]; });
`;
const inPage = (body) => `(() => { ${LIB} ${body} })()`;

async function openPage(browser, demo, view, scheme) {
  const ctx = await browser.newContext({ viewport: { width: view.width, height: view.height }, deviceScaleFactor: view.dsf, hasTouch: view.coarse, isMobile: view.coarse, ...(view.ua ? { userAgent: view.ua } : {}), colorScheme: scheme });
  await ctx.addInitScript(`globalThis.__PILL_TEST__ = true`);
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e?.message ?? e).slice(0, 300)));
  const run = (expr) => page.evaluate(expr);
  const until = async (expr, ms = 30_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await page.evaluate(expr).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expr.replace(LIB, "").slice(0, 240)}`);
      await sleep(80);
    }
  };
  const still = async () => {
    await run(STILL);
    await sleep(120);
  };
  const at = (sel) => run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + Math.min(r.height / 2, 60)]; })()`);
  /** Opens the inline editor `field` on `sel` as a person does: a double press, else F2 on what one press picked. */
  const open = async (sel, field) => {
    const xy = await at(sel);
    if (!xy) throw new Error(`nothing at ${sel}`);
    // A narrow cell's middle is under the picked cell's fill handle for a finger: picked by one press, opened by F2.
    const narrow = view.coarse && (await run(`document.querySelector(${J(sel)}).getBoundingClientRect().width < 48`));
    if (!narrow) await page.mouse.dblclick(...xy);
    if (!narrow && await until(`!!document.querySelector(${J(field)})`, 2_500).catch(() => false)) return;
    // Where it is now: the bar a first save brings up under the grid may have moved it from under the double press.
    await page.mouse.click(...(await at(sel)));
    await page.keyboard.press("F2");
    await until(`!!document.querySelector(${J(field)})`, 5_000);
  };
  const go = async (screen, project = demo.project) => {
    await page.goto(`http://127.0.0.1:${demo.port}/?mode=${scheme === "light" ? "paper" : "ink"}`);
    await until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 60_000);
    await run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
    await still();
  };
  const file = (key) => go({ kind: "deliverable", id: demo.ids[key] });
  /** `file`, on a copy nothing has typed into yet. */
  const own = (key) => go({ kind: "deliverable", id: demo.fresh(key) });
  /** The pause after the last key has passed, and what was typed is saved: leaving the page would ask nothing. */
  const saved = async () => {
    await until(`(() => { const e = new Event('beforeunload', { cancelable: true }); dispatchEvent(e); return !e.defaultPrevented; })()`, 45_000);
    await still();
  };
  /** Reads a grid's columns and rows every frame until `most()`, which says the most any was off what it is now, and where. */
  const watch = async (sel) => {
    await run(
      inPage(`const g = () => q(${J(sel)});
        const read = () => ({ cols: sizes(g().querySelectorAll('thead th')).map((s) => s[0]), rows: sizes(g().querySelectorAll('tbody tr')).map((s) => s[1]) });
        const base = read(), w = (globalThis.__watch = { most: 0, where: '', frames: 0, on: true });
        const step = () => { if (!w.on) return; w.frames++; if (g()) { const now = read(); for (const k of ['cols', 'rows']) base[k].forEach((v, n) => { const d = Math.abs(v - (now[k][n] ?? 0)); if (d > w.most) Object.assign(w, { most: d, where: k + '[' + n + '] ' + v + ' → ' + now[k][n] + ' in frame ' + w.frames }); }); } requestAnimationFrame(step); };
        requestAnimationFrame(step); return true;`),
    );
    return { most: () => run(`(() => { const w = globalThis.__watch; w.on = false; return { most: Math.round(w.most * 100) / 100, where: w.where, frames: w.frames }; })()`) };
  };
  /**
   * The words an element draws, read off its picture (the caret hidden): how far their ink stands from each of its edges,
   * in CSS pixels. Read from `start` to `end` px across (a pill's round ends left out) on the middle half of its height;
   * its ground is its colour at `ground` px across, on its middle line.
   */
  const ink = async (sel, { ground, start = 0, end = 0 }) => {
    await run(`(document.querySelectorAll('input,textarea').forEach((e) => { e.style.caretColor = 'transparent'; }), true)`);
    const box = await run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; })()`);
    const png = (await page.screenshot({ clip: box })).toString("base64");
    return page.evaluate(
      async ([b64, w, ground, start, end]) => {
        const bmp = await createImageBitmap(new Blob([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], { type: "image/png" }));
        const c = new OffscreenCanvas(bmp.width, bmp.height).getContext("2d");
        c.drawImage(bmp, 0, 0);
        const { data, width, height } = c.getImageData(0, 0, bmp.width, bmp.height);
        const at = (x, y) => (y * width + x) * 4;
        const by = width / w;
        const g = at(Math.min(width - 1, Math.round(ground * by)), height >> 1);
        const out = { left: width, right: -1, top: height, bottom: -1 };
        for (let y = height >> 2; y < height - (height >> 2); y++)
          for (let x = Math.round(start * by); x < Math.min(width, Math.round((end || w) * by)); x++) {
            const i = at(x, y);
            if (Math.abs(data[i] - data[g]) + Math.abs(data[i + 1] - data[g + 1]) + Math.abs(data[i + 2] - data[g + 2]) < 90) continue;
            out.left = Math.min(out.left, x);
            out.right = Math.max(out.right, x);
            out.top = Math.min(out.top, y);
            out.bottom = Math.max(out.bottom, y);
          }
        return { left: out.left / by, right: (width - 1 - out.right) / by, top: out.top / by, bottom: (height - 1 - out.bottom) / by };
      },
      [png, box.width, ground, start, end || 0],
    );
  };
  return { ctx, page, run, until, still, at, open, go, file, own, saved, watch, ink, errors };
}

// ----------------------------------------------------------------------------------------------------------- the checks

const near = (a, b, by = 0.05) => typeof a === "number" && typeof b === "number" && Math.abs(a - b) <= by;
const r2 = (x) => Math.round(x * 100) / 100;

/** The most any column or row of two readings differs by, and where. */
function sizeDelta(a, b) {
  let most = 0;
  let where = "";
  for (const [k, i] of [["cols", 0], ["rows", 1]]) {
    if (a[k].length !== b[k].length) return { most: Infinity, where: `${k} ${a[k].length} → ${b[k].length}` };
    a[k].forEach((s, n) => {
      const d = Math.abs(s[i] - b[k][n][i]);
      if (d > most) [most, where] = [d, `${k}[${n}] ${r2(s[i])} → ${r2(b[k][n][i])}`];
    });
  }
  return { most: r2(most), where };
}

/** Whether an open field's words stand where the words at rest did: by the edge they are set against, and their line. */
function wordsFault(rest, open, by = 1) {
  const out = [];
  if (rest.size !== open.size) out.push(`type ${rest.size} → ${open.size}`);
  if (rest.weight !== open.weight) out.push(`weight ${rest.weight} → ${open.weight}`);
  if (rest.left === undefined) return out;
  const side = /right|end/.test(open.align) ? (open.align === "end" && open.dir === "rtl" ? "left" : "right") : open.align === "center" ? "center" : open.dir === "rtl" ? "right" : "left";
  const x = (w) => (side === "center" ? (w.left + w.right) / 2 : w[side]);
  if (!near(x(rest), x(open), by)) out.push(`${side} edge ${r2(x(rest))} → ${r2(x(open))}`);
  if (!near(rest.mid, open.mid, by)) out.push(`line ${r2(rest.mid)} → ${r2(open.mid)}`);
  return out;
}

const PARTS = {
  async sheet(p, t, key = "sheet", cells = CELLS) {
    await p.own(key);
    const GRID = `${MAIN} .dlv-grid`;
    await p.until(`!!document.querySelector(${J(`${GRID} td[data-cell="8:8"] .dlv-cell-v`)})?.textContent`, 45_000);
    await p.until(`(() => { const b = document.querySelector(${J(`${MAIN} .dlv-formula input.dlv-input`)}); return !!b && !b.readOnly; })()`, 45_000);
    await p.still();
    const grid = () => p.run(inPage(`const g = q(${J(GRID)}); return { cols: sizes(g.querySelectorAll('thead th')), rows: sizes(g.querySelectorAll('tbody tr')) };`));
    if (key === "noted") await p.until(`${J(cells.map(([rc]) => rc))}.every((rc) => document.querySelector(${J(GRID)} + ' td.has-note[data-cell="' + rc + '"] .dlv-marker'))`, 40_000);
    for (const [rc, what, like] of cells) {
      const td = `${GRID} td[data-cell="${rc}"]`;
      const input = `${td} input.dlv-cell-input`;
      await p.at(td);
      await p.still();
      const rest = await grid();
      if (rc === "8:8") await t.shot("sheet-I9-rest");
      const was = await p.run(inPage(`return words(q(${J(`${td} .dlv-cell-v`)}));`));
      const says = await p.run(`document.querySelector(${J(`${td} .dlv-cell-v`)}).textContent`);
      const seen = await p.watch(GRID);
      await p.open(td, input);
      await p.still();
      const now = await p.run(inPage(`const i = q(${J(input)}), c = q(${J(td)}), s = getComputedStyle(c); return { field: field(i), from: c.getBoundingClientRect().left, ink: getComputedStyle(i).color, paper: s.backgroundColor, words: words(q(${J(`${td} .dlv-cell-v`)})) };`));
      const open = sizeDelta(rest, await grid());
      if (like) {
        // An empty cell has no words at rest: its editor's stand where those of a cell aligned as it is do, in its row.
        const as = await p.run(inPage(`const c = q(${J(`${GRID} td[data-cell="${like}"]`)}), i = q(${J(input)}); return { words: words(c.querySelector('.dlv-cell-v')), from: c.getBoundingClientRect().left, blank: i.hasAttribute('data-blank'), field: field(i), at: q(${J(td)}).getBoundingClientRect().left };`));
        t.hold(as.blank && near(as.words?.mid, as.field.mid, 1) && near(as.words?.left - as.from, as.field.left - as.at, 1), `${what}: empty ${as.blank}, its line ${r2(as.field.mid)}, ${r2(as.field.left - as.at)}px in, not ${r2(as.words?.mid)}, ${r2(as.words?.left - as.from)}px in as ${like}'s`, Math.abs(as.words?.mid - as.field.mid));
      }
      if (rc === "8:8" || rc === "0:8") await t.shot(`sheet-${rc === "8:8" ? "I9" : "head"}`);
      await p.page.keyboard.press("End");
      await p.page.keyboard.type(" and much longer words than its column holds");
      await p.still();
      const typed = sizeDelta(rest, await grid());
      await p.saved();
      const paused = sizeDelta(rest, await grid());
      const side = await p.run(inPage(`return { ...field(q(${J(input)})), from: q(${J(td)}).getBoundingClientRect().left };`));
      if (rc === "8:8") await t.shot("sheet-I9-typed");
      await p.page.keyboard.press("Escape");
      await p.until(`!document.querySelector(${J(`${GRID} input.dlv-cell-input`)})`, 8_000);
      await p.still();
      const after = sizeDelta(rest, await grid());
      await p.saved();
      const back = sizeDelta(rest, await grid());
      const every = await seen.most();
      for (const [when, d] of [["open", open], ["typed into", typed], ["saved as it is typed in", paused], ["put away", after], ["put back", back], [`in ${every.frames} frames`, every]]) t.hold(d.most <= 0.05, `${what}: ${when}, ${d.where} (${d.most}px)`, d.most);
      t.hold(side.focus && side.align === now.field.align && side.dir === now.field.dir && near(side.left - side.from, now.field.left - now.from), `${what}: saved as it is typed in, its words stand ${side.align} ${side.dir}, not ${now.field.align} ${now.field.dir}`);
      const said = await p.run(`document.querySelector(${J(`${td} .dlv-cell-v`)}).textContent`);
      t.hold(said === says, `${what}: Escape puts back ${J(says)}, not ${J(said)}`);
      // The words at rest, scrolled as they are now: they stay in the cell, under the editor (a build before this: none).
      const rest2 = now.words?.left === undefined ? was : now.words;
      const f = wordsFault({ ...rest2, size: was.size, weight: was.weight }, now.field);
      t.hold(f.length === 0, `${what}: its words ${f.join(", ")}`);
      t.hold(now.field.focus, `${what}: the editor has the keys`);
      t.hold(now.paper === "rgb(255, 255, 255)" && now.ink === "rgb(18, 19, 17)", `${what}: dark ink on white, ${now.ink} on ${now.paper}`);
    }
  },
  noted: (p, t) => PARTS.sheet(p, t, "noted", NOTED),
  async tab(p, t) {
    await p.file("sheet");
    const TAB = `${MAIN} .dlv-sheet-foot .dlv-tab[aria-selected=true]`;
    const INPUT = `${MAIN} .dlv-sheet-foot .dlv-tab-input`;
    await p.until(`!!document.querySelector(${J(TAB)}) && (() => { const b = document.querySelector(${J(`${MAIN} .dlv-formula input.dlv-input`)}); return !!b && !b.readOnly; })()`, 45_000);
    await p.still();
    const read = (sel) => p.run(inPage(`const e = q(${J(sel)}), b = (e.closest('.dlv-tab') ?? e).getBoundingClientRect(); return { foot: q(${J(`${MAIN} .dlv-sheet-foot`)}).getBoundingClientRect().height, w: b.width, h: b.height, size: getComputedStyle(e).fontSize, weight: getComputedStyle(e).fontWeight };`));
    const rest = await read(TAB);
    const xy = await p.at(TAB);
    await p.page.mouse.dblclick(...xy);
    await p.until(`!!document.querySelector(${J(INPUT)})`, 5_000);
    await p.still();
    const open = await read(INPUT);
    await t.shot("sheet-tab");
    t.hold(near(rest.foot, open.foot), `the foot ${rest.foot} → ${open.foot}`, Math.abs(rest.foot - open.foot));
    t.hold(near(rest.w, open.w, 0.5) && near(rest.h, open.h, 0.5), `the tab ${r2(rest.w)}×${r2(rest.h)} → ${r2(open.w)}×${r2(open.h)}`, Math.abs(rest.w - open.w));
    t.hold(rest.size === open.size && rest.weight === open.weight, `its type ${rest.size} ${rest.weight} → ${open.size} ${open.weight}`);
    await p.page.keyboard.press("Escape");
  },
  async docpara(p, t) {
    const { B, PAPER, pageDrawn, drawnLook, blockHeight, boxLook, pressAt } = await import("../docs-edit-box-font-probe.mjs");
    await p.file("docpara");
    await p.until(pageDrawn, 60_000);
    await p.until(`document.querySelector(${J(PAPER)})?.dataset.editable === "true"`, 45_000);
    await p.still();
    for (const [n, what] of [[B.body, "an 11pt paragraph"], [B.head, "a 20pt line"]]) {
      const drawn = await p.run(drawnLook(n));
      const was = await p.run(blockHeight(n));
      const xy = await p.run(pressAt(n));
      await p.page.mouse.click(xy.x, xy.y);
      await p.until(boxLook(n), 10_000);
      await p.still();
      const box = await p.run(boxLook(n));
      const now = await p.run(blockHeight(n));
      if (n === B.body) await t.shot("doc-paragraph");
      t.hold(box.size === drawn.size, `${what}: type ${drawn.size} → ${box.size}`);
      t.hold(near(was.h, now.h, 2), `${what}: height ${r2(was.h)} → ${r2(now.h)}`, Math.abs(was.h - now.h));
      await p.page.keyboard.press("Escape");
      await p.until(`!document.querySelector(${J(`${PAPER} textarea.dlv-office-edit`)})`, 10_000);
      await p.until(pageDrawn, 20_000);
      await p.still();
    }
  },
  async doctable(p, t, key = "doctable", cells = [["1:0", "a word"], ["2:1", "a number"]]) {
    await (key === "doctable" ? p.file(key) : p.own(key));
    const TABLE = `${MAIN} .dlv-office-doc .dlv-doc-table`;
    // Drawn by its engine, and so in its own face: before that its columns stand in the app's.
    await p.until(`!!document.querySelector(${J(`${TABLE} td.is-editable`)}) && !!document.querySelector(${J(`${MAIN} .dlv-office-doc [data-text] span`)})`, 60_000);
    await p.still();
    const table = () => p.run(inPage(`const g = q(${J(TABLE)}); return { cols: sizes(g.querySelectorAll('tr:first-child td')), rows: sizes(g.querySelectorAll('tr')) };`));
    for (const [rc, what, typed] of cells) {
      const td = `${TABLE} td[data-cell="${rc}"]`;
      const input = `${td} input.dlv-office-cell-edit`;
      await p.at(td);
      await p.still();
      const rest = await table();
      const was = await p.run(inPage(`return words(q(${J(td)}));`));
      // Where it is now: the page above it may have settled since it was brought into view.
      await p.page.mouse.click(...(await p.at(td)));
      await p.until(`!!document.querySelector(${J(input)})`, 8_000);
      await p.still();
      const open = sizeDelta(rest, await table());
      const now = await p.run(inPage(`return { field: field(q(${J(input)})), words: words(q(${J(`${td} .dlv-office-cell-hold`)})) };`));
      if (rc === "1:0" && !typed) await t.shot(key === "doctable" ? "doc-table-cell" : "doc-rtl-cell");
      t.hold(open.most <= 0.05, `${what}: open, ${open.where} (${open.most}px)`, open.most);
      const f = wordsFault({ ...(now.words ?? was), size: was.size, weight: was.weight }, now.field);
      t.hold(f.length === 0, `${what}: its words ${f.join(", ")}`);
      if (key === "docrtl") {
        const side = rc === "1:2" ? "ltr" : "rtl";
        t.hold(now.field.dir === side && /right|start/.test(now.field.align), `${what}: typed in ${now.field.dir}, at its ${now.field.align}, not ${side} at the right`);
      }
      if (typed) {
        await p.page.keyboard.press("End");
        await p.page.keyboard.type(typed);
        await p.still();
        const long = sizeDelta(rest, await table());
        t.hold(long.most <= 0.05, `${what}: typed into, ${long.where} (${long.most}px)`, long.most);
        await p.saved();
        const paused = sizeDelta(rest, await table());
        t.hold(paused.most <= 0.05, `${what}: saved as it is typed in, ${paused.where} (${paused.most}px)`, paused.most);
        t.hold(await p.run(`document.activeElement === document.querySelector(${J(input)})`), `${what}: saved, its box still has the keys`);
      }
      await p.page.keyboard.press("Escape");
      await p.until(`!document.querySelector(${J(`${TABLE} input.dlv-office-cell-edit`)})`, 8_000);
      // What was typed is kept: the table is as wide as it needs.
      if (typed) continue;
      await p.still();
      const after = sizeDelta(rest, await table());
      t.hold(after.most <= 0.05, `${what}: put away, ${after.where} (${after.most}px)`, after.most);
    }
  },
  docrtl: (p, t) => PARTS.doctable(p, t, "docrtl", [["1:0", "an Arabic word"], ["1:2", "a figure alone"], ["2:2", "an empty cell"], ["1:0", "an Arabic word typed into", " ونفقات الإقامة والتنقل الداخلي للفريق"]]),
  async scroll(p, t) {
    await p.own("tall");
    const WRAP = `${MAIN} .dlv-grid-wrap`;
    const td = `${WRAP} td[data-cell="39:20"]`;
    const input = `${td} input.dlv-cell-input`;
    await p.until(`!!document.querySelector(${J(`${td} .dlv-cell-v`)})?.textContent`, 45_000);
    await p.until(`(() => { const b = document.querySelector(${J(`${MAIN} .dlv-formula input.dlv-input`)}); return !!b && !b.readOnly; })()`, 45_000);
    await p.still();
    const cdp = p.ctx.browser().browserType().name() === "chromium" ? await p.ctx.newCDPSession(p.page) : null;
    const stands = `(() => { const w = document.querySelector(${J(WRAP)}); return [w.scrollLeft, w.scrollTop]; })()`;
    for (const rate of cdp ? [1, 6] : [1]) {
      const back = [];
      const waits = [0, 4, 8, 16, 24, 40, 0, 8, 16, 32, 4, 24];
      for (const [n, ms] of waits.entries()) {
        await p.open(td, input);
        const from = await p.run(stands);
        // Every third is typed into and saved first: Escape writes back what it held, and the cell is kept until it is drawn.
        const typed = n % 3 === 2;
        if (typed) {
          await p.page.keyboard.type(" more");
          await p.saved();
        }
        await cdp?.send("Emulation.setCPUThrottlingRate", { rate });
        await p.run(`(globalThis.__esc = new Promise((done) => addEventListener('keydown', () => setTimeout(() => { document.querySelector(${J(WRAP)}).scrollTo(0, 0); setTimeout(done, 400); }, ${ms}), { capture: true, once: true })), true)`);
        await p.page.keyboard.press("Escape");
        await p.run(`globalThis.__esc`);
        await cdp?.send("Emulation.setCPUThrottlingRate", { rate: 1 });
        if (typed) await p.saved();
        await p.still();
        const at = await p.run(stands);
        if (at[0] || at[1] || !(from[0] || from[1])) back.push(`${ms}ms${typed ? ", typed into" : ""}: ${from.map(r2)} → ${at.map(r2)}`);
      }
      t.hold(back.length === 0, `${rate}x slower: ${back.length} of ${waits.length} scrolls after Escape undone (${back.join("; ")})`);
    }
  },
  async grid(p, t) {
    await p.file("grid");
    const CELL = (c) => `${MAIN} .dla-grid-row:nth-child(3) .dla-grid-c[aria-colindex="${c}"]`;
    const HEAD = `${MAIN} .dla-grid-head [aria-colindex="3"]`;
    await p.until(`!!document.querySelector(${J(CELL(2))})?.textContent.trim()`, 45_000);
    await p.until(`!!document.querySelector(${J(`${MAIN} .dla-cellbar-in, ${MAIN} .dla-tools-end`)})`, 20_000);
    await p.still();
    for (const [sel, what, name] of [[CELL(2), "words", "grid-cell"], [CELL(6), "a number", ""], [HEAD, "a column's name", "grid-head"]]) {
      const xy = await p.at(sel);
      await p.still();
      const read = () => p.run(inPage(`const e = q(${J(sel)}), h = q(${J(`${MAIN} .dla-grid-head`)}); return { cols: sizes([e]), rows: sizes([e.closest('.dla-grid-row,.dla-grid-head'), h]) };`));
      const rest = await read();
      const was = await p.run(inPage(`return words(q(${J(sel)}));`));
      const input = `${sel} textarea.dla-grid-in`;
      if (sel === HEAD) {
        await p.page.mouse.dblclick(...xy);
        await p.until(`!!document.querySelector(${J(input)})`, 8_000);
      } else await p.open(sel, input);
      await p.still();
      const open = sizeDelta(rest, await read());
      const now = await p.run(inPage(`return field(q(${J(input)}));`));
      if (name) await t.shot(name);
      t.hold(open.most <= 0.05, `${what}: open, ${open.where} (${open.most}px)`, open.most);
      const f = wordsFault(was, now, 1.5);
      t.hold(f.length === 0, `${what}: its words ${f.join(", ")}`);
      await p.page.keyboard.press("Escape");
      await p.until(`!document.querySelector(${J(`${MAIN} textarea.dla-grid-in`)})`, 8_000);
      await p.still();
    }
  },
  async slide(p, t) {
    await p.own("slide");
    const HIT = `${MAIN} .dlv-od-hit.is-text.is-movable`;
    const EDIT = `${MAIN} .dlv-od-edit`;
    const slide = `${MAIN} .dlv-od-slide`;
    await p.until(`!!document.querySelector(${J(HIT)}) && !!document.querySelector(${J(`${slide} img`)})`, 60_000);
    await p.still();
    const sel = await p.run(`(() => { const all = [...document.querySelectorAll(${J(HIT)})]; const e = all.at(-1); return e ? ${J(`${MAIN} .dlv-od-hit[data-shape="`)} + e.dataset.shape + '"]' : null; })()`);
    // Read off its selection frame: the shape's own box, where what is pressed is a finger's 44px at least.
    // Picked first: the format panel opens beside the slide as a shape is picked, whatever is done next.
    await p.page.mouse.click(...(await p.at(sel)));
    await p.still();
    await sleep(600);
    const was = await p.run(inPage(`const h = q(${J(`${MAIN} .dlv-od-sel`)}).getBoundingClientRect(), s = q(${J(slide)}).getBoundingClientRect(); const c = getComputedStyle(q(${J(`${MAIN} .dlv-od-sel`)})); return { hit: [h.left - s.left, h.top - s.top, h.width, h.height], w: s.width, h: s.height, frame: [c.outlineStyle, c.outlineWidth, c.outlineColor, c.outlineOffset, c.borderTopLeftRadius].join(" ") };`));
    const xy = await p.at(sel);
    await p.page.mouse.dblclick(...xy);
    await p.until(`!!document.querySelector(${J(EDIT)})`, 8_000);
    await p.still();
    const now = await p.run(inPage(`const e = q(${J(EDIT)}), b = e.getBoundingClientRect(), s = q(${J(slide)}).getBoundingClientRect(), c = getComputedStyle(e); return { value: e.value, box: [b.left - s.left, b.top - s.top, b.width, b.height], w: s.width, h: s.height, size: parseFloat(c.fontSize), weight: c.fontWeight, align: c.textAlign };`));
    await t.shot("slide-text");
    t.hold(near(was.w, now.w, 0.5) && near(was.h, now.h, 0.5), `the slide ${r2(was.w)}×${r2(was.h)} → ${r2(now.w)}×${r2(now.h)}`, Math.abs(was.w - now.w));
    t.hold(now.value === SLIDE_WORDS, `the text box is the one opened (${now.value})`);
    const want = Math.max(9, (24 * now.w) / 960);
    t.hold(near(now.size, want, 0.5), `24pt on a slide ${r2(now.w)}px wide is ${r2(want)}px, typed at ${now.size}px`);
    t.hold(now.weight === "700" && now.align === "center", `bold and centred as drawn (${now.weight}, ${now.align})`);
    t.hold([0, 1, 2, 3].every((i) => near(now.box[i], was.hit[i], 1)), `over its shape: ${was.hit.map(r2)} → ${now.box.map(r2)}`);
    // Lines more than the shape holds: the box grows down with them, its frame round it, and none is out of sight.
    await p.page.keyboard.press("End");
    for (const line of ["Revenue by region", "Costs and headcount", "Plan for the next quarter"]) {
      await p.page.keyboard.press("Enter");
      await p.page.keyboard.type(line);
    }
    await p.saved();
    const more = await p.run(inPage(`const e = q(${J(EDIT)}), c = getComputedStyle(e); return { over: e.scrollHeight - e.clientHeight, h: e.getBoundingClientRect().height, frame: [c.outlineStyle, c.outlineWidth, c.outlineColor, c.outlineOffset, c.borderTopLeftRadius].join(' '), shadow: c.boxShadow };`));
    await t.shot("slide-text-typed");
    t.hold(more.over <= 1 && more.h > now.box[3], `four lines in sight: ${r2(now.box[3])} → ${r2(more.h)}px tall, ${r2(more.over)}px hidden`);
    t.hold(more.frame === was.frame && more.frame.startsWith("solid 2px rgb(58, 109, 184)") && / 0px 0px 0px 1px$/.test(more.shadow), `its frame while it is typed in is the picked shape's: ${was.frame} → ${more.frame}, ${more.shadow}`);
    await p.page.keyboard.press("Escape");
  },
  async pdf(p, t) {
    await p.file("pdf");
    const press = async (label) => {
      await p.until(`(() => { const b = [...document.querySelectorAll(${J(`${MAIN} button`)})].find((x) => x.offsetParent !== null && (x.getAttribute('aria-label') === ${J(label)} || x.textContent.trim() === ${J(label)})); if (!b) return false; b.click(); return true; })()`, 15_000);
      await p.still();
    };
    await p.until(`!!document.querySelector(${J(`${MAIN} .pdfe-toggle`)})`, 60_000);
    await p.run(`(document.querySelector(${J(`${MAIN} .pdfe-toggle`)}).click(), true)`);
    await p.until(`!!document.querySelector(".pdfe-bar") && !!document.querySelector(".pdfe-overlay") && !document.querySelector(".pdfe-opening")`, 60_000);
    await press("Fill form");
    const FIELD = `.pdfe-overlay [data-field="company"]`;
    await p.until(`!!document.querySelector(${J(FIELD)})`, 20_000);
    await p.still();
    const read = () => p.run(inPage(`const e = q(${J(FIELD)}), r = e.getBoundingClientRect(), o = q('.pdfe-overlay').getBoundingClientRect(); return { tag: e.tagName, w: r.width, h: r.height, k: o.width / 612, size: parseFloat(getComputedStyle(e).fontSize) };`));
    const rest = await read();
    if (rest.tag === "INPUT") {
      await p.page.mouse.click(...(await p.at(FIELD)));
      await p.until(`document.activeElement?.dataset.field === "company"`, 8_000);
      await p.page.keyboard.press("ControlOrMeta+a");
      await p.page.keyboard.type("Northwind Trading");
      await p.still();
      const now = await read();
      await t.shot("pdf-field");
      t.hold(near(rest.w, now.w) && near(rest.h, now.h), `the field ${r2(rest.w)}×${r2(rest.h)} → ${r2(now.w)}×${r2(now.h)}`, Math.abs(rest.w - now.w));
      t.hold(near(now.size, 16 * now.k, 0.1), `its words at the page's scale: 16pt at ${r2(now.k)} is ${r2(16 * now.k)}px, set at ${now.size}px`);
      await p.page.keyboard.press("Enter");
    } else t.hold(rest.h < 24, `a field ${r2(rest.h)}px tall opens the foot's sheet`);
    await press("Text box");
    await p.page.mouse.click(...(await p.run(`(() => { const r = document.querySelector('.pdfe-overlay').getBoundingClientRect(); return [r.left + r.width * 0.2, r.top + r.height * 0.24 ]; })()`)));
    await p.until(`document.activeElement?.classList.contains("pdfe-typing")`, 10_000);
    await p.page.keyboard.type("Approved");
    await p.still();
    const box = await p.run(inPage(`const e = document.activeElement; return { size: parseFloat(getComputedStyle(e).fontSize), said: parseFloat(e.style.fontSize) };`));
    await t.shot("pdf-text-box");
    t.hold(near(box.size, box.said, 0.1), `the text box's words at the page's scale: ${box.said}px, set at ${box.size}px`);
  },
  async rename(p, t) {
    await p.go({ kind: "thread", id: t.demo.thread });
    const BTN = "#th-title>.th-title-btn";
    const IN = "#th-title>.th-title-in";
    await p.until(`!!document.querySelector(${J(BTN)})`, 30_000);
    await p.still();
    const head = () => p.run(inPage(`return q('.thh').getBoundingClientRect().height;`));
    const rest = { h: await head(), w: await p.run(inPage(`return words(q(${J(`${BTN}>.th-title-tx`)}));`)) };
    const row = await p.run(inPage(`const e = q(${J(`${BTN}>.th-title-tx`)}), r = document.createRange(); r.selectNodeContents(e); return { lines: new Set([...r.getClientRects()].map((b) => Math.round(b.top))).size, room: q('#th-title').getBoundingClientRect().width, name: e.textContent };`));
    await p.page.mouse.click(...(await p.at(BTN)));
    await p.until(`!!document.querySelector(${J(IN)})`, 8_000);
    await p.still();
    const now = { h: await head(), w: await p.run(inPage(`return field(q(${J(IN)}));`)) };
    await t.shot("rename-title");
    t.hold(near(rest.h, now.h), `the header ${r2(rest.h)} → ${r2(now.h)}`, Math.abs(rest.h - now.h));
    const f = wordsFault(rest.w, now.w, 1.5);
    t.hold(f.length === 0, `the title's words ${f.join(", ")}`);
    // A name that fits its row (a phone's, filled by it) is whole in its field too; one that wrapped is one line longer
    // than a field can be, and starts at its first letter.
    const cut = await p.run(inPage(`const i = q(${J(IN)}); return { over: i.scrollWidth - i.clientWidth, at: i.scrollLeft, w: i.getBoundingClientRect().width };`));
    t.hold((row.lines > 1 || cut.over <= 1) && cut.at === 0, `the title's field holds its name whole (${J(row)}: a field ${r2(cut.w)}px wide, ${r2(cut.over)}px over, scrolled ${r2(cut.at)}px)`);
    await p.page.keyboard.press("Escape");
    if (t.view.id === "phone") return;
    const LI = `.col li.trw[data-thread-id="${t.demo.thread}"]`;
    if (!(await p.run(`(() => { const e = document.querySelector(${J(`${LI}>.row`)}); return !!e && e.getBoundingClientRect().width > 0; })()`))) return;
    await p.at(`${LI}>.row`);
    await p.still();
    const li = { box: await p.run(inPage(`return sizes([q(${J(LI)})])[0];`)), w: await p.run(inPage(`return words(q(${J(`${LI}>.row .one`)}));`)) };
    await p.run(`(document.querySelector(${J(`${LI}>.row`)}).focus(), true)`);
    await p.page.keyboard.press("F2");
    await p.until(`!!document.querySelector(${J(`${LI}>.row-rn`)})`, 8_000);
    await p.still();
    const on = { box: await p.run(inPage(`return sizes([q(${J(LI)})])[0];`)), w: await p.run(inPage(`return field(q(${J(`${LI}>.row-rn`)}));`)) };
    await t.shot("rename-row");
    t.hold(near(li.box[1], on.box[1]), `the row ${r2(li.box[1])} → ${r2(on.box[1])}`, Math.abs(li.box[1] - on.box[1]));
    const g = wordsFault(li.w, on.w, 1.5);
    t.hold(g.length === 0, `the row's words ${g.join(", ")}`);
    await p.page.keyboard.press("Escape");
  },
  async fresh(p, t) {
    if (!t.demo.channel) throw new Error("the demo has no channel");
    await p.go({ kind: "assistant", tab: "lines", sel: `line:${t.demo.channel}` }, null);
    const PILL = ".asx .lnnum";
    const IN = `${PILL} .u-input`;
    await p.until(`!!document.querySelector(${J(IN)})`, 30_000);
    await p.at(PILL);
    await p.still();
    const read = () => p.run(inPage(`const e = q(${J(PILL)}), i = q(${J(IN)}), b = e.getBoundingClientRect(), r = i.getBoundingClientRect(); return { w: b.width, h: b.height, row: e.parentElement.getBoundingClientRect().height, size: getComputedStyle(i).fontSize, press: Math.min(b.right, r.right) - Math.max(b.left, r.left), sizes: CSS.supports('field-sizing', 'content') };`));
    const rest = await read();
    await p.page.mouse.click(...(await p.at(PILL)));
    await p.until(`document.activeElement === document.querySelector(${J(IN)})`, 5_000);
    await p.page.keyboard.press("ControlOrMeta+a");
    const said = [];
    for (const digit of ["4", "5"]) {
      await p.page.keyboard.type(digit);
      await p.still();
      said.push(await read());
    }
    const [one, two] = said;
    await t.shot("fresh-after");
    t.hold([rest, one, two].every((x) => x.size === "13px"), `its type ${rest.size} → ${one.size} → ${two.size}`);
    t.hold(near(rest.h, two.h) && near(rest.row, two.row), `the pill's height ${r2(rest.h)} → ${r2(two.h)}, its row's ${r2(rest.row)} → ${r2(two.row)}`, Math.abs(rest.h - two.h));
    if (t.view.coarse) t.hold(two.press >= 44, `${r2(two.press)}px across to press`);
    if (!two.sizes) return;
    const words = await p.ink(PILL, { ground: 7, start: 7, end: two.w - 7 });
    t.hold(words.left >= 11 && words.right >= 11 && near(words.left, words.right, 4), `"45 min" in its middle: ${r2(words.left)}px before, ${r2(words.right)}px after`);
    t.hold(near(one.w, two.w) && Math.abs(one.w - rest.w) <= 12, `as wide as what it says: ${r2(rest.w)} → ${r2(one.w)} → ${r2(two.w)}px`);
  },
  async form(p, t) {
    const { ROUTES } = await import("../input-counter-sizing.mjs");
    const sheet = ROUTES({}).find((r) => r.name === "new-project");
    await p.go({ kind: "assistant", tab: "requests" }, null);
    await p.until(`!!document.querySelector('.asx .apreb')`, 30_000);
    await p.run(`(document.querySelector('.asx .apreb').click(), true)`);
    const HANDLE = ".apd input[name=handle]";
    await p.until(`!!document.querySelector(${J(HANDLE)})`, 15_000);
    await p.still();
    await sleep(500);
    const read = (sel) => p.run(inPage(`return { ...field(q(${J(sel)})), all: [...q(${J(sel)}).closest('.u-sheet,.apd').querySelectorAll('input:not([type=checkbox],[type=radio],[type=hidden]),textarea')].filter((e) => e.getClientRects().length && !e.matches('.np-name')).map((e) => getComputedStyle(e).fontSize), scale: window.visualViewport.scale };`));
    const fill = async (sel, words, name, what) => {
      const was = await read(sel);
      await p.page.mouse.click(...(await p.at(sel)));
      await p.page.keyboard.type(words);
      await p.still();
      const now = await read(sel);
      await t.shot(name);
      t.hold(was.size === now.size && near(was.w, now.w) && near(was.h, now.h), `${what}: ${was.size}, ${r2(was.w)}×${r2(was.h)} → ${now.size}, ${r2(now.w)}×${r2(now.h)}`, Math.abs(was.h - now.h));
      t.hold(now.all.every((x) => parseFloat(x) < 16) && now.scale === 1, `${what}: its form's fields in their own type (${now.all.join(", ")}), the page at ${now.scale}`);
    };
    await fill(HANDLE, "+1 202 555 0100", "form-pre-approve", "Pre-approve's handle");
    await p.go({ kind: "needs" }, null);
    await p.run(sheet.open);
    await p.until(sheet.opened, 15_000);
    await p.still();
    await sleep(500);
    await fill(".u-sheet.np-sh .u-input.np-name", "Supplier onboarding", "form-new-project", "New project's name");
  },
  async find(p, t) {
    if (t.view.id !== "phone") return;
    await p.page.setViewportSize({ width: 844, height: 390 });
    const FIELD = ".dlv-docfind-input, .dlv-ss-find-q, .dlv-find-input";
    const ITEM = `[...document.querySelectorAll('[role=menu] [role^=menuitem]')].find((x) => x.getClientRects().length > 0 && x.textContent.trim() === 'Find in file')`;
    for (const [key, ready, words] of [["sheet", ".dlv-grid td .dlv-cell-v", "revenue"], ["notes", ".dla-md-body", "launch"]]) {
      await p.file(key);
      await p.until(`!!document.querySelector(${J(`${MAIN} ${ready}`)})?.textContent.trim()`, 45_000);
      await p.until(`document.querySelector(${J(MAIN)}).dataset.shortWide === 'true'`, 10_000);
      await p.still();
      await sleep(600);
      await p.page.mouse.click(...(await p.at(`${MAIN} [aria-label="More"]`)));
      await p.until(`!!${ITEM}`, 8_000);
      await p.run(`(${ITEM}.click(), true)`);
      await p.until(`!!document.activeElement?.matches(${J(FIELD)})`, 10_000);
      await p.still();
      await sleep(400);
      const read = () => p.run(inPage(`const i = document.activeElement, s = getComputedStyle(i), h = getComputedStyle(i, '::placeholder'); return { size: s.fontSize, hint: [h.fontSize, h.transform], empty: i.placeholder, bar: q(${J(`${MAIN} > .dlv-bar`)}).getBoundingClientRect().height, h: i.getBoundingClientRect().height };`));
      const rest = await read();
      await t.shot(`find-side-${key}-empty`);
      // The empty field's word, then that same word typed: drawn on one line.
      await p.run(`(document.activeElement.setAttribute('data-find-here', ''), true)`);
      const hint = await p.ink("[data-find-here]", { ground: 60, end: 50 });
      await p.page.keyboard.type(rest.empty);
      await p.still();
      const same = await p.ink("[data-find-here]", { ground: 60, end: 50 });
      await p.page.keyboard.press("ControlOrMeta+a");
      await p.page.keyboard.type(words);
      await p.still();
      await sleep(400);
      const now = await read();
      await t.shot(`find-side-${key}`);
      t.hold(now.size === "13px", `${key}: the words typed at ${now.size}`);
t.hold(rest.hint[0] === rest.size && ["none", ""].includes(rest.hint[1]) && near(hint.top, same.top, 0.5) && near(hint.left, same.left, 0.75), `${key}: "${rest.empty}" empty at ${rest.hint.join(" ")}, ${r2(hint.left)},${r2(hint.top)}px in; typed at ${rest.size}, ${r2(same.left)},${r2(same.top)}px in`);
      t.hold(near(rest.bar, now.bar) && near(rest.h, now.h), `${key}: the bar ${r2(rest.bar)} → ${r2(now.bar)}, its field ${r2(rest.h)} → ${r2(now.h)}`, Math.abs(rest.bar - now.bar));
    }
  },
};

async function main() {
  const req = createRequire(join(resolve(process.env.PLAYWRIGHT_DIR || "/tmp/pw-webkit"), "package.json"));
  const pw = req("playwright");
  const demo = await startDemo();
  const report = { label: LABEL, started: new Date().toISOString(), browsers: {}, checks: 0, faults: [], most: {} };
  const parts = Object.entries(PARTS).filter(([id]) => !ONLY.length || ONLY.includes(id));
  for (const engine of ENGINES) {
    const browser = await pw[engine].launch();
    report.browsers[engine] = browser.version();
    for (const view of VIEWS) {
      for (const scheme of SHOTS ? ["light", "dark"] : ["light"]) {
        for (const [id, part] of parts) {
          const p = await openPage(browser, demo, view, scheme);
          const where = `${engine} ${view.id} ${scheme} ${id}`;
          let n = 0;
          const bad = [];
          const t = {
            demo,
            view,
            hold(ok, said, px) {
              n++;
              report.checks++;
              if (typeof px === "number") report.most[id] = Math.max(report.most[id] ?? 0, px);
              if (!ok) bad.push(said);
            },
            shot: async (name) => SHOTS && p.page.screenshot({ path: join(resolve(SHOTS), `${name}-${view.id}-${scheme}-${engine}.png`) }),
          };
          try {
            const coarse = await p.run(`matchMedia('(pointer: coarse)').matches`);
            t.hold(coarse === view.coarse, `the pointer is ${coarse ? "coarse" : "fine"}`);
            await part(p, t);
            t.hold(p.errors.length === 0, `the page said ${J(p.errors)}`);
          } catch (e) {
            bad.push(`stopped: ${String(e?.message ?? e).slice(0, 400)}`);
            if (SHOTS) await t.shot(`STOPPED-${id}`).catch(() => {});
          } finally {
            await p.ctx.close();
          }
          console.log(`${bad.length ? "FAULT" : "ok"} ${LABEL} ${where} (${n} checks)`);
          for (const b of bad) {
            console.log(`   - ${b}`);
            report.faults.push(`${where}: ${b}`);
          }
          writeFileSync(OUT, J(report, null, 1));
        }
      }
    }
    await browser.close();
  }
  console.log(`${LABEL}: ${report.checks} checks, ${report.faults.length} faults; the most anything moved, px: ${J(report.most)}; ${J(report.browsers)}`);
  writeFileSync(OUT, J(report, null, 1));
  return report.faults.length && !REPORT_ONLY ? 1 : 0;
}

main().then(
  (code) => process.exit(code),
  (e) => {
    console.error(e);
    process.exit(2);
  },
);
