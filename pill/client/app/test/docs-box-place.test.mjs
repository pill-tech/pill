// Where an open edit box stands once the document has changed round it (`boxPlace.ts` `boxFollowed`): a change accepted or
// rejected, a row put in, run through the real engine (the prebuilt pill-office-wasm). The words in the box are never
// written over what has come to stand in its place (itm_01MB6F4HGW1SDT25HTV9VV0F9Y). The same on a real page in Chrome:
// docs-redline-browser.test.mjs.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { docxOf, para, section, words as said } from "./docx-fixture.mjs";
import { loadMany } from "./ts.mjs";

const OFFICE = resolve(dirname(fileURLToPath(import.meta.url)), "../src/deliverables/office");
const [{ boxFollowed }] = await loadMany(["deliverables/office/boxPlace"]);
const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });
const docOf = (bytes) => glue.inspect_document(bytes).document;
const apply = (bytes, op) => glue.apply_operations(bytes, JSON.stringify([op]));
const accept = (bytes) => apply(bytes, { op: "docx_accept_revisions", all: true });
const reject = (bytes) => apply(bytes, { op: "docx_reject_revisions", all: true });

let id = 100;
const by = () => `w:id="${id++}" w:author="Maya" w:date="2026-12-01T00:00:00Z"`;
const ins = (t) => `<w:ins ${by()}>${said(t)}</w:ins>`;
const del = (t) => `<w:del ${by()}><w:r><w:delText xml:space="preserve">${t}</w:delText></w:r></w:del>`;
/** A paragraph whose own mark was put in (`ins`) or struck (`del`). */
const marked = (kind, inner) => para(inner, `<w:rPr><w:${kind} ${by()}/></w:rPr>`);
const row = (cells, kind = "") => `<w:tr>${kind && `<w:trPr><w:${kind} ${by()}/></w:trPr>`}${cells.map((c) => `<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>${para(c)}</w:tc>`).join("")}</w:tr>`;
const table = (...rows) => `<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/><w:gridCol/></w:tblGrid>${rows.join("")}</w:tbl>`;
const struck = () => row([del("Old"), del("1")], "del");
const added = () => row([ins("New"), ins("2")], "ins");
const fee = () => row([said("Fee"), ins("9,500")]);
const cap = () => row([said("Cap"), said("40,000")]);
const gone = () => marked("del", del("Gone"));
const feeLine = () => para(said("Fee ") + ins("9,500"));
const plain = table(row([said("Fee"), said("9,500")]), cap());

const moved = (body, change, at) => {
  const was = docxOf(`${body}${para(said("After"))}${section(11906, 16838)}`, Buffer.alloc(0), true);
  const [a, b] = [docOf(was), docOf(change(was))];
  const to = boxFollowed(a, b, at);
  // Undone, it is back where it was.
  if (to) assert.deepEqual(boxFollowed(b, a, to), at, "and back");
  return to;
};
const cell = (block, r, col) => ({ block, row: r, col });

describe("an open box goes with its paragraph, or its cell", () => {
  for (const [name, body, change, at, to] of [
    ["a struck row above, accepted", table(struck(), fee(), cap()), accept, cell(0, 1, 1), cell(0, 0, 1)],
    ["the same, rejected", table(struck(), fee(), cap()), reject, cell(0, 1, 1), cell(0, 1, 1)],
    ["its own row struck, accepted", table(struck(), fee(), cap()), accept, cell(0, 0, 1), null],
    ["a row put in above, rejected", table(added(), fee(), cap()), reject, cell(0, 1, 1), cell(0, 0, 1)],
    ["a row struck and one put in above, accepted", table(struck(), added(), fee(), cap()), accept, cell(0, 2, 1), cell(0, 1, 1)],
    ["rows that say the same, one struck", table(row([del("A"), del("1")], "del"), row([said("A"), said("1")]), row([said("A"), said("1")])), accept, cell(0, 2, 1), cell(0, 1, 1)],
    ["a struck paragraph above its table, accepted", gone() + table(fee(), cap()), accept, cell(1, 0, 1), cell(0, 0, 1)],
    ["a struck paragraph and a struck row, accepted", gone() + table(struck(), fee(), cap()), accept, cell(1, 1, 1), cell(0, 0, 1)],
    ["a row deleted above", table(row([said("x"), said("y")]), row([said("Fee"), said("9,500")]), cap()), (b) => apply(b, { op: "docx_delete_table_row", block_index: 0, row: 0 }), cell(0, 1, 1), cell(0, 0, 1)],
    ["a column put in before", plain, (b) => apply(b, { op: "docx_insert_table_col", block_index: 0, at_col: 0 }), cell(0, 1, 1), cell(0, 1, 2)],
    ["a struck paragraph above, accepted", gone() + feeLine() + para(said("Cap")), accept, { block: 1 }, { block: 0 }],
    ["its own paragraph struck, accepted", gone() + feeLine(), accept, { block: 0 }, null],
    ["a paragraph put in above, rejected", marked("ins", ins("New")) + feeLine() + para(said("Cap")), reject, { block: 1 }, { block: 0 }],
    ["under two paragraphs joined", marked("del", said("One ")) + para(said("Two")) + para(said("Three")), accept, { block: 2 }, { block: 1 }],
  ])
    test(name, () => assert.deepEqual(moved(body, change, at), to));

  test("where it cannot be told, it is said to be nowhere: never a guess", () => {
    const joined = marked("del", said("One ")) + para(said("Two"));
    assert.equal(moved(joined, accept, { block: 1 }), null, "joined to the one before, it holds that one's words too");
    assert.equal(moved(joined, accept, { block: 0 }), null);
    const blanks = para("") + para("") + para(said("Fee"));
    assert.equal(moved(blanks, (b) => apply(b, { op: "docx_insert_paragraph_after", block_index: 0, text: "" }), { block: 0 }), null, "three that say the same, where two were");
  });

  test("nothing come or gone, it is where it was, whatever its words say now", () => {
    assert.deepEqual(moved(feeLine(), reject, { block: 0 }), { block: 0 });
    assert.deepEqual(moved(plain, (b) => apply(b, { op: "docx_set_table_cell_text", block_index: 0, row: 0, col: 1, expect_text: "9,500", new_text: "1" }), cell(0, 0, 1)), cell(0, 0, 1));
  });
});
