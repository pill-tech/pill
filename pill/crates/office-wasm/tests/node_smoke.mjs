// The WebAssembly engine end to end, as a Worker would drive it: blank →
// inspect → apply (by hash) → diff, typed refusals, and the documents
// written out for third-party readers. Run by scripts/verify.sh.
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";
import { inflateRawSync } from "node:zlib";
import assert from "node:assert/strict";

const require = createRequire(import.meta.url);
const office = require(process.argv[2]);
const out = process.argv[3];
mkdirSync(out, { recursive: true });

const edits = {
  // Each hash is checked when its operation runs: hashed ones go first.
  xlsx: (i) => [
    { op: "xlsx_set_cell_style", sheet: { index: 0 }, range: "A1:C1", style: { bold: true, fill_color: "FFF2CC" }, expected_hash: i.targets.sheets[0].hash },
    { op: "xlsx_set_cell_value", sheet: { index: 0 }, cell: "A1", value: { type: "text", value: "الإيرادات" } },
    { op: "xlsx_set_cell_value", sheet: { index: 0 }, cell: "B1", value: { type: "number", value: 42 } },
    { op: "xlsx_set_cell_formula", sheet: { index: 0 }, cell: "C1", formula: "B1*2", cached_value: { type: "number", value: 84 } },
    { op: "xlsx_add_sheet", name: "ملاحظات" },
    { op: "xlsx_set_cell_style", sheet: { index: 0 }, range: "A2:C3", style: { font_family: "Arial", font_size: 12, border: { color: "1F4E79" } } },
    { op: "xlsx_merge_cells", sheet: { index: 0 }, range: "A3:C3" },
    { op: "xlsx_set_col_width", sheet: { index: 0 }, col: "A", width: 24 },
    { op: "xlsx_set_row_height", sheet: { index: 0 }, row: 1, height: 28 },
    { op: "xlsx_set_freeze_panes", sheet: { index: 0 }, rows: 1, cols: 1 },
    { op: "xlsx_add_sheet", name: "Scratch" },
    { op: "xlsx_delete_sheet", sheet: { name: "Scratch" } },
  ],
  docx: (i) => [
    { op: "docx_replace_text_range", block_index: 0, start: 0, end: 0, expect_text: "", new_text: "Pill Office", expected_hash: i.targets.blocks[0].hash },
    { op: "docx_set_paragraph_style", block_index: 0, style_id: "Title" },
    { op: "docx_insert_paragraph_after", block_index: 0, text: "مرحبا بالعالم — שלום" },
    { op: "docx_set_run_format", block_index: 0, start: 0, end: 4, format: { bold: true, color: "1F4E79" } },
    { op: "docx_set_run_format", block_index: 0, start: 5, end: 11, format: { font_family: "Georgia", highlight_color: "yellow" } },
    { op: "docx_set_paragraph_style", block_index: 1, line_spacing: 1.5, indent_left_pt: 18 },
    { op: "docx_insert_table", after_block: 1, rows: 2, cols: 3, headers: ["Item", "Qty", "السعر"] },
    { op: "docx_insert_table_row", block_index: 2, at_row: 2 },
    { op: "docx_insert_table_col", block_index: 2, at_col: 3 },
    { op: "docx_delete_table_col", block_index: 2, col: 0 },
    { op: "docx_set_table_cell_text", block_index: 2, row: 1, col: 0, expect_text: "", new_text: "4" },
    { op: "docx_insert_horizontal_rule", after_block: 0 },
  ],
  pptx: (i) => [
    { op: "pptx_replace_shape_text", slide_index: 0, shape: { id: i.targets.slides[0].shapes[0].shape_id }, expect_text: "", new_text: "عنوان", expected_hash: i.targets.slides[0].shapes[0].hash },
    { op: "pptx_duplicate_slide", slide_index: 0 },
    { op: "pptx_add_text_box", slide_index: 1, x: 914400, y: 914400, cx: 4000000, cy: 800000, text: "Second slide" },
    { op: "pptx_set_shape_style", slide_index: 1, shape: { index: 2 }, style: { fill: "DDEBF7", text: { bold: true } } },
    { op: "pptx_add_shape", slide_index: 1, preset: "round_rect", x: 914400, y: 2743200, cx: 3000000, cy: 900000, fill: "1F4E79", text: "Step 1" },
    { op: "pptx_add_shape", slide_index: 1, preset: "line", x: 914400, y: 4000000, cx: 3000000, cy: 0, outline_color: "C00000", outline_width_pt: 2 },
    { op: "pptx_reorder_shape", slide_index: 1, shape: { index: 3 }, order: "back" },
    { op: "pptx_set_shape_style", slide_index: 1, shape: { index: 0 }, style: { font_family: "Georgia", alignment: "center" } },
    { op: "pptx_set_slide_background", slide_index: 0, color: "F2F2F2" },
    { op: "pptx_duplicate_shape", slide_index: 1, shape: { index: 4 }, dy_emu: 381000 },
  ],
};

console.log("engine", office.engine_version());
for (const kind of ["xlsx", "docx", "pptx"]) {
  const blank = office.create_blank(kind);
  assert.ok(blank instanceof Uint8Array && blank.length > 0);
  assert.ok(!(blank.buffer instanceof SharedArrayBuffer));
  const inspection = office.inspect_document(blank);
  assert.equal(inspection.kind, kind);
  assert.equal(inspection.capabilities.level, "editable");
  const ops = { base_hash: inspection.base_hash, ops: edits[kind](inspection) };
  const done = office.apply_operations_detailed(blank, JSON.stringify(ops));
  assert.ok(done.bytes instanceof Uint8Array);
  assert.equal(done.base_hash, inspection.base_hash);
  assert.notEqual(done.result_hash, done.base_hash);
  const plain = office.apply_operations(blank, JSON.stringify(ops));
  assert.deepEqual(Buffer.from(plain), Buffer.from(done.bytes), "deterministic");
  const diff = office.diff_documents(blank, done.bytes);
  assert.ok(diff.changes.length > 0, JSON.stringify(diff));
  const again = office.inspect_document(done.bytes);
  assert.equal(again.capabilities.level, "editable");
  // The parity operations read back.
  if (kind === "xlsx") {
    const sheet = again.workbook.sheets[0];
    assert.deepEqual(sheet.freeze_panes, { rows: 1, cols: 1 });
    assert.deepEqual(sheet.merged_ranges, ["A3:C3"]);
    assert.equal(again.workbook.sheets.length, 2);
  } else if (kind === "docx") {
    assert.equal(again.document.tables[0].rows, 3);
    assert.equal(again.document.tables[0].cols, 3);
    assert.ok(again.document.blocks[1].format.horizontal_rule);
  } else {
    assert.equal(again.deck.slides[0].background, "F2F2F2");
    assert.equal(again.deck.slides[1].shapes[0].preset, "roundRect");
  }
  // The same batch again is stale: a typed, cloneable refusal.
  try {
    office.apply_operations(done.bytes, JSON.stringify(ops));
    assert.fail("a stale batch applied");
  } catch (e) {
    assert.equal(e.code, "stale_hash");
    assert.equal(structuredClone(e).code, "stale_hash");
  }
  writeFileSync(`${out}/blank.${kind}`, blank);
  writeFileSync(`${out}/edited.${kind}`, done.bytes);
  console.log(kind, "ok:", diff.summary, "| modified", done.modified_parts.join(","), "| added", done.added_parts.join(","));
}
// R4: a highly repetitive edit re-opens under the default limits (the
// compression-ratio bound included) and edits again.
{
  const blank = office.create_blank("docx");
  const big = office.apply_operations_detailed(blank, JSON.stringify([{ op: "docx_insert_paragraph_after", block_index: 0, text: "ب".repeat(1_000_000) }]));
  const reopened = office.inspect_document(big.bytes);
  assert.equal(reopened.kind, "docx");
  const next = office.apply_operations_detailed(big.bytes, JSON.stringify({ base_hash: reopened.base_hash, ops: [{ op: "docx_insert_paragraph_after", block_index: 0, text: "next" }] }));
  office.inspect_document(next.bytes);
  console.log("r4 re-open: ok", big.bytes.length);
}
// Track 4E: a link set, read back and removed; a mixed-format cell edited
// per run. Both documents go to the third-party readers.
{
  const url = "https://pill.dev/docs?a=1&b=2";
  const made = office.apply_operations(office.create_blank("docx"), JSON.stringify([
    { op: "docx_replace_text_range", block_index: 0, start: 0, end: 0, expect_text: "", new_text: "Read the Pill docs" },
    { op: "docx_set_run_format", block_index: 0, start: 0, end: 4, format: { bold: true } },
    { op: "docx_set_hyperlink", block_index: 0, start: 9, end: 18, expect_text: "Pill docs", url },
    { op: "docx_insert_table", after_block: 0, rows: 1, cols: 1 },
    { op: "docx_set_table_cell_text", block_index: 1, row: 0, col: 0, expect_text: "", new_text: "Gulf: 120" },
    { op: "docx_set_run_format", block_index: 0, start: 0, end: 4, format: { italic: true } },
    { op: "docx_replace_table_cell_text_range", block_index: 1, row: 0, col: 0, para_index: 0, start: 6, end: 9, expect_text: "120", new_text: "140" },
  ]));
  const i = office.inspect_document(made);
  assert.equal(i.document.blocks[0].text, "Read the Pill docs");
  assert.deepEqual(i.document.blocks[0].format.links, [{ start: 9, end: 18, url }]);
  assert.equal(i.document.tables[0].preview[0][0], "Gulf: 140");
  for (const op of ["docx_set_hyperlink", "docx_remove_hyperlink", "docx_replace_table_cell_text_range"]) {
    assert.ok(i.capabilities.operations.includes(op), op);
  }
  try {
    office.apply_operations(made, JSON.stringify([{ op: "docx_set_hyperlink", block_index: 0, start: 0, end: 4, expect_text: "Read", url: "javascript:alert(1)" }]));
    assert.fail("a javascript: link");
  } catch (e) {
    assert.equal(e.code, "invalid");
  }
  writeFileSync(`${out}/hyperlink.docx`, made);
  const unlinked = office.apply_operations(made, JSON.stringify([{ op: "docx_remove_hyperlink", block_index: 0, start: 12, end: 12 }]));
  const back = office.inspect_document(unlinked).document.blocks[0];
  assert.equal(back.text, "Read the Pill docs");
  assert.equal(back.format.links, undefined);
  writeFileSync(`${out}/unlinked.docx`, unlinked);
  console.log("docx links and cell ranges: ok");
}
// Track 4F: PNG, JPEG and GIF pictures into a slide and a document, read
// back, and written out for the third-party readers.
{
  const images = {
    png: ["iVBORw0KGgoAAAANSUhEUgAAAAMAAAACCAIAAAASFvFNAAAAHUlEQVR4nGNgYDgRwHBiAcMJBoaKEwEVJxZUnAAAQiwH+SggQlEAAAAASUVORK5CYII=", 3, 2],
    jpg: ["/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQH/wAALCAAIABABAREA/8QAFAABAAAAAAAAAAAAAAAAAAAAAP/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AD//Z", 16, 8],
    gif: ["R0lGODlhAwACAIEAAP8AAAAA/////wAAACwAAAAAAwACAAACBQRDcQRTADs=", 3, 2],
  };
  for (const [ext, [data, w, h]] of Object.entries(images)) {
    const deck = office.apply_operations_detailed(office.create_blank("pptx"), JSON.stringify([
      { op: "pptx_insert_image", slide_index: 0, data_base64: data, x: 914400, y: 914400, alt_text: `A ${ext}` },
    ]));
    assert.ok(deck.added_parts.includes(`ppt/media/image1.${ext}`), deck.added_parts.join(","));
    const di = office.inspect_document(deck.bytes);
    const shape = di.deck.slides[0].shapes.at(-1);
    assert.equal(shape.kind, "picture");
    assert.deepEqual(shape.bounds, { x: 914400, y: 914400, cx: w * 9525, cy: h * 9525 });
    assert.ok(di.capabilities.operations.includes("pptx_insert_image"));
    writeFileSync(`${out}/image-${ext}.pptx`, deck.bytes);
    const doc = office.apply_operations_detailed(office.create_blank("docx"), JSON.stringify([
      { op: "docx_insert_image", after_block: 0, data_base64: data, name: `Image ${ext}` },
      { op: "docx_insert_paragraph_after", block_index: 1, text: `Figure: ${ext}` },
    ]));
    assert.ok(doc.added_parts.includes(`word/media/image1.${ext}`), doc.added_parts.join(","));
    const ii = office.inspect_document(doc.bytes);
    assert.deepEqual(ii.document.blocks.map((b) => b.text), ["", "", `Figure: ${ext}`]);
    assert.ok(ii.capabilities.operations.includes("docx_insert_image"));
    writeFileSync(`${out}/image-${ext}.docx`, doc.bytes);
  }
  try {
    office.apply_operations(office.create_blank("pptx"), JSON.stringify([
      { op: "pptx_insert_image", slide_index: 0, data_base64: Buffer.from("<svg xmlns='http://www.w3.org/2000/svg'/>").toString("base64"), x: 0, y: 0 },
    ]));
    assert.fail("an SVG");
  } catch (e) {
    assert.equal(e.code, "invalid");
  }
  console.log("pptx/docx image insert: ok");
}
// The draw copy: nothing to write on a blank deck or another kind; a
// centred title with an offset alone is boxed whole, and inspects alike.
{
  for (const kind of ["pptx", "docx", "xlsx"]) assert.equal(office.render_copy(office.create_blank(kind)), undefined, kind);
  const done = office.apply_operations_detailed(office.create_blank("pptx"), JSON.stringify([{ op: "pptx_set_shape_transform", slide_index: 0, shape: { id: 2 }, x: 914400, y: 457200 }]));
  assert.equal(office.render_copy(done.bytes), undefined, "a transform is written whole: no draw copy");
  console.log("render_copy: ok");
}
// The editor's inspection: a .docx table whole (row 6 and a 120-character
// cell past the 5 × 6 × 80 preview), each cell its exact expect_text.
{
  const long = "ABCDEFGHIJKLMNOPQRSTUVWXYZ".repeat(5).slice(0, 120);
  const made = office.apply_operations(office.create_blank("docx"), JSON.stringify([
    { op: "docx_insert_table", after_block: 0, rows: 7, cols: 8 },
    { op: "docx_set_table_cell_text", block_index: 1, row: 6, col: 0, expect_text: "", new_text: "Nile" },
    { op: "docx_set_table_cell_text", block_index: 1, row: 6, col: 7, expect_text: "", new_text: long },
  ]));
  const i = office.inspect_document(made);
  const t = i.document.tables[0];
  assert.equal(t.rows, 7);
  assert.equal(t.cols, 8);
  assert.equal(t.preview.length, 5);
  assert.equal(t.cells.length, 7);
  assert.ok(t.cells.every((r) => r.length === 8));
  assert.equal(t.cells[6][0], "Nile");
  assert.equal(t.cells[6][7], long);
  assert.equal(t.cells_truncated, undefined);
  assert.equal(t.cut_cells, undefined);
  const edited = office.apply_operations(made, JSON.stringify({ base_hash: i.base_hash, ops: [
    { op: "docx_set_table_cell_text", block_index: 1, row: 6, col: 0, expect_text: t.cells[6][0], new_text: "Nile Delta" },
    { op: "docx_set_table_cell_text", block_index: 1, row: 6, col: 7, expect_text: t.cells[6][7], new_text: long + "!" },
  ] }));
  const back = office.inspect_document(edited).document.tables[0].cells;
  assert.equal(back[6][0], "Nile Delta");
  assert.equal(back[6][7], long + "!");
  console.log("docx full table cells: ok");
}
// New text in an empty, styled placeholder takes its end mark's format.
{
  const blank = office.create_blank("pptx");
  const shape = office.inspect_document(blank).deck.slides[0].shapes[0];
  assert.equal(shape.text, "");
  const styled = office.apply_operations(blank, JSON.stringify([
    { op: "pptx_set_shape_style", slide_index: 0, shape: { id: shape.shape_id }, style: { text: { bold: true, italic: true, underline: true, size_pt: 28, color: "1F4E79", font_family: "Georgia" } } },
  ]));
  const before = office.inspect_document(styled).deck.slides[0].shapes[0];
  assert.equal(before.text, "");
  assert.equal(before.bold, true);
  const typed = office.apply_operations(styled, JSON.stringify([
    { op: "pptx_replace_shape_text", slide_index: 0, shape: { id: shape.shape_id }, expect_text: "", new_text: "Styled title" },
  ]));
  const s = office.inspect_document(typed).deck.slides[0].shapes[0];
  assert.equal(s.text, "Styled title");
  assert.equal(s.bold, true);
  assert.equal(s.italic, true);
  assert.equal(s.underline, true);
  assert.equal(s.font_size_pt, 28);
  assert.equal(s.font_family, "Georgia");
  assert.equal(s.font_color, "1F4E79");
  writeFileSync(`${out}/styled-empty.pptx`, typed);
  console.log("pptx end-mark inheritance: ok");
}
// pptx_add_slide: empty slides first and last, the batch's later ops on
// them at once, and the capability listed.
{
  const blank = office.create_blank("pptx");
  const i = office.inspect_document(blank);
  assert.ok(i.capabilities.operations.includes("pptx_add_slide"));
  const done = office.apply_operations_detailed(blank, JSON.stringify({ base_hash: i.base_hash, ops: [
    { op: "pptx_add_slide", position: 0 },
    { op: "pptx_add_text_box", slide_index: 0, x: 914400, y: 914400, cx: 4000000, cy: 800000, text: "Agenda" },
    { op: "pptx_set_slide_background", slide_index: 0, color: "1F4E79" },
    { op: "pptx_add_slide" },
  ] }));
  const deck = office.inspect_document(done.bytes).deck;
  assert.deepEqual(deck.slides.map((s) => s.slide_id), [257, 256, 258]);
  assert.equal(deck.slides[0].shapes[0].text, "Agenda");
  assert.equal(deck.slides[0].background, "1F4E79");
  assert.equal(deck.slides[2].shapes.length, 0);
  assert.ok(done.added_parts.includes("ppt/slides/slide2.xml"), done.added_parts.join(","));
  const diff = office.diff_documents(blank, done.bytes);
  assert.equal(diff.changes.filter((c) => c.type === "slide_added").length, 2, JSON.stringify(diff.changes));
  try {
    office.apply_operations(blank, JSON.stringify([{ op: "pptx_add_slide", position: 5 }]));
    assert.fail("a slide past the end");
  } catch (e) {
    assert.equal(e.code, "invalid");
  }
  writeFileSync(`${out}/added-slides.pptx`, done.bytes);
  console.log("pptx_add_slide: ok");
}
// field_spans: a slide number field in the blank deck's title (repacked
// with a stored ZIP), where pptx_replace_text_range counts it; edits beside
// it apply, into it are refused.
{
  const parts = unzip(office.create_blank("pptx"));
  const slide = "ppt/slides/slide1.xml";
  const xml = parts.get(slide).toString("utf8");
  const empty = '<a:p><a:endParaRPr lang="en-US"/></a:p>';
  assert.ok(xml.includes(empty));
  parts.set(slide, Buffer.from(xml.replace(empty, '<a:p><a:r><a:rPr lang="en-US"/><a:t>Página </a:t></a:r><a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr lang="en-US"/><a:t>1</a:t></a:fld><a:r><a:rPr lang="en-US"/><a:t> 🎉</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>'), "utf8"));
  const deck = zip(parts);
  const shape = office.inspect_document(deck).deck.slides[0].shapes[0];
  assert.equal(shape.text, "Página 1 🎉");
  assert.deepEqual(shape.field_spans, [{ paragraph_index: 0, start: 7, end: 8, field_type: "slidenum" }]);
  assert.equal(office.inspect_document(deck).deck.slides[0].shapes[1].field_spans, undefined);
  const range = (start, end, expect_text, new_text) => ({ op: "pptx_replace_text_range", slide_index: 0, shape: { id: shape.shape_id }, paragraph_index: 0, start, end, expect_text, new_text });
  const edited = office.apply_operations(deck, JSON.stringify([range(0, 6, "Página", "Slide"), range(7, 9, " 🎉", "!")]));
  const after = office.inspect_document(edited).deck.slides[0].shapes[0];
  assert.equal(after.text, "Slide 1!");
  assert.deepEqual(after.field_spans, [{ paragraph_index: 0, start: 6, end: 7, field_type: "slidenum" }]);
  try {
    office.apply_operations(deck, JSON.stringify([range(6, 8, " 1", "-")]));
    assert.fail("a range into a field");
  } catch (e) {
    assert.equal(e.code, "unsupported");
  }
  // Lines split after it, and joined again.
  const split = office.apply_operations(edited, JSON.stringify([range(7, 8, "!", " one\n\ntwo")]));
  assert.equal(office.inspect_document(split).deck.slides[0].shapes[0].text, "Slide 1 one\n\ntwo");
  writeFileSync(`${out}/lines.pptx`, split);
  const joined = office.apply_operations(split, JSON.stringify([{ ...range(7, 3, " one\n\ntwo", "!"), end_paragraph_index: 2 }]));
  assert.equal(office.inspect_document(joined).deck.slides[0].shapes[0].text, "Slide 1!");
  writeFileSync(`${out}/fields.pptx`, edited);
  console.log("pptx field_spans: ok");
}
// Redlines and margin comments: written, read back with their places, settled.
{
  const by = { track_changes: true, author: "Counsel", date: "2026-01-31T09:30:00Z" };
  const noted = office.apply_operations(office.create_blank("docx"), JSON.stringify([
    { op: "docx_insert_paragraph_after", text: "Pay within 30 days." },
    { op: "docx_insert_paragraph_after", block_index: 0, text: "Old clause." },
    { op: "docx_insert_table", after_block: 1, rows: 2, cols: 2, headers: ["Item", "Fee"] },
    { op: "docx_replace_text_range", block_index: 0, start: 11, end: 13, expect_text: "30", new_text: "45", ...by },
    { op: "docx_delete_paragraph", block_index: 1, expect_text: "Old clause.", ...by },
    { op: "docx_insert_paragraph_after", block_index: 0, text: "New clause.", ...by },
    { op: "docx_set_table_cell_text", block_index: 3, row: 1, col: 1, expect_text: "", new_text: "10\n20", ...by },
    { op: "docx_add_comment", block_index: 0, start: 0, end: 3, expect_text: "Pay", author: "Counsel", initials: "C", date: by.date, text: "By wire?" },
  ]));
  const { id } = office.inspect_document(noted).document.comments[0];
  const made = office.apply_operations(noted, JSON.stringify([
    { op: "docx_reply_comment", parent_comment_id: id, author: "Client", date: by.date, text: "Yes.\nمرحبا" },
    { op: "docx_resolve_comment", comment_id: id, resolved: true },
    { op: "docx_set_track_revisions", enabled: true },
  ]));
  const { document } = office.inspect_document(made);
  assert.equal(document.blocks[0].text, "Pay within 45 days.");
  assert.equal(document.tracked_changes.track_revisions_enabled, true);
  assert.deepEqual(document.tracked_changes.revisions.slice(0, 2).map((r) => [r.kind, r.text, r.location.char_offset]), [["deletion", "30", 11], ["insertion", "45", 11]]);
  assert.deepEqual(document.comments.map((c) => [c.parent_id, c.resolved]), [[undefined, true], [id, false]]);
  assert.equal(document.comments[0].anchor.quoted_text, "Pay");
  writeFileSync(`${out}/redline.docx`, made);
  for (const [name, op, want] of [
    ["accepted", "docx_accept_revisions", ["Pay within 45 days.", "New clause."]],
    ["rejected", "docx_reject_revisions", ["Pay within 30 days.", "Old clause."]],
  ]) {
    const settled = office.apply_operations(made, JSON.stringify([{ op, all: true }]));
    const back = office.inspect_document(settled).document;
    assert.deepEqual(back.blocks.slice(0, 2).map((b) => b.text), want, name);
    assert.deepEqual(back.tracked_changes.revisions, [], name);
    writeFileSync(`${out}/${name}.docx`, settled);
  }
  try {
    office.apply_operations(made, JSON.stringify([{ op: "docx_accept_revisions", revision_ids: ["999"] }]));
    assert.fail("a tracked change that is not there");
  } catch (e) {
    assert.equal(e.code, "target_not_found");
  }
  console.log("docx tracked changes and comments: ok");
}

try {
  office.create_blank("odt");
  assert.fail("odt");
} catch (e) {
  assert.equal(e.code, "invalid");
}
try {
  office.inspect_document(new Uint8Array([80, 75, 3, 4, 1, 2]));
  assert.fail("garbage");
} catch (e) {
  assert.equal(e.code, "unreadable");
}
console.log("node smoke: ok");

// A ZIP's entries by name (stored or deflated), read from its central
// directory.
function unzip(bytes) {
  const b = Buffer.from(bytes);
  let eocd = b.length - 22;
  while (eocd >= 0 && b.readUInt32LE(eocd) !== 0x06054b50) eocd--;
  assert.ok(eocd >= 0, "no end of central directory");
  const parts = new Map();
  let at = b.readUInt32LE(eocd + 16);
  for (let n = b.readUInt16LE(eocd + 10); n > 0; n--) {
    assert.equal(b.readUInt32LE(at), 0x02014b50);
    const method = b.readUInt16LE(at + 10);
    const size = b.readUInt32LE(at + 20);
    const nameLen = b.readUInt16LE(at + 28);
    const local = b.readUInt32LE(at + 42);
    const name = b.toString("utf8", at + 46, at + 46 + nameLen);
    const start = local + 30 + b.readUInt16LE(local + 26) + b.readUInt16LE(local + 28);
    const raw = b.subarray(start, start + size);
    parts.set(name, method === 0 ? Buffer.from(raw) : inflateRawSync(raw));
    at += 46 + nameLen + b.readUInt16LE(at + 30) + b.readUInt16LE(at + 32);
  }
  return parts;
}

// A stored (uncompressed) ZIP of the entries, in order.
function zip(parts) {
  const table = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc32 = (buf) => {
    let c = 0xffffffff;
    for (const x of buf) c = table[(c ^ x) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const locals = [];
  const central = [];
  let offset = 0;
  for (const [name, data] of parts) {
    const n = Buffer.from(name, "utf8");
    const crc = crc32(data);
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(20, 4);
    head.writeUInt16LE(0x21, 12);
    head.writeUInt32LE(crc, 14);
    head.writeUInt32LE(data.length, 18);
    head.writeUInt32LE(data.length, 22);
    head.writeUInt16LE(n.length, 26);
    const dir = Buffer.alloc(46);
    dir.writeUInt32LE(0x02014b50, 0);
    dir.writeUInt16LE(20, 4);
    dir.writeUInt16LE(20, 6);
    dir.writeUInt16LE(0x21, 14);
    dir.writeUInt32LE(crc, 16);
    dir.writeUInt32LE(data.length, 20);
    dir.writeUInt32LE(data.length, 24);
    dir.writeUInt16LE(n.length, 28);
    dir.writeUInt32LE(offset, 42);
    locals.push(head, n, data);
    central.push(dir, n);
    offset += 30 + n.length + data.length;
  }
  const cd = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(parts.size, 8);
  end.writeUInt16LE(parts.size, 10);
  end.writeUInt32LE(cd.length, 12);
  end.writeUInt32LE(offset, 16);
  return new Uint8Array(Buffer.concat([...locals, cd, end]));
}
