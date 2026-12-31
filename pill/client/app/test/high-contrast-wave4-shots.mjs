// Pictures of Windows' High Contrast (`forced-colors: active`) in the running app, before and after its fourth wave
// (itm_01MB0ZGE1TQM049YTN3M44HPNA): what the file viewer still drew a thick ring round (the PDF editor's tools, colours
// and fields, a file's notes, an archive, a web page's tracks, New slide, the size of a slide's words, a workbook's filter),
// a search with no edge and a grey glyph, and the question held over a thread. The sizes, how a pair is taken and what
// makes it a failure are the third wave's (high-contrast-wave3-shots.mjs); the places are
// high-contrast-forced-colors.test.mjs's too. Not a test of the suite.
//
//   CHROME=… node test/high-contrast-wave4-shots.mjs <folder> <an older build's dist>
//   (VIEWS=phone,tablet, MODES=ink and SCENES=^pdf take some of them; SHEETS=only puts the sheets together again)

import { mkdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { launchKit, zip } from "./archive-fixtures.mjs";
import { cmd, hubRead, registerKept, rows } from "./deliverables-seed.mjs";
import { fileFind } from "./high-contrast-followup-shots.mjs";
import { MODES, mouse, wait } from "./high-contrast-forced-colors-shots.mjs";
import { BAR, FOOT, HOME, MAIN, PLACE, both, click, framed, go, inSight, named, openWave, quiet, seen, sheets, take, top, waves } from "./high-contrast-wave3-shots.mjs";
import { samplePdf } from "./pdf-fixtures.mjs";

const J = JSON.stringify;
const DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
/** A web page an ask is raised on: its tools are the ask's own, and in full screen the page's. */
const PAGE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Pricing page</title><style>body{margin:0;padding:24px;font:15px/1.5 sans-serif;background:#fff;color:#121311}h1{margin:0 0 4px;font-size:22px}</style></head><body><h1>Pricing</h1><p>Three plans, one page.</p></body></html>`;
const PAGE_ASK = "Sign off the pricing page";

/** A workbook with a filter over a column of more values than its list shows without a search. */
function towns() {
  const names = ["Town", "Aden", "Amman", "Basra", "Beirut", "Cairo", "Dammam", "Doha", "Fez", "Izmir", "Jeddah", "Muscat", "Oran", "Rabat", "Sfax", "Tunis"], main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main", rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships", pkg = "http://schemas.openxmlformats.org/package/2006", xml = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>', kind = "application/vnd.openxmlformats-officedocument.spreadsheetml";
  return zip([
    { name: "[Content_Types].xml", data: `${xml}<Types xmlns="${pkg}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="${kind}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="${kind}.worksheet+xml"/></Types>` },
    { name: "_rels/.rels", data: `${xml}<Relationships xmlns="${pkg}/relationships"><Relationship Id="rId1" Type="${rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>` },
    { name: "xl/workbook.xml", data: `${xml}<workbook xmlns="${main}" xmlns:r="${rel}"><sheets><sheet name="Towns" sheetId="1" r:id="rId1"/></sheets></workbook>` },
    { name: "xl/_rels/workbook.xml.rels", data: `${xml}<Relationships xmlns="${pkg}/relationships"><Relationship Id="rId1" Type="${rel}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>` },
    { name: "xl/worksheets/sheet1.xml", data: `${xml}<worksheet xmlns="${main}"><sheetData>${names.map((n, i) => `<row r="${i + 1}"><c r="A${i + 1}" t="inlineStr"><is><t>${n}</t></is></c></row>`).join("")}</sheetData><autoFilter ref="A1:A${names.length}"/></worksheet>` },
  ]);
}

/** A Word file with a picture between two of its paragraphs, by the app's own engine. */
async function pictured() {
  const office = resolve(dirname(fileURLToPath(import.meta.url)), "../src/deliverables/office/wasm");
  const { showcaseFiles } = await import("../demo/deliverables-showcase.mjs");
  const png = Buffer.from((await showcaseFiles()).find((f) => f.key === "png").revisions[0].bytes).toString("base64");
  const glue = await import(pathToFileURL(join(office, "pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(join(office, "pill_office_wasm_bg.wasm")) });
  return Buffer.from([
    { op: "docx_replace_paragraph_text", block_index: 0, expect_text: "", new_text: "Regional review" },
    { op: "docx_insert_paragraph_after", block_index: 0, text: "Revenue by region for the third quarter:" },
    { op: "docx_insert_paragraph_after", block_index: 1, text: "The Levant held its line." },
    { op: "docx_insert_image", after_block: 1, data_base64: png, width_emu: 300 * 9525, height_emu: 200 * 9525 },
  ].reduce((b, op) => glue.apply_operations(b, J([op])), glue.create_blank("docx")));
}

/** The third wave's app, with an archive, a workbook with a long filter, a file with notes, a picture in a Word file and an ask's web page beside its files. */
export async function openFour(o) {
  const app = await openWave(o);
  try {
    const { project, thread, files } = app.wave;
    const keep = (name, mime, bytes) => registerKept(app.hub, { project, thread, name, mime, bytes: Buffer.from(bytes) });
    files.kit = keep("launch-kit.zip", "application/zip", zip(launchKit()));
    files.towns = keep("Towns.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", towns());
    files.picture = keep("Regional review.docx", DOCX, await pictured());
    files.noted = keep("Opening order.md", "text/markdown", "# Opening order\n\nThe Gulf opens first, then the Levant.\n");
    const revision = hubRead(app.hub, "deliverables.get", { deliverable: files.noted }).head.id;
    for (const [body, send] of [["Say who signs off the Levant.", true], ["Add the date the Gulf opens.", true], ["Name the third region too.", false]]) cmd(app.hub, "deliverable.note_add", { deliverable: files.noted, revision, selector: { kind: "whole" }, body, send }, send ? thread : undefined);
    // Two notes on a file's own words, each a number in its margin, the second's settled.
    files.marked = keep("Field plan.md", "text/markdown", "# Field plan\n\nThe Gulf opens first, then the Levant.\n\nThe third region waits for its lead.\n");
    const first = hubRead(app.hub, "deliverables.get", { deliverable: files.marked }).head.id;
    for (const [exact, body] of [["opens first", "Say on which day."], ["waits for its lead", "Rana leads it."]]) cmd(app.hub, "deliverable.note_add", { deliverable: files.marked, revision: first, selector: { kind: "text", exact }, body, send: true }, thread);
    cmd(app.hub, "deliverable.note_update", { note: rows(app.hub, "deliverable_note").find((n) => n.deliverable === files.marked && n.body === "Rana leads it.").id, status: "resolved" });
    const page = J(cmd(app.hub, "page.create", { project, title: "Pricing page", kind: "html", content: PAGE })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)[1];
    cmd(app.hub, "ask.raise", { thread, title: PAGE_ASK, context: "The pricing page.", blocks: [{ kind: "page", page }], parts: [{ kind: "sign_off", what: "The pricing page", proofs: [{ what: "The page", version: "v1" }] }] }, thread);
    app.wave.pageAsk = rows(app.hub, "ask").find((a) => a.title === PAGE_ASK).id;
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}

const press = async (app, [x, y], to = [x, y]) => {
  await mouse(app, "mouseMoved", x, y);
  await mouse(app, "mousePressed", x, y, 1);
  if (to[0] !== x || to[1] !== y) for (const k of [0.3, 0.7, 1]) (await mouse(app, "mouseMoved", x + (to[0] - x) * k, y + (to[1] - y) * k, 1), await wait(60));
  await mouse(app, "mouseReleased", ...to);
  await wait(300);
};
/** A point of what `sel` matches, as shares of its width and height. */
const spot = (app, sel, fx = 0.5, fy = 0.5) => app.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return [Math.round(b.left + b.width * ${fx}), Math.round(b.top + b.height * ${fy})]; })()`);
/** Brought whole into the strips and lists that hold it, as a finger brings it. */
const bring = (app, sel, inline = "center") => app.run(`(document.querySelector(${J(sel)}).scrollIntoView({ block: 'nearest', inline: ${J(inline)}, behavior: 'instant' }), true)`);
const PDFE = `${MAIN} .pdfe-bar`;
const button = (words) => named(`${MAIN} button`, words);

/** The places of this wave, each as `stand` takes it, beside the third's. */
export function fours(app) {
  const { project, thread, files } = app.wave, w = waves(app), { file } = w;
  /** A PDF of its own each time (an edit is saved into the file), its editor on, and `more` done in it. */
  const pdf = (name, more, bytes) => file("pdf", {
    name: `pdf-${name}`,
    act: async (a, o) => {
      if (bytes) {
        const id = registerKept(a.hub, { project, thread, name: `Sign-up ${Date.now().toString(36)}.pdf`, mime: "application/pdf", bytes: Buffer.from(bytes()) });
        await a.run(go(project, { kind: "deliverable", id }));
        await a.until(`/^Sign-up/.test(document.querySelector(${J(`${MAIN} .dlv-title`)})?.textContent ?? '') && !!document.querySelector(${J(`${MAIN} .dla-pdf-canvas`)})`, 45_000);
      }
      await click(a, seen(`${MAIN} .pdfe-toggle`));
      await a.until(`!!document.querySelector(${J(PDFE)}) && !!document.querySelector('.pdfe-overlay') && !document.querySelector('.pdfe-opening') && !document.querySelector('.pdfe-bar[data-busy]')`, 45_000);
      await wait(600);
      await more(a, o);
      await wait(500);
    },
  });
  /** A tool of the editor chosen, and one of its kinds. */
  const tool = async (a, group, kind) => {
    await click(a, button(group));
    if (kind) await click(a, button(kind));
  };
  /** A drag over the page in sight, in shares of what of it shows. */
  const draw = async (a, from, to) => {
    const at = await a.run(`((shares) => { const p = document.querySelector('.dla-pdf-page').getBoundingClientRect(), v = document.querySelector('.dla-pdf-view').getBoundingClientRect(), l = Math.max(p.left, v.left), t = Math.max(p.top, v.top), r = Math.min(p.right, v.right), b = Math.min(p.bottom, v.bottom); return shares.map(([x, y]) => [Math.round(l + (r - l) * x), Math.round(t + (b - t) * y)]); })(${J([from, to])})`);
    await press(a, ...at);
    await a.until(`!document.querySelector('.pdfe-bar[data-busy]')`, 20_000);
    await wait(500);
  };
  const fresh = () => samplePdf();
  const notes = async (a) => {
    if (!(await a.run(`!!(${seen(`${MAIN} .dlv-notes-list .dlv-note`)})`))) await click(a, seen(`${MAIN} .dlv-notes-btn`));
    await a.until(`!!(${named(`${MAIN} .dlv-notes-list .dlv-link`, "Reply")})`, 15_000);
    await wait(500);
  };
  const ask = async (a) => {
    const board = `[...document.querySelectorAll('section.pgr')].find((s) => s.querySelector('.pgr-full'))`;
    await a.until(`!!${board}?.querySelector('iframe.vfr') && !!${board}.querySelector('.pgr-a .pgr-note')`, 30_000);
    return board;
  };
  const kind = (name) => ({ ...file("md", { name }) });
  return {
    ...w,
    // Draw: which it draws, how thick, pen or marker, and in what colour.
    pdfDraw: () => pdf("draw", async (a) => (await tool(a, "Draw"), await bring(a, `${PDFE} .pdfe-groups .pdfe-tool[aria-pressed=true]`, "nearest"))),
    // A text box: its size's stepper, how its lines stand, its colour.
    pdfText: () => pdf("text", (a) => tool(a, "Text box")),
    pdfStamp: () => pdf("stamp", (a) => tool(a, "Stamp")),
    // An area to redact, waiting: the one emphasised button of the editor.
    pdfRedact: () => pdf("redact", async (a) => {
      await tool(a, "Redact");
      await draw(a, [0.12, 0.08], [0.5, 0.2]);
      await a.until(`!!(${seen(".pdfe-apply-redactions")})`, 10_000);
      await bring(a, ".pdfe-apply-redactions");
    }, fresh),
    // A mark placed and chosen: its own few actions over the page, and the marks' list beside it where there is room.
    pdfMark: () => pdf("mark", async (a, o) => {
      await tool(a, "Draw", "Box");
      await draw(a, [0.2, 0.35], [0.6, 0.55]);
      if (!(await a.run(`!!document.querySelector('.pdfe-sel-actions')`))) (await tool(a, "Select"), await press(a, await spot(a, '.pdfe-obj[data-kind="rect"]')));
      await a.until(`!!document.querySelector('.pdfe-sel-actions .pdfe-act')`, 10_000);
      if (o.view === "tablet" || o.view === "desktop") {
        if (!(await a.run(`!!document.querySelector('.pdfe-rail')`))) await click(a, seen(".pdfe-rail-toggle"));
        await click(a, `document.querySelector('.pdfe-rail-tab[data-tab="annotations"]')`);
      }
    }, fresh),
    // Words chosen on the page: the bar that marks them, and its inks.
    pdfWords: () => pdf("words", async (a) => {
      await tool(a, "Select");
      // A finger's words are chosen by the system's own handles, which say only what is chosen.
      await a.run(`(() => { const s = [...document.querySelectorAll('.textLayer span')].find((x) => x.textContent.includes('Invoice')), w = document.createTreeWalker(s, NodeFilter.SHOW_TEXT).nextNode(); getSelection().setBaseAndExtent(w, 0, w, 'Invoice 2026'.length); return true; })()`);
      await a.until(`!!document.querySelector('.pdfe-markup')`, 10_000);
    }, fresh),
    pdfPages: () => pdf("pages", async (a) => {
      await bring(a, `${PDFE} [aria-label="Pages"]`);
      await click(a, button("Pages"));
      await a.until(`document.querySelectorAll('.pdfe-thumb .pdfe-mini').length > 6`, 15_000);
      await a.run(`(document.querySelector('.pdfe-thumb-check input').click(), true)`);
      await a.until(`!!document.querySelector('.pdfe-pick-bar')`, 10_000);
    }),
    // The pages beside the page, the one in view among them.
    pdfRail: () => file("pdf", {
      name: "pdf-rail",
      act: async (a) => {
        if (!(await a.run(`!!document.querySelector('.pdfe-rail')`))) await click(a, seen(".pdfe-rail-toggle"));
        if (await a.run(`!!document.querySelector('.pdfe-rail-tab[data-tab="pages"]')`)) await click(a, `document.querySelector('.pdfe-rail-tab[data-tab="pages"]')`);
        await a.until(`!!(${seen(".pdfe-rail-item[data-current] canvas")})`, 15_000);
        await wait(700);
      },
    }),
    // A signature typed: the name's field, and the faces it can have.
    pdfSign: () => pdf("sign", async (a) => {
      await tool(a, "Sign");
      if (!(await a.run(`!!document.querySelector('.pdfe-dialog')`))) await click(a, button("Make a signature"));
      await click(a, `document.querySelectorAll('.pdfe-dialog-head .pdfe-chip')[1]`);
      await a.until(`!!document.querySelector('.pdfe-type-field input')`, 10_000);
      await a.run(`(document.querySelector('.pdfe-type-field input').focus(), true)`);
      await a.send("Input.insertText", { text: "Rana Haddad" });
      await wait(300);
    }),
    // A field too short for a finger, filled at the page's foot.
    pdfForm: () => pdf("form", async (a) => {
      await bring(a, `${PDFE} [aria-label="Fill form"]`);
      await tool(a, "Fill form");
      await a.until(`!!document.querySelector('.pdfe-overlay [data-field]')`, 10_000);
      await a.run(`(document.querySelector('.pdfe-overlay [data-field]').scrollIntoView({ block: 'center' }), true)`);
      await wait(300);
      await press(a, await spot(a, ".pdfe-overlay [data-field]"));
      await a.until(`!!document.querySelector('.pdfe-fsheet .pdfe-fsheet-input')`, 10_000);
    }, fresh),
    // A workbook's Find as it waits among its tools (open, it is a panel of its own, with no glyph).
    bookFind: () => file("xlsx", {
      name: "xlsx-find",
      sight: inSight(`${MAIN} .dlv-sheet-find`),
      act: async (a) => {
        await a.until(`!!(${seen(`${MAIN} .dlv-sheet-find .dlv-input`)})`, 30_000);
        await bring(a, `${MAIN} .dlv-sheet-find`);
      },
    }),
    // And open, over the grid.
    bookFindOpen: () => ({ ...w.sheetFind(), name: "xlsx-find-open" }),
    deckFind: () => file("pptx", { name: "pptx-find", act: async (a) => (await wait(500), await fileFind(a, ".dlv-sp-find-input", ".dlv-sp-find-n", "review")) }),
    // Find in a PDF being read, open and empty.
    pdfFind: () => file("pdf", {
      name: "pdf-find",
      act: async (a) => {
        if (!(await a.run(`!!(${seen(`${MAIN} .dla-search input`)})`))) await click(a, button("Find"));
        await a.until(`!!(${seen(`${MAIN} .dla-search input`)})`, 10_000);
      },
    }),
    csvFind: () => file("csv", { name: "csv-filter" }),
    page: () => file("page", { name: "page-tools" }),
    // A page drawn where it stands with a view's own bar, Full screen at its end. Only Review draws one so, and the app
    // now opens a page in full screen instead: the harness opens it, for the tests alone, never a picture.
    pageInline: () => ({
      ...HOME,
      name: "page-inline",
      act: async (a) => {
        await a.run(`__pill.canvas.review({ kind: "page", name: "Pricing page", page: "pag_01JD0000000000000000000000", version: 1, pageKind: "html", content: "<main><h1>Pricing</h1><p>Three plans, one page.</p></main>" }, null)`);
        await a.until(`!!document.querySelector('.rvpw .vhv .vta > .ib') && !!document.querySelector('.rvpw .vhv iframe.vfr')`, 30_000);
        await wait(700);
      },
    }),
    // An ask's page in full screen, with Note and Done.
    pageFull: () => ({
      ...HOME,
      name: "page-full",
      open: go(project, { kind: "needs", ask: app.wave.pageAsk }),
      act: async (a) => {
        const board = await ask(a);
        await a.run(`(${board}.querySelector('.pgr-full').click(), true)`);
        await a.until(`!!document.querySelector('.vhv.vfull .vhv-close') && !!document.querySelector('.vhv.vfull .vta .lk')`, 10_000);
        await wait(700);
      },
    }),
    noted: () => ({ ...kind("notes-rail"), open: go(project, { kind: "deliverable", id: files.noted }), act: notes }),
    replying: () => ({
      ...kind("notes-reply"),
      open: go(project, { kind: "deliverable", id: files.noted }),
      act: async (a) => {
        await notes(a);
        await click(a, named(`${MAIN} .dlv-notes-list .dlv-link`, "Reply"));
        await a.until(`!!document.querySelector(${J(`${MAIN} .dlv-reply-compose .dlv-btn`)})`, 10_000);
        await a.send("Input.insertText", { text: "Rana does." });
      },
    }),
    // A note not sent yet, its words taken up again.
    editing: () => ({
      ...kind("notes-edit"),
      open: go(project, { kind: "deliverable", id: files.noted }),
      act: async (a) => {
        await notes(a);
        await click(a, named(`${MAIN} .dlv-notes-list .dlv-link`, "Edit"));
        await a.until(`!!document.querySelector(${J(`${MAIN} .dlv-edit-compose textarea`)})`, 10_000);
      },
    }),
    // A file of words with a note's number beside them: the open one's (the settled one's comes with its list, `Resolved`).
    marked: () => ({ ...kind("note-marks"), open: go(project, { kind: "deliverable", id: files.marked }), opened: `document.querySelectorAll(${J(`${MAIN} .dla-mk`)}).length === 1` }),
    archive: () => ({ ...kind("archive-list"), open: go(project, { kind: "deliverable", id: files.kit }), opened: `!!document.querySelector(${J(`${MAIN} .dlva-row`)})` }),
    archiveFile: () => ({
      ...kind("archive-file"),
      open: go(project, { kind: "deliverable", id: files.kit }),
      opened: `!!document.querySelector(${J(`${MAIN} .dlva-row`)})`,
      act: async (a) => {
        await a.run(`([...document.querySelectorAll(${J(`${MAIN} .dlva-row`)})].find((r) => r.textContent.includes('README')).click(), true)`);
        await a.until(`!!(${seen(`${MAIN} .dlva-preview .dlva-head > .dla-tool`)})`, 15_000);
        await wait(700);
      },
    }),
    // A slide's words picked, so their size is in the tools.
    slideText: () => file("pptx", {
      name: "pptx-size",
      act: async (a) => {
        await a.until(`!!document.querySelector(${J(`${MAIN} .dlv-od-hit, ${MAIN} .dlv-od-shape, ${MAIN} .dlv-od-slide button`)})`, 20_000);
        const item = `[...document.querySelectorAll(${J(`${MAIN} .dlv-od-hit, ${MAIN} .dlv-od-shape, ${MAIN} .dlv-od-slide button`)})].find((e) => e.getClientRects().length)`;
        const at = await a.run(`(() => { const b = (${item}).getBoundingClientRect(); return [Math.round(b.left + b.width / 2), Math.round(b.top + b.height / 2)]; })()`);
        await press(a, at);
        await a.until(`!!document.querySelector(${J(`${MAIN} .dlv-sp-font-input`)})`, 10_000);
        await bring(a, `${MAIN} .dlv-sp-font`);
      },
      sight: `!!(${seen(`${MAIN} .dlv-sp-font-input`)})`,
    }),
    newSlide: () => file("pptx", {
      name: "pptx-new",
      act: async (a) => {
        await a.until(`!!(${seen(`${MAIN} .dlv-sp-new-add`)})`, 20_000);
        await bring(a, `${MAIN} .dlv-sp-new`, "end");
      },
    }),
    // The slide in view and its strip, the one it is marked in it.
    deckStrip: () => file("pptx", {
      name: "pptx-strip",
      act: async (a) => (await a.until(`!!(${seen(`${MAIN} .dlv-film[aria-current=true] .dlv-film-thumb`)}) && !!(${seen(`${MAIN} .dlv-od-slide`)})`, 20_000), await wait(700)),
    }),
    filter: () => file("xlsx", {
      name: "xlsx-filter",
      open: go(project, { kind: "deliverable", id: files.towns }),
      act: async (a) => {
        await a.until(`document.querySelectorAll(${J(`${MAIN} .dlv-filter-btn`)}).length > 0`, 30_000);
        await a.run(`(document.querySelector(${J(`${MAIN} .dlv-filter-btn`)}).click(), true)`);
        await a.until(`!!(${seen(".dlv-filter-bulk > .dlv-link")}) && !!(${seen(".dlv-filter-search")})`, 10_000);
        await a.run(`(document.activeElement?.blur(), true)`);
        await wait(500);
      },
      sight: `!!(${seen(".dlv-filter-bulk > .dlv-link")})`,
    }),
    // A workbook's foot at its end, where a sheet is added.
    addSheet: () => file("xlsx", {
      name: "xlsx-tabs",
      act: async (a) => {
        await a.until(`!!(${seen(`${MAIN} .dlv-sheet-foot .dlv-tab-add`)})`, 30_000);
        await bring(a, `${MAIN} .dlv-sheet-foot .dlv-tab-add`);
      },
    }),
    // Its alt text's box, beside it or at the surface's foot.
    altText: () => ({
      ...fours(app).picture(),
      name: "docx-alt",
      act: async (a) => {
        await fours(app).picture().act(a);
        await click(a, seen(`${MAIN} .dlv-doc-picalt`));
        await a.until(`!!(${seen(".dlv-docalt")})`, 10_000);
        await wait(400);
      },
      sight: `!!(${seen(".dlv-docalt")})`,
    }),
    picture: () => ({
      ...kind("docx-picture"),
      open: go(project, { kind: "deliverable", id: files.picture }),
      opened: `(() => { const i = document.querySelector(${J(`${MAIN} .dlv-doc-pic`)}); return !!i && i.complete && i.naturalWidth > 0; })()`,
      act: async (a) => {
        await bring(a, `${MAIN} .dlv-doc-pic`);
        await wait(300);
        await press(a, await spot(a, `${MAIN} .dlv-doc-picframe`));
        await a.until(`!!(${seen(`${MAIN} .dlv-doc-picbar .dlv-tool`)})`, 10_000);
      },
      sight: `!!(${seen(`${MAIN} .dlv-doc-picbar .dlv-tool`)})`,
    }),
    // A thread read back from its end: the question being answered is held over it, a row of words running under it.
    held: () => ({
      ...w.latest(),
      name: "question-held",
      act: async (a) => {
        const [x, y] = await a.run(`(() => { const b = document.querySelector('.th .msgs').getBoundingClientRect(); return [(b.left + b.right) / 2, (b.top + b.bottom) / 2]; })()`);
        for (let i = 0; i < 14 && !(await a.run(`!!document.querySelector('.th .rdk[data-on] .rdk-q')`)); i++) {
          await a.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: -300 });
          await wait(450);
        }
        await a.until(`!!document.querySelector('.th .rdk[data-on] .rdk-q')`, 5_000);
        // A line of words across the capsule's middle, so what is behind it is seen, or is not.
        await a.run(UNDER);
        await a.until(`!!document.querySelector('.th .rdk[data-on] .rdk-q')`, 5_000);
        await wait(700);
      },
    }),
  };
}
/** In the page: the thread moved, by less than a screen, until a line of its words passes behind the middle of the question held over it. */
const UNDER = `(() => {
  const m = document.querySelector('.th .msgs'), q = () => document.querySelector('.th .rdk-q')?.getBoundingClientRect();
  const crossed = (root, b) => {
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      if (n.nodeType === 1) { if (n.shadowRoot && crossed(n.shadowRoot, b)) return true; continue; }
      if (!n.data.trim() || !n.parentElement?.checkVisibility()) continue;
      const g = document.createRange(); g.selectNodeContents(n);
      if ([...g.getClientRects()].some((r) => r.top < (b.top + b.bottom) / 2 - 3 && r.bottom > (b.top + b.bottom) / 2 + 3 && r.right > b.left + 24 && r.left < b.right - 24)) return true;
    }
    return false;
  };
  const b = q();
  if (!b) return false;
  for (let i = 0; i < 160 && !crossed(m, b); i++) m.scrollTop -= 4;
  return crossed(m, b);
})()`;

/** The pictures of the sheets, at one size. */
function pictures(app, v) {
  const f = fours(app), { at, keyed } = framed(v), all = "phone tablet desktop landscape", hands = "phone tablet landscape", loose = { wide: "", pad: 14 };
  const EDITOR = [`${MAIN} .pdfe-bar`], ARCHIVE = `${MAIN} .dlva-lhead`;
  return [
    ...at(all, f.pdfDraw(), both(...EDITOR)),
    ...at(all, f.pdfText(), both(...EDITOR)),
    ...at("phone tablet", f.pdfStamp(), both(...EDITOR)),
    ...at("phone tablet desktop", f.pdfRedact(), both(...EDITOR)),
    ...at("phone tablet desktop", f.pdfMark(), [".pdfe-sel-actions", ".pdfe-rail-tabs"], loose),
    ...at("phone tablet desktop", f.pdfWords(), [".pdfe-markup"], { wide: "", pad: 40 }),
    ...at("phone tablet desktop", f.pdfPages(), [".pdfe-organizer-head", ".pdfe-pick-bar", ".pdfe-thumb:nth-child(-n+2)"], loose),
    ...at("tablet desktop", f.pdfRail(), [".pdfe-rail-item:nth-child(-n+3)", `${MAIN} .dla-pdf-page`], loose),
    ...at("phone tablet desktop", f.pdfSign(), [".pdfe-dialog"], { wide: "", pad: 24 }),
    ...at("phone", f.pdfForm(), [".pdfe-fsheet"], loose),
    ...at("phone tablet desktop", f.pdfFind(), top(`${MAIN} .dla-tools`)),
    ...at("landscape tablet desktop", f.bookFind(), both(`${MAIN} .dlv-sheet-tools`)),
    ...at("tablet desktop", f.bookFindOpen(), [".dlv-ss-find"], { wide: "", pad: 40 }),
    ...at("tablet desktop", f.csvFind(), top(`${MAIN} .dla-tools`)),
    ...at("phone tablet desktop", f.noted(), [`${MAIN} .dlv-notes-list .dlv-note:nth-child(-n+2)`, `${MAIN} .dlv-notes-list .dlv-note`, `${MAIN} .dlv-notes-field`], loose),
    ...at("phone tablet desktop", f.replying(), [`${MAIN} .dlv-reply-compose`], { wide: "", pad: 20 }),
    ...at(all, f.archive(), [BAR, ARCHIVE, `${MAIN} .dlva-list > .dlva-facts`]),
    ...at("tablet desktop", f.archiveFile(), [BAR, ARCHIVE, `${MAIN} .dlva-preview .dlva-head`]),
    ...at(all, f.page(), both(`${MAIN} .dla-page-tools`)),
    ...at(all, f.pageFull(), [".vhv.vfull > .vh"], { wide: "", pad: 12 }),
    ...at(all, f.slideText(), both(`${MAIN} .dlv-office-tools`)),
    ...at(hands, f.newSlide(), [`${MAIN} .dlv-od-film`, `${MAIN} .dlv-sp-new`]),
    ...at(all, f.deckStrip(), [`${MAIN} .dlv-od-film > li:nth-child(-n+3)`, `${MAIN} .dlv-od-slide`], loose),
    ...at("phone tablet desktop", f.filter(), [".dlv-filter-pop"], loose),
    ...at("phone tablet desktop", f.picture(), [`${MAIN} .dlv-doc-picbar`], { wide: "", pad: 28 }),
    ...at("tablet desktop", f.altText(), [".dlv-docalt"], { wide: "", pad: 28 }),
    ...at("phone tablet desktop", f.held(), [".th .rdk-q"], { wide: ".th", pad: 60 }),
    // Where the keyboard is.
    ...keyed("tablet desktop", f.pdfDraw(), "pdf-tool", seen(`${PDFE} .pdfe-groups .pdfe-tool[aria-pressed=true]`), EDITOR, { wide: MAIN, pad: 0 }),
    ...keyed("tablet desktop", f.pdfDraw(), "pdf-choice", seen(`${PDFE} .pdfe-seg > .pdfe-chip[aria-checked=true]`), EDITOR, { wide: MAIN, pad: 0 }),
    ...keyed("tablet desktop", f.pdfDraw(), "pdf-colour", seen(`${PDFE} .pdfe-swatch[aria-checked=true]`), EDITOR, { wide: MAIN, pad: 0 }),
    ...keyed("tablet desktop", f.pdfText(), "pdf-size", seen(`${PDFE} .pdfe-size-pick select`), EDITOR, { wide: MAIN, pad: 0 }),
    ...keyed("tablet", f.pdfFind(), "pdf-find", seen(`${MAIN} .dla-search input`), [`${MAIN} .dla-tools`], { wide: MAIN, pad: 0 }),
    ...keyed("phone tablet", f.noted(), "note-reply", named(`${MAIN} .dlv-notes-list .dlv-link`, "Reply"), [`${MAIN} .dlv-note-acts:has([data-hc-key])`]),
    ...keyed("phone tablet desktop", f.replying(), "note-typing", seen(`${MAIN} .dlv-reply-compose textarea`), [`${MAIN} .dlv-reply-compose`], { pad: 20 }),
    ...keyed("phone tablet desktop", f.marked(), "note-number", seen(`${MAIN} .dla-mk`), [`${MAIN} .dla-md-part`], { pad: 12 }),
    ...keyed("phone desktop", f.page(), "page-choice", seen(`${MAIN} .vsg > [data-slot=segmented-control-item][aria-checked=true]`), [`${MAIN} .dla-page-tools`], { pad: 6 }),
    ...keyed("phone", f.pageFull(), "page-note", seen(".vhv.vfull .vta .lk"), [".vhv.vfull > .vh"], { pad: 8 }),
    ...keyed("tablet", f.archive(), "archive-search", seen(`${MAIN} .dlva-field > input`), [ARCHIVE], { wide: "", pad: 8 }),
    ...keyed("landscape", f.newSlide(), "new-slide", seen(`${MAIN} .dlv-sp-new-add`), [`${MAIN} .dlv-sp-new`]),
    ...keyed("tablet desktop", f.picture(), "picture", seen(`${MAIN} .dlv-doc-picalt`), [`${MAIN} .dlv-doc-picbar`], { pad: 24 }),
    ...keyed("tablet desktop", f.filter(), "filter-link", seen(".dlv-filter-bulk > .dlv-link"), [".dlv-filter-pop"]),
  ];
}

/** What each picture is of, on a sheet. */
const SAYS = {
  "pdf-draw": "PDF, Draw", "pdf-text": "PDF, a text box", "pdf-stamp": "PDF, a stamp", "pdf-redact": "PDF, an area to redact", "pdf-mark": "PDF, a mark chosen", "pdf-words": "PDF, words chosen", "pdf-pages": "PDF, its pages", "pdf-rail": "PDF, the page in view", "pdf-sign": "PDF, a signature typed", "pdf-form": "PDF, a form's field",
  "pdf-find": "Find in a PDF", "xlsx-find": "Find in a workbook", "xlsx-find-open": "Find, open over a workbook", "csv-filter": "Filter in a table", "notes-rail": "A file's notes", "notes-reply": "A reply to a note", "archive-list": "An archive", "archive-file": "A file in an archive", "page-tools": "A web page", "page-full": "A web page in full screen",
  "pptx-size": "PowerPoint, words picked", "pptx-new": "PowerPoint, New slide", "pptx-strip": "PowerPoint, the slide in view", "xlsx-filter": "Excel, a column's filter", "docx-picture": "Word, a picture picked", "docx-alt": "Word, a picture's alt text", "question-held": "The question, held over a thread",
  "keys-pdf-tool": "A tool that is on", "keys-pdf-choice": "A choice that is on", "keys-pdf-colour": "A colour", "keys-pdf-size": "The text's size", "keys-pdf-find": "Find in a PDF", "keys-note-reply": "Reply", "keys-note-typing": "A reply, being typed", "keys-note-number": "A note's number", "keys-page-choice": "Preview", "keys-page-note": "Note", "keys-archive-search": "An archive's search", "keys-new-slide": "New slide", "keys-picture": "Alt text", "keys-filter-link": "Select all",
};
function deck(result) {
  const group = (view, scenes, mode, words = "") => ({ head: `${PLACE[view]}${words}`, view, mode, scenes }), modes = MODES.map((mode) => [mode, mode === "ink" ? "dark" : "light"]);
  const { same, rounded } = result, most = Math.max(0, ...rounded.map((x) => x.pixels + x.moving));
  const editor = ["pdf-draw", "pdf-text", "pdf-stamp", "pdf-redact", "pdf-mark", "pdf-words", "pdf-pages", "pdf-rail", "pdf-sign", "pdf-form"], but = (list, ...out) => list.filter((x) => !out.includes(x));
  return [
    ...modes.flatMap(([mode, word]) => [
      { name: `1-${word}`, title: `High Contrast, ${word}: editing a PDF`, rows: [group("phone", but(editor, "pdf-rail"), mode), group("landscape", ["pdf-draw", "pdf-text"], mode), group("tablet", but(editor, "pdf-form"), mode), group("desktop", but(editor, "pdf-stamp", "pdf-form"), mode)] },
      { name: `2-${word}`, title: `High Contrast, ${word}: notes, archives and web pages`, rows: [group("phone", ["notes-rail", "notes-reply", "archive-list", "page-tools", "page-full"], mode), group("landscape", ["archive-list", "page-tools", "page-full"], mode), group("tablet", ["notes-rail", "notes-reply", "archive-list", "archive-file", "page-tools", "page-full"], mode), group("desktop", ["notes-rail", "notes-reply", "archive-list", "archive-file", "page-tools", "page-full"], mode)] },
      { name: `3-${word}`, title: `High Contrast, ${word}: Office files`, rows: [group("phone", ["pptx-size", "pptx-strip", "pptx-new", "xlsx-filter", "docx-picture"], mode), group("landscape", ["pptx-size", "pptx-strip", "pptx-new"], mode), group("tablet", ["pptx-size", "pptx-strip", "pptx-new", "xlsx-filter", "docx-picture", "docx-alt"], mode), group("desktop", ["pptx-size", "pptx-strip", "xlsx-filter", "docx-picture", "docx-alt"], mode)] },
      { name: `4-${word}`, title: `High Contrast, ${word}: Find, and the question held over a thread`, rows: [group("phone", ["pdf-find", "question-held"], mode), group("landscape", ["xlsx-find"], mode), group("tablet", ["pdf-find", "xlsx-find", "xlsx-find-open", "csv-filter", "question-held"], mode), group("desktop", ["pdf-find", "xlsx-find", "xlsx-find-open", "csv-filter", "question-held"], mode)] },
      { name: `5-${word}`, title: `High Contrast, ${word}: where the keyboard is`, rows: [group("phone", ["keys-note-reply", "keys-note-typing", "keys-note-number", "keys-page-choice", "keys-page-note"], mode), group("landscape", ["keys-new-slide"], mode), group("tablet", ["keys-pdf-tool", "keys-pdf-choice", "keys-pdf-colour", "keys-pdf-size", "keys-pdf-find", "keys-note-reply", "keys-note-typing", "keys-note-number", "keys-archive-search", "keys-picture", "keys-filter-link"], mode), group("desktop", ["keys-pdf-tool", "keys-pdf-choice", "keys-pdf-colour", "keys-pdf-size", "keys-note-typing", "keys-note-number", "keys-page-choice", "keys-picture", "keys-filter-link"], mode)] },
    ]),
    {
      name: "6", title: "With High Contrast off, Dark and Light: nothing changes", normal: true,
      foot: `${same.length} of ${same.length + rounded.length} pairs are the same, pixel for pixel.${rounded.length ? ` In the other ${rounded.length}, at most ${most} pixel${most === 1 ? " is" : "s are"} up to ${Math.max(...rounded.map((x) => x.steps))} of 255 steps lighter or darker.` : ""}`,
      rows: modes.flatMap(([mode, word]) => [group("phone", ["pdf-draw", "notes-rail", "page-tools", "question-held"], mode, `, ${word}`), group("tablet", ["pdf-text", "pdf-find", "archive-list", "pptx-new"], mode, `, ${word}`), group("desktop", ["pdf-draw", "xlsx-filter", "question-held"], mode, `, ${word}`)]),
    },
  ];
}

async function main() {
  const out = resolve(process.argv[2] ?? "high-contrast-wave4-shots");
  mkdirSync(out, { recursive: true });
  const result = process.env.SHEETS === "only" ? JSON.parse(readFileSync(join(out, "result.json"), "utf8")) : await take(out, process.argv[3], { wave: 4, open: openFour, of: pictures });
  if (process.env.SHEETS !== "none") await sheets(out, result, { deck, says: SAYS });
  for (const m of result.failed) console.log(`FAIL ${m}`);
  process.exit(result.failed.length ? 1 : 0);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
